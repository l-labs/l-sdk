#!/usr/bin/env python3
"""Tests of the language servers for L, C, Rust and Python, and of the plugin.

    python3 test.py [plugin|q|c|rust|python ...]

Each server starts as an editor starts it and is asked what an editor asks.
L, CLANGD, RUST_ANALYZER and PYRIGHT hold the commands, else l, clangd,
rust-analyzer and pyright-langserver are looked for on the PATH. A server that
isn't there is skipped by name. Exit status: 0, 1 for a failure, or 77 if
nothing ran.
"""
import json                                                                     # messages are JSON
import os                                                                       # the commands' variables
import pathlib                                                                  # the SDK's folders
import queue                                                                    # messages from the server, with a time limit
import re                                                                       # a socket's number in Linux
import shlex                                                                    # a command with its arguments
import shutil                                                                   # the PATH, and lsof for the Mac
import subprocess                                                               # servers, and L itself
import sys                                                                      # arguments and exit status
import tempfile                                                                 # a folder for the files that the tests write
import threading                                                                # reads while the test waits
import time                                                                     # a server may need a moment

HERE = pathlib.Path(__file__).resolve().parent                                  # dbg/lsp
ROOT = HERE.parents[1]                                                          # the SDK
PLUGIN = ROOT / ".claude-plugin/plugin.json"                                    # what Claude Code reads
WORD = "textDocument/"                                                          # how most methods begin
bad = []                                                                        # the checks that failed


def check(what, ok, seen=""):                                                   # one line for each check
    print(("ok    " if ok else "FAIL  ") + what + ("" if ok else f": {seen}"))  # what came instead
    if not ok:                                                                  # remember it
        bad.append(what)                                                        # for the exit status


class Client:                                                                   # what an editor does
    def __init__(self, command, root, **more):                                  # start a server in a folder
        self.dead = open(os.devnull, "wb")                                      # servers log a lot
        self.proc = subprocess.Popen(command, cwd=root, stderr=self.dead,       # its messages use stdin and stdout
                                     stdin=-1, stdout=-1, **more)               # -1: a pipe
        self.box, self.faults, self.count = queue.Queue(), {}, 0                # answers, faults by file, questions
        threading.Thread(target=self.read, daemon=True).start()                 # until the server ends
        uri = pathlib.Path(root).as_uri()                                       # the project
        self.hello = self.ask("initialize", {                                   # always the first question
            "processId": os.getpid(), "rootUri": uri, "capabilities": {         # what we understand
                "textDocument": {"hover": {"contentFormat": ["markdown"]}},     # texts as Markdown
                "workspace": {"configuration": True}},                          # it may ask for settings
            "workspaceFolders": [{"uri": uri, "name": "test"}]})                # one folder
        self.send({"method": "initialized", "params": {}})                      # now it works

    def read(self):                                                             # one message after the other
        while True:                                                             # a blank line ends the headers
            size = 0                                                            # of the message
            while line := self.proc.stdout.readline().strip():                  # one header a line
                if line.lower().startswith(b"content-length:"):                 # the one that counts
                    size = int(line.split(b":")[1])                             # bytes
            if not size:                                                        # the server ended
                return self.box.put(None)                                       # so say it
            self.box.put(json.loads(self.proc.stdout.read(size)))               # to the test

    def send(self, message):                                                    # a question, an answer or a notification
        body = json.dumps({"jsonrpc": "2.0", **message},                        # characters stay what they are
                          ensure_ascii=False).encode()                          # so bytes and characters differ
        self.proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body))        # the header
        self.proc.stdin.write(body)                                             # the message
        self.proc.stdin.flush()                                                 # now

    def next(self, wait):                                                       # the next message, and what it means
        got = self.box.get(timeout=wait)                                        # queue.Empty if none comes
        if got is None:                                                         # it should still run
            raise EOFError("the server ended")                                  # no answer will come
        if got.get("method", "").endswith("publishDiagnostics"):                # a file's faults
            self.faults[got["params"]["uri"]] = got["params"]["diagnostics"]    # the last list counts
        elif "method" in got and "id" in got:                                   # the server asks us
            items = (got.get("params") or {}).get("items")                      # for settings
            self.send({"id": got["id"],                                         # its question's number
                       "result": items and [None] * len(items)})                # we have none
        return got                                                              # the test may want it

    def ask(self, method, params, wait=90):                                     # a question and its answer
        self.count += 1                                                         # its number
        self.send({"id": self.count, "method": method, "params": params})       # ask
        while True:                                                             # other messages can come first
            got = self.next(wait)                                               # read on
            if got.get("id") == self.count and "method" not in got:             # the answer
                return got.get("result", got.get("error"))                      # or what went wrong

    def open(self, path, kind, text=None):                                      # open a file, and wait for its faults
        text = path.read_text() if text is None else text                       # as the editor holds it
        self.text, self.file = text, path.as_uri()                              # later questions are about it
        self.send({"method": WORD + "didOpen", "params": {"textDocument": {     # the whole text
            "uri": self.file, "languageId": kind,                               # and its language
            "version": 1, "text": text}}})                                      # the first version
        return self.wait(self.file)                                             # what is wrong in it

    def change(self, text):                                                     # the user typed
        self.text = text                                                        # the new text
        self.faults.pop(self.file, None)                                        # wait for a new list
        self.send({"method": WORD + "didChange", "params": {                    # the whole text again
            "textDocument": {"uri": self.file, "version": 2},                   # which file
            "contentChanges": [{"text": text}]}})                               # no range: all of it
        return self.wait(self.file)                                             # what is wrong now

    def wait(self, uri, secs=60):                                               # the faults of a file
        end = time.time() + secs                                                # not for ever
        while uri not in self.faults and time.time() < end:                     # until they come
            try:                                                                # one message
                self.next(1)                                                    # or a second of silence
            except queue.Empty:                                                 # nothing yet
                pass                                                            # go on waiting
        return self.faults.get(uri)                                             # None: the server said nothing

    def at(self, method, needle, back=0):                                       # a question at a place in the text
        i = self.text.index(needle) + len(needle) - back                        # the end of the needle
        line = self.text.rfind("\n", 0, i) + 1                                  # where its line begins
        units = len(self.text[line:i].encode("utf-16-le")) // 2                 # editors count UTF-16
        return self.ask(WORD + method, {"textDocument": {"uri": self.file},     # the file
                        "position": {"line": self.text.count("\n", 0, i),       # the first line is 0
                                     "character": units}})                      # and so is the first column

    def hover(self, needle):                                                    # the text for the name at the needle's end
        got = self.at("hover", needle, 1) or {}                                 # on its last letter
        got = got.get("contents", got)                                          # servers differ
        return got.get("value", "") if isinstance(got, dict) else str(got)      # the Markdown

    def close(self):                                                            # as an editor ends
        self.ask("shutdown", None)                                              # first ask
        self.send({"method": "exit"})                                           # then end
        code = self.proc.wait(10)                                               # its status
        self.dead.close()                                                       # nothing more to log
        return code                                                             # 0 is right


def places(faults):                                                             # line and column from 1
    return [(f["range"]["start"]["line"] + 1,                                   # as people count
             f["range"]["start"]["character"] + 1) for f in faults or []]       # none: nothing


def labels(answer):                                                             # the names that a completion offers
    return [x["label"] for x in answer["items"]]                                # as a list would show them


def find(name, other):                                                          # a server's command, or None
    text = os.environ.get(name)                                                 # chosen by the user
    if text:                                                                    # perhaps with arguments
        return shlex.split(text)                                                # as a shell would
    return [other] if shutil.which(other) else None                             # or the usual one


def start(name):                                                                # how Claude Code starts a server of the plugin
    own = json.loads(PLUGIN.read_text())["lspServers"][name]                    # its settings
    def full(x):                                                                # a value of them
        return x.replace("${CLAUDE_PLUGIN_ROOT}", str(ROOT))                    # the SDK's folder
    env = {k: full(v) for k, v in own.get("env", {}).items()}                   # what it sets for this server
    return [full(x) for x in own.get("args", [])], {**os.environ, **env}        # beside the user's own


def ports(pid):                                                                 # how many ports a process listens on
    if not os.path.isdir("/proc/self/fd"):                                      # not Linux
        run = subprocess.run(["lsof", "-nP", "-a", "-p", str(pid), "-iTCP",     # TCP
                              "-sTCP:LISTEN", "-t"], capture_output=True)       # that wait for a caller
        return len(run.stdout.split())                                          # one line if there is any
    mine = set()                                                                # numbers of its sockets
    try:                                                                        # a packed L hides its files
        names = os.listdir(f"/proc/{pid}/fd")                                   # also from its user
    except PermissionError:                                                     # so nobody can count
        return None                                                             # and the test says so
    for f in names:                                                             # each open file
        try:                                                                    # it may close meanwhile
            mine.update(re.findall(r"socket:\[(\d+)\]",                         # a socket's number
                                   os.readlink(f"/proc/{pid}/fd/{f}")))         # in the link
        except OSError:                                                         # closed
            pass                                                                # not listening then
    rows = []                                                                   # of all the sockets
    for f, state in (("tcp", "0A"), ("tcp6", "0A"), ("udp", "07")):             # 0A: listens; 07: open
        with open(f"/proc/{pid}/net/{f}") as table:                             # Linux's list
            rows += [r.split() for r in table if r.split()[3] == state]         # the state is column 4
    with open(f"/proc/{pid}/net/unix") as table:                                # sockets with a path
        rows += [[0] * 9 + [r.split()[6]] for r in table if " 00010000 " in r]  # the flag of a listener
    return sum(r[9] in mine for r in rows)                                      # those of this process


def q_words(c, folder):                                                         # hover, completion, parameters, definition
    text = ("/ é𝄞\nvwap:{[price;size] size wavg price}\n"                       # letters of 2 and 4 bytes
            "s:\"é𝄞\";r:vwap[1 2;3 4]\n"                                        # and before a call
            "n:.Q.dp\nm:x wavg y\nk:{x+y}\nk[1;2]\n")                           # and names of L
    got = c.open(folder / "a.q", "q", text)                                     # not on the disk: the editor has it
    check("a correct file has no faults", got == [], got)                       # [] and not None
    got = c.hover("m:x wavg")                                                   # a keyword
    check("hover shows a keyword's text", "weighted" in got, got)               # from names.txt
    got = c.hover("r:vwap")                                                     # the file's own function, after a wide letter
    check("hover shows the file's own source", "size wavg price" in got, got)   # as written
    got = c.at("completion", "n:.Q.dp")                                         # three letters
    check("completion offers .Q.dpft", ".Q.dpft" in labels(got), labels(got))   # and its family
    got = got["items"][0]["textEdit"]["range"]                                  # what it replaces
    check("completion replaces the whole name", (got["start"]["character"],     # from the dot
          got["end"]["character"]) == (2, 7), got)                              # to the cursor
    got = c.at("completion", "\nm:")                                            # nothing typed
    check("completion is complete, or says that it isn't",                      # editors ask again then
          got["isIncomplete"] == (len(got["items"]) == 300), len(got["items"])) # 300 at most
    got = c.at("completion", 's:"é')                                            # text
    check("completion offers nothing in a string", not got, got)                # null or []
    got = c.at("signatureHelp", "r:vwap[1 2;")                                  # the second one
    check("parameters of the file's function", got["activeParameter"] == 1      # the first one is 0
          and got["signatures"][0]["label"] == "vwap[price;size]", got)         # named
    got = c.at("signatureHelp", "\nk[")                                         # x and y are its parameters
    got = got["signatures"][0]["label"]                                         # the form
    check("parameters without names", got == "k[x;y]", got)                     # as L counts them
    for name in "pos", "run", "out", "tell":                                    # functions of the server itself
        c.change(f"{name}[1;\n")                                                # a file may call its own the same
        got = c.at("signatureHelp", f"{name}[1;")                               # defined nowhere in it
        check(f"the server's own {name} stays hidden", not got, got)            # null
    c.change("ab\ncd:1\n")                                                      # two short lines
    where = {"textDocument": {"uri": c.file},                                   # asked beyond the first
             "position": {"line": 0, "character": 9}}                           # which has 2 characters
    got = c.ask(WORD + "definition", where)                                     # ab is defined nowhere
    check("a place past a line's end is its end", not got, got)                 # and not cd, in the next line
    c.change(text)                                                              # the first text again
    got = c.at("definition", "r:vwap", 1)                                       # in the same file
    check("definition in the file", got["range"]["start"] == {                  # where vwap begins
          "line": 1, "character": 0}, got)                                      # in column 1
    c.open(folder / "b.q", "q", "r:vwap[1;2]\nq:nothere\n")                     # another file
    got = c.at("definition", "r:vwap", 1)                                       # defined in a.q
    check("definition in another open file", got["uri"].endswith("/a.q"), got)  # a.q's
    got = c.at("definition", "q:nothere", 1)                                    # defined nowhere
    check("no definition for an unknown name", not got, got)                    # null


def q_faults(c, folder):                                                        # what is wrong in a file, and where
    got = c.open(HERE / "faults.q", "q")                                        # a fault in a line that says so
    want = [n for n, line in enumerate(c.text.split("\n"), 1)                   # from 1
            if "/ !" in line and n > 1]                                         # the marked lines
    check("faults.q: a fault in each marked line, no other", len(want) > 9      # the file is there
          and [p[0] for p in places(got)] == want, (places(got), want))         # the same lines
    c.open(folder / "c.q", "q", "a:1\n")                                        # no fault
    for text, place, word in (                                                  # a text, where, and a word of the message
            ('s:"é𝄞";t:(1;2\n', (1, 11), "closing"),                            # two characters, three units
            ("a:1\nselect from t where\n", (2, 15), "where"),                   # at where, not at from
            ("f:{\n x}\ng:{\n x\n}\n", (5, 1), "column 1"),                     # one fault and not two
            ('s:"abc\n', (1, 3), "string"),                                     # at the quote
            ("f:{x+1)}\n", (1, 7), "unexpected")):                              # at the bracket
        got = c.change(text)                                                    # as typed
        check(f"one fault with '{word}' at line %d, column %d" % place,         # its place
              places(got) == [place] and word in got[0]["message"], got)        # and nothing else
    for what, text in (                                                         # L reads none of the brackets
            ("a block comment with CRLF", "/\r\nan ( open\r\n\\\r\na:1\r\n"),   # / opens it, \ ends it
            ("text below a lone \\", "a:1\n\\\nthis ) is prose (\n"),           # L stops reading there
            ("the same with CRLF", "a:1\r\n\\\r\nthis ) is prose (\r\n"),       # as Windows ends lines
            ("a block comment after a / with a blank",                          # L reads both as if
             "/ \nan ( open\n\\ \t\na:1\n"),                                    # the blanks weren't there
            ("text below a \\ with a blank", "a:1\n\\ \nthis ) is (\n")):       # a blank there too
        got = c.change(text)                                                    # as typed
        check(f"no fault in {what}", got == [], got)                            # as L sees it
    got = c.change("s:\"é𝄞\";t:(1;2)\n")                                        # put right
    check("a corrected file has no faults", got == [], got)                     # the list is emptied
    got = c.ask("textDocument/rename", {})                                      # we don't offer it
    check("an unknown question gets an error", got["code"] == -32601, got)      # and not silence
    got = c.ask(WORD + "hover", {})                                             # without a file
    check("a broken question gets an error", "code" in got, got)                # and the server goes on
    c.change("a:x wavg y\n")                                                    # a new text
    got = c.hover("x wavg")                                                     # and a question
    check("it still answers", "weighted" in got, got)                           # as before


def q_cases(c, folder):                                                         # cases.tsv: what to expect, and a program as JSON
    rows = (HERE / "cases.tsv").read_text().splitlines()                        # one in each line
    c.open(folder / "d.q", "q", "a:1\n")                                        # each program replaces the last
    wrong = 0                                                                   # only what differs is printed
    for want, text in (r.split("\t") for r in rows):                            # "none", or line, kind and the text's beginning
        got = [f"{f['range']['start']['line'] + 1} "                            # the line as people count
               f"{['error', 'warning'][f['severity'] - 1]} "                    # and the kind
               f"{f['message']}"                                                # and the text
               for f in c.change(json.loads(text) + "\n")]                      # what the server finds
        if len(got) != (want != "none") or got and not got[0].startswith(want): # one or nothing
            wrong += 1                                                          # count it
            check(f"{text} gives {want}", False, got)                           # and show the program
    check(f"cases.tsv: {len(rows)} programs give what the file says",           # all of them
          len(rows) > 120 and not wrong, wrong)                                 # and the file is whole


def talk(command, folder, env, parts):                                          # raw messages in one piece, and the answers by number
    text = b""                                                                  # what an editor writes
    for head, part in parts:                                                    # a header, and a message
        if isinstance(part, dict):                                              # else bytes that no editor should send
            part = json.dumps({"jsonrpc": "2.0", **part}).encode()              # only ASCII, the rest escaped
        text += head % len(part) + b"\r\n\r\n" + part                           # an empty line between them
    run = subprocess.run(command, cwd=folder, env=env, timeout=30,              # it ends by itself
                         input=text, capture_output=True)                       # and we read all
    parts = re.split(rb"Content-Length: \d+\r\n\r\n", run.stdout)[1:]           # no such text is in an answer
    got = [json.loads(part) for part in parts]                                  # so this is safe
    return {g["id"]: g for g in got if "id" in g}, got, run.stderr              # by number, all, and its log


def q_rough(exe, folder):                                                       # messages that aren't in order, and an odd folder
    args, env = start("l")                                                      # the usual command and QINIT
    (folder / "dd").write_text("#!/bin/sh\ntouch ran\n")                        # the server uses the system's
    (folder / "dd").chmod(0o755)                                                # a program
    env = dict(env, PATH="." + os.pathsep + env["PATH"])                        # looked for here first
    exe = [shutil.which(exe[0]) or exe[0], *exe[1:]]                            # but L itself is where it was

    def file(name, text):                                                       # one that is opened
        return {"method": WORD + "didOpen", "params": {"textDocument": {        # as an editor does
            "uri": name, "languageId": "q", "version": 1, "text": text}}}       # with this text

    def place(number, what, line, column, name="a"):                            # a question
        return {"id": number, "method": WORD + what, "params": {                # with its number
            "textDocument": {"uri": name},                                      # about this file
            "position": {"line": line, "character": column}}}                   # from 0

    usual = b"Content-Length: %d"                                               # the header as the standard writes it
    got, all_, log = talk(exe + args, folder, env, [                            # one server for all of them
        (usual, place(1, "hover", 0, 0)),                                       # too early
        (b"CONTENT-LENGTH:%d", {"id": 2, "method": "initialize"}),              # capitals, no blank
        (usual, b"{no JSON"),                                                   # it can't have a number
        (usual, file("n", None)),                                               # a file without a text
        (usual, file("a", "til 3\nsum 4\n\nr:run[1;2]\n")),                     # a good one after it
        (usual, place(3, "hover", 0, 999)),                                     # past the end of the line
        (usual, place(4, "hover", 2, 0)),                                       # nothing there
        (usual, place(5, "signatureHelp", 3, 6)),                               # a name of the server's own q
        (usual, place(6, "hover", 1, 1)),                                       # and one that has a text
        (usual, file("b", "a:\"\ud834\"\nb:(\n")),                              # half a character of two units
        (usual, {"id": 7, "method": "shutdown"}),                               # the end
        (usual, place(8, "hover", 1, 1)),                                       # too late
        (b"Content-Size: %d", {"method": "exit"})])                             # no length
    codes = {n: g["error"]["code"] for n, g in got.items() if "error" in g}     # what went wrong
    check("questions too early, too late and unreadable get the errors of the " # of JSON-RPC and LSP
          "standard", codes == {1: -32002, None: -32700, 8: -32600}, codes)     # None: no number
    check("a header in capitals and without a blank is read", 2 in got, got)    # as HTTP allows
    seen = [got.get(n, {}).get("result", "no answer") for n in (3, 4, 5)]       # null is right
    check("nothing past a line's end, on an empty line, or for a name of the "  # three questions
          "server", seen == [None, None, None], seen)                           # and not a neighbour's text
    check("a file without a text doesn't stop the next", "sum" in str(          # it had before
        got.get(6)), got.get(6))                                                # the text of sum
    seen = [places(g["params"]["diagnostics"]) for g in all_                    # the faults of b
            if g.get("params", {}).get("uri") == "b"]                           # one list
    check("half an emoji is no reason to miss a fault",                         # the rest is readable
          seen == [[(2, 3)]], seen)                                             # the open bracket
    check("the log names a header without a length", b"Length" in log, log)     # before it ends
    check("a dd in the folder isn't run", not (folder / "ran").exists(), "ran") # though it was first
    (folder / "bad.q").write_text("a:(1;2\n")                                   # one fault
    run = subprocess.run(exe + args + ["gone.q", "bad.q"], cwd=folder, env=env, # files, no editor
                         stdin=-3, capture_output=True, text=True, timeout=30)  # -3: nothing
    check("a missing file is named, and the next one checked",                  # both count
          "gone.q: " in run.stdout and "bad.q:1:3: " in run.stdout              # in this form
          and run.returncode == 1, run.stdout)                                  # for a script


def q_safe(folder):                                                             # it runs no code, opens no port, reads no start file
    args, env = start("l")                                                      # as in plugin.json
    code = HERE.parent / "vscode/extension.js"                                  # the editor's
    for path in PLUGIN, HERE / "README.md", code:                               # the three ways to start it
        got = path.read_text()                                                  # its command
        check(f"{path.name} sets QINIT to /dev/null", re.search(                # in each language's way
              r"QINIT\W+/dev/null", got), "not found")                          # so no q.q runs
    exe, mark = find("L", "l"), folder / "ran"                                  # a file that must not appear
    touch = f'system"touch {mark}"'                                             # one way to make it
    lines = [touch, f"\\touch {mark}", f'`:{mark} 0:enlist"ran"',               # three
             "v::" + touch, "v", f'k)."\\\\touch {mark}"',                      # a view, and k
             "f:{" + touch + "}", "f[]", ".z.pi:{" + touch + "}"]               # a function, an event
    for n, line in enumerate(lines[:3] + ["\n".join(lines[3:5]),                # first the control:
                             lines[5], "\n".join(lines[6:8])]):                 # L itself runs each of them
        (folder / "own.q").write_text(line + "\nexit 0\n")                      # as a script
        subprocess.run(exe + ["own.q", "-q"], cwd=folder, timeout=30,           # in the same folder
                       env=dict(env), stdin=-3, stdout=-3, stderr=-3)           # -3: nothing
        check(f"control {n + 1}: L itself runs this line", mark.exists(), line) # else the test proves nothing
        mark.unlink(missing_ok=True)                                            # for the next one
    (folder / "q.q").write_text(f'system"touch {mark}"\n')                      # L's start file
    plain = {k: v for k, v in env.items() if k != "QINIT"}                      # as a user's shell
    subprocess.run(exe + ["-q"], cwd=folder, env=plain, timeout=30,             # L reads its input
                   input=b"exit 0\n", stdout=-3, stderr=-3)                     # and ends
    check("control: L alone runs q.q of the folder", mark.exists(), "no file")  # so QINIT matters
    mark.unlink(missing_ok=True)                                                # for the server
    c = Client(exe + args, folder, env=env)                                     # now the server
    c.open(folder / "own.q", "q", "\n".join(lines) + "\n")                      # opened
    c.change("\n".join(lines + ["f[1;"]) + "\n")                                # edited
    for line, name in ((lines[4], "v"), ("f[]", "f")):                          # asked about
        c.at("hover", "\n" + line[:1], 1)                                       # its text
        c.at("definition", "\n" + line[:1], 1)                                  # its place
        c.at("completion", "\n" + name)                                         # a letter of it
    c.at("signatureHelp", "f[1;")                                               # its parameters
    count = ports(c.proc.pid)                                                   # while it runs
    c.close()                                                                   # and also not at its end
    check("the server doesn't run the user's code or q.q", not mark.exists(),   # nothing of this
          "a line ran")                                                         # it would be a fault of ours
    if count is None:                                                           # no pass, no failure
        return print("skip  no port: this L hides its open files")              # try another L
    check("the server listens on no port", count == 0, count)                   # editors use its input
    waits = subprocess.Popen(exe + ["-q", "-e", "127.0.0.1:0"], stdin=-1,       # the debug port
                             stdout=-3, stderr=-3, env=env)                     # on this machine only
    end = time.time() + 10                                                      # it needs a moment
    while not (count := ports(waits.pid)) and time.time() < end:                # until it listens
        time.sleep(.1)                                                          # look again
    waits.kill()                                                                # our own process
    waits.wait()                                                                # and it is gone
    check("control: the test sees an L that listens", count > 0, count)         # else it proves nothing


def q(exe):                                                                     # the server for q
    args, env = start("l")                                                      # the usual way
    with tempfile.TemporaryDirectory() as name:                                 # for the files of q_safe
        folder = pathlib.Path(name).resolve()                                   # the Mac's is a link
        c = Client(exe + args, folder, env=env)                                 # one server for these
        q_words(c, folder)                                                      # what it knows
        q_faults(c, folder)                                                     # what it finds
        q_cases(c, folder)                                                      # and what it leaves alone
        check("it ends with status 0 after shutdown", c.close() == 0)           # as the protocol says
        c = Client(exe + args, folder, env=env)                                 # another one
        c.proc.stdin.close()                                                    # the editor crashed
        check("it ends when its input ends", c.proc.wait(10) is not None)       # and doesn't stay
        q_rough(exe, folder)                                                    # what no editor should send
        q_safe(folder)                                                          # what it must not do


def client(exe, server, folder, name, kind, needle, word, wrong):               # a language with a server of its own
    args, env = start(server)                                                   # the server alone
    c = Client(exe + args, ROOT / folder, env=env)                              # the folder that SETUP.md says
    got = c.open(ROOT / folder / name, kind)                                    # the example
    check(f"{folder}/{name} is checked", got is not None, "no list")            # silence is no pass
    check(f"{folder}/{name} has no errors", not errors(got), errors(got)[:3])   # it finds the SDK
    end, got = time.time() + 60, ""                                             # it may still be reading
    while word not in got and time.time() < end:                                # until it knows the name
        got = c.hover(needle)                                                   # the text of one name
        time.sleep(0 if word in got else 1)                                     # try again
    check(f"hover on {needle!r} shows its text", word in got, got)              # as the SDK writes it
    got = errors(c.change(c.text + wrong))                                      # a fault at the end
    while not got and time.time() < end + 60:                                   # the first list may be from before
        c.faults.pop(c.file, None)                                              # so wait for the next
        got = errors(c.wait(c.file, 5))                                         # which has it
    check(f"{wrong.strip()!r} is an error", got, "none")                        # the editor shows it
    c.close()                                                                   # as an editor


def errors(faults):                                                             # their texts, without warnings
    return [f["message"] for f in faults or [] if f.get("severity", 1) == 1]    # 1: an error


def c_client(exe):                                                              # it needs compile_flags.txt
    client(exe, "clangd", "ffi/c", "examples/06_feed.c", "c", "l_call",         # a function of l.h
           "Apply an L function", "int wrong = nothing;\n")                     # the line above it
    text = "#include <l.h>\n#include <own.h>\nl_conn *c;\nint n = OWN;\n"       # a user's file, not in the SDK
    with tempfile.TemporaryDirectory() as name:                                 # without compile_flags.txt
        folder = pathlib.Path(name).resolve()                                   # the user's project
        (folder / "inc").mkdir()                                                # a folder that the user's CPATH names
        (folder / "inc/own.h").write_text("#define OWN 1\n")                    # with a header
        mine = dict(os.environ, CPATH=str(folder / "inc"))                      # the user's own setting
        more = {k: v for k, v in start("clangd")[1].items() if "INCLUDE" in k}  # what the plugin adds to it
        for kind in "c", "cpp":                                                 # each has a variable of its own
            file = folder / f"a.{kind}"                                         # clangd goes by its ending
            c = Client(exe, folder, env=mine)                                   # first the control
            got = errors(c.open(file, kind, text))                              # without the plugin
            c.close()                                                           # this one is done
            check(f"control: without the plugin a .{kind} file lacks l.h only", # else the test proves nothing
                  "l.h" in str(got) and "own.h" not in str(got), got)           # own.h comes from CPATH
            c = Client(exe, folder, env={**mine, **more})                       # now as the plugin starts it
            got = errors(c.open(file, kind, text))                              # the same file
            c.close()                                                           # it ends with its editor
            check(f"with the plugin a .{kind} file has l.h, and CPATH holds",   # both headers are found
                  not got, got)                                                 # so nothing is wrong


def rust_client(exe):                                                           # it needs the crate's folder
    client(exe, "rust-analyzer", "ffi/rust", "examples/feed.rs", "rust",        # an example
           "host.call", "Apply a target", "fn wrong( {\n")                      # a method of l.rs, its first line


def python_client(exe):                                                         # it reads the .pyi files
    client(exe, "pyright", "ffi/python", "examples/feed.py", "python",          # an example
           "ctx.open", "Open a connection", "wrong = nothing\n")                # a text of the package


def plugin(exe):                                                                # .claude-plugin and what it names
    own = json.loads(PLUGIN.read_text())                                        # it is JSON
    shop = json.loads((PLUGIN.parent / "marketplace.json").read_text())         # so is this
    got = [(x["name"], x["source"]) for x in shop["plugins"]]                   # what it offers
    check("marketplace.json offers it", got == [(own["name"], "./")], got)      # and where it is
    got = {p.name for p in PLUGIN.parent.iterdir()}                             # all that lies there
    check(".claude-plugin has the two files that the format asks for",          # the rest is in dbg/lsp
          got == {"plugin.json", "marketplace.json"}, got)                      # no third
    here = {str(p.parent.relative_to(ROOT))                                     # every skill of the SDK
            for p in ROOT.glob("[df]*/**/SKILL.md")}                            # in dbg, fdi and ffi
    got = {x.removeprefix("./") for x in own["skills"]}                         # those of the plugin
    check("the plugin has every skill of the SDK", got == here, got ^ here)     # and no other
    names = []                                                                  # to see that none comes twice
    for folder in sorted(got & here):                                           # each one
        head = re.match(r"---\nname: (\S+)\ndescription: (.+)\n---\n",          # as the format wants it
                        (ROOT / folder / "SKILL.md").read_text("utf-8"))        # at the top of the file
        check(f"{folder}/SKILL.md has a name and a description",                # an assistant chooses by them
              head and len(head[2]) <= 1024, head)                              # the format's limit
        names.append(head[1] if head else folder)                               # what the user sees
    check("each skill has its own name", len(set(names)) == len(names), names)  # l-c, l-rust
    servers = own["lspServers"]                                                 # what it starts
    asks = {x["command"] for x in servers.values()}                             # the programs
    want = {x[1] for name, x in TESTS.items() if name != "plugin"}              # those tested here
    check("each server has a test here", asks == want, asks ^ want)             # and in no other list
    for name in servers:                                                        # what they are given
        args, env = start(name)                                                 # as Claude Code fills it in
        got = [x for x in args + [env[k] for k in servers[name].get("env", {})] # each path
               if x.startswith("/") and not os.path.exists(x)]                  # that isn't there
        check(f"the files of {name} exist", not got, got)                       # in this SDK
    got = [k for x in servers.values() for k in x.get("env", {})] + list(own)   # every setting by name
    check("no setting outside of a server's own", "CPATH" not in got            # a user may have that one
          and not {"env", "settings"} & set(own), got)                          # these would hold for the session
    hook = own["hooks"]["SessionStart"][0]["hooks"][0]                          # what runs at the start
    run = [hook["command"]] + [x.replace("${CLAUDE_PLUGIN_ROOT}", str(ROOT))    # the shell
                               for x in hook["args"]]                           # and our script
    with tempfile.TemporaryDirectory() as name:                                 # a PATH of our own
        for x in asks:                                                          # with all the servers
            pathlib.Path(name, x).write_text("#!/bin/sh\nexit 1\n")             # that must not be started
            pathlib.Path(name, x).chmod(0o755)                                  # a program
        def say():                                                              # what the script says
            return subprocess.run([shutil.which(run[0])] + run[1:], cwd=name,   # in a folder without L
                                  env={"PATH": name}, capture_output=True)      # it needs no other program
        got = say()                                                             # all are there
        check("nothing is said if no server is missing", (got.returncode,       # a quiet start
              got.stdout + got.stderr) == (0, b""), got)                        # no output at all
        for x in sorted(asks):                                                  # one at a time
            os.rename(f"{name}/{x}", f"{name}/{x}.off")                         # gone
            got = say()                                                         # the script again
            text = json.loads(got.stdout or b"{}").get("systemMessage", "")     # for the user
            check(f"a missing {x} is named, in one line, and no other",         # by its program's name
                  text.endswith(f"PATH: {x}") and got.stdout.count(b"\n") == 1  # the end of the line
                  and got.returncode == 0 and not got.stderr, got)              # and no fault
            os.rename(f"{name}/{x}.off", f"{name}/{x}")                         # back


TESTS = {                                                                       # language: variable, program, test
    "plugin": ("", "sh", plugin),                                               # it needs only a shell
    "q": ("L", "l", q),                                                         # L's own
    "c": ("CLANGD", "clangd", c_client),                                        # of LLVM or Xcode
    "rust": ("RUST_ANALYZER", "rust-analyzer", rust_client),                    # a part of rustup
    "python": ("PYRIGHT", "pyright-langserver", python_client)}                 # or a fork of it


def main(names):                                                                # the languages, or all of them
    ran = 0                                                                     # how many had a server
    for name in names or TESTS:                                                 # one after the other
        variable, program, test = TESTS[name]                                   # its row
        exe = find(variable, program)                                           # its server
        if exe and name == "rust" and subprocess.run(                           # rustup has a stand-in by that name...
                exe + ["--version"], capture_output=True).returncode:           # ...which only says that the part is missing
            print("skip  rust: rustup has no rust-analyzer here")               # how to get it is on the page
            continue                                                            # not a failure
        if not exe:                                                             # not a pass
            print(f"skip  {name}: no {program}, and {variable} isn't set")      # say which
            continue                                                            # the next one
        print(f"---- {name}: {' '.join(exe)}")                                  # what is tested
        try:                                                                    # the server may not work
            test(exe)                                                           # its checks
        except EOFError as error:                                               # or it ends at once
            check(f"{name}: the server runs", False, error)                     # found, but of no use
        ran += 1                                                                # a language was tested
    print(f"test.py: {ran} parts, {len(bad)} failures")                         # the result
    return 1 if bad else 0 if ran else 77                                       # 77: skipped


if __name__ == "__main__":                                                      # run as a program
    sys.exit(main(sys.argv[1:]))                                                # its status is the answer
