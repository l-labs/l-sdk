---
name: l-python
description: Use L, the in-memory column database, from Python with the package l (wheels l-client and l-native). Use it to connect to an L server, run queries into pandas, NumPy, Arrow, Polars or plain Python, call functions with arguments, send a DataFrame, read a column without a copy, receive async messages, use several threads or asyncio, or run L inside the Python process. Load it for "import l", "l.start", "ctx.open", "conn.query", "to_pandas", "from_pandas", "l.CopyRequired", "l_native". Not when L functions must call Python functions, or for "from lpy import l" (l-lpy). Other skills - C l-c, Rust l-rust, SQL text l-sql, Parquet files l-parquet, ClickHouse files l-clickhouse.
---

# L from Python

Two wheels install the same package `l`. `l-client` talks to an L server. `l-native`
does that too and can run L inside the process. Install **one** of them in an
environment. `l-native` loads `libembedl`.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.
Without that licence take `l-client` and connect to a server.
If L code must call your Python functions, take the third wheel, lPy, with
the skill `l-lpy`.

## Set up

You need CPython 3.10 or later on Linux x86-64 or Apple silicon. Put three files of
one [release](https://github.com/l-labs/l-sdk/releases) into an empty folder: the L
executable, saved as `l`, the archive `l-sdk-*.tar.gz` for your processor, and the
wheel `l_native-*-cp310-abi3-*.whl` (not the one with `1lpy` in its name).
```sh
python3 -m venv env && . env/bin/activate                                       # An environment for this wheel alone
python3 -m pip install ./l_native-*-cp310-abi3-*.whl                            # Or l_client-*.whl
python3 -m pip install numpy pandas pyarrow                                     # pandas needs pyarrow too; polars if you like
```
```sh setup
mkdir sdk && tar -xzf l-sdk-*.tar.gz -C sdk --strip-components=1                # The wheel holds no library of L
export L_LIB_DIR="$PWD/sdk/lib"                                                 # import l loads the library from here
chmod u+x ./l                                                                   # The L executable of the release
./l -q -p 127.0.0.1:5010 < /dev/null > l.log 2>&1 &                             # A server for this machine only; stop it with kill $!
```

To check the set-up run task 1. Don't work in a folder that holds a folder `l`.

## Tasks

**1. Run queries.** `query` runs L source and converts the answer. `format` is
`"pandas"`, `"numpy"`, `"arrow"` or `"polars"`; without it you get Python's own types,
and NumPy arrays for vectors of numbers.
```python example
import l                                                                        # The SDK
with l.start() as ctx, ctx.open(l.TCP, "127.0.0.1", 5010) as c:                 # Client and connection, closed at the end
    c.query("trades:([]sym:`IBM`AMD`IBM;px:10 20 30f;qty:5 50 40)")             # L source; a table on the server
    print(c.query("exec sum qty from trades"))                                  # A long becomes an int
    df = c.query("select from trades where qty>9", format="pandas")             # A DataFrame with Arrow's types
    print(df.to_string(index=False))                                            # Its columns are read only: df.copy() to change them
    keyed = c.query("select sum qty by sym from trades", format="pandas")       # A keyed table
    print(keyed.loc["IBM", "qty"], keyed.index.name)                            # The key is the index
    print(c.query("select from trades where px>25"))                            # A dict of columns
```
```text
95
sym    px  qty
AMD  20.0   50
IBM  30.0   40
45 sym
{'sym': ['IBM'], 'px': array([30.]), 'qty': array([40])}
```

**2. Call a function with arguments.** With arguments, `query` takes the **name** of
a function. A `str` becomes a text; `l.Sym` makes the symbol that a column such as `sym`
holds. Never paste values into source text.
```python example
import datetime as dt                                                           # Dates and times convert too
import l                                                                        # The SDK
with l.start() as ctx, ctx.open(l.TCP, "127.0.0.1", 5010) as c:                 # The server above
    c.query("trades:([]sym:`IBM`AMD`IBM;px:10 20 30f;"                          # A table on the server
            "day:2026.01.05 2026.01.05 2026.01.06)")                            # With a date column
    c.query("best:{[s;d]exec max px from trades where sym in s,day>=d}")        # A function of two arguments
    print(c.query("best", l.Sym("IBM"), dt.date(2026, 1, 1)))                   # Up to eight arguments
    names = [l.Sym(x) for x in ("AMD", "INTC")]                                 # A list of symbols
    print(c.query("value", ["{[s;d]exec px from trades where sym in s,day>=d}", # A function without a name:
                            names, dt.date(2026, 1, 1)]).tolist())              # value applies the text to the rest of the list
```
```text
30.0
[20.0]
```

**3. Send a table.** A DataFrame, an Arrow table or a dict of arrays becomes a table.
Text columns become symbols. A named index becomes the key, an unnamed one is dropped.
Times must be UTC without a zone: `df["t"].dt.tz_convert("UTC").dt.tz_localize(None)`, and
back `.dt.tz_localize("UTC").dt.tz_convert("Europe/Berlin")`. Whole numbers with gaps need
the pandas type `Int64`, otherwise they are floats already. A missing text becomes the
empty symbol, but a column of the type `object` without any text is a `TypeError`, or has no
type in L if it is empty: `df.astype({"sym": "string"})` first. A missing boolean is refused.
```python example
import pandas as pd                                                             # Or pyarrow, polars, a dict of NumPy arrays
import l                                                                        # The SDK
df = pd.DataFrame({"time": pd.to_datetime(["2026-01-05 09:30", None]),          # No time zone: L keeps UTC
                   "sym": ["IBM", "AMD"], "px": [10.5, 20.25]})                 # A null time stays a null
with l.start() as ctx, ctx.open(l.TCP, "127.0.0.1", 5010) as c:                 # The server above
    c.query("set", l.Sym("deals"), df)                                          # Make or replace the table deals
    c.query("insert", l.Sym("deals"), df)                                       # Add rows to it: same columns, same order
    print(c.query("exec c!t from meta deals"))                                  # The types: timestamp, symbol, float
    print(c.query("exec count i from deals where null time"))                   # Both nulls have arrived
```
```text
{'time': 'p', 'sym': 's', 'px': 'f'}
2
```

**4. Read a column without a copy.** `to_numpy` borrows L's memory where L can lend it
and copies otherwise. `span` never copies: it raises `CopyRequired` instead, for symbols and
for a column that L holds compressed, as it does with many regular ones.
```python example
import numpy as np                                                              # For the arrays
import l                                                                        # The SDK
with l.start() as ctx, ctx.open(l.TCP, "127.0.0.1", 5010) as c:                 # The server above
    t = c.eval("([]px:0.5*1+til 100000;sym:100000#`a`b)")                       # eval keeps the answer in L: a Val
    print(ctx.info(t).len, ctx.info(t).kind == l.TABLE)                         # Rows and kind, at no cost
    px = l.to_numpy(ctx.field(t, "px"))                                         # One column; always works
    print(px.sum(), px.flags.writeable)                                         # Read only: px.copy() to change it
    try:                                                                        # The strict way
        a = np.frombuffer(ctx.span(ctx.field(t, "px"), l.F64))                  # The type must be the column's own
    except l.CopyRequired:                                                      # Stored compressed
        a = l.to_numpy(ctx.field(t, "px"))                                      # So copy after all
    print(np.array_equal(a, px))                                                # The same numbers
```
```text
100000 True
2500025000.0 False
True
```

**5. Handle errors, set deadlines.** An error of L is `RemoteError` with L's text, and the
connection goes on. A missed `io_ms` raises `Timeout` and **closes** the connection;
without `io_ms` a reply may take for ever. After `Timeout`, `Closed` or `IOFailure` open a
new one, and repeat only what may run twice: the server may have done it. While the server
works on a query, even one that you gave up, a login waits: at most `connect_ms`, 10 s if you
don't set it, then it is `Timeout` too.
```python example
import l                                                                        # Errors of L and of the SDK are l.Error; a value that can't convert is a ValueError
with l.start() as ctx:                                                          # One context for many connections
    try:                                                                        # Nobody listens on port 1
        ctx.open(l.TCP, "127.0.0.1", 1, connect_ms=2000)                        # user= and password= are for a login
    except l.IOFailure as e:                                                    # Also an OSError
        print(e)                                                                # Status and text
    with ctx.open(l.TCP, "127.0.0.1", 5010, io_ms=300) as c:                    # 300 ms for each reply
        try:                                                                    # An error in L
            c.query("1+`a")                                                     # A wrong type
        except l.RemoteError as e:                                              # EngineError if L runs in this process
            print(e.message, c.query("1+1"))                                    # L's text; c still works
        try:                                                                    # Too slow
            c.query("{t:.z.p+0D00:00:01;while[.z.p<t]}[]")                      # Takes a second
        except l.Timeout:                                                       # Also a TimeoutError
            print("late")                                                       # The query goes on in the server and blocks all others
        try:                                                                    # c is closed now
            c.query("1")                                                        # So this fails
        except l.Closed as e:                                                   # Also a ConnectionError
            print(type(e).__name__)                                             # Open a new connection
```
```text
L_IO: IPC socket or framing failure
type 2
late
Closed
```

**6. Async messages.** `send` takes values made with `from_py` and doesn't wait for the
server. `recv` returns a `Val`; its timeout does not close anything. `l.to_py` converts
a `Val`, `l.to_pandas` makes a DataFrame of a table.
```python example
import l                                                                        # The SDK
with l.start() as ctx, ctx.open(l.TCP, "127.0.0.1", 5010) as c:                 # The server above
    c.query("twice:{(neg .z.w)2*x;}")                                           # Answers with a message of its own
    for i in 1, 2, 3:                                                           # Three requests without a wait
        c.send("twice", l.from_py(ctx, i))                                      # An error in twice shows on the server only
    print(sum(l.to_py(c.recv(5000)) for _ in range(3)))                         # Up to 5 s each; None waits for ever
    try:                                                                        # Look, don't wait
        c.recv(l.NO_WAIT)                                                       # Before you wait on c in select or asyncio's add_reader
    except l.Again:                                                             # Nothing there; l.Timeout after a wait
        print("nothing")                                                        # c is still open
```
```text
12
nothing
```

**7. Several threads.** A context, its connections and values belong to the thread that
started it; a lock doesn't change that. Give each thread its own, and close it there: the
barrier makes each thread take one `close`. Queries release the GIL. In asyncio use the
same pool with `await loop.run_in_executor(pool, work, k)`. The server answers one query
after the other.
```python example
import threading                                                                # For the storage
from concurrent.futures import ThreadPoolExecutor                               # A pool that keeps its threads
import l                                                                        # The SDK
own = threading.local()                                                         # One connection for each thread
def connect():                                                                  # Runs once in each thread
    own.ctx = l.start()                                                         # This thread is the owner
    own.c = own.ctx.open(l.TCP, "127.0.0.1", 5010)                              # Open as long as the thread
def work(k):                                                                    # Runs in any of them
    return own.c.query("value", ["{sum til x}", k])                             # Returns Python data, not a Val
def close(gate):                                                                # Runs once in each thread
    gate.wait(10)                                                               # Until every thread has one
    own.ctx.stop()                                                              # Ends its connection too
with ThreadPoolExecutor(4, initializer=connect) as pool:                        # Four threads, four connections
    print(sum(pool.map(work, [1000, 2000, 3000, 4000])))                        # Any number of tasks
    list(pool.map(close, [threading.Barrier(4)] * 4))                           # As many as there are threads
```
```text
14995000
```

**8. Run L in this process**, with the wheel `l-native`. L starts **once** in a process: a
second start raises `Busy`, one after a stop `Closed`.
```python example
import numpy as np                                                              # Some data
import l                                                                        # With l.PROVIDER == "embed"
with l.start(l.EMBED, workers=2) as ctx, ctx.open(l.HOST) as c:                 # 0 workers would take one for each core, at most 48
    c.query("set", l.Sym("t"), {"k": np.arange(6) % 2, "x": np.arange(6.)})     # A dict of arrays is a table
    f = c.eval("{select avg x by k from x}")                                    # A function is a Val
    print(c.query(f, {"k": np.array([1, 1]), "x": np.array([1., 2.])},          # And can be called here
                  format="pandas").to_dict())                                   # Without a server
    print(c.query("exec max x by k from t"))                                    # A dictionary by key
```
```text
{'x': {1: 1.5}}
{0: 4.0, 1: 5.0}
```

**9. Read files** through L: `c.query("(\"SFJ\";enlist\",\")0:`:trades.csv")` reads a CSV file
with a header on the **server's** disk (types: S symbol, F float, J long, D date). For
Parquet and ClickHouse files see the skills `l-parquet` and `l-clickhouse`.

**10. A feed handler.** L's loop calls a Python function when a socket or pipe is readable:
start from [feed.py](https://github.com/l-labs/l-sdk/blob/main/ffi/python/examples/feed.py).

## What converts to what

| Python to L (`query`'s arguments, `from_py`) | L to Python (`query`, `to_py`) |
|---|---|
| `int`, `float`, `bool`: long, float, boolean | the same |
| `str`: text. `l.Sym`, `bytes`: symbol | text and symbol: `str`. Symbol column: `list` of `str` |
| `datetime` (made UTC), `date`, `timedelta`, `time` | NumPy scalar; `l.to_py(v, datetime=True)` gives Python's |
| list or tuple of one type: vector, else a list | vector: read-only array. List: `list` |
| dict of NumPy arrays: table. Dict of lists: **dictionary** | table: `dict` of columns. Keyed table: a pair of dicts |
| `None`: `TypeError`; NaN and `NaT` are nulls | a null long stays `-9223372036854775808` without a frame format |

## Rules that people break

- Keep one context and connection open for the session; don't connect for each query.
- `with` or `stop()` ends a context. A `Val` lives no longer than its context, but arrays
  and frames keep the memory that they borrow.
- L never frees a symbol: send mostly different texts as a list of `str`, not as a column.
- Don't fork with a context open: start one in the child (`multiprocessing`: `spawn`).
- Ctrl-C doesn't end a query that waits for its reply, unless `flags=l.INTERRUPT` at `open`.

## Errors

| You see | Cure |
|---|---|
| `ImportError` that names `libl.so.5` or `libembedl.so.5` | Set `L_LIB_DIR` to the SDK's `lib` before Python starts |
| `l-native and l-client are both installed` | Remove one of the two wheels |
| `L_IO: IPC socket or framing failure` at `open` | No server on that port, or no such host: start L with `-p`. `l.log` tells whether the port was taken |
| `L_ARG: invalid named call` | With arguments give the name of a function, or `"value"` and a list: task 2 |
| `l.RemoteError: L_REMOTE: NAME` | L doesn't know that name, or you assign to one of L's own, such as `ema` |
| `L_REMOTE: assign` | You assign to one of L's own names, such as `fills`: take another |
| `L_REMOTE: type` or `length` from `sym=x` | You sent a `str`: use `l.Sym` |
| `l.WrongThread` | A context for each thread |
| `l.TypeMismatch` from `span`, `unbox`, `read` | `ctx.info(v).type` names the type (`l.F64`) |
| `BufferError: buffer is not C-contiguous` | `np.ascontiguousarray(a)` |
| `TypeError: column 'x': None has no L value` | Task 3: a text column without any text |
| `ValueError: .. cannot store an Arrow timezone` | Task 3 |
| `ValueError: .. boolean columns cannot hold null` | `df["b"].fillna(False)`, or send it as `Int64` |
| `L_UNSUPPORTED: the value is or holds a function: IPC carries data only` | The answer is a function, or the source isn't complete (`1+`). End the source with `;` if you need no answer |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | Take a newer release |

## Probes

L's libraries have probes that a tracer can watch in a running program. On Linux x86-64,
with root and [ltrace](https://github.com/l-labs/ltrace) 0.4.1 or newer (0.4.0 can't find L
in these libraries), `sudo ./ltrace PID calls.bt 10` times each SDK call and
`sudo ./ltrace PID leak 10` finds large values that are never freed.
`calls.bt` and how to read the tables:
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md).

## More

`help(l.Ctx.open)` and the [stub](https://github.com/l-labs/l-sdk/blob/main/ffi/python/l/__init__.pyi)
have every function with an example.
[Types and limits](https://github.com/l-labs/l-sdk/blob/main/docs/SDK.md#optional-conversions) ·
[examples](https://github.com/l-labs/l-sdk/tree/main/ffi/python/examples)
