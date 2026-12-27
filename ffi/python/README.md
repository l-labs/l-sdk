# L SDK for Python

You can read an L column from Python without first constructing a
Python object for each row. A read-only `memoryview` is enough.

The `l` package exposes L's 32-call SDK, ABI 5, on CPython 3.10 and
later. It uses the [Rust binding](../rust) and follows the
[C header](../c/l.h). The default wheels use `abi3`.

Choose one distribution per environment.

| Distribution | `l.PROVIDER` | Capabilities |
| --- | --- | --- |
| `l-native` | `"embed"` | Embedded interpreter and IPC |
| `l-client` | `"client"` | IPC only |

`l-native` loads `libembedl`.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

Both install `l`. Installing both makes `import l` raise `ImportError`.

**[Set it up](SETUP.md)**: get a wheel, install it, run a first program.

## Contents

- [Examples](#examples)
- [Connect and query](#connect-and-query)
  - [To pandas and NumPy](#to-pandas-and-numpy)
- [Embed and evaluate](#embed-and-evaluate)
- [Watch a descriptor](#watch-a-descriptor)
- [Values and errors](#values-and-errors)
- [Optional conversions](#optional-conversions)
- [Trace a program](#trace-a-program)
- [Tests](#tests)
- [Reference](#reference)

## Examples

Every line of the examples is commented. Start an L server in a second
terminal. `$assets` isn't set there: write the folder of the downloads in its place.

```sh
"$assets/l" -q -p 127.0.0.1:5010                                                # Listen on this machine only; leave it running
```

Then run them from the root of this repository. They take the port and the
host as arguments, or from the environment variables `L_PORT` and `L_HOST`:

```sh
python ffi/python/examples/client/01_connect.py 5010 127.0.0.1                  # Connect, run a query and print its result
```

It prints `sum til 10 = 45 (kind 1, type 7)`. The other six
[client examples](../README.md#examples) call, build, read, receive async
messages, handle errors and use threads.

With the `l-native` wheel, which needs no server:

```sh
python ffi/python/examples/feed.py                                              # Frame a socket feed into an L table
```

It prints `feed: 10000 rows`. The [IPC benchmark](bench/ipc/README.md)
compares C, Rust and Python on one `libl`, and [lPy](lpy/README.md) has
its own examples for Python called from L.

## Connect and query

With the L server of [Examples](#examples) on port 5010:

```python
import l                                                      # the L SDK

with l.start() as ctx, ctx.open(l.LOCAL, port=5010) as conn:  # a client and a connection, closed at end
    prices = conn.eval("10 20 12")                            # run source on the server: an owned l.Val
    total = conn.call("sum", prices)                          # apply sum to prices there
    assert ctx.unbox(total, l.I64) == 42                      # copy the long out; l.TypeMismatch otherwise
```

Keep a client context and connection for the whole session on their
owner thread. Open separate contexts and connections in other workers.

### To pandas and NumPy

`conn.query` runs source, or calls a function with arguments, and converts the
result. `format` names the library:

```python
import l                                                      # the L SDK

with l.start() as ctx, ctx.open(l.LOCAL, port=5010) as conn:  # a client and a connection, closed at end
    conn.query("trades:([]sym:`a`b`a;px:10 20 12f)")          # a table on the server
    df = conn.query("select from trades", format="pandas")    # a DataFrame
    print(len(df), float(df["px"].sum()))                     # 3 42.0
    px = conn.query("exec px from trades", format="numpy")    # a read-only ndarray
    print(px.tolist())                                        # [10.0, 20.0, 12.0]
```

pandas needs pyarrow as well: the columns keep Arrow's types
(`pandas.ArrowDtype`). Without `format` the result is made of Python's own
objects, with a NumPy array for a vector of numbers.

## Embed and evaluate

This example requires `l-native`.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

```python
import l                                                 # the L SDK

with l.start(l.EMBED) as ctx, ctx.open(l.HOST) as host:  # embedded L and its in-process connection
    n = ctx.unbox(host.eval("6*7"), l.I64)               # run source; copy the long into a Python int
    print(n)                                             # prints 42
    assert n == 42                                       # the answer L gave
```

An embedded interpreter starts once per process. A second start while
it is active raises `l.Busy`. Starting after shutdown raises `l.Closed`.
It doesn't cross a fork: with `multiprocessing`, use `get_context("spawn")`
and start L in the worker.
Use `with` or call `ctx.stop()` explicitly.

## Watch a descriptor

`ctx.open(l.WATCH, fd=fd, watch=fn)` hands a descriptor to L's event loop,
which calls `fn(ctx, host, fd)` each time it is readable. In an embedded
process the watch connection's `recv()` runs one pass of that loop
(`pump` is its alias there). `keep_fd=True` leaves the descriptor yours.
[`examples/feed.py`](examples/feed.py) frames a feed this way; see
[Feed handlers](../../docs/SDK.md#feed-handlers-watching-a-file-descriptor).
A whole one, [`feed.py`](../../examples/feed/python/feed.py), stands between a
source and a tickerplant and goes on after either has failed: see
[Feedhandlers from end to end](../../examples/feed/README.md).

## Values and errors

- `l.Val` is an opaque handle belonging to one context.
- `ctx.info(v)` returns the kind, type, length, attribute and flags.
- `ctx.span(v, l.I64)` returns a read-only memoryview. It keeps the
  value alive.
- On `l.CopyRequired`, use `ctx.read(v, 0, l.I64, ctx.info(v).len)`.
- `ctx.span(v, l.I64, owned=True)` transfers eligible storage into
  an `l.Lease`.
- `ctx.fill` supplies a temporary writable memoryview. A failed fill
  raises and returns no value.
- `l.Error` carries `.status`, `.message` and `.message_bytes`.
- A strided or Fortran-order buffer raises `BufferError`. Pass
  `np.ascontiguousarray(a)`.
- While a call on a connection or writer runs, its `close()`, `seal()`
  or `abort()` raises `l.Busy` on the owner thread and `l.WrongThread`
  on another.
- An outstanding borrowed view can defer release of a stopped
  context's memory.

See [ownership and errors](../../docs/SDK.md#ownership-and-errors)
and [waits and signals](../../docs/SDK.md#waits-and-signals).

## Optional conversions

The base calls work without a frame library. Add conversions when the
application needs Python objects or a particular column format.

| Destination | Output | Input |
| --- | --- | --- |
| Python | `l.to_py(v)` | `l.from_py(ctx, obj)` |
| NumPy | `l.to_numpy(v)` | `l.from_numpy(ctx, obj)` |
| Arrow | `l.to_arrow(v)` | `l.from_arrow(ctx, obj)` |
| pandas | `l.to_pandas(v)` | `l.from_pandas(ctx, obj)` |
| Polars | `l.to_polars(v)` | `l.from_polars(ctx, obj)` |

`l.Sym("x")` constructs a symbol input. A plain Python string passed
through `from_py` becomes a character vector. lPy converts some objects
differently, such as `None` and `bytes`: see
[its README](lpy/README.md#ownership-and-types).

`Conn.query` combines evaluation or a named call with conversion of
the result. NumPy is also used for many ordinary Python vector and
temporal conversions.

The wheel declares the extras in [`pyproject.toml`](pyproject.toml).
See [conversion types and limits](../../docs/SDK.md#optional-conversions)
for nulls, timestamps, keyed tables, enums and copying behavior.

## Trace a program

`libl` and `libembedl` have probes that a tracer can watch while your program
runs: how long each call takes, which values are never freed, which errors
nobody reports. The [tracing guide](../../docs/guides/Tracing.md) shows how, with
a Python program for each. It needs Linux x86-64 and root.

## Tests

[`test_convert.py`](tests/test_convert.py) checks what Python gets from L
and L from Python, and [`test_life.py`](tests/test_life.py) how programs
end. Both run with either wheel, once it is installed. `l-client` has no L in
the process, so the tests that need one are skipped there. So is a test that
needs NumPy, pandas, Polars or pyarrow where that isn't installed: with none
of them `test_convert.py` runs almost nothing. The first lines of each file say
how to run it.

## Reference

The type stub [`l/__init__.pyi`](l/__init__.pyi) is the reference. It is in
both wheels, so an editor shows it as you type. Each function and method has
its arguments and result as types, and a text that says what it does, who
owns the result, which errors it raises, which thread may call it, since
which version, and an example with its output. The names are C's without
`l_` and `L_`, so [the SDK guide](../../docs/SDK.md#api-every-call-and-every-name)
explains each at more length.

See the [SDK guide](../../docs/SDK.md) and
[all 32 calls](../../docs/SDK.md#the-32-calls).
