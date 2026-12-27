# lPy timings

Programs that time [lPy](../../lpy/README.md) on your machine. Each checks its
results outside the timing. `complex.q`, `lists.q`, `symbols.q`,
`bench_python.py` and `bench_set.py lpy0` need Python alone, and
`bench_python.py` leaves out two of its times without NumPy. All others need
NumPy. `bench_set.py lpy` needs pandas as well, and `bench_set.py sdk` pandas
and pyarrow.

## Contents

- [Run one](#run-one)
- [The programs](#the-programs)
- [Sizes and rounds](#sizes-and-rounds)

## Run one

Use the Python that [has the wheel](../../lpy/SETUP.md#install-the-wheel). The
files that end in `.q` need the L executable of the same release as well:

```sh
cd ffi/python/bench/lpy                                                         # From the root of the repository
/path/to/lpy-env/bin/python bench_set.py lpy0                                   # Python calls L, and L calls Python
export L_PYTHON=/path/to/lpy-env/bin/python                                     # The Python that L opens
/path/to/l cold.q -q                                                            # The time to start Python in L
```

```text
RESULT lpy0 call 74 74 74 74 74 74
RESULT lpy0 callback 81 81 81 81 80 81
RESULT lpy0 syms1 807 809 806 809 807 806
RESULT lpy0 syms4 929 929 938 928 935 929
RESULT lpy0 syms64 3946 3972 3911 3935 3946 4007
RESULT lpy0 syms4096 273283 291702 273231 273167 273283 291115
LPY first 1 49687252
LPY numpy 1 49347972
LPY WORK OK
```

These numbers show the form, not the speed: they are from one run on a busy
Linux machine. All times are in nanoseconds, but for `bench_array.py`, which
prints milliseconds.

- A `RESULT` line has the median time of one operation, then that of each round.
- An `LPY` line of a `.q` program has the name, how often it was done in a row,
  and the time of all of these together, for each round. Divide by the second.
  Lines with `ROWS` or `_BYTES` in their name give sizes, not times.

## The programs

| Program | Times |
| --- | --- |
| [`bench_set.py`](bench_set.py) | The standing set: calls, callbacks, views, pandas, kept results, texts. `lpy`, `lpy0` (without NumPy) or `sdk` (the `l` package alone) chooses what is timed |
| [`bench_set.sh`](bench_set.sh) | The same for two wheels in turns, each in a fresh process, and the medians |
| [`bench_python.py`](bench_python.py) | Calls that start in Python, in one process |
| [`bench_array.py`](bench_array.py) | `lpy.array` with a factory (`factory`) against an array that exists (`retain`) |
| [`bench_table.py`](bench_table.py) | Reading a table and replacing a column |
| [`cold.q`](cold.q) | The first call into Python, then NumPy's import |
| [`work.q`](work.q) | Calls and vectors of several sizes |
| [`complex.q`](complex.q) | Calls with packed, named and nested arguments |
| [`lists.q`](lists.q) | A list or tuple of a million items into an L vector |
| [`symbols.q`](symbols.q) | Python counts and returns a symbol column |
| [`quotes.q`](quotes.q) | A function of a table of eight million quotes, with its memory |
| [`profile.q`](profile.q) | Prints no times: NumPy on large vectors, to point a tracer at |

## Sizes and rounds

The `.py` programs have options: `--help` lists them. The `.q` programs read
environment variables:

| Variable | What it sets | Read by |
| --- | --- | --- |
| `LPY_ROWS` | Rows of the vectors or the table | `work.q`, `quotes.q`, `profile.q` |
| `LPY_COUNT` | Items of the list or column | `lists.q`, `symbols.q` |
| `LPY_ROUNDS` | Rounds, one time for each | All but `cold.q` and `profile.q` |
| `LPY_INTO` | If set, NumPy also writes into L's own vector | `work.q` |
| `LPY_WIDE` | If set, the function returns two columns | `quotes.q` |
