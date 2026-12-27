---
name: l-lpy
description: Use lPy, the bridge in which L (the in-memory column database) and Python call each other in one process, without a server and without copies. Use it to run L inside Python with "from lpy import l", to give L a Python function (NumPy, SciPy, scikit-learn, any package), to call Python from an L script with p.q, .p.eval, .p.import, .p.get or p), to share tables and arrays. Load it for "lpy", "lPy", "l_native-*-1lpy", "L_PYTHON", ".p.pykw", "Symbols", "lpy.Table". Not for queries to a remote L server from Python (l-python), nor for C (l-c), Rust (l-rust), SQL (l-sql), Parquet (l-parquet) or ClickHouse files (l-clickhouse).
---

# lPy: L and Python in one process

There are two ways in. **Python starts**: `from lpy import l`; you need the wheel alone.
**L starts**: `\l p.q` in an L script; you need the wheel and the L executable of the
same release.
lPy is for everyone. Its wheel carries `libembedl` for lPy's own use only.

## Set up

From one [release](https://github.com/l-labs/l-sdk/releases) take the wheel
`l_native-*-1lpy-cpXY-*.whl`, where `XY` is your Python (`312` for 3.12; there are 3.10 to
3.14, not free-threaded), and for scripts of L the L executable, saved as `l`. Then, in the
folder of both:
```sh
python3 -m venv env && . env/bin/activate                                       # Not beside the wheel l_native without 1lpy
python3 -m pip install --force-reinstall --no-deps ./l_native-*-1lpy-*.whl      # L is inside: no SDK archive, no L_LIB_DIR
python3 -m pip install numpy pandas                                             # NumPy 2 for arrays without a copy; pandas only for you
```
```sh setup
chmod u+x ./l                                                                   # Only for scripts of L
cp "$(python3 -m lpy --q-path)" .                                               # p.q, the L side, beside your scripts
export L_PYTHON="$(command -v python3)"                                         # The Python that L opens, with its packages
```
```sh example
python3 -c 'from lpy import l; print(l("6*7"))'                                 # Python starts L
printf '%s\n' '\l p.q' '.p.eval "6*7"' > check.q                                # A script of two lines
./l check.q -q < /dev/null                                                      # L starts Python
```
```text
42
42
```

## Python starts

**1. Run L and exchange values.** `l(source)` runs L code, `l["name"]` reads and writes L's
names. L starts with `from lpy import l`, once in a process.
```python example
import lpy                                                                      # Holds stop()
from lpy import l                                                               # L starts here; for options call lpy.start(workers=2) before this line
l["px"] = [40.5, 2.0]                                                           # A list of floats is a vector
print(l("sum px"), l.sum(l["px"]))                                              # L's functions are attributes
print(l("{x+y}", 40, 2))                                                        # A function and up to eight arguments
print(l("exec max px from ([]px:1 5 3)"))                                       # An atom is a Python number
try:                                                                            # An error in L
    l("1+`a")                                                                   # A wrong type
except RuntimeError as e:                                                       # With L's own text
    print(e)                                                                    # The next call works
lpy.stop()                                                                      # Ends L, for this process for good
```
```text
42.5 42.5
42
5
type
```

**2. Tables.** `Table` holds columns; `Symbols` marks a text column as symbols, which L
needs for names. A keyed table has no Python form: put `0!` before the query. A
dictionary, as from `exec last px by sym from t`, becomes a `dict`.
```python example
import numpy as np                                                              # Columns are arrays
import pandas as pd                                                             # lPy itself doesn't need pandas
import lpy                                                                      # The bridge
from lpy import Symbols, Table, l                                               # The two column helpers
def to_l(df):                                                                   # A DataFrame into L
    return Table({c: Symbols(df[c]) if df[c].dtype.kind in "OTU"                # Text; for dates see Limits
                  else df[c].to_numpy() for c in df})                           # Numbers and booleans
def to_df(t):                                                                   # And back
    return pd.DataFrame({c: t[c].tolist() if isinstance(t[c], Symbols)          # Names as a list
                         else np.asarray(t[c]) for c in t.keys()})              # Numbers without a copy
df = pd.DataFrame({"sym": ["IBM", "AMD", "IBM"],                                # An example
                   "px": [140.0, 20.0, 150.0], "qty": [10, 50, 30]})            # Of three columns
l["trades"] = to_l(df)                                                          # Publish it under a name
print(to_df(l("0!select vwap:qty wavg px by sym from trades")))                 # Query it
t = l["trades"]                                                                 # A snapshot: later changes in L don't show
print(len(t), t.keys(), t["px"].sum(), t["sym"].count("IBM"))                   # Columns open one by one
lpy.stop()                                                                      # Done
```
```text
   sym   vwap
0  AMD   20.0
1  IBM  147.5
3 ['sym', 'px', 'qty'] 310.0 2
```

**3. Give L a Python function.** It gets read-only arrays, `Table` and `Symbols`, and may
call L again.
```python example
import numpy as np                                                              # The function's work
import lpy                                                                      # The bridge
from lpy import l                                                               # L
l["zscore"] = lambda x: (x - x.mean()) / x.std()                                # Now a function of L
print(l("zscore 1 2 3f").round(3).tolist())                                     # Called by L, answer back in Python
l("t:([]g:`a`a`b`b;x:1 3 5 9f)")                                                # A table
print(l("0!select m:max zscore x by g from t")["m"].tolist())                   # One call for each group
def bump(t, by):                                                                # A whole table
    return t.replace(x=t["x"] + by)                                             # A new Table; t itself never changes
l["bump"] = bump                                                                # Two arguments: bump[t;by] in L
print(l("exec sum x from bump[t;1f]"))                                          # 18 plus 4
l["clip"] = lambda x, *, top: x.clip(max=top)                                   # top must be named
print(l("clip[1 5 9f;.p.pykw[`top;4f]]").tolist())                              # .p.pykw needs no p.q here
lpy.stop()                                                                      # Done
```
```text
[-1.225, 0.0, 1.225]
[1.0, 1.0]
22.0
[1.0, 4.0, 4.0]
```

**4. An array that L owns**, without a copy: let `lpy.array` run the function that makes it.
```python example
import numpy as np                                                              # NumPy 2
import lpy                                                                      # The bridge
from lpy import l                                                               # L
a = lpy.array(np.arange, 1_000_000, dtype=np.float64)                           # Not lpy.array(np.arange(..)): that copies
l["x"] = a                                                                      # Shares the memory
print(l("sum x"), np.shares_memory(a, l["x"]), a.flags.writeable)               # Read only from now on
lpy.stop()                                                                      # Done
```
```text
499999500000.0 True False
```

**5. Many threads**, such as a web server's. L belongs to the thread that runs
`from lpy import l`, and so do `Table`, `Symbols` and functions, whether L returned them or you
make them: another thread may use arrays, numbers and texts. So give L a thread of its own and
ask it. While L works, all Python threads stand still. `run` below prepares single values and
tables; make lists of the names in other nested answers as well. A Python function that L calls
uses `l`: `ask` would wait for ever.
```python example
from concurrent.futures import ThreadPoolExecutor                               # Its threads take work from a queue
import lpy                                                                      # This alone doesn't start L
owner = ThreadPoolExecutor(1)                                                   # L's own thread, the only one
def run(source, *args):                                                         # Only owner calls this
    from lpy import l                                                           # Here, not at the top: L starts in this thread
    r = l(source, *args)                                                        # An error goes to the caller of ask
    if isinstance(r, lpy.Symbols): return list(r)                               # Names as Python's own list
    if not isinstance(r, lpy.Table): return r                                   # Numbers, texts and arrays may leave
    return {c: r[c] if not isinstance(r[c], lpy.Symbols)                        # A table as a dict of columns
            else list(r[c]) for c in r.keys()}                                  # With names as lists here too
def ask(source, *args):                                                         # For any thread
    return owner.submit(run, source, *args).result()                            # Waits for the answer
with ThreadPoolExecutor(4) as pool:                                             # Stands for the web server
    print(sum(pool.map(lambda k: ask("{sum til x}", k), [1000, 2000, 3000])))   # Any number of requests
    print(pool.submit(ask, "([]sym:`a`b;px:1 2f)").result()["sym"])             # A column of a table
owner.submit(lpy.stop).result()                                                 # By the owner too
```
```text
6997000
['a', 'b']
```

## L starts

**6. Call Python from an L script.** `.p.import` binds a function, `.p.eval` an expression.
The answer is an L value already. Bind once, outside of loops. Python gets a vector as an
array, symbols as a `list` of `str`, a table or dictionary as a `dict`.
```q example
\l p.q                                                                          / Python starts here
root:.p.import[`math;`sqrt]                                                     / One function of a module
show root 25f                                                                   / Called like any function of L
np:.p.import`numpy                                                              / A module
show np[`:cumsum;1 2 3]                                                         / `:name takes something from it
show np[`:linspace;0f;1f;.p.pykw[`num;5]]                                       / A named argument, after the others
sq:.p.eval"lambda x: x*x"                                                       / x is a NumPy array
show sq 1 2 3                                                                   / A vector crosses without a copy
show sq each 1 2 3                                                              / Three calls to Python: slow for long lists
```
```text
5f
1 3 6
0 0.25 0.5 0.75 1
1 4 9
1 4 9
```

**7. Python code in the script.** Each line that begins with `p)` is run by itself; a `def` or
`class` over several lines goes into a module of your own, beside the script. A function that returns a dict gives a
row of a table for each group.
```python stats.py
import numpy as np                                                              # Any package of that Python
def fit(t, y):                                                                  # Two arrays, read only
    a, b = np.polyfit(t, y, 1).tolist()                                         # Python floats
    return {"slope": round(a, 2), "at0": round(b, 2)}                           # A row for each call
def describe(t, *, digits=2):                                                   # A table comes as a dict of arrays
    return {k: round(float(v.mean()), digits) for k, v in t.items()}            # A dict goes back as a dictionary
```
```q example
\l p.q                                                                          / Python starts here
p)import sys; sys.path.insert(0, ".")                                           # So that it finds stats.py
fit:.p.import[`stats;`fit]                                                      / Two arguments
t:([]sym:`a`a`a`b`b`b;k:0 1 2 0 1 2;px:1 3 5 9 8 7f)                            / Prices of two symbols
g:0!select k,px by sym from t                                                   / The lists of each symbol
show([]sym:g`sym),'fit'[g`k;g`px]                                               / One call a row; for a single float: select f[k;px] by sym
describe:.p.import[`stats;`describe]                                            / A table and a named argument
show describe[select k,px from t;.p.pykw[`digits;1]]                            / Every column's mean
```
```text
sym slope at0
-------------
a   2     1
b   -1    9
k | 1
px| 5.5
```

**8. Keep an object in Python**, such as a model. `.p.pyeval` is `.p.eval` without the
conversion: it returns a handle. `.p.getattr` takes a method from it, `.p.qcallable` makes
that a function of L.
```python mean.py
class Mean:                                                                     # Any class
    n = s = 0                                                                   # Its state
    def add(self, x): self.n += len(x); self.s += float(x.sum())                # None is :: in L
    def mean(self): return self.s / self.n                                      # Can fail
```
```q example
\l p.q                                                                          / Python starts here
p)import sys; sys.path.insert(0, ".")                                           # So that it finds mean.py
p)import mean                                                                   # From the current folder
o:.p.pyeval"mean.Mean()"                                                        / The object
add:.p.qcallable .p.getattr[o;`add]                                             / Its methods
mean:.p.qcallable .p.getattr[o;`mean]                                           / As functions of L
show @[mean;::;{x}]                                                             / No data yet
add 1 2 3f; add 6 8f;                                                           / The state stays between the calls
show mean[]                                                                     / [] calls without an argument
.p.set[`px;1 2 3f]                                                              / A value or function of L, for Python
show .p.eval"px.sum()"                                                          / px is a NumPy array there
```
```text
"python ZeroDivisionError: division by zero"
4f
6f
```

**9. Errors.** A Python exception is an L error that names its type.
```q example
\l p.q                                                                          / Python starts here
f:.p.eval"lambda x: 1/x"                                                        / Can fail
show @[f;0;{"caught ",x}]                                                       / Trapped like any error of L
show f 4                                                                        / The next call works
```
```text
"caught python ZeroDivisionError: division by zero"
0.25
```

## Rules that people break

- Never make a text of values: pass them as arguments, `l("f", x)` or `f x`.
- A `str` or list of `str` is **text** in L. Where L has symbols send `Symbols([...])`; one
  symbol goes as text and becomes one in L: `` {[s] exec px from t where sym=`$s} ``.
- One L, one Python, one start for each process. After `lpy.stop()` start a new process.
- Only the thread that started L may call it: no `l(...)` from the threads of a web server
  (task 5).
- No Python function inside `peach`: with two or more workers it signals `noupdate`. Use
  `each`, or give the function the whole vector.
- A function with two arguments in Python has two in L; with fewer you get a projection.
  Defaults and named arguments aren't counted; pass them with `.p.pykw`.
- Arrays from L are read only: `a.copy()` before you write. PyTorch: `torch.tensor(a)`.
- When an L script ends, Python stops at once: close files before that.

## Limits

Dates, times and guids have no form in lPy (with `l-python` they convert). Convert to
whole numbers in Python and back in L; L counts from 2000.01.01:
```python example
import numpy as np                                                              # Its times count from 1970.01.01
import lpy                                                                      # The bridge
from lpy import l                                                               # L
SHIFT = 946684800000000000                                                      # Nanoseconds between the two; 10957 for days
ts = np.array(["2026-01-05T09:30"], dtype="datetime64[ns]")                     # A pandas column: df[c].to_numpy("datetime64[ns]")
l["t"] = lpy.Table(time=ts.astype("int64") - SHIFT, px=np.array([1.5]))         # Send whole numbers
l('update time:"p"$time from `t')                                               # Timestamps now; "d"$ for days
print(l("string exec first time from t"))                                       # L's own text of it
back = l('0!select "j"$time from t')["time"] + SHIFT                            # "i"$ for a date
print(back.astype("datetime64[ns]"))                                            # And NumPy's: ns, as in L
lpy.stop()                                                                      # Done
```
```text
2026.01.05D09:30:00.000000000
['2026-01-05T09:30:00.000000000']
```

Integers must fit in 64 bits. A null long is the lowest integer (`-2**63`) and a null float
NaN, both ways; `None` is no null but `::`. At most eight arguments.

## Errors

| You see | Cure |
|---|---|
| `No module named 'lpy'` | The wheel without `1lpy` is installed, or another Python runs |
| `python: no lPy: run ..`, `python: cannot run ..` | Set `L_PYTHON` to the Python of the environment with the wheel |
| `python: .. has no shared library: install libpython..` | Do that, or name another Python |
| `python: lPy .. is from another release than L ..` | Take wheel and `l` from one release |
| `unsupported L type 14`, `cannot include dtype 'M' in a buffer` | Dates and times: see Limits |
| `expected a flat dictionary` | A keyed table: put `0!` before the query |
| `L callback on wrong thread`, `value needs a live L owner thread` | Call from L's own thread, and use its `Table` and `Symbols` there: task 5 |
| `noupdate` | A Python function under `peach`: use `each`, or pass the whole vector |
| `lPy already has an L session` | `lpy.start` comes before `from lpy import l`, once |
| `assign` | You use a name of L's own, such as `group` or `fills`, for a variable or a column: take another |
| `L session is closed` | L was stopped: new process |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | Take a newer release |

## Probes

`lpy.so` has probes for each call and each vector that crosses, L for each of its
functions. On Linux x86-64, with root and [ltrace](https://github.com/l-labs/ltrace),
`sudo ./ltrace PID calls 10` shows the time in each function of L; wrap a Python function
in one of L, `f:{g x}`, to see it there. If Python started L, take ltrace 0.4.1 or newer.
Which vectors were copied:
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md#lpy).

## More

[Every name, and what crosses without a copy](https://github.com/l-labs/l-sdk/blob/main/ffi/python/lpy/README.md) ·
[debugging both sides](https://github.com/l-labs/l-sdk/blob/main/ffi/python/lpy/README.md#debugging)
