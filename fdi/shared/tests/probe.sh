#!/bin/sh
# probe.sh pq|ch: what a tracer sees of a read. The tracer starts an L of its own,
# which reads two of three columns. Their names, codecs, rows and bytes have to be
# right, and nothing else may be seen. Exit code 0, 1, or 77 when it can't run.
#   L           the L program (l)
#   L_BPFTRACE  the command that starts bpftrace; sudo runs it, for 20 s at most.
#               0.27.1 is tried; 0.23.2 can't find a probe before L has loaded it
#   L_PQ_LIB, L_CH_LIB  the library as built, not packed; without it cargo's
set -u                                                                          # a name that is not set is a mistake here
here=$(cd "$(dirname "$0")" && pwd)                                             # the script for L is here too
no() { echo "not run  probe: $1"; exit 77; }                                    # said, not hidden
[ "$(uname)" = Linux ] || no "the probe is for Linux"                           # elsewhere it is not in the library
[ "${L_BPFTRACE:-}" ] || no "set L_BPFTRACE to the command of bpftrace"         # it isn't looked for
sudo -n true 2> /dev/null || no "the tracer needs sudo without a password"      # nobody types here
case ${1:-} in                                                                  # the name of the plugin, and its library
pq) n=parquet v=L_PQ_LIB lib=${L_PQ_LIB:-} ;;                                   # Parquet
ch) n=clickhouse v=L_CH_LIB lib=${L_CH_LIB:-} ;;                                # ClickHouse
*) echo "probe.sh pq|ch"; exit 1 ;;                                             # which plugin?
esac                                                                            # both are known
[ -z "$lib" ] || [ -f "$lib" ] ||                                               # a library that is named has to be there
    { echo "FAILED   probe: $v names $lib, which is not there"; exit 1; }       # a wrong path, or a package without it
lib=${lib:-$here/../../$n/target/release/libl_$n.so}                            # where cargo puts it
[ -f "$lib" ] || no "set $v, there is no $lib"                                  # an installed copy has no build of cargo
tmp=$(mktemp -d "${TMPDIR:-/tmp}/probe.XXXXXX") || exit 1                       # all that this writes
trap 'rm -rf "$tmp"' EXIT; trap 'exit 1' HUP INT TERM                           # nothing is left, whatever happens
run="$(command -v setpriv) --reuid $(id -u) --regid $(id -g)"                   # L runs as the caller, not as root; a whole path, or the tracer may find two
run="$run --clear-groups env $v=$lib PROBE_DIR=$tmp"                            # the tracer splits at blanks: no path here may have one
run="$run $(command -v "${L:-l}") $here/probe.q $1 -q -s 0"                     # L and its script; in one thread a count that isn't set to zero shows
say='printf("saw %s %s %lld %lld %lld\n", str(arg4), str(arg0),'                # column, codec; one printf, or threads mix their lines
say="$say "'arg2, arg3, arg1);'                                                 # rows, bytes, ns
set -- -c "$run"                                                                # the tracer starts L, and ends with it
set -- "$@" -e "usdt:$lib:lfdi:decode__done { $say }"                           # in this library, for this L
sudo -n timeout -k 5 -s INT 20 $L_BPFTRACE "$@" < /dev/null > "$tmp/out" 2>&1   # the only use of root
awk '                                                                           # what L said, against what was seen
$1 == "end" { d = 1 }                                                           # L came to the end of its script
$1 == "want" { k = $2 " " $3; n[k] -= $4; most[k] = $5 }                        # column and codec: rows, bytes
$1 == "saw" { k = $2 " " $3; n[k] += $4; b[k] += $5; s++                        # a column can come in parts
    if ($5 <= 0 || $6 <= 0) { print "no bytes or no time: " $0; e = 1 } }       # both are known here
END { for (k in n) if (n[k] || b[k] > most[k]) { e = 1                          # rows missing, a column not asked for, too many bytes
        print k ": rows off by " n[k] ", bytes " b[k] " of " most[k] }          # which one
    if (e || !s || !d) exit 1; print "ok       probe: " s " tasks seen" }       # a line, like every test
' "$tmp/out" || { echo "FAILED   probe:"; cat "$tmp/out"; exit 1; }             # with all that is known
