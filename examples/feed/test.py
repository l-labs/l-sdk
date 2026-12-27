# Test one feedhandler: failures on every side, and every row compared.
#
#     L_BIN=/path/to/l python3 test.py c|rust|python|lpy [ROWS]
#
# It builds the handler if need be, starts source.py, tick.q and check.q on
# free ports of 127.0.0.1 and feeds them ROWS rows (1000000) at 100000 a
# second. Meanwhile it kills the tickerplant, the source and the handler
# with SIGKILL, starts each again, and ends the handler with SIGTERM once and
# with SIGINT at last. check.q makes the rows itself and compares all of them,
# as they came and once more from the log. Then three short runs have a source
# that breaks off, one whose name has several addresses, and one that sends a
# record of an unknown kind, and eight sources that begin or go on with a wrong
# number. Exit status 0 if all is well.
#
# L_BIN names the L executable. c and rust need L_LIB_DIR, the folder of
# libl; python needs it too, and is run by this Python, which must have NumPy
# and the wheel l_client; lpy needs L_PYTHON, a Python with NumPy and lPy.

import os                                                                       # Environment and paths
import pathlib                                                                  # This folder
import re                                                                       # The handler's numbers
import signal                                                                   # Which signal ends whom
import socket                                                                   # To find free ports
import subprocess                                                               # All programs are processes of their own
import sys                                                                      # Arguments, and this Python
import tempfile                                                                 # The log and what is built go there
import threading                                                                # The faulty source runs beside the test
import time                                                                     # When to do what

from source import REC, records                                                 # The same rows, for the faulty source

HERE = pathlib.Path(__file__).resolve().parent                                  # examples/feed
ROOT = HERE.parents[1]                                                          # The SDK
LIMIT = 60                                                                      # Seconds for all of it
SHORT = 8000                                                                    # Rows of a run with a faulty source: records makes 8192 at most


def free():                                                                     # A port that nobody has
    with socket.socket() as s:                                                  # Closed again at once
        s.bind(("127.0.0.1", 0))                                                # The system chooses
        return s.getsockname()[1]                                               # Its next user is a program below


def faulty(server, part, faults):                                               # A source that does something wrong
    for fault in faults:                                                        # One for each connection
        try:                                                                    # The handler may hang up at any time
            sock, _ = server.accept()                                           # Waits for the handler
        except OSError:                                                         # Or the test has closed server
            return                                                              # The run is over
        with sock:                                                              # Closed after its fault
            try:                                                                # A write fails if it has
                ask = sock.recv(8, socket.MSG_WAITALL)                          # The first row wanted
                row = int.from_bytes(ask, "little")                             # 0 if the handler has gone
                count = min(part, SHORT + 1 - row) if fault else SHORT + 1 - row# Good rows; without a fault all of them
                after = row + count                                             # The row that then goes wrong
                data = bytes(records(row, count)) if count > 0 else b""         # Nothing if it has them all
                if isinstance(fault, bytes):                                    # The very bytes to send
                    data = fault                                                # Whatever was asked for
                if fault == "half":                                             # Ends inside a record
                    data += records(after, 1)[:20]                              # 20 of 48 bytes
                if fault == "twice":                                            # The last row again
                    data += data[-REC.size:]                                    # With its old number
                if fault == "hole":                                             # Leaves a row out
                    data += records(after + 1, 100)                             # And goes on
                if fault == "kind":                                             # The number is right
                    data += b"X" + records(after, 100)[1:]                      # But this is neither T, Q nor H
                sock.sendall(data)                                              # All at once: the fault is in the same batch
                if fault not in ("end", "half"):                                # These two close the connection
                    sock.recv(1)                                                # The others wait until the handler does
            except OSError:                                                     # It has hung up
                pass                                                            # On to the next connection
class Test:                                                                     # The programs of one run
    def __init__(self, lang, rows, work):                                       # work: a folder that goes away
        self.rows, self.work = rows, work                                       # What to send, where to write
        self.l = os.environ["L_BIN"]                                            # The L executable
        self.program = getattr(self, lang)()                                    # The handler, built once
        self.running, self.out = {}, {}                                         # Processes and their output, by name
        self.connect("127.0.0.1", free())                                       # Where source.py will listen

    def connect(self, host, port):                                              # Set the addresses for a run
        self.source, self.tick = port, free()                                   # The same ports after a restart
        self.handler = [*self.program, f"{host}:{port}",                        # Every handler takes these two
                        f"127.0.0.1:{self.tick}"]                               # The source and the tickerplant
    def c(self):                                                                # Build with the C compiler
        lib, out = os.environ["L_LIB_DIR"], f"{self.work}/feed"                 # libl, and the program
        subprocess.run([os.environ.get("CC", "cc"), "-O3", "-std=c99",          # As the README has it
                        "-Wall", "-Wextra", f"-I{ROOT}/ffi/c",                  # l.h of a checkout
                        f"-I{ROOT}/include",                                    # or of an installed L
                        str(HERE / "c/feed.c"), f"-L{lib}", "-ll", "-pthread",  # One file
                        f"-Wl,-rpath,{lib}", "-o", out], check=True)            # Finds libl when it runs
        return [out]                                                            # No other arguments

    def rust(self):                                                             # Build with Cargo
        env = dict(os.environ, L_PROVIDER="l")                                  # Link libl, not the interpreter
        env.setdefault("CARGO_TARGET_DIR", f"{self.work}/target")               # Leave the checkout clean
        subprocess.run(["cargo", "build", "--release", "--quiet",               # Its messages only if it fails
                        "--manifest-path", str(HERE / "rust/Cargo.toml")],      # A crate of its own
                       check=True, env=env)                                     # Stops the test
        return [env["CARGO_TARGET_DIR"] + "/release/feed"]                      # Where Cargo puts it

    def python(self):                                                           # Nothing to build
        return [sys.executable, "-B", str(HERE / "python/feed.py")]             # This Python

    def lpy(self):                                                              # L runs it, and Python runs in L
        return [self.l, str(HERE / "lpy/feed.q"), "-q"]                         # L_PYTHON names the Python

    def start(self, name, *command):                                            # Run a program beside the others
        out = self.out.setdefault(name, open(f"{self.work}/{name}.txt", "a+"))  # One file for all its runs
        self.running[name] = subprocess.Popen(                                  # Its own process
            [*map(str, command)], cwd=self.work, stdout=out, stderr=out,        # The log is made in work
            stdin=subprocess.DEVNULL)                                           # L would read commands there

    def stop(self, name, sig):                                                  # Send a signal and return the status
        p = self.running.pop(name)                                              # No longer among those to clean up
        p.send_signal(sig)                                                      # To this process only
        return p.wait(15)                                                       # Raises if it doesn't end

    def clear(self):                                                            # End all that still run
        while self.running:                                                     # Only processes that this test started
            _, p = self.running.popitem()                                       # The latest first
            p.kill()                                                            # Nothing of theirs is needed any more
            p.wait()                                                            # Leave no zombie

    def text(self, name):                                                       # What a program has said so far
        self.out[name].seek(0)                                                  # Its writers append, wherever this reads
        return self.out[name].read()                                            # All of its runs

    def wait(self, name, word, times=1):                                        # Until a program has said a word
        while self.text(name).count(word) < times:                              # That often
            gone = self.running[name].poll() is not None                        # It has ended before saying it
            if gone and self.text(name).count(word) < times:                    # Not just now
                raise RuntimeError(f"{name} ended early")                       # main() shows all output
            if time.monotonic() > self.end:                                     # The whole test's limit
                raise TimeoutError(f"{name} did not say {word!r}")              # Also with all output
            time.sleep(0.05)                                                    # Rather than burn a processor

    def tickerplant(self):                                                      # First start and restart are the same
        self.start("tick", self.l, HERE / "tick.q", "-q", "-p",                 # Its log is tick.log in work
                   f"127.0.0.1:{self.tick}")                                    # The same port every time

    def feed(self):                                                             # The source
        self.start("source", sys.executable, "-B", HERE / "source.py",          # The standard library will do
                   "--port", self.source, "--rate", 100000,                     # Ten seconds of rows without the failures
                   "--count", self.rows)                                        # Then it is quiet

    def check(self, name):                                                      # A subscriber that compares
        self.start(name, self.l, HERE / "check.q", "-q", self.tick,             # No port of its own
                   self.rows, LIMIT - 10)                                       # It gives up before this test does

    def run(self):                                                              # The story
        self.end = time.monotonic() + LIMIT                                     # Building isn't counted
        pathlib.Path(self.work, "tick.log").write_bytes(b"short")               # Less than an empty log has
        self.tickerplant()                                                      # Begins a new log in its place
        self.feed()                                                             # Waits for its client
        self.check("check")                                                     # Sees the rows live
        self.start("feed", *self.handler)                                       # Rows flow from here on
        self.wait("feed", "rows/s", 2)                                          # Two seconds of the normal case
        self.stop("tick", signal.SIGKILL)                                       # With rows under way
        time.sleep(1.2)                                                         # The handler and check.q try to connect
        self.tickerplant()                                                      # Reads its log again
        self.wait("feed", "tickerplant has rows", 2)                            # The handler is back
        time.sleep(1)                                                           # Rows flow again
        self.stop("source", signal.SIGKILL)                                     # In the middle of a record, perhaps
        time.sleep(1.2)                                                         # Longer than several pauses
        self.feed()                                                             # Knows nothing of the time before
        time.sleep(1.5)                                                         # Rows flow once more
        self.stop("feed", signal.SIGKILL)                                       # The handler keeps no state of its own
        self.start("feed", *self.handler)                                       # So this one goes on where the other was
        self.wait("feed", "tickerplant has rows", 3)                            # It has asked
        time.sleep(1)                                                           # And sent
        status = self.stop("feed", signal.SIGTERM)                              # A clean stop while rows come in
        said = re.findall(r"rows up to (\d+) have arrived", self.text("feed"))  # Its last line
        good = status == 0 and len(said) == 1 and 0 < int(said[0]) < self.rows  # Not at the end of the rows
        print("  ok  " if good else "  FAIL", "SIGTERM: status", status,        # Printed like check.q's lines
              "after row", said)                                                # The row to go on from
        self.start("feed", *self.handler)                                       # The rest
        self.wait("check", "check: ")                                           # It has all rows, or time is up
        good &= self.running.pop("check").wait(15) == 0                         # Its verdict
        self.check("again")                                                     # The whole log, read by a new subscriber
        self.wait("again", "check: ")                                           # This is quick
        good &= self.running.pop("again").wait(15) == 0                         # The same rows
        status = self.stop("feed", signal.SIGINT)                               # As Ctrl-C does
        print("  ok  " if status == 0 else "  FAIL", "SIGINT: status", status)  # Nothing was left to send
        print(self.text("check") + self.text("again"), end="")                  # One line for each comparison
        return good and status == 0                                             # All of it

    def short(self, what, host, address, part, faults, say="", lost=False):     # lost: the handler must give up
        six = ":" in address[0]                                                 # An IPv6 address has colons
        kind = socket.AF_INET6 if six else socket.AF_INET                       # The socket must be of its family
        with socket.create_server(address[:2], family=kind) as s:               # On the port that the system gives
            work, self.work = self.work, tempfile.mkdtemp(dir=self.work)        # A new log
            self.rows, self.out = SHORT, {}                                     # And new output files
            self.connect(host, s.getsockname()[1])                              # The handler finds it by this name
            threading.Thread(target=faulty, args=(s, part, faults),             # Serves one connection after the other
                             daemon=True).start()                               # Ends with the test at the latest
            self.tickerplant()                                                  # The usual one
            self.start("feed", *self.handler)                                   # Must get over each fault
            if lost:                                                            # A row is gone for good
                good = self.gives_up()                                          # Not another attempt
            else:                                                               # The source mends its ways
                self.start("check", self.l, HERE / "check.q", "-q",             # Every row, once
                           self.tick, SHORT, 12)                                # More than any of these runs needs
                self.wait("check", "check: ")                                   # All rows, or time is up
                good = self.running.pop("check").wait(15) == 0                  # Its verdict
                good &= self.stop("feed", signal.SIGTERM) == 0                  # All is acknowledged
            good &= self.text("feed").count(say) == 1 if say else good          # Said once, with the row's number
            self.stop("tick", signal.SIGKILL)                                   # The next run has its own
            self.work = work                                                    # The folder of the whole test
        print("  ok  " if good else "  FAIL", what)                             # One line a run
        if not good:                                                            # Its files are gone at the end
            print(*map(self.text, self.out), sep="\n")                          # So show them now
        return good                                                             # main() needs all three

    def gives_up(self):                                                         # Whether the handler ends by itself with status 1
        try:                                                                    # It should be quick
            return self.running["feed"].wait(5) == 1                            # A person is needed
        except subprocess.TimeoutExpired:                                       # It asks again and again
            return False                                                        # That would hide the loss
        finally:                                                                # In both cases
            self.stop("feed", signal.SIGKILL)                                   # No longer needed

    def numbers(self):                                                          # Eight sources whose numbers are wrong
        def beat(n):                                                            # A heartbeat after row n
            return REC.pack(b"H", b"", n, 0, 0, 0, 0, 0)                        # As source.py sends it

        def rows(first, count):                                                 # Good rows, but not the ones asked for
            return bytes(records(first, count))                                 # Joined to others below

        gone = "the source has no row 1 any more"                               # The end: status 1
        jump = "the numbers jump after row"                                     # Asks again and gets all
        cells = [                                                               # What it does, the row asked for, its bytes, what is said
            ("row 500 first", 1, rows(500, 10), gone),                          # It began later than asked
            ("heartbeat 499 first", 1, beat(499), gone),                        # The same, from a quiet source
            ("heartbeat 499, row 500", 1, beat(499) + rows(500, 3), gone),      # The first record decides
            ("heartbeat 0, row 2", 1, beat(0) + rows(2, 3), f"{jump} 0;"),      # A right start, then a hole
            ("five rows, row 9", 1, rows(1, 5) + rows(9, 3), f"{jump} 5;"),     # The five are kept
            ("row 1, heartbeat 4", 1, rows(1, 1) + beat(4), f"{jump} 1;"),      # One good row is enough to go on
            ("heartbeat 40", 100, beat(40), f"{jump} 99;"),                     # An older source than before
            ("rows from 40", 100, rows(40, 200), f"{jump} 99;")]                # The same with rows
        good = True                                                             # Until one fails
        for what, ask, data, say in cells:                                      # A new log for each
            start = ["end"] if ask > 1 else []                                  # 99 good rows come first
            then = [data] * 9 if say == gone else [data] + [""] * 9             # Lost for good, or good again
            good &= self.short(f"asked for row {ask}: {what}", "127.0.0.1",     # The line of output
                               ("127.0.0.1", 0), 99, start + then, say,         # A port that the system gives
                               say == gone)                                     # Give up or go on
        return good                                                             # All eight

    def faults(self):                                                           # Three things that a source may do
        self.clear()                                                            # The long run's tickerplant and source
        here = "127.0.0.1", 0                                                   # A port that the system gives
        good = self.short("a source that breaks off in every batch", here[0],   # Rows must move on all the same
                          here, 1500, ["end", "half", "twice", "hole"] * 9)     # In turn, one a connection
        last = socket.getaddrinfo("localhost", 0, type=socket.SOCK_STREAM)[-1]  # Only one address may answer: the last
        good &= self.short(f"localhost, which here is at last {last[4][0]}",    # Often after ::1
                           "localhost", last[4], SHORT, [""] * 9)               # A good source otherwise
        return good & self.short("a record of an unknown kind", here[0], here,  # Not lost, not taken for a quote
                                 5000, ["kind"] + [""] * 9,                     # Good when it is asked again
                                 "row 5001 is of unknown kind 0x58")            # X


def main(lang, rows="1000000"):                                                 # One language a run
    with tempfile.TemporaryDirectory(prefix="feed") as work:                    # Removed at the end
        test = Test(lang, int(rows), work)                                      # Builds
        good = False                                                            # Until the end is reached
        try:                                                                    # Any failure must end the programs too
            good = test.run() & test.faults() & test.numbers()                  # True if every check passed
        finally:                                                                # Also after Ctrl-C
            test.clear()                                                        # Those that still run
            if not good:                                                        # Show what everybody said
                for name in test.out:                                           # In the order of their start
                    print(f"--- {name}\n{test.text(name)}")                     # All of it
    print(f"test {lang}:", "PASS" if good else "FAIL")                          # The last line
    return 0 if good else 1                                                     # For a script


if __name__ == "__main__":                                                      # test.py LANGUAGE [ROWS]
    if not 2 <= len(sys.argv) <= 3 or sys.argv[1] not in (                      # Say how it is used
            "c", "rust", "python", "lpy"):                                      # The four handlers
        sys.exit("use: test.py c|rust|python|lpy [ROWS]")                       # Status 1
    sys.exit(main(*sys.argv[1:]))                                               # 0 for a pass
