#!/bin/sh
# run.sh: the tests of the plugin in L, each with no worker thread and with eight.
# One line a run; the exit code is 1 when one failed.
#   L         the L program (l)
#   L_PQ_LIB  the library; without it the one cargo built, ../target/release
#   L_CH_LIB  the ClickHouse plugin's: then what the two have in common is tested too
set -u                                                                          # a name that is not set is a mistake here
here=$(cd "$(dirname "$0")" && pwd)                                             # the tests, wherever this was started
L=${L:-l}                                                                       # the program, by name or by path
export CH_TMP="${TMPDIR:-/tmp}"                                                 # where a test makes its own directory
all="test_pq.q test_pq_files.q test_pq_damage.q"                                # need this plugin alone
if [ "${L_CH_LIB:-}" ] && [ "${L_PQ_LIB:-}" ]; then                             # both libraries by name
    all="$all ../../shared/tests/api.q"                                         # the same functions, the same answers
else                                                                            # said, not hidden
    echo "not run  api: set L_PQ_LIB and L_CH_LIB to the two libraries"         # how to run it
fi                                                                              # either way
bad=0                                                                           # runs that failed
lib=${L_PQ_LIB:-$here/../target/release/libl_parquet.so}                        # the one that is tested
if ! command -v nm > /dev/null 2>&1; then                                       # it lists the names
    echo "not run  check_abi: there is no nm here"                              # binutils has it
elif [ -f "$lib" ] || [ -f "${lib%.so}.dylib" ]; then                           # on a Mac cargo names it so
    sh "$here/../../clickhouse/tests/check_abi.sh" "$lib" pq || bad=1           # the names it gives and takes
else                                                                            # L finds an installed one by itself
    echo "not run  check_abi: set L_PQ_LIB to the library"                      # how to run it
fi                                                                              # then the tests in L
for t in $all; do                                                               # one after the other
    for w in 0 8; do                                                            # no worker, eight
        out=$("$L" "$here/$t" -q -s "$w" < /dev/null 2>&1)                      # the script comes first; nobody types
        rc=$? last=$(printf '%s\n' "$out" | tail -n 1)                          # the two that decide
        case $rc:$last in                                                       # both have to be right
        0:*" passed, 0 failed") echo "ok       -s $w: $last" ;;                 # a test that ran nothing ends with 1
        *) bad=1; echo "FAILED   $t -s $w: exit $rc"                            # this decides the exit code
           printf '%s\n' "$out" | tail -n 40 ;;                                 # and the end of what it said
        esac                                                                    # one or the other
    done                                                                        # both widths
done                                                                            # every test
sh "$here/../../shared/tests/probe.sh" pq                                       # what a tracer sees of a read
case $? in 0 | 77) ;; *) bad=1 ;; esac                                          # 77: not run, and it has said why
exit $bad                                                                       # 0 is good
