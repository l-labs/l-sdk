# What must not end the process: a thread that is inside L at Python's exit,
# a stop from a destructor, a sequence that lies about its length, memory
# that the system refuses. Run it
# with an installed wheel, not from ffi/python:
#   python ffi/python/tests/test_life.py
# No server is needed. Without NumPy or pyarrow the tests that need them are
# skipped. The exit went wrong on Linux only: elsewhere its test passes with
# the old code as well.
import importlib.metadata                                                       # the files of the installed wheel
import importlib.util                                                           # whether a library is there
import os                                                                       # pipes for the watches
import queue                                                                    # a port, from one thread to another
import resource                                                                 # the limit of a program's memory
import signal                                                                   # what a wait has to live with
import subprocess                                                               # an exit can only be watched from outside
import sys                                                                      # the interpreter that runs the tests
import threading                                                                # drops a handle away from its owner
import time                                                                     # lets the thread get into L
import unittest                                                                 # no other test package is needed
from concurrent.futures import ThreadPoolExecutor                               # a thread that goes on after its context

import l                                                                        # l-client or l-native, whichever is installed

HAS = [importlib.util.find_spec(x) for x in ("numpy", "pyarrow")]               # None for one that isn't installed
NUMPY = unittest.skipUnless(HAS[0], "needs NumPy")                              # for a test with arrays
ARROW = unittest.skipUnless(all(HAS), "needs NumPy and pyarrow")                # for one with Arrow's as well
PLACES = "call", "fail", "main", "items", "arrow", "watch", "drop"              # where a thread can be when Python ends


def daemon(how):                                                                # the whole program of a child process
    inside, turns = threading.Event(), [0]                                      # set when the first call is about to begin
    def slow(*_, k=50):                                                         # Python code of some length
        for _ in range(k): time.sleep(0); turns[0] += 1                         # gives the GIL away and asks for it, as any reading does

    def call(ctx):                                                              # goes into L and comes back
        try: ctx.open(l.TCP, "127.0.0.1", 1)                                    # nobody listens on port 1
        except l.Error: pass                                                    # refused at once

    def fail(ctx):                                                              # a poller whose calls are all refused
        try: ctx.atom(999, 1)                                                   # no such type: each error is made in Python
        except l.Error: pass                                                    # the thread goes on at once

    def items(ctx):                                                             # a generator that takes its time
        one = ctx.atom(l.I64, 1)                                                # an item for a list
        ctx.list(slow(k=1) or one for _ in range(50))                           # of handles
        ctx.array(l.I64, (slow(k=1) or 1 for _ in range(50)))                   # of numbers
        ctx.table((slow(k=1) or (str(i), ctx.array(l.I64, [i]))                 # and of a table's columns
                   for i in range(50)))                                         # each is asked for between calls of L

    def arrow(ctx):                                                             # pyarrow is C code that lets the lock go
        l.to_arrow(ctx.array(l.SYM, ["a", "b"] * 5000))                         # and takes it back, below our frames
        time.sleep(.0001)                                                       # pyarrow lets it go so briefly that others can wait for seconds

    def drop(ctx):                                                              # a watch whose function has a destructor
        class Call:                                                             # owned by the watch alone
            def __call__(self, *_): pass                                        # never called: nothing is written
            def __del__(self): slow()                                           # runs when L lets go of it
        r, w = os.pipe()                                                        # the watch closes r
        ctx.open(l.WATCH, fd=r, watch=Call()).close(); os.close(w)              # by hand, on the owner

    main = l.start(l.CLIENT) if how == "main" else None                         # a context that ends with the program
    def work():                                                                 # never ends by itself
        embed = how in ("watch", "drop")                                        # only one of the wheels can embed
        ctx = main or l.start(l.EMBED if embed else l.CLIENT)                   # this thread owns it, unless it is the main one's
        step = {"call": call, "fail": fail, "items": items, "drop": drop,       # what goes in and out of L
                "main": lambda c: (call(c), fail(c)), "arrow": arrow}           # l.WrongThread, both times
        step = step.get(how)                                                    # one round, but for a watch's callback
        if how == "watch":                                                      # L calls Python, all the time
            r, w = os.pipe(); os.write(w, b"x")                                 # never read, so it fires again and again
            feed = ctx.open(l.WATCH, fd=r, watch=slow)                          # with a call that takes its time
            step = lambda _: feed.recv()                                        # waits in L
        inside.set()                                                            # the main thread may end now
        while True: step(ctx)                                                   # in and out of L
    threading.Thread(target=work, daemon=True).start()                          # Python doesn't wait for it at the exit
    inside.wait(); time.sleep(.2 if how in PLACES[:3] else .05)                 # let it get going
    print("end")                                                                # the last line of the program
def refused(name, left):                                                        # a child process: too little memory for a copy
    import numpy, pyarrow                                                       # loaded before the limit, for the conversions
    ctx, n = l.start(), 2_000_000                                               # a list of so many takes 16 MB
    soft, hard = resource.getrlimit(resource.RLIMIT_AS)                         # what the program began with
    many = map("n%07d".__mod__, range(n)) if name == "each" else ["ab"] * n     # all different, or all the same
    names, ints = ctx.array(l.SYM, many), [7] * n                               # made while there is room
    text = "a" * (n * 20)                                                       # one string of 40 MB
    call = {"to_py": lambda: l.to_py(names),                                    # a list of names
            "each": lambda: l.to_py(names),                                     # a str for each, 100 MB
            "to_arrow": lambda: l.to_arrow(names),                              # offsets and text
            "read": lambda: ctx.read(names, 0, l.SYM, n),                       # a list of bytes
            "ints": lambda: ctx.array(l.I64, ints),                             # gathered into lanes
            "names": lambda: ctx.array(l.SYM, ["ab"] * n),                      # and their addresses
            "text": lambda: ctx.array(l.SYM, [text])}[name]                     # one name, as bytes
    with open("/proc/self/statm") as file:                                      # what the process has now
        size = int(file.read().split()[0]) * resource.getpagesize()             # its address space, in bytes
    limit = size + (int(left) << 20)                                            # left: megabytes
    resource.setrlimit(resource.RLIMIT_AS, (limit, hard))                       # as ulimit -v does, but it can be taken back
    try: call(); said = "made"                                                  # there was enough
    except Exception as e: said = type(e).__name__                              # a panic isn't an Exception: it ends the program
    resource.setrlimit(resource.RLIMIT_AS, (soft, hard))                        # for the next line
    print(said, l.to_py(ctx.atom(l.I64, 7)))                                    # L still answers
def raising(name):                                                              # a child process: what a watch raises
    ctx, (r, w) = l.start(l.EMBED), os.pipe()                                   # L prints on the standard streams
    def fire(*_): raise getattr(l, name)(l.Status[name.upper()], "told")        # as a call of another connection would
    feed = ctx.open(l.WATCH, fd=r, watch=fire); os.write(w, b"x")               # one byte, so it is readable
    for _ in range(2):                                                          # the second shows a watch that goes on
        try: feed.recv(200)                                                     # L calls fire in here
        except l.Closed: return print("ended")                                  # the end that SDK.md promises
    print("goes on")                                                            # fire was called again
def serve(port, over):                                                          # an L for clients, in a thread: handlers run in the main one
    with l.start(l.EMBED, workers=1) as ctx, ctx.open(l.HOST) as host:          # this thread owns it
        host.eval("\\p 127.0.0.1:0W"); r, w = os.pipe()                         # any free port, for this machine only
        host.eval("back:{(neg .z.w)x;}")                                        # sends its argument back
        port.put(host.query('system"p"'))                                       # the port that it took
        with ctx.open(l.WATCH, fd=r, watch=lambda *_: None) as loop:            # for L's loop: nothing is ever written
            while not over.is_set(): loop.recv(50)                              # answers the client in here
        os.close(w)                                                             # the watch has closed r
def signalled(name):                                                            # a child process: what a signal does to a wait
    port, over, told = queue.Queue(), threading.Event(), []                     # for serve, and whether once has raised
    def every(handler, seconds=.02):                                            # as often as a busy timer
        signal.signal(signal.SIGALRM, handler)                                  # it runs in this thread, between two calls of L
        signal.setitimer(signal.ITIMER_REAL, seconds, seconds)                  # 0 ends it
    def once(*_):                                                               # raises, as Python's own handler of Ctrl-C does
        if not told: told.append(1); raise RuntimeError("told")                 # the first time only: the timer goes on
    def late():                                                                 # a signal that ends no wait: another thread takes it
        signal.signal(signal.SIGUSR1, once)                                     # its handler still runs in the main thread
        other = threading.Thread(target=threading.Event().wait, daemon=True)    # does nothing else
        other.start(); take = other.ident, signal.SIGUSR1                       # to this thread alone
        threading.Timer(.3, signal.pthread_kill, take).start()                  # the main thread waits in L by then
    def ended(call, begin=lambda: every(once)):                                 # a wait that once has to end
        begun = time.monotonic(); told.clear()                                  # once may raise again
        try: begin(); call(); print("went on")                                  # long before the call is over, or the exception was lost
        except RuntimeError as e:                                               # it came through L
            print(e, time.monotonic() - begun < 9, type(e.__cause__).__name__)  # in time, and with what it did to the connection
        every(signal.SIG_IGN, 0)                                                # quiet again
    ctx = l.start(l.EMBED if name == "watch" else l.CLIENT)                     # L starts once in a process: here, or in serve
    if name == "watch":                                                         # L's loop, in this thread
        r, w = os.pipe()                                                        # the watch closes r
        def read(ctx, host, fd): os.read(fd, 1)                                 # takes the byte; None goes on
        conn = ctx.open(l.WATCH, fd=r, watch=read)                              # whose recv runs the loop
        def message(): os.write(w, b"x"); return conn.recv(9000)                # True: the watch was called
    else:                                                                       # a client of L
        threading.Thread(target=serve, args=(port, over), daemon=True).start()  # over ends it
        where = l.TCP, "127.0.0.1", port.get(timeout=30)                        # there it listens
        conn, strict = ctx.open(*where), ctx.open(*where, flags=l.INTERRUPT)    # signals end the reply waits of the second
        def message():                                                          # there and back
            conn.send("back", ctx.atom(l.BOOL, True))                           # no reply, but a message
            return l.to_py(conn.recv(9000))                                     # True, as from the watch
    ticks = []; every(lambda *_: ticks.append(1)); begun = time.monotonic()     # a handler that only counts
    try: got = conn.recv(500)                                                   # nothing comes
    except l.Timeout: got = False                                               # how a connection says so
    took = time.monotonic() - begun; every(signal.SIG_IGN, 0)                   # all of the 500 ms, and no more
    print(got, .45 < took < 5, len(ticks) > 5)                                  # the handler ran meanwhile, not only at the end
    ended(lambda: conn.recv(20000))                                             # without a limit it is the same
    ended(lambda: conn.recv(20000), late)                                       # seen between two passes, not when the 20 s are over
    print(message())                                                            # the connection goes on
    if name == "watch": return                                                  # it has no replies to wait for
    slow = "{t:.z.p+0D00:00:01;while[.z.p<t];7}[]"                              # a query of a second
    every(lambda *_: ticks.append(1)); print(conn.query(slow))                  # goes on through 50 signals
    ended(lambda: strict.eval(slow))                                            # l.Closed is the cause
    try: strict.eval("1")                                                       # what INTERRUPT costs
    except l.Closed: print("closed")                                            # a late reply must not be taken for the next one
    over.set()                                                                  # the thread ends its L
class Rows(list):                                                               # holds one item
    size = 0                                                                    # and says that it holds so many
    def __len__(self): return self.size                                         # list's own iterator does not ask


class LifeTest(unittest.TestCase):                                              # each ended the process before
    def ends(self, *hows):                                                      # programs that end while a thread is in L
        for how in hows * 8:                                                    # where the thread is at that moment is chance
            run = subprocess.run([sys.executable, __file__, how],               # this file, as the program above
                      timeout=60, capture_output=True, text=True)               # a hang fails too, a crash is a negative code
            self.assertEqual((run.returncode, run.stdout, run.stderr),          # nothing on stderr: no panic, no abort
                             (0, "end\n", ""))                                  # the program ended by itself
    def test_exit_with_a_thread_in_l(self):                                     # Python stops the thread as it comes back from L
        self.ends("call", "fail", "main", "items",                              # by itself, and in a generator
                  *["watch", "drop"] * (l.PROVIDER == "embed"))                 # in a callback, and in a destructor
    @ARROW                                                                      # the thread converts to Arrow
    def test_exit_with_a_thread_in_arrow(self):                                 # or as it comes back from pyarrow
        self.ends("arrow")                                                      # whose frames are C++

    def watch(self, ctx, call=None):                                            # a watch whose end calls stop, or call
        said = []                                                               # what stop answered in the destructor

        class State:                                                            # owned by the callback alone
            def __del__(self):                                                  # runs when L lets go of the callback
                try: said.append((call or ctx.stop)())                          # None is a stop: here only of what has stopped
                except l.Error as e: said.append(type(e))                       # l.Busy while a call runs

        def make(state): return lambda *_: state                                # no other reference is left
        r, w = os.pipe()                                                        # nothing is ever written
        self.addCleanup(os.close, w)                                            # the watch owns only r
        return ctx.open(l.WATCH, fd=r, watch=make(State())), said               # the caller decides how it ends

    def test_stop_from_a_destructor(self):                                      # one context: an embedded L stops once
        try: ctx = l.start(l.EMBED)                                             # a watch needs the interpreter
        except l.Unsupported: self.skipTest("l-client has no watches")          # the other wheel
        for end in (lambda box: box[0].close(), list.clear):                    # by hand, or with the last reference
            watch, said = self.watch(ctx)                                       # made and ended on the owner
            box = [watch]; del watch                                            # the only reference to it
            end(box); box.clear()                                               # the destructor runs inside
            self.assertEqual(said, [l.Busy])                                    # the context outlives the call
        value, (other, _) = ctx.atom(l.I64, 7), self.watch(ctx)                 # for info, and for close
        late = [self.watch(ctx, call) for call in                               # still open when L stops
                (None, lambda: ctx.atom(l.I64, 1), lambda: ctx.info(value))]    # their destructors run in the middle of it
        for call in (lambda: ctx.atom(l.I64, 1), lambda: ctx.info(value),       # the owner's next call frees the queue
                     other.close, ctx.stop):                                    # and goes on, a stop too
            watch, said = self.watch(ctx)                                       # made here, on the owner
            box = [watch]; del watch                                            # the only reference to it
            drop = threading.Thread(target=box.clear)                           # not the owner: the watch is queued
            drop.start(); drop.join()                                           # nothing has been freed yet
            self.assertEqual(said, [])                                          # so nobody has called stop
            call()                                                              # no error comes back
            self.assertEqual(said, [l.Busy])                                    # refused, once
        with self.assertRaises(l.Closed): ctx.atom(l.I64, 1)                    # only the stop by hand went through
        self.assertEqual([said for _, said in late],                            # L was already closed to each of them
                         [[None], [l.Closed], [l.Closed]])                      # never l.WrongThread, read from freed memory
    def test_raised_in_a_watch(self):                                           # two of the errors were read as an answer
        if l.PROVIDER != "embed": self.skipTest("l-client has no watches")      # the other wheel
        for name in ("Closed", "Again", "Timeout"):                             # a quiet end, no end, and as it should be
            run = subprocess.run([sys.executable, __file__, "raise", name],     # L writes past sys.stdout
                                 timeout=60, capture_output=True, text=True)    # so from outside
            with self.subTest(raised=name):                                     # each by itself
                self.assertIn("ended", run.stdout)                              # no callback after its exception
                self.assertIn("told", run.stdout + run.stderr)                  # and the user can read why
    @unittest.skipUnless(l.PROVIDER == "embed", "l-client has no L to ask")     # a client needs a server, a watch L's loop
    def test_signal_in_a_wait(self):                                            # signals once made a wait longer, or were seen only at its end
        told = "told True NoneType\n"                                           # the exception came, and in time
        quiet = f"False True True\n{told}{told}True\n"                          # the time kept, two signals, the next message
        reply = "7\ntold True Closed\nclosed\n"                                 # a reply wait goes on, but with INTERRUPT
        for name, want in ("watch", quiet), ("client", quiet + reply):          # in L's loop, and on a connection
            with self.subTest(wait=name):                                       # each by itself, also when one hangs
                run = subprocess.run([sys.executable, __file__, "signal",       # the main thread of a program
                    name], timeout=60, capture_output=True, text=True)          # a wait that never ends is red too
                self.assertEqual((run.returncode, run.stdout, run.stderr),      # nothing on stderr
                                 (0, want, ""))                                 # as SDK.md says under Waits and signals
    @unittest.skipUnless(sys.platform == "linux", "it reads /proc")             # macOS has none
    @NUMPY                                                                      # the array is NumPy's
    def test_array_of_a_worker(self):                                           # each array stayed until the program ended
        import numpy as np                                                      # the arrays of a worker
        def fetch():                                                            # the worker owns the context
            with l.start() as ctx:                                              # which ends before the array does
                return l.to_numpy(ctx.array(l.F64, ones))                       # L's own memory, not a copy
        def left():                                                             # the same without a stop
            ctx = l.start(); return l.to_numpy(ctx.array(l.F64, ones))          # its last holder is the array
        def size():                                                             # what the process holds now, in MB
            with open("/proc/self/statm") as file:                              # pages: the second number is what is resident
                pages = int(file.read().split()[1])                             # all else is only address space
            return pages * resource.getpagesize() >> 20                         # a page has 4 KB on most machines
        ones = np.ones(1_000_000)                                               # 8 MB
        with ThreadPoolExecutor(1) as pool:                                     # one worker, for all rounds
            for work in (fetch, left):                                          # both ways out of a context
                for turn in range(33):                                          # the first three fill what is kept for reuse
                    array = pool.submit(work).result()                          # this thread now holds the array
                    self.assertEqual(array[-1], 1); del array                   # and lets it go, away from its owner
                    if turn == 2: before = size()                               # 30 arrays more are 240 MB
                self.assertLess(size() - before, 60, work.__name__)             # freed at the next l.start
    def test_last_holder_elsewhere(self):                                       # a context that no value holds any more
        def empty(ctx):                                                         # a value that was dropped by hand
            val = ctx.atom(l.I64, 1); ctx.drop(val); return val                 # it still names its context
        with ThreadPoolExecutor(1) as pool:                                     # the owner of all of them
            keep = pool.submit(l.start).result()                                # a context to ask, and to call
            one = pool.submit(keep.atom, l.I64, 1).result()                     # a value to ask it for
            for make in (l.start, lambda: empty(l.start())):                    # the context itself, or an empty value of it
                last = pool.submit(make).result()                               # the only reference is here
                self.assertEqual(keep._pending, 0); del last                    # and goes, on this thread
                self.assertEqual(keep._pending, 1)                              # left for the owner
                pool.submit(lambda: keep.info(one) and None).result()           # which calls another context
                self.assertEqual(keep._pending, 0)                              # and has ended this one
            pool.submit(keep.stop).result()                                     # by its owner
    @unittest.skipUnless(sys.platform == "linux", "Linux has the limit")        # macOS ignores it, and has no /proc
    @ARROW                                                                      # the child loads both
    def test_refused_memory(self):                                              # a Rust vector without memory ends the process
        for name, left in (("to_py", 4), ("to_py", 10), ("to_arrow", 18),       # MB: each ended the process, or raised
                           ("to_arrow", 34), ("read", 34), ("ints", 4),         # what except Exception doesn't catch
                           ("ints", 26), ("names", 34), ("text", 10),           # with more of it L itself comes to its end
                           ("each", 20), ("each", 40), ("each", 90)):           # some of the names are made by then
            run = subprocess.run([sys.executable, __file__, name, str(left)],   # so in a child of its own
                                 timeout=60, capture_output=True, text=True)    # each takes half a second
            with self.subTest(call=name, left=left):                            # all of them, even if one is red
                self.assertEqual((run.returncode, run.stdout, run.stderr),      # -6 was the abort
                                 (0, "MemoryError 7\n", ""))                    # the error that Python has for it
    def test_list_of_any_iterable(self):                                        # the items are counted, not believed
        with l.start() as ctx:                                                  # l_list needs no server
            one = ctx.atom(l.I64, 1)                                            # used again and again: list only borrows
            for size in (0, 10**12, 2**62):                                     # too few, more than memory, more than a size
                rows = Rows([one]); rows.size = size                            # one item in truth
                self.assertEqual(ctx.info(ctx.list(rows)).len, 1)               # what the iterator gave
            self.assertEqual(ctx.info(ctx.list(iter([one] * 3))).len, 3)        # an iterator has no length at all
            self.assertEqual(ctx.info(ctx.list([])).len, 0)                     # an empty list stays one
            with self.assertRaises(TypeError): ctx.list([one, 1])               # a plain number is no l.Val
            with self.assertRaises(TypeError): ctx.list(5)                      # nor can it be iterated
    def test_wheel_holds_its_licences(self):                                    # what pip has put beside the package
        name = "l-client" if l.PROVIDER == "client" else "l-native"             # the two wheels hold the same package
        try: files = importlib.metadata.files(name)                             # as the wheel lists them
        except importlib.metadata.PackageNotFoundError:                         # l comes from a folder
            self.skipTest("not installed from a wheel")                         # nothing to look at
        texts = {f.name: f.read_text() for f in files if f.suffix != ".so"      # the library names its sources, as any does
                 and ".dist-info" in f.parts[0]}                                # what describes the wheel
        self.assertIn("All Rights Reserved", texts["LICENSE"])                  # our own terms
        self.assertIn("pyo3 0.", texts["NOTICE"])                               # and those of the crates inside
        for file, text in texts.items():                                        # one by one, for the name in the error
            if file != "direct_url.json":                                       # written by pip, on this machine
                self.assertNotRegex(text, "/(home|Users|w|root)/", file)        # where it was built is nobody's business


if __name__ == "__main__":                                                      # as the first lines say
    if sys.argv[1:] and sys.argv[1] in PLACES: daemon(sys.argv[1])              # started by test_exit_with_a_thread_in_l
    elif sys.argv[1:2] == ["raise"]: raising(sys.argv[2])                       # by test_raised_in_a_watch
    elif sys.argv[1:2] == ["signal"]: signalled(sys.argv[2])                    # by test_signal_in_a_wait
    elif len(sys.argv) == 3: refused(*sys.argv[1:])                             # by test_refused_memory
    else: unittest.main()                                                       # a red test sets the return code
