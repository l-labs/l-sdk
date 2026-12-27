# The tests of install.sh, with a small release that this program makes up:
#
#    python3 tests/install.py [--sh SHELL] [--uv PROGRAM] [NAME..]
#
# Nothing outside a temporary folder is written, and nothing is downloaded: curl,
# wget, gh and uv are stand-ins from the folder stand-in. --uv PROGRAM takes a real uv.
# NAME runs only the test of that name. The tests of the real pieces are in
# installed.sh.
import argparse, hashlib, io, json, os, platform, pty, re, shutil               # all of these are Python's own
import signal, subprocess, sys, tarfile, tempfile, time, zipfile                # so nothing has to be installed

TESTS = os.path.dirname(os.path.abspath(__file__))                              # this folder
HERE = os.path.dirname(TESTS)                                                   # the checkout
SCRIPT = os.path.join(HERE, "install.sh")                                       # what is tested
MAC = platform.system() == "Darwin"                                             # names of files and of shells differ
BUILDS = ["mac-arm64"] if MAC else ["lin-avx2", "lin-avx512", "oxi-avx512"]     # of L and of the SDK
PLAT = "mac-arm64" if MAC else "lin-x86_64"                                     # of the plugins
TAG = "macosx_11_0_arm64" if MAC else "linux_x86_64"                            # of the wheels
ARCH = "m64" if MAC else "l64"                                                  # L's folder for the system
PYTHON = os.path.realpath(sys.executable)                                       # through a link of uv it makes no environment
CP = "cp%d%d" % sys.version_info[:2]                                            # this Python makes the environments
SITE = "lib/python%d.%d/site-packages" % sys.version_info[:2]                   # in every environment
RC = ".bash_profile" if MAC else ".bashrc"                                      # the file for bash
BLOCK = "# >>> L >>>"                                                           # its first line
MARK = "made by install.sh of LSDk"                                             # in its own two folders
LD = [] if MAC else [""]                                                        # the answer about LD_LIBRARY_PATH
GOOD = 'echo "answers $(grep -c "r+:4950" "$1")"'                               # as install.sh wants it
NOPY = ["--python=none"]                                                        # most tests are faster without one


class Skip(Exception):                                                          # a test that can't run here
    pass                                                                        # its text says why


def put(path, text, mode=0o644):                                                # write a file and its folders
    os.makedirs(os.path.dirname(path), exist_ok=True)                           # as far as they are missing
    with open(path, "w") as f:                                                  # closed before it is used
        f.write(text)                                                           # in place of the old text
    os.chmod(path, mode)                                                        # also for programs
    return path                                                                 # so that calls can be nested


def get(path):                                                                  # the text of a file
    with open(path) as f:                                                       # an error if it isn't there
        return f.read()                                                         # all of it


def stand_in(path, name, **words):                                              # a program of the folder stand-in
    text = get("%s/stand-in/%s" % (TESTS, name))                                # a sh script
    for old, new in words.items():                                              # a word that it leaves open
        text = text.replace(old, new)                                           # as in step
    return put(path, text, 0o755)                                               # where the PATH leads


def archive(path, files):                                                       # a .tar.gz with one top folder
    with tarfile.open(path, "w:gz") as t:                                       # as the release tools make it
        for name, text in files.items():                                        # a file, or a link
            i = tarfile.TarInfo("top/" + name)                                  # the folder's name doesn't matter
            if text.startswith("->"):                                           # -> TARGET is a link
                i.type, i.linkname = tarfile.SYMTYPE, text[2:]                  # relative, as in lib/
                t.addfile(i)                                                    # it has no content
            else:                                                               # a plain file
                i.size, i.mode = len(text), 0o644                               # all are plain ASCII
                t.addfile(i, io.BytesIO(text.encode()))                         # with its content


def wheel(path, dist, files):                                                   # a wheel that pip and uv accept
    name = os.path.basename(path)[:-4].split("-")                               # name-version-(build-)tags
    info = "%s-%s.dist-info/" % (name[0], name[1])                              # what pip reads
    tag = "-".join(name[-3:])                                                   # has to fit the file's name
    files = dict(files)                                                         # the caller's stays as it is
    lines = ["Metadata-Version: 2.1", "Name: " + dist, "Version: " + name[1]]   # the least that they take
    files[info + "METADATA"] = "\n".join(lines) + "\n"                          # who it is
    lines = ["Wheel-Version: 1.0", "Root-Is-Purelib: false", "Tag: " + tag]     # like a real one
    files[info + "WHEEL"] = "\n".join(lines) + "\n"                             # where it fits
    record = "".join("%s,,\n" % f for f in files)                               # every file of the package
    files[info + "RECORD"] = record + info + "RECORD,,\n"                       # and the list itself
    with zipfile.ZipFile(path, "w") as z:                                       # a wheel is a zip file
        for f, text in files.items():                                           # in any order
            z.writestr(f, text)                                                 # not compressed


def release(path, v, body=GOOD, without=(), jit=False):                         # all files of a release V
    os.makedirs(path)                                                           # each test has its own
    program = "#!/bin/sh\n# L %s\n%s\n" % (v, body)                             # stands in for L
    for b in BUILDS:                                                            # whichever this processor takes
        put(path + "/pelle-eval-" + b, program)                                 # no x, like a download
        if jit:                                                                 # the archive of L with its JIT library
            archive("%s/l-%s-%s.tar.gz" % (path, v, b), {                       # it has the build in its name
                "l": program.replace("# L", "# JIT"), "libl_jit.so": "jit" + v, # marked, to tell the two apart
                "LICENSE": "free", "LICENSE.jit": "LLVM"})                      # and no RELEASE yet
        archive("%s/l-sdk-%s-%s.tar.gz" % (path, v, b), {                       # for one build
            "lib/libl.so.5": "libl " + v, "lib/libl.so": "->libl.so.5",         # a library and its link
            "include/l.h": "/* %s */" % v, "include/a b.h": v,                  # names with a blank are removed like others
            "rust/Cargo.toml": "# " + v})                                       # the version is in each
    for x, q in ("parquet", "pq.q"), ("clickhouse", "ch.q"), ("sql", "sql.q"):  # the plugins
        archive("%s/l-%s-%s-%s.tar.gz" % (path, x, v, PLAT), {                  # for one platform
            "libl_%s.so" % x: x + v, q: "/ %s\n" % v, "plan.q": "/ plan\n",     # what the installer takes
            "LICENSE": "free", "README.md": "not taken"})                       # and what it leaves
    f = {"l/__init__.py": "v = %r\n" % v, "lpy/__init__.py": "",                # both have to import
         "lpy/_lib/p.q": "/ p %s\n" % v}                                        # what p.q of the place loads
    w = "%s/l_native-%s-" % (path, v)                                           # two kinds of l-native
    wheel(w + "1lpy-%s-%s-%s.whl" % (CP, CP, TAG), "l-native", f)               # with lPy, for this Python
    wheel(w + "cp310-abi3-%s.whl" % TAG, "l-native", {"l/__init__.py": ""})     # without, for any
    wheel("%s/l_client-%s-cp310-abi3-%s.whl" % (path, v, TAG), "l-client", {})  # the client
    put(path + "/l-debug-%s.vsix" % v, "vsix")                                  # for VS Code
    put(path + "/kdbcapi-%s.so" % PLAT, "kapi " + v)                            # what L loads plugins for k.h through
    for name in os.listdir(path):                                               # a release that lacks something
        if any(re.search(p, name) for p in without):                            # by a part of its name
            os.remove(path + "/" + name)                                        # this program made it
    sums(path)                                                                  # of those that are left


def sums(path):                                                                 # SHA256SUMS.txt over the files in PATH
    lines = []                                                                  # one for each
    for name in sorted(os.listdir(path)):                                       # by its bare name
        if name != "SHA256SUMS.txt":                                            # not over itself
            with open(path + "/" + name, "rb") as f:                            # archives aren't text
                h = hashlib.sha256(f.read()).hexdigest()                        # as sha256sum prints it
            lines.append("%s  %s\n" % (h, name))                                # in its form
    put(path + "/SHA256SUMS.txt", "".join(lines))                               # in place of an old one


class Box:                                                                      # a home of its own for one test
    def __init__(self, top, opt):                                               # TOP is removed at the end
        self.top, self.sh, self.uv = top, opt.sh, opt.uv                        # the options of this program
        self.home, self.bin = top + "/home", top + "/bin"                       # HOME, and stand-ins
        self.place, self.gh = self.home + "/l", top + "/gh"                     # the usual place; gh's releases
        os.makedirs(self.home), os.makedirs(self.bin)                           # both empty
        os.makedirs(top + "/tmp")                                               # to see what stays there
        self.env = {"HOME": self.home, "SHELL": "/bin/bash",                    # nothing else of the user's
                    "PATH": self.bin + ":/usr/bin:/bin:/usr/sbin",              # stand-ins come first
                    "TMPDIR": top + "/tmp", "RUSTUP_HOME": top + "/none"}       # so no rustup starts
        self.py = ["--python=pip", "--python-program", PYTHON]                  # the environments' Python
        self.rel("1"), self.rel("2")                                            # two releases

    def rel(self, v, name=None, **how):                                         # make a release
        release(self.dir(name or v), v, **how)                                  # in a folder of its own

    def dir(self, name):                                                        # where it is
        return "%s/rel %s" % (self.top, name)                                   # --from may have a blank

    def run(self, *args, script=SCRIPT, **env):                                 # install.sh without a terminal
        p = subprocess.run([self.sh, script, *args], cwd=self.top,              # not in the checkout
                           env=dict(self.env, **env), text=True,                # variables of this call
                           stdin=subprocess.DEVNULL, timeout=300,               # no answers
                           stdout=subprocess.PIPE, stderr=subprocess.STDOUT)    # in the order of writing
        self.rc, self.out = p.returncode, p.stdout                              # for the checks
        return self.rc                                                          # most tests look at it first

    def ok(self, *args, **env):                                                 # the same, and it has to work
        assert self.run(*args, **env) == 0, self.out                            # else show all of it

    def yes(self, v, *args, **env):                                             # install release V with the defaults
        self.ok("--yes", "--from", self.dir(v), *args, **env)                   # and with other options

    def no(self, rc, text, *args, **env):                                       # it has to fail with RC and say TEXT
        got = self.run(*args, **env)                                            # whatever it printed is in out
        assert got == rc and text in self.out, "rc %d: %s" % (got, self.out)    # both matter

    def talk(self, answers, *args):                                             # install.sh at a terminal
        pid, fd = pty.fork()                                                    # the child has a terminal of its own
        if pid == 0:                                                            # which install.sh can ask at
            os.chdir(self.top)                                                  # as in run
            os.execve(self.sh, [self.sh, SCRIPT, *args], self.env)              # it doesn't come back
        out, left = b"", list(answers)                                          # answers in their order
        while True:                                                             # until the terminal closes
            try:                                                                # Linux ends with an error
                part = os.read(fd, 4096)                                        # what was printed
            except OSError:                                                     # the child is gone
                break                                                           # like an empty read
            if not part:                                                        # the end on a Mac
                break                                                           # nothing more comes
            out += part                                                         # with the echo of the answers
            if out.endswith(b"] "):                                             # a question ends like this
                line = left.pop(0) if left else "n"                             # too many questions: refuse
                os.write(fd, line.encode() + b"\n")                             # and the return key
        self.rc = os.waitpid(pid, 0)[1] >> 8                                    # its exit status
        self.out = out.decode().replace("\r\n", "\n")                           # a terminal's line ends
        assert not left, "never asked: %s\n%s" % (left, self.out)               # each answer was used
        return self.rc                                                          # as run does

    def tree(self, top=None, skip=("python",)):                                 # what is in the place
        top, all = top or self.place, {}                                        # path: text, or a link's target
        for d, dirs, files in os.walk(top):                                     # hidden ones too
            dirs[:] = [x for x in dirs if x not in skip]                        # an environment has other names
            for f in files + [x for x in dirs if os.path.islink(d + "/" + x)]:  # links to folders are links
                p = os.path.join(d, f)                                          # the whole path
                if os.path.islink(p):                                           # not followed
                    all[p[len(top) + 1:]] = "->" + os.readlink(p)               # where it points
                elif ".installed" not in p:                                     # the notes differ by the answers
                    with open(p, "rb") as h:                                    # any bytes
                        all[p[len(top) + 1:]] = h.read()                        # compared as they are
        return all                                                              # two of them can be compared

    def version(self):                                                          # which L is in the place
        return get(self.place + "/bin/l").split("\n")[1]                        # "# L 1"

    def tidy(self):                                                             # nothing of a run may be left
        for x in ".new", ".old":                                                # its two work folders
            assert not os.path.lexists(self.place + "/" + x), x                 # also no broken link
        assert not os.listdir(self.top + "/tmp"), os.listdir(self.top + "/tmp") # nor its small notes


def t_fresh(b):                                                                 # a first install, and each file's place
    b.yes("1", *b.py)                                                           # with everything
    t, p = b.tree(), b.place                                                    # what came
    want = ["bin/l", "lib/libl.so", "lib/libl_sql.so", "include/l.h", "env.sh", # some of each kind
            "q/pq.q", "q/plan.q", "rust/Cargo.toml", "examples/c/02_embed.c",   # examples of the checkout
            "examples/lpy/example.q", "rust/examples/plugin.rs", "sql.q",       # also the crate's
            "lib/pkgconfig/libembedl.pc", "vscode/l-debug-1.vsix", "p.q",       # what the installer writes
            ARCH + "/pq.q", "install.sh", "lib/licences/sql/LICENSE",           # and links
            ARCH + "/kdbcapi.so",                                               # from its file for the platform
            "examples/pq.q", "examples/ch.q", "examples/sql.q",                 # the plugins' examples load ../NAME.q
            "examples/feed/README.md", "examples/feed/tick.q",                  # the feedhandlers, with what they need
            "examples/feed/c/feed.c", "examples/feed/rust/src/main.rs",         # in each language
            "examples/feed/lpy/feed.q"]                                         # Python's is looked for below
    assert not [x for x in want if x not in t], sorted(t)                       # all are there
    for x in t:                                                                 # no link may lead to nothing
        assert os.path.exists(p + "/" + x), x                                   # exists follows it
    f = p + "/examples/feed/rust/"                                              # the feedhandler names the crate
    assert os.path.exists(p + "/examples/feed/python/feed.py")                  # tree() passes over every folder python
    crate = re.search('path = "(.*)"', get(f + "Cargo.toml"))[1]                # from its own folder
    crate = os.path.normpath(f + crate)                                         # as cargo reads it
    assert crate == p + "/rust", crate                                          # which lies elsewhere in a checkout
    r = [p + "/python/bin/python", "-c", "import l, lpy; print(l.v)"]           # L's Python
    assert subprocess.check_output(r, text=True) == "1\n"                       # has this release
    assert "site-packages/lpy/_lib/p.q" in get(p + "/p.q")                      # and L loads its q file
    assert get(b.home + "/" + RC).count(BLOCK) == 1                             # the shell finds it
    own = json.loads(t["agent/.claude-plugin/plugin.json"])                     # the plugin for Claude Code
    want = [x[2:] + "/SKILL.md" for x in own["skills"]]                         # a page for each language
    text = json.dumps([own["lspServers"], own["hooks"]])                        # its servers and its script
    want += re.findall(r"\$\{CLAUDE_PLUGIN_ROOT\}/([^\"]+)", text)              # each file or folder that they name
    assert "dbg/lsp/lsp.q" in want and "ffi/c" in want, want                    # there are some
    lost = [x for x in want if not os.path.exists(p + "/agent/" + x)]           # no name may lead to nothing
    assert not lost, lost                                                       # or Claude Code says so at each start
    assert t["agent/ffi/c/l.h"] == t["include/l.h"]                             # clangd shows the l.h of this release
    assert "agent/dbg/lsp/names.txt" in t                                       # the q server reads it
    assert p + "/agent/dbg/lsp/README.md" in b.out, b.out                       # an editor's way to q
    b.tidy()                                                                    # and no leftovers


def t_again(b):                                                                 # the same release once more changes nothing
    b.yes("1", *b.py)                                                           # the first time
    old, rc = b.tree(), get(b.home + "/" + RC)                                  # as it is now
    b.yes("1")                                                                  # with the answers of the first time
    assert b.tree() == old and get(b.home + "/" + RC) == rc                     # no second block
    b.tidy()                                                                    # nor other traces


def t_kapi(b):                                                                  # the library for k.h is always of L's own release
    a, f = [*NOPY, "--shell-file=none"], ARCH + "/kdbcapi.so"                   # no more than it needs
    hand = put(b.place + "/" + f, "by hand")                                    # all that is there: as the manual says
    b.yes("1", *a)                                                              # no reason to refuse the place
    t = b.tree()                                                                # now
    assert t[f] == b"kapi 1" and t[f + ".yours"] == b"by hand", b.out           # the user's is kept beside it
    assert "kept     " + f + ".yours" in b.out, b.out                           # not hidden
    os.remove(hand + ".yours"), put(hand, "of an old release")                  # as after an update by an older install.sh
    b.ok("--update", "--yes", "--from", b.dir("2"))                             # L is new
    t = b.tree()                                                                # and so is this
    assert t[f] == b"kapi 2" and t[f + ".yours"] == b"of an old release"        # the two would refuse each other
    b.ok("--uninstall", "--yes")                                                # takes out only what it brought
    assert b.tree() == {f + ".yours": b"of an old release"}, b.out              # but for the user's
    shutil.rmtree(b.place), put(hand, "by hand")                                # once more by hand
    put(b.place + "/" + ARCH + "/x.so", "x")                                    # and something else
    b.no(2, "isn't from here", "--yes", "--from", b.dir("1"), *a)               # that is still somebody's folder
    shutil.rmtree(b.place), b.rel("3", without=["kdbcapi"])                     # a release that lacks it
    b.yes("3", *a)                                                              # is installed all the same
    assert "lacks kdbcapi-" in b.out and f not in b.tree(), b.out               # and the user knows


def t_update(b):                                                                # a newer release keeps the user's files
    b.yes("1", "--without=vscode", *b.py)                                       # the answer is kept too
    p = b.place                                                                 # the user adds and changes
    put(p + "/lib/mine.so", "mine"), put(p + "/q/pq.q", "changed")              # among our files
    put(p + "/data/t", "data"), put(p + "/examples/c/a b/x", "deep")            # beside them, and with a blank
    put(p + "/python/" + SITE + "/own.py", "")                                  # a package of his own in L's Python
    b.ok("--update", "--yes", "--from", b.dir("2"))                             # no other option
    t = b.tree()                                                                # now
    assert b.version() == "# L 2" and t["q/pq.q"] == b"/ 2\n", b.out            # all of it is new
    assert t["lib/mine.so"] == b"mine" and t["q/pq.q.yours"] == b"changed"      # his stay
    assert t["data/t"] == b"data" and t["examples/c/a b/x"] == b"deep"          # untouched
    assert not [x for x in t if x.startswith("vscode")]                         # still left out
    r = [p + "/python/bin/python", "-c", "import l, own; print(l.v)"]           # L's Python, updated in place
    assert subprocess.check_output(r, text=True) == "2\n"                       # and his package is there
    b.tidy()                                                                    # no work folder


def t_less(b):                                                                  # a later install without a piece
    b.yes("1", *NOPY)                                                           # with ClickHouse
    b.yes("2", "--without", "clickhouse,python")                                # now without
    t = b.tree()                                                                # what is left
    left = [x for x in t if "clickhouse" in x or "ch.q" in x]                   # a file or a link
    assert left == ["agent/fdi/clickhouse/SKILL.md"], left                      # plugin.json names every page
    b.yes("2", "--without=python")                                              # and with it again
    assert "lib/libl_clickhouse.so" in b.tree()                                 # it is back


def t_uninstall(b):                                                             # nothing is left but what isn't ours
    rc = put(b.home + "/" + RC, "alias a=b")                                    # no line end, as some editors do
    b.yes("1", *b.py)                                                           # with a block in it now
    b.ok("--uninstall", "--yes")                                                # and out again
    assert not os.path.lexists(b.place), b.out                                  # the place is gone
    assert get(rc) == "alias a=b\n", get(rc)                                    # the line end stays
    assert not [x for x in os.listdir(b.home) if ".l-" in x]                    # and no draft of it stays
    b.yes("1", *b.py)                                                           # now with files of the user
    put(b.place + "/q/pq.q", "changed"), put(b.place + "/lib/m/x", "")          # one changed, one added
    b.ok("--uninstall", "--yes", script=b.place + "/install.sh")                # also by the copy in the place
    assert set(b.tree()) == {"q/pq.q", "lib/m/x"}, b.tree()                     # only these
    assert "q (1 files)" in b.out and "lib (1 files)" in b.out, b.out           # and they are named
    b.no(2, "no L of this script", "--uninstall", "--yes")                      # there is nothing to do now
    b.no(2, "isn't from here", "--yes", "--from", b.dir("1"))                   # nor may an install take them


def t_sums(b):                                                                  # files that aren't those of the release
    d = b.dir("1") + "/"                                                        # damaged step by step
    name = [x for x in os.listdir(d) if x.startswith("l-sql-")][0]              # the archive of a plugin
    with open(d + name, "ab") as f:                                             # a byte more
        f.write(b"x")                                                           # tar wouldn't see it
    a = ["--yes", "--from", d, *NOPY]                                           # the same call each time
    b.no(1, name + " is damaged", *a)                                           # named
    put(d + "SHA256SUMS.txt", "")                                               # an empty list
    b.no(1, "isn't in SHA256SUMS.txt", *a)                                      # isn't a yes
    os.remove(d + "SHA256SUMS.txt")                                             # no list at all
    b.no(1, "no SHA256SUMS.txt", *a)                                            # neither
    assert os.listdir(b.home) == []                                             # nothing was changed
    b.tidy()                                                                    # and nothing is left over


def t_missing(b):                                                               # a release that lacks a piece
    b.rel("3", without=["l-sql-", "vsix"])                                      # two of them
    b.no(1, "--without sql,vscode", "--yes", "--from", b.dir("3"), *NOPY)       # says what to type
    b.yes("3", *NOPY, "--without", "sql,vscode")                                # and that works
    b.rel("4", without=["l-sdk-"])                                              # one that has to be there
    b.no(1, "needs L and the SDK", "--yes", "--from", b.dir("4"), *NOPY)        # no way around it
    if not MAC:                                                                 # only the files that run on every Linux machine
        b.rel("5", without=["avx512"])                                          # and a user who wants others
        a = ["--yes", "--from", b.dir("5"), *NOPY, "--cpu"]                     # also what an AVX-512 machine takes by itself
        b.no(1, "add --cpu lin-avx2", *a, "lin-avx512")                         # names the way out
        b.yes("5", *NOPY, "--cpu", "lin-avx2")                                  # and that works
    for f in os.listdir(b.dir("2")):                                            # two releases in one folder
        shutil.copy(b.dir("2") + "/" + f, b.dir("1"))                           # L itself has the same name
    b.no(1, "one release only", "--yes", "--from", b.dir("1"), *NOPY)           # no guess
    assert b.version() == ("# L 3" if MAC else "# L 5")                         # the installed one still stands


def t_pieces(b):                                                                # what a newer SDK archive brings itself
    d = b.dir("1") + "/"                                                        # the first release, changed
    f = {"lib/libl.so": "x", "include/l.h": "", "rust/examples/own.rs": "own",  # a crate with its examples
         "rust/tests/own.rs": "own", "lib/pkgconfig/libl.pc": "own",            # and one of the two .pc files
         "RELEASE": "tag-1"}                                                    # which release it is
    for x in BUILDS:                                                            # for each processor
        archive("%sl-sdk-1-%s.tar.gz" % (d, x), f)                              # in place of the old one
    sums(d), b.yes("1", *NOPY)                                                  # the list fits again
    t = b.tree()                                                                # what came
    assert t["rust/examples/own.rs"] == t["lib/pkgconfig/libl.pc"] == b"own"    # the archive's own
    assert "rust/examples/plugin.rs" not in t                                   # not mixed with the checkout's
    assert b"-lembedl" in t["lib/pkgconfig/libembedl.pc"]                       # the missing one is made
    assert get(b.place + "/.installed/version") == "tag-1\n"                    # the tag is known
    archive("%sl-sql-1-%s.tar.gz" % (d, PLAT), {                                # an archive of another release
        "libl_sql.so": "", "sql.q": "", "RELEASE": "tag-2"})                    # by a name that fits
    sums(d)                                                                     # and a list that fits too
    b.no(1, "another file of tag-2", "--yes", "--from", d)                      # is found out
    assert b.tree() == t                                                        # and changes nothing


def t_jit(b):                                                                   # L with its JIT library, and L alone
    b.yes("1", *NOPY)                                                           # a release without the archive
    assert b.version() == "# L 1" and "bin/libl_jit.so" not in b.tree()         # so it is the program alone
    assert "JIT" not in b.out, b.out                                            # and nothing is said of a library that nobody asked for
    b.rel("3", jit=True)                                                        # one that has both
    b.ok("--update", "--yes", "--from", b.dir("3"))                             # from the one to the other
    t = b.tree()                                                                # the place now
    assert b.version() == "# JIT 3" and t["bin/libl_jit.so"] == b"jit3", b.out  # both of the archive
    for x in "l", "libl_jit.so":                                                # L looks beside its own file
        assert not os.path.islink(b.place + "/bin/" + x), x                     # no link may lead it away
    assert t["lib/licences/l/LICENSE.jit"] == b"LLVM"                           # the licence of what is inside
    put(b.place + "/bin/tool", "mine")                                          # a program of the user
    b.yes("3"), b.ok("--update", "--yes", "--from", b.dir("2"))                 # again, and back to one without
    t = b.tree()                                                                # the old library would be refused
    assert b.version() == "# L 2" and "bin/libl_jit.so" not in t, b.out         # so it has to go
    assert "lib/licences/l/LICENSE.jit" not in t and t["bin/tool"] == b"mine"   # and only that
    os.remove(b.place + "/bin/tool"), b.yes("3")                                # with it once more
    b.ok("--uninstall", "--yes")                                                # every file of it is known
    assert not os.path.exists(b.place), b.out                                   # so nothing is left
    b.rel("4", jit=True, without=["pelle"], body='echo "jit off"; ' + GOOD)     # the archive alone; its library fails
    b.yes("4", *NOPY)                                                           # L works all the same
    assert "can't use its JIT library" in b.out and "jit off" in b.out, b.out   # but the user is told


def t_trial(b):                                                                 # an L that doesn't work here
    b.yes("1", *NOPY)                                                           # a good one is in the place
    old = b.tree()                                                              # which has to survive
    said = "this 30-day evaluation term is invalid or expired"                  # as L says it
    b.rel("3", body='echo "l: %s"; exit 3' % said)                              # and ends
    b.rel("4", body="echo \"'nyi\"")                                            # an error in a plugin
    b.no(3, said, "--update", "--yes", "--from", b.dir("3"))                    # with L's own status
    b.no(1, "'nyi", "--update", "--yes", "--from", b.dir("4"))                  # and what it said
    assert b.tree() == old                                                      # nothing was changed
    b.tidy()                                                                    # nor left behind


def t_places(b):                                                                # where L can and can't be
    a = ["--yes", "--from", b.dir("1"), *NOPY, "--dir"]                         # then the place
    b.no(2, "can't have a blank", *a, b.home + "/my l")                         # a rule, and it says so
    for bad in "a:b", "a,b", "a;b", "a$b", "a'b", 'a"b', "a*b", "a[b", "a]b":   # signs with a meaning
        b.no(2, "can't have a sign", *a, b.home + "/" + bad)                    # to a shell or a linker
    b.no(2, "over 200 bytes", *a, b.home + "/" + "x" * 200)                     # L keeps 256
    b.no(2, "a folder of its own", *a, b.home + "/")                            # not the home itself
    b.no(2, "a folder of its own", *a, b.home + "/.")                           # by another name either
    b.no(2, "a folder of its own", *a, "/")                                     # nor everything
    b.no(2, "a folder of its own", *a, "/.")                                    # by this name neither
    for x in "/x/..", "/x/../l", "/..":                                         # a way back, also from a folder that is not there
        b.no(2, "has a .. in it", *a, b.home + x)                               # it would end in the home, or beside it
    put(b.home + "/busy/bin/x", "")                                             # somebody else's bin
    b.no(2, "has a bin that isn't from here", *a, b.home + "/busy")             # never taken over
    assert not os.path.exists(b.place)                                          # up to here nothing was made
    b.ok(*a, "~/opt/größe/")                                                    # letters of any language
    b.place = b.home + "/opt/größe"                                             # from the root, without the /
    assert "export LHOME=" + b.place in get(b.place + "/env.sh")                # L needs it for such a place
    b.ok("--uninstall", "--yes", "--dir", b.place)                              # it can go again


def t_denied(b):                                                                # places that can't be written
    if os.getuid() == 0:                                                        # root may write everywhere
        raise Skip("needs a user who isn't root")                               # as in a container
    os.makedirs(b.home + "/ro"), os.chmod(b.home + "/ro", 0o555)                # read-only
    a = ["--yes", "--from", b.dir("1"), *NOPY]                                  # the same call
    b.no(1, "may you write there?", *a, "--dir", b.home + "/ro/l")              # the folder above it
    b.no(1, "can't write to", *a, "--dir", b.home + "/ro")                      # the place itself
    rc = put(b.home + "/" + RC, "alias a=b\n", 0o444)                           # a shell file that is protected
    b.no(1, "can't write " + rc, *a)                                            # L is installed all the same, and the status says so
    assert "env.sh ] && ." in b.out and "done " in b.out, b.out                 # with the line to add
    assert get(rc) == "alias a=b\n"                                             # which wasn't touched
    assert not [x for x in os.listdir(b.home) if ".l-" in x]                    # and no draft of it stays
    os.chmod(b.home + "/ro", 0o755)                                             # so that it can be removed


def t_shells(b):                                                                # which file each shell gets
    fish = ".config/fish/conf.d/l.fish"                                         # fish has a folder for that
    files = {"/bin/zsh": ".zshrc", "/bin/bash": RC, "/usr/bin/fish": fish}      # by the user's SHELL
    for sh, rc in dict(files, **{"/bin/sh": ".profile"}).items():               # and one for all others
        for text in None, "# mine\n":                                           # the file is absent, or there
            f = b.home + "/" + rc                                               # what is written
            if text:                                                            # of the user
                put(f, text, 0o600)                                             # with a mode of its own
            b.yes("1", *NOPY, SHELL=sh)                                         # each time from the start
            assert get(f).count(BLOCK) == 1, get(f)                             # in it once
            assert get(f).startswith(text or BLOCK), get(f)                     # after what was there
            assert not text or os.stat(f).st_mode & 0o777 == 0o600              # the mode stays
            b.ok("--uninstall", "--yes")                                        # and out again
            left = get(f) if os.path.exists(f) else None                        # as it was before,
            assert left == text, left                                           # also if it wasn't there
    put(b.home + "/.profile", ""), b.yes("1", *NOPY, SHELL="/bin/sh")           # an empty one of the user
    b.ok("--uninstall", "--yes")                                                # isn't ours
    assert os.path.exists(b.home + "/.profile")                                 # so it stays
    os.makedirs(b.top + "/dots"), os.remove(b.home + "/.zshrc")                 # a shell file kept elsewhere
    put(b.top + "/dots/z", "# far\n")                                           # as dotfile tools do
    os.symlink(b.top + "/dots/z", b.home + "/.zshrc")                           # with a link in its place
    b.yes("1", *NOPY, SHELL="/bin/zsh")                                         # written through the link
    assert os.path.islink(b.home + "/.zshrc")                                   # which is still one
    assert BLOCK in get(b.top + "/dots/z")                                      # the far file has it
    b.ok("--uninstall", "--yes")                                                # out again, and a run that breaks off
    put(b.top + "/dots/z", "# far\n")                                           # the file as it was
    put(b.place + "/.installed/mark", MARK + "\n")                              # by this script
    old = put(b.place + "/.installed/shell-file.before", "# kept\n")            # a copy of that run
    b.yes("1", *NOPY, SHELL="/bin/zsh")                                         # the next start
    assert get(old) == "# kept\n"                                               # never writes over it
    assert os.listdir(b.top + "/dots") == ["z"]                                 # no draft stays
    b.yes("1", "--shell-file", "none")                                          # the user has changed his mind
    assert get(b.top + "/dots/z") == "# far\n"                                  # so it is taken out
    end = "# <<< L <<<"                                                         # the block's last line
    line = "[ -r /x/env.sh ] && . /x/env.sh"                                    # the line between, as we write it
    for x in ([BLOCK, "b"], [end, "a"], [end, line, BLOCK],                     # never written so by this script: half a block, a wrong order,
              [BLOCK, line, "mine", end], [BLOCK, line, BLOCK],                 # a line more, two beginnings,
              [BLOCK, "mine", end], [BLOCK, line, end] * 2):                    # a line of the user instead of ours, and twice
        x = "a\n" + "\n".join(x) + "\nb\n"                                      # between lines of the user
        f = put(b.home + "/odd", x, 0o600)                                      # the user edited it by hand
        a = ["--from", b.dir("2"), *NOPY, "--shell-file=" + f]                  # it is named each time
        for job in [], ["--update"]:                                            # the first run, and the next one
            b.no(1, "a block of L that was changed, at line", "--yes", *a, *job)# said, and the status is 1
            assert get(f) == x and b.version() == "# L 2", get(f)               # no line is touched; L itself is there
        put(b.place + "/.installed/shell-file", f + "\n")                       # as if it had been ours once
        b.no(1, "at line", "--uninstall", "--yes")                              # the uninstall leaves it alone too
        assert get(f) == x and not os.path.exists(b.place), b.out               # and removes all the rest
        assert not [x for x in os.listdir(b.home) if ".l-" in x]                # no draft stays
    if MAC:                                                                     # bash reads the first of three files there
        for x in ".profile", ".bash_login", ".bash_profile":                    # so the one that the user has is taken
            for y in ".profile", ".bash_login", ".bash_profile":                # only that one is there
                if os.path.exists(b.home + "/" + y):                            # of the runs before
                    os.remove(b.home + "/" + y)                                 # this test's own
            put(b.home + "/" + x, "# mine\n"), b.yes("1", *NOPY)                # a proposal, as nobody names one
            assert BLOCK in get(b.home + "/" + x), b.out                        # no second file switches it off
            b.ok("--uninstall", "--yes")                                        # for the next one


def t_env(b):                                                                   # the variables in real shells
    b.yes("1", *NOPY, "--set=LD_LIBRARY_PATH")                                  # one more than usual
    p = b.place                                                                 # what they have to hold
    want = [p + "/bin:/usr/bin:/bin", p, p + "/lib/pkgconfig",                  # PATH, LHOME, PKG_CONFIG_PATH
            "" if MAC else p + "/lib"]                                          # a Mac isn't offered the last
    names = "PATH LHOME PKG_CONFIG_PATH LD_LIBRARY_PATH".split()                # in this order
    env = {"PATH": "/usr/bin:/bin", "HOME": b.home}                             # like a new shell
    for sh in "sh", "dash", "bash", "zsh", "fish":                              # those that are here
        exe = shutil.which(sh)                                                  # by this program's PATH
        if not exe:                                                             # not every machine has all
            print("           not run  no", sh, "here")                         # said, not passed over
            continue                                                            # the next one
        f = p + "/env." + ("fish" if sh == "fish" else "sh")                    # its own file
        c = ". %s; . %s; printenv PATH" % (f, f)                                # twice, for a shell in a shell
        c += "".join("; printenv %s || echo" % n for n in names[1:])            # an empty line if it isn't set
        if sh == "fish":                                                        # it has or, not ||
            c = c.replace("||", "; or")                                         # the same meaning
        out = subprocess.check_output([exe, "-c", c], env=env, text=True)       # a new process
        assert out.split("\n")[:4] == want, (sh, out)                           # each entry once
    b.yes("1", "--no-set", "PATH", "--no-set=LHOME")                            # two of them given up
    assert "bin" not in get(p + "/env.sh"), get(p + "/env.sh")                  # PATH is left alone
    b.ok("--update", "--yes", "--from", b.dir("2"))                             # and an update
    assert "bin" not in get(p + "/env.sh")                                      # remembers it


def t_ask(b):                                                                   # at a terminal
    a = ["--python-program", PYTHON]                                            # no other Python is looked for
    d = ["", b.dir("1"), "", "pip", "", "", "", ""] + LD + [""]                 # mostly the return key
    assert b.talk(d + ["n"], *a) == 0, b.out                                    # no at the last question
    assert "Nothing was changed." in b.out and not os.listdir(b.home), b.out    # and it is true
    assert b.talk(d + [""], *a) == 0 and not os.listdir(b.home)                 # the return key is a no there
    n = ["", b.dir("1"), "n", "none", "n", "maybe", "n", "y"] + LD              # other answers, one unclear
    assert b.talk(n + ["~/my rc", "y"]) == 0, b.out                             # a file with a blank
    t = b.tree()                                                                # what came of it
    assert "sql.q" not in t and "p.q" not in t, sorted(t)                       # no SQL, no Python
    assert b"PKG_CONFIG_PATH" in t["env.sh"], t["env.sh"]                       # yes to this one
    assert b"LHOME" not in t["env.sh"] and b"bin" not in t["env.sh"]            # no to these two
    assert "Please type y or n." in b.out, b.out                                # after "maybe"
    assert BLOCK in get(b.home + "/my rc")                                      # the answer's file
    assert b.talk(["y"], "--uninstall") == 0 and not os.path.exists(b.place)    # it asks once
    x = [b.home + "/a b", b.home + "/ok", b.dir("1"), "", "none"]               # a place that can't be
    b.talk(x + ["", ""] + LD + ["", "n"])                                       # is asked again; LHOME isn't
    assert "can't have a blank" in b.out and "isn't ~/l" in b.out, b.out        # and it says why
    b.no(2, "no terminal to ask at", "--from", b.dir("1"))                      # without one: --yes, or nothing
    b.no(2, "no terminal to ask at", "--uninstall")                             # for every job


def t_dry(b):                                                                   # --dry-run writes nothing
    a = ["--from", b.dir("1"), "--dry-run"]                                     # without a terminal too
    b.ok(*a, *NOPY)                                                             # it shows the defaults
    assert "This will happen" in b.out and "SHA256SUMS.txt" in b.out            # the plan and the files
    assert not os.listdir(b.home)                                               # no folder either
    b.yes("1", *NOPY)                                                           # now there is something
    old = b.tree()                                                              # that must not change
    b.ok("--dry-run", "--uninstall"), b.ok("--dry-run", "--update", *a)         # by any job
    assert b.tree() == old                                                      # and it didn't


def t_words(b):                                                                 # mistakes in the command line
    for a in (["--foo"], ["x"], ["--dir"], ["--from="], ["--set", "HOME"],      # words and values
              ["--without", "sqll"], ["--python=conda"], ["--cpu", "arm"],      # of the same kind as good ones
              ["--venv", b.top], ["--update"]):                                 # each is wrong for its own reason
        a = a if a[0] in ("--dir", "--from=") else a + ["--from", b.dir("1")]   # nothing else is missing
        assert b.run("--yes", *a) == 2, (a, b.rc, b.out)                        # 2: wrong use
    assert not os.listdir(b.home)                                               # and nothing was done
    b.ok("--help")                                                              # to standard output
    for x in re.findall(r"^ +(--[a-z-]+)\)", get(SCRIPT), re.M):                # every option that is read
        assert x in b.out, x                                                    # is explained


def github(b, web="curl"):                                                      # stand-ins for the network and for gh
    d = b.top + "/usr"                                                          # the system's programs, but for these
    os.makedirs(d)                                                              # a link to each
    for f in [x + "/" + n for x in ("/usr/bin", "/bin") for n in os.listdir(x)]:# the first one counts
        n = os.path.basename(f)                                                 # no real one may start
        if n not in ("curl", "wget", "gh") and not os.path.lexists(d + "/" + n):# /bin can be /usr/bin
            os.symlink(f, d + "/" + n)                                          # under its own name
    b.env["PATH"] = b.bin + ":" + d + ":/usr/sbin"                              # for all that follows
    b.env["GIT_DIR"] = b.top + "/none"                                          # a tag of this checkout would be taken first
    b.env["WEB_DIR"] = b.env["GH_DIR"] = b.gh                                   # both have the same releases
    for v in "1", "2":                                                          # two of them
        shutil.copytree(b.dir(v), "%s/v%s" % (b.gh, v))                         # by their tags
    if web:                                                                     # one of the two, or none
        stand_in(b.bin + "/" + web, "web")                                      # it looks at its own name


def t_web(b, web="curl"):                                                       # a download without a sign-in
    github(b, web)                                                              # there is no gh
    a = ["--yes", *NOPY]                                                        # the usual call
    b.ok("--dry-run", *a)                                                       # only the names are read
    assert "download v2 from github.com" in b.out, b.out                        # the newest
    assert not os.path.exists(b.place)                                          # and nothing is written
    for way, tag, text in (                                                     # each says what it is
            ("down", "v2", "resolve host"), ("cut", "v2", "cut short"),         # in the program's own words
            ("bad", "v2", "its checksum is wrong"),                             # that is no fault of the network
            ("", "v9", "no release v9 in l-labs/l-sdk")):                       # a wrong tag
        b.no(1, text, *a, "--release", tag, WEB=way)                            # and fails
        assert "gh" not in re.findall(r"\w+", b.out), b.out                     # a sign-in wouldn't help
        assert not os.path.exists(b.place), b.out                               # nothing came of it
    b.ok(*a, "--release", "v1")                                                 # a certain one
    assert b.version() == "# L 1"                                               # came
    old = b.tree()                                                              # it has to stay
    for way in "down", "cut", "bad", "private":                                 # an update that fails
        b.no(1, "", "--update", "--yes", WEB=way)                               # for any reason
        assert b.tree() == old, way                                             # changes nothing
        b.tidy()                                                                # and leaves nothing
    os.remove(b.gh + ".log")                                                    # what the next one asks for
    b.ok("--update", "--yes")                                                   # without a tag
    assert b.version() == "# L 2", b.out                                        # is the other
    log = get(b.gh + ".log")                                                    # every address
    assert "/latest" in log and "/v2/SHA256SUMS.txt" in log, log                # these come first
    assert "whl" not in log, log                                                # only what is needed
    b.tidy()                                                                    # the archives are gone


def t_wget(b):                                                                  # the same where there is no curl
    t_web(b, "wget")                                                            # with its own options and its own form of the headers


def t_gh(b):                                                                    # GitHub shows nothing without a sign-in
    github(b), b.env.update(WEB="private")                                      # so curl gets a 404
    a = ["--yes", *NOPY]                                                        # the usual call
    b.no(1, "https://cli.github.com", *a)                                       # there is no gh
    assert "curl or wget" in b.out and "--from DIR" in b.out, b.out             # every way is named
    stand_in(b.bin + "/gh", "gh")                                               # now it is there
    b.no(1, "gh auth login", *a, GH_AUTH="1")                                   # but not signed in
    b.no(1, "release not found", *a, "--release", "v9")                         # a wrong tag, in its words
    b.no(1, "gh didn't get", *a, GH_CUT="1")                                    # the network went away
    assert not os.path.exists(b.place)                                          # nothing came of these
    b.ok(*a, "--release", "v1")                                                 # a certain one
    assert b.version() == "# L 1"                                               # came
    os.remove(b.bin + "/curl")                                                  # neither curl nor wget: gh will do
    b.ok("--update", "--yes")                                                   # as gh names it
    assert b.version() == "# L 2", b.out                                        # is the other
    assert "whl" not in get(b.gh + ".log")                                      # only what is needed
    b.tidy()                                                                    # the archives are gone


def packages(b):                                                                # how pip and uv find packages without a network
    d = b.top + "/pypi"                                                         # a folder of wheels
    os.makedirs(d)                                                              # empty ones, by the right names
    for x in "numpy", "pandas", "polars", "pyarrow":                            # as install.sh names them
        wheel("%s/%s-9-py3-none-any.whl" % (d, x), x, {x + ".py": ""})          # nothing is needed by them
    return {"PIP_NO_INDEX": "1", "PIP_FIND_LINKS": d,                           # for pip
            "UV_NO_INDEX": "1", "UV_FIND_LINKS": d, "UV_OFFLINE": "1"}          # for uv


def t_packages(b):                                                              # NumPy and the others, only if wanted
    e = packages(b)                                                             # a folder stands for pypi.org
    site = b.place + "/python/" + SITE + "/numpy.py"                            # NumPy stands for all four
    b.yes("1", *b.py, **e)                                                      # --yes is no yes to a download
    assert not os.path.exists(site) and "pypi" not in b.out, b.out              # not even named
    b.yes("1", "--python-packages", **e)                                        # now asked for
    assert os.path.exists(site) and "download numpy" in b.out, b.out            # and said in the plan
    b.ok("--uninstall", "--yes")                                                # they are ours
    assert not os.path.exists(b.place), b.out                                   # so they go too
    e["PIP_FIND_LINKS"] = b.top                                                 # now the download fails
    b.yes("1", *b.py, "--python-packages", **e)                                 # L is installed all the same
    assert "the download of numpy" in b.out, b.out                              # and it says so


def t_no_lib(b):                                                                # a Python that L can't open
    text = "'.. python: P has no shared library: install libpython3"            # L's own words, with its time before them
    b.rel("3", body="echo \"%s\"; %s" % (text, GOOD))                           # this L says it at every start
    b.yes("3", *NOPY)                                                           # no Python is wanted
    assert "shared library" not in b.out, b.out                                 # so nothing is lacking
    b.yes("3", "--without=vscode", *b.py)                                       # now with it
    assert "l p.q     P has no shared library" in b.out, b.out                  # the user is told, and what to install
    b.yes("1", *b.py)                                                           # an L that is content
    assert "p.q  " not in b.out, b.out                                          # says nothing


def with_uv(b):                                                                 # put uv on the PATH of B
    e = packages(b)                                                             # no network for either
    if b.uv:                                                                    # a real one was named
        os.symlink(b.uv, b.bin + "/uv")                                         # by the user
        return e                                                                # it takes no log
    stand_in(b.bin + "/uv", "uv")                                               # the stand-in
    subprocess.check_call([PYTHON, "-m", "venv", b.top + "/pip"])               # its own pip
    return dict(e, UV_LOG=b.top + "/uv.log", UV_PIP=b.top + "/pip/bin/python")  # what it needs


def t_uv(b):                                                                    # uv makes the environment where it is
    e = with_uv(b)                                                              # so it is the default
    a = ["--python-program", PYTHON]                                            # but the way isn't named
    b.yes("1", *a, "--python-packages", **e)                                    # with the packages too
    r = b.place + "/python/bin/python"                                          # L's Python
    assert "with uv" in b.out, b.out                                            # in the plan
    c = [r, "-c", "import l, lpy, numpy; print(l.v)"]                           # all of it loads
    assert subprocess.check_output(c, text=True) == "1\n"                       # and is the release's
    assert subprocess.call([r, "-c", "import pip"], stderr=-3) == 1             # uv put no pip there
    b.ok("--update", "--yes", "--from", b.dir("2"), **e)                        # uv again
    assert subprocess.check_output(c, text=True) == "2\n"                       # the new one
    b.ok("--update", "--yes", "--from", b.dir("1"), "--python=pip", **e)        # from now on with pip
    assert subprocess.check_output(c, text=True) == "1\n", b.out                # which Python brings itself
    if not b.uv:                                                                # the stand-in has a log
        assert "a cache" not in get(e["UV_LOG"])                                # nothing outside the place
    b.ok("--uninstall", "--yes", **e)                                           # both ways' files
    assert not os.path.exists(b.place), b.out                                   # are known
    b.env.update(e)                                                             # now at a terminal
    b.talk(["", b.dir("1")] + [""] * 6 + LD + ["", "n"], *a)                    # mostly the return key
    assert "uv is here" in b.out and ", with uv" in b.out, b.out                # that takes uv


def t_no_uv(b):                                                                 # uv is wanted, but isn't here
    a = ["--from", b.dir("1"), "--python-program", PYTHON]                      # nothing else is open
    b.no(2, "no uv here", "--yes", *a, "--python=uv")                           # --yes downloads nothing
    q = ["", "", "uv", "n"]                                                     # place, SQL, uv, and no
    assert b.talk(q, *a) == 2 and "no uv here" in b.out, b.out                  # so it ends
    assert "https://astral.sh/uv/install.sh" in b.out, b.out                    # the address was shown
    q = ["", "", "uv", "y", "", "", "", ""] + LD + ["", "n"]                    # now yes, but no at the end
    assert b.talk(q, *a) == 0 and "download uv from" in b.out, b.out            # it is in the plan
    assert not os.listdir(b.home)                                               # and wasn't started
    put(b.bin + "/curl", '#!/bin/sh\necho "$*" >> "$HOME/../curl.log"\n'        # stands in for the network
        'echo \'cp "$HOME/../uv" "$UV_UNMANAGED_INSTALL/uv"\'\n', 0o755)        # and for uv's installer
    b.env.update(with_uv(b))                                                    # the uv that it brings
    os.rename(b.bin + "/uv", b.top + "/uv")                                     # not on the PATH yet
    q[-1] = "y"                                                                 # and go
    assert b.talk(q, *a) == 0, b.out                                            # it came, and did its work
    assert get(b.top + "/curl.log").strip().endswith("/uv/install.sh")          # from that address
    assert os.path.exists(b.place + "/uv/uv"), b.out                            # into the place
    r = [b.place + "/python/bin/python", "-c", "import l, lpy"]                 # the environment
    assert subprocess.call(r) == 0                                              # works
    b.ok("--update", "--yes", "--from", b.dir("2"))                             # finds that uv again
    b.ok("--uninstall", "--yes")                                                # which is ours
    assert not os.path.exists(b.place), b.out                                   # so it goes


def t_venv(b):                                                                  # an environment of the user
    v = b.home + "/work"                                                        # outside the place
    subprocess.check_call([PYTHON, "-m", "venv", v])                            # made by him
    site = v + "/" + SITE + "/"                                                 # his packages
    put(site + "own.py", "")                                                    # a module of his own
    b.yes("1", "--venv", v)                                                     # gets l-native
    assert not os.path.exists(b.place + "/python"), b.out                       # none is made
    assert v + "/lib" in get(b.place + "/p.q")                                  # L loads it from there
    assert subprocess.call([v + "/bin/python", "-c", "import lpy, own"]) == 0   # beside his own
    b.ok("--update", "--yes", "--from", b.dir("2"))                             # remembers it
    assert get(site + "l/__init__.py") == "v = '2'\n"                           # and brings the new one
    b.ok("--uninstall", "--yes")                                                # takes ours out
    assert not os.path.exists(site + "lpy") and os.path.exists(site + "own.py") # and leaves his
    a = ["--yes", "--from", b.dir("1"), "--venv"]                               # those that can't be used
    b.no(2, "no environment in", *a, b.home)                                    # just a folder
    os.makedirs(b.home + "/sys/bin")                                            # looks like one
    real = PYTHON                                                               # but is a system's Python
    text = '#!/bin/sh\nexec "%s" "$@"\n' % real                                 # started by its own path
    put(b.home + "/sys/bin/python", text, 0o755)                                # in a folder that looks right
    b.no(2, "is a Python itself", *a, b.home + "/sys")                          # never touched
    d = site + "l_client-1.dist-info/METADATA"                                  # the other package with an l
    put(d, "Metadata-Version: 2.1\nName: l-client\nVersion: 1\n")               # is installed
    b.no(2, "has l-client", *a, v)                                              # they would overwrite each other


def t_pythons(b):                                                               # Pythons that won't do
    def fake(version, venv="exit 0"):                                           # answers like a Python
        put(b.bin + "/py", "#!/bin/sh\ncase $2 in *version_info*) echo %s ;;"   # which one it is
            " *GIL*) exit 0 ;; *ensurepip*) %s ;; esac\n" % (version, venv),    # and what it has
            0o755)                                                              # a program
    a = ["--yes", "--from", b.dir("1"), "--python=pip", "--python-program"]     # then the program
    for v, text in ("3.9", "lPy needs 3.10 to 3.14"), ("3.15", "lPy needs"):    # too old, too new
        fake(v)                                                                 # by its answer
        b.no(2, text, *a, b.bin + "/py")                                        # named by the user: an error
    fake("3.12", "exit 1")                                                      # as Debian packs it
    b.no(2, "sudo apt install python3.12-venv", *a, b.bin + "/py")              # the package's name
    n = ["python3"] + ["python3.%d" % i for i in range(10, 15)]                 # all that are looked for
    for x in n:                                                                 # none of them works
        put(b.bin + "/" + x, "#!/bin/sh\nexit 1\n", 0o755)                      # found before the system's
    b.yes("1", "--python=pip")                                                  # not named: L goes on without
    assert "leave out python" in b.out and "doesn't run" in b.out, b.out        # and says why
    for x in n:                                                                 # now there is one
        os.remove(b.bin + "/" + x)                                              # this test's own
    os.symlink(PYTHON, b.bin + "/python3")                                      # under the usual name
    b.ok("--update", "--yes", "--from", b.dir("1"))                             # an update
    assert os.path.exists(b.place + "/python/bin/python"), b.out                # makes up for it


def broken(b, at, when, *args):                                                 # run install.sh and kill it at a step
    cnt, pid = put(b.top + "/cnt", "0"), b.top + "/pid"                         # the step; whom to kill
    e = dict(b.env, CNT=cnt, AT=str(at), WHEN=when, PIDF=pid,                   # for the wrappers
             PATH=b.top + "/wrap:" + b.env["PATH"])                             # which come first
    c = 'echo $$ > "$PIDF"; exec "$0" "$@"'                                     # the same process goes on
    p = subprocess.run(["/bin/sh", "-c", c, b.sh, SCRIPT, *args], env=e,        # as run does
                       stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,        # nobody answers
                       stderr=subprocess.STDOUT, text=True, cwd=b.top)          # both in one text
    b.rc, b.out = p.returncode, p.stdout                                        # for the checks
    return p.returncode == -signal.SIGKILL                                      # was it stopped


def ready(b):                                                                   # what the tests with breaks begin with
    os.makedirs(b.top + "/wrap")                                                # each command that changes files
    for x in "mv", "rm", "cp", "ln", "mkdir", "rmdir", "tar", "chmod", "sync":  # of install.sh
        stand_in(b.top + "/wrap/" + x, "step", NAME=x)                          # counts, and stops
    b.yes("1", *NOPY, "--without", "clickhouse,python")                         # so the update brings a new piece
    put(b.place + "/lib/mine.so", "mine"), put(b.place + "/q/pq.q", "changed")  # files of the user
    put(b.place + "/vscode/note", "mine")                                       # in a folder that will go
    b.first = b.top + "/first"                                                  # to begin from each time
    os.rename(b.place, b.first)                                                 # links in it are relative
    b.up = ["--yes", "--from", b.dir("2"), "--without=python,vscode"]           # the update


def back(b):                                                                    # the first release again
    shutil.rmtree(b.place, True)                                                # this test's own folder
    shutil.copytree(b.first, b.place, symlinks=True)                            # with the user's files


def update_broken(b, when):                                                     # an update, killed at every step
    ready(b), back(b), b.ok(*b.up)                                              # once without a break
    old, new = b.tree(b.first), b.tree()                                        # the two states that may be
    assert new["q/pq.q.yours"] == b"changed" and "vscode/note" in new           # with the user's files
    seen, at = {"old": 0, "new": 0}, 0                                          # how often each of them
    while True:                                                                 # until no step is left
        back(b)                                                                 # from the start
        at += 1                                                                 # the next step
        if not broken(b, at, when, *b.up):                                      # it came to its end
            break                                                               # all steps were tried
        b.run("--update", "--yes", "--from", b.top + "/none")                   # the next start, with a mistake
        t = b.tree()                                                            # it puts things right first
        now = "old" if t == old else "new" if t == new else ""                  # which state is it
        assert now, "%s step %d: %s\n%s" % (when, at, sorted(                   # neither: what differs
            x for x in set(t) | set(new) if t.get(x) != new.get(x)), b.out)     # and what was said
        for x in ".new", ".old":                                                # the work folders
            assert not os.path.exists(b.place + "/" + x), (when, at, x)         # are gone
        seen[now] += 1                                                          # for the report
    assert b.rc == 0 and seen["old"] and seen["new"], (seen, b.out)             # both sides were met
    print("           stopped %s each of %d steps:" % (when, at - 1), seen)     # old or new, and nothing between


def t_break_before(b):                                                          # the step isn't done
    update_broken(b, "before")                                                  # as if the power went away


def t_break_after(b):                                                           # the step is done, the next isn't
    update_broken(b, "after")                                                   # the other side of it


def t_break_others(b):                                                          # the uninstall and the first install
    ready(b)                                                                    # an L with files of the user
    at = 1                                                                      # from the first step
    while back(b) or broken(b, at, "after", "--uninstall", "--yes"):            # stopped at each
        b.run("--uninstall", "--yes")                                           # once more
        t = b.tree()                                                            # what is left
        assert set(t) == {"lib/mine.so", "q/pq.q", "vscode/note"}, (at, t)      # only the user's
        at += 1                                                                 # until it isn't stopped
    shutil.rmtree(b.place)                                                      # now without any L before
    ends, at = at - 1, 1                                                        # a first install
    while broken(b, at, "before", *b.up):                                       # stopped in the same way
        b.run("--uninstall", "--yes")                                           # and given up
        assert not b.tree(), (at, b.out, b.tree())                              # nothing is left
        at += 1                                                                 # the next step
    print("           stopped at %d and %d steps" % (ends, at - 1))             # uninstall, install


def t_break_python(b):                                                          # killed while the environment is made
    text = '#!/bin/sh\ncase "$2 $3" in "venv /"*) mkdir -p "$3/lib"\n'          # half of one
    text += 'touch "$3/lib/x"; kill -9 $(cat "$PIDF"); exit 1; esac\n'          # and the end, of this program too
    put(b.bin + "/py", text + 'exec "%s" "$@"\n' % PYTHON, 0o755)               # else a real Python
    a = ["--yes", "--from", b.dir("1"), "--python=pip", "--python-program"]     # then the program
    os.makedirs(b.top + "/wrap")                                                # no wrapper this time
    assert broken(b, 0, "", *a, b.bin + "/py"), b.out                           # it was stopped there
    assert os.path.exists(b.place + "/python/lib/x")                            # with half an environment
    b.yes("1", *b.py)                                                           # the next start
    r = [b.place + "/python/bin/python", "-c", "import l, lpy"]                 # has a whole one
    assert subprocess.call(r) == 0 and "kept" not in b.out, b.out               # and no old half beside it
    b.ok("--uninstall", "--yes")                                                # every file of it is known
    assert not os.path.exists(b.place), b.out                                   # so nothing is left


def t_signal(b):                                                                # told to stop while old and new change places
    b.yes("1", *NOPY)                                                           # an L that will be replaced
    text = '#!/bin/sh\ncase $2 in */.old/*) kill -TERM $PPID ;; esac\n'         # at every rename of that part
    put(b.bin + "/mv", text + 'exec /bin/mv "$@"\n', 0o755)                     # which is done all the same
    b.yes("2", *NOPY), b.tidy()                                                 # it goes on to the end
    assert b.version() == "# L 2", b.version()                                  # nothing is half old, half new


def t_full(b):                                                                  # too little room on the disk
    text = "#!/bin/sh\necho head; echo d 9999 9999 2048 99% /"                  # 2 MB, as df -P says it
    put(b.bin + "/df", text + "\n", 0o755)                                      # for every folder
    a = ["--yes", "--from", b.dir("1"), *NOPY]                                  # an install that would work
    b.no(1, "has 2 MB free and needs", *a)                                      # asked before anything is unpacked
    assert not os.path.exists(b.place), b.tree()                                # and nothing was made


def t_two(b):                                                                   # two at the same time
    os.makedirs(b.place + "/.new")                                              # as if another one worked there
    put(b.place + "/.new/pid", "%d %s\n" % (os.getpid(), MARK))                 # this process does live
    b.no(1, "another install.sh works on", "--yes", "--from", b.dir("1"))       # so it waits for nobody
    put(b.place + "/.new/pid", "99999999 %s\n" % MARK)                          # and one that doesn't
    b.yes("1", *NOPY)                                                           # is swept away


def t_foreign(b):                                                               # somebody else's folder that looks like ours
    n, far = "/.new/", put(b.top + "/far/bin/l", "mine")[:-6]                   # names of ours prove nothing
    looks = [{n + "x": ""}, {n + "pid": "99999999\n", n + "READY": "new bin\n"},# a .new of another program, with a number
             {"/.old/bin/l": "a"}, {"/.installed": "stamp"}, {n[:-1]: far},     # folders, a file, a link to a folder elsewhere
             {"/.old": far}, {"/.installed": far}, {"/.installed/mark": "x"},   # a mark that says something else
             {"/.installed/files": "0  bin/l\n", "/.installed/version": "1\n"}] # notes like ours, but no mark
    def make(top, look):                                                        # lay it out
        put(top + "/doc", "mine")                                               # the user's own file
        for f, x in look.items():                                               # what looks like ours
            os.symlink(x, top + f) if x == far else put(top + f, x)             # a link, or a file
    def all():                                                                  # every byte that must stay
        got = {}                                                                # by path
        for d, _, files in os.walk(b.top):                                      # also what the links point to
            for f in files:                                                     # also in .installed, which tree() leaves out
                if "/rel " not in d and "/tmp" not in d:                        # not the releases
                    got[d + "/" + f] = get(d + "/" + f)                         # all of these are small texts
        return got                                                              # for a comparison
    c = ["--yes", "--from", b.dir("1"), *NOPY, "--shell-file=none"]             # an install that would work elsewhere
    for look in looks:                                                          # each of them
        make(b.place, look)                                                     # the whole place is foreign
        was = all()                                                             # before
        for job in c, ["--update", *c], ["--uninstall", "--yes"]:               # every job that changes something
            b.no(2, b.place, *job)                                              # is refused, and the path is named
            assert all() == was, (look, job, b.out)                             # and nothing is changed
        shutil.rmtree(b.place), b.ok(*c)                                        # now an L of ours
        if any(f.startswith("/.installed") for f in look):                      # those notes would be ours
            shutil.rmtree(b.place); continue                                    # nothing to try
        make(b.place, look)                                                     # with a foreign folder in it
        was = all()                                                             # before
        for job in c, ["--update", *c], ["--uninstall", "--yes"]:               # the same jobs
            b.no(2, "isn't from this script: move it away", *job)               # say which folder it is
            assert all() == was, (look, job, b.out)                             # L and the folder are whole
        shutil.rmtree(b.place)                                                  # gone before the next kind of link
    b.ok(*c); os.rename(b.place, b.top + "/real")                               # a real L, elsewhere
    for x in "/.installed", "/.installed/mark":                                 # and a folder with a link to its notes, or to its mark
        os.makedirs(os.path.dirname(b.place + x))                               # what the link is in
        os.symlink(b.top + "/real" + x, b.place + x)                            # it says the right thing
        for job in c, ["--update", *c], ["--uninstall", "--yes"]:               # and is refused all the same
            b.no(2, b.place, *job)                                              # by its path
        shutil.rmtree(b.place)                                                  # the place is free for the next look
    for x in ".new", ".old", ".installed":                                      # empty ones do no harm
        os.makedirs(b.place + "/" + x)                                          # such as a run that was stopped at once
    b.ok(*c), b.tidy(), b.ok("--uninstall", "--yes")                            # they are used, and go
    assert not os.path.exists(b.place), b.out                                   # nothing is left


def t_check(b):                                                                 # --check without a checkout
    b.yes("1", *NOPY)                                                           # the copy in the place
    b.rc = b.run("--check", script=b.place + "/install.sh")                     # has no tests beside it
    assert b.rc == 2 and "checkout of LSDk" in b.out, b.out                     # and says where they are
    was = b.tree()                                                              # all that is there
    b.run("--update", "--yes", "--from", b.dir("2"),                            # and no examples for a newer release
          script=b.place + "/install.sh")                                       # the same copy
    assert b.rc == 2 and "checkout of LSDk" in b.out, b.out                     # so it says where to start
    assert b.tree() == was                                                      # and takes nothing away


def with_claude(b):                                                             # put claude on the PATH of B
    stand_in(b.bin + "/claude", "claude")                                       # the stand-in
    b.conf, b.log = b.home + "/.claude", b.top + "/claude.log"                  # what it writes
    b.list = b.conf + "/plugins/known_marketplaces.json"                        # the folders that it knows


def t_claude(b):                                                                # the plugin for Claude Code, on and off
    b.no(2, "no claude on the PATH", "--yes", "--claude", "--from", b.dir("1")) # asked for, but it isn't here
    assert not os.path.exists(b.place)                                          # so nothing was begun
    b.yes("1", *NOPY)                                                           # without the option
    hand = ["marketplace add %s/agent" % b.place, "enable l@l-labs"]            # what the user can type
    assert all("claude plugin " + x in b.out for x in hand), b.out              # is shown
    with_claude(b), b.yes("1", *NOPY)                                           # now it is here
    assert not os.path.exists(b.log) and hand[0] in b.out, b.out                # --yes is no yes to that: it wasn't started
    b.yes("1", *NOPY, "--claude")                                               # now asked for
    assert "to Claude Code" in b.out and "has the plugin in" in b.out, b.out    # in the plan, and at the end
    assert '"%s/agent"' % b.place in get(b.list)                                # it knows the folder
    assert os.path.exists(b.conf + "/on")                                       # and it is on
    b.yes("1", *NOPY, "--claude")                                               # again: "already enabled" is no failure
    was = get(b.log)                                                            # what claude was asked so far
    b.ok("--update", "--yes", "--from", b.dir("2"))                             # the folder is another one now
    assert get(b.log) == was and "has the plugin in" in b.out, b.out            # at the same path, so claude isn't needed
    assert b.tree()["agent/ffi/c/l.h"] == b"/* 2 */"                            # with the new files
    b.ok("--uninstall", "--dry-run")                                            # the plan
    assert "its plugin from Claude Code" in b.out, b.out                        # says it
    b.ok("--uninstall", "--yes")                                                # off, and forgotten
    assert not os.path.exists(b.conf + "/on") and get(b.list) == "{}\n"         # as before
    assert not os.path.exists(b.place) and "NOTE" not in b.out, b.out           # and nothing is left
    b.tidy()                                                                    # no note either


def t_claude_ask(b):                                                            # the question
    with_claude(b)                                                              # it comes only if claude is here
    n = ["", b.dir("1"), "n", "none", "", "", ""] + LD + ["none"]               # all before it
    assert b.talk(n + ["", "n"]) == 0, b.out                                    # the return key
    assert "for Claude Code? [y/N]" in b.out, b.out                             # is a no
    assert "to Claude Code" not in b.out, b.out                                 # so it isn't in the plan
    assert b.talk(n + ["y", "n"]) == 0, b.out                                   # a yes, but no at the end
    assert "to Claude Code" in b.out and not os.path.exists(b.log), b.out       # in the plan, but claude wasn't started
    assert b.talk(n + ["y", "y"]) == 0, b.out                                   # and now all of it
    assert os.path.exists(b.conf + "/on"), b.out                                # on
    n = ["", b.dir("1"), "", "", ""] + LD + ["none", "y"]                       # the pieces are known now
    assert b.talk(n) == 0 and "for Claude Code?" not in b.out, b.out            # and so is the plugin: no question
    b.ok("--uninstall", "--yes")                                                # out, and one from another folder
    put(b.list, '{"l-labs": {"source": {"path": "/src/LSDk"}}}\n')              # the user's own checkout
    n = ["", b.dir("1"), "n", "none", "", "", ""] + LD + ["none", "n"]          # from the start
    assert b.talk(n) == 0 and "for Claude Code?" not in b.out, b.out            # he has the plugin: not asked either


def t_claude_not(b):                                                            # what can go wrong with it
    with_claude(b)                                                              # it is here
    a = ["--yes", "--from", b.dir("1"), *NOPY, "--claude"]                      # the same call
    for word in "marketplace", "enable":                                        # each of its two steps
        b.no(1, "didn't take the plugin", *a, CLAUDE_FAIL=word)                 # fails: status 1
        assert "no: " + word in b.out and "done " in b.out, b.out               # its own words; L is installed
    b.ok("--uninstall", "--yes")                                                # it knew the folder, but it was off
    assert get(b.list) == "{}\n" and "NOTE" not in b.out, b.out                 # forgotten all the same
    other = put(b.list, '{"l-labs": {"source": {"path": "/src/LSDk"}}}\n')      # the user's own checkout
    b.no(1, "claude plugin marketplace remove l-labs", *a)                      # isn't replaced
    assert "/src/LSDk" in get(other), get(other)                                # it still is the one
    b.ok("--uninstall", "--yes")                                                # nor is it
    assert "/src/LSDk" in get(other), get(other)                                # taken out
    os.remove(other), b.ok(*a), os.remove(b.bin + "/claude")                    # claude goes away after the install
    b.ok("--uninstall", "--yes")                                                # that is no reason to stop
    assert "marketplace remove l-labs" in b.out, b.out                          # the user is told what is left
    assert not os.path.exists(b.place), b.out                                   # which isn't in the place
    os.remove(other), with_claude(b)                                            # nothing is known now
    b.ok(*a, CLAUDE_CONFIG_DIR=b.home + "/c")                                   # its settings are elsewhere
    b.ok("--uninstall", "--yes", CLAUDE_CONFIG_DIR=b.home + "/c")               # and found there
    assert get(b.home + "/c/plugins/known_marketplaces.json") == "{}\n"         # forgotten


def main():                                                                     # run the tests that were named, or all
    p = argparse.ArgumentParser(description="the tests of install.sh")          # also --help
    p.add_argument("--sh", default="/bin/sh", help="the shell for install.sh")  # dash, bash
    p.add_argument("--uv", help="a real uv, in place of the stand-in")          # its whole path
    p.add_argument("names", nargs="*", help="only these tests")                 # fresh, update, ...
    opt = p.parse_args()                                                        # ends by itself on a mistake
    if sys.version_info[:2] not in [(3, n) for n in range(10, 15)]:             # the made-up wheels are for this one
        sys.exit("install.py: use Python 3.10 to 3.14")                         # as lPy
    done, bad, skip = 0, 0, 0                                                   # counted, each for itself
    for name, test in list(globals().items()):                                  # in the order of this file
        if name[:2] != "t_" or opt.names and name[2:] not in opt.names:         # no test, or not wanted
            continue                                                            # to the next name
        top, t0 = os.path.realpath(tempfile.mkdtemp()), time.time()             # a folder for each test
        try:                                                                    # one that fails stops no other
            test(Box(top, opt))                                                 # says nothing if all is well
            done, word = done + 1, "ok"                                         # it came to its end
        except Skip as e:                                                       # it can't run here
            skip, word = skip + 1, "not run  %s" % e                            # never a pass
        except Exception as e:                                                  # a check, or an accident
            bad, word = bad + 1, "FAILED  %s: %s" % (type(e).__name__, e)       # with all that it knows
        finally:                                                                # in any case
            shutil.rmtree(top, ignore_errors=True)                              # this program's own folder
        print("%-14s %4.1f s  %s" % (name[2:], time.time() - t0, word),         # a line for each test
              flush=True)                                                       # at once
    print("install.py: %d passed, %d failed, %d not run" % (done, bad, skip))   # the last line
    return 1 if bad or not done else 0                                          # none at all is no pass


if __name__ == "__main__":                                                      # not when it is imported
    sys.exit(main())                                                            # its status
