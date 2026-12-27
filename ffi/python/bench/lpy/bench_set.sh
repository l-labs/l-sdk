#!/bin/bash
# bench_set.sh CPUS K PYTHON ARM=DIR... : bench_set.py's arms, interleaved.
# Each ARM=DIR (arm lpy, lpy0 or sdk, DIR a folder with one lPy wheel) runs
# K times in rotated order, each run in a fresh copy of the wheel, pinned
# to CPUS (Linux). Prints every RESULT line and, per arm, folder and op,
# the median of the per-run medians.
set -u                                                                          # Reject missing arguments
cpus=$1 k=$2 py=$3; shift 3                                                     # Keep the remaining arguments as arms
here=$(cd "$(dirname "$0")" && pwd)                                             # Find the benchmark beside this script
out=$(mktemp); trap 'rm -rf "$out" "$out.d"' EXIT                               # Clean up the transcript and scratch installation at exit
n=$#                                                                            # the rotation below goes round this many
for ((r = 0; r < k; r++)); do                                                   # Repeat each arm the requested number of times
  for ((i = 0; i < n; i++)); do                                                 # Visit every arm once per round
    j=$(( (i + r) % n )); spec=${@:j+1:1}; arm=${spec%%=*} b=${spec#*=}         # Rotate the first arm and split its name from its folder
    d=$out.d; rm -rf "$d"                                                       # Start each trial with a clean private installation
    "$py" -m zipfile -e "$b"/l_native-*-1lpy-*.whl "$d" || exit 1               # Unpack the wheel, which holds L, the l package and lPy
    # Restrict library and module lookup to this wheel
    env -u QINIT -u L_LIB_DIR -u L_SDK -u LD_LIBRARY_PATH PYTHONPATH="$d" \
      OPENBLAS_NUM_THREADS=1 taskset -c "$cpus" \
      "$py" "$here/bench_set.py" "$arm" --rounds 3 |                            # Three rounds a run: K adds the runs that count
      sed "s|^RESULT $arm |RESULT $arm@$b |" | tee -a "$out"                    # Tag results by wheel and retain them for aggregation
  done                                                                          # every arm has run once: the next round starts with another
done                                                                            # all samples are in the transcript: the rest only sums up
echo "== medians of the per-run medians (ns), $k runs"                          # Label the cross-run statistic and units
grep '^RESULT' "$out" | awk '$4 != "n/a" { v[$2" "$3] = v[$2" "$3] " " $4 }     # Group available medians by folder and operation
  END { for (key in v) { m = split(substr(v[key], 2), a, " ")                   # Split the observations in each group for sorting
    for (i = 1; i <= m; i++) for (j = i + 1; j <= m; j++)                       # every pair once: awk has no sort of its own
      if (a[j] < a[i]) { t = a[i]; a[i] = a[j]; a[j] = t }                      # smaller first, so the middle one is the median
    print key, a[int((m + 1) / 2)] } }' | sort                                  # Choose the lower middle value and sort output by label
