#!/bin/sh
# installed.sh PLACE [all]: the tests of every language, on an installed L
#
# install.sh --check starts this. The tests and examples are those of this
# checkout; L, its libraries, q files, crate and Python are those of PLACE. The
# tests look for them where a checkout has them, so a temporary folder gets
# copies of the tests, and links to the installed files between them.
# One line a test, and a total. What lacks a compiler, cargo or a package is
# "not run", never a pass. all adds the long tests of ClickHouse.
# Exit status: 0 all that ran is right, 1 something failed or nothing ran, 2
# wrong use. It is POSIX sh, like install.sh.

set -u                                                                          # a name that is not set is a mistake here
here=$(cd "$(dirname "$0")/.." && pwd)                                          # the checkout
P=${1:-$HOME/l} all=${2:-}                                                      # the place; the long ones too
[ -x "$P/bin/l" ] || { echo "installed.sh: no L in $P" >&2; exit 2; }           # nothing to test
unset L_PQ_LIB L_CH_LIB L_SQL_LIB L_LIB_DIR L_PROVIDER L_PYTHON QINIT           # the place has to do without them
unset PYTHONPATH PYTHONHOME LD_LIBRARY_PATH DYLD_LIBRARY_PATH                   # and without these
unset PKG_CONFIG_PATH CARGO_TARGET_DIR                                          # set below, for the place
. "$P/env.sh"                                                                   # as a new shell has it
PATH=$P/bin:$PATH; export PATH                                                  # also if the user didn't want that
if [ "$P" = "$HOME/l" ]; then unset LHOME; else export LHOME="$P"; fi           # L finds ~/l by itself
T=$(mktemp -d) M=$T/sdk server='' good=0 bad=0 skip=0                           # M: the tests' LSDk
clean() { [ ! "$server" ] || kill "$server" 2> /dev/null; rm -rf "${T:?}"; }    # only what this script made
trap clean EXIT; trap 'exit 1' HUP INT TERM                                     # on every way out
case $(uname) in Darwin) os=mac ;; *) os=lin ;; esac                            # a Mac has no timeout command
if command -v timeout > /dev/null; then lim="timeout 900"; else lim=; fi        # no test takes that long

result() {                                                                      # result NAME STATUS LOG
  if [ "$2" = 0 ]; then good=$((good + 1)); w="ok      "                        # right
  else bad=$((bad + 1)); w="FAILED  "; fi                                       # wrong
  printf '%s %-22s %s\n' "$w" "$1" "$(grep . "$3" | tail -n 1 | cut -c 1-90)"   # its last words
  [ "$2" = 0 ] || tail -n 25 "$3" | cut -c 1-200 | sed 's/^/         | /'       # and more if it failed
}                                                                               # a line for each test

row() {                                                                         # row NAME COMMAND..: right is status 0
  n=$1; shift                                                                   # the command is left
  case $why in "") ;; *) no "$n" "$why"; return ;; esac                         # something that it needs isn't here
  $lim "$@" > "$T/log" 2>&1 < /dev/null; result "$n" $? "$T/log"                # L reads standard input
}                                                                               # in the present folder

script() {                                                                      # script NAME FILE [TEXT]: an L script
  n=$1 rc=0                                                                     # an example has no verdict of its own
  case $why in "") ;; *) no "$n" "$why"; return ;; esac                         # as in row
  $lim l "$2" -q > "$T/log" 2>&1 < /dev/null || rc=$?                           # from the present folder
  if grep -q "^'" "$T/log"; then rc=1; fi                                       # L prints an error like this
  [ ! "${3:-}" ] || grep -qF "$3" "$T/log" || rc=1                              # what it has to say
  result "$n" "$rc" "$T/log"                                                    # now one can tell
}                                                                               # no error, and it ended

no() { skip=$((skip + 1)); printf 'not run  %-22s %s\n' "$1" "$2"; }            # no NAME REASON
part() { [ -e "$P/$1" ] || why="$2 isn't installed"; }                          # part FILE NAME: sets why
need() {                                                                        # need PROGRAM: sets why
  case $1:$os in cargo:* | pkg-config:* | *:lin) ;; *)                          # a Mac's stand-ins open a window
    xcode-select -p > /dev/null 2>&1 ||                                         # if Apple's tools aren't there
      { why="Apple's command line tools aren't here"; return; } ;; esac         # so they aren't started
  command -v "$1" > /dev/null 2>&1 || why="there is no $1 here"                 # by its name
}                                                                               # an earlier reason is replaced
has() {                                                                         # has MODULE..: sets why, before a row of Python
  why=$nopy                                                                     # no Python at all comes first
  for x; do [ "$why" ] || "$py" -c "import $x" 2> /dev/null ||                  # install.sh adds these only if it is asked to
    why="no $x in $venv: see --python-packages"; done                           # its option for all four
}                                                                               # the first one that is missing
link() { mkdir -p "$(dirname "$M/$2")" && ln -s "$P/$1" "$M/$2"; }              # link INSTALLED PATH: where a test looks
copy() { mkdir -p "$M/$1" && cp -R "$here/$1/." "$M/$1/"; }                     # copy FOLDER of the checkout

# ── one folder that looks like LSDk ─────────────────────────────────────────
copy ffi/c; rm -f "${M:?}/ffi/c/l.h"; link include/l.h ffi/c/l.h                # C, with the installed header
link lib lib                                                                    # where C's Makefile looks
mkdir -p "$M/ffi/rust"; cp -R "$P/rust/." "$M/ffi/rust/"                        # the crate of the place
copy ffi/rust/tests; copy ffi/rust/examples; ln -s "$P/lib" "$M/ffi/lib"        # it finds the libraries in ../lib
copy ffi/python/tests; copy ffi/python/examples                                 # Python's client and embedding
copy ffi/python/lpy/tests; copy ffi/python/lpy/examples                         # Python in L
copy ffi/sql/tests; copy ffi/sql/examples; copy ffi/sql/src                     # src: the names that are tested
cp "$here/ffi/sql/README.md" "$M/ffi/sql/"; link q/sql.q ffi/sql/sql.q          # README: the list that is tested
for x in parquet clickhouse; do                                                 # the two file formats
  copy fdi/$x/tests; copy fdi/$x/examples; done                                 # no source of them is needed
copy fdi/shared/tests; link q/plan.q fdi/shared/plan.q                          # what both have in common
link q/pq.q fdi/parquet/pq.q; link q/ch.q fdi/clickhouse/ch.q                   # the installed q files
link lib/libl_clickhouse.so fdi/clickhouse/target/release/libl_clickhouse.so    # one test asks for it by this path
venv=$(cat "$P/.installed/venv" 2> /dev/null) || venv=$P/python                 # the user's environment, or L's own
py=$venv/bin/python                                                             # its Python
p=$(ls "$venv"/lib/python*/site-packages/lpy/_lib/p.q 2> /dev/null)             # the q file of lPy
[ ! "$p" ] || ln -s "$p" "$M/ffi/python/lpy/p.q"                                # scripts load ../p.q

set -- "include/l.h ffi/c/l.h" "rust/l.rs ffi/rust/l.rs"                        # five files of a release
set -- "$@" "q/pq.q fdi/parquet/pq.q" "q/ch.q fdi/clickhouse/ch.q"              # installed, and in LSDk
for x in "$@" "q/sql.q ffi/sql/sql.q"; do                                       # is it the same release
  a=$P/${x% *} b=$here/${x#* }                                                  # installed, and in the checkout
  [ ! -e "$a" ] || cmp -s "$a" "$b" || old="${old:-} ${x% *}"                   # perhaps only a comment
done                                                                            # every pair was compared
if [ "${old:-}" ]; then echo "NOTE     not of this checkout's release:$old."    # the tests go on
  echo "         Check out the release's tag, or expect failures."; fi          # newer tests, older pieces

# ── L, and what it finds from any folder ────────────────────────────────────
mkdir "$T/home"; cd "$T/home" || exit 1                                         # nothing to load lies here
why=; echo '-1"L: ",string prd 6 7;exit 0' > l.q; script L l.q "L: 42"          # it starts
echo '-1"jit ",s:.dbg.jit[];if["off"~3#s;exit 1];' > j.q                        # L loads it from beside its own file
echo 'if["jit:"~4#s;exit 1];exit 0' >> j.q                                      # or says why not
echo 'exit"j"$not`jit in key`.dbg' > j0.q                                       # 1: this L has no word for it
if [ -e "$P/bin/libl_jit.so" ]; then                                            # only a release that brings the library has this row
  l j0.q -q > /dev/null 2>&1 < /dev/null || why="this L has no .dbg.jit"        # then nobody can say how it went
  row "L's JIT" l j.q -q; fi                                                    # red if the library is there and doesn't load
why=; echo 't:([]a:til 9);' > s.q; echo '\l sql.q' >> s.q                       # by its name alone
echo '-1"sum ",-3!first value first .sql.q[`pg;"select sum(a) from t"];' >> s.q # 36
echo 'exit 0' >> s.q; part q/sql.q SQL; script "load sql.q" s.q "sum 36"        # from another folder
why=; echo '\l p.q' > p.q0; echo '-1"p ",-3!.p.qeval"6*7";exit 0' >> p.q0       # lPy too
mv p.q0 py.q; part p.q Python; if [ ! "$why" ]; then                            # not p.q: that would load itself
  l py.q -q 2>&1 < /dev/null | grep -q "has no shared library" &&               # Debian and Ubuntu pack it apart
    why="this Python has no shared library: install.sh names it"; fi            # then L can't open Python, but Python can open L
nolib=$why; script "load p.q" py.q "p 42"                                       # all rows where L comes first need that
for x in parquet clickhouse sql; do                                             # the installed examples
  why=; part "lib/libl_$x.so" "$x"                                              # each needs its plugin
  ln -sfn "$P/q" "$T/q"; cp -R "$P/examples" "$T/ex" 2> /dev/null               # some write files beside them
  cd "$T/ex/$x" 2> /dev/null ||                                                 # they load ../ch.q, a link into q
    { no "$x" "it isn't installed"; continue; }                                 # left out by the user
  for f in *.q; do script "$x ${f%.q}" "$f"; done                               # in their order
  cd "$T/home" && rm -rf "${T:?}/ex"                                            # fresh for the next
done                                                                            # all three plugins

# ── C ───────────────────────────────────────────────────────────────────────
echo 'int main(void){return 0;}' > c.c                                          # the smallest program
why=; need make; [ "$why" ] || cc c.c -o c > /dev/null 2>&1 ||                  # a cc that is there can fail
  why="there is no working cc"                                                  # so it is tried
nocc=$why; row "C examples" sh "$M/ffi/c/examples/run_all.sh"                   # all of them, with a server
need pkg-config; export PKG_CONFIG_PATH="$P/lib/pkgconfig"                      # as install.sh offers it
f="$here/ffi/c/examples/02_embed.c -o embed"                                    # L inside a C program
c="cc -std=c99 -O3 $f \$(pkg-config --cflags --libs libembedl) && ./embed"      # with no path by hand
row "C by pkg-config" sh -c "$c"                                                # it runs without a variable
why=$nocc f=l64/kdbcapi.so; part $f "L's library for k.h"                       # L loads such a plugin through this file
[ $os = lin ] || why="on a Mac such a plugin needs k.h itself"                  # its names differ there
echo 'typedef struct k0 *K; K kj(long long);' > k.c                             # as k.h declares them
echo 'K six(K x){(void)x;return kj(42);}' >> k.c                                # the smallest plugin
echo '-1"six ",string(`:./k 2:(`six;1;3))0;exit 0' > kh.q                       # the 3: written for version 3 of k.h
[ "$why" ] || cc -O3 -shared -fPIC k.c -o k.so                                  # without a library to link with
script "a plugin for k.h" kh.q "six 42"                                         # red if L and the file are of two releases

# ── the plugins ─────────────────────────────────────────────────────────────
why=; part lib/libl_parquet.so Parquet                                          # alone, and with ClickHouse
row parquet sh "$M/fdi/parquet/tests/run.sh"                                    # without any variable
part lib/libl_clickhouse.so ClickHouse                                          # what the two have in common
set -- env L_PQ_LIB="$P/lib/libl_parquet.so"                                    # that test asks for both paths
set -- "$@" L_CH_LIB="$P/lib/libl_clickhouse.so"                                # of the place
row "parquet, clickhouse" "$@" sh "$M/fdi/parquet/tests/run.sh"                 # and runs one file more
why=; part lib/libl_clickhouse.so ClickHouse                                    # alone again
r=$M/fdi/clickhouse/tests/run.sh                                                # it takes a name
if [ "$all" ]; then lim=; row "clickhouse, all" sh "$r"                         # many minutes, with its own limits
else for x in load types damage lazy plan abi; do                               # a few seconds each
  [ $x != abi ] || need nm                                                      # it lists the library's names
  row "clickhouse $x" sh "$r" $x; done                                          # the most important ones
  no "clickhouse, the rest" "long: install.sh --check-all"; fi                  # said, not hidden
why=; part lib/libl_sql.so SQL; cd "$M/ffi/sql" || exit 1                       # it loads sql.q from here
script "sql quotes" tests/quotes.q "quotes: 0 wrong"                            # in both dialects
f=$M/ffi/sql/tests/functions.py                                                 # every function of the README
set -- --l "$P/bin/l" --lib "$P/lib/libl_sql.so"                                # it asks for these two
need python3; row "sql functions" python3 "$f" "$@"                             # any Python will do

# ── a server, for the clients ───────────────────────────────────────────────
cd "$T/home" || exit 1; port=9700                                               # the first free one from here
while echo "@[{hclose hopen x;exit 0};\`::$port;{exit 1}]" |                    # 0: something answers there
  l -q > /dev/null 2>&1; do port=$((port + 1)); done                            # not ours, so not this one
l -q -p "127.0.0.1:$port" < /dev/null > "$T/server" 2>&1 & server=$!            # only this machine reaches it
i=0; until echo "@[{hclose hopen x;exit 0};\`::$port;{exit 1}]" |               # now it has to be ours
  l -q > /dev/null 2>&1 || [ $i = 50 ]; do i=$((i + 1)); sleep 0.1; done        # five seconds at most

# ── Rust ────────────────────────────────────────────────────────────────────
why=$nocc; cargo --version > /dev/null 2>&1 || why="there is no cargo here"     # it links with cc
norust=$why                                                                     # for the feedhandler too
cd "$M/ffi/rust" || exit 1                                                      # no crate from the network
export CARGO_HOME="$T/cargo" CARGO_TARGET_DIR="$T/out" CARGO_NET_OFFLINE=true   # nothing in the user's folders
row "Rust tests" env L_PROVIDER=embedl cargo test -q --release                  # with L inside
for f in examples/client/*.rs; do x=$(basename "$f" .rs)                        # 01_connect and the others
  set -- cargo run -q --release --example "client_$x" --                        # built with cargo
  row "Rust $x" "$@" "$port" 127.0.0.1; done                                    # over a socket

# ── Python ──────────────────────────────────────────────────────────────────
why=; [ -x "$py" ] || why="Python isn't installed"; nopy=$why                   # left out, or none was found
cd "$M/ffi/python" || exit 1                                                    # no l to import lies here
row "Python l and lpy" "$py" -c 'import l, lpy; print(lpy.__name__)'            # both load
row "Python feed.py" "$py" examples/feed.py                                     # L in Python watches a socket
for x in lazy explicit attached; do                                             # the three ways to start L from Python
  row "lPy, $x start" "$py" lpy/tests/two_way.py $x; done                       # and calls in both directions
why=${nolib:-$nopy}; row "Python in L" "$py" lpy/tests/test.py "$P/bin/l"       # its scripts and examples; without NumPy fewer, by name
has numpy pyarrow; row "Python life" "$py" tests/test_life.py                   # sessions, threads, watches
has numpy pandas polars pyarrow                                                 # it skips a test that lacks one, and ok would not show it
row "Python conversions" "$py" tests/test_convert.py; why=$nopy                 # from and to each of them
for f in examples/client/*.py; do                                               # the same seven as in Rust
  row "Python $(basename "$f" .py)" "$py" "$f" "$port"; done                    # by l-native
w=$(ls "$P"/wheels/l_client-*.whl 2> /dev/null)                                 # the client without L
x='import sys, zipfile; zipfile.ZipFile(sys.argv[1]).extractall(sys.argv[2])'   # a wheel is a zip file
[ "$nopy" ] || "$py" -c "$x" "$w" "$T/client"                                   # no second environment is needed
set -- env PYTHONPATH="$T/client" L_LIB_DIR="$P/lib" "$py" -S                   # -S: not together with l-native
for f in examples/client/*.py; do                                               # once more
  row "l-client $(basename "$f" .py)" "$@" "$f" "$port"; done                   # by l-client
has numpy                                                                       # these four use it
cd "$M/ffi/python/lpy/examples" || exit 1                                       # they load ../p.q
a=$why; why=${nolib:-$why}                                                      # the first two start L
for f in example fit; do script "lpy $f" $f.q; done                             # L calls Python
why=$a; row "lpy example.py" "$py" example.py                                   # Python calls L
has numpy pandas                                                                # this one uses both
row "lpy frame.py" "$py" frame.py                                               # tables and data frames

cd "$T/home" || exit 1; why=; part agent/dbg/lsp/lsp.q "The q server"           # q in an editor
row "language server" env QINIT=/dev/null l "$P/agent/dbg/lsp/lsp.q" -q s.q     # no fault in a good file
for x in "q l" "C clangd" "Rust rust-analyzer" "Python pyright-langserver"; do  # what an editor asks, and what it gets
  why=; need python3; need "${x#* }"; n=${x%% *}                                # each language has its server
  [ "$n$why" != Rust ] || rust-analyzer --version > /dev/null 2>&1 ||           # rustup has a stand-in by that name
    why="rustup has no rust-analyzer here"                                      # which only says so
  set -- python3 -B "$here/dbg/lsp/test.py"                                     # the files that it opens are the checkout's
  row "editor, $n" "$@" "$(echo "$n" | tr CPQR cpqr)"; done                     # it takes small letters
why=; need python3; set -- transcripts port                                     # the parts that need nothing but L
row "debugger" env L="$P/bin/l" python3 -B "$here/dbg/test.py" "$@"             # each session of the guide

# ── the feedhandlers ────────────────────────────────────────────────────────
F=$T/at/examples/feed; mkdir -p "$F"; cd "$T/home" || exit 1                    # laid out as in the place
for x in include rust; do ln -s "$P/$x" "$T/at/$x"; done                        # for l.h and the crate
why=; part examples/feed "examples/feed"; nofeed=$why                           # an older release has none
[ "$why" ] || cp -R "$P/examples/feed/." "$F/"                                  # cargo writes beside them
feed() {                                                                        # feed LANGUAGE COMMAND..: half a minute each
  why=${nofeed:-$why}; n=$1; shift; row "feed, $n" "$@" "$F/test.py" "$n"       # all programs are killed and started again
}                                                                               # and every row is compared
export L_BIN="$P/bin/l" L_LIB_DIR="$P/lib"                                      # what test.py reads
why=$nocc; [ "$why" ] || need python3; feed c python3 -B                        # one file, built with cc
why=$norust; [ "$why" ] || need python3; feed rust python3 -B                   # a crate of its own
has numpy; feed python "$py" -B                                                 # l-native, as a client
has numpy; why=${nolib:-$why}; feed lpy env L_PYTHON="$py" "$py" -B             # Python in L
no "VS Code" "start VS Code and see dbg/vscode/README.md"                       # nothing here can press its keys
[ "$skip" = 0 ] ||                                                              # before the last line
  echo "not run: the machine lacks what the test needs. That is no fault."      # its line says what
echo "installed.sh: $good passed, $bad failed, $skip not run"                   # the last line
[ "$bad" = 0 ] && [ "$good" -gt 0 ]                                             # none at all is no pass
