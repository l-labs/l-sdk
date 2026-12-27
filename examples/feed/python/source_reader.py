# Read the numbered records of source.py into NumPy arrays.
#
# Used by both Python handlers, feed.py here and ../lpy/feed.q. It knows the
# record and the source's rules, and nothing about L.

import socket                                                                   # The source speaks plain TCP
import struct                                                                   # The one number that a client sends
import time                                                                     # How long a batch has waited

import numpy as np                                                              # Splits a whole buffer into columns at once

REC = np.dtype([("kind", "u1"), ("sym", "S7"), ("seq", "<i8"), ("time", "<i8"), # 48 bytes, as README.md lists them
                ("p", "<f8"), ("q", "<f8"), ("m", "<i4"), ("n", "<i4")])        # Two prices and two sizes
SILENCE = 5.0                                                                   # The source sends something every second
TRADE, QUOTE, BEAT = b"TQH"                                                     # The kinds of record, as bytes
class Gap(Exception):                                                           # Not an OSError: a new connection doesn't bring the rows back
    pass                                                                        # The source no longer has the row that must come next


class Source:                                                                   # One connection, from a given row on
    def __init__(self, address, following, most):                               # most: rows in a batch
        host, port = address.rsplit(":", 1)                                     # HOST:PORT
        self.sock = socket.create_connection((host, int(port)), 2)              # At most two seconds
        self.sock.sendall(struct.pack("<q", following))                         # Ask for this row and all after it
        self.following, self.fresh = following, True                            # fresh: no row has come yet
        self.buf = bytearray(most * REC.itemsize)                               # The only buffer: a full one is not read into
        self.have, self.heard = 0, time.monotonic()                             # Bytes in buf, and when the last ones came
        self.trouble = None                                                     # Raised once the good rows before it are handed over

    def batch(self, wait):                                                      # Trades and quotes as copies, or None if nothing came
        if self.trouble:                                                        # Found by the last call
            raise self.trouble                                                  # The caller connects again
        end = time.monotonic() + wait                                           # A batch that isn't full leaves then
        while self.have < len(self.buf):                                        # Until the batch is full
            if (left := end - time.monotonic()) <= 0:                           # Or its time is over
                break                                                           # Send a small one
            self.sock.settimeout(left)                                          # Wait for bytes no longer than the batch may
            try:                                                                # A quiet source is no error yet
                got = self.sock.recv_into(memoryview(self.buf)[self.have:])     # After what is there
            except TimeoutError:                                                # Nothing came
                break                                                           # Give what there is
            except OSError as e:                                                # A broken line
                self.trouble = e                                                # The rows before it are good
                break                                                           # So they go first
            if not got:                                                         # An orderly end
                self.trouble = ConnectionError("closed the connection")         # It may come in every batch
                break                                                           # Each connection must bring the rows forward
            self.have += got                                                    # May end within a record
            self.heard = time.monotonic()                                       # The source lives
        if time.monotonic() - self.heard > SILENCE:                             # Not even a heartbeat
            self.trouble = ConnectionError("silent")                            # A dead line looks like this
        rows = self.cut()                                                       # Whole records only, up to a wrong one
        if rows is None and self.trouble:                                       # Nothing good is left
            raise self.trouble                                                  # No need to wait for the next call
        return rows                                                             # The trouble, if any, comes with the next call

    def cut(self):                                                              # Take the whole records out of buf
        count = self.have // REC.itemsize                                       # The rest is a part of the next one
        if not count:                                                           # Too little yet
            return None                                                         # The caller sees to its other work
        rows = np.frombuffer(self.buf, REC, count).copy()                       # Own memory: buf is used again
        size = count * REC.itemsize                                             # Bytes that rows holds
        self.buf[:self.have - size] = self.buf[size:self.have]                  # Move the part to the front
        self.have -= size                                                       # What is left
        kind = rows["kind"]                                                     # One byte each
        beat = kind == BEAT                                                     # Its number is that of the last row, not a new one
        want = self.following + np.cumsum(~beat) - 1                            # What each record's number must be
        known = beat | (kind == TRADE) | (kind == QUOTE)                        # There are no other kinds
        good = known & (rows["seq"] == want)                                    # A row must also be the next one
        if not good.all():                                                      # The first wrong record ends the connection
            count = int(good.argmin())                                          # Records before it
            last = int(want[count]) - int(not beat[count])                      # The last good number; a heartbeat repeats it
            self.trouble = self.wrong(rows[count], last, not count)             # For the next call
            if not count:                                                       # It is the first one
                return None                                                     # batch raises at once
        self.following, self.fresh = int(want[count - 1]) + 1, False            # The row after the good ones
        rows, kind = rows[:count], kind[:count]                                 # Without what follows a wrong one
        return rows[kind == TRADE], rows[kind == QUOTE]                         # Two tables

    def wrong(self, record, last, first):                                       # The error for a record; first: no good one came before it in this batch
        if record["kind"] not in (TRADE, QUOTE, BEAT):                          # Never guess what it means
            kind = f"unknown kind {record['kind']:#04x}"                        # It may be no letter at all
            return ConnectionError(f"row {last + 1} is of {kind}")              # Ask for this row again
        if self.fresh and first and record["seq"] > last:                       # It began later than asked, be it with a heartbeat
            return Gap(f"the source has no row {last + 1} any more")            # No use in asking again
        return ConnectionError(f"the numbers jump after row {last}")            # Ask for the right one again

    def close(self):                                                            # Rows still in buf are sent again when asked for
        self.sock.close()                                                       # The source notices at its next write
