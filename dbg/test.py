#!/usr/bin/env python3
# Tests of the debugger's guide, README.md beside this file.
#
#     python3 test.py [transcripts|port|neovim ...]
#
# transcripts  each session of the page runs on a terminal and must look the same
# port         what the page says of an editor, asked over the debug port
# neovim       the page's configuration, with the plugin nvim-dap
#
# L names the program, else l on the PATH. The part neovim needs nvim on the PATH
# and the folder of nvim-dap in NVIM_DAP; else it is skipped by name. Exit status:
# 0, 1 for a failure, or 77 if nothing ran.
import atexit                                                                   # the copies go at the end
import contextlib                                                               # programs end with their test
import fcntl                                                                    # sets a terminal's width
import json                                                                     # the port's messages
import os                                                                       # terminals and the environment
import pathlib                                                                  # the page and its example
import pty                                                                      # a terminal for L
import re                                                                       # transcripts, and L's port
import select                                                                   # waits for output
import shutil                                                                   # looks for programs
import socket                                                                   # an editor's side of the port
import struct                                                                   # a terminal's size as bytes
import subprocess                                                               # L and Neovim
import sys                                                                      # arguments and exit status
import tempfile                                                                 # the programs run in a copy
import termios                                                                  # the name of that setting
import time                                                                     # no wait without an end

HERE = pathlib.Path(__file__).resolve().parent                                  # dbg
PAGE = (HERE / "README.md").read_text()                                         # what is tested
L = shutil.which(os.environ.get("L", "l"))                                      # the program under test
ENV = dict(os.environ, TERM="xterm", NO_COLOR="1",                              # plain text
           QINIT="/dev/null")                                                   # no start-up file of the user
MOVE = re.compile(rb"(\x1b\[[0-9;?]*[A-Za-z]|\r|\n)")                           # what moves the cursor
CPUS = len(os.sched_getaffinity(0)) if hasattr(                                 # the processors that L may use
    os, "sched_getaffinity") else os.cpu_count()                                # with one or two, peach runs on the main thread
bad = []                                                                        # the checks that failed


def check(what, ok, seen=""):                                                   # one line for each check
    print(("ok    " if ok else "FAIL  ") + what + ("" if ok else f": {seen}"))  # and what came instead
    if not ok:                                                                  # remember it
        bad.append(what)                                                        # for the exit status


def folder():                                                                   # the page's programs in a folder of their own
    path = pathlib.Path(tempfile.mkdtemp()).resolve()                           # as L will name it
    atexit.register(shutil.rmtree, path, True)                                  # with the core files that L wrote there
    example = HERE / "vscode" / "examples" / "fills.q"                          # the main one
    shutil.copy(example, path)                                                  # nothing is written beside the original
    for text, name in re.findall(r"^```q\n(/ (\w+\.q): .*?)^```", PAGE,         # as the page shows them
                                 re.M | re.S):                                  # the others name themselves
        (path / name).write_text(text)                                          # in their first line
    return path                                                                 # tests may write there


def screen(data):                                                               # the text that a terminal shows
    rows, row, col = [bytearray()], 0, 0                                        # and where the cursor is
    for part in MOVE.split(data):                                               # text and movements in turn
        size = re.fullmatch(rb"\x1b\[(\d+)[A-D]", part)                         # how far it moves
        step = int(size[1]) if size else 1                                      # one if it doesn't say
        kind = part[-1:] if part[:1] == b"\x1b" else b""                        # the movement
        if part == b"\n" or kind == b"B":                                       # down
            row += step                                                         # a new line is one
            col = 0 if part == b"\n" else col                                   # and begins at the left
        elif part == b"\r":                                                     # back to the left
            col = 0                                                             # the same row
        elif kind == b"A":                                                      # up
            row = max(0, row - step)                                            # not above the first
        elif kind in (b"C", b"D"):                                              # right, left
            col = max(0, col + (step if kind == b"C" else -step))               # not past 0
        elif kind in (b"J", b"K"):                                              # erases what follows
            del rows[row][col:]                                                 # in this row
            if kind == b"J":                                                    # and below it
                del rows[row + 1:]                                              # all other rows
        elif not kind:                                                          # text
            line = rows[row]                                                    # it overwrites
            line += b" " * (col - len(line))                                    # up to the cursor
            line[col:col + len(part)] = part                                    # from there on
            col += len(part)                                                    # the cursor follows
        rows += [bytearray() for _ in range(row + 1 - len(rows))]               # new rows
    return "\n".join(bytes(r).decode("utf-8", "replace") for r in rows)         # L writes UTF-8


def tidy(text):                                                                 # as the page shows it
    lines = []                                                                  # without the comments beside the code
    for line in text.split("\n"):                                               # and their underlines
        line = re.sub(r" {3,}(/ .*|…)$", "", line).rstrip()                     # cut or whole
        if lines and re.fullmatch(r" +\^+", line):                              # an underline
            line = line[:len(lines[-1])]                                        # as long as the code above it
        lines.append(line)                                                      # one after the other
    return re.sub(r"\b(rc=|refs )\d+", r"\1N", "\n".join(lines))                # may vary


def play(command, inputs, where):                                               # a session on a terminal
    ours, theirs = pty.openpty()                                                # both its ends
    size = struct.pack("HHHH", 50, 200, 0, 0)                                   # wide enough for each line
    fcntl.ioctl(theirs, termios.TIOCSWINSZ, size)                               # before L asks for it
    prog = subprocess.Popen([L, *command.split()], cwd=where, env=ENV,          # a program of its own
                            stdin=theirs, stdout=theirs, stderr=theirs,         # all three on it
                            start_new_session=True)                             # Ctrl-C stays here
    os.close(theirs)                                                            # only L holds it now
    data = b""                                                                  # all that L wrote

    def wait():                                                                 # until it asks for the next line
        nonlocal data                                                           # grows here
        old, end = len(data), time.time() + 20                                  # a busy machine is slow
        while time.time() < end:                                                # then the comparison fails
            if select.select([ours], [], [], 0.3)[0]:                           # something came
                try:                                                            # Linux says it with an error
                    more = os.read(ours, 65536)                                 # what there is
                except OSError:                                                 # L has ended
                    return                                                      # no more output
                if not more:                                                    # macOS says it with nothing
                    return                                                      # nothing follows
                data += more                                                    # and look again
            elif prog.poll() is not None:                                       # ended without a word
                return                                                          # nothing follows
            elif len(data) > old and re.search(r"l>\)* ?$",                     # it has to be the last text
                                               screen(data)):                   # a prompt
                return                                                          # L waits
    wait()                                                                      # for the first prompt
    for line in inputs:                                                         # as a user types them
        if prog.poll() is None:                                                 # unless it ended
            os.write(ours, line.encode() + b"\r")                               # Enter
            wait()                                                              # for the answer
    prog.kill()                                                                 # most sessions stop halfway
    prog.wait()                                                                 # leave nothing behind
    os.close(ours)                                                              # the terminal too
    return tidy(screen(data)).strip("\n") + "\n"                                # one line end


def transcripts():                                                              # every session of the page
    where = folder()                                                            # all of them share it
    blocks = re.findall(r"^```text\n\$ l (.*?)\n(.*?)^```", PAGE,               # the command and what follows
                        re.M | re.S)                                            # a session begins with its command
    check("the page has sessions", len(blocks) > 10, len(blocks))               # not none
    for number, (command, text) in enumerate(blocks, 1):                        # in their order
        if "-s 4" in command and CPUS < 3:                                      # what it shows needs other threads
            print(f"skip  session {number}: {CPUS} processors")                 # the reason beside it
            continue                                                            # on to the next session
        inputs = re.findall(r"^l>\)*(.*)$", text, re.M)                         # after each prompt
        seen = play(command, inputs, where)                                     # what L does today
        seen = re.sub(r"^l>\)*\n?\Z", "", seen, flags=re.M)                     # the last prompt
        want = "".join("(?:.*\n)*?" if line == "..." else                       # a pattern of the whole session
                       re.escape(line) + "\n"                                   # other lines as they are
                       for line in tidy(text).splitlines())                     # ... is any text
        check(f"session {number}: l {command} | {' | '.join(inputs)}",          # the session in short
              re.fullmatch(want, seen), "\n" + seen)                            # show it all


@contextlib.contextmanager                                                      # for `with`
def program(name, *more, where=None):                                           # a program with a debug port
    prog = subprocess.Popen([L, name, "-q", *more, "-e", "127.0.0.1:0"],        # 0: any free port
                            cwd=where or folder(), env=ENV, stdin=-1,           # its input stays open
                            stdout=-1, stderr=-1)                               # -1: a pipe
    try:                                                                        # whatever the test does
        line = prog.stderr.readline().decode()                                  # L debugger: 127.0.0.1:PORT
        prog.port = int(line.rsplit(":", 1)[1])                                 # the one it took
        yield prog                                                              # the test runs here
    finally:                                                                    # also after a failure
        prog.kill()                                                             # only the one that we started
        prog.communicate()                                                      # and wait for its end


class Editor:                                                                   # what an editor does
    def __init__(self, port):                                                   # connects
        self.sock = socket.create_connection(("127.0.0.1", port), 20)           # with a time limit
        self.file = self.sock.makefile("rb")                                    # reads by line
        self.count, self.texts = 0, []                                          # of requests, and what L printed
        self.hello = self.ask("initialize", adapterID="l")                      # always first

    def send(self, command, **arguments):                                       # a request
        self.count += 1                                                         # its number
        body = json.dumps({"seq": self.count, "type": "request",                # the protocol's envelope
                           "command": command,                                  # what is asked
                           "arguments": arguments}).encode()                    # as bytes
        self.sock.sendall(b"Content-Length: %d\r\n\r\n" % len(body) + body)     # the length goes first
        return self.count                                                       # the answer names it

    def wait(self, wanted):                                                     # reads until a message fits
        while True:                                                             # the socket has a time limit
            size = 0                                                            # of the message
            while line := self.file.readline().strip():                         # its headers
                size = int(line.split(b":")[1])                                 # there is only one
            if not size:                                                        # L closed the connection
                raise EOFError("the session ended")                             # the test fails
            message = json.loads(self.file.read(size))                          # one message
            if message.get("event") == "output":                                # text for the user
                self.texts.append(message["body"]["output"])                    # keep it
            if wanted(message):                                                 # the one we wait for
                return message                                                  # the others are passed over

    def ask(self, command, **arguments):                                        # a request and its answer
        number = self.send(command, **arguments)                                # sent
        return self.wait(lambda m: m.get("request_seq") == number)              # answered

    def attach(self, path, lines=(), functions=(), errors=("uncaught",)):       # with its breakpoints
        self.send("attach", stopOnEntry=False)                                  # as in launch.json
        self.wait(lambda m: m.get("event") == "initialized")                    # L is ready
        self.set = self.ask("setBreakpoints", source={"path": str(path)},       # what L makes of them
                            breakpoints=list(lines))                            # those of a file
        self.ask("setFunctionBreakpoints",                                      # a list of names
                 breakpoints=[{"name": f} for f in functions])                  # by name
        self.ask("setExceptionBreakpoints", filters=list(errors))               # which
        self.ask("configurationDone")                                           # now the program runs
        return self                                                             # so that calls can follow

    def stop(self):                                                             # waits for a stop: its reason, and where
        event = self.wait(lambda m: m.get("event") in                           # what ends the wait
                          ("stopped", "terminated"))                            # or for the end
        if event["event"] == "terminated":                                      # no stop came
            return "ended", []                                                  # nor a place
        self.calls = self.ask("stackTrace", threadId=1)["body"]["stackFrames"]  # the page's Call Stack
        return (event["body"]["reason"],                                        # both in one
                [(f["name"], f["line"]) for f in self.calls])                   # innermost first

    def go(self, command="continue"):                                           # on to the next stop
        self.send(command, threadId=1)                                          # there is one thread
        return self.stop()                                                      # where it is then

    def scopes(self):                                                           # the groups under Variables
        frame = self.calls[0]["id"]                                             # of the innermost call
        return {s["name"]: s["variablesReference"] for s in                     # by their names
                self.ask("scopes", frameId=frame)["body"]["scopes"]}            # L makes them on request

    def values(self, scope):                                                    # one group
        found = self.ask("variables", variablesReference=self.scopes()[scope])  # only what is asked for
        return {v["name"]: v["value"] for v in found["body"]["variables"]}      # its text

    def eval(self, text):                                                       # the Debug Console
        frame = {"frameId": self.calls[0]["id"]}                                # in the innermost call
        return self.ask("evaluate", expression=text, **frame)["body"]["result"] # as text too


def port():                                                                     # what the page says of an editor
    where = folder()                                                            # for all the programs here
    fills = where / "fills.q"                                                   # the path that the editor sends
    five, six = {"line": 5}, {"line": 6}                                        # breakpoints
    with program("fills.q", where=where) as prog:                               # the first steps
        one = Editor(prog.port).attach(fills, [five])                           # as in the page
        check("stops at line 5", one.stop() == ("breakpoint", [                 # the first fill
            ("cost", 5), ("day", 7), ("script", 9)]), one.calls)                # the calls
        check("the variables", one.values("Locals") == {                        # before the line has run
            "s": "`A", "px": "10f", "n": "100",                                 # the first fill's values
            "gross": "(not yet assigned)"}, one.values("Locals"))               # all four
        check("the console", one.eval("fee s") == "1.5", one.eval("fee s"))     # typed under the program
        names = one.ask("threads")["body"]["threads"]                           # one, whatever -s says
        check("one thread, main", [t["name"] for t in names] == ["main"], names)# no workers
        for word in ("readMemory", "writeMemory", "disassemble", "stepBack",    # below the language
                     "setInstructionBreakpoints", "terminateThreads"):          # and what can't be told apart
            check(f"{word} is refused", not one.ask(word)["success"])           # Security
        two = Editor(prog.port).ask("attach")                                   # while the first is there
        check("a second editor is busy", two["message"] == "busy", two)         # with this word
        local = one.scopes()["Locals"]                                          # change one of them
        one.ask("setVariable", variablesReference=local, name="n", value="200") # a double-click there
        where_to = one.go("next")                                               # a step
        check("next: line 6", where_to[1][0] == ("cost", 6), where_to)          # one statement further
        gross = one.values("Locals")["gross"]                                   # with the new n
        check("the changed value counts", gross == "2000f", gross)              # ten times two hundred
        item = one.ask("dataBreakpointInfo", name="fee")["body"]["dataId"]      # Break on Value Change
        one.ask("setDataBreakpoints", breakpoints=[{"dataId": item}])           # watch
        one.ask("setBreakpoints", source={"path": str(fills)}, breakpoints=[])  # none is left
        seen = one.go()                                                         # to the wrong price
        check("an error stops", seen[0] == "exception", seen)                   # by default
    for what, points, answer in (                                               # one kind after the other
            ("condition", [{**five, "condition": "n<60"}], "50"),               # only the second fill has it
            ("hit count", [{**five, "hitCondition": "2"}], "50"),               # from the second hit on
            ("column", [{**six, "column": 1}], "100")):                         # n at the stop
        with program("fills.q", where=where) as prog:                           # a new one each time
            one = Editor(prog.port).attach(fills, points)                       # only this
            one.stop()                                                          # the first stop
            seen = one.values("Locals")["n"]                                    # tells which call it is
            check(f"a breakpoint with a {what}", seen == answer, seen)          # the second fill, or the first
    with program("fills.q", where=where) as prog:                               # text, and no stop
        text = {**six, "logMessage": "gross is {gross}"}                        # Add Logpoint
        one = Editor(prog.port).attach(fills, [text])                           # nothing else
        seen = one.stop()[0], one.texts                                         # the first stop is the error
        check("a logpoint", seen == ("exception", [                             # both fills
            "gross is 1000f\n", "gross is 1000f\n"]), seen)                     # two fills
    (where / "caught.q").write_text(                                            # an error that the program catches
        ".dbg.wait[];\nf:{[x] x+`a}\n@[f;1;{x}];\nexit 0\n")                    # in line 2
    for errors, answer in (("uncaught", "ended"), ("raised", "exception")):     # off, then on
        with program("caught.q", where=where) as prog:                          # with both settings
            one = Editor(prog.port).attach(where / "caught.q",                  # nothing but the filter
                                           errors=[errors])                     # All errors
            seen = one.stop()[0]                                                # or no stop at all
            check(f"a caught error, {errors}", seen == answer, seen)            # the page's last two rows
    with program("many.q", "-s", "4", where=where) as prog:                     # threads
        one = Editor(prog.port).attach(where / "many.q", [{"line": 3}])         # a line that peach runs
        seen = one.stop()[0]                                                    # past a hundred calls
        if CPUS < 3:                                                            # peach ran on the main thread and stopped
            print(f"skip  peach over the port: {CPUS} processors")              # not a pass
        else:                                                                   # on other threads
            check("peach: no breakpoint, but the error",                        # from the last call
                  seen == "exception", seen)                                    # the only stop
    ticks = where / "ticks.q"                                                   # a program that just runs
    with program("ticks.q", where=where) as prog:                               # attach while it does
        for number in range(3):                                                 # and again
            one = Editor(prog.port).attach(ticks, [{"line": 4}])                # the page's
            seen = one.stop()[1][:1]                                            # the next call
            check(f"attach {number + 1} stops", seen == [("tick", 4)], seen)    # a new session each time
            one.ask("disconnect", terminateDebuggee=False)                      # the button
        prog.stdin.write(b"-1 string cnt;cnt:0;\n")                             # does it still count?
        prog.stdin.flush()                                                      # ask at its console
        prog.stdout.readline()                                                  # the first answer
        time.sleep(1)                                                           # twenty calls
        prog.stdin.write(b"-1 string cnt;\n")                                   # and now?
        prog.stdin.flush()                                                      # ask again
        seen = int(prog.stdout.readline())                                      # more than none
        check("it runs on after Disconnect", seen > 2, seen)                    # no stop left
    (where / "pw").write_text("me:secret\n")                                    # a list of users for -u
    (where / "own.q").write_text(".z.pw:{[u;p] 0b}\n.dbg.wait[];\n")            # nobody
    with program("own.q", "-b", "-u", "pw", where=where) as prog:               # all three
        one = Editor(prog.port).attach(where / "own.q", functions=["none"])     # it never runs
        seen = one.ask("evaluate", expression="6*7")["body"]                    # without a name
        check("no password guards it", seen.get("result") == "42", seen)        # whoever connects can ask
    with program("fills.q", where=where) as prog:                               # what VS Code sends
        one = Editor(prog.port).attach(fills, [{"line": 5}])                    # any stop
        one.stop()                                                              # Restart is pressed here
        one.ask("disconnect", restart=True, terminateDebuggee=True)             # by it
        out = prog.stdout.readline()                                            # it goes on without an editor
        check("Restart lets the program run on", out == b"2003.5\n", out)       # so
    with program("fills.q", where=where) as prog:                               # one is wrong
        one = Editor(prog.port).attach(fills, [                                 # the good one first
            {"line": 5}, {"line": 6, "hitCondition": ">3"}])                    # the second
        seen = one.set.get("body", {}).get("breakpoints", [])[1:]               # none if L refused them all
        seen = [b.get("message") for b in seen], one.stop()[1][:1]              # the good one by its stop: L may still load
        check("a wrong hit count is refused alone", seen == (                   # the other stands
            ["hitCondition: a count"], [("cost", 5)]), seen)                    # where it stops
    with program("fills.q", where=where) as prog:                               # an unknown name
        one = Editor(prog.port).attach(fills, [                                 # it is no truth value
            {"line": 5, "condition": "nosuch>1"}])                              # raises an error
        seen = one.stop()[0], one.texts                                         # stops, and says why
        check("a condition's error is shown", seen == ("breakpoint", [          # both in one
            "condition nosuch>1: 'nosuch\n"]), seen)                            # in the Debug Console


def neovim():                                                                   # the page's configuration
    where = folder()                                                            # with fills.q
    setup = re.search(r"^```lua\n(.*?)^```", PAGE, re.M | re.S)[1]              # as it is
    with program("fills.q", where=where) as prog:                               # holds at its wait
        setup = setup.replace("4711", str(prog.port))                           # but for the port
        (where / "setup.lua").write_text(setup)                                 # test.lua reads it
        done = subprocess.run(                                                  # as the page says
            ["nvim", "--headless", "-u", "NONE", "-i", "NONE", "--cmd",         # without the user's own set-up
             "set rtp^=" + os.environ["NVIM_DAP"], "-l",                        # the plugin
             str(HERE / "test.lua")],                                           # beside this file
            cwd=where, capture_output=True, text=True, timeout=60)              # no window
        seen = (done.stdout + done.stderr).split()                              # its two stops
        check("F9, F5 and a step in Neovim", seen == [                          # both with fee s
            "breakpoint", "cost", "5", "1.5", "step", "cost", "6", "1.5"],      # what test.lua prints
            done.stdout + done.stderr)                                          # with the value of fee s
        if done.returncode == 0 and seen[-1:] == ["1.5"]:                       # it did
            out = prog.stdout.readline()                                        # nobody holds it now
            check("disconnect lets it run on", out == b"2003.5\n", out)         # the first two fills


def main():                                                                     # the parts that are asked for
    parts = {"transcripts": transcripts, "port": port, "neovim": neovim}        # by their names
    asked, ran = sys.argv[1:] or list(parts), 0                                 # all of them if none is named
    if not L:                                                                   # nothing can run
        print("skip: no l on the PATH, and L names none")                       # say why
        sys.exit(77)                                                            # not a pass
    for name in asked:                                                          # in this order
        if name == "neovim" and not (shutil.which("nvim") and                   # both are needed
                                     os.environ.get("NVIM_DAP")):               # both
            print("skip  neovim: nvim or NVIM_DAP is missing")                  # say why
            continue                                                            # the others can run
        parts[name]()                                                           # prints its checks
        ran += 1                                                                # this one counts
    print(f"{len(bad)} failed")                                                 # the sum
    sys.exit(1 if bad else 0 if ran else 77)                                    # as the text above says


if __name__ == "__main__":                                                      # not when it is imported
    main()                                                                      # with the arguments of the command line
