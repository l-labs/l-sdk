#!/bin/sh
# check_abi.sh [LIB [ch|pq]]: the library of ClickHouse, or of Parquet, exports
# l_abi and its five entries and nothing else, and of L it uses only the calls
# listed in ffi/rust/abi.lock.
set -eu                                                                         # any step that fails is a failure
export LC_ALL=C                                                                 # one order for sort and grep
here=$(cd "$(dirname "$0")" && pwd)                                             # fdi/clickhouse/tests
lock=$here/../../../ffi/rust/abi.lock                                           # the interface of L, a line a call
lib=${1:-$here/../target/release/libl_clickhouse.so}                            # the library given, or the one cargo built
case $(uname) in                                                                # nm has other options on a Mac, and names begin with _ there
Darwin)                                                                         # Mach-O
    [ -f "$lib" ] || lib=${lib%.so}.dylib                                       # cargo's name for it
    exports() { nm -gU "$1" | awk '{ sub(/^_/, "", $3); print $3 }'; }          # what it defines
    imports() { nm -m -u "$1" | awk '/dynamically looked up/ {                  # what it leaves to the program
        sub(/^_/, "", $3); print $3 }'; }                                       # without the names that come from a library
    ;;                                                                          # the next pattern is every other system
*)                                                                              # ELF
    exports() { nm -D --defined-only "$1" | awk '{ print $3 }'; }               # what it defines
    imports() { nm -D --undefined-only "$1" |                                   # what it does not...
        awk '$1 == "U" && $2 !~ /@/ { print $2 }'; }                            # ...and what no versioned library has
    ;;                                                                          # both have set the three commands
esac                                                                            # both give a name a line
[ -f "$lib" ] || { echo "check_abi: no $lib"; exit 1; }                         # nothing to check
[ -f "$lock" ] || { echo "check_abi: no $lock"; exit 1; }                       # nothing to check it by

out=$(exports "$lib" | sort -u)                                                 # as they are
want=$(printf "l_plugin_${2:-ch}_%s\n" meta read rg stream write; echo l_abi)   # as they should be
if [ "$out" != "$(echo "$want" | sort)" ]; then                                 # one too many hides a name of the program
    printf 'check_abi: the exports are not the six expected\n%s\n' "$out"       # show them
    exit 1                                                                      # one too few and it does not bind
fi                                                                              # exports done

used=$(imports "$lib" | sort -u)                                                # what L has to have
[ "$used" ] || { echo "check_abi: no import of L found"; exit 1; }              # then this check sees nothing
tmp=$(mktemp)                                                                   # set here: in a redirection bash sets it only in the child
sed -n 's/^call \([a-z0-9_]*\) = .*/\1/p' "$lock" > "$tmp"                      # the calls there are
extra=$(echo "$used" | grep -vxFf "$tmp" || :)                                  # and the rest
rm -f "$tmp"                                                                    # not needed again
if [ "$extra" ]; then                                                           # a name that is no promise of L's
    printf 'check_abi: uses names that are not in abi.lock\n%s\n' "$extra"      # show them
    exit 1                                                                      # it would fail to load on some L
fi                                                                              # imports done
echo "check_abi: six exports, $(echo "$used" | wc -l | tr -d ' ') calls of L"   # the one line of a success
