#!/bin/sh
# run_all.sh — build every example and run it.  One line per example,
# PASS/FAIL, and a non-zero exit if any example failed.
#
#     ./run_all.sh                          # l on your PATH
#     L_BIN=/usr/local/bin/l ./run_all.sh
#
# L_BIN may be absolute, relative to the caller's directory, or a name on
# PATH (the default is l).  PORT starts example 01's free-port search.
# CC, L_LIB_DIR, LIBL, LCLIENT and LDFLAGS pass through to make (see the
# Makefile); STRICT defaults to -Wall -Wextra -Werror.
#
# Exit: 0 every example passed, 1 any example failed.

set -u                                                                          # a misspelt variable must not run rm on a wrong path

FROM=$(pwd)                                                                     # where the caller invoked us
cd "$(dirname "$0")" || exit 1                                                  # Resolve all example paths from this directory

L_BIN=${L_BIN:-l}                                                               # Default to the L executable on PATH
case "$L_BIN" in                                                                # Distinguish absolute, relative and bare names
  /*) ;;                                                                        # absolute — take it as given
  */*) L_BIN="$FROM/$L_BIN" ;;                                                  # relative to the caller's cwd
  *)  L_BIN=$(command -v "$L_BIN" || echo "$L_BIN") ;;                          # a name on PATH
esac                                                                            # L_BIN is absolute now, so the cd above cannot break it
PORT=${PORT:-9200}                                                              # Choose the first port to probe

if [ ! -x "$L_BIN" ]; then                                                      # one clear message instead of fourteen failures
    echo "run_all.sh: no L executable at $L_BIN" >&2                            # the path as resolved, to show what went wrong
    echo "  set L_BIN=<path> (absolute, relative, or a name on PATH)" >&2       # Show how to select another binary
    exit 1                                                                      # before anything is built or started
fi                                                                              # L exists; whether it runs, the examples show

# ── CLEANUP ON EVERY PATH ───────────────────────────────────────────────────
# Ctrl-C between the server spawn and the kill below used to leak a listening
# L server plus its /tmp log: the next run's own bind of $PORT then failed
# silently and the client tested against the STALE server.  One trap covers
# the interrupt, the terminate and the normal exit; SERVER is empty until
# example 01 spawns one, and kill of an empty string is a no-op we discard.
SERVER=                                                                         # Track only the child owned by this script
cleanup() {                                                                     # called once, whatever ends the script
    [ -n "$SERVER" ] && kill "$SERVER" 2>/dev/null                              # only our own server, by its PID
    rm -f /tmp/l_c_examples_*."$$"                                              # Remove only this run's logs
    return 0                                                                    # Ignore already-released resources
}                                                                               # the caller decides the exit status
# `trap - EXIT` first, so the signal handlers do not run cleanup twice.
trap 'trap - EXIT; cleanup; exit 130' INT                                       # 130 is what a shell reports for Ctrl-C
trap 'trap - EXIT; cleanup; exit 143' TERM                                      # and 143 for a kill
trap cleanup EXIT                                                               # a failed example or a failed build ends here

fails=0                                                                         # the exit status depends on it
report() {                                                                      # report <example> <status>
    if [ "$2" -eq 0 ]; then                                                     # a program's status, or run_q's
        echo "== $1: PASS"                                                      # a fixed form, so that a log can be searched
    else                                                                        # any other status
        echo "== $1: FAIL"                                                      # Identify the failure
        fails=$((fails + 1))                                                    # the examples after it still run
    fi                                                                          # one line for each example either way
}                                                                               # the last command here is the function's status

echo "== building (L: $L_BIN)"                                                  # shows which L the verdicts are about
make all STRICT="${STRICT--Wall -Wextra -Werror}" || exit 1                     # a warning in an example is a failure here
echo                                                                            # an empty line before each example's output

# ── Examples 01, 07 and client/ need a live server.  Start one, and kill it BY
# PID when done: pkill would stop every L on the machine.
echo "== 01_ipc_client (IPC)"                                                   # the heading that report's line refers to
LOG=/tmp/l_c_examples_01.$$                                                     # $$ keeps two runs apart
# Probe before binding so the client cannot accidentally test a stale server.
# A second L on a taken port fails to start ("Address already in use"; L sets
# SO_REUSEADDR only), and a leftover server there would answer from the wrong
# executable.  So the port is the first one at or above PORT that nothing
# listens on (the probe is the L executable itself: exit 0 = something
# answered); 1000 busy ports in a row are a FAIL.
free() {                                                                        # prints the port that the server will use
    p=$1                                                                        # the search goes up from here
    while printf '@[{hclose hopen x; exit 0};`::%s;{exit 1}]\n' "$p" |          # L reads the probe from its standard input
              "$L_BIN" -q > /dev/null 2>&1; do                                  # exit 0: something answered on that port
        p=$((p + 1))                                                            # taken, so try the one above
        [ $p -lt $(($1 + 1000)) ] || { echo "no free port" >&2; exit 1; }       # a machine without a free port is a failure
    done                                                                        # nothing listens on p
    echo $p                                                                     # the caller takes it from standard output
}                                                                               # a race is left: another program may take p now
PORT=$(free "$PORT") || exit 1                                                  # without a port there is nothing to test
"$L_BIN" -p "$PORT" -q < /dev/null > /dev/null 2>&1 &                           # stdin is /dev/null, so L does not end with this shell's input
SERVER=$!                                                                       # the trap stops this one if we are interrupted
rc=1                                                                            # stays 1 if the server never answers
i=0                                                                             # the server takes a moment to listen
while [ $i -lt 25 ]; do                                                         # 25 tries of 0.2 s: 5 s
    if ./01_ipc_client "$PORT" > "$LOG" 2>&1; then                              # the log of the last try is the one shown
        rc=0; break                                                             # connected, and every check held
    fi                                                                          # a failure can mean that L does not listen yet
    grep -q "FATAL" "$LOG" || break                                             # connected and failed: stop here
    i=$((i + 1)); sleep 0.2                                                     # the server may still be loading
done                                                                            # rc tells how it ended
cat "$LOG"                                                                      # all checks of the last try, passed or not
rm -f "$LOG"                                                                    # the text is on the screen already
report 01_ipc_client $rc                                                        # the client's exit status, as rc
for ex in client/*.c; do                                                        # One small program per topic, on the same server
    ex=${ex%.c}                                                                 # The binary sits beside its source
    echo "== $ex"                                                               # Announce the topic
    "./$ex" "$PORT"                                                             # Each exits nonzero on any failure
    report "$ex" $?                                                             # a failure does not stop the next one
done                                                                            # one more client follows
echo "== 07_local (this machine)"                                               # a Unix socket and shared memory, on the same server
./07_local "$PORT"                                                              # an endpoint that this system lacks is named, not failed
report 07_local $?                                                              # one of its three ways is enough on a Mac
echo "== 08_items (a list)"                                                     # a list's items without a handle for each
./08_items "$PORT"                                                              # the same server
report 08_items $?                                                              # the server has no more clients
kill "$SERVER" 2>/dev/null                                                      # BY PID — never pkill
wait "$SERVER" 2>/dev/null                                                      # no zombie, and the port is free again
SERVER=                                                                         # reaped: nothing left for the trap
echo                                                                            # the next example needs no server

# ── Examples 02 and 05 need no server: the interpreter runs inside the process.
echo "== 02_embed (embedding)"                                                  # L runs inside the example itself
./02_embed                                                                      # no arguments: it starts what it needs
report 02_embed $?                                                              # $? is still the example's status
echo "== 05_build (writers and enums)"                                          # L runs inside this one too
./05_build                                                                      # one table, made in parts by several threads
report 05_build $?                                                              # nonzero if a check failed
echo                                                                            # a gap before the plugins

# ── Examples 03/04: L is the host and dlopens the .so, so the .q is piped
# into an interpreter whose cwd is THIS directory (`:./03_plugin is relative).
#
# The exit code alone is not enough: an expression that fails part-way through
# a script prints an error and L carries on to the next line, so the exit
# at the bottom could still be the success one.  Require the PASS marker, and
# treat any L error signal (a line starting with ') as a failure.
run_q() {                                                                       # run_q <example> <script>
    out="/tmp/l_c_examples_$1.$$"                                               # Isolate output by example and process
    "$L_BIN" -q < "$2" > "$out" 2>&1                                            # stderr too: L reports errors there
    rc=$?                                                                       # the next command would overwrite $?
    cat "$out"                                                                  # the ok and FAIL lines of the script
    if [ "$rc" -eq 0 ]; then                                                    # exit 0 does not prove that every line ran
        if ! grep -q "^$1: PASS" "$out"; then                                   # the script prints it last
            echo "   (no '$1: PASS' line — the script did not reach the end)"   # exit 0 without the marker needs a reason
            rc=1                                                                # cut short is failed
        elif grep -q "^'" "$out"; then                                          # an error that the script did not trap
            echo "   (an L error signal appeared in the output)"                # points to the line that begins with a quote
            rc=1                                                                # even though the marker is there
        fi                                                                      # rc is final for a clean exit
    fi                                                                          # a nonzero status needs no second look
    rm -f "$out"                                                                # the trap would remove it too, but only at the end
    report "$1" "$rc"                                                           # the script's name, and all three tests in one
}                                                                               # both plugin examples go through here

echo "== 03_plugin (native plugin)"                                             # the .so was built by make above
run_q 03_plugin 03_plugin.q                                                     # the average in C against the same in L
echo                                                                            # a gap before the fusion kernel

echo "== 04_fuse (fusion kernel)"                                               # the same kind of plugin, with stored columns
run_q 04_fuse 04_fuse.q                                                         # 04_fuse.q cleans up its own DIR
echo                                                                            # a gap before the feed

# ── Example 06, a feed handler: the plugin hands a socket to L's loop
# (L_WATCH).  No port: the watch alone keeps the loop up, and when the feed
# ends L has nothing left to read and exits.  fin prints the verdict; the
# 20 s watchdog bounds it.
echo "== 06_feed (L_WATCH feed handler)"                                        # this one runs in the background, for the watchdog
LOG=/tmp/l_c_examples_06.$$                                                     # cat shows it when the feed has ended
"$L_BIN" 06_feed.q -q < /dev/null > "$LOG" 2>&1 &                               # a file, not a pipe: L keeps running after the script
SERVER=$!                                                                       # for the trap, and for the watchdog
i=0                                                                             # 100 polls of 0.2 s: 20 s
while kill -0 "$SERVER" 2>/dev/null && [ $i -lt 100 ]; do                       # most runs end after one or two
    i=$((i + 1)); sleep 0.2                                                     # short, so a fast run is not held up
done                                                                            # the feed ended, or time is up
if kill -0 "$SERVER" 2>/dev/null; then                                          # still there: the watch did not end
    kill "$SERVER"; wait "$SERVER" 2>/dev/null                                  # without wait the shell would print its own notice
    echo "   (watchdog: no exit after 20 s — the watch never ended)"            # not the same as a wrong result
    rc=1                                                                        # no marker is needed to call this failed
else                                                                            # L has gone by itself
    wait "$SERVER"; rc=$?                                                       # its exit status counts before the marker does
fi                                                                              # rc is set on both ways
SERVER=                                                                         # the trap must not kill a PID that is free again
cat "$LOG"                                                                      # shown in every case, also after a timeout
grep -q "^06_feed: PASS" "$LOG" || rc=1                                         # fin prints it, and only after the last record
grep -q "^'" "$LOG" && rc=1                                                     # an error in upd does not end L
rm -f "$LOG"                                                                    # nothing reads it any more
report 06_feed $rc                                                              # the last example
echo                                                                            # a gap before the summary

if [ "$fails" -ne 0 ]; then                                                     # one failure is enough
    echo "run_all.sh: $fails EXAMPLE(S) FAILED"                                 # how many of the lines above to look for
    exit 1                                                                      # make run stops with it
fi                                                                              # otherwise every report said PASS
echo "run_all.sh: ALL EXAMPLES PASS"                                            # the line to look for in a long log
exit 0                                                                          # make run succeeds
