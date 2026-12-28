#!/bin/sh
# run.sh [PATTERN]: every test of the plugin, or those whose name holds PATTERN,
# each with no worker thread and with eight. One line a run and a total; the exit
# code is 1 when one failed or none ran.
#   L         the L program (l)
#   L_CH_LIB  the library; without it the one cargo built, ../target/release
#   CH_FUZZ_S, FZ_N, FZ_SEED ...: see test_ch_fuzz.q and test_ch_qfuzz.q
# Some rows need a limit that a Mac does not enforce; they are "not run" there.
set -u                                                                          # a name that is not set is a mistake here
here=$(cd "$(dirname "$0")" && pwd)                                             # the tests, wherever this was started
L=${L:-l}                                                                       # the program, by name or by path
t=${TMPDIR:-/tmp} mac=                                                          # where the tests write
[ "$(uname)" != Darwin ] || mac=1 t=/private/tmp                                # no ulimit -v there; its own TMPDIR is a link, and too long for two names in an error of L
tmp=$(mktemp -d "$t/ch_run.XXXXXX") || exit 1                                   # what the tests write, and their output
trap 'rm -rf "$tmp"' EXIT                                                       # it goes with this script...
trap 'exit 1' HUP INT TERM                                                      # ...also when that is stopped
pass=0 fail=0 skip=0                                                            # runs, not checks
if ! command -v "$L" > /dev/null; then                                          # or every row would fail in a stranger way
    echo "run.sh: no L program '$L': set L"; exit 1                             # the one thing that cannot be guessed
fi                                                                              # it is there
if command -v timeout > /dev/null; then lim="timeout 1200"; else lim=; fi       # a test that hangs is a failure

# row NAME WIDTH SETUP SCRIPT [ARG]: run one test in a shell of its own, after the
# shell commands SETUP; right is exit code 0 and a last line without a failure
row() {                                                                         # one line of the report
    name=$1 width=$2 setup=$3 script=$4                                         # the name can differ from the script's
    shift 4                                                                     # the rest goes to the script
    case $name in *"$want"*) ;; *) return ;; esac                               # not asked for
    if [ "$mac" ] && case $setup in *"ulimit -v"*) ;; *) false ;; esac; then    # it would prove nothing
        skip=$((skip + 1))                                                      # said, not hidden
        echo "not run  $name -s $width: no limit on memory here"                # and why
        return                                                                  # to the next row
    fi                                                                          # every other row
    out=$tmp/out; CH_TMP=$tmp/$name.$width                                      # its output, its directory
    mkdir -p "$CH_TMP"; export CH_TMP                                           # two runs share nothing
    t0=$(date +%s)                                                              # for the report
    (                                                                           # the limits end with this shell
        eval "$setup"                                                           # none, for most
        exec $lim "$L" "$here/$script" "$@" -s "$width"                         # the script comes first
    ) < /dev/null > "$out" 2>&1                                                 # nothing is typed; all is kept
    rc=$? last=$(tail -n 1 "$out" | cut -c 1-100)                               # the two that decide
    took=$(($(date +%s) - t0))                                                  # seconds
    case $rc:$last in                                                           # both have to be right
    0:*": "[1-9]*" passed, 0 failed")                                           # at least one check
        pass=$((pass + 1))                                                      # one more run
        echo "ok       $name -s $width: ${last#*: } (${took} s)" ;;             # its own count
    *)                                                                          # a failed check, an error, a crash
        fail=$((fail + 1))                                                      # this decides the exit code
        echo "FAILED   $name -s $width: exit $rc after ${took} s: $last"        # what is known of it
        tail -n "${CH_TAIL:-40}" "$out" | cut -c 1-300 |                        # and the end of its output
            sed 's/^/         | /' ;;                                           # set apart from the report
    esac                                                                        # one or the other
    rm -rf "$CH_TMP"                                                            # a large test leaves room for the next
}                                                                               # the counts and the report are its answer

want=${1:-}                                                                     # all, without a pattern
case abi in *"$want"*)                                                          # first, for it takes no time
    if ! command -v nm > /dev/null 2>&1; then                                   # it lists the names
        skip=$((skip + 1)); echo "not run  abi: there is no nm here"            # and nothing was checked
    elif sh "$here/check_abi.sh" ${L_CH_LIB:+"$L_CH_LIB"} > "$tmp/abi" 2>&1     # the names the library gives and takes
    then                                                                        # all six, and only calls of L
        pass=$((pass + 1)); echo "ok       $(cat "$tmp/abi")"                   # its one line
    else                                                                        # it would not load, or not everywhere
        fail=$((fail + 1)); echo "FAILED   $(cat "$tmp/abi")"                   # with the names
    fi ;;                                                                       # a script, not a test in L
esac                                                                            # then the tests
export CH_NOMEM="$tmp/nomem"; mkdir "$CH_NOMEM"                                 # files that two of its runs share
quick="load types damage lazy plan queries cache stream mergetree fx"           # they need nothing special
quick="$quick del where text"                                                   # nor do these
big="ulimit -v 16000000; export CH_FX_CASE=mask_huge"                           # 3.9 billion rows that a mask hides would need 31 GB
for w in 0 8; do                                                                # no worker, eight
    for t in $quick; do                                                         # in this order
        row "$t" "$w" "" "test_ch_$t.q"                                         # as they are
    done                                                                        # then those that need something
    if [ "${L_PQ_LIB:-}" ]; then                                                # the other plugin's library is not built here
        row both "$w" "" test_ch_both.q                                         # the two in one process
        row api "$w" "" ../../shared/tests/api.q                                # the same functions, the same answers
    elif case "both api" in *"$want"*) ;; *) false ;; esac; then                # one was asked for
        skip=$((skip + 2))                                                      # said, not hidden
        echo "not run  both, api -s $w: set L_PQ_LIB to the Parquet library"    # how to run them
    fi                                                                          # either way
    row qfuzz "$w" "" test_ch_qfuzz.q                                           # random queries
    row fuzz "$w" "" test_ch_fuzz.q                                             # random damage
    row wfail "$w" "trap '' XFSZ; ulimit -f 8192" test_ch_wfail.q               # 4 or 8 MB a file, by the shell's unit; a packed L needs 2.5
    row parts "$w" "ulimit -n 1024" test_ch_parts.q                             # the usual limit of open files
    row huge "$w" "$big" test_ch_fx.q                                           # one fixture, by its name
    [ -e "$CH_NOMEM/a.native.zst" ] ||                                          # once
        row nomem-files "$w" "ulimit -v 16000000" test_ch_nomem.q make          # with room for 1.2 GB
    row nomem "$w" "ulimit -v 1600000" test_ch_nomem.q                          # and then without
done                                                                            # both widths
case probe in *"$want"*)                                                        # once: it looks at the library, not at L
    sh "$here/../../shared/tests/probe.sh" ch                                   # what a tracer sees of a read
    case $? in 0) pass=$((pass + 1)) ;; 77) skip=$((skip + 1)) ;;               # 77: it has said why
    *) fail=$((fail + 1)) ;; esac ;;                                            # it has shown what it saw
esac                                                                            # the last one
echo "clickhouse: $pass runs passed, $fail failed, $skip not run"               # the total
[ "$fail" = 0 ] && [ "$pass" -gt 0 ]                                            # the exit code
