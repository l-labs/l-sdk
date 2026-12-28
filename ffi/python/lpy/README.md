# lPy: L + Python (L calls Py | Py calls L)

**[Set it up](SETUP.md)**: one wheel, nothing to build. Then start in
[Python](examples/example.py) or in [L](examples/example.q). Both can call
functions, read tables and register callbacks in the same process. A call can
go from Python to L, back to Python and into L again. There is one namespace
for L values, one Python interpreter and no Arrow or IPC step.

Use the [Python SDK](../../../docs/SDK.md#python) directly for remote calls,
Unix sockets and shared memory. lPy attaches to an embedded context. A
Python callable stays in the process that created it.

lPy is for everyone. Its wheel carries `libembedl` for lPy's own use only.

## Contents

- [In this folder](#in-this-folder)
- [Examples](#examples)
- [Start in Python](#start-in-python)
  - [Calls and names](#calls-and-names)
  - [Create a numeric column in Python](#create-a-numeric-column-in-python)
  - [Read and update large tables](#read-and-update-large-tables)
- [Start in L](#start-in-l)
- [The L side](#the-l-side)
- [Bind once and call many times](#bind-once-and-call-many-times)
- [Pass positional and keyword arguments](#pass-positional-and-keyword-arguments)
- [Rank](#rank)
- [Pass a table as columns](#pass-a-table-as-columns)
  - [Return a computed column without a copy](#return-a-computed-column-without-a-copy)
  - [Write a column directly into L](#write-a-column-directly-into-l)
- [Choose when to convert](#choose-when-to-convert)
- [Ownership and types](#ownership-and-types)
- [Call back into L and handle failures](#call-back-into-l-and-handle-failures)
  - [Limits](#limits)
- [Debugging](#debugging)
- [Probes](#probes)
- [Reference](#reference)
  - [The Python module](#the-python-module)
  - [The L functions](#the-l-functions)
- [How the two entry points fit together](#how-the-two-entry-points-fit-together)
- [Tests](#tests)

## In this folder

| Path | What it is |
| --- | --- |
| [`p.q`](p.q) | The library for L: `\l p.q` starts Python in L and defines `.p` |
| [`SETUP.md`](SETUP.md) | Which wheel, how to install it, the first call each way, errors and their cure |
| [`examples/`](#examples) | Programs to read and run |
| [`tests/`](#tests) | The checks, and one command that runs them |
| `lpy.py.in` | The Python module `lpy`. The build writes the release into it, so it has no `.py` name; the wheel holds it as `lpy/__init__.py` |
| [`__init__.pyi`](__init__.pyi) | The types and texts that an editor shows for `lpy`. Python wants it beside the module |
| `__main__.py` | The command `python -m lpy --q-path`. Python looks for that name beside the module |

The programs that time lPy are in [`bench/lpy`](../bench/lpy/README.md).

## Examples

They stand in the repository, not in the wheel. `frame.py` needs NumPy and
pandas, `example.q` and `fit.q` need NumPy.

```sh
cd ffi/python/lpy/examples                                                      # The L ones load ../p.q
/path/to/lpy-env/bin/python example.py                                          # The Python that has the wheel
L_PYTHON=/path/to/lpy-env/bin/python /path/to/l example.q -q                    # The same Python, opened by L
```

| Example | Shows |
| --- | --- |
| [`example.py`](examples/example.py) | From Python: publish a table, let L call a Python function on it, and check both |
| [`frame.py`](examples/frame.py) | A pandas DataFrame into L, a query over it, and the answer as a DataFrame |
| [`example.q`](examples/example.q) | From L: call Python with a number, a table, a callback and named arguments |
| [`fit.q`](examples/fit.q) | A query of L that calls NumPy once a symbol: a straight line through each one's prices |
| [`feed.q`](../../../examples/feed/lpy/feed.q) | A feedhandler: Python reads the source, L sends to a tickerplant. It is one of [four](../../../examples/feed/README.md) |
| [`debug.py`](examples/debug.py), [`debug.q`](examples/debug.q) | [Debugging](#debugging) in both directions. Both stop in [`charge.q`](examples/charge.q) |

## Start in Python

Save this as a script and run it with the interpreter that
[has the wheel](SETUP.md#install-the-wheel).

```python
import lpy                                                                      # Load the bridge module
from lpy import Symbols, Table, l                                               # Start the session and import the column wrappers

l["trades"] = Table(ticker=Symbols(["IBM", "AMD"]), px=[40, 2])                 # Publish two trades with symbol tickers
print(l("sum exec px from trades"))                                             # 42
print(l.trades["ticker"].count("IBM"))                                          # 1
lpy.stop()                                                                      # Release the embedded runtime
```

Importing `lpy` alone loads the package. Accessing `l`, `Table`, `array` or
`Symbols` starts the interpreter on first use. Choose one way to own
the session.

| Starting point | How to get the live namespace | Who stops it |
| --- | --- | --- |
| Python with defaults | `from lpy import l` | `lpy.stop()` |
| Python with options | `l = lpy.start(workers=1)` | `lpy.stop()` |
| Existing embedded SDK context | `l = lpy.attach(ctx)` | The context's owner |
| L after loading `p.q` | `p)from lpy import l` | The L process |

Pass the usual SDK options to `start`, including `workers`, `home` and
`read_only`. Call `attach` before accessing any lazy attribute. A second
attach to the same context returns the same namespace. Stopping or dropping
the context releases the Python objects L holds through lPy, except while an
lPy call into Python is live: then the stop is refused and L stays up. A
context's last handle dropped inside a callback leaves L running. Shutdown
is final for the process. Use a fresh process for each independent startup example.
Prefer releasing worker-held buffers before stopping. If a worker
drops its last handle after shutdown, lPy asks CPython to schedule
cleanup on the main thread. Cleanup needs that thread to own L and to
resume Python execution. If it cannot run, the allocation can stay live
until process exit.

```python
import l as sdk                                                                 # Use the SDK to own the context
import lpy                                                                      # Load the bridge for attachment

with sdk.start(sdk.EMBED, 1) as ctx, ctx.open(sdk.HOST) as conn:                # Open a local connection in an embedded session
    l = lpy.attach(ctx)                                                         # Share that session with lPy
    conn.query("fee:2")                                                         # Set a fee through the SDK
    assert l.fee == 2                                                           # Read the same binding through lPy
    l["price"] = 40                                                             # Assign the price from Python
    assert conn.query("price+fee") == 42                                        # Combine both values through the original connection
```

### Calls and names

| Python expression | Effect |
| --- | --- |
| `l("40+2")` or `l.eval("40+2")` | Evaluate source and convert the result. |
| `l("{x+y}", 40, 2)` | Evaluate a callable, then apply positional arguments. |
| `l["price"] = 40` | Set a typed value in L. A Python callable registers a callback. |
| `l["price"]` or `l.price` | Read the current value. |
| `l.call("shift", 40, 2)` | Look up the function each time. Use `l.call("f")` for zero arguments. |
| `shift = l.shift` then `shift(40, 2)` | Retain that L function, including across redefinition. |

Use brackets for qualified names like `l[".desk.price"]` and names shared
with Python methods. Names follow L identifier syntax. A write to a reserved
name such as `sum` raises `ValueError`. Missing names raise `KeyError` with
brackets and `AttributeError` with dot access. Failed evaluations raise
`RuntimeError`. The next call can still succeed. Supply data as arguments
instead of building source strings from values.

An L function accepts at most eight positional arguments. Calling a Python
function read back from `l["name"]` calls that original Python object
directly. To include the L dispatch, use `l.call("name", ...)` or evaluate
an L expression. The [two-way example](examples/example.py) executes all four steps.

```python
import lpy                                                                      # Import the session controls
from lpy import l                                                               # Access the live L namespace

l("shift:{x+y};42")                                                             # Define a two-argument addition function
shift = l.shift                                                                 # Keep its current definition
l["gross"] = lambda amount: shift(amount, 2)                                    # Register a Python callback that adds two in L
assert l("gross 40") == 42                                                      # Call back through Python and verify the result
lpy.stop()                                                                      # End the session
```

### Create a numeric column in Python

If you control the producer, pass the function and its arguments to
`lpy.array`. lPy runs the function once. A supported fresh NumPy vector can
become an L column without another allocation or a copy of its elements.
The return value is a read-only NumPy array. You can use the same array in
a table, send it to an L function, or wrap it in a Python `memoryview`.

```python
import numpy as np                                                              # Use NumPy as the array factory
import lpy                                                                      # Import the bridge helpers
from lpy import l                                                               # Start the embedded session

qty = lpy.array(np.arange, 1_000_000, dtype=np.int64)                           # Produce one million signed long quantities
l["orders"] = lpy.Table(qty=qty)                                                # Publish the array as a table column
assert not qty.flags.writeable                                                  # Require an immutable result
assert np.shares_memory(qty, l.orders["qty"])                                   # Verify the table shares the factory allocation
assert l.sum(memoryview(qty)) == 499_999_500_000                                # Sum the same data through a buffer view
lpy.stop()                                                                      # Release the runtime
```

Use `lpy.array(existing)` for an array you already have. Ordinary NumPy
arrays and lists require a snapshot. This keeps a later Python write from
changing a value already stored in L. A full view of a read-only L vector
can reuse its original storage.

The producer can be any synchronous callable. Positional and keyword
arguments go to the producer. If it keeps a writable view or returns
a partial view, lPy takes a snapshot. Without NumPy the same API accepts
numeric lists and supported buffers and returns a read-only memoryview.
See [allocation rules](#return-a-computed-column-without-a-copy) for sizes,
types and fallbacks.

### Read and update large tables

`Table` is an immutable snapshot of a flat, unkeyed L table. Construct
one with named columns of equal length or retrieve an existing table.
`len(t)` counts rows. `t.keys()` and iteration give column names in
stored order. `t["px"]` opens only that column. `dict(t)` opens them all.
Use `t["px", 0]` to get one Python scalar without building a column
array. Negative row numbers count from the end. An out-of-range row raises
`IndexError`. To scan or compute with NumPy, bind `px = t["px"]` once
and use that array repeatedly.
`Table(t)` reuses an existing table. A bound L function such as
`t.replace(px=l.neg)` runs directly on the native column.

```python
from lpy import l                                                               # Access the live namespace

l("trades:([]ticker:`IBM`AMD;px:40 2;qty:3 5);42")                              # Build a table with three typed columns
t = l.trades                                                                    # Read the table as a Python wrapper
assert len(t) == 2                                                              # Count rows in the wrapper
priced = t.replace(px=lambda a: a + 1)                                          # NumPy
l["revised"] = priced                                                           # Publish the changed table separately
assert list(t["px"]) == [40, 2]                                                 # Check the original prices are intact
assert l("sum exec px from revised") == 44                                      # Verify both increments in L
```

A replacement may be a vector or a function of the original column.
The function form lets lPy take ownership of eligible fresh NumPy results.
A mutable array supplied directly is copied. Unchanged columns share L
storage even when compressed. A missing column raises `KeyError`. An
incorrect row count raises `ValueError`. A failure leaves the input intact.
To use Python's built-in memoryview, pass a list or return an L expression
as in [example.py](examples/example.py).

`Symbols` preserves L symbol type and stores an immutable column. Length,
indexing, slicing, membership and `count` work without building a list of
all the strings. A slice returns a list of the requested strings. Use
`column.tolist()` for an ordinary Python list. Passing the whole column
back to L retains its original encoding. For dictionary-encoded columns,
`count` uses verified frequencies, including zero for a removed key.
Other layouts may require a scan or decode. Plain Python strings and lists
of strings stay text unless you explicitly use `Symbols`.

## Start in L

`\l p.q` opens Python in L. [Set-up](SETUP.md#start-in-l) says which Python it
takes and where the wheel put `p.q`.

```q
\l p.q
.p.eval "6*7"                                                                   / Evaluate Python and get 42
inc:.p.eval["lambda x: x+1";<];                                                 / Bind a Python function
inc 41                                                                          / Call it with an L value
.p.import`math                                                                  / Import a module
```

One `l` process hosts one Python: restart `l` to use another. When `l` exits,
Python stops where it is: running threads do not finish, `atexit` functions do
not run, and text still in the buffer of an open file is lost. Join threads and
close files before `exit`.

## The L side

The examples below run in `l` after `\l p.q`. A session that started in Python
has loaded it already.

Without NumPy support, use `sum(x)` on a memoryview.
With NumPy available, L-backed numeric inputs are read-only ndarrays.

```q
charge:{x+y};                                                                   / Define addition in L
p)from lpy import l                                                             # Access this same session from Python
p)l["adjust"]=lambda x:l.charge(x,2)                                            # Register a callback using the L function
adjust 40                                                                       / Call Python and get 42
```

This returns 42. Functions assigned through `l["name"]` receive
`Table` and `Symbols` objects. Functions bound via `.p.get` below
receive ordinary dictionaries of columns and lists of symbol text.

## Bind once and call many times

```q
inc:.p.eval "lambda x: x + 1";                                                  / Wrap a Python increment
inc 41                                                                          / Apply it to a long
root:.p.import[`math;`sqrt];                                                    / Import the square root function directly
root 25f                                                                        / Compute the square root of 25
p)def plus(a,b): return a+b                                                     # Define addition in Python
plus:.p.get`plus;                                                               / Bind the function in L
plus[20;22]                                                                     / Pass two positional values
```

These calls return 42, 5 and 42. `p)` and `.p.e` execute statements in
Python's `__main__` namespace. `.p.eval` evaluates an expression. Keep
evaluation and imports outside loops. An L call has up to eight argument
slots. Use `fn[]` for a zero-argument call. A Python callable has a rank,
as an L function does: see [Rank](#rank).

## Pass positional and keyword arguments

```q
p)def invoice(a,/,b,*xs,scale=1,**k):return (a+b+sum(xs))*scale+sum(k.values()) # Define a function with flexible arguments
bill:.p.get`invoice;                                                            / Fetch the Python callable
bill[10;11;.p.pykw[`scale;2]]                                                   / Scale two positional values by two
extra:.p.pyarglist 2 3 4;                                                       / Pack additional positional values
opts:.p.pykwargs `scale`fee!3 12;                                               / Bundle the multiplier and fee
bill[1;extra;opts]                                                              / Expand both bundles in one call
argc:.p.eval "lambda *xs:len(xs)";                                              / Count positional arguments
argc .p.pyarglist til 40                                                        / Expand forty values from one sequence
```

Both invoice calls return 42. The last call returns 40. A plain L vector
or dictionary passes as one Python argument. `invoice` and the `lambda`
take `*args`, so they have rank 1 and take any number of arguments. Use
`.p.pyarglist` for Python `*args`, `.p.pykw[name;value]` for one named
argument, and `.p.pykwargs` for `**kwargs`. Supply all positional arguments
first. Put `.p.pykwargs` last.
Duplicate keywords raise an error. Python checks the function signature,
including positional-only and keyword-only parameters.

Prepare `extra` and `opts` once when the values are constant. These objects
keep the converted Python values alive. Changes to mutable Python objects
remain visible on subsequent calls. Create a fresh pack for new values.

## Rank

An lPy binding has the rank L's iterators and projections read, as any L
function does: the positional parameters the callable needs. For a `def`
or `lambda` that is its positional parameters without a default (a bound
method's `self` not counted); for a NumPy ufunc, its `nin`; for a
`functools.partial`, `inspect.signature`'s. Defaults and keyword-only
parameters do not count. A callable with `*args`, a class, a callable
object and a builtin have rank 1 and take any number of arguments, as
does a subclass of ufunc or partial (the type is matched by name). Ranks
run from 1 to 8.

```q
p)def add(x, y): return x + y                                                   # Define a binary Python function
add:.p.get`add;                                                                 / Expose it as an L verb
10 add/ 1 2 3                                                                   / Fold from an initial value of ten
1 2 add' 10 20                                                                  / Add corresponding elements
add . 1 2                                                                       / Apply a pair of arguments
type add[1]                                                                     / Inspect the partially applied function
```

The fold answers 16, each-both `11 22`, `add . 1 2` answers 3, and `add[1]`
is a projection (104h), as one argument to any dyadic L function is. A pack
fills one slot, so `add[.p.pyarglist 1 2]` is a projection too: give packs
to callables with `*args`, and call a fixed-rank one with its arguments or
with `f . args`. To fold a rank-1 callable over two arguments, wrap it:
`{f[x;y]}/`.

## Pass a table as columns

```q
trades:([]qty:2 3 4;price:10 20 30);                                            / Create quantity and price columns
p)def total(t): return int(t['qty'] @ t['price'])                               # Compute the weighted total in Python
total:.p.get`total;                                                             / Look up the table function
total trades                                                                    / Pass both columns together
adjust:.p.eval "lambda t:dict(qty=t['qty'],price=t['price']+1)";                / Return new prices with unchanged quantities
revised:flip adjust trades;                                                     / Reassemble the returned columns as a table
```

Python receives a dictionary with a read-only array for each of these
two numeric columns. The dot product reads both columns and returns 200.
The second function reuses `qty` and allocates a new `price`. L reuses
the original quantity vector. Tiny results like these prices copy once.
Use `flip` on equal-length columns to make an L table. A Python
dictionary on its own returns an L dictionary. Pass flat, unkeyed tables.

### Return a computed column without a copy

A bound call can return a fresh NumPy array directly into L storage.
No decorator or output argument is needed. For example, this call updates
both sides of a quote while reusing the original size column.

```q
p)def widen(q,n):return dict(q,bid=q['bid']-n,ask=q['ask']+n)                   # Move bids down and asks up
widen:.p.get`widen;                                                             / Get the Python transform
n:100000;                                                                       / Set the number of quotes
quotes:([]bid:n?999999999j;ask:n?999999999j;size:n?999999999j);                 / Generate three long columns
result:flip widen[quotes;2];                                                    / Widen each side by two ticks
(result`bid)~quotes[`bid]-2                                                     / Verify all adjusted bids
```

With NumPy 2 installed, lPy can reserve storage while a synchronous function runs. Every call that converts its
result does so once NumPy is loaded, and so does `lpy.array(factory, ...)`;
raw calls do not. lPy installs its NumPy allocation policy once, on the
first such call, and arms it only while a call runs on the owner thread;
between calls NumPy's own allocator serves every request. A call has up
to eight pooled allocations of a page (4096 bytes) or more; a smaller
temporary stays NumPy's and never takes a slot. When the outermost call
returns, an array Python still holds gives its slot back and stays L
storage until Python frees it, so every call starts with eight. A call in
another `contextvars` context (an asyncio task, `Context.run`) installs
the policy there the first time its answer is a NumPy array. Excess
allocations, other threads, and a policy another library installed first
use the normal conversion path.

A result can be a contiguous, aligned, native-endian vector or a dictionary
of such vectors. It can have a different width or length from the input.
For example, comparing a float column with a threshold returns a Boolean
mask. A complete slice or reshape can reuse the allocation. The final
array determines the L type.

lPy waits until NumPy releases the allocation before transferring its
ownership to L. If Python keeps an array, slice or buffer, lPy takes a
snapshot so later writes cannot change the L result. Multiple uses of
the same eligible output can share one snapshot. Raw handles defer
conversion. These guarantees apply to normal Python objects and buffer views.
Never retain an unmanaged address past the lifetime of its owner.

### Write a column directly into L

```q
add:.p.import[`numpy;`add];                                                     / Import a ufunc with output support
direct:([]qty:trades`qty;price:.p.into[add;trades`price;1]);                    / Write incremented prices directly to L storage
revised~direct                                                                  / Compare with the previous table
```

This returns `1b`. `.p.into[fn;x;...]` allocates a fresh, zeroed L vector
with the length and numeric type of `x`. Python receives `fn(x,...,out)`
with `out` as the last positional argument. Up to seven inputs fit.
Return `out` or `None`. NumPy's `add` accepts that signature directly.

For a custom kernel, write to `out` in place. Assigning a new object to the
local name `out` leaves the destination unchanged. Release all handles
to the output before the call finishes. If Python keeps an array, slice
or memoryview pointing at the destination, L raises an error and withholds
the result. For a different shape or dtype use a regular call.

## Choose when to convert

| Operation | Result |
| --- | --- |
| `.p.eval "expr"`, `.p.qeval "expr"` | Convert the expression result to L. |
| `.p.get` and `.p.set[name;value]` | Read or write a Python global by name. |
| `.p.import[module;name]` | Import a module and bind a named attribute. |
| `.p.pyeval`, `.p.pyget`, `.p.pyimport` | Keep the Python object in L as a foreign handle. |
| `.p.q2py x`, `.p.py2q obj` | Convert explicitly in either direction. |
| `.p.qcallable obj`, `.p.pycallable obj` | Bind a callable whose results are converted or kept in Python. |
| `.p.getattr[obj;name]`, `.p.setattr[obj;name;value]` | Get a raw attribute or set an attribute. |
| `.p.call[fn;args;kwargs]` | Call with positional arguments and a keyword dictionary. Returns a raw handle. |
| `.p.repr obj` | Return the object's Python representation as text. |

```q
math:.p.import`math;                                                            / Import the whole module
root:math`:sqrt;                                                                / Bind its square root member
root 25f                                                                        / Apply the member to a float
raw:.p.eval["lambda x:x+1";>];                                                  / Keep the Python result unconverted
.p.py2q raw 41                                                                  / Convert the returned integer explicitly
kw:(enlist `b)!enlist 2;                                                        / Prepare one named argument
.p.py2q .p.call[.p.pyget`plus;enlist 40;kw]                                     / Combine a positional argument with the keyword
```

The final mode argument on `.p.eval`, `.p.get` or `.p.import` can be
`<` for conversion to L or `>` for a raw Python result. Use raw handles
to chain Python operations and convert only the final result. A leading
colon on a symbol selects an attribute. Use `.p.call` for literal arguments
that would otherwise select an attribute or the zero-argument form.

## Ownership and types

* L booleans, bytes, signed integers and floats convert to Python scalars.
  Python integers must fit a signed 64-bit integer. Python floats return
  as L doubles. `None` converts to `::`.
* Strings and symbols use UTF-8. Python text returns as an L string.
  Python bytes become byte vectors. The compatibility functions convert
  symbols to lists of text. The two-way interface preserves symbol vectors
  as `lpy.Symbols`, including in nested containers.
* Raw boolean, byte, signed 16/32/64-bit and 32/64-bit floating vectors
  export read-only buffers. Python may retain them. The buffer keeps the
  original L storage alive across reassignment and copy-on-write edits.
  Compressed input requires decoding. Numeric null sentinels travel as
  their stored values without a separate validity bitmap.
* A boolean lane from Python is 0 or 1, as the SDK requires: a buffer,
  array or output holding any other byte is refused with "boolean lanes
  use 0 or 1". Lawful lanes are checked in place, never rewritten.
* A full, unchanged L-backed array can return without copying. Independent
  Python buffers and partial or reversed views copy into L-owned storage.
  Supported native-endian two-dimensional buffers become lists of rows.
  Other dimensions above two, unsupported formats and swapped byte order
  raise errors. Use explicit Python conversions for temporal, GUID and
  other unsupported types.
* The SDK's own `l.from_py` converts some objects differently: it refuses
  `None` and makes a symbol of `bytes`. See
  [its table](../../../docs/SDK.md#python-object-mapping).
* Python lists and tuples convert recursively. A dictionary needs text
  keys to become an L dictionary. Keep arbitrary objects in Python using
  the raw forms.

## Call back into L and handle failures

```q
.p.set[`twice;{x+x}];                                                           / Expose an L callback in Python
.p.qeval "twice(21)"                                                            / Invoke the callback from a Python expression
@[.p.qeval;"1/0";{x}]                                                           / Trap the division error as text
inc 41                                                                          / Verify a subsequent call still works
```

The callback returns 42. The trapped error contains `ZeroDivisionError`
and the next call returns 42. Python callbacks can pass up to eight
positional arguments. Run bridge calls and L callbacks on the interpreter
thread. Python worker threads may release objects. The owner thread drains
deferred releases on bridge calls, snapshot access and session shutdown.
A callback or column transform cannot stop its active session. After
shutdown, functions and table or symbol snapshots reject access. A
previously exported numeric array still owns its data.

Use trusted code. One CPython interpreter lives for the process lifetime.
The bridge declines a second active interpreter and rejects use in a
forked child after initialization. Keep handles in the creating process.
Start a fresh process to load another Python runtime.

### Limits

* Guids and the temporal types (dates, times, timestamps, timespans and
  the rest) have no Python form: converting one raises TypeError naming
  the type. A keyed table has none either: unkey it with `0!`. An enumeration
  reads as its symbols, as `-8!` writes it.
* A Python function can't run in the parallel tasks of `peach`. With two or
  more workers such a call signals `noupdate`, as setting a global variable
  there does. `system "s"` shows how many there are: without `-s` L takes one
  for each physical core, at most 48, and one fewer if that would take every
  processor. `-s 2` can give one worker on a small machine.
  Use `each`, or pass the whole vector in one call. With one worker or none
  `peach` works as `each`, and the call answers.
* lPy installs no Python signal handlers when L hosts Python, so Ctrl-C
  does not interrupt a Python loop running inside a callback; L's own
  interrupt applies when control returns to L.
* A call from Python into L holds the GIL until L returns, as a C
  extension call does. Never make L wait on another thread of the same
  process that needs the GIL: a synchronous L handle to a socket a Python
  thread serves, say, waits forever, as both threads wait on each other.
  Threads blocked in I/O or in native code that released the GIL keep
  running.
* L never finalizes the interpreter it hosts: Python `atexit` handlers
  do not run and open files are closed by the process exit.
* After stop, a release a Python worker thread posts drains through one
  pending call on Python's main thread; if the thread that owns L is not
  Python's main thread, such releases wait for process exit.
* A Python dict holds each key once, so an L dictionary with a repeated key,
  or with two that Python counts as one (`1` and `1f`), raises ValueError:
  send a table, or the keys and values as two lists.
* L has no mask, so a NumPy masked array with a masked entry raises
  ValueError: send `x.filled(value)`, with L's null for that type (NaN for
  floats, the lowest value for integers) if the entries are missing data.
* A read-only NumPy view of an L column is protected by NumPy's flags
  and the buffer protocol. Writing through a raw pointer (`ctypes`,
  `array.ctypes.data`) or through a consumer that drops the flag is
  undefined: L may share those lanes.
* PyTorch drops the flag: `torch.from_numpy(a)`, `torch.as_tensor(a)` and
  `torch.asarray(a)` give a tensor over L's own lanes for some columns and a
  copy for others. Writing into it may change L's data. If you write, use
  `torch.tensor(a)`, or `a.copy()` first.
* `.p.into` refuses its result while Python still holds the output, which
  includes an object cycle the collector has not yet broken (a caught
  exception that keeps its frame); `gc.collect()` before the call clears it.

## Debugging

L's debugger works in both directions: set breakpoints in a `.q` file, step,
read locals and stop where an error is raised, also when Python made the call.
An editor attaches to a port that the program opens. Both examples stop in the
same L function, [charge.q](examples/charge.q).

| Example | Open the port | Wait for the editor |
| --- | --- | --- |
| [debug.q](examples/debug.q), L runs Python | `l debug.q -e 127.0.0.1:4711` | `.dbg.wait[]` |
| [debug.py](examples/debug.py), Python runs L | `l('.dbg.listen "127.0.0.1:4711"')` | `l('while[not system"e";system"sleep 0.1"];.dbg.wait[]')` |

In Python, the loop ends when an editor attaches. `.dbg.wait[]` alone does not
wait there: with no editor attached yet it returns at once. The port has no
password and runs any code it is sent, so keep it on `127.0.0.1`.

For VS Code, install the [L extension](../../../dbg/vscode/README.md) and put this in
`.vscode/launch.json`:

```json
{
  "version": "0.2.0",
  "configurations": [
    { "type": "l", "request": "attach", "name": "Attach to L", "port": 4711, "stopOnEntry": false }
  ]
}
```

Open `charge.q`, set a breakpoint on line 3, start one of the examples in the
folder `examples` and run "Attach to L":

1. The first stop is in `charge`, called by the Python function `quote`, with
   `px` 20 and `n` 2. Step Over runs the line, and `gross` is 40.
2. Continue stops there again, now with text in `px`. Continue once more and
   the editor stops at the error, `type`.
3. Continue ends the program. `debug.py` has printed `42` and `type`, and
   `debug.q` has printed `42` and `"python RuntimeError: type"`.

What to expect where the two languages meet:

* The call stack lists L functions. A Python function between two of them has
  no frame, and Step Into on a call to it stops in the L function it calls.
* An error in L stops the editor even if Python goes on to catch it. After
  Continue, Python receives it as `RuntimeError`.
* While L is stopped, every thread of the Python process waits.
* L answers the port only while a call into L runs, so an editor that attaches
  to an idle Python program waits for the next call.
* Disconnect lets the program run on, and it can be attached to again.

To debug the Python side at the same time, use `pdb`: run
`python -m pdb debug.py`, enter `b quote` and `c`, then attach the editor. The
two take turns: `pdb` stops in `quote`, and after `c` the editor stops in
`charge`. When L runs Python, put `breakpoint()` in the Python function, and
`pdb` uses the terminal L was started in.

## Probes

On Linux x86-64 you can look into a running program without changing it. L and
lPy hold probes: points in their code that a tracer can watch.
[ltrace](https://github.com/l-labs/ltrace) attaches to a process and prints
tables. It needs root:

```sh
sudo ./ltrace PID calls 10                                                      # The time in each function of L, over 10 seconds
```

`PID` is the process of L, or of Python if your program started there. In
Python, L is a library, and only ltrace 0.4.1 or newer finds it. To see one
Python function by itself, call it from a small function of L, such as
`f:{g x}`.

lPy's own probes tell how long Python took for each call, how many calls raised
an exception, and which vectors were copied. The
[tracing guide](../../../docs/guides/Tracing.md#lpy) has a program, a command
and an output for each, and the list of all probes.

## Reference

These facts hold for every name below:

- **Owner:** a converted value belongs to the side that receives it. A
  handle, `Table`, `Symbols` or array keeps what it needs alive by itself.
- **Thread:** the thread that runs L, except where a row says otherwise.
- **Since:** the first release of lPy, for ABI 5.

### The Python module

| Name | What it does and returns | Errors |
| --- | --- | --- |
| `lpy.l` | The live namespace. The first use starts L with the defaults. | those of `lpy.start`, at the first use |
| `lpy.start(*, workers=0, read_only=False, home=None)` | Starts L with options, given by name, and returns `l`. 0 workers takes the number in the environment variable `L_NW`, else one for each physical core, at most 48. `home` is L's home folder: without it `LHOME`, else `$HOME/l/`, else the working folder. | `RuntimeError` if lPy has a session or had one: L starts once in a process. `Error` of the package `l` if L can't start: you can call it again |
| `lpy.attach(ctx)` | Uses the embedded context `ctx` of the `l` package and returns `l`. `ctx` stays yours. Attaching it twice is allowed. | `RuntimeError` if lPy has or had another session, `ImportError` for another version of CPython than the wheel's |
| `lpy.stop()` | Ends the session that lPy started. Returns `None`. | `RuntimeError` for a session that lPy did not start, and "L session is in use" while a call into Python runs |
| `lpy.array(values)`, `lpy.array(factory, *args, **kw)` | A read-only array over an L vector: an ndarray with NumPy, else a memoryview. | what the factory raises; `TypeError` or `ValueError` for data that L has no vector for |
| `lpy.Table(source, **columns)` | An immutable table, from another table, a dict or pairs, and named columns. | `ValueError` for columns of different lengths |
| `Table.keys()` | The column names in order, a new list of `str`. | none |
| `Table.replace(**columns)` | A new table with other columns in place of the named ones. A callable gets the old column. | `KeyError` for a name that isn't there, `ValueError` for another length |
| `lpy.Symbols(names)` | An immutable symbol column, from any iterable of `str`. | `TypeError` for an item that isn't a `str` |
| `Symbols.count(name)` | How often a name occurs. | none: 0 for anything else |
| `Symbols.tolist()` | All the names, a new list of `str`. | none |
| `lpy.l.eval(source)` | Runs L source and converts the result. `l(source)` is the same. | `RuntimeError` with L's text |
| `lpy.l.call(name, *args)` | Applies the function that has this name now to at most eight arguments. | `RuntimeError` with L's text, also for an unknown name; `TypeError` for more arguments; `ValueError` for a name that L can't have |
| `lpy.__version__` | The release of the wheel, a `str`. | none |

After `lpy.stop()` any use of L raises `RuntimeError`, "L session is closed". On
another thread, or in a forked child, it is "L callback on wrong thread". For a
name that L doesn't have, `l[name]` raises `KeyError` and `l.name` raises
`AttributeError`. The stub [`__init__.pyi`](__init__.pyi) has an example for each
name, which an editor shows as you type.

```python example
import lpy

l = lpy.start(workers=1)                                                        # or: from lpy import l
print(l.eval("40+2"), lpy.l is l)
l("shift:{x+y};")                                                               # define a function in L
print(l.call("shift", 40, 2))

side = lpy.Symbols(["buy", "sell", "buy"])
print(side.count("buy"), side.tolist())

fills = lpy.Table(side=side, qty=lpy.array([5, 7, 9]))
more = fills.replace(qty=lpy.array([6, 8, 10]))
print(more.keys(), more["qty", 0], fills["qty", 0])

print(lpy.__version__.count(".") > 1)                                           # such as 2026.12.23.1
lpy.stop()
```

```text
42 True
42
2 ['buy', 'sell', 'buy']
['side', 'qty'] 6 5
True
```

`lpy.attach` has its example at the [start](#start-in-python) of this page.

### The L functions

A name is a symbol. *Object* is a handle to a Python object, as the calls
with `py` in their name return. An error is an L error with the Python
type and text, such as `"python NameError: ..."`.

| Name | What it does and returns |
| --- | --- |
| `.p.e "code"` | Runs statements in `__main__`. `p)code` is the same. Returns nothing. |
| `.p.eval "expr"`, `.p.eval["expr";mode]` | An expression's value in L, or a function if it is callable. Mode `<` converts what the function returns, `>` keeps it in Python. |
| `.p.qeval "expr"` | The value, always converted to L. |
| `.p.pyeval "expr"` | The value as an object. |
| ``.p.get`name`` | A global of `__main__`, as `.p.eval`. |
| ``.p.pyget`name`` | A global of `__main__`, as an object. |
| ``.p.set[`name;value]`` | Sets a global of `__main__`. An L function becomes a callable. |
| ``.p.import`module``, ``.p.import[`module;`name]`` | Imports a module, or binds one name of it. |
| ``.p.pyimport`module`` | The module as an object. |
| `.p.call[fn;args;kwargs]` | Calls an object with a list and a dictionary of arguments. Returns an object. |
| ``.p.getattr[object;`name]`` | An attribute as an object. |
| ``.p.setattr[object;`name;value]`` | Sets an attribute. |
| `.p.repr object` | Python's `repr` as text. |
| `.p.q2py value` | An L value as an object. |
| `.p.py2q object` | An object as an L value. |
| `.p.qcallable object` | A callable object as an L function that converts its results. |
| `.p.pycallable object` | A callable object as an L function whose results stay objects. |
| `.p.into[fn;x;...]` | A new vector like `x`, which `fn(x,...,out)` has filled. |
| ``.p.pykw[`name;value]`` | One keyword argument of a call. |
| `.p.pyarglist list` | Many positional arguments, as Python's `*args`. |
| `.p.pykwargs dict` | Many keyword arguments, as Python's `**kwargs`. |

```q example
\l p.q
.p.e "x=41"                                                                     / a statement
show .p.eval "x+1"
show .p.qeval "[x,x+1]"
.p.set[`y;1 2 3]                                                                / from L to Python
show .p.get`y
show .p.repr .p.pyget`y                                                         / an array, as NumPy is there
show .p.repr .p.pyeval "{'a':1}"
```

```text
42
41 42
1 2 3
"array([1, 2, 3])"
"{'a': 1}"
```

```q example
\l p.q
math:.p.import`math                                                             / a module
root:.p.import[`math;`sqrt]                                                     / one function of it
show root 25f
m:.p.pyimport`math                                                              / the module as an object
show .p.py2q .p.getattr[m;`e]
show .p.py2q .p.call[.p.getattr[m;`pow];(2f;5f);()!()]
c:.p.pyeval "type('C',(),{})()"                                                 / an empty object
.p.setattr[c;`limit;100]
show .p.py2q .p.getattr[c;`limit]
```

```text
5f
2.718282
32f
100
```

```q example
\l p.q
f:.p.pyeval "lambda *a,**k:sum(a)+sum(k.values())"
total:.p.qcallable f                                                            / answers with L values
show total .p.pyarglist 1 2 3
show total[1;.p.pykw[`fee;2]]
show total .p.pykwargs `a`b!10 20
keep:.p.pycallable f                                                            / answers with objects
show .p.py2q keep .p.q2py 7
```

```text
6
3
30
7
```

```q example
\l p.q
.p.e "def double(x,out):\n for i in range(len(x)): out[i]=2*x[i]"
show .p.into[.p.get`double;1 2 3]                                               / Python writes into L's vector
```

```text
2 4 6
```

## How the two entry points fit together

The Python package starts or attaches to an embedded context of the `l`
package, and that L loads `p.q` to reach back into Python. Both directions
use the same bridge. The SDK keeps its 32 calls.
Neither provider needs a Python runtime to load.

[two_way.py](tests/two_way.py) tests the three ways to start, each in a process of
its own: by first use, with options, and attached to a context.

## Tests

With the Python that has the wheel, and the L executable of the same release:

```sh
/path/to/lpy-env/bin/python ffi/python/lpy/tests/test.py /path/to/l             # One line for each script that passed
```

With NumPy it runs all the `.q` files of the table, then `example.q` and
`fit.q`. Without NumPy it runs the first three and names what it left out.
`two_way.py` is run by itself:

```sh
/path/to/lpy-env/bin/python ffi/python/lpy/tests/two_way.py                     # One line for each way to start
```

```text
lPy lazy passed
lPy explicit passed
lPy attached passed
```

| Test | Checks |
| --- | --- |
| [`test.q`](tests/test.q) | Calls, conversions, errors and lifetimes, without NumPy |
| [`two_way.q`](tests/two_way.q) | L and Python call each other and share names and tables |
| [`live.q`](tests/live.q) | Python reads L's tables and calls its functions, a million rows |
| [`numpy.q`](tests/numpy.q) | Every NumPy type and layout, into L and back |
| [`arrays.q`](tests/arrays.q) | An array made by `lpy.array` keeps its address in L |
| [`tickers.q`](tests/tickers.q) | A table with symbols changes one column in Python and shares the rest |
| [`probe.q`](tests/probe.q) | Each way that data crosses, once: also what a tracer is pointed at |
| [`two_way.py`](tests/two_way.py) | The three ways to start from Python, with the installed wheel. `two_way.py --wheel FOLDER` tests a wheel that isn't installed: the only `l_native` wheel in that folder |
