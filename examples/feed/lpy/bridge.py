# The Python half of feed.q: it reads the source and hands columns to L.
# feed.q imports it into the Python that runs inside L.
import signal                                                                   # A clean stop, also while L runs
import time                                                                     # Pauses that a signal can end

import numpy as np                                                              # Whole columns
from lpy import Symbols                                                         # Names that become L symbols, not text
from source_reader import Source                                                # ../python: framing, numbers and heartbeats

stop = False                                                                    # Set by a signal
src = None                                                                      # The connection to the source


def on_signal(*_):                                                              # SIGINT and SIGTERM
    global stop                                                                 # feed.q asks for it by stopped()
    stop = True                                                                 # Python calls this at its next step


signal.signal(signal.SIGINT, on_signal)                                         # Instead of L's own, which ends a query
signal.signal(signal.SIGTERM, on_signal)                                        # Would end L at once


def stopped():                                                                  # feed.q asks before each step
    return stop                                                                 # A boolean in L


def rest(seconds):                                                              # Wait, but not after a signal
    end = time.monotonic() + seconds                                            # A clock that never jumps
    while not stop and time.monotonic() < end:                                  # In small steps
        time.sleep(0.02)                                                        # Python runs the signal's handler in between


def dial(address, following, most):                                             # Connect and ask for the rows from `following` on
    global src                                                                  # read uses it
    src = Source(address, following, most)                                      # An OSError becomes an L error with its text


def hangup():                                                                   # Before the next dial
    src.close()                                                                 # Bytes on their way are asked for again


def columns(rows, two):                                                         # One table, in the order of tick.q's schemas
    def col(field):                                                             # Out of the records
        return np.ascontiguousarray(rows[field])                                # One block, which L takes as a vector

    both = [col("seq"), col("time"), Symbols(rows["sym"].astype("U7").tolist())]# feed.q makes timestamps of the times
    size = [rows[f].astype(np.int64) for f in "mn"]                             # The tables hold longs
    if two:                                                                     # A quote
        return (*both, col("p"), col("q"), *size)                               # seq time sym bid ask bsize asize
    return (*both, col("p"), size[0])                                           # seq time sym price size


def read(wait):                                                                 # A batch, or an empty list after `wait` seconds
    if not (got := src.batch(wait)):                                            # Nothing came
        return ()                                                               # Raises if the source has gone
    return src.following - 1, columns(got[0], False), columns(got[1], True)     # Last number, trades, quotes
