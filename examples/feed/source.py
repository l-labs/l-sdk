# A feed source for the examples: numbered trades and quotes over TCP.
#
#     python3 source.py [--port 6000] [--rate 100000] [--count 0] [--first 1]
#
# It needs only Python's standard library and listens on 127.0.0.1. A client
# connects and sends 8 bytes, the number of the first row it wants. It then
# gets that row and all later ones as records of 48 bytes, at most --rate rows
# a second (0: as fast as the client reads) up to row --count (0: no end).
# Each connection has its own stream. README.md describes the record.
#
# Row N always has the same content, so any row can be sent again, also after
# a restart. A real source keeps a limited past: --first says which row is the
# oldest one that this one still has.

import argparse                                                                 # The options above
import array                                                                    # Turns a range of numbers into bytes at once
import datetime                                                                 # The time of row 0
import socket                                                                   # Its flag for a whole read
import socketserver                                                             # One thread for each client
import struct                                                                   # The layout of a record
import time                                                                     # The pace, and the wait between heartbeats

REC = struct.Struct("<c7sqqddii")                                               # kind, symbol, number, time, two prices, two sizes
NAMES = [b"AAPL", b"MSFT", b"IBM", b"NVDA", b"AMD", b"INTC", b"ORCL"]           # Taken in turn
TURN = 5 * 7 * 64                                                               # After this many rows all but number and time repeat
MOST = 8192                                                                     # Rows in one write
START = (datetime.datetime(2026, 1, 2, 14, 30)                                  # Times count from 2000-01-01
         - datetime.datetime(2000, 1, 1)) // datetime.timedelta(microseconds=1) # In microseconds here, nanoseconds in the record


def row(n):                                                                     # The part of row n that repeats
    price, size = 100 + n % 64 * 0.25, 100 * (1 + n % 8)                        # Quarters are exact in a double
    name = NAMES[n % 7]                                                         # struct fills it up with zero bytes
    if n % 5 == 0:                                                              # Every fifth row
        return REC.pack(b"T", name, 0, 0, price, 0.0, size, 0)                  # A trade leaves the second price and size empty
    return REC.pack(b"Q", name, 0, 0, price, price + 0.25, size,                # Bid, ask and the size at the bid
                    100 * (1 + n % 16))                                         # The size at the ask


TAPE = b"".join(map(row, range(TURN + MOST)))                                   # Long enough for a write that begins anywhere in a turn


def records(first, count):                                                      # Rows first .. first+count-1, ready to send
    at = first % TURN * REC.size                                                # Where this row stands on the tape
    out = bytearray(TAPE[at:at + count * REC.size])                             # A copy to write the numbers into
    for field, start, step in (8, first, 1), (16, (START + first) * 1000, 1000):# The offsets of number and time in a record
        lane = array.array("q", range(start, start + count * step, step))       # Eight bytes each, little-endian on these machines
        data = lane.tobytes()                                                   # Still one after the other
        for byte in range(8):                                                   # Spread them: one slice for each of the eight bytes
            out[field + byte::REC.size] = data[byte::8]                         # Much faster than packing row by row
    return out                                                                  # A buffer that sendall takes


class Client(socketserver.BaseRequestHandler):                                  # One connection
    def handle(self):                                                           # Runs until the client goes
        try:                                                                    # A client may go at any time
            ask = self.request.recv(8, socket.MSG_WAITALL)                      # Wait for the whole number
            self.stream(*struct.unpack("<q", ask))                              # Where to begin
        except (OSError, struct.error):                                         # Gone, or it sent less than a number
            pass                                                                # The next connection starts afresh

    def stream(self, following):                                                # following: the number of the next row
        o, sent = self.server.options, 0                                        # sent counts this connection's rows
        following = max(following, o.first)                                     # Older rows are no longer here
        begun = beat = time.monotonic()                                         # For the pace, and for the heartbeat
        while True:                                                             # Ends when a write fails
            now = time.monotonic()                                              # One reading for both uses
            due = int((now - begun) * o.rate) - sent if o.rate else MOST        # A client that was slow gets the rest at once
            if o.count:                                                         # A last row was set
                due = min(due, o.count - following + 1)                         # Nothing after it
            due = min(due, MOST)                                                # A longer lag takes several writes
            if due > 0:                                                         # There is something to send
                self.request.sendall(records(following, due))                   # Waits while the client doesn't read
                following, sent, beat = following + due, sent + due, now        # No heartbeat needed for another second
                continue                                                        # A lag may need more at once
            if now - beat >= 1:                                                 # Quiet for a second
                self.request.sendall(REC.pack(b"H", b"", following - 1,         # The last number, so that a client sees a gap
                                              0, 0, 0, 0, 0))                   # Everything else is zero
                beat = now                                                      # The next one in a second
            time.sleep(0.005)                                                   # 200 small writes a second at most


class Server(socketserver.ThreadingTCPServer):                                  # Threads, as each client has its own pace
    allow_reuse_address = True                                                  # A restart may take the same port at once
    daemon_threads = True                                                       # Ctrl-C ends the program with its clients


def main():                                                                     # Read the options and serve
    p = argparse.ArgumentParser(description="numbered trades and quotes")       # --help shows them
    p.add_argument("--port", type=int, default=6000, help="0: any free one")    # On 127.0.0.1 only
    p.add_argument("--rate", type=int, default=100000, help="rows a second")    # For each client
    p.add_argument("--count", type=int, default=0, help="the last row")         # Then only heartbeats
    p.add_argument("--first", type=int, default=1, help="the oldest row")       # To see what a handler does about lost rows
    with Server(("127.0.0.1", 0), Client, False) as server:                     # Not bound yet: the port is an option
        server.options = p.parse_args()                                         # The clients' threads read them
        server.server_address = "127.0.0.1", server.options.port                # Never reachable from another machine
        server.server_bind()                                                    # Fails if another program has the port
        server.server_activate()                                                # Clients can connect from here on
        print("source: port", server.server_address[1], flush=True)             # A script can read it here
        server.serve_forever()                                                  # Until a signal


if __name__ == "__main__":                                                      # Also importable, for its constants
    try:                                                                        # Ctrl-C is the usual end
        main()                                                                  # Does not return by itself
    except KeyboardInterrupt:                                                   # No traceback for it
        pass                                                                    # The status is 0
