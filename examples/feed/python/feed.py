# A feedhandler with the l-client wheel: from source.py to tick.q.
#
#     python3 feed.py [SOURCE [TICK [BATCH]]]
#     python3 feed.py 127.0.0.1:6000 127.0.0.1:5010 10000
#
# It needs NumPy and the wheel l_client (or l_native). It sends batches of
# at most BATCH rows, as columns, and goes on by itself when either side
# comes back. SIGINT or SIGTERM ends it: it then sends what it has, waits for
# the tickerplant's answer and exits with status 0. README.md has the promises.

import signal                                                                   # A clean stop
import sys                                                                      # Arguments and the exit status
import time                                                                     # Pauses, and the rate

import l                                                                        # The L SDK
import numpy as np                                                              # Whole columns for L
from source_reader import Gap, Source                                           # The other half of the work

WAIT = 0.01                                                                     # Seconds that a row may wait for its batch to fill
ACK = 0.25                                                                      # Seconds between two questions to the tickerplant
stop = False                                                                    # Set by a signal, looked at between batches


def on_signal(*_):                                                              # SIGINT and SIGTERM
    global stop                                                                 # Only this one name
    stop = True                                                                 # The loop ends when its present step is done


def say(*text):                                                                 # Every line at once, also into a file
    print("feed:", *text, flush=True)                                           # The name tells it from the other programs


class Pause:                                                                    # Between two attempts to connect
    def __init__(self):                                                         # Short at first
        self.reset()                                                            # 0.1 s

    def reset(self):                                                            # Something worked
        self.time = 0.1                                                         # Start again at the short one

    def __call__(self, why):                                                    # Say it, wait, and double the wait
        if stop:                                                                # No further attempt
            return                                                              # run() has the last word
        say(f"{why}; again in {self.time:.1f} s")                               # One line for each attempt
        end = time.monotonic() + self.time                                      # Signals must be seen meanwhile
        while not stop and time.monotonic() < end:                              # In small steps
            time.sleep(0.02)                                                    # A signal is noticed after this at the latest
        self.time = min(2 * self.time, 5)                                       # Never longer than five seconds


class Feed:                                                                     # What one run knows
    def __init__(self, source, tick, most):                                     # Addresses, and the size of a batch
        self.source, self.tick, self.most = source, tick, most                  # As given
        self.sent = self.acked = self.rows = 0                                  # Numbers of rows, then the rows of this run
        self.asked = self.shown = time.monotonic()                              # The last .u.ack and the last line
        self.base = 0                                                           # rows at the last line
        self.pause = Pause()                                                    # One for both sides

    def send(self, ctx, conn, name, rows):                                      # One table's part of a batch
        if not len(rows):                                                       # No trade among these, say
            return                                                              # An empty message helps nobody
        def col(field, kind):                                                   # One column, out of the records and into L
            return ctx.array(kind, np.ascontiguousarray(rows[field]))           # NumPy makes it one block, L copies it
        both = [col("seq", l.I64), col("time", l.TIMESTAMP),                    # The columns that both tables begin with
                ctx.array(l.SYM, rows["sym"].tolist())]                         # bytes objects become symbols
        size = [ctx.array(l.I64, rows[f].astype(np.int64)) for f in "mn"]       # The tables hold longs
        if name == "trade":                                                     # One price and one size
            cols = [*both, col("p", l.F64), size[0]]                            # seq time sym price size
        else:                                                                   # Two of each
            cols = [*both, col("p", l.F64), col("q", l.F64), *size]             # seq time sym bid ask bsize asize
        conn.send(".u.upd", ctx.atom(l.SYM, name), ctx.list(cols))              # No answer; waits only while the socket is full

    def ack(self, ctx, conn):                                                   # Ask what has arrived for good
        last = conn.call(".u.ack", ctx.atom(l.I64, self.sent))                  # It is behind every batch, so it answers for them
        last = ctx.unbox(last, l.I64)                                           # A row number
        self.rows += last - self.acked                                          # Another handler may have sent some of them
        self.acked, self.asked = last, time.monotonic()                         # Nothing up to here is ever sent again
        self.pause.reset()                                                      # Both sides work

    def report(self):                                                           # Once a second
        took = time.monotonic() - self.shown                                    # Seconds since the last line
        if took >= 1:                                                           # Not after every batch
            rate = (self.rows - self.base) / took                               # Counts only what was acknowledged
            say(f"{self.rows} rows, {rate:.0f} rows/s, "                        # In this run, and since the last line
                f"last acknowledged {self.acked}")                              # The number a restart would go on from
            self.base, self.shown = self.rows, time.monotonic()                 # For the next line

    def pump(self, ctx, conn, src):                                             # Move batches until something ends
        while not stop:                                                         # The normal end is a signal
            if got := src.batch(WAIT):                                          # Nothing is read while this loop is busy below
                for name, rows in zip(("trade", "quote"), got):                 # Each table by itself
                    self.send(ctx, conn, name, rows)                            # A slow tickerplant holds us up here
                self.sent = src.following - 1                                   # Both parts are on their way
            late = time.monotonic() - self.asked > ACK                          # Not after every batch
            if late and self.sent > self.acked:                                 # And only if there is something to ask about
                self.ack(ctx, conn)                                             # At most this much is sent twice after a failure
            self.report()                                                       # Also when nothing came

    def session(self, ctx, conn):                                               # As long as this tickerplant connection works
        self.sent = 0                                                           # 0 only asks
        self.acked = ctx.unbox(conn.call(".u.ack", ctx.atom(l.I64, 0)), l.I64)  # It knows best what it has
        self.sent = self.acked                                                  # Go on after that row
        say("the tickerplant has rows up to", self.acked)                       # After a restart too
        while not stop:                                                         # One turn for each connection to the source
            try:                                                                # Trouble with the source stays in here
                src = Source(self.source, self.sent + 1, self.most)             # Rows already sent are not asked for
            except OSError as e:                                                # Not there
                self.pause(f"source: {e}")                                      # The tickerplant's connection stays
                continue                                                        # Try again
            try:                                                                # The line may break at any time
                self.pump(ctx, conn, src)                                       # Returns when a signal came
            except l.Error:                                                     # The tickerplant's, although some are OSErrors too
                raise                                                           # run() sees to it
            except OSError as e:                                                # The source's
                self.pause(f"source: {e}")                                      # What was sent stays sent
            finally:                                                            # However it ended
                src.close()                                                     # A new connection asks for the right row
        self.ack(ctx, conn)                                                     # Everything that was sent has arrived

    def run(self):                                                              # The whole program
        with l.start() as ctx:                                                  # One context for all connections
            while not stop:                                                     # One turn for each connection to the tickerplant
                try:                                                            # Its end is no reason to give up
                    host, port = self.tick.rsplit(":", 1)                       # HOST:PORT
                    with ctx.open(l.TCP, host, int(port), connect_ms=2000,      # Don't wait long for a machine that is gone
                                  io_ms=5000) as conn:                          # Nor for one that hangs
                        self.session(ctx, conn)                                 # Returns when a signal came
                        say(f"stopped; rows up to {self.acked} have arrived, "  # All that was sent
                            f"{self.rows} in this run")                         # For the log
                        return 0                                                # Nothing is left behind
                except l.RemoteError:                                           # It refused a batch: the next try would be the same
                    raise                                                       # main() prints why
                except l.Error as e:                                            # Gone, or too slow
                    self.pause(f"tickerplant: {e}")                             # Then ask it what it has
        say(f"stopped without an answer; rows after {self.acked} "              # The tickerplant is away
            "are sent again at the next start")                                 # Its log decides
        return int(self.sent > self.acked)                                      # 1 if some rows are in doubt


def main(source="127.0.0.1:6000", tick="127.0.0.1:5010", most="10000"):         # The command line, with defaults
    for sig in signal.SIGINT, signal.SIGTERM:                                   # Ctrl-C and kill
        signal.signal(sig, on_signal)                                           # No exception in the middle of a send
    try:                                                                        # Two things can't be mended by waiting
        return Feed(source, tick, int(most)).run()                              # The exit status
    except (Gap, l.Error) as e:                                                 # Lost rows, or a batch that was refused
        say(e)                                                                  # One line, no traceback
        return 1                                                                # A supervisor sees that a person is needed


if __name__ == "__main__":                                                      # ../lpy doesn't use this file
    sys.exit(main(*sys.argv[1:4]))                                              # At most three arguments
