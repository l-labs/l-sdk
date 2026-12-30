# L native SDK

You have a million prices in memory. You want their sum. Somewhere between
those two facts, it is remarkably easy to arrange for a million prices to
be copied, twice, before anyone adds anything.

L is an in-memory column database and interpreter. You can run it in your
process or connect to an L server. In either case, you can ask who owns
the prices, where they live and what it costs to read them.

**One API, 32 calls, in C, Rust and Python.** The
[C header](../ffi/c/l.h) defines the ABI. The [Rust crate](../ffi/rust)
exposes it through `l::sys` and typed handles. The
[Python package](../ffi/python) exposes it through `l` and adds optional
conversions.

The language itself is in the [L language reference](LREF.md).

- [Install](#install)
- [Your first program](#your-first-program)
- [Contexts and connections](#contexts-and-connections)
- [Names](#names-what-each-call-is-and-why-it-is-called-that)
- [Ownership and errors](#ownership-and-errors)
- [Values](#values)
- [Zero-copy reads and fills](#zero-copy-reads-and-fills)
- [Enums and named domains](#enums-and-named-domains)
- [Writers and parallel fill](#writers-and-parallel-fill)
- [IPC](#connect-to-a-remote-ip-or-a-unix-socket)
- [Feed handlers](#feed-handlers-watching-a-file-descriptor)
- [Python](#python)
- [Export a plugin](#export-a-plugin)
- [USDT probes](#usdt-probes)
- [API: every call and every name](#api-every-call-and-every-name)

## Contents

- [Install](#install)
  - [1. Check the requirements](#1-check-the-requirements)
  - [2. Download the SDK](#2-download-the-sdk)
  - [3. Check the installation](#3-check-the-installation)
- [Your first program](#your-first-program)
  - [1. Start a server](#1-start-a-server)
  - [2. Save an example](#2-save-an-example)
  - [Start, open, evaluate, call, read, close](#start-open-evaluate-call-read-close)
  - [3. Compile and run](#3-compile-and-run)
  - [Embed and evaluate](#embed-and-evaluate)
- [Contexts and connections](#contexts-and-connections)
  - [Start options](#start-options)
  - [ABI and option records](#abi-and-option-records)
- [Names: what each call is and why it is called that](#names-what-each-call-is-and-why-it-is-called-that)
  - [The 32 calls](#the-32-calls)
  - [Handle and value types](#handle-and-value-types)
  - [The watch endpoint: `L_WATCH`](#the-watch-endpoint-l_watch)
- [Ownership and errors](#ownership-and-errors)
  - [Ownership rules](#ownership-rules)
  - [Status codes](#status-codes)
  - [Diagnostics](#diagnostics)
  - [Handle an error and shut down](#handle-an-error-and-shut-down)
  - [Clean shutdown](#clean-shutdown)
  - [Using IPC from multiple threads](#using-ipc-from-multiple-threads)
  - [Fork](#fork)
  - [Locale](#locale)
  - [Floating-point mode](#floating-point-mode)
- [Values](#values)
  - [Inspect a value](#inspect-a-value)
  - [Element types](#element-types)
  - [Build a vector, dictionary and table](#build-a-vector-dictionary-and-table)
  - [Container rules](#container-rules)
  - [Encode and decode a value](#encode-and-decode-a-value)
- [Zero-copy reads and fills](#zero-copy-reads-and-fills)
  - [Fill a vector and borrow its elements](#fill-a-vector-and-borrow-its-elements)
  - [Fill rules](#fill-rules)
  - [Borrow or copy](#borrow-or-copy)
  - [Transfer vector storage](#transfer-vector-storage)
- [Enums and named domains](#enums-and-named-domains)
  - [Domain and code rules](#domain-and-code-rules)
  - [What crosses IPC](#what-crosses-ipc)
- [Writers and parallel fill](#writers-and-parallel-fill)
  - [Parallel fill with `pfor`](#parallel-fill-with-pfor)
  - [Scheduling rules](#scheduling-rules)
  - [Write, seal and abort](#write-seal-and-abort)
- [Connect to a remote IP or a Unix socket](#connect-to-a-remote-ip-or-a-unix-socket)
  - [Endpoints](#endpoints)
  - [Local sockets](#local-sockets)
  - [Evaluate source or call a function](#evaluate-source-or-call-a-function)
  - [Waits and signals](#waits-and-signals)
  - [Asynchronous messages and descriptor readiness](#asynchronous-messages-and-descriptor-readiness)
  - [Mapped replies on Linux](#mapped-replies-on-linux)
- [Feed handlers: watching a file descriptor](#feed-handlers-watching-a-file-descriptor)
  - [Open, call, end](#open-call-end)
  - [The pump](#the-pump)
  - [A handler in three languages](#a-handler-in-three-languages)
- [Python](#python)
  - [Installation and loading](#installation-and-loading)
  - [Connect to an L process from Python](#connect-to-an-l-process-from-python)
  - [Values and buffers](#values-and-buffers)
  - [Exceptions and callbacks](#exceptions-and-callbacks)
  - [Optional conversions](#optional-conversions)
  - [Calling Python from L](#calling-python-from-l)
- [Export a plugin](#export-a-plugin)
  - [Plugin execution limits](#plugin-execution-limits)
- [USDT probes](#usdt-probes)
- [Integration boundary](#integration-boundary)
- [API: every call and every name](#api-every-call-and-every-name)
  - [Run the examples](#run-the-examples)
  - [The 32 calls](#the-32-calls-1)
  - [Types and records](#types-and-records)
  - [Every `L_` name](#every-l_-name)
  - [Endpoints](#endpoints-1)

## Install

The first decision is where the interpreter will run. Make it when you
link your program or install your wheel. There is no provider selection
on the query path.

| Deployment | Linux | macOS | C link | Rust `L_PROVIDER` | Python wheel |
| --- | --- | --- | --- | --- | --- |
| IPC client | `libl.so` | `libl.dylib` | `-ll` | `l` | `l-client` |
| Embed L, with IPC available | `libembedl.so` | `libembedl.dylib` | `-lembedl` | `embedl` | `l-native` |

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

Each of the two libraries is a *provider* of the 32 calls, and both export the
same symbols. Use one of them in a process. `libembedl` has the client's calls
too, so a program that embeds L needs only that one. If a library that you
load brings `libl` with it, load it privately (`dlopen` with `RTLD_LOCAL`): a
plugin bound in the embedded L otherwise calls into `libl` and can crash the
program. The client library handles values and wire frames locally. It needs a server
to execute queries and returns `L_UNSUPPORTED` for an embedded start.

You build nothing of L itself. Each release carries the libraries,
`l.h`, the Rust crate, the Python wheels and the L executable. The
[README](../README.md#set-up) goes from a release's downloads to a first
answer. The [C](guides/C.md), [Rust](guides/Rust.md) and
[Python](guides/Python.md) guides go on from there, and the
[Parquet](guides/Parquet.md), [ClickHouse](guides/ClickHouse.md) and
[SQL](guides/SQL.md) guides start the three plugins.

### 1. Check the requirements

Use a 64-bit Unix system: Linux x86-64 with x86-64-v3 or later and glibc
2.28 or later, or Apple silicon with macOS 13 or later. There are three
Linux builds: [which one runs on your processor](../README.md#choose-your-setup).

The libraries and the L executable start for 30 days after the release was made.
Then a new process stops with exit status 3 and says that the term has
expired: take a newer release. A process that already runs isn't stopped.

The Linux libraries and the L executable unpack themselves as they start. They
need `/proc` mounted and executable memory files allowed; without them they
print why and end the process with status 4.

| Requirement | Linux | macOS |
| --- | --- | --- |
| C application | A C99 or C++17 compiler | `/usr/bin/clang` from the command-line developer tools |
| Rust application | Rust 1.89 or later and Cargo | Rust 1.89 or later and Cargo |
| Python application | CPython 3.10 or later | CPython 3.10 or later |

On macOS, install the command-line developer tools if needed:

```sh
xcode-select --install                                                          # Install the macOS compiler tools
```

For Python, create an environment for the wheels.

```sh
python3 -m venv .venv                                                           # Isolate this Python installation
. .venv/bin/activate                                                            # Activate the environment in this shell
```

### 2. Download the SDK

Follow [Set up](../README.md#set-up) in the main README first. This page uses
what it leaves in your shell:

| Name | What it is |
| --- | --- |
| `$assets` | The folder with the release's downloads: the wheels and `l`, the L executable |
| `$L_SDK` | The folder of the unpacked SDK archive |
| `$L_LIB_DIR` | `$L_SDK/lib`, the libraries |

The libraries are found by their versioned links, so keep `lib/` intact.

| Archive path | Contents |
| --- | --- |
| `include/l.h` | Public C and C++ header |
| `lib/` | Both providers and their versioned links |
| `rust/` | Rust crate, build script and ABI lock |
| `examples/` | The C, Rust and Python client examples |

For the Python examples, install the embedding wheel from the same
release. It also runs the client examples.

```sh
python -m pip install "$assets"/l_native-*-cp310-abi3-*.whl                     # Install the wheel for embedding
```

For an IPC-only Python installation, use a separate environment and
install the client wheel.

```sh
python -m pip install "$assets"/l_client-*-cp310-abi3-*.whl                     # Install the IPC-only wheel
```

For Cargo, add the following dependency to `Cargo.toml`, adjusting the
path to `rust/` in your `$L_SDK`.

```toml
[dependencies]                                                                  # List the application dependencies
l = { package = "l-native", path = "/path/to/the/sdk/rust" }                   # Import the local SDK crate as l
```

In a checkout of this repository, point the dependency at `ffi/rust`.

### 3. Check the installation

List both providers and their links. The archive must be one
[for your processor](../README.md#choose-your-setup).

```sh
ls "$L_LIB_DIR"/libl.* "$L_LIB_DIR"/libembedl.*                                 # Verify that both shared libraries are available
```

The [first program](#your-first-program) below then prints `42`.

## Your first program

A useful first test is to close the connection *before* reading the
answer. If the answer disappears with the socket, you have learned
something rather consequential about your client.

### 1. Start a server

In a separate terminal, in the folder that holds the L executable `l`,
start L on port 5010. All pages of the SDK use this port. The
examples with asynchronous messages call the function in the script, which
sends its argument back.

```sh
printf '%s\n' 'sdk_echo:{[x](neg .z.w)x;::}' > echo.q                           # Write the callback used by asynchronous examples
./l echo.q -q -p 127.0.0.1:5010                                                 # Load the callback and listen on loopback
```

Leave the server running. The embedded examples need no server.

### 2. Save an example

Each C and Rust example up to [Feed
handlers](#feed-handlers-watching-a-file-descriptor) defines a complete `run`
function. Save one example at a time as `example.c` or `example.rs`. Save
a Python example as `example.py`.

The commands in step 3 supply the entry point for C and Rust. Use the
same commands for subsequent examples. Run each embedded example in a
fresh process.

### Start, open, evaluate, call, read, close

Evaluate a vector, call `sum`, close the connection and read the integer
result. Each program prints `42`.

**C**

```c
#include <l.h>                                            // the C SDK: types, calls and statuses
#include <stdio.h>                                        // printf, for the answer

int run(void)                                             // 0 on success, nonzero on any failure
{                                                                               // Run the client reduction over IPC
    l_opts opts = L_CLIENT_OPTS;                          // a client: no interpreter in this process
    l_conn_opts peer = L_LOCAL_OPTS(5010);                // the L process on this host, port 5010
    l_ctx *ctx;                                           // the context: owns values and connections
    l_conn *conn;                                         // where queries go
    l_val v, sum;                                         // opaque handles, each owned once returned
    int64_t n;                                            // the answer, copied out of L
    l_err e;                                              // the message, when a call fails
    l_status s = l_start(&opts, &ctx, &e);                // start; this thread becomes the owner
    if (s) return s;                                      // start failed: nothing to stop
    s = l_open(ctx, &peer, &conn, &e);                    // connect; L_IO or L_TIMEOUT if none listens
    if (!s) s = l_eval(conn, L_STR("10 20 12"), &v, &e);  // run source there; v is ours; L_REMOTE on error
    if (!s) s = l_call(conn, L_NAME("sum"), &v, 1, &sum, &e);  // apply sum to v (borrowed); sum is ours
    if (!s) s = l_close(conn);                            // free the connection; v and sum stay valid
    if (!s) s = l_unbox(ctx, sum, L_I64, &n, &e);         // copy the atom out; L_TYPE unless a long
    if (!s) printf("%lld\n", (long long)n);               // prints 42
    return l_stop(ctx) || s || n != 42;                   // stop frees every value; nonzero on failure
}                                                                               // Finish the checked client session
```

**Rust**

```rust
fn run() -> l::Result<()> {                      // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;  // a client context, owned by this thread
    let mut c = ctx.open(l::Open::Ipc(l::Ipc::new(l::Endpoint::Local(5010))))?;  // connect to the L process on port 5010
    let v = c.eval("10 20 12")?;                 // run source there; v is an owned l::Val
    let sum = c.call("sum", &[v.as_ref()])?;     // apply sum, lending v; the result is owned
    c.close();                                   // free the connection; v and sum stay valid
    let n = sum.unbox::<i64>()?;                 // copy the atom out; Status::TYPE unless a long
    println!("{n}");                             // prints 42
    assert_eq!(n, 42);                           // the answer the server gave
    Ok(())                                       // values drop first, then ctx stops
}                                                                               // Drop the client context after checking the sum
```

**Python**

```python
import l                                           # the L SDK

with l.start() as ctx:                             # a client context, stopped at the block's end
    with ctx.open(l.LOCAL, port=5010) as c:        # connect to the L process on port 5010
        total = c.call("sum", c.eval("10 20 12"))  # eval gives a value; call applies sum to it
    n = ctx.unbox(total, l.I64)                    # copy the long out; values outlive c
    print(n)                                       # prints 42
    assert n == 42                                 # the answer the server gave
```

### 3. Compile and run

Run them in the shell of [Set up](../README.md#set-up). They use the
embedding provider so that the same commands work for every example. For
an IPC-only application, change `-lembedl` to `-ll` in C, or `-l embedl`
to `-l l` in Rust.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

**C**

```sh
{ cat example.c; printf '\nint main(void) { return run(); }\n'; } > main.c      # Add a standalone C entry point
# Compile the sample against the embedded provider
cc -O3 -std=c99 -I"$L_SDK/include" main.c -L"$L_LIB_DIR" -lembedl \
  -pthread -Wl,-rpath,"$L_LIB_DIR" -o example-c                                 # Link thread support and record the runtime path
./example-c                                                                     # Execute the C sample
```

**Rust**

```sh
# Compile the SDK as a Rust library
rustc -C opt-level=3 --edition=2021 --crate-name l --crate-type rlib "$L_SDK/rust/l.rs" \
  -o libl.rlib                                                                  # Save the compiled crate locally
{ cat example.rs; printf '\nfn main() -> l::Result<()> { run() }\n'; } > main.rs  # Add an entry point that propagates errors
# Make the local crate available to the example
# Link the embedded provider and set its runtime path
rustc -C opt-level=3 --edition=2021 main.rs --extern l=libl.rlib \
  -L "native=$L_LIB_DIR" -l embedl -C "link-arg=-Wl,-rpath,$L_LIB_DIR" \
  -o example-rust                                                               # Name the Rust executable
./example-rust                                                                  # Run the Rust sample
```

**Python**

```sh
. .venv/bin/activate                                                            # Use the environment containing the wheel
python example.py                                                               # Run the Python sample
```

For a Cargo project, `build.rs` selects the provider and its link-time
search path. Configure the runtime library search path separately.

```sh
L_PROVIDER=l cargo build --release                                              # Select the client library for Cargo
L_PROVIDER=embedl cargo build --release                                         # Select the embedded library for Cargo
```

### Embed and evaluate

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

Start the interpreter in your process and evaluate `6*7`. The C example
leaves its connection and value to `l_stop`. Rust drops them in reverse
declaration order. Python exits the connection before the context.

**C**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                    // the C SDK: types, calls and statuses
#include <stdio.h>                                // printf, for the answer

int run(void)                                     // 0 on success, nonzero on any failure
{                                                                               // Run a query in the host process
    l_opts opts = L_EMBED_OPTS;                   // embedded: the interpreter runs in-process
    l_conn_opts host = L_HOST_OPTS;               // a connection to that interpreter
    l_ctx *ctx;                                   // the context: owns values and connections
    l_conn *c;                                    // where queries go
    l_val v;                                      // the answer's handle, owned once returned
    int64_t n;                                    // the answer, copied out of L
    l_err e;                                      // the message, when a call fails
    l_status s = l_start(&opts, &ctx, &e);        // start L here; a second embedded start: L_BUSY
    if (s) return s;                              // start failed: nothing to stop
    s = l_open(ctx, &host, &c, &e);               // in-process: no socket, no wire format
    if (!s) s = l_eval(c, L_STR("6*7"), &v, &e);  // run source; v is ours; L_ENGINE on an L error
    if (!s) s = l_unbox(ctx, v, L_I64, &n, &e);   // copy the atom out; L_TYPE unless a long
    if (!s) printf("%lld\n", (long long)n);       // prints 42
    return l_stop(ctx) || s || n != 42;           // stopping an embedded context is final
}                                                                               // Finish the embedded evaluation
```

**Rust**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                     // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Embed(l::Embed::default()))?;  // embedded L, default options
    let mut host = ctx.open(l::Open::Host)?;    // the in-process connection
    let n = host.eval("6*7")?.unbox::<i64>()?;  // run source, copy the long out; the value drops
    println!("{n}");                            // prints 42
    assert_eq!(n, 42);                          // the answer L gave
    Ok(())                                      // host closes, then ctx stops
}                                                                               // Release the owned interpreter after the check
```

**Python**

```python
import l                                                 # the L SDK

with l.start(l.EMBED) as ctx, ctx.open(l.HOST) as host:  # embedded L and its in-process connection
    n = ctx.unbox(host.eval("6*7"), l.I64)               # run source; copy the long into a Python int
    print(n)                                             # prints 42
    assert n == 42                                       # the answer L gave
```

## Contexts and connections

Suppose you read a table from one server and send a column of it to
another. Which connection owns the column? Neither. That is the reason
there are two handles.

| Handle | Created by | Owns or controls | Released by |
| --- | --- | --- | --- |
| Context, `l_ctx` | `l_start` | Values, their memory, writers and connections | `l_stop` |
| Connection, `l_conn` | `l_open` | A destination for queries and its connection state | `l_close` |

- A context belongs to the thread that started it.
- A connection belongs to one context.
- A value belongs to the context that issued it.
- A value survives the close of the connection that returned it.
- A value can be passed directly to another connection of the same
  context. The caller need not copy it through an intermediate buffer.
- Value operations, writers and `pfor` need no connection.
- `l_stop` frees the context's remaining values, connections and writers.
- A transferred [lease](#transfer-vector-storage) has its own lifetime.

A client context creates values locally and sends queries to a server.
An embedded context can open host and IPC connections, and watches: an
`L_WATCH` connection lends L a descriptor of yours.

Keep a client context for the life of a session. Starting and stopping
one for every request can force large replies to be mapped afresh.

### Start options

In C, initialize `l_opts` with `L_CLIENT_OPTS` or `L_EMBED_OPTS`.
Rust uses `Start::Client` or `Start::Embed(Embed::default())`. Python
uses `l.start(mode=l.CLIENT, workers=0, flags=0, home=None)`.

| Parameter | Default | Contract |
| --- | --- | --- |
| `mode` | Client in Rust and Python | `L_CLIENT` or `L_EMBED` |
| `workers` | `0` | Embedded worker limit. Zero takes the number in the environment variable `L_NW`, else [L's own choice](#how-many-workers-l-takes). Above 32,767 returns `L_RANGE`. |
| `flags` | `0` | Embedded flags below. Unknown bits return `L_ARG`. |
| `home` | Empty | L's home folder, where it looks for its start files. Empty takes the environment variable `LHOME`, else `$HOME/l/`, else the folder that the process runs in. The path and suffix must fit the interpreter's 256-byte home buffer, including the terminator. |

A client context rejects nonzero workers, nonzero flags and a nonempty
home with `L_ARG`.

#### How many workers L takes

Without a number L takes one worker for each physical core that the process may
use, on a Mac for each performance core: at most 48, and one fewer if that would
take every processor.

| Embedded flag | Effect |
| --- | --- |
| `L_READ_ONLY` | Refuses writes from remote IPC clients, as the L executable does with `-b`. |
| `L_SIGNALS` | Replaces the process's SIGINT and SIGALRM handlers. SIGINT stops a query. SIGALRM ends it, as the time limit that `\T` sets for clients does. Without this flag `\T N` is an error for `N` above 0: `T needs L_SIGNALS`. Adds a crash summary for SIGSEGV and SIGBUS where the default action remains installed. |
| `L_CONSOLE` | Probes stdin. On a terminal, reads `LINES` and `COLUMNS` and enables editing when `TERM` permits. It does not run a console. |

Rust's `Embed` has `workers`, `home`, `read_only`, `signals` and
`console` fields.

There is one embedded interpreter per process.

| Attempt | Result |
| --- | --- |
| Start while it is active | `L_BUSY` |
| Start after embedded shutdown | `L_CLOSED` |
| Start after an attempt that failed | A new attempt: it works once the cause is gone |

Only a stop is final. A start that fails says why in `err`:

| Status and text | Cause | What to do |
| --- | --- | --- |
| `L_ENGINE`, `stack`, or the process ends with SIGSEGV | The thread's stack is too small | Start on a thread with 512 KB of stack or more |
| `L_ENGINE`, `home too long` | The home folder, with the ending that L adds, has 256 bytes or more | Give a shorter path |
| `L_ENGINE`, `stop` | A Ctrl-C during a start with `L_SIGNALS` | Start again |
| `L_ENGINE`, `boot` | L's own start code failed and gave no reason | Start again. If it stays, report it |

#### What an embedded start and stop do to the process

- **A start runs a script.** Like the L program, L loads the file named by the
  environment variable `QINIT`, or else `q.q` in the folder that the process
  runs in, if there is one. Its errors are printed, not returned. To load
  none, set `QINIT` to the path of an empty file before the start.
  A script with `\T 5` in it stops at that line if the start hasn't the flag
  `L_SIGNALS`: L starts, but the lines after it don't run.
- **SIGPIPE is ignored** from the start on, for the whole process and also
  after the stop. A write to a closed socket then returns the error `EPIPE`.
- **A time limit is for clients.** `\T N` limits the requests that clients send
  to an L in your process, not your own `l_eval` and `l_call`. Each such request
  sets the process's one timer, so one that your program set with `alarm` or
  `setitimer` is lost. Without `\T N` L leaves it alone. To limit an `l_eval`
  yourself, start with `L_SIGNALS` and call `alarm(2)` before it and `alarm(0)`
  after it: after two seconds it ends with `L_ENGINE` and the text `stop`.
- **L's worker threads stay** until the process ends, also after the stop. Leave
  `main` by `return` or `exit`. After `pthread_exit` in `main` the process
  doesn't end once a query has used the workers: Ctrl-C and a plain `kill` are
  blocked there, so it takes `kill -9`. On Linux `dlclose` leaves `libembedl`
  loaded for the same reason.
- **L's worker threads block** `SIGINT`, `SIGTERM` and `SIGALRM`: your own
  threads get those. Any other signal sent to the process can run its handler on
  a worker. The workers use the CPUs that the thread of `l_start` may use.
- **A stop ends the context and nothing else of L.** A port that L opened
  with `\p` keeps listening, connections that L opened with `hopen` stay
  open, and the signal handlers of `L_SIGNALS` stay in place. As L can't
  start twice in a process, close them before the stop: `system"p 0"` for
  the port and `hclose` for each handle; then set your own signal handlers.
- **To know that messages arrived**, let L ask each `h` that it sent to with
  `neg[h]` for an answer before the stop: `h"1"` with `l_eval`. The other side
  answers after it has handled the messages before it, and if it is gone, the
  call fails. `neg[h][]` waits only until all is sent: what the other side
  hasn't read when it ends is lost.
- **Symbol names stay** in memory until the process ends. For text with many
  different values, use char vectors instead of symbols.

### ABI and option records

The SDK uses ABI 5 and 64-bit Unix C layouts. The
[ABI lock](../ffi/rust/abi.lock) records the declarations and layouts.

| Record | Minimum `size` | `abi` | Reserved field |
| --- | ---: | --- | --- |
| `l_opts` | 40 | `L_ABI_VERSION` | None |
| `l_conn_opts` | 88 | `L_ABI_VERSION` | `reserved`, bytes 84–87, must be zero |
| `l_conn_opts` for `L_WATCH` | 120 | `L_ABI_VERSION` | `reserved` and `reserved2`, bytes 116–119, must be zero |

- Start from an initializer. It sets `size` and `abi`.
- A null options pointer or undersized record, including size zero,
  returns `L_ARG`.
- ABI zero or a different ABI returns `L_UNSUPPORTED`.
- A nonzero `reserved`, or a nonzero `reserved2` in a record of 120
  bytes or more, returns `L_ARG`.
- Within ABI 5, fields can be appended at or beyond the original sizes.
  A library reads a field only when the whole field lies within `size`.
  It ignores unknown fields and defaults missing ones.
- A plugin built for an earlier SDK ABI fails to bind with
  `ffi:abi-version`, one built for a later ABI with `upgrade`.

## Names: what each call is and why it is called that

If a program is going to copy a gigabyte, the programmer ought to be
able to find the copy by reading the program. This is why `span` and
`read` have different names. (It is also why the distinction survives
all the way to Python.)

- **`l_` marks the SDK.** C has one symbol namespace, shared by every
  library in the process, so every SDK function and type starts with
  `l_` and every constant with `L_`. Rust and Python have modules, so
  the prefix becomes the module: `l_start` is `l.start` and
  `l::Ctx::start`; `L_I64` is `l.I64` and `l::sys::L_I64`, with typed
  forms such as `l::Attr::Sorted` and `l::Status::ARG`.
- **One word per call.** A call that acts is a verb (`open`, `fill`,
  `seal`, `send`). A call that hands you a thing is that noun (`atom`,
  `table`, `span`, `sock`). There is no get/set pair, and `pfor`,
  parallel for, is the one compound.
- **Handles are nouns, and come first.** `l_ctx`, `l_conn`, `l_writer`,
  `l_lease` and `l_val` are what you hold. A call takes its handle, or
  the handle's address, as its first argument; Rust and Python make it
  the receiver.
- **A lane is one element of a vector**, with a fixed width: 8 bytes for
  `L_I64`, 1 for `L_BOOL`, an `l_bytes` record for a symbol. `array`
  copies lanes in, `fill` lends you new lanes, `span` lends existing
  lanes and `read` copies lanes out.
- **32 calls, fixed on purpose.** A new feature arrives through the
  existing calls and their option records, never as a 33rd export: the
  [watch endpoint](#the-watch-endpoint-l_watch) is a new kind of
  connection, not a new call. A fixed set is learned once and keeps the
  ABI stable. Each release checks that every name is
  documented here and that its example runs;
  [`abi.lock`](../ffi/rust/abi.lock) holds Rust's declarations to `l.h`
  the same way.
- **The mirror.** Python puts each call on the object it works on
  (`l.Ctx`, `l.Conn`, `l.Writer`) under C's name without the prefix, in
  C's argument order, and raises a subclass of `l.Error` for a status.
  Rust puts each call on its type (`Ctx` makes values, `Conn` runs
  queries, `Val` and `ValRef` read, `Writer` writes), takes the lane
  type as a type parameter (`ctx.atom(7i64)`, `v.span::<f64>()`) and
  runs the releasing calls (`stop`, `close`, `drop`, `abort`) on drop.
  Python's additions, the conversions, `Conn.query`, `Conn.fileno`,
  `Conn.pump` and helpers such as `Writer.type`, are listed and checked
  by the same suite.

### The 32 calls

`ctx` is a context, `c` a connection, `v` an owned value, `r` a borrowed
Rust `ValRef` and `w` a writer.

#### Lifetimes

| C name | Rust name | Python name | What it does | Why the name |
| --- | --- | --- | --- | --- |
| `l_start` | `Ctx::start(Start::Client)` or `Ctx::start(Start::Embed(..))` | `l.start(mode=l.CLIENT)` | Creates a context: an IPC client (`L_CLIENT`) or the process's one embedded interpreter (`L_EMBED`). The calling thread becomes its owner. | It starts a context and, embedded, the interpreter. |
| `l_stop` | `ctx.stop()`, or drop the `Ctx` | `ctx.stop()`, or leave its `with` block | Frees the context with every value, connection and writer it owns. Stopping an embedded context is final. | It ends what `l_start` began. |
| `l_keep` | `ctx.keep(r)` | `ctx.keep(v)` | Returns a second, independently owned handle to the same value. | You keep the value after the first handle goes. |
| `l_drop` | drop the `Val` | `ctx.drop(v)`, or let Python collect it | Releases one owned handle. `l_drop(ctx, 0)` does nothing. | You drop your hold. `keep` and `drop` are a pair. |

#### Queries and messages

| C name | Rust name | Python name | What it does | Why the name |
| --- | --- | --- | --- | --- |
| `l_open` | `ctx.open(Open::Host)`, `ctx.open(Open::Ipc(..))` or `ctx.open(Open::watch(..))` | `ctx.open(l.HOST)`, `ctx.open(l.LOCAL, port=5010)` or `ctx.open(l.WATCH, ...)` | Opens a connection: `L_HOST` is this process, the IPC endpoints reach another L process, `L_WATCH` watches your descriptor. | You open a connection the way you open a file. |
| `l_close` | `c.close()`, or drop the `Conn` | `c.close()`, or leave its `with` block | Closes one connection. The values it returned stay valid. | The other half of `open`. |
| `l_eval` | `c.eval(src)` | `c.eval(src)` | Evaluates L source text and returns the result. | Short for evaluate. |
| `l_call` | `c.call(target, &args)` | `c.call(target, *args)` | Applies a function, named by `L_NAME("f")` or given as a function value with `L_FN(v)` on `L_HOST` or a watch, to values you already hold. | It calls; no argument is written out as text. |
| `l_send` | `c.send(name, &args)` | `c.send(name, *args)` | Sends an asynchronous message and returns once it is written. Nothing comes back. | It only sends. |
| `l_recv` | `c.recv(ms)` | `c.recv(ms=None)` | Receives one asynchronous message, waiting up to `ms`. On a watch it runs one pass of L's loop instead. | Short for receive, as with sockets. |
| `l_sock` | `c.sock()` | `c.sock()` or `c.fileno()` | Lends the descriptor so your own loop can wait for it to become readable. On a watch it is the watched descriptor. | It returns the socket. `fileno` is the name `select` looks for. |

#### Scalars and vectors

| C name | Rust name | Python name | What it does | Why the name |
| --- | --- | --- | --- | --- |
| `l_atom` | `ctx.atom(x)` | `ctx.atom(type, value)` | Makes a single value from one lane. | An atom is L's word for a value that is not a list or vector. |
| `l_unbox` | `v.unbox::<T>()` | `ctx.unbox(v, type)` | Copies an atom's lane into your storage. The type must match exactly. | The reverse of `atom`: the lane comes out of its box. |
| `l_array` | `ctx.array(&data, attr)` | `ctx.array(type, data, attr=l.NONE)` | Copies your typed array into a new vector, once, with an optional attribute. | It takes your array as it is. |
| `l_fill` | `ctx.fill::<T, _>(len, attr, f)` | `ctx.fill(type, len, attr, fn)` | Allocates zeroed lanes and lends them to your callback to write in place, then publishes the vector (`L_PARTED` rebuilds it). | Your callback fills the lanes. |
| `l_span` | `v.span::<T>()`, or `v.into_span::<T>()` for a lease | `ctx.span(v, type)`, or `owned=True` for a lease | Lends a vector's lanes in place for as long as the value lives, or, as a lease, takes over its storage. `L_COPY` when the lanes cannot be lent. | A span is a contiguous run of lanes someone else owns. A lease is a span you own until you release it. |
| `l_read` | `v.read(off, &mut dst)` | `ctx.read(v, off, type, len, out=None)` | Copies or decodes `len` lanes from `off` into your buffer. Works for every vector, stored ones and symbols included. With `L_ANY` it reads the items of a general list, without a handle for each; in Rust also `v.items()`. | It reads into your buffer, as a file read does. |
| `l_info` | `v.info()` | `ctx.info(v)` | Returns an `l_meta`: kind, type, attribute, flags and length (rows, for a table). Any thread. | Information about a value, without touching its data. |
| `l_item` | `ctx.item(r, i)` | `ctx.item(v, i)` | Returns element `i` of a vector or list as a new owned value. | An item is one element of a sequence. |

#### Containers

| C name | Rust name | Python name | What it does | Why the name |
| --- | --- | --- | --- | --- |
| `l_list` | `ctx.list(&items)` | `ctx.list(items)` | Makes a general list from value handles. | A list holds values of any type. |
| `l_dict` | `ctx.dict(keys, vals)` | `ctx.dict(keys, vals)` | Pairs two sequences of one length. Two tables make a keyed table. | Short for dictionary. |
| `l_table` | `ctx.table(&fields, keys)` | `ctx.table(fields, keys=0)` | Makes a table from named columns; the first `keys` columns form the key. | It makes a table. |
| `l_field` | `ctx.field(r, name)` | `ctx.field(v, name)` | Returns one column by its exact name, or `L_MISSING`. | A field is one named column, as in a record. |
| `l_parts` | `ctx.parts(r)` | `ctx.parts(v)` | Splits a composite into its two parts: keys and values, key and value tables, names and columns, or an enum's domain and codes. | Every composite has exactly two parts, so one call takes any of them apart. |
| `l_enums` | `ctx.enums(name, &codes, attr)` | `ctx.enums(name, codes, attr=l.NONE)` | Makes an enumerated vector of `int32` codes into the global symbol list `name`, as `` `name$ `` does. | Enumerated values, one code per lane, the domain named as L names it. |

#### Construction and parallel work

| C name | Rust name | Python name | What it does | Why the name |
| --- | --- | --- | --- | --- |
| `l_build` | `ctx.build::<T>(Build::Fixed(len), attr)` or `ctx.build::<T>(Build::Stream, attr)` | `ctx.build(l.Spec(type, attr, mode, len))` | Returns a writer for a new vector: fixed length (`L_FIXED`), written in grains from any thread, or a stream (`L_STREAM`), appended on the owner. | You build the vector piece by piece, and get the builder. |
| `l_write` | `w.write(off, &data)` or `w.nulls(off, len)` | `w.write(off, data)` or `w.nulls(off, len)` | Writes a block of lanes at an element offset, or appends it to a stream. A NULL data pointer writes nulls; `l_nulls` spells that. | It writes lanes into the vector being built. |
| `l_seal` | `w.seal()` | `w.seal()` | Publishes the finished vector as an immutable value. The writer is used up, success or failure, except on `L_THREAD` or `L_ARG` for a NULL writer. | Sealed, nothing more can be written. |
| `l_abort` | `w.abort()`, or drop the `Writer` | `w.abort()` | Discards the writer and everything written to it. | It abandons the build. |
| `l_pfor` | `ctx.pfor(len, grain, f)` | `ctx.pfor(len, grain, fn)` | Runs your callback over `[0, len)` in grain-sized ranges and returns when all are done, or with the first failure. On L's interpreter thread ranges run in parallel, in a client context too; elsewhere, and always with `libl`, one after another. | Parallel for: a `for` loop whose ranges can run at once. |

#### Standalone wire frames

| C name | Rust name | Python name | What it does | Why the name |
| --- | --- | --- | --- | --- |
| `l_dumps` | `ctx.dumps(r, wire)` | `ctx.dumps(v, wire=l.AUTO)` | Encodes a value as one standalone IPC frame, returned as a byte vector. | `dumps` and `loads` are the familiar pair for a value to bytes and back. |
| `l_loads` | `ctx.loads(bytes)` | `ctx.loads(data)` | Decodes a frame of either format, `L_CLASSIC` or `L_V4`, into a value. | See `dumps`. |

#### Plugin entry points

These are not among the 32. Your plugin defines them and L calls them.

| C name | Rust name | Python name | What it does | Why the name |
| --- | --- | --- | --- | --- |
| `L_ABI()` defines `l_abi` | `l::abi!()` | (none) | Reports the ABI the plugin was built against. An earlier one is refused at load with `ffi:abi-version`, a later one with `upgrade`. | The application binary interface it was compiled for. |
| `L_PLUGIN(name)` defines `l_plugin_<name>` | `l::plugin!(name, handler)` | (none: `l_plugin_fn` has no Python form) | Defines your function. L calls it with a context lent for the call and the arguments borrowed. | L binds `` `:./lib 2:(`name;n) `` by looking up `l_plugin_name`. |

The rest of `l.h` adds no export:

- `l_status_name` and `l_nulls` are inline functions.
- `L_ERR_ARG`, `L_STR`, `L_BYTES`, `L_SLICE`, `L_NAME`, `L_FN`, `L_ABI`,
  `L_PLUGIN`, `L_EXPORT`, `L_ALIGN`, `L_LINKAGE` and the `L_*_OPTS`
  initializers are macros.
- The rest are types and constants: `l_build_out`, the callback types
  `l_fill_fn`, `l_pfor_fn`, `l_release_fn`, `l_watch_fn` and `l_free_fn`,
  the modes `l_mode` and `l_build_mode`, the waits `L_WAIT_FOREVER` and
  `L_NO_WAIT`, and `L_ABI_VERSION`.

### Handle and value types

| Type | What it is | Why |
| --- | --- | --- |
| `l_ctx` | A context: values, their memory and one owner thread. From `l_start` to `l_stop`. | Every value has one owner, and the owner decides when it goes. |
| `l_conn` | A connection: where `eval`, `call`, `send` and `recv` go. From `l_open` to `l_close`. | Its lifetime is shorter than the values it returns. |
| `l_writer` | A vector being built. From `l_build` to `l_seal` or `l_abort`. | It writes the vector. |
| `l_val` | A 64-bit opaque token, meaningful only to the context that issued it. 0 is never valid; L's generic null is a valid, nonzero value. | Short for value. Opaque: you hand it back and never look inside. |
| `l_err` | An optional diagnostic: `len` plus up to `L_ERR_CAP` (256) bytes, not NUL-terminated. | The status says what happened; `l_err` says why. |
| `l_status` | The `int32_t` every call returns. `L_OK` is 0, so `if (status)` tests for failure. | A status, not an error: success is one of its values, and so are answers such as `L_COPY` and `L_AGAIN`. |
| `l_opts` | `l_start`'s options: `size`, `abi`, `mode`, `workers`, `flags`, `home`. | `size` and `abi` come first so the record can grow within ABI 5. |
| `l_conn_opts` | `l_open`'s options: `size`, `abi`, `endpoint`, `address`, `user`, `pass`, `connect_ms`, `io_ms`, `wire`, `port`, `flags` (`L_INTERRUPT`, and `L_KEEP_FD` for a watch), `reserved`, then for `L_WATCH` `watch`, `arg`, `release`, `fd` and `reserved2` (size 120). | The same growth rule. Each tail word must be 0, so no field can hide in padding. |
| `l_type` | A lane type. Numeric names carry their width (`L_I16` through `L_F64`); the others say what they hold (`L_BOOL`, `L_SYM`, `L_GUID`, the temporal types, `L_ENUM`, and `L_ANY` for the generic null). | You never guess a size. |
| `l_attr` | `L_NONE`, `L_SORTED`, `L_UNIQUE`, `L_PARTED`, `L_GROUPED`. | A claim about order, uniqueness or grouping that L can rely on. |
| `l_kind`, `l_meta` | A value's shape (`L_ATOM` through `L_OTHER`), and what `l_info` returns. | Named for what they hold. |
| `l_elem`, `l_cell` | One item of a general list, and its value or pointer: what `l_read` fills for `L_ANY`. | An element of a list, and the cell that holds it. |
| `l_bytes`, `l_slice` | Counted bytes, and a typed run of lanes: type, length, pointer. | L never relies on a terminating NUL. |
| `l_lease`, `l_spec`, `l_column`, `l_target` | An owned span and its release; what `l_build` makes; a name and a column for `l_table`; what `l_call` applies. | Named for what they hold. |
| `l_endpoint`, `l_wire` | Where a connection goes; the frame format (`L_AUTO`, `L_CLASSIC`, `L_V4`). | Named for what they hold. |

### The watch endpoint: `L_WATCH`

A watch is a kind of connection, not a set of new calls, so the SDK stays
at 32. It hands a descriptor you own to L's event loop, and L calls your
function when the descriptor is readable. [Feed
handlers](#feed-handlers-watching-a-file-descriptor) shows it at work. On
a watch each connection call has one meaning:

| Call | On a watch |
| --- | --- |
| `l_open` | Starts watching the descriptor. |
| `l_close` | Stops watching. |
| `l_sock` | Returns the watched descriptor. |
| `l_recv` | Pumps L's loop in an embedded process. |
| `l_eval`, `l_call` | Run in-process, as on `L_HOST`. |
| `l_send` | `L_UNSUPPORTED`. |

Inside the watch's own callback, `l_close` and `l_recv` on that watch,
and `l_stop` of its context, are `L_BUSY`: return `L_CLOSED` to end it
instead.

| C name | Rust name | Python name | What it is | Why the name |
| --- | --- | --- | --- | --- |
| `L_WATCH` | `Open::watch(fd, f)`, which gives a `Watch` | `l.WATCH` | The endpoint. | L watches the descriptor for you. |
| `L_WATCH_OPTS(fd, fn, arg, release)` | `WatchOpts::new(fd, f)` | `ctx.open(l.WATCH, fd=fd, watch=fn)` | Opens the watch. If that fails, the descriptor stays yours in C and Python; Rust closes it, except for one that L already reads. `watch`, `arg`, `release` and `fd` are appended to `l_conn_opts` with a zero tail word `reserved2` (size 120). | The initializer pattern of `L_TCP_OPTS` and the rest. |
| `l_watch_fn` | a closure returning `Result<Flow>` | `fn(ctx, host, fd)` | Your callback. Each call gets a fresh context and its `L_HOST` connection, both freed when it returns. | The function a watch calls. |
| `L_OK` or `L_AGAIN` keeps the watch; `L_CLOSED` ends it | `Flow::Keep`, `Flow::Close` | `None`, `l.OK` or `l.AGAIN` keeps it; `l.CLOSED` ends it | The callback's answer. Any other status prints its message as an L error and ends the watch. | Rust names the two choices as a flow. |
| `l_free_fn` | dropping the closure | releasing the function | Called once, after the last call, to free `arg`. | It frees your argument; `l_release_fn` releases a lease. |
| `L_KEEP_FD` | `WatchOpts::keep_fd(fd, f)` | `keep_fd=True` | Ending the watch leaves the descriptor open (and nonblocking). | L keeps its hands off your descriptor's lifetime. |
| `l_recv` on a watch | `w.recv(ms)`, which returns `bool` | `c.recv()`, or `c.pump(ms)` | The pump for an embedded process, which runs no loop of its own: one pass over every descriptor L reads, without timers. | A watch receives through L's loop. `pump` says what it does. |
| (none) | `w.detach()` | (none) | Gives up the handle without ending the watch, so a plugin's watch outlives the plugin call. | The watch is detached from your handle and now belongs to L. |

## Ownership and errors

There are two questions worth asking of every error path. Do I still
own the thing I passed in? Did I acquire anything on the way out? For
`fill` and `seal`, the answers deserve particular attention.

### Ownership rules

- `l_val` is an opaque 64-bit token. Zero is invalid. L's generic null is
  a valid, nonzero value.
- Inputs are borrowed for the call. Container constructors keep their
  own references to their inputs.
- Successful value outputs are owned, including both outputs of `parts`.
- A published value is immutable.
- `keep` acquires another owned handle. `drop` releases one.
- C's `l_drop(ctx, 0)` succeeds. Dropping a stale token or a borrowed
  plugin argument does nothing.
- Empty input arrays may use a null pointer.
- Rust's `Val::as_ref()` lends a `ValRef`. Dropping `Val` releases the
  owned handle.
- Python's `Val` keeps its context alive. Collection or `ctx.drop(v)`
  releases the handle, subject to outstanding views.
- Join readers and writers before releasing their inputs or stopping
  their context.
- Drop values that you no longer need. A number is never used twice for a
  handle. While 1,023 or more other values are live, a new one takes one of
  about 5.5e11 numbers, which a process shares; below that there are about
  9e15. When they are gone, the call returns `L_LIMIT`.

### Status codes

C returns an `int32_t` `l_status`. Rust returns `l::Result<T>` and
preserves the status and message bytes in `l::Error`. Python raises a
subclass of `l.Error`.

| C status | Rust status | Python exception | Meaning |
| --- | --- | --- | --- |
| `L_OK` (0) | `Status::OK` | None | Success. Outputs initialized and diagnostic length cleared. |
| `L_ARG` (1) | `Status::ARG` | `l.ArgError` | Invalid argument, handle, option or record. |
| `L_TYPE` (2) | `Status::TYPE` | `l.TypeMismatch` | Wrong type or kind. No implicit conversion. |
| `L_RANGE` (3) | `Status::RANGE` | `l.RangeError` | Index, length, code or range outside its bounds. |
| `L_MISSING` (4) | `Status::MISSING` | `l.Missing` | A requested name was absent. |
| `L_UNSUPPORTED` (5) | `Status::UNSUPPORTED` | `l.Unsupported` | Unavailable ABI, provider, endpoint, platform or operation, or an IPC reply that is or holds a function. |
| `L_COPY` (6) | `Status::COPY` | `l.CopyRequired` | Storage cannot be lent or transferred. The value remains live. |
| `L_AGAIN` (7) | `Status::AGAIN` | `l.Again` | No complete message on a poll, or an interrupted receive. |
| `L_TIMEOUT` (8) | `Status::TIMEOUT` | `l.Timeout` | A deadline expired. See [Waits](#waits-and-signals) for connection lifetime. |
| `L_CLOSED` (9) | `Status::CLOSED` | `l.Closed` | Closed connection, terminal embedded shutdown, or a context or connection from before a [fork](#fork). |
| `L_THREAD` (10) | `Status::THREAD` | `l.WrongThread` | The call requires the owner or interpreter thread. Nothing was done. |
| `L_BUSY` (11) | `Status::BUSY` | `l.Busy` | Already active: a second embedded start, a stop inside a call, a descriptor L already reads, a close or receive inside its own watch. Nothing was done. |
| `L_IO` (12) | `Status::IO` | `l.IOFailure` | I/O failure, or a damaged IPC reply. |
| `L_REMOTE` (13) | `Status::REMOTE` | `l.RemoteError` | Remote error, refused login or rejected Unix-socket owner. |
| `L_ENGINE` (14) | `Status::ENGINE` | `l.EngineError` | In-process interpreter error. |
| `L_LIMIT` (15) | `Status::LIMIT` | `l.LimitError` | Size, allocation or resource limit, including an in-process `'limit`. |
| `L_CALLBACK` (16) | `Status::CALLBACK` | `l.CallbackError` | Callback failed without its own SDK status. |
| `L_OVERLAP` (17) | `Status::OVERLAP` | `l.Overlap` | Fixed writer range already claimed. No data committed by this write. |
| `L_INCOMPLETE` (18) | `Status::INCOMPLETE` | `l.Incomplete` | Fixed writer sealed with unwritten grains. Writer consumed. |

Some native allocator failures can terminate the process. Do not rely
on receiving `L_LIMIT` for every out-of-memory condition. In Python, memory
that the system refuses to the package itself raises `MemoryError`, which is
no `l.Error`. When L itself gets no memory, it can print `wsfull` and end the
process.

### Diagnostics

| C facility | Contract |
| --- | --- |
| `l_err` | Optional diagnostic. Pass `NULL` to omit it. |
| `err.len` | Number of valid bytes, at most `L_ERR_CAP` (256). Zero on success. |
| `err.message` | May contain NUL and non-UTF-8 bytes. No terminating NUL is promised. |
| `l_status_name(s)` | Status name, or `L_UNKNOWN` for an unknown code. |
| `L_ERR_ARG(err)` | Arguments for `%.*s`. An embedded NUL ends the displayed text. Use `fwrite` to preserve every byte. |

`l_stop`, `l_close`, `l_drop` and `l_abort` return a status without an
`l_err` argument.

A failure leaves ordinary outputs untouched. There are four exceptions.

| Call | State after failure |
| --- | --- |
| `read` | Scratch may have been written. Symbol records written are complete and valid. |
| `fill` | In C, a failure after the callback returns an owned vector without its attribute. A failure before the callback leaves the output untouched. |
| `seal` | Consumes and clears a valid writer even on failure, except for `L_THREAD`. A missing writer returns `L_ARG` without consuming anything. |
| `recv` | On a watch of an embedded context, `L_TIMEOUT` and `L_AGAIN` set `*out` to 0. |

Rust's typed `fill` drops the failed vector and returns `Error`.
Python raises and releases it, subject to outstanding callback buffers.

### Handle an error and shut down

These examples deliberately ask for a float from an integer atom. They
also release the original handle before reading through the second one.

**C**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                          // the C SDK: types, calls and statuses
#include <stdio.h>                                      // fprintf, for the diagnostics

int run(void)                                           // 0 when the expected L_TYPE comes back
{                                                                               // Exercise a type error on an owned value
    l_ctx *ctx;                                         // the context: owns every value
    l_opts opts = L_CLIENT_OPTS;                        // a client: no interpreter in this process
    l_val v, copy;                                      // two owned handles to one atom
    int64_t x = 42;                                     // the atom's payload
    double wrong;                                       // the wrong type to unbox into
    l_err e;                                            // message bytes and length, on failure
    l_status s = l_start(&opts, &ctx, &e);              // start; this thread becomes the owner
    if (s) {                                            // start failed: e says why
        fprintf(stderr, "%s: %.*s\n", l_status_name(s), L_ERR_ARG(e));  // the status's name, then the message bytes
        return s;                                       // no context to stop
    }                                                                           // Continue only after successful startup
    s = l_atom(ctx, L_I64, &x, &v, &e);                 // a long atom; v is ours
    if (!s) s = l_keep(ctx, v, &copy, &e);              // a second owned handle to the same value
    if (!s) s = l_drop(ctx, v);                         // release the first; copy keeps the value
    if (!s) s = l_unbox(ctx, copy, L_F64, &wrong, &e);  // a long is not a float: L_TYPE, no conversion
    if (s) {                                            // any failure: report it
        fprintf(stderr, "%s: ", l_status_name(s));      // the status's name, such as L_TYPE
        fwrite(e.message, 1, e.len, stderr);            // the message: e.len bytes, no NUL
        fputc('\n', stderr);                            // end the line
    }                                                                           // Finish reporting the expected error
    return l_stop(ctx) || s != L_TYPE;                  // stop frees copy; success means L_TYPE
}                                                                               // Finish the status and ownership check
```

**Rust**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                        // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;    // a client context, owned by this thread
    let v = ctx.atom(42i64)?;                      // a long atom, owned
    let copy = ctx.keep(v.as_ref())?;              // a second owned handle to the same value
    drop(v);                                       // release the first; copy keeps the value
    match copy.unbox::<f64>() {                    // a long is not a float
        Err(e) if e.status == l::Status::TYPE => eprintln!("{e}"),  // expected: prints the status, then the message
        Err(e) => return Err(e),                   // any other status is a real failure
        Ok(_) => panic!("unexpected conversion"),  // unbox never converts
    }                                                                           // Accept only the expected type error
    drop(copy);                                    // release the last handle
    ctx.stop();                                    // stop now; dropping ctx would do the same
    Ok(())                                         // every call succeeded
}                                                                               // Complete the handle lifetime check
```

**Python**

```python
import l                                               # the L SDK

with l.start() as ctx:                                 # a client context, stopped at the block's end
    v = ctx.atom(l.I64, 42)                            # a long atom, an l.Val
    copy = ctx.keep(v)                                 # a second handle to the same value
    ctx.drop(v)                                        # release the first now, not at collection
    try:                                               # unbox never converts
        ctx.unbox(copy, l.F64)                         # a long is not a float: l.TypeMismatch
    except l.TypeMismatch as e:                        # L_TYPE's exception class
        print(e.status, e.message_bytes)               # the status code and the raw message bytes
    else:                                              # no exception was raised
        raise AssertionError("unexpected conversion")  # that would be a silent conversion
```

### Clean shutdown

For a long-running application, release resources as soon as you finish
with them.

1. Stop submitting work and join outstanding readers and writers.
2. Finish borrowed accesses. Release views you no longer need.
3. Seal or abort writers. Drop owned values.
4. Close connections on their owner thread.
5. Stop the context on its owner thread.
6. Release transferred leases after their last reader finishes. Keep
   the provider loaded until then.

C can combine steps 3–5 in `l_stop`. A successfully stopped context and
a successfully closed connection are invalid, like freed memory. A
second `l_stop` or `l_close`, or `l_close` after `l_stop`, is undefined in C.
Rust doesn't compile one. In Python a second `stop` or `close` does nothing.

A wrong-thread release returns `L_THREAD` and changes nothing. A stop inside
a call of the same context (`l_eval`, `l_call`, `l_fill`, `l_pfor`, `l_close`)
returns `L_BUSY`: let the call return, then stop. A failed stop leaves the
context intact.

Stop a context before its thread ends: no other thread can. A thread keeps up
to 32 symbol columns that it has read, even after `l_drop`, until its last
context stops. If it ends without `l_stop`, that memory stays with the process.

Rust also releases contexts, connections, values, leases and unsealed
writers on drop. In Python, use `with` for contexts and connections.
Garbage collection does not stop an embedded interpreter.

### Using IPC from multiple threads

A connection has one ordered reply queue. A lock around the connection
does not change its owner.

- Start a client context and open a connection in each worker.
- Keep queries, sends, receives and connection close on that worker.
- After a fork, start with fresh contexts and connections: see [Fork](#fork).
- Safe Rust keeps `Ctx` and `Conn` on the owner thread.
- Python queues values, connections and writers collected off-thread
  for release by the owner. The next owner call drains the queue.

| Operation | Permitted thread |
| --- | --- |
| `start` | Any. The caller becomes the owner. |
| `info`, `unbox`, borrowed `span`, `read` | Any, while the value lives. |
| Fixed writer `write` and null runs | Any, on disjoint ranges. |
| Lease reads and release | Any, while the lease lives. |
| Host `eval` and `call` | Context owner on the interpreter thread, but not while `peach`, L's parallel each, runs on several threads. |
| Other context, connection and writer operations | Context owner. |

Python also refuses `stop()` with `l.Busy` while a call of that context is
active, also from a destructor or a signal handler. Code that converts an
argument may run before the call begins, as an iterator given to `ctx.list`
does: a `stop()` there works, and the call raises `l.Closed`. A thread
that never returns from its call can retain the context until exit.

The same holds one level down. While a call on a connection or writer
runs (`eval` in its wait, `write` converting its data), that object's
`close()`, `seal()` or `abort()` raises `l.Busy` on the owner thread, from
a converter, signal handler or collector inside the call, and
`l.WrongThread` on any other thread. Nothing is closed or consumed.

### Fork

What a child process of `fork` can do depends on whether L runs in the parent.

- **With the client library** a process may fork at any moment, also while
  other threads are in L. The child starts its own context and opens its own
  connection.
- **A connection opened before the fork** answers `L_CLOSED` in the child, over
  TCP, a Unix socket and shared memory. Close it there: that closes the
  child's copy only, and the parent goes on. While the child keeps its copy
  open, the server doesn't see the parent's close.
- **An embedded L doesn't cross a fork**, because its threads aren't in the
  child. A call there that asks for work answers `L_CLOSED`, and so does a new
  embedded start. A client context works there. A child can start an embedded L
  if the parent never had one.
- **Giving back is always allowed.** `l_close`, `l_stop`, `l_drop` and
  `l_abort` of the parent's embedded L do nothing in the child and answer
  `L_OK`. A connection that the parent's embedded L had opened stays open until
  the child has ended or run another program too.
- **Values made before the fork** can be read in the child, on one thread, with
  `l_info`, `l_unbox`, `l_read` and an `l_span` that borrows.
- **A fixed writer** that another thread was filling at the fork can't be
  sealed in the child: `L_INCOMPLETE`. Build a new one there.
- **Your own fork handlers** (`pthread_atfork`) that call L must be registered
  after the library is loaded. Registered before, such a call can wait for ever.
- **Python's `multiprocessing`** with an embedded L needs
  `multiprocessing.get_context("spawn")`, and the worker starts L. With
  `mode=l.CLIENT` the `"fork"` method works too: each worker makes its own
  `l.start()` and `open()`.

The example at [`l_open`](#l_open) forks a client.

### Locale

L reads and writes numbers with a decimal point, whatever locale your program
sets, before or after `l_start`. Your program's own locale stays as it is.

Don't call `setlocale` in one thread while L writes numbers in another: a
number written at that moment can still get a decimal comma. Set the locale
before L works, or use `uselocale` for one thread.

### Floating-point mode

L runs in a mode of its own: it rounds to nearest, traps nothing and flushes
subnormal numbers to zero, on the calling thread and on L's workers. The
caller's rounding mode has no part in an answer, nor in text: `string`, a cast
from text, JSON and CSV give the same bytes in every mode.

- An SDK call that enters L floating-point arithmetic restores the
  caller's mode and exception flags on return, including error returns and
  `l_start`. So `fetestexcept` can't show an overflow inside L.
- Only the outermost nested call switches modes.
- `fill` and `pfor` callbacks run in the caller's original mode on every
  participating thread. A mode that a callback sets ends with the call.
- A callback must return. If it leaves by `longjmp` or a C++ exception, the
  context stays busy: `l_stop` answers `L_BUSY` from then on.
- A plugin runs in L's mode. If it changes the mode, it must set the old one
  again before it returns: L doesn't.
- A watch callback runs in the mode of whoever drove it (see
  [Feed handlers](#feed-handlers-watching-a-file-descriptor)).
- An lPy binding called from L runs with gradual underflow.

| Calls | Mode handling |
| --- | --- |
| `keep`, `drop`, `info`, `unbox`, `span` | No switch. |
| `item`, `read` | Switch for a stored (compressed) float vector if the caller doesn't round to nearest. If the caller unmasks the inexact exception, they can raise it: mask it around the call. |
| `atom`, `open`, `close`, `stop`, `sock`, `list`, `table`, `enums`, `build`, `write`, `abort` | No switch. |
| `dict`, `parts`, `field` | Switch for tables, which L may have to read from disk. |

## Values

A table is quite a convenient way to pass a hundred million rows to
another piece of code. It would be a shame to turn it into a hundred
million objects on the way there.

### Inspect a value

`l_info` returns an `l_meta`. Rust provides `v.info()` and Python
provides `ctx.info(v)`.

| Field | Meaning |
| --- | --- |
| `kind` | `L_ATOM`, `L_VECTOR`, `L_LIST`, `L_DICT`, `L_TABLE`, `L_KEYED` or `L_OTHER` |
| `type` | Element type. The generic null `::` is an `L_ATOM` of type `L_ANY`. A function is `L_OTHER`. |
| `len` | Element count, dictionary key count or table row count. An atom has length one. |
| `attr` | Vector attribute |
| `flags` | Known facts about the value |
| `reserved` | Zero |

The C record is 32 bytes, aligned to 16 bytes, with no padding. Bindings
that declare the record themselves must preserve that alignment.

A partitioned or splayed table's row count is read when the value is
published. If counting fails, the publishing call returns the error and
leaves its output untouched.

| Flag | When set |
| --- | --- |
| `L_STORED` | The vector is stored in compressed form. `span` returns `L_COPY`. |
| `L_NO_NULLS` | A signed integer or floating-point vector is known to contain no nulls, including an empty vector of these types. Rust exposes `Meta::no_nulls()`. |

A clear flag makes no claim.

### Element types

Lengths and offsets count elements. `l_bytes` counts bytes. `l_slice`
contains a type, an element count and a pointer.

| C type | Representation | Rust type | Python buffer format |
| --- | --- | --- | --- |
| `L_BOOL` | One byte, 0 or 1 | `Bool` | `?` |
| `L_GUID` | 16 bytes | `Guid` | `16B` |
| `L_BYTE` | Unsigned byte | `u8` | `B` |
| `L_I16` | Signed 16-bit integer | `i16` | `h` |
| `L_I32` | Signed 32-bit integer | `i32` | `i` |
| `L_I64` | Signed 64-bit integer | `i64` | `q` |
| `L_F32` | 32-bit float | `f32` | `f` |
| `L_F64` | 64-bit float | `f64` | `d` |
| `L_CHAR` | Character byte | `Char` | `c` |
| `L_SYM` | Counted `l_bytes` name | `Sym` | Use `read` |
| `L_TIMESTAMP` | 64-bit nanoseconds since 2000-01-01 | `Timestamp` | `q` |
| `L_MONTH` | 32-bit months since 2000-01 | `Month` | `i` |
| `L_DATE` | 32-bit days since 2000-01-01 | `Date` | `i` |
| `L_DATETIME` | 64-bit fractional days since 2000-01-01 | `Datetime` | `d` |
| `L_TIMESPAN` | 64-bit nanoseconds | `Timespan` | `q` |
| `L_MINUTE` | 32-bit minutes from midnight | `Minute` | `i` |
| `L_SECOND` | 32-bit seconds from midnight | `Second` | `i` |
| `L_TIME` | 32-bit milliseconds from midnight | `Time` | `i` |
| `L_ENUM` | 32-bit signed codes | `EnumCode`, read-only | `i` |

- `atom`, `array` and `build` accept the ordinary element types through
  `L_TIME`. Use `enums` for enumerated vectors.
- Native typed nulls retain their element representation.
- `unbox`, `span` and `read` require the exact type.
- Symbol names and L source reject embedded NUL. Character data can
  contain NUL.
- C symbol inputs and outputs use `l_bytes`. Returned names borrow the
  source value's lifetime and need not be NUL-terminated.
- `L_STR("size")` counts a literal. `L_BYTES(p, n)` counts runtime
  bytes. `L_SLICE(L_I64, p, n)` describes `n` integers.
- An invalid boolean input returns `L_ARG`.
- A vector whose element count times the native element width exceeds
  L's memory-based size limit returns `L_LIMIT`.

| Attribute | Meaning |
| --- | --- |
| `L_NONE` | No claim |
| `L_SORTED` | Sorted, `` `s# `` |
| `L_UNIQUE` | Unique, `` `u# `` |
| `L_PARTED` | Equal values occur in contiguous groups, `` `p# `` |
| `L_GROUPED` | Grouped, `` `g# `` |

### Build a vector, dictionary and table

Make two vectors, pair them in a dictionary and use them as columns.
Read the first size back by name.

**C**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                         // the C SDK: types, calls and statuses

int run(void)                                          // 0 when the table reads back
{                                                                               // Build and inspect a two-column table
    l_opts opts = L_CLIENT_OPTS;                       // a client: no interpreter in this process
    l_ctx *ctx;                                        // the context: owns every value
    l_err e;                                           // the message, when a call fails
    l_val ids, sizes, dict, table, col, first;         // each an owned handle once made
    l_meta m;                                          // type, attribute and length of a value
    int64_t id[] = {1, 2}, size[] = {10, 32}, n;       // C arrays to copy into L
    l_status s = l_start(&opts, &ctx, &e);             // start; this thread becomes the owner
    if (s) return s;                                   // start failed: nothing to stop
    s = l_array(ctx, L_SLICE(L_I64, id, 2), L_NONE, &ids, &e);  // copy 2 longs into a vector, no attribute
    if (!s) s = l_array(ctx, L_SLICE(L_I64, size, 2), L_NONE, &sizes, &e);  // the same for the sizes
    if (!s) s = l_dict(ctx, ids, sizes, &dict, &e);    // ids!sizes; dict takes its own references
    if (!s) {                                          // a scope for the column list
        l_column fields[] = {{L_STR("id"), ids}, {L_STR("size"), sizes}};  // name and vector per column, both borrowed
        s = l_table(ctx, fields, 2, 0, &table, &e);    // a plain table: 2 columns, 0 key columns
    }                                                                           // The temporary column descriptors can now expire
    if (!s) s = l_info(ctx, table, &m, &e);            // m.len is the row count
    if (!s) s = l_field(ctx, table, L_STR("size"), &col, &e);  // the size column, an owned handle
    if (!s) s = l_item(ctx, col, 0, &first, &e);       // element 0, as an owned atom
    if (!s) s = l_unbox(ctx, first, L_I64, &n, &e);    // copy it out: 10
    return l_stop(ctx) || s || m.len != 2 || n != 10;  // stop drops every handle made above
}                                                                               // Finish the row count and first-cell checks
```

**Rust**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                               // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;           // a client context, owned by this thread
    let ids = ctx.array(&[1i64, 2], l::Attr::None)?;      // copy two i64 into an L vector
    let sizes = ctx.array(&[10i64, 32], l::Attr::None)?;  // the same for the sizes
    let dict = ctx.dict(ids.as_ref(), sizes.as_ref())?;   // ids!sizes, lending both
    let (keys, vals) = ctx.parts(dict.as_ref())?;         // a dictionary's keys and values, both owned
    let t = ctx.table(&[(b"id", keys.as_ref()), (b"size", vals.as_ref())], 0)?;  // a plain table: (name, column) pairs, 0 keys
    assert_eq!(t.info()?.len, 2);                         // info: len is the row count
    let col = ctx.field(t.as_ref(), "size")?;             // a column by name, owned
    assert_eq!(ctx.item(col.as_ref(), 0)?.unbox::<i64>()?, 10);  // element 0 as an atom, copied out
    Ok(())                                                // every call succeeded
}                                                                               // Release the table and its component handles
```

**Python**

```python
import l                                             # the L SDK

with l.start() as ctx:                               # a client context, stopped at the block's end
    ids = ctx.array(l.I64, [1, 2])                   # a long vector from a Python list
    sizes = ctx.array(l.I64, [10, 32])               # another, for the sizes
    d = ctx.dict(ids, sizes)                         # ids!sizes
    keys, vals = ctx.parts(d)                        # the dictionary's keys and values back
    t = ctx.table({"id": keys, "size": vals})        # a plain table from name: column pairs
    assert ctx.info(t).len == 2                      # len is the row count
    col = ctx.field(t, "size")                       # a column by name
    assert ctx.unbox(ctx.item(col, 0), l.I64) == 10  # element 0, copied out
```

### Container rules

| Operation | Inputs and limits |
| --- | --- |
| `list` | Borrowed value handles. Items may have different types. |
| `dict` | Two sequences, or two unparted tables (in memory or splayed). A sequence with a table, or a partitioned table on either side, returns `L_TYPE`. Unequal lengths return `L_RANGE`. |
| `table` | At least one named column. Each column is a vector or list. Names must be nonempty. A repeated name takes a number: `a`, `a1`, `a2`. |
| `table` key count | `0 <= keys < number of columns`. The first `keys` columns form the key table. Zero makes a plain table. |
| Invalid table columns | A table-valued field returns `L_ARG` with `type`. Unequal lengths return `L_ARG` with `length`. Other non-sequences return `L_TYPE`. |
| `field` | Exact byte-name match. Returns the first matching column, searching keys first in a keyed table. Missing names return `L_MISSING`. On a splayed table it reads only the named column; if that column's file cannot be read, `L_ENGINE`. |
| `item` | Zero-based vector or list index. An index at or beyond the length returns `L_RANGE`. |

`parts` returns two independently owned values.

| Input | First output | Second output |
| --- | --- | --- |
| Dictionary | Keys | Values |
| Plain table | Column names | List of columns |
| Keyed table | Key table | Value table |
| Enum vector | Symbol domain | `L_I32` codes |
| Symbol column with the flag `L_STORED`, in an embedded or plugin context | Its names, in order, each once | An `L_I32` code for each row |

A stored symbol column can also be held in a way that has no codes. Then
`parts` returns `L_TYPE`, as it always does in a client context: use `read`.

### Encode and decode a value

A standalone frame is useful when the program that makes the value
and the program that sends it are different programs.

`dumps` returns an owned byte vector. `loads` borrows the input bytes for
the call and returns an owned value. Both operate on data values.
`loads` checks the complete frame and rejects executable wire values.

`L_AUTO` selects classic IPC for a standalone dump. On a connection it
negotiates with the peer. `loads` accepts both formats.

**C**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                           // the C SDK: types, calls and statuses

int run(void)                                            // 0 when the round trip works
{                                                                               // Serialize a list and read its frame back
    l_opts opts = L_CLIENT_OPTS;                         // a client: no interpreter in this process
    l_ctx *ctx;                                          // the context: owns every value
    l_err e;                                             // the message, when a call fails
    l_val atom, list, frame, restored;                   // each an owned handle once made
    int64_t x = 42;                                      // the atom's payload
    l_slice bytes;                                       // the frame's bytes, borrowed
    l_status s = l_start(&opts, &ctx, &e);               // start; this thread becomes the owner
    if (s) return s;                                     // start failed: nothing to stop
    s = l_atom(ctx, L_I64, &x, &atom, &e);               // a long atom; atom is ours
    if (!s) s = l_list(ctx, &atom, 1, &list, &e);        // a general list of one item
    if (!s) s = l_dumps(ctx, list, L_AUTO, &frame, &e);  // one standalone frame (classic), a byte vector
    if (!s) s = l_span(ctx, frame, L_BYTE, &bytes, NULL, &e);  // borrow its bytes; NULL: no transfer
    if (!s) s = l_loads(ctx, L_BYTES(bytes.data, bytes.len), &restored, &e);  // parse them back; bytes borrowed for the call
    return l_stop(ctx) || s;                             // stop frees every value
}                                                                               // Finish the frame round trip
```

**Rust**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                                // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;            // a client context, owned by this thread
    let v = ctx.atom(42i64)?;                              // a long atom, owned
    let list = ctx.list(&[v.as_ref()])?;                   // a general list of one item
    let frame = ctx.dumps(list.as_ref(), l::Wire::Auto)?;  // one standalone IPC frame, a byte vector
    let restored = ctx.loads(frame.span::<u8>()?)?;        // borrow the frame's bytes and parse them back
    assert_eq!(ctx.item(restored.as_ref(), 0)?.unbox::<i64>()?, 42);  // item 0 is the long again
    Ok(())                                                 // every call succeeded
}                                                                               // Drop the restored value and frame
```

**Python**

```python
import l                                                  # the L SDK

with l.start() as ctx:                                    # a client context, stopped at the block's end
    v = ctx.atom(l.I64, 42)                               # a long atom, an l.Val
    frame = ctx.dumps(ctx.list([v]))                      # a one-item list as one IPC frame (bytes)
    restored = ctx.loads(ctx.span(frame, l.BYTE))         # borrow its bytes as a memoryview, parse them
    assert ctx.unbox(ctx.item(restored, 0), l.I64) == 42  # item 0 is 42 again
```

## Zero-copy reads and fills

If the bytes are already where you need them, leave them there. If you
are about to generate them, give the generator their final address.
Those are the two useful opportunities to avoid a copy.

| Operation | Storage | Lifetime |
| --- | --- | --- |
| `array` | Copies caller data into L | Owned value |
| `fill` | Allocates zeroed storage and lends it for writing | Callback only |
| Borrowed `span` | Lends existing contiguous storage | Source value |
| Owned `span` | Transfers eligible storage | Lease |
| `read` | Copies or decodes into separate storage | Caller controls the copy |

### Fill a vector and borrow its elements

Write `0 1 2` directly into a new vector. Read the last element through
a span, with a copying fallback for a representation that cannot be lent.

**C**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                              // the C SDK: types, calls and statuses

static l_status fill(void *data, size_t len, void *user, l_err *err)  // l_fill's callback; lanes lent for this call
{                                                                               // Populate the supplied output lanes
    (void)user;                                             // the user pointer given to l_fill: unused
    (void)err;                                              // set only when returning a failure
    int64_t *p = data;                                      // zeroed, aligned, exclusive lanes
    for (size_t i = 0; i < len; ++i) p[i] = (int64_t)i;     // write each lane in place
    return L_OK;                                            // L_OK keeps the lanes; any other status fails
}                                                                               // Return the initialized lanes to L

int run(void)                                               // 0 on success, nonzero on any failure
{                                                                               // Build a vector using the fill callback
    l_opts opts = L_CLIENT_OPTS;                            // a client: no interpreter in this process
    l_ctx *ctx;                                             // the context: owns every value
    l_val v = 0;                                            // 0: l_drop is a no-op if fill never ran
    l_slice view;                                           // the borrowed lanes
    l_err e;                                                // the message, when a call fails
    int64_t last;                                           // lane 2, by span or by read
    l_status s = l_start(&opts, &ctx, &e);                  // start; this thread becomes the owner
    if (s) return s;                                        // start failed: nothing to stop
    s = l_fill(ctx, L_I64, 3, L_NONE, fill, NULL, &v, &e);  // 3 longs made in place by fill; v is ours
    if (!s) {                                               // v exists: read it back
        s = l_span(ctx, v, L_I64, &view, NULL, &e);         // borrow the lanes, zero copy, while v lives
        if (!s) last = ((const int64_t *)view.data)[2];     // lane 2, straight from L's memory
        else if (s == L_COPY) s = l_read(ctx, v, 2, L_I64, 1, &last, &e);  // cannot lend: copy lane 2 out instead
    }                                                                           // Finish reading before dropping the value
    l_status released = l_drop(ctx, v);                     // release v (a failed fill may leave one)
    return l_stop(ctx) || released || s || last != 2;       // stop frees the rest; nonzero on failure
}                                                                               // Complete the fill and read check
```

**Rust**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                               // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;           // a client context, owned by this thread
    let v = ctx.fill::<i64, _>(3, l::Attr::None, |dst| {  // 3 i64 made in place; dst is zeroed &mut [i64]
        dst.copy_from_slice(&[0, 1, 2]);                  // write the lanes
        Ok(())                                            // an Err here fails fill with its status
    })?;                                                  // v is an owned Val
    let last = match v.span::<i64>() {                    // borrow the lanes as &[i64]
        Ok(xs) => xs[2],                                  // zero copy
        Err(e) if e.status == l::Status::COPY => {        // storage cannot be lent
            let mut x = [0i64];                           // room for one lane
            v.read(2, &mut x)?;                           // copy lane 2 out
            x[0]                                          // the lane
        }                                                                       // Finish the single-element copy fallback
        Err(e) => return Err(e),                          // any other status is a real failure
    };                                                                          // Keep the last lane from either read path
    assert_eq!(last, 2);                                  // the lane fill wrote
    Ok(())                                                // every call succeeded
}                                                                               // Release the filled vector after verification
```

**Python**

```python
import l                                  # the L SDK

def fill(dst):                            # l_fill's callback: dst is zeroed, writable
    for i in range(len(dst)):             # one pass per lane
        dst[i] = i                        # written in place, no copy

with l.start() as ctx:                    # a client context, stopped at the block's end
    v = ctx.fill(l.I64, 3, l.NONE, fill)  # 3 longs made by the callback
    try:                                  # span raises l.CopyRequired if it cannot lend
        with ctx.span(v, l.I64) as xs:    # borrow the lanes: a read-only memoryview
            last = xs[2]                  # zero copy; the view ends with the block
    except l.CopyRequired:                # L_COPY: the storage cannot be lent
        last = memoryview(ctx.read(v, 2, l.I64, 1)).cast("q")[0]  # read copies one lane out; cast to int64
    assert last == 2                      # the lane fill wrote
```

### Fill rules

- `fill` calls the callback once, synchronously, on the calling thread.
- Storage is aligned, exclusive and zeroed. Symbols are unsupported.
- Owner operations may run inside the callback. `stop` returns `L_BUSY`,
  and `recv` on a watch `L_UNSUPPORTED`.
- The writable pointer or view expires on callback return.
- Sorted, unique and grouped attributes apply to the written elements.
  `L_PARTED` can rebuild the vector.
- Invalid boolean elements fail the fill. C receives the elements
  normalized to 0 or 1.
- On a post-callback failure, C owns the unattributed output. Initialize
  its token to zero and drop it on either path.
- Python releases the callback's memoryview. A derived buffer that
  survives the callback fails the fill with `l.CallbackError`, regardless
  of the requested attribute. That buffer keeps the written storage
  alive until released.
- Inside a watch callback the view is Python's own memory, and L copies it
  when `fn` returns.

### Borrow or copy

A borrowed span is read-only. Keep its value alive and finish reading
before releasing that value. A zero-length C span may have a null data
pointer.

- Stored vectors and symbol vectors require `read`.
- `span` can also return `L_COPY` for unsuitable alignment or boolean
  storage that cannot be lent.
- `read` takes a zero-based offset and an element count. A window past
  the end returns `L_RANGE`. The C destination may be null for count zero.
- A stored representation without a window decoder can require internal
  materialization even for a small read.
- `read` with `L_ANY` gives the items of a general list. Each record borrows
  the list, so one handle keeps them all: see [`l_read`](#l_read).
- Symbol reads produce `l_bytes` records borrowing immutable names.
- Enum vector reads expose signed 32-bit codes.
- A contiguous IPC result can be borrowed after decoding. An eligible
  raw vector can occupy the received frame's own storage.

A successful borrowed `span` tells you that this access made no copy.
It says nothing about copies made to deliver or decode the value.

### Transfer vector storage

A consumer may need to retain a column after its producer has shut
down. A lease makes that lifetime explicit.

Request an owned span on the context owner thread, after finishing every
borrowed access.

| Language | Request | Access | Release |
| --- | --- | --- | --- |
| C API | `l_span(ctx, v, L_I64, NULL, &lease, &err)` | `lease->span` | `lease->release(lease)` |
| Rust API | `v.into_span::<i64>()` | `lease.as_slice()` | Drop `OwnedSpan` |
| Python API | `ctx.span(v, l.I64, owned=True)` | `memoryview(lease)` or `np.asarray(lease)` | `lease.release()` or collection |

For C, declare `const l_lease *lease`. A non-null `out` also receives a
view of the lease's span.

All of the following must hold.

- The caller owns an exclusive, raw vector of at least 1 MiB.
- Its storage is detachable, such as its own mapping, eligible shared
  receive storage or a column of a mapped reply.
- It has no attribute other than an optional sorted attribute.
- It is neither an enum nor a symbol vector.
- Boolean elements contain only 0 or 1.
- The call runs through `libl` or `libembedl`. A plugin inside the
  standalone L host cannot transfer storage.

The storage decides eligibility. An engine-held alias can prevent a
transfer until the alias is released.

| Storage | Mapping threshold for a socket result |
| --- | --- |
| Client off the interpreter thread | 1 MiB |
| Interpreter thread on Linux | 2 MiB allocation tier |
| Interpreter thread on macOS | 64 MiB allocation tier |

A socket result must first reach native vector storage. A smaller
ordinary socket allocation on the interpreter thread cannot be detached
merely because its payload exceeds 1 MiB.

On success, the original token is retired. The immutable storage survives
connection and context close. On failure, C retains the original token and
both outputs remain untouched. Rust returns `(Val, Error)`. On `L_COPY`,
borrow or read the original value.

- C must call `release` exactly once, from any thread, after the last
  reader finishes.
- Rust's `OwnedSpan::into_raw()` transfers that responsibility to the
  caller.
- Python defers freeing a released lease while exported views remain.

For a flat raw table, obtain the columns with `field` or `parts`. Release
the table and any intermediate list before asking for owned spans.

Each transferred column has its own lifetime. An idle shared receive
frame can remain resident while a column lease is live. A later large
shared receive can reclaim released column pages. Releasing the last
lease retires the frame.

A lease can be released on another thread after its context has
stopped.

## Enums and named domains

A code of `2` is extraordinarily compact. It is also completely useless
without the name of the list in which you intend to look it up.

Define a global symbol list before calling `enums`. The name may be in
the root namespace, such as `venue`, or qualified, such as `.feed.venue`.

Each enum over that name shares the interpreter's domain and enum type.
It reads the domain's current value. There is no separate domain handle
to free.

**C**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                                // the C SDK: types, calls and statuses

int run(void)                                                 // 0 when the enum reads back
{                                                                               // Construct an enum with a live domain
    l_opts opts = L_EMBED_OPTS;                               // enums need an interpreter: embedded
    l_conn_opts host = L_HOST_OPTS;                           // its in-process connection
    l_ctx *ctx;                                               // the context: owns every value
    l_conn *c;                                                // where queries go
    l_err e;                                                  // the message, when a call fails
    l_val result, v, domain, codes;                           // eval's answer, the enum, its two parts
    int32_t order[] = {2, 0, 1}, first;                       // zero-based codes into venue
    l_status s = l_start(&opts, &ctx, &e);                    // start; this thread becomes the owner
    if (s) return s;                                          // start failed: nothing to stop
    s = l_open(ctx, &host, &c, &e);                           // in-process: no socket, no wire format
    if (!s) s = l_eval(c, L_STR("venue:`u#`x`y`z;1b"), &result, &e);  // define the domain, stamped u#
    if (!s) s = l_enums(ctx, L_STR("venue"), order, 3, L_UNIQUE, &v, &e);  // `venue$`z`x`y; L_UNIQUE needs a u# domain
    if (!s) s = l_parts(ctx, v, &domain, &codes, &e);         // an enum's parts: symbol domain, int32 codes
    if (!s) s = l_read(ctx, codes, 0, L_I32, 1, &first, &e);  // copy code 0 out: 2
    return l_stop(ctx) || s || first != 2;                    // stop frees every value
}                                                                               // Finish checking the first code
```

**Rust**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                   // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Embed(l::Embed::default()))?;  // enums need an interpreter: embedded
    let mut host = ctx.open(l::Open::Host)?;  // the in-process connection
    host.eval("venue:`u#`x`y`z;1b")?;         // define the domain, stamped u#; result drops
    let v = ctx.enums("venue", &[2, 0, 1], l::Attr::Unique)?;  // codes into venue: `z`x`y
    let (_, codes) = ctx.parts(v.as_ref())?;  // the domain (dropped) and the int32 codes
    assert_eq!(codes.span::<i32>()?[0], 2);   // borrow the codes; the first is 2
    Ok(())                                    // every call succeeded
}                                                                               // Drop the enum before the embedded context
```

**Python**

```python
import l                                                 # the L SDK

with l.start(l.EMBED) as ctx, ctx.open(l.HOST) as host:  # enums need an interpreter: embedded
    host.eval("venue:`u#`x`y`z;1b")                      # define the domain, stamped u#
    v = ctx.enums("venue", [2, 0, 1], l.UNIQUE)          # codes into venue: `z`x`y
    domain, codes = ctx.parts(v)                         # the symbol domain and the int32 codes
    assert ctx.unbox(ctx.item(v, 0), l.SYM) == b"z"      # an enum's item is its symbol, as bytes
```

### Domain and code rules

| Input | Contract |
| --- | --- |
| Context | Embedded or plugin. Client contexts return `L_UNSUPPORTED`. |
| Domain | Existing global symbol list. Missing globals and other types return `L_ARG`. |
| Codes | Zero-based signed 32-bit indices. `INT32_MIN` denotes null. Other out-of-range codes return `L_RANGE`. |
| `L_NONE`, `L_GROUPED` | Any symbol list |
| `L_UNIQUE`, `L_PARTED` | Domain must carry `` `u# `` |
| `L_SORTED` | Domain must carry `` `s# `` |

- The constructor checks the domain's attribute. Distinct or ordered
  names alone do not substitute for it. L may mark a domain sorted when
  it establishes that fact.
- A missing required attribute returns `L_ARG`.
- For `L_UNIQUE` or `L_PARTED` with a null code, the constructor checks
  for a null name in the domain. Having both returns `L_ARG` because
  both resolve to the null symbol.
- A sorted request over a sorted domain with a null code succeeds
  without the sorted attribute.
- If the interpreter cannot allocate an enum type for the name, the
  constructor returns `L_LIMIT`.
- `item` resolves a code to its symbol. `parts` returns the current
  domain and an integer vector of codes.
- If the symbol domain no longer resolves, `item` and `parts` return
  `L_TYPE` with `enum has no symbol domain`.
- **Before you save such a table**, make the column symbols, as
  `update value side from t` does for a column `side`, or save the domain too
  and load it first. A table on disk can hold the codes alone: another process
  then sees numbers, or the names of its own list.

### What crosses IPC

An enum crosses IPC as its resolved values. An IPC client can send
symbols for the server to enumerate.

An attribute on the codes does not necessarily hold for the names.
Two different codes can resolve to the same name.

| Attribute | When the resolved symbols retain it |
| --- | --- |
| Unique or parted | A unique domain, with no disqualifying null or dangling codes and no intervening enum domain |
| Sorted | A sorted domain with valid ordering and no disqualifying null or dangling codes |
| Grouped | A domain that can be resolved and encoded with the grouping |

Otherwise the symbols travel without the claim. In particular, a unique
enum can report `L_UNIQUE` locally and arrive as plain symbols.

For nontrivial enum vectors, a null or out-of-domain code prevents the
sorted claim on local resolution too. A table domain represented by its
row numbers has a separate ordering rule. Local resolution otherwise
retains the applicable claims on the codes.

## Writers and parallel fill

A feed seldom arrives in the order most convenient for its destination.
Sometimes you know the final length and can put each block straight into
place. Sometimes you discover the length when the feed ends.

`l_build` takes an `l_spec` with `type`, `attr`, `mode` and `len`.
It returns an `l_build_out` containing the writer and its grain.

| Property | `L_FIXED` | `L_STREAM` |
| --- | --- | --- |
| Initial length | Final element count | Must be zero, else `L_ARG` |
| Grain | Positive, currently 1,024 elements | Zero |
| Write offset | Element offset, grain-aligned | Zero |
| Write length | Whole grains except the final tail | Append length |
| Calling thread | Any, for disjoint writes | Owner |
| Completion | Every grain written | All appended elements |

Read the reported grain. Do not hard-code 1,024.

### Parallel fill with `pfor`

Build a vector of 4,096 integers in disjoint ranges. The final element
is 4,095.

**C**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                              // the C SDK: types, calls and statuses

static l_status write_range(size_t begin, size_t end, void *user, l_err *err)  // l_pfor's callback, on any thread
{                                                                               // Prepare one worker's slice
    int64_t data[4096];                                     // room for one grain, as run checks
    for (size_t i = begin; i < end; ++i) data[i - begin] = (int64_t)i;  // this range's values
    return l_write(user, begin, L_SLICE(L_I64, data, end - begin), err);  // commit them at offset begin; user: the writer
}                                                                               // Return the write status to l_pfor

int run(void)                                               // 0 on success, nonzero on any failure
{                                                                               // Build a fixed-length vector in parallel
    l_opts opts = L_EMBED_OPTS;                             // embedded: the interpreter runs in-process
    l_ctx *ctx;                                             // the context: owns every value
    l_build_out b;                                          // l_build's answer: the writer and its grain
    l_spec spec = {L_I64, L_NONE, L_FIXED, 4096};           // 4096 longs, no attribute, fixed length
    l_val v;                                                // the sealed vector
    int64_t last;                                           // lane 4095, copied out
    l_err e;                                                // the message, when a call fails
    l_status s = l_start(&opts, &ctx, &e);                  // start; this thread becomes the owner
    if (s) return s;                                        // start failed: nothing to stop
    s = l_build(ctx, spec, &b, &e);                         // a fixed writer, ours until seal or abort
    if (!s && b.grain > 4096) return l_stop(ctx) || 1;      // data[] is too small: stop aborts the writer
    if (!s) {                                               // the writer exists: fill it
        s = l_pfor(ctx, spec.len, b.grain, write_range, b.writer, &e);  // write_range per grain; returns once all join
        if (!s) s = l_seal(&b.writer, &v, &e);              // publish: v is ours, the writer consumed
        else if (l_abort(&b.writer)) s = L_ENGINE;          // pfor failed: discard the unsealed writer
    }                                                                           // Finish or abort the writer before reading
    if (!s) s = l_read(ctx, v, 4095, L_I64, 1, &last, &e);  // copy one lane at offset 4095
    return l_stop(ctx) || s || last != 4095;                // stop frees every value; nonzero on failure
}                                                                               // Complete the parallel build check
```

**Rust**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                                  // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Embed(l::Embed::default()))?;  // embedded L, default options
    let w = ctx.build::<i64>(l::Build::Fixed(4096), l::Attr::None)?;  // a fixed writer of 4096 i64
    ctx.pfor(4096, w.grain(), |r| {                          // the closure for each range of a grain
        let start = r.start;                                 // the range's start; map consumes r
        let data: Vec<i64> = r.map(|i| i as i64).collect();  // this range's values
        w.write(start, &data)                                // commit at offset start; ranges may run at once
    })?;                                                     // pfor returns once every range has joined
    let v = w.seal()?;                                       // publish: the writer is consumed, v is owned
    let mut last = [0i64];                                   // room for one lane
    v.read(4095, &mut last)?;                                // copy the last lane out
    assert_eq!(last, [4095]);                                // the lane write_range wrote
    Ok(())                                                   // every call succeeded
}                                                                               // Release the sealed result after validation
```

**Python**

```python
import l                                                # the L SDK

with l.start(l.EMBED) as ctx:                           # embedded L, stopped at the block's end
    w = ctx.build(l.Spec(l.I64, len=4096))              # a fixed writer of 4096 longs

    def write_range(begin, end):                        # pfor's callback, on any thread
        w.write(begin, list(range(begin, end)))         # commit this range at its offset

    try:                                                # a failed pfor leaves the writer unsealed
        ctx.pfor(4096, w.grain, write_range)            # one call per grain; returns once all join
    except BaseException:                               # any failure, Ctrl-C included
        w.abort()                                       # discard the writer
        raise                                           # then report the failure
    v = w.seal()                                        # publish the vector; the writer is consumed
    assert ctx.unbox(ctx.item(v, 4095), l.I64) == 4095  # item 4095, copied out
```

### Scheduling rules

- `pfor` is synchronous. The owner calls it, or a callback of a running
  `pfor` of the same context.
- The callback receives half-open ranges `[begin, end)` covering
  `[0, len)`. Only the last range may be shorter than `grain`.
- A zero grain or missing callback returns `L_ARG`. More than
  `INT64_MAX` ranges returns `L_LIMIT`. Zero ranges succeed without
  calling the callback.
- On L's interpreter thread, which is the one that started the embedded
  context or runs the plugin, several ranges run in parallel on L's worker
  threads. This holds for a client context on that thread too.
- Elsewhere, and always with `libl`, ranges run one after another on the
  calling thread.
- Callbacks must not call owner-only operations, even when running
  serially. The one exception is `pfor` with the same context, on any thread
  that runs a callback. While the outer call uses the worker threads, the inner
  ranges run one after another on the thread that asks. With a context that
  the thread doesn't own, it is `L_THREAD`.
- L judges by `len` whether threads pay off. With a `len` below some ten
  thousands all ranges run on the calling thread, however long each takes. So
  let `len` count elements, not jobs.
- The first failure stops new work. `pfor` joins running callbacks and
  returns the first failure's status and diagnostic.
- Python callbacks hold the GIL. Python code runs one callback at a
  time. Work that releases the GIL, such as a suitable NumPy kernel,
  can run in parallel.

### Write, seal and abort

- A fixed write claims its grains before writing. A misaligned range
  returns `L_RANGE`. An overlap returns `L_OVERLAP`.
- Rejected writes commit no elements. Names interned before a rejected
  symbol in a batch remain interned.
- Fixed symbol writers intern names on the writing thread.
- Join every writer before `seal` or `abort`. Returning from `pfor`
  joins its callbacks.
- `seal` publishes an immutable vector. Missing grains return
  `L_INCOMPLETE` and consume the writer.
- In C, `seal` clears `*writer` on success and failure except for
  `L_THREAD` or a missing writer.
- `abort` discards the writer and clears `*writer`. A null pointer to
  the handle returns `L_ARG`. An already null `*writer` returns `L_OK`.
  A wrong-thread abort keeps the writer.
- Embedded and plugin contexts seal the elements as they are. A client
  context may compress them, as for sending. The flag `L_STORED` in `l_info`
  tells: the lanes of such a *stored* vector can't be lent, only read.

A null run uses a typed slice with a null data pointer and positive
length. C's `l_nulls` constructs that write. Rust and Python expose
`w.nulls(off, len)`.

**C — append two nulls**

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                       // the C SDK: types, calls and statuses

int run(void)                                        // 0 on success, nonzero on any failure
{                                                                               // Append nulls to a streaming writer
    l_opts opts = L_CLIENT_OPTS;                     // a client: no interpreter in this process
    l_ctx *ctx;                                      // the context: owns every value
    l_build_out b;                                   // l_build's answer: the writer, grain 0
    l_spec spec = {L_I64, L_NONE, L_STREAM, 0};      // longs, no attribute, appended: no length
    l_val v;                                         // the sealed vector
    l_err e;                                         // the message, when a call fails
    l_status s = l_start(&opts, &ctx, &e);           // start; this thread becomes the owner
    if (s) return s;                                 // start failed: nothing to stop
    s = l_build(ctx, spec, &b, &e);                  // a stream writer, ours until seal or abort
    if (!s) s = l_nulls(b.writer, 0, L_I64, 2, &e);  // append two null longs: a NULL-data write
    if (!s) s = l_seal(&b.writer, &v, &e);           // publish: v is ours, the writer consumed
    return l_stop(ctx) || s;                         // stop frees v, and an unsealed writer
}                                                                               // Finish the streaming build
```

**Rust — discard a partial stream**

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                      // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;  // a client context, owned by this thread
    let w = ctx.build::<i64>(l::Build::Stream, l::Attr::None)?;  // a stream writer of i64: appends on the owner
    w.nulls(0, 2)?;                              // append two null longs
    w.abort();                                   // discard it: nothing is published
    Ok(())                                       // every call succeeded
}                                                                               // Nothing was published
```

**Python — append two batches**

```python
import l                                         # the L SDK

with l.start() as ctx:                           # a client context, stopped at the block's end
    w = ctx.build(l.Spec(l.I64, mode=l.STREAM))  # a stream writer of longs: appends
    w.write(0, [10, 20])                         # append two longs; a stream's offset is 0
    w.write(0, [12])                             # append one more
    v = w.seal()                                 # publish the vector; the writer is consumed
    assert ctx.info(v).len == 3                  # three longs, in write order
```

## Connect to a remote IP or a Unix socket

A connection to a machine across the country and a connection to a
process across the room have rather different costs. A connection to
the process next door on the same machine has another useful property.
The two processes can map the same pages.

### Endpoints

Use one of these initializers for `l_conn_opts`. Rust's IPC endpoints
go inside `Open::Ipc(Ipc::new(endpoint))`.

| Destination | C options | Rust endpoint or open option | Python call |
| --- | --- | --- | --- |
| Embedded interpreter | `L_HOST_OPTS` | `Open::Host` | `ctx.open(l.HOST)` |
| Remote TCP | `L_TCP_OPTS(L_STR("192.0.2.10"), 5010)` | `Open::tcp(b"192.0.2.10", 5010)` | `ctx.open(l.TCP, "192.0.2.10", 5010)` |
| Automatic local | `L_LOCAL_OPTS(5010)` | `Endpoint::Local(5010)` | `ctx.open(l.LOCAL, port=5010)` |
| Unix socket by port | `L_UDS_PORT_OPTS(5010)` | `Endpoint::UdsPort(5010)` | `ctx.open(l.UDS_PORT, port=5010)` |
| Unix socket by path | `L_UDS_PATH_OPTS(L_STR("/tmp/l.sock"))` | `Endpoint::UdsPath(b"/tmp/l.sock")` | `ctx.open(l.UDS_PATH, "/tmp/l.sock")` |
| Require mapped-reply support | `L_SHM_OPTS(5010)` | `Endpoint::Shm(5010)` | `ctx.open(l.SHM, port=5010)` |

Replace `192.0.2.10` with your server's address.

| Parameter | Contract |
| --- | --- |
| `endpoint` | One of the six endpoints above, or `L_WATCH` ([Feed handlers](#feed-handlers-watching-a-file-descriptor)) |
| `address` | TCP hostname or numeric address, or filesystem socket path. Empty TCP address means `127.0.0.1`. |
| `port` | Nonzero 16-bit port for TCP, local, Unix-by-port and shared memory |
| `user`, `pass` | Optional credentials. Combined length at most 254 bytes. No colon in the user. Neither may contain NUL. |
| `connect_ms`, `io_ms` | Signed 32-bit milliseconds. See [Waits](#waits-and-signals). |
| `wire` | `L_AUTO`, `L_CLASSIC` or `L_V4` |
| `flags` | Zero or `L_INTERRUPT` (`L_KEEP_FD` on a watch). Unknown bits return `L_ARG`. |
| `reserved` | Zero |

- Pass host and port separately. The system resolver can block beyond
  `connect_ms`. Use a numeric address when name resolution must not
  extend the connection attempt.
- The addresses of a host name are tried in the resolver's order. The first
  address that never answers can use up all of `connect_ms`.
- `L_LOCAL`, `L_UDS_PORT` and `L_SHM` take no address.
- `L_UDS_PATH` requires a nonempty path and port zero. The path must
  fit `sockaddr_un.sun_path` with its terminator, else `L_RANGE`.
- `L_HOST` needs an embedded or plugin context. It rejects all IPC
  fields, including nondefault waits, wire mode and flags.
- Invalid endpoint and credential combinations return `L_ARG`.

Use `Ipc.credentials` in Rust and `user=` and `password=` in Python.

### Local sockets

`L_LOCAL` first tries the port's Unix-domain socket. The port identifies
an abstract socket on Linux and a filesystem socket on macOS.

| Condition | `L_LOCAL` | Explicit Unix endpoint |
| --- | --- | --- |
| Same user, compatible peer | Negotiate shared memory and mapped replies where supported | Use the Unix socket directly |
| Same user, no ring negotiated | Use the Unix socket | Use the Unix socket |
| Socket unavailable or owner unreadable | Try loopback TCP | Report the socket error |
| Different owner | Try loopback TCP | `L_REMOTE` before login |

Explicit TCP and Unix endpoints keep their selected transport. The SDK
opens and owns its socket: an IPC endpoint cannot adopt a descriptor you
already hold. `L_WATCH` takes one, for your own protocol rather than L's.

The first three rows are values of `wire`. `L_RING` is an environment variable
of your process. The *ring* is a piece of shared memory that carries messages
between two processes; its order is the binary logarithm of its size in bytes,
so 20 is 1 MiB.

| Setting | Effect |
| --- | --- |
| `L_AUTO` | Negotiate the connection's wire capabilities |
| `L_CLASSIC` | Use classic IPC |
| `L_V4` | Require a peer that accepts compressed frames, else `L_UNSUPPORTED` |
| `L_RING` unset | Request ring order 20 |
| `L_RING` from 12 through 30 | Request that ring order, subject to page size and peer support |
| `L_RING=0` or an out-of-range order | Disable the ring |

`L_SHM` requires a compatible Linux same-user socket, ring and mapped
reply capability. It returns `L_UNSUPPORTED` if the capability is
unavailable, including when the ring is disabled. `L_CLASSIC` with
`L_SHM` returns `L_ARG`. Socket errors are reported directly.

### Evaluate source or call a function

| Operation | Input | Result |
| --- | --- | --- |
| `eval` | Counted source, no embedded NUL | Owned result |
| `call` | One target and up to eight borrowed arguments | Owned result |
| `send` | Function name and up to eight borrowed arguments | Completion of the write |
| `recv` | Wait in milliseconds | One owned asynchronous message |
| `sock` | IPC connection | Borrowed readiness descriptor |

- C's `l_target` takes exactly one of `text` and `fn`. Use `L_NAME`
  or `L_FN`. Setting both returns `L_ARG`.
- Rust accepts a name or `Target::Handle`. Python accepts a name or
  callable `l.Val`.
- A name is a dotted identifier with an optional leading dot. Each
  component starts with an ASCII letter or underscore. Subsequent
  characters may also be digits.
- Malformed names return `L_ARG`. More than eight arguments returns
  `L_RANGE`.
- Callable handles require `L_HOST` or a watch. IPC returns `L_UNSUPPORTED` for
  a handle target and `L_TYPE` for non-data arguments.
- IPC carries data only: a reply that is a function, or a list, dictionary
  or table that holds one, returns `L_UNSUPPORTED`. The statement did run
  and the connection stays open. End the source with `;` when you do not
  need the answer.
- Interpreter errors return `L_ENGINE` locally, except `'limit`, which
  returns `L_LIMIT`. A remote interpreter error returns `L_REMOTE`.
- `send`, `recv` and `sock` require IPC, except `recv` and `sock` on a
  watch.

### Waits and signals

A five-second receive timeout and a five-second reply timeout have
different consequences. In one case you can keep reading. In the
other you have lost the connection.

| Wait | `0` | `L_WAIT_FOREVER` (-1) | `L_NO_WAIT` (-2) | Positive value |
| --- | --- | --- | --- | --- |
| `connect_ms` | 10 seconds | No bound | `L_ARG` | Connect and login deadline |
| `io_ms` | No reply deadline, 30-second send stall | No deadline | `L_ARG` | Reply deadline and send stall |
| `recv` `ms` | Wait forever | Wait forever | Poll | Receive deadline |

Other negative values return `L_ARG`. Rust exposes `l::WAIT_FOREVER`
and `l::NO_WAIT`. Python exposes `l.WAIT_FOREVER` and `l.NO_WAIT`.
Python also accepts `None` for an unbounded wait.

| Event | Result | Connection |
| --- | --- | --- |
| Poll without a complete message | `L_AGAIN` | Kept, including partial frame |
| Receive deadline | `L_TIMEOUT` | Kept, including partial frame |
| Signal interrupts a native receive wait, on a watch too | `L_AGAIN` | Kept, including partial frame |
| Reply deadline | `L_TIMEOUT` | Closed |
| Send stalls past its deadline | `L_TIMEOUT` | Closed |
| Signal interrupts a reply wait with `L_INTERRUPT` | `L_CLOSED` | Closed |
| Reply to a reverse request misses its send deadline | `L_CLOSED` | Closed |
| Transport I/O error or oversized incoming frame | Error status | Closed |

A send deadline measures **lack of progress**. Every successful write
restarts it. A peer that accepts a few bytes at a time can keep a large
send alive indefinitely.

A transport write failure closes the connection. An invalid name,
argument or oversized outgoing frame can be rejected before writing.

After a failure closed the connection, `recv` first gives the whole
messages L had already received, in order and each once, then
`L_CLOSED`. Every other call says `L_CLOSED` at once. Messages that L
had not yet read from the socket or the shared memory are lost with the
connection. `l_close` and `l_stop` free what was not taken.

A peer can send a request while you are waiting for a reply or an
asynchronous message. The SDK sends an error response under the send
deadline. Even `recv(L_NO_WAIT)` can block on that response. The receive
deadline does not bound a send.

- Connect and login retry interrupted waits.
- Reply waits retry by default. `L_INTERRUPT` makes an interrupted
  reply wait close the connection, including with `SA_RESTART`.
- A signal delivered between waits, or together with L's own clock, can
  go unseen. A repeating signal can interrupt a later wait. To stop on a
  signal, set a flag in its handler and wait with a limit, not with
  `L_WAIT_FOREVER`.
- Rust exposes `Ipc.interrupt`.
- Python's `recv` runs signal handlers, at least once a second, and
  resumes the remaining wait unless a handler raises. Ctrl-C raises
  `KeyboardInterrupt` and keeps the connection open. In an L started with
  `l.SIGNALS` Ctrl-C raises no `KeyboardInterrupt`: it ends a query or a
  watch's wait with the error `stop`, and at any other time the next query.
- Python's default reply wait can continue through Ctrl-C. With
  `flags=l.INTERRUPT`, an interrupted wait closes the connection.
  Ctrl-C then raises `KeyboardInterrupt` with `l.Closed` as its cause.

### Asynchronous messages and descriptor readiness

`send` waits for the write. It does not turn the next `recv` into a
correlated reply. The server must explicitly send a message back.

The server in [step 1](#1-start-a-server) defines `sdk_echo` to do just
that. These programs send one integer, wait until the socket is readable and
check the reply. The five-second timeout applies to each readiness wait.

Always try `recv` before waiting on the descriptor. A complete message
may already be in the SDK's queue. When `sock` says `L_CLOSED`, call
`recv` until it says `L_CLOSED` too: messages may be left.

**C**

```c
#include <l.h>                                                // the C SDK: types, calls and statuses
#include <poll.h>                                             // poll(), on the socket l_sock lends

int run(void)                                                 // 0 when the echo comes back
{                                                                               // Send a request and poll for its echo
    l_opts opts = L_CLIENT_OPTS;                              // a client: no interpreter in this process
    l_conn_opts peer = L_TCP_OPTS(L_STR("127.0.0.1"), 5010);  // TCP to the L process at 127.0.0.1:5010
    l_ctx *ctx;                                               // the context: owns values and connections
    l_conn *c;                                                // where messages go
    l_val arg, msg;                                           // the argument sent, the message received
    int64_t x = 42, y;                                        // sent, then echoed back
    l_err e;                                                  // the message, when a call fails
    struct pollfd p = {-1, POLLIN, 0};                        // fd filled in by l_sock
    l_status s = l_start(&opts, &ctx, &e);                    // start; this thread becomes the owner
    if (s) return s;                                          // start failed: nothing to stop
    s = l_open(ctx, &peer, &c, &e);                           // connect; L_IO or L_TIMEOUT if none listens
    if (!s) s = l_sock(c, &p.fd, &e);                         // lend the socket, for readiness only
    if (!s) s = l_atom(ctx, L_I64, &x, &arg, &e);             // box x as a long atom; arg is ours
    if (!s) s = l_send(c, L_STR("sdk_echo"), &arg, 1, &e);    // async: returns once written, no reply wait
    while (!s) {                                              // poll until a message or a failure
        s = l_recv(c, L_NO_WAIT, &msg, &e);                   // one whole message, or L_AGAIN
        if (s != L_AGAIN) break;                              // L_OK (msg is ours) or a real failure
        int ready = poll(&p, 1, 5000);                        // wait for readable, 5 s at most
        s = ready < 0 ? L_IO : ready == 0 ? L_TIMEOUT : L_OK;  // poll's answer as a status
    }                                                                           // Finish one readiness check
    if (!s) s = l_unbox(ctx, msg, L_I64, &y, &e);             // the echoed long, copied out
    return l_stop(ctx) || s || y != x;                        // stop frees every value; nonzero on failure
}                                                                               // Report the result of the echo comparison
```

**Rust**

```rust
use std::os::fd::AsRawFd;                                     // sock() lends a BorrowedFd; poll needs raw

#[repr(C)]                                                    // lay it out as C's struct pollfd
struct PollFd { fd: i32, events: i16, revents: i16 }          // poll's record: fd, wanted, returned events

#[cfg(target_os = "linux")]                                   // nfds_t differs by platform
type Count = usize;                                           // Linux: unsigned long
#[cfg(target_os = "macos")]                                   // the same choice for macOS
type Count = u32;                                             // macOS: unsigned int

extern "C" {                                                  // libc's poll, declared here: no crate needed
    fn poll(fds: *mut PollFd, count: Count, ms: i32) -> i32;  // wait on fds for up to ms; -1 on failure
}                                                                               // Finish declaring the system polling interface

fn run() -> l::Result<()> {                                   // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;               // a client context, owned by this thread
    let mut c = ctx.open(l::Open::tcp(b"127.0.0.1", 5010))?;  // TCP to the L process at 127.0.0.1:5010
    let arg = ctx.atom(42i64)?;                               // a long atom, owned
    c.send("sdk_echo", &[arg.as_ref()])?;                     // async: returns once written, no reply wait
    let msg = loop {                                          // poll until a message arrives
        match c.recv(l::NO_WAIT) {                            // one whole message, or Status::AGAIN
            Ok(v) => break v,                                 // a whole message: owned
            Err(e) if e.status == l::Status::AGAIN => (),     // not yet: wait on the socket
            Err(e) => return Err(e),                          // a real failure: the connection may be gone
        }                                                                       // Wait only when the receive would block
        let mut p = PollFd { fd: c.sock()?.as_raw_fd(), events: 1, revents: 0 };  // lend the socket; events 1 is POLLIN
        // One live descriptor, POLLIN on Linux and macOS.
        match unsafe { poll(&mut p, 1, 5000) } {              // wait for readable, 5 s at most
            -1 => return Err(l::Error::new(l::Status::IO, "poll failed")),  // poll failed: report it as Status::IO
            0 => return Err(l::Error::new(l::Status::TIMEOUT, "no input")),  // 5 s with no input: Status::TIMEOUT
            _ => (),                                          // readable: recv again
        }                                                                       // Retry receive once the socket is ready
    };                                                                          // Keep the complete message returned by the loop
    assert_eq!(msg.unbox::<i64>()?, 42);                      // the echoed long
    Ok(())                                                    // every call succeeded
}                                                                               // Release the reply and connection
```

**Python**

```python
import select                                   # poll(), on the connection's socket
import l                                        # the L SDK

with l.start() as ctx, ctx.open(l.TCP, "127.0.0.1", 5010) as c:  # a client and a TCP connection, closed at end
    poller = select.poll()                      # a readiness set
    poller.register(c.sock(), select.POLLIN)    # c.sock() lends the socket for readiness
    c.send("sdk_echo", ctx.atom(l.I64, 42))     # async: returns once written
    while True:                                 # until a message arrives
        try:                                    # recv raises l.Again until one is whole
            msg = c.recv(l.NO_WAIT)             # one message, without waiting
            break                               # got it
        except l.Again:                         # not ready yet
            if not poller.poll(5000):           # wait up to 5 s for the socket
                raise TimeoutError("no input")  # nothing came: give up
    assert ctx.unbox(msg, l.I64) == 42          # the echoed long
```

For a continuous feed, drain complete messages until `L_AGAIN` before
each readiness wait. A readiness event alone does not promise a complete
message.

The descriptor is borrowed for readiness only. Do not read, write or
close it yourself. Closing the connection, stopping the context or
encountering a failure that closes the link invalidates the descriptor.

Rust returns a `BorrowedFd`. Python also exposes `fileno()`, so a
connection can be passed directly to `select`.

### Mapped replies on Linux

A large local reply need not pass through a socket buffer and then
through another allocation in the reader. There is still a copy on the
server (and the first reader still has to fault in the pages).

Use `L_LOCAL` to negotiate mapped replies automatically. Use `L_SHM`
when the connection must support them.

1. The server copies each eligible column once into a fresh, sealed
   memory file.
2. It sends a small packet containing the schema and file descriptors.
3. It closes its descriptors and publishes a 64-byte marker in the ring
   to preserve message order.
4. The client builds private headers and maps the files without copying
   their contents.
5. The client borrows the elements with `span` or copies them with
   `read`.

Nothing is shared when the server initially allocates the value.
Requests use the ordinary transport.

| Eligibility or limit | Requirement |
| --- | --- |
| Peer | Compatible local Linux peer, verified same-user Unix socket and negotiated ring |
| Vector | Eligible raw, fixed-width boolean, GUID, numeric, character or temporal storage |
| Minimum data | 1 MiB per column |
| Table | Flat, with one through eight eligible columns of equal length |
| Column name | At most 61 bytes |
| Attributes | No attributes on the mapped columns or table structure |
| Large-frame limit | Smaller of half physical RAM and `2^40 - 1` bytes |
| Without large-frame support | SDK frame limit also capped at `2^31 - 1` bytes |

A compressed column, small result, unsupported layout, unsuitable
storage, unequal lengths or a resource limit can select ordinary ring
delivery. Requiring mapping support does not force every reply to use
it.

The size limit applies to the whole result, including repeated columns.
Allow room for framing, the server's working set and configured memory
limits. Eight columns of 100 million 64-bit integers contain 6.4 GB of
data. The marker still occupies 64 bytes.

- Each mapped reply is a snapshot. Later writes on the server do not
  change it.
- The shared copy occupies memory alongside the original data.
- A live value, lease or Python view can keep the mapping alive through
  further requests and connection close.
- A C borrowed span still depends on its source value.
- The last owner releases the mapping. Mapped replies are not cached
  for subsequent queries.

See [IPC measurements](SDK_IPC.md) for the cost of a mapped reply and
the command that measures it.

## Feed handlers: watching a file descriptor

A feed handler owns a descriptor (a market-data socket, a pipe from a
decoder, a serial line) and turns its bytes into rows. The traditional
arrangement gives it a thread, a lock and a polling loop, and then spends
a career debugging the three. L already runs an event loop that reads its
own IPC handles; `L_WATCH` hands your descriptor to that loop, and L calls
your function on the interpreter thread, with a host connection to call
L through, whenever the descriptor is readable.

### Open, call, end

1. **Open the descriptor.** A watch needs an interpreter, so open it from
   a plugin call or an embedded context, on the interpreter thread.
2. **Hand it over.** Fill `L_WATCH_OPTS(fd, watch, arg, release)` and call
   `l_open`. On success the descriptor is L's and nonblocking, its other
   flags (`O_APPEND`, say) kept. On any failure it stays yours, flags
   untouched, with `arg`, and `release` is not called.
3. **Handle each call.** `watch(ctx, host, fd, arg, err)` gets a fresh
   context and its `L_HOST` connection. Both, with every value made on
   them, are freed when it returns, so state that must outlive one call
   lives in `arg`. Read what is there, frame whole messages and `l_call`
   L (an `upd`, say) once per batch. Your callback runs in the
   floating-point mode of whoever drove it: in an embedded process, where
   `l_recv` pumps the loop, it gets your program's own mode, as an
   `l_fill` callback does; in the L executable's own loop it gets L's
   (flush-to-zero), as a plugin call does.
   A watch's callback has the program's rights: `.z.w` is 0, and it may
   store under `-b` or `L_READ_ONLY` and call `system` under `-u`. A watch
   that was opened in a remote client's query keeps that client's limits.
   The limits of `reval` end with its call: the callback doesn't have them.
   Its callback sees the watch's descriptor as `.z.w`.
   `release` has the same rights as the callback, whoever ends the watch.
   In the `release` of a client's watch `.z.w` is `0N`, `.z.u` is empty and
   `.z.a` is `0i`: the watch is over, so nobody can be answered.
4. **Answer.** `L_OK` or `L_AGAIN` keeps the watch, and `L_CLOSED` ends it
   quietly (at end of stream, say). Any other status prints its message
   as an L error and ends the watch: readiness is level-triggered, so a
   watch that cannot read must not stay.
5. **End once.** The watch ends by whichever route comes first: that
   return, `l_close`, L's `hclose` of the descriptor, or `l_stop` of the
   embedded context. L closes the descriptor (`L_KEEP_FD` in `flags`
   leaves it open) and calls `release(arg)` exactly once, on the
   interpreter thread, after the last call.

| Refusal | Status |
| --- | --- |
| A client context | `L_UNSUPPORTED` |
| Off the interpreter thread | `L_THREAD` |
| A record under 120 bytes, a NULL `watch`, an fd below 3 or not open, `L_INTERRUPT`, or any IPC field | `L_ARG` |
| An fd of 1010 or more | `L_RANGE` |
| A descriptor L already reads (a second watch, an L handle) | `L_BUSY` |
| `l_close`, `l_recv` on the watch, or `l_stop` of its context, inside its own callback | `L_BUSY`: return `L_CLOSED` instead |
| `l_recv` on an ended watch | `L_CLOSED`, so a pump loop ends |
| `l_send` on a watch | `L_UNSUPPORTED` |

- A watch ended from inside its own callback (it evaluated `hclose` of its
  own fd) is closed and released after the callback returns, with the
  error its status names. If the callback opened a new watch on the same
  fd, that one keeps it open.
- `release` must not open a watch on its own fd: the end may still close
  it.
- Don't close a watched descriptor yourself: call `l_close` on the watch. If
  you do, L prints `closed outside L` and ends the watch when it next looks. If
  another file has got the number by then, L watches that one.
- Process exit ends no watch: `release` is not called then, so free
  what must be freed first.
- On a watch connection `l_sock` returns the descriptor, and `L_CLOSED`
  once the watch has ended. `l_eval` and `l_call` run in-process as on
  `L_HOST`. After the end, `l_close` only frees the handle.
- A watch opened in a plugin call outlives the call: L frees the handle
  when the call returns and keeps the watch. A watch holds the process up
  as a listening port does: the L executable keeps running its loop while
  one is open and exits when the last one ends.

### The pump

An embedded process runs no loop of its own, so there `l_recv` on a watch
connection is the pump: one pass of L's loop over every descriptor it
reads (watches and L's IPC handles), timers excluded. It returns `L_OK`
when anything was ready, `L_TIMEOUT` after `ms` or `L_AGAIN` for
`L_NO_WAIT`, with `*out` set to 0.

Inside a watch callback it is `L_BUSY`. Once the watch has ended it is
`L_CLOSED`. In a plugin it is `L_UNSUPPORTED`, because L's own loop runs
there. It is `L_UNSUPPORTED` too while another call of the context runs:
in a C function that a query calls, in a callback of `l_fill` or `l_pfor`,
and in a release that `l_close` runs. A pass there would run other
callbacks, which may change tables in the middle of that call. These
refusals leave `*out` as it was.

A signal gives `L_AGAIN` before `ms` is over, and also with
`L_WAIT_FOREVER`: look at the flag your handler set, then call `l_recv`
again for the rest. If nothing is left, stop: 0 waits without end. With
`L_SIGNALS` a Ctrl-C ends the wait with `L_ENGINE` and the text `stop`.
`L_OK` wins if something ran in the same pass. SIGCHLD and SIGWINCH do this
too, once your program has a handler for them, so a loop must not end on
`L_AGAIN`.

```c
#include <signal.h>
static volatile sig_atomic_t stop;                               // your SIGTERM handler sets it

l_status feed(l_conn *watch, l_err *err)
{
    l_val v;                                                     // stays 0 on a watch
    l_status s = L_OK;
    while (!stop) {                                              // looked at once a second, and after each signal
        s = l_recv(watch, 1000, &v, err);                        // one pass
        if (s != L_OK && s != L_TIMEOUT && s != L_AGAIN) break;  // something ran, nothing did, a signal came: go on
    }
    if (s == L_TIMEOUT || s == L_AGAIN) s = L_OK;                // your handler wanted the stop: no failure
    return s;                                                    // L_CLOSED: the watch has ended
}
```

### A handler in three languages

**C.** The handler of [ffi/c/examples/06_feed.c](../ffi/c/examples/06_feed.c),
shortened: it frames `SYM PRICE SIZE` lines and gives each batch to
`upd[syms; prices; sizes]`.

```c
#include <l.h>                                               // the C SDK: types, calls and statuses
#include <errno.h>                                           // EAGAIN and EINTR, after read
#include <stdlib.h>                                          // calloc, free, strtod, strtoll
#include <string.h>                                          // memchr, memmove
#include <unistd.h>                                          // read

enum { CAP = 4096, ROWS = CAP };                             // buffer bytes; rows per l_call: a line is a byte at least, so all fit
typedef struct { size_t len; char buf[CAP]; } feed;          // the watch's state: bytes not yet framed

static l_status on_ready(l_ctx *ctx, l_conn *host, int fd, void *arg,  // an l_watch_fn: L calls it when fd is readable
                         l_err *err)                         // ctx and host are lent for this call only
{                                                                               // Handle a readable feed descriptor
    feed *f = arg;                                           // the arg given to L_WATCH_OPTS
    if (f->len == CAP) return L_LIMIT;                       // a line longer than the buffer ends the watch
    ssize_t got = read(fd, f->buf + f->len, CAP - f->len);   // read what is there; L made fd nonblocking
    if (got < 0) return errno == EAGAIN || errno == EINTR ? L_AGAIN : L_IO;  // nothing yet keeps the watch; an error ends it
    if (got == 0) return L_CLOSED;                           // end of stream: the watch ends quietly
    f->len += (size_t)got;                                   // the new bytes join the leftover
    l_bytes sym[ROWS];                                       // symbol lanes: byte spans, borrowed
    double price[ROWS];                                      // float lanes
    int64_t size[ROWS];                                      // long lanes
    size_t n = 0, used = 0;                                  // rows framed, bytes consumed
    char *end;                                               // the newline that ends a row
    while (n < ROWS && (end = memchr(f->buf + used, '\n', f->len - used))) {  // frame whole lines only, ROWS at most
        char *line = f->buf + used, *cut = memchr(line, ' ', end - line);  // a row is "sym price size"
        sym[n] = L_BYTES(line, cut ? cut - line : end - line);  // the symbol: the bytes to the first space
        price[n] = strtod(cut ? cut : end, &cut);            // the price
        size[n++] = strtoll(cut, NULL, 10);                  // the size
        used = end + 1 - f->buf;                             // consume the line and its newline
    }                                                                           // Finish scanning complete records
    l_val cols[3], done;                                     // three columns and upd's result
    l_status status = L_OK;                                  // stays L_OK when no whole line came
    if (n) status = l_array(ctx, L_SLICE(L_SYM, sym, n), L_NONE, &cols[0], err);  // copy the symbols into an L vector
    if (n && status == L_OK)                                 // stop at the first failure
        status = l_array(ctx, L_SLICE(L_F64, price, n), L_NONE, &cols[1], err);  // the prices, as a float vector
    if (n && status == L_OK)                                 // stop at the first failure
        status = l_array(ctx, L_SLICE(L_I64, size, n), L_NONE, &cols[2], err);  // the sizes, as a long vector
    if (n && status == L_OK)                                 // stop at the first failure
        status = l_call(host, L_NAME("upd"), cols, 3, &done, err);  // upd[sym;price;size]; L_ENGINE on an L error
    f->len -= used;                                          // keep the partial line
    memmove(f->buf, f->buf + used, f->len);                  // move it to the front
    return status;                                           // L_OK keeps the watch; values go with ctx
}                                                                               // Return control to the event loop

/* From a plugin call or an embedded context: fd becomes L's. */
l_status watch_feed(l_ctx *ctx, int fd, l_conn **out, l_err *err)  // hand fd to L; *out is the watch's handle
{                                                                               // Prepare a feed watch for this context
    feed *f = calloc(1, sizeof *f);                          // zeroed state; L frees it through release
    if (!f) return L_LIMIT;                                  // out of memory
    l_conn_opts opts = L_WATCH_OPTS(fd, on_ready, f, free);  // fd, its callback, its arg, release = free
    l_status status = l_open(ctx, &opts, out, err);          // on L_OK fd is L's; free(f) runs at the end
    if (status != L_OK) free(f);                             // on failure fd and f are still ours
    return status;                                           // L_OK, or the reason L refused the watch
}                                                                               // Finish registering the descriptor
```

On the L side `upd` is an ordinary function, and the table grows as the
feed arrives. This loads the full example's `06_feed.so` (`make 06_feed.so`
in `ffi/c/examples`, run there), which calls `fin` at end of stream:

```q
trade:([]sym:`symbol$();price:`float$();size:`long$())                          / Create the typed destination for feed batches
upd:{[s;p;z] `trade insert (s;p;z);}                                            / Insert the received columns together
fin:{-1 string count trade;}                                                    / Print the row count at end of stream
feed:`:./06_feed 2:(`feed;1)                                                    / Bind the native producer
feed 5000                                                                       / Request five thousand trades
```

**Rust.** `Open::watch(fd, closure)` takes an `OwnedFd`, and once the open
succeeds L owns it. The closure is
`FnMut(&Ctx, &mut Conn, RawFd) -> Result<Flow>`. Each call gets a fresh
context and its host connection, both gone when the closure returns; a
value made there is tied to the call, so the compiler refuses to let one
escape. Keep state in the closure.

| Closure result | Effect |
| --- | --- |
| `Ok(Flow::Keep)`, or an `AGAIN` error | Keeps the watch |
| `Ok(Flow::Close)`, or a `CLOSED` error | Ends it quietly |
| Any other `Err` | Ends it; L prints the message as `'msg` |
| A panic | Ends it as `L_CALLBACK` |

Every end (the closure's result, dropping the `Watch`, `hclose fd`,
stopping the context) closes the fd and drops the closure exactly once,
on L's thread. A failed open drops the closure and closes the fd at once,
except one that L already reads (`BUSY`): closing that would cut the other
watch off.

`ctx.open(Open::watch(...))` returns a `Watch`, which is a `Conn`: `eval`,
`call` and `sock` work on it, and dropping it closes the watch. Its
`recv(ms)` is the pump: `true` if anything fired, `false` on a timeout or
poll. A signal does not end it: it waits on for the rest of `ms`. Other
errors pass through (`CLOSED` once the watch has ended).
Inside the L executable, call `detach()` on the `Watch` in your plugin
and L's own loop calls it. `ctx.open(WatchOpts::keep_fd(fd, closure))`,
with a `BorrowedFd<'static>`, is `L_KEEP_FD`: the fd stays yours, and
ending the watch only unwatches it. The full program is
[`ffi/rust/examples/feed.rs`](../ffi/rust/examples/feed.rs).

```rust
let sock = std::net::TcpStream::connect("127.0.0.1:9000").unwrap();  // the feed's socket
let mut rd = sock.try_clone().unwrap();                       // the closure reads; L watches sock
let mut buf = Vec::new();                                     // a split record waits here
let mut w = ctx.open(Open::watch(sock.into(), move |c, host, _fd| {  // L takes the fd; the closure runs when readable
    let mut chunk = [0u8; 65536];                             // one read's worth
    let n = match std::io::Read::read(&mut rd, &mut chunk) {  // read what is there; L made the fd nonblocking
        Ok(0) => return Ok(Flow::Close),                      // EOF: L closes the fd, drops the closure
        Ok(n) => n,                                           // n bytes read
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {  // nothing to read yet
            return Ok(Flow::Keep)                             // keep the watch
        }                                                                       // Wait for the next readable event
        Err(e) => return Err(Error::new(Status::IO, e.to_string())),  // a real error: L prints it, ends the watch
    };                                                                          // Continue with the number of bytes read
    buf.extend_from_slice(&chunk[..n]);                       // append to the leftover
    let whole = buf.len() / 8 * 8;                            // whole i64 records
    let v: Vec<i64> = buf[..whole].chunks_exact(8)            // decode each 8-byte record
        .map(|r| i64::from_le_bytes(r.try_into().unwrap())).collect();  // as a little-endian i64
    buf.drain(..whole);                                       // keep the partial record
    if let Err(e) = host.call("upd", &[c.array(&v, Attr::None)?.as_ref()]) {  // c.array copies v into L; upd runs in-process
        eprintln!("upd: {e}");                                // log it, keep the feed
    }                                                                           // Keep the watch active after reporting a callback error
    Ok(Flow::Keep)                                            // keep watching
}))?;                                                         // open's refusals come back here
loop {                                                        // embedded: drive L's loop
    match w.recv(WAIT_FOREVER) {                              // one pass of L's loop: runs ready watches
        Err(e) if e.status == Status::CLOSED => break,        // the feed ended
        r => _ = r?,                                          // any other error stops; Ok loops again
    }                                                                           // Process the next event while the watch is open
}                                                                               // Finish when the feed closes
```

**Python.** `ctx.open(l.WATCH, fd=fd, watch=fn, keep_fd=False)` hands `fd`
to L; pass a socket's `detach()` so Python stops owning it. L calls
`fn(ctx, host, fd)` on the interpreter thread, under the GIL, each time
`fd` is readable.

- `ctx` is a fresh context and `host` its `l.HOST` connection. Both end
  when `fn` returns, with every value made through them; a later use
  raises `l.Closed`. Keep state in the closure.
- `None`, `l.OK` or `l.AGAIN` keeps the watch; `l.CLOSED` ends it
  quietly.
- An exception, or any other status, ends the watch, and L prints the
  exception's text as an L error.
- Every end (that return, `conn.close()`, `hclose fd`, the context
  stopping) closes `fd` and drops `fn` exactly once. `keep_fd=True`
  leaves `fd` open and yours.
- A refused open leaves `fd` open and yours, as in C: another watch may be
  reading it. A client context raises `l.Unsupported`, `fd >= 1010`
  `l.RangeError`, a descriptor L already reads `l.Busy`, and an `fd`
  below 3 or not open, a missing `fn` or any IPC argument `l.ArgError`.

The watch connection's `recv(ms)` is the pump. It waits up to `ms` (by
default with no bound), runs every watch that is readable, and returns
`True` once anything ran, `False` if nothing did (`ms` passed, or
`l.NO_WAIT`); `l.Busy`, `l.Unsupported` and `l.Closed` raise. It releases
the GIL while it waits. A signal runs its Python handler at once, then
the wait goes on for the rest of `ms`; an exception in the handler ends
it, so Ctrl-C does. A signal that comes between two passes, or that another
thread takes, is seen within a second. `conn.pump(ms)` is its alias on a
watch. `conn.fileno()` returns `fd`, so a `selectors` loop of your own can
call `recv(l.NO_WAIT)` when `fd` is readable. On an IPC connection `recv` is
unchanged.

Inside `fn`, return `l.CLOSED` rather than closing: `recv()` there, and
`close()` on the watch or on the connection that is pumping, raise
`l.Busy`. Values made in `fn` end when it returns, so `ctx.span` there raises
`l.CopyRequired`; use `ctx.read`, which copies, as `l.to_numpy` and
`l.to_py` do on their own.

The handler below frames 16-byte records (an `int64` id and a `float64`
price) and appends each to a table. The full program, with a producer
thread, is [`ffi/python/examples/feed.py`](../ffi/python/examples/feed.py).

<!-- sdk-doc skip: needs a feed on port 9000 -->
```python
import os, socket, struct                                   # read, the feed socket, record decoding
import l                                                    # the L SDK

REC = struct.Struct("<qd")                                  # a record: int64 id, float64 price
sock = socket.create_connection(("127.0.0.1", 9000))        # the feed's socket
buf, done = bytearray(), []                                 # unframed bytes; set at end of stream

def on_feed(ctx, host, fd):                                 # the watch callback: a lent ctx and HOST conn
    chunk = os.read(fd, 65536)                              # read what is there
    if not chunk:                                           # EOF: L closes fd and drops on_feed
        done.append(True)                                   # tell the pump loop to stop
        return l.CLOSED                                     # end the watch quietly
    buf.extend(chunk)                                       # append to the leftover
    whole = len(buf) - len(buf) % REC.size                  # the bytes in whole records
    for i, px in REC.iter_unpack(buf[:whole]):              # each record's id and price
        host.call("upd", ctx.list([ctx.atom(l.I64, i), ctx.atom(l.F64, px)]))  # upd runs in-process; ctx ends with the call
    del buf[:whole]                                         # a partial record waits for more

with l.start(l.EMBED) as ctx, ctx.open(l.HOST) as conn:     # embedded L and its in-process connection
    conn.eval("t:([]id:`long$();px:`float$()); upd:{`t insert x}")  # the table and the upd that appends to it
    w = ctx.open(l.WATCH, fd=sock.detach(), watch=on_feed)  # L takes the fd; detach: Python won't close it
    while not done:                                         # until on_feed sees end of stream
        w.recv(1000)                                        # one pass of L's loop, 1 s at most
    print(ctx.unbox(conn.eval("count t"), l.I64))           # the rows appended
```

If `upd` fails, `host.call` raises `l.EngineError` inside `on_feed`; the
exception escapes and the watch ends. To keep the feed running through a
bad record, catch the error in `on_feed`, log it and return `None`.

## Python

The most expensive line in a Python program can be the perfectly
innocent line that asks for a Python object for every element of a
column. Ask for a buffer when a buffer is what you want.

### Installation and loading

Both distributions install `l`. Keep one in each environment.
`import l` raises `ImportError` if both distributions are installed.

| Distribution | `l.PROVIDER` | Linux library | macOS library |
| --- | --- | --- | --- |
| `l-client` | `"client"` | `libl.so.5` | `libl.5.dylib` |
| `l-native` | `"embed"` | `libembedl.so.5` | `libembedl.5.dylib` |

An `abi3` wheel does not contain L's shared library. On import, the package
looks in this order.

1. `L_LIB_DIR`
2. `L_SDK/lib`
3. The dynamic loader's search path

The first explicit directory containing the file wins. If the library
can't be loaded, `ImportError` names its file, both environment variables,
the loader's own reason and the paths that it tried.

The default wheels use the CPython 3.10 stable ABI. The base operations
include spans, leases and fills on CPython 3.10 and later.

### Connect to an L process from Python

`ctx.open` accepts the following parameters in order.

| Parameter | Default | Meaning |
| --- | --- | --- |
| `endpoint` | Required | Destination |
| `address` | `None` | Hostname, numeric address or socket path |
| `port` | `0` | Port number |
| `user` | `None` | Login name |
| `password` | `None` | Password |
| `connect_ms` | `0` | Connection and login wait |
| `io_ms` | `0` | Reply and send waits |
| `wire` | `l.AUTO` | Wire selection |
| `flags` | `None` | Connection flags, zero by default |
| `fd` | `-1` | `l.WATCH` only: the descriptor to watch |
| `watch` | `None` | `l.WATCH` only: the callback |
| `keep_fd` | `False` | `l.WATCH` only: leave `fd` open when the watch ends |

`address`, `user` and `password` accept strings, bytes or filesystem
paths. Strings use UTF-8 and paths use `os.fsencode`.

To inspect the negotiated transport:

```python
import l                                                   # the L SDK

with l.start() as ctx, ctx.open(l.LOCAL, port=5010) as c:  # a client; LOCAL picks the fastest transport
    transport = c.eval("string (.Q.hinfo .z.w)`t")         # ask the server which transport this uses
    print(ctx.read(transport, 0, l.CHAR, ctx.info(transport).len))  # info gives the length; read copies the chars
```

On shared memory this prints `b"shm"`.

### Values and buffers

| Operation | Python result or input |
| --- | --- |
| `ctx.atom(type, value)` | Numeric or boolean scalar, one character byte, GUID bytes or `uuid.UUID`, or a symbol name |
| `ctx.unbox(v, type)` | Numeric or boolean scalar, or `bytes` for character, GUID and symbol |
| `ctx.array(type, data, attr=l.NONE)` | Copies a compatible contiguous buffer or sequence |
| `ctx.span(v, type)` | Read-only `memoryview` retaining the value |
| `ctx.span(v, type, owned=True)` | `l.Lease`, retiring an eligible value |
| `ctx.read(v, off, type, len, out=None)` | `bytes`, a list of symbol `bytes`, or the supplied writable buffer |
| `ctx.fill(type, len, attr, fn)` | Calls `fn` with a writable memoryview |
| `ctx.table(fields, keys=0)` | Accepts a dictionary or iterable of `(name, column)` pairs |
| `ctx.build(l.Spec(type, attr, mode, len))` | Writer with read-only `grain` and `type` |
| `ctx.dumps(v, wire=l.AUTO)` | `l.Val` containing bytes |
| `ctx.loads(data)` | Value decoded from bytes or a buffer |

`l.Spec` defaults to `attr=l.NONE`, `mode=l.FIXED` and `len=0`.

- `array`, `enums` and `Writer.write` accept raw bytes or buffers with
  a compatible native element format. Signed integer formats of matching
  width are accepted. The byte count must contain whole elements.
- A mismatched buffer format raises `l.TypeMismatch`.
- A strided or Fortran-order (non-contiguous) buffer raises
  `BufferError` "buffer is not C-contiguous". Pass
  `np.ascontiguousarray(a)`. An exporter's own refusal, such as
  CPython's for a read-only `out`, is raised unchanged.
- Sequences are gathered into temporary storage. A scalar outside its
  element range raises `OverflowError`. An incompatible object can raise
  `TypeError`.
- Symbols take a sequence of names. Use `str` or `bytes` for each name.
- A symbol `read` rejects `out` with `l.ArgError`. For other types,
  `out` must be writable and large enough.

An outstanding borrowed view holds its value even after `ctx.drop(v)`.
`stop()` closes the context to further operations immediately. A live
view can defer release of the **whole context's memory**. Release views
promptly, preferably on the owner thread.

### Exceptions and callbacks

`l.Error` exposes `.status`, `.message` and `.message_bytes`. Its string
form includes the status name and any message, such as
`L_TIMEOUT: no message within ms`.

The [status table](#status-codes) lists every subclass. Several also
inherit a built-in exception.

| SDK exception | Built-in base |
| --- | --- |
| `l.ArgError` | `ValueError` |
| `l.TypeMismatch` | `TypeError` |
| `l.RangeError` | `IndexError` |
| `l.Missing` | `KeyError` |
| `l.Unsupported` | `NotImplementedError` |
| `l.Again` | `BlockingIOError` |
| `l.Timeout` | `TimeoutError` |
| `l.Closed` | `ConnectionError` |
| `l.IOFailure` | `OSError` |

| Exception raised by `fill` or `pfor` callback | Result |
| --- | --- |
| `l.Error` | Preserves status and diagnostic |
| Other `Exception` | `l.CallbackError`, with the original exception as `__cause__` |
| Other `BaseException`, including `KeyboardInterrupt` | Propagates unchanged |

The owner releases the GIL around blocking connection and query
operations. Python callbacks reacquire it.

Constants omit C's `L_` prefix. `l.status_name(status)` returns the C
status spelling.

| Group | Classes |
| --- | --- |
| `IntEnum` | `Status`, `Type`, `Kind`, `Attr`, `Endpoint`, `Wire`, `Mode`, `Wait`, `BuildMode` |
| `IntFlag` | `StartFlag`, `ConnFlag`, `MetaFlag` |

### Optional conversions

The conversion functions operate on the same `l.Val` handles. Install
only the libraries you need.

```sh
python -m pip install 'numpy>=1.26' 'pyarrow>=16' 'pandas>=2' 'polars>=2'       # Install the optional conversion libraries
```

The wheel declares extras named `numpy`, `arrow`, `pandas` and `polars`.

| Destination | From L | Into L |
| --- | --- | --- |
| Python | `l.to_py(v)` | `l.from_py(ctx, obj)` |
| NumPy | `l.to_numpy(v)` | `l.from_numpy(ctx, obj)` |
| Arrow | `l.to_arrow(v)` | `l.from_arrow(ctx, obj)` |
| pandas | `l.to_pandas(v)` | `l.from_pandas(ctx, obj)` |
| Polars | `l.to_polars(v)` | `l.from_polars(ctx, obj)` |

`c.query(src, *args, format=None)` checks `format` before running the
query. With arguments or a callable `l.Val`, it calls the target after
converting the arguments with `from_py`. Otherwise it evaluates source.
It converts the result with `to_py` or the requested converter.

```python
import l                                              # the L SDK

with l.start(l.EMBED) as ctx, ctx.open(l.HOST) as c:  # embedded L and its in-process connection
    x = l.from_py(ctx, 7)                             # a Python int becomes a long atom
    assert l.to_py(x) == 7                            # and back to a Python int
    assert c.query(c.eval("{x*y}"), x, 6) == 42       # calls the lambda on converted args
```

`format` accepts `None`, `"numpy"`, `"arrow"`, `"pandas"` or `"polars"`.
An unsupported format raises `ValueError`.

NumPy is also used by conversions involving ordinary Python objects.
On the way out these are most non-symbol vectors and the temporal atoms, on
the way in only NumPy scalars, `bytearray` and `memoryview`.

#### Convert a table

The following example exercises each installed conversion library.

```python
import l                                                 # the L SDK
from importlib.util import find_spec                     # run each conversion only if it is installed

with l.start() as ctx:                                   # a client context, stopped at the block's end
    t = ctx.table({"size": ctx.array(l.I64, [10, 32])})  # a one-column table of longs
    if find_spec("numpy"):                               # NumPy is installed
        a = l.to_numpy(t)["size"]                        # a table becomes a dict of NumPy columns
        assert not a.flags.writeable                     # read-only: L values are immutable
        assert ctx.info(l.from_numpy(ctx, a)).len == 2   # and back into an L vector of 2
        if find_spec("pyarrow"):                         # Arrow is installed
            assert ctx.info(l.from_arrow(ctx, l.to_arrow(t))).len == 2  # to an Arrow table and back
            if find_spec("pandas"):                      # pandas is installed
                assert ctx.info(l.from_pandas(ctx, l.to_pandas(t))).len == 2  # to a DataFrame and back
            if find_spec("polars"):                      # Polars is installed
                assert ctx.info(l.from_polars(ctx, l.to_polars(t))).len == 2  # to a Polars frame and back
```

#### Python object mapping

lPy converts differently, `None` and `bytes` for example: see
[its own table](../ffi/python/lpy/README.md#ownership-and-types).

| Python input | `from_py` result |
| --- | --- |
| `l.Val` | Same handle |
| `bool`, `int`, `float` | Boolean, 64-bit integer, 64-bit float |
| `str` | UTF-8 character vector |
| `l.Sym("x")`, `bytes` | Symbol atom |
| `datetime`, `date`, `timedelta`, `time` | Timestamp, date, timespan, time |
| `uuid.UUID` | GUID |
| NumPy scalar | Atom derived from its dtype |
| List or tuple of one scalar type | Typed vector |
| Other list or tuple | General list |
| Nonempty dictionary of arrays or frame-library columns | Table. Scalars and whole frames as values make a dictionary |
| Other dictionary | Dictionary with string keys converted to symbols |
| `bytearray`, `memoryview`, NumPy array | NumPy conversion |
| Arrow, pandas or Polars object | Corresponding `from_*` conversion |
| `None` | `TypeError`. The SDK has no generic-null constructor. |

An aware `datetime` is converted to UTC. A `time` with
a part of a millisecond raises `ValueError`: send a `timedelta`. pandas'
`Timestamp` and `Timedelta` keep their nanoseconds.

| L value | `to_py` result |
| --- | --- |
| Numeric or boolean atom | Python scalar |
| Character atom or vector | `str` |
| Symbol atom | `str`, or `bytes` for a non-UTF-8 name |
| Symbol or enum vector | List of resolved names |
| GUID atom or vector | `uuid.UUID` or a list of UUIDs |
| Temporal atom | NumPy temporal scalar |
| Other ordinary vector | Read-only NumPy array |
| General list | List |
| Dictionary | `dict`. If its values are a table, each value is a row as a `dict`. If its keys are a table, each key is the tuple of a row's values |
| Plain table | Dictionary of columns |
| Keyed table | `(keys, values)` pair of dictionaries |
| Generic null or function | `None` |
| Enum atom | Original `l.Val` |

`datetime=True` requests Python temporal objects for temporal atoms
and vectors. Nanoseconds are floored to microseconds. `NaT` becomes
`None`. Values beyond Python's temporal range can remain integers.

#### Column types

| L | NumPy | Arrow and Arrow-backed columns |
| --- | --- | --- |
| Boolean | `bool` | `bool` |
| Byte | `uint8` | `uint8` |
| Short, int, long | `int16`, `int32`, `int64` | Same widths |
| Real, float | `float32`, `float64` | Same widths |
| GUID | `object` containing `uuid.UUID` | `l.guid` over fixed-size binary of width 16 |
| Character | `S1` | `l.char` over `uint8` |
| Symbol | `object` | Large string or large binary for non-UTF-8 names |
| Enum | `object` containing names | Dictionary array |
| Timestamp | `datetime64[ns]` | `timestamp[ns]` |
| Month | `datetime64[M]` | `l.month` over `int32` |
| Date | `datetime64[D]` | `date32` |
| Datetime | `datetime64[ms]`, output only | `l.datetime` over `float64` |
| Timespan | `timedelta64[ns]` | `duration[ns]` |
| Minute | `timedelta64[m]` | `l.minute` over `int32` |
| Second | `timedelta64[s]` | `l.second` over `int32` |
| Time | `timedelta64[ms]` | `l.time` over `int32` |

The `l.*` Arrow extension types preserve L's native representation.
The frame converters use these types for columns without an exact
Arrow equivalent.

#### Within these limits

- A table that the SDK builds never has a repeated column name: `a`, `a`,
  `a` become `a`, `a1`, `a2`. L code can make one all the same. A Python
  dict or an Arrow table then holds only the last of the columns that share
  a name, and a value column can hide a key column.
- `to_py` and `to_numpy` keep keyed tables as separate key and value
  mappings.
- `to_arrow` writes the names of the key columns into the schema metadata
  under `b"l.keys"`, as JSON. `from_arrow` makes a keyed table while those
  are still the first columns, in that order. After a select, a drop or a
  reorder that changes them it makes a plain table. A file from an older
  version holds only their number, which `from_arrow` still follows, so
  keep the key columns of such a file first. An older version can't read
  these names: its `from_arrow` raises `ValueError` for a keyed table from
  this one. Write `0!t` for such a reader.
- `to_pandas` indexes a keyed table by its key columns. On input, a
  named index supplies key columns. An unnamed index is discarded.
- `to_polars` puts key columns first but loses the key count. The
  resulting table comes back plain.
- An enum vector exported as an Arrow dictionary array comes back as
  symbols. The original domain and codes are lost.
- Arrow treats every floating-point NaN as null. On return, the value
  has L's float-null representation. Other NaN bit patterns are lost.
- Integer null sentinels, empty symbols and zero GUIDs use the applicable
  Arrow null representation. Temporal nulls become `NaT` in NumPy.
  Ordinary NumPy numeric arrays retain their native null values.
- Temporal conversion shifts the epoch between 2000 and 1970. Nulls and
  infinities are preserved. On the way out, values past the destination's
  range stop at its ends, but a datetime above the range of `datetime64[ms]`
  becomes `NaT`. On the way in, a date or time that L cannot hold exactly
  raises `ValueError`. NumPy's `timedelta64` in minutes, seconds or
  milliseconds becomes L's 32-bit minute, second or time: cast longer ones to
  `timedelta64[ns]`. An Arrow duration of any unit and a `time64` become
  timespans.
- In a list column, Arrow has one type for all items. Numbers of several
  types take the widest. Tables or dictionaries of different columns, a vector
  beside a single value, and a keyed table raise `TypeError` or `ValueError`.
- A NumPy array must be one-dimensional. Other dimensions raise
  `ValueError`.
- `int8` widens to short, `uint16` to int and `uint32` and `uint64` to
  long. A `uint64` above `2**63 - 1` raises `ValueError`.
- Masked values become nulls where the destination type supports them.
  A boolean column containing nulls raises `ValueError`.
- A timezone-bearing Arrow timestamp raises `ValueError`.
- A unitless `datetime64` or `timedelta64`, or a `timedelta64` in months
  or years, raises `TypeError`.
- Other supported temporal units are scaled. String and binary
  columns convert to symbols, which L keeps for the life of the process. A
  dictionary column converts as its values do, and a list column becomes a
  general list. Fixed-size binary of width 16 converts to GUIDs.
- Values inside of others keep their types in both directions. A table in a
  general list is an Arrow list of structs, and comes back as a table, also one
  without rows. A dictionary with symbols as keys is a struct, and a struct
  column comes in as one dictionary for each row. An Arrow map becomes a
  dictionary.
- What Arrow can't hold raises an error: a keyed table inside of a list, a
  dictionary with other keys than symbols (`TypeError`), and a list of both
  vectors and single values (`ValueError`). Coming in, a null in place of a
  whole list, struct or map raises `ValueError`, and a union `TypeError`.

#### Where conversion copies

| Operation | Storage behavior |
| --- | --- |
| `np.frombuffer` on a borrowed span | Reads the original storage |
| `to_numpy` on compatible raw boolean, byte, integer, float, character and timespan vectors | Read-only view retaining the source |
| Arrow-compatible raw numeric, byte, GUID, character, timespan and extension storage | Can share the original data buffer |
| Arrow boolean | Packs bytes into bits |
| Arrow nulls | Builds a validity bitmap when needed |
| Symbol conversion | Builds names or string buffers |
| NumPy GUID conversion | Builds UUID objects |
| Epoch change, unit change or widening | Rewrites the elements |
| Stored vector | Uses `read` to decode. Stored symbol conversion uses at most eight read windows. |
| Input vector | L copies into its own storage. Rewriting elements can require another copy. |

pandas uses `ArrowDtype` columns. Polars imports the Arrow result with
rechunking disabled. Conversions that change representation can still
allocate.

For direct buffer access with NumPy, `np.frombuffer(ctx.span(v, l.F64),
np.float64)` borrows a compatible vector. The resulting array keeps the
underlying view alive.

### Calling Python from L

Use [lPy](../ffi/python/lpy/README.md) for calls in both directions
within one process. It is a
[compiled wheel of its own](../ffi/python/lpy/SETUP.md), one
for each platform and CPython version from 3.10 to 3.14. Start with `from lpy import l`, or call
`lpy.attach(ctx)` on an existing embedded context before accessing
lPy's lazy attributes. The context's owner handles shutdown. An editor can
[debug L](../ffi/python/lpy/README.md#debugging) in such a process: an
embedded L opens its debug port with `.dbg.listen`.

An lPy call from Python holds the GIL while L runs. Do not make L wait
for another thread of the same process that needs the GIL.

## Export a plugin

A plugin runs on the thread that called it. This sounds obvious until
the same function is called simultaneously by several workers and you
discover what you put in a static variable.

Use the public `l.h` ABI for native plugins. The host lends the callback
a context and its argument handles for the duration of the call.

| Purpose | C declaration | Rust declaration |
| --- | --- | --- |
| Report the compiled ABI, once per module | `L_ABI()` | `l::abi!()` |
| Export a function | `L_PLUGIN(keep)` | `l::plugin!(keep, handler)` |

For a Rust plugin, set `default-features = false` on the `l-native`
dependency. The host supplies the SDK symbols at load time.

Bind the example entry point in L with `` `:./my_plugin 2:(`keep;1) ``.
The host resolves `l_plugin_keep` and checks `l_abi`. A plugin built for an
earlier ABI gives `ffi:abi-version`: build it again with this `l.h`. One built
for a later ABI gives `upgrade`: take a newer release of L.

- The number after the name is the arity, the number of arguments. With a
  positive one the plugin sees each argument as a plain vector: L decompresses
  a column when `l_span` first asks for its lanes, or when many reads of it add
  up, and refuses a column that is too large for that with `'x4` before the
  call. With a negative one, such as
  `-1`, a compressed vector arrives as it is, with the flag `L_STORED`: read it
  with `l_read`.
- For large columns, take a negative arity and read a few thousand lanes at a
  time: then the whole column never has to fit in memory.
- Restart L after installing a new version of a plugin.
- A plugin in the L executable can open `L_HOST` and `L_WATCH`, but no
  connection to another process: `L_UNSUPPORTED`.
- Release only handles you own. To return an argument, acquire an owned
  handle with `keep`.
- A successful callback transfers the output to L.
- A failed C callback returns a status and may write a bounded `l_err`.
- Rust handlers return `Result<Val<'ctx>>`. An unwinding panic becomes
  a callback failure.
- Catch C++ exceptions before crossing the C boundary.
- A plugin can't be written in Python, but L in a Python process loads those
  in C and Rust.

The embedding provider makes its SDK symbols visible when binding a
native plugin. The plugin resolves them from that provider.

### Plugin execution limits

L runs a plugin's function on several threads at once if the L code calls it
from `peach`, the parallel each, and L has worker threads (`-s 8` on the
command line gives it eight). The table says what works there.

| Operation | Behavior |
| --- | --- |
| Calls that make and read values | Work on every thread |
| `l_eval` and `l_call` on `L_HOST` while `peach` runs on several threads | `L_THREAD` on every one of them, the main thread too, also for a connection that was opened before |
| `l_eval` and `l_call` on `L_HOST` otherwise | Work, on the thread that called the plugin |
| `l_open` with an IPC endpoint, in the L executable | `L_UNSUPPORTED`. `L_WATCH` opens, and L's own loop calls it. |
| `l_start`, `l_stop`, `l_send`, `l_recv` and `l_sock` in the L executable | `L_UNSUPPORTED`, whatever the arguments are. `l_sock` works on a watch. |
| `l_stop` of the context that L lent, in a process with `libembedl` | `L_THREAD` |
| `l_span` with `owned`, on an argument that L lent | `L_COPY` |

To reach another process from a plugin in the L executable, let L do it:
`l_eval` can run L code that opens a connection.

See [03_plugin.c](../ffi/c/examples/03_plugin.c) for a complete C
plugin with its build lines, and [plugin.rs](../ffi/rust/examples/plugin.rs)
for the same one in Rust, with its
[build steps](../ffi/rust/README.md#write-a-plugin).
[03_plugin.q](../ffi/c/examples/03_plugin.q) loads and checks either.

## USDT probes

A probe is a point in L where a tracer can look while your program runs, with
nothing rebuilt or restarted. The provider is `l`. `libl` has the four probes
marked "both"; `libembedl` has them all, since L itself runs there.

| Probe | Fires when | Arguments, in order | Library |
| --- | --- | --- | --- |
| `l:sdk__call__start` | A call of the next table begins | `kind`: which call; `n`: its size or option, by kind | both |
| `l:sdk__call__done` | It ends, on the same thread | `kind`, `n`: the start's; `status`: an l_status, 0 for success; kinds 14, 15 and 17 give 1 for any failure, 16 and 18 always 0 | both |
| `l:sdk__reply` | An answer has arrived over IPC | `how`: which way, see below; `bytes`; `x`: see below | both |
| `l:heap__grow` | L takes memory from the system for values, or gives a large block back | `bytes`: negative if given back; `total`: bytes held after it; `kind`: 0 many small values, 1 one large block; `qstack`: text, the word client in libl; `addr`: the block's address | both |
| `l:eval__start` | A script line, message or timer tick is evaluated. Not an l_eval or l_call | `text`; `handle`: the client's, or 0; `kind`: 0 sync, 1 async, 2 script, 3 console, 4 HTTP, 5 timer; `head`: text, the function a message calls; `msg`: an L value | embedded |
| `l:eval__done` | It ends | `text`; `dur_ns`; `handle`; `kind`: -1 if it began before the trace; `head` | embedded |
| `l:function__entry` | A function written in q begins | `name`: text; `ns`: text, its namespace, empty for the root; `arity`; `flags`: 2 L's own, 4 a run of an adverb; `argv`: address of its arguments, or 0 | embedded |
| `l:function__return` | It returns or raises | `name`; `dur_ns`; `ret_type`: the L type, -32768 for no result; `flags`: also 1 if it raised; `result`: an L value, or 0 | embedded |
| `l:load__start` | A script or directory is loaded | `path`: text | embedded |
| `l:load__done` | The load ends | `path`; `dur_ns`; `is_err`: 1 if it raised | embedded |
| `l:read__start` | L opens a data file | `path`: text | embedded |
| `l:read__done` | The file is mapped, copied or parsed | `path`; `dur_ns`; `is_err`: 1 if it raised; `qstack`: text | embedded |
| `l:decode__start` | A compressed vector is unpacked | `codec`: text; `total`: its length; `first`, `count`: the lanes wanted; `type`: the L type | embedded |
| `l:decode__done` | The lanes are written | `codec`; `dur_ns`; `count`; `total`; `qstack`: text | embedded |
| `l:task__start` | A thread begins its share of parallel work | `slot`: 0 for the main thread; `lo`, `hi`: the share, from lo to before hi | embedded |
| `l:task__done` | The share is done | `slot`; `dur_ns`; `lanes`: hi - lo | embedded |
| `l:lock__wait__start` | A thread finds a lock of L taken | `lock_name`: text; `lock_id`: 1 to 11 | embedded |
| `l:lock__wait__done` | It has the lock | `lock_name`; `dur_ns`; `lock_id`; `qstack`: text | embedded |
| `l:bang__start` | An internal operation, -N! in q, begins | `n`: N; `text`: its argument; `x`: the same as an L value, or 0 | embedded |
| `l:bang__done` | It ends | `n`; `dur_ns`; `is_err`: 1 if it raised | embedded |
| `l:conn__open` | L itself opens or accepts a connection. Not l_open | `peer`: text; `handle`; `transport`: 0 TCP, 1 Unix, 2 shared memory, 3 RDMA; `flags`: 1 dialled, 2 for one query; `user`: text | embedded |
| `l:conn__close` | It ends | `peer`; `dur_ns`: its life; `handle`; `transport`; `why`: 0 closed here, 1 its one query is done, 2 the link died | embedded |
| `l:error` | L raises an error, also one that is caught | `text`; `qstack`: text | embedded |
| `l:mark` | q code calls .dbg.probe, .dbg.tick or .dbg.tock | `name`: text; `val_str`: the value as text; `kind`: 0, 1, 2 in that order; `x`: an L value, or 0 | embedded |

`dur_ns` is in nanoseconds, nested work included; 0 if the work began before
the trace. A text is an address, good only while the probe runs: read it with
`str()`. An unused argument reads 0. The `sdk__` probes carry numbers only;
texts can hold source, names and paths. Other `l` probes in `libembedl` are for
L's own tests and change without notice.

| `kind` | Call | `n` |
| --- | --- | --- |
| 0, 1 | `l_start`, `l_stop` | The mode: 0 client, 1 embedded; -1 for bad options |
| 2, 3 | `l_open`, `l_close` | The endpoint, `L_HOST` (0) to `L_WATCH` (6); -1 for bad options |
| 4 | `l_eval` | Bytes of source |
| 5, 6 | `l_call`, `l_send` | Number of arguments |
| 7 | `l_recv` | The wait in ms; 0 and -1 for no limit, -2 for a poll |
| 8, 9 | `l_dumps`, `l_loads` | The wire format, an `l_wire`; bytes of the frame |
| 10, 11, 12 | `l_read`, `l_write`, `l_pfor` | Lanes |
| 13, 14 | A plugin's callback; the bind of a library | Arguments; the arity asked for |
| 15 to 18 | An embedded start: platform, workers, builtins, startup script | 0 |

| `how` | What happened | `bytes` | `x` |
| --- | --- | --- | --- |
| 0 | The answer was unpacked into new memory | The frame | 0 |
| 1 | The answer is read where it arrived | Its lanes | Its L type |
| 2 | A column of the answer is a file of the server, mapped (Linux). One event for each, then `how` 1 for the whole | The file, in whole pages | Its L type |
| 3 | On an L server only: an answer was offered as such files | Its lanes | The columns, or 0 if the offer failed |

**What no probe tells.** 19 of the 32 calls have no probe: keep, drop, info,
item, atom, unbox, array, fill, span, list, dict, parts, table, field, enums,
build, seal, abort and sock. Eight more check their arguments and thread before
`sdk__call__start`, so such a refusal fires nothing: stop, close, read, write,
pfor, dumps, loads and recv. No argument has the bytes sent, or in `libl` the
text of an error.

**Cost.** Untraced, an `sdk__` probe is one `nop`: its arguments are at hand.
The others test a counter first. Traced, an event costs about 0.6 microseconds.

**Platforms.** Linux x86-64, and a development build of L on macOS (Apple
silicon), where dtrace writes `sdk-call-start` for `sdk__call__start`. The
[tracing guide](guides/Tracing.md) has longer examples, also for
plugins, SQL (more probes, provider `lsql`) and lPy (provider `lpy`).

**Recipes.** For Linux, as root, with ABI 5 and
[bpftrace](https://github.com/bpftrace/bpftrace) 0.23.3 or later. Start with this
block and your process id. It finds the library in the process, packed or not:

```sh
pid=1234
at=$(sudo awk '/lib(embed)?l\.so/ { k = /memfd:/; if (!a[k]) a[k] = $1 }
  END { print a[1] ? a[1] : a[0] }' /proc/$pid/maps)
lib=/proc/$pid/map_files/$at
trace() { sudo timeout -s INT "$1" bpftrace -p "$pid" --no-warnings \
  -e "$(sed "s|L_BIN|$lib|g")"; }
```

**Slow calls** over 10 ms, with an `l_eval`'s source. Not seen: calls without a
probe, and the end of a long source.
```sh
trace 10 <<'BT'
uprobe:L_BIN:l_eval { @src[tid, @d[tid] + 1] = str(arg1, arg2 + 1); }
usdt:L_BIN:l:sdk__call__start { @d[tid]++; @t[tid, @d[tid]] = nsecs; }
usdt:L_BIN:l:sdk__call__done /@d[tid] > 0/ {
  $ms = (nsecs - @t[tid, @d[tid]]) / 1000000;
  if ($ms >= 10) {
    printf("%5ld ms  kind %2ld  n %-7ld status %2ld  %s\n", $ms, arg0, arg1,
      arg2, arg0 == 4 ? @src[tid, @d[tid]] : ""); }
  @d[tid]--;
}
END { clear(@d); clear(@t); clear(@src); }
BT
```
```text
   50 ms  kind  4  n 17      status  0  system"sleep .05"
```

**Errors by function** with status, and the text of an `l_eval`, `l_send`,
`l_call` or `l_read`. Not seen: the text of other calls, or if `err` was NULL.
```sh
trace 10 <<'BT'
uprobe:L_BIN:l_eval, uprobe:L_BIN:l_call { @e[tid] = arg4; }
uprobe:L_BIN:l_send { @e[tid] = arg5; }
uprobe:L_BIN:l_read { @e[tid] = *(uint64 *)(reg("sp") + 8); }
uretprobe:L_BIN:l_* {
  $s = (int32)retval; $e = @e[tid]; $t = "";
  if ($s && $e) { $t = str($e + 8, *(uint64 *)$e + 1); }
  if ($s) { @errors[func, $s, $t] = count(); }
  delete(@e, tid);
}
END { clear(@e); }
BT
```
```text
@errors[l_read, 2, vector type mismatch]: 97
@errors[l_eval, 13, nosuch]: 97
@errors[l_eval, 13, type]: 97
@errors[l_call, 13, nocall]: 97
@errors[l_send, 1, invalid named call]: 97
```

**Bytes sent and received** as count, average, total: sent by system call,
received by `how`. Not seen: what `L_LOCAL` or `L_SHM` sends through shared
memory, and the login of `l_open`.
```sh
trace 10 <<'BT'
usdt:L_BIN:l:sdk__call__start { @in[tid] = arg0 >= 4 && arg0 <= 6; }
usdt:L_BIN:l:sdk__call__done { @in[tid] = false; }
tracepoint:syscalls:sys_exit_sendto /@in[tid] && args.ret > 0/ {
  @sent = stats(args.ret); }
usdt:L_BIN:l:sdk__reply { @received[arg0] = stats(arg1); }
END { clear(@in); }
BT
```
```text
@received[0]: { .count = 576, .average = 26, .total = 15264 }
@sent: { .count = 563, .average = 1359, .total = 765505 }
```

**Handles not released** of those made in 5 seconds, by the function that made
them. A number that grows with the time is a leak. Not seen: older handles,
writers, and that `l_span` took a value over (it counts as held).
```sh
trace 10 <<'BT'
config = { print_maps_on_exit = false; }
uprobe:L_BIN:l_seal { @out[tid, reg("sp") + 8] = arg1; }
uprobe:L_BIN:l_keep, uprobe:L_BIN:l_array, uprobe:L_BIN:l_recv,
uprobe:L_BIN:l_parts { @out[tid, reg("sp") + 8] = arg2; }
uprobe:L_BIN:l_parts { @two[tid] = arg3; }
uprobe:L_BIN:l_item, uprobe:L_BIN:l_atom, uprobe:L_BIN:l_list,
uprobe:L_BIN:l_dict, uprobe:L_BIN:l_dumps, uprobe:L_BIN:l_loads,
uprobe:L_BIN:l_eval, uprobe:L_BIN:l_call { @out[tid, reg("sp") + 8] = arg3; }
uprobe:L_BIN:l_field, uprobe:L_BIN:l_table { @out[tid, reg("sp") + 8] = arg4; }
uprobe:L_BIN:l_fill, uprobe:L_BIN:l_enums {
  @out[tid, reg("sp") + 8] = *(uint64 *)(reg("sp") + 8);
}
uretprobe:L_BIN:l_* /has_key(@out, (tid, reg("sp")))/ {
  $v = *(uint64 *)@out[tid, reg("sp")];
  if ((int32)retval == 0 && $v) { @live[$v] = func; @held[func]++;
    if (@two[tid]) { @live[*(uint64 *)@two[tid]] = func; @held[func]++; } }
  delete(@out, (tid, reg("sp"))); @two[tid] = 0; }
uprobe:L_BIN:l_drop /has_key(@live, arg1)/ {
  @held[@live[arg1]]--; delete(@live, arg1); }
interval:s:5 { print(@held); exit(); }
BT
```
```text
@held[l_eval]: 0
@held[l_call]: 0
@held[l_item]: 69
@held[l_fill]: 69
```

**Time in L against time in the host** in microseconds by thread. Not seen
apart: the wait for a server and your callbacks count as L, calls without a
probe as host.
```sh
trace 10 <<'BT'
usdt:L_BIN:l:sdk__call__start {
  if (@d[tid] == 0) { @t[tid] = nsecs;
    if (@end[tid]) { @host_us[tid] = sum((nsecs - @end[tid]) / 1000); } }
  @d[tid]++;
}
usdt:L_BIN:l:sdk__call__done /@d[tid] > 0/ {
  @d[tid]--; if (@d[tid] == 0) {
    @end[tid] = nsecs; @sdk_us[tid] = sum((nsecs - @t[tid]) / 1000); }
}
END { clear(@d); clear(@t); clear(@end); }
BT
```
```text
@host_us[1970668]: 1900942
@sdk_us[1970668]: 4850244
```

## Integration boundary

The installed SDK consists of `l.h`, the provider libraries and the
language bindings. The shared libraries export the 32 calls listed
[above](#the-32-calls).

L's other interfaces are internal to L and lPy and are not part of the
SDK. Use `l.h` for applications and SDK plugins.

## API: every call and every name

This section lists every public name in `l.h`: the 32 exported calls, the
header helpers and plugin entry points, every type and record, and every
constant and macro. Each entry says what the name does, who owns what it
returns, which errors it gives and which thread may use it, and has an
example. The [Rust](../ffi/rust/README.md#reference) and
[Python](../ffi/python/README.md#reference) references say the same of
their own names.

Every name here is part of ABI 5, the ABI of the first release, unless its
entry gives a later version.

Terms used below:

- **Owner**: the thread that called `l_start` for the context, or the
  thread that runs a plugin entry or a watch callback. A call that is owner
  only does nothing on another thread and returns `L_THREAD`.
- **Any thread**: the call may run on any thread while its value lives.
- **Yours**: an output that you must release: a value with `l_drop`, a
  connection with `l_close`, a writer with `l_seal` or `l_abort`. `l_stop`
  releases whatever a context still holds. Rust and Python release for you.
- **Lent**: an input that the call reads only while it runs. It stays
  yours.
- **Errors**: every call returns an `l_status`. On failure it writes up to
  `L_ERR_CAP` bytes of text into `err`, if `err` isn't NULL, and leaves the
  outputs as they were, except where the entry says otherwise. An entry
  lists the statuses that belong to the call. Any call can also return
  `L_ARG` for a NULL or stale handle, and a call that allocates can return
  `L_LIMIT`.

### Run the examples

Each C example defines `example`. Save this file as `frame.c` and the
example you want next to it as `example.c`. The frame starts L in the
process, opens a connection to it and prints any failure.

```c frame
#include <l.h>                                               // the C SDK
#include <math.h>                                            // NAN, for the null floats
#include <poll.h>                                            // poll, for l_sock
#include <stdio.h>                                           // printf
#include <stdlib.h>                                          // exit
#include <string.h>                                          // memcmp
#include <sys/wait.h>                                        // waitpid, for a fork
#include <unistd.h>                                          // pipe, read, write, fork
static l_ctx *ctx;                                           // the embedded context
static l_conn *host;                                         // its connection to L in this process
static l_err err;                                            // the text of the last failure
#define TRY(call) do { /* run a call; stop with its error */ \
    l_status rc_ = (call); /* L_OK is 0 */ \
    if (rc_ != L_OK) { printf("%s: %.*s\n", l_status_name(rc_), L_ERR_ARG(err)); exit(1); } \
} while (0)
static inline void show(l_val v) {                           // print a value as L writes it
    l_val text; l_slice s;                                   // L's text, and its bytes
    TRY(l_call(host, L_NAME(".Q.s1"), &v, 1, &text, &err));  // a char vector
    TRY(l_span(ctx, text, L_CHAR, &s, NULL, &err));          // lend its bytes
    printf("%.*s\n", (int)s.len, (const char *)s.data);      // they have no NUL
    TRY(l_drop(ctx, text));                                  // the bytes end here
}
static void example(void);                                   // the part that changes
int main(void) {                                             // what each example runs in
    l_opts start = L_EMBED_OPTS;                             // L in this process
    l_conn_opts here = L_HOST_OPTS;                          // a connection to it
    TRY(l_start(&start, &ctx, &err));                        // this thread is the owner
    TRY(l_open(ctx, &here, &host, &err));                    // queries go through host
    example();                                               // the example
    TRY(l_close(host));                                      // values would stay valid
    TRY(l_stop(ctx));                                        // releases what is left
    return 0;                                                // all calls succeeded
}
#include "example.c"                                         // the example's text
```

With `L_SDK` and `L_LIB_DIR` set as in [Set up](../README.md#set-up):

```sh
cc -std=c99 -I"$L_SDK/include" frame.c -L"$L_LIB_DIR" -lembedl -Wl,-rpath,"$L_LIB_DIR" -o example # Build the frame with the example in it
./example                                                                       # Run it
```

An example that opens an IPC connection needs the server of
[Start a server](#1-start-a-server) on port 5010.

### The 32 calls

#### Lifetimes: start, stop, open, close

##### `l_start`

```c signature
l_status l_start(const l_opts *opts, l_ctx **out, l_err *err);
```

Creates a context. A client context (`L_CLIENT`) makes values and talks to
other L processes. An embedded context (`L_EMBED`) also runs L in this
process, and needs `libembedl`.

- **Arguments**: `opts` is lent: begin with `L_CLIENT_OPTS` or
  `L_EMBED_OPTS` and set `workers`, `flags` and `home` for an embedded
  context only.
- **Returns**: the context in `*out`. It is yours until `l_stop`.
- **Errors**: `L_ARG` for a short `size`, an unknown mode or flag, or a
  client with embedded options. `L_UNSUPPORTED` for another `abi`, for
  `L_EMBED` with `libl`, and inside a plugin. `L_RANGE` for more than 32767
  workers. `L_BUSY` while an embedded context is live, `L_CLOSED` after it
  has stopped. `L_ENGINE` or `L_LIMIT` with L's text if L can't start: you
  can [start again](#start-options) then.
- **Thread**: any. The caller becomes the owner.
- **Rust** `Ctx::start`, **Python** `l.start`. Since ABI 5.

```c example
static void example(void) {                                        // a second, client context
    l_opts opts = L_CLIENT_OPTS;                                   // size, abi and mode are set
    l_ctx *client;                                                 // yours after L_OK
    TRY(l_start(&opts, &client, &err));                            // this thread owns it as well
    opts.workers = 4;                                              // only an embedded context has workers
    printf("%s\n", l_status_name(l_start(&opts, &client, &err)));  // client keeps its value
    TRY(l_stop(client));                                           // yours to stop
}
```
```text
L_ARG
```

##### `l_stop`

```c signature
l_status l_stop(l_ctx *ctx);
```

Ends a context and releases every value, connection and writer that it
still holds. Leases from `l_span` stay valid. Stopping an embedded context
ends L in this process for good.

- **Arguments**: `ctx`, which must not be used again after `L_OK`. Finish
  all reads and writes on other threads first.
- **Returns**: nothing besides the status.
- **Errors**: `L_ARG` for NULL. `L_THREAD` off the owner, and for a context
  that L lent to a callback or, under `libembedl`, to a plugin. `L_BUSY`
  while an `l_eval`, `l_call`, `l_fill`, `l_pfor` or `l_close` of this context
  runs and, for the embedded context, inside a watch callback.
  A `release` that `l_stop` runs may still use the context, but `l_stop`,
  `l_recv` on a watch and `l_open` of a watch are `L_BUSY` there.
  `L_UNSUPPORTED` in a plugin that the L executable loaded, whose context
  isn't yours either. After an error the context is still live. A second stop
  is undefined.
- **Thread**: owner only.
- **Rust** `Ctx::stop`, or drop the `Ctx`. **Python** `Ctx.stop`, or leave
  the `with` block. Since ABI 5.

```c example
static void example(void) {                       // stop releases the values too
    l_opts opts = L_CLIENT_OPTS;                  // a client needs no server to start
    l_ctx *client; int64_t n = 7;                 // the context, and a long
    l_val v;                                      // a value of that context
    TRY(l_start(&opts, &client, &err));           // yours
    TRY(l_atom(client, L_I64, &n, &v, &err));     // never dropped here
    TRY(l_stop(client));                          // v and client both end
    printf("%s\n", l_status_name(l_stop(NULL)));  // NULL is refused
}
```
```text
L_ARG
```

##### `l_open`

```c signature
l_status l_open(l_ctx *ctx, const l_conn_opts *opts, l_conn **out, l_err *err);
```

Opens a connection: to L in this process (`L_HOST`), to another L process
over TCP, a Unix socket or shared memory, or to L's event loop, which then
watches your descriptor (`L_WATCH`).

- **Arguments**: `opts` is lent: begin with the initializer of the
  endpoint, such as `L_HOST_OPTS` or `L_TCP_OPTS`, then set a login, waits
  or flags. A watch keeps `watch`, `arg` and `release` until it ends.
- **Returns**: the connection in `*out`. It is yours until `l_close` or
  `l_stop`.
- **Errors**: `L_ARG` for a field that the endpoint doesn't take.
  `L_UNSUPPORTED` for `L_HOST` or `L_WATCH` from a client, for `L_SHM`
  without a Linux peer that has mapped replies, for a wire format that the
  peer lacks, and for a connection to another process from a plugin in the L
  executable. `L_IO` if nobody listens or the name isn't found,
  `L_TIMEOUT` after `connect_ms`, `L_REMOTE` for a refused login or a
  socket of another user, `L_RANGE` for a socket path that is too long. A
  watch: `L_THREAD` off L's thread, `L_RANGE` for a descriptor of 1010 or
  more, `L_BUSY` for one that L already reads.
- **Thread**: owner only.
- **Rust** `Ctx::open`, **Python** `Ctx.open`. Since ABI 5.

```c example
static void example(void) {                                   // to another process and back
    l_conn_opts opts = L_TCP_OPTS(L_STR("127.0.0.1"), 5010);  // address, then port
    l_conn *far; l_val v;                                     // both yours after L_OK
    opts.connect_ms = 2000;                                   // give up after two seconds
    TRY(l_open(ctx, &opts, &far, &err));                      // connected and logged in
    TRY(l_eval(far, L_STR("1+2"), &v, &err));                 // runs on the server
    TRY(l_close(far));                                        // v lives on
    show(v);                                                  // 3
    TRY(l_drop(ctx, v));                                      // v belongs to ctx
}
```
```text
3
```

A child of `fork` closes the connections that it got, and opens its own:

```c example
static void example(void) {                                       // one connection, two processes
    l_opts mine = L_CLIENT_OPTS;                                  // an embedded L would not cross the fork
    l_conn_opts opts = L_TCP_OPTS(L_STR("127.0.0.1"), 5010);      // address, then port
    l_ctx *client; l_conn *far; l_val v; pid_t child;             // the context, its connection, an answer
    TRY(l_start(&mine, &client, &err));                           // needs no interpreter
    TRY(l_open(client, &opts, &far, &err));                       // opened before the fork
    fflush(stdout); child = fork();                               // the child would print our buffer again
    if (!child) {                                                 // in the child
        l_status s = l_eval(far, L_STR("1+2"), &v, &err);         // not its connection
        printf("child: %s\n", l_status_name(s));                  // L_CLOSED
        TRY(l_close(far));                                        // closes the child's copy only
        TRY(l_open(client, &opts, &far, &err));                   // one of its own
        TRY(l_eval(far, L_STR("1+2"), &v, &err));                 // works
        printf("child: %s\n", l_status_name(l_stop(client)));     // closes it and drops v
        fflush(stdout); _exit(0);                                 // without the exit functions of the parent
    }                                                             // the parent goes on
    waitpid(child, NULL, 0);                                      // the child has closed and ended
    TRY(l_eval(far, L_STR("2+3"), &v, &err));                     // the connection is as it was
    printf("parent: %s\n", l_status_name(l_stop(client)));        // frees v and far
}
```
```text
child: L_CLOSED
child: L_OK
parent: L_OK
```

##### `l_close`

```c signature
l_status l_close(l_conn *conn);
```

Closes a connection and frees its handle. The values it returned stay
valid. On a watch, it ends the watch: L closes the descriptor, unless
`L_KEEP_FD` is set, and calls `release` once.

- **Arguments**: `conn`, which must not be used again after `L_OK`. Close
  it once, also after an error has closed the socket.
- **Returns**: nothing besides the status.
- **Errors**: `L_ARG` for NULL. `L_THREAD` off the owner and `L_BUSY` in
  the watch's own callback: the connection stays open. A second close, or
  one after `l_stop`, is undefined.
- **Thread**: owner only.
- **Rust** `Conn::close`, or drop the `Conn`. **Python** `Conn.close`, or
  leave the `with` block. Since ABI 5.

```c example
static void example(void) {                       // a value outlives its connection
    l_conn_opts opts = L_HOST_OPTS;               // L in this process
    l_conn *conn; l_val v;                        // a connection and an answer
    TRY(l_open(ctx, &opts, &conn, &err));         // a second one to the same L
    TRY(l_eval(conn, L_STR("til 3"), &v, &err));  // v belongs to ctx
    TRY(l_close(conn));                           // conn is gone
    show(v);                                      // v is not
    TRY(l_drop(ctx, v));                          // release it
}
```
```text
0 1 2
```

#### Queries and messages

##### `l_eval`

```c signature
l_status l_eval(l_conn *conn, l_bytes source, l_val *out, l_err *err);
```

Runs a piece of L source and waits for its value.

- **Arguments**: `source` is lent: counted text without a NUL.
- **Returns**: the value in `*out`, which is yours.
- **Errors**: an error in L is `L_ENGINE` in this process (`'limit` is
  `L_LIMIT`) and `L_REMOTE` over IPC, with L's text in `err`. `L_ARG` for a
  NUL in the source. Over IPC, a reply that takes longer than `io_ms` is
  `L_TIMEOUT` and closes the connection. A lost connection is `L_CLOSED`
  or `L_IO`.
- **Thread**: owner only. On `L_HOST` and `L_WATCH` the owner must also be
  L's own thread: a `peach` worker gets `L_THREAD`.
- **Rust** `Conn::eval`, **Python** `Conn.eval`. Since ABI 5.

```c example
static void example(void) {                                  // an answer and an error
    l_val v; l_status s;                                     // the value, and a status to look at
    TRY(l_eval(host, L_STR("sum til 5"), &v, &err));         // runs in this process
    show(v);                                                 // 10
    s = l_eval(host, L_STR("1+`a"), &v, &err);               // L refuses to add a symbol
    printf("%s: %.*s\n", l_status_name(s), L_ERR_ARG(err));  // L's own text
    TRY(l_drop(ctx, v));                                     // still the first answer
}
```
```text
10
L_ENGINE: type
```

##### `l_call`

```c signature
l_status l_call(l_conn *conn, l_target target, const l_val *args, size_t len, l_val *out, l_err *err);
```

Applies a function to values and waits for the result. No text is built or
parsed, so an argument can be any value.

- **Arguments**: `target` is `L_NAME` with the name of a global function,
  or `L_FN` with a function value. `args` holds `len` values, at most
  eight. Everything is lent.
- **Returns**: the result in `*out`, which is yours.
- **Errors**: those of `l_eval`, and `L_ARG` for a target that has both
  `text` and `fn` or neither, or a name that isn't made of letters, digits,
  underscores and dots, such as `+`. `L_RANGE` for more than eight
  arguments. `L_TYPE` for a target that can't be applied, and over IPC for
  an argument that isn't data. `L_UNSUPPORTED` for `L_FN` over IPC.
- **Thread**: as `l_eval`.
- **Rust** `Conn::call`, **Python** `Conn.call`. Since ABI 5.

```c example
static void example(void) {                                               // by name, and by value
    double px[] = { 1.5, 2.5, 5 };                                        // three floats
    l_val v, top, half, r;                                                // argument, result, function, result
    TRY(l_array(ctx, L_SLICE(L_F64, px, 3), L_NONE, &v, &err));           // the argument
    TRY(l_call(host, L_NAME("max"), &v, 1, &top, &err));                  // max v
    TRY(l_eval(host, L_STR("{x%2}"), &half, &err));                       // a function value
    TRY(l_call(host, L_FN(half), &top, 1, &r, &err));                     // {x%2} max v
    show(r);                                                              // 2.5
    l_drop(ctx, v); l_drop(ctx, top); l_drop(ctx, half); l_drop(ctx, r);  // all four are yours
}
```
```text
2.5
```

##### `l_send`

```c signature
l_status l_send(l_conn *conn, l_bytes name, const l_val *args, size_t len, l_err *err);
```

Sends an asynchronous call to another L process. It returns when the
message is written. There is no reply, not even for an error in the call.

- **Arguments**: `name` is the function's name on the server, `args` holds
  up to eight values. Everything is lent.
- **Returns**: nothing besides the status.
- **Errors**: `L_UNSUPPORTED` on `L_HOST`, on a watch and inside a plugin.
  `L_ARG`, `L_RANGE` and `L_TYPE` as `l_call`, and `L_LIMIT` for a message
  that is too large: these leave the connection open. `L_TIMEOUT` when the
  peer takes no byte for `io_ms` (0: 30 s), and `L_IO` or `L_CLOSED` for a
  failed write: these close it.
- **Thread**: owner only.
- **Rust** `Conn::send`, **Python** `Conn.send`. Since ABI 5.

```c example
static void example(void) {                                      // set a global on the server
    l_conn_opts opts = L_LOCAL_OPTS(5010);                       // this machine, by port
    l_conn *far; l_val args[2], v;                               // name and value, then the answer
    l_bytes name = L_STR("sent"); int64_t n = 42;                // the two arguments' lanes
    TRY(l_open(ctx, &opts, &far, &err));                         // the server on port 5010
    TRY(l_atom(ctx, L_SYM, &name, &args[0], &err));              // `sent
    TRY(l_atom(ctx, L_I64, &n, &args[1], &err));                 // 42
    TRY(l_send(far, L_STR("set"), args, 2, &err));               // set[`sent;42], no reply
    TRY(l_eval(far, L_STR("sent"), &v, &err));                   // messages arrive in order
    show(v);                                                     // 42
    l_drop(ctx, v); l_drop(ctx, args[0]); l_drop(ctx, args[1]);  // ours again after send
    TRY(l_close(far));                                           // done with the server
}
```
```text
42
```

##### `l_recv`

```c signature
l_status l_recv(l_conn *conn, int32_t ms, l_val *out, l_err *err);
```

Receives one asynchronous message from another L process. On a watch of an
embedded context it runs L's event loop instead: one pass over every
descriptor that L reads, without timers.

- **Arguments**: `ms` is the longest wait: 0 and `L_WAIT_FOREVER` have no
  limit, `L_NO_WAIT` only looks.
- **Returns**: the message in `*out`, which is yours. On a watch `*out` is
  0, and `L_OK` means that some descriptor was ready.
- **Errors**: `L_AGAIN` if no whole message is there yet or a signal came,
  and `L_TIMEOUT` after `ms`: both keep the connection and any part of a
  message, so call again. `L_ARG` for another negative `ms`. `L_LIMIT` for
  a message that is too large. `L_CLOSED` or `L_IO` for a lost connection:
  the whole messages that L already had come first.
  `L_UNSUPPORTED` on `L_HOST`, inside a plugin, and on a watch while another
  call of its context runs. `L_BUSY` inside a watch callback, `L_CLOSED` on
  a watch that has ended. After a Ctrl-C with `L_SIGNALS`, `L_ENGINE` with the
  text `stop` on a watch. On an IPC connection that is `L_AGAIN`, and the next
  call that runs L code on `L_HOST` ends with `stop`.
- **Thread**: owner only.
- **Rust** `Conn::recv` and `Watch::recv`, **Python** `Conn.recv` and
  `Conn.pump`. Since ABI 5.

```c example
static void example(void) {                                              // the server sends a message back
    l_conn_opts opts = L_LOCAL_OPTS(5010);                               // sdk_echo is defined there
    l_conn *far; l_val v, back; int64_t n = 7;                           // what goes out and comes back
    TRY(l_open(ctx, &opts, &far, &err));                                 // connect
    printf("%s\n", l_status_name(l_recv(far, L_NO_WAIT, &back, &err)));  // nothing yet
    TRY(l_atom(ctx, L_I64, &n, &v, &err));                               // the long 7
    TRY(l_send(far, L_STR("sdk_echo"), &v, 1, &err));                    // it answers with a message
    TRY(l_recv(far, 5000, &back, &err));                                 // wait up to five seconds
    show(back);                                                          // 7
    l_drop(ctx, v); l_drop(ctx, back);                                   // both are yours
    TRY(l_close(far));                                                   // done
}
```
```text
L_AGAIN
7
```

##### `l_sock`

```c signature
l_status l_sock(l_conn *conn, int *out, l_err *err);
```

Lends the descriptor of an IPC connection, or of a watch, so that your own
event loop can wait until it is readable.

- **Arguments**: `conn`.
- **Returns**: the descriptor in `*out`. It is lent: wait on it, but don't
  read, write or close it. It ends with the connection, or with an error
  that closes the connection.
- **Errors**: `L_UNSUPPORTED` on `L_HOST`, and inside a plugin except on a
  watch. `L_CLOSED` once the connection or the watch has ended.
- **Thread**: owner only.
- **Rust** `Conn::sock`, **Python** `Conn.sock` and `Conn.fileno`. Since
  ABI 5.

Before you wait, call `l_recv` with `L_NO_WAIT`: a message may already have
been read from the socket.

```c example
static void example(void) {                                 // wait with poll, then receive
    l_conn_opts opts = L_LOCAL_OPTS(5010);                  // sdk_echo is defined there
    l_conn *far; l_val v, back; int64_t n = 8;              // a message each way
    struct pollfd wait = { -1, POLLIN, 0 };                 // what poll waits for
    TRY(l_open(ctx, &opts, &far, &err));                    // connect
    TRY(l_sock(far, &wait.fd, &err));                       // lent until l_close
    TRY(l_atom(ctx, L_I64, &n, &v, &err));                  // the long 8
    TRY(l_send(far, L_STR("sdk_echo"), &v, 1, &err));       // it answers with a message
    l_status s;                                             // of each try
    while ((s = l_recv(far, L_NO_WAIT, &back, &err)) == L_AGAIN)  // not whole yet
        poll(&wait, 1, 5000);                               // sleep until bytes arrive
    TRY(s);                                                 // back is set only for L_OK
    show(back);                                             // 8
    l_drop(ctx, v); l_drop(ctx, back);                      // both are yours
    TRY(l_close(far));                                      // the descriptor closes too
}
```
```text
8
```

#### Scalars and vectors

##### `l_keep`

```c signature
l_status l_keep(l_ctx *ctx, l_val val, l_val *out, l_err *err);
```

Makes a second handle to the same value. The data isn't copied.

- **Arguments**: `val` is lent.
- **Returns**: the new handle in `*out`. It is yours, apart from `val`:
  drop both.
- **Errors**: `L_ARG` for a stale handle or one of another context.
- **Thread**: owner only.
- **Rust** `Ctx::keep`, **Python** `Ctx.keep`. Since ABI 5.

A plugin keeps an argument in order to return it.

```c example
static void example(void) {                       // two handles, one value
    l_val v, twin;                                // each will be yours
    TRY(l_eval(host, L_STR("10 20"), &v, &err));  // the first handle
    TRY(l_keep(ctx, v, &twin, &err));             // the second
    TRY(l_drop(ctx, v));                          // the value stays
    show(twin);                                   // 10 20
    TRY(l_drop(ctx, twin));                       // now it goes
}
```
```text
10 20
```

##### `l_drop`

```c signature
l_status l_drop(l_ctx *ctx, l_val val);
```

Releases one handle. The value goes with its last handle.

- **Arguments**: `val`. 0, a handle that was dropped before and a plugin's
  own argument are all `L_OK` and do nothing.
- **Returns**: nothing besides the status.
- **Errors**: `L_ARG` for a value with a NULL `ctx`. `L_THREAD` off the
  owner: the value stays yours.
- **Thread**: owner only. 0 is `L_OK` on any thread.
- **Rust** drop the `Val`. **Python** `Ctx.drop`, or let the `Val` go.
  Since ABI 5.

```c example
static void example(void) {                                   // a dropped handle is stale
    l_val v = 0; l_meta m;                                    // 0 means no value
    TRY(l_drop(ctx, v));                                      // so an error path can drop it
    TRY(l_eval(host, L_STR("til 3"), &v, &err));              // yours
    TRY(l_drop(ctx, v));                                      // released
    TRY(l_drop(ctx, v));                                      // again: does nothing
    printf("%s\n", l_status_name(l_info(ctx, v, &m, &err)));  // other calls refuse it
}
```
```text
L_ARG
```

##### `l_info`

```c signature
l_status l_info(const l_ctx *ctx, l_val val, l_meta *out, l_err *err);
```

Describes a value: its kind, lane type, attribute, flags and length. It
reads no data.

- **Arguments**: `val` is lent.
- **Returns**: all fields of `*out`. `len` is 1 for an atom, the number of
  items, keys or rows for the other kinds, and 0 for a function.
- **Errors**: `L_ARG` for a stale handle.
- **Thread**: any.
- **Rust** `Val::info`, **Python** `Ctx.info`. Since ABI 5.

```c example
static void example(void) {                                              // look before you read
    l_val v; l_meta m;                                                   // a value and its description
    TRY(l_eval(host, L_STR("`s#1 2 3f"), &v, &err));                     // a sorted float vector
    TRY(l_info(ctx, v, &m, &err));                                       // fills every field
    printf("vector %d float %d ", m.kind == L_VECTOR, m.type == L_F64);  // kind and type
    printf("sorted %d len %d\n", m.attr == L_SORTED, (int)m.len);        // attribute and length
    TRY(l_drop(ctx, v));                                                 // release it
}
```
```text
vector 1 float 1 sorted 1 len 3
```

##### `l_atom`

```c signature
l_status l_atom(l_ctx *ctx, l_type type, const void *data, l_val *out, l_err *err);
```

Makes an atom from one lane of C data.

- **Arguments**: `data` points at one lane of `type` and is lent: an
  `int64_t` for `L_I64`, an `l_bytes` for `L_SYM`, 16 bytes for `L_GUID`.
- **Returns**: the atom in `*out`, which is yours.
- **Errors**: `L_TYPE` for `L_ANY` and `L_ENUM`. `L_ARG` for NULL `data`, a
  boolean other than 0 and 1, and a symbol with a NUL in it.
- **Thread**: owner only.
- **Rust** `Ctx::atom`, **Python** `Ctx.atom`. Since ABI 5.

```c example
static void example(void) {                           // a date and a symbol
    int32_t day = 9497; l_bytes name = L_STR("IBM");  // days since 2000.01.01
    l_val d, s;                                       // two atoms
    TRY(l_atom(ctx, L_DATE, &day, &d, &err));         // the lane is an int32_t
    TRY(l_atom(ctx, L_SYM, &name, &s, &err));         // the lane is an l_bytes
    show(d); show(s);                                 // 2026.01.01, then `IBM
    l_drop(ctx, d); l_drop(ctx, s);                   // both are yours
}
```
```text
2026.01.01
`IBM
```

##### `l_unbox`

```c signature
l_status l_unbox(const l_ctx *ctx, l_val atom, l_type type, void *out, l_err *err);
```

Copies the lane of an atom into your variable.

- **Arguments**: `atom` is lent. `type` must be exactly the atom's type:
  nothing is converted.
- **Returns**: the lane in `*out`. The bytes of a symbol belong to the atom
  and are valid until you drop it.
- **Errors**: `L_TYPE` for another type, for a value that isn't an atom,
  for the generic null `::` and for an enum atom.
- **Thread**: any.
- **Rust** `Val::unbox`, **Python** `Ctx.unbox`. Since ABI 5.

```c example
static void example(void) {                                           // the type must match
    l_val v; int64_t n; double x;                                     // an atom and two places for it
    TRY(l_eval(host, L_STR("6*7"), &v, &err));                        // a long
    TRY(l_unbox(ctx, v, L_I64, &n, &err));                            // the lane is an int64_t
    printf("%d\n", (int)n);                                           // 42
    printf("%s\n", l_status_name(l_unbox(ctx, v, L_F64, &x, &err)));  // no conversion
    TRY(l_drop(ctx, v));                                              // n is a copy
}
```
```text
42
L_TYPE
```

##### `l_array`

```c signature
l_status l_array(l_ctx *ctx, l_slice data, l_attr attr, l_val *out, l_err *err);
```

Makes a vector from a C array. The lanes are copied once.

- **Arguments**: `data` is lent: a type, a number of lanes and a pointer.
  `attr` is `L_NONE` or an attribute that the data satisfies.
- **Returns**: the vector in `*out`, which is yours.
- **Errors**: `L_TYPE` for `L_ANY` and `L_ENUM`. `L_ARG` for a NULL pointer
  with a length, a boolean other than 0 and 1, a symbol with a NUL, and an
  unknown attribute. `L_ENGINE` if the attribute doesn't hold. `L_LIMIT`
  for too many lanes.
- **Thread**: owner only.
- **Rust** `Ctx::array`, **Python** `Ctx.array`. Since ABI 5.

```c example
static void example(void) {                                        // floats, and symbols
    double px[] = { 1.5, 2.5 };                                    // two float lanes
    l_bytes id[] = { L_STR("a"), L_STR("b") };                     // two symbol lanes
    l_val p, s;                                                    // the vectors
    TRY(l_array(ctx, L_SLICE(L_F64, px, 2), L_SORTED, &p, &err));  // with `s#
    TRY(l_array(ctx, L_SLICE(L_SYM, id, 2), L_NONE, &s, &err));    // the names are copied
    show(p); show(s);                                              // as L writes them
    l_drop(ctx, p); l_drop(ctx, s);                                // both are yours
}
```
```text
`s#1.5 2.5
`a`b
```

##### `l_fill`

```c signature
l_status l_fill(l_ctx *ctx, l_type type, size_t len, l_attr attr, l_fill_fn fill, void *user, l_val *out, l_err *err);
```

Makes a vector whose lanes your function writes in place. Nothing is
copied.

- **Arguments**: `fill(data, len, user, err)` runs once, before `l_fill`
  returns, also for `len` 0. `data` points at `len` zeroed lanes that are
  lent to it until it returns: keep no pointer to them. `user` is passed
  through. `attr` is applied afterwards.
- **Returns**: the vector in `*out`, which is yours. If something fails
  after `fill` has run, `*out` is still set, without the attribute: drop
  it.
- **Errors**: the status that `fill` returns. `L_TYPE` for `L_SYM`, `L_ANY`
  and `L_ENUM`. `L_ARG` if `fill` wrote a boolean other than 0 and 1.
  `L_ENGINE` if the attribute doesn't hold.
- **Thread**: owner only. `fill` runs on the same thread and may make owner
  calls, except `l_stop`, which is `L_BUSY`.
- **Rust** `Ctx::fill`, **Python** `Ctx.fill`. Since ABI 5.

```c example
static l_status squares(void *data, size_t len, void *user, l_err *e) {                    // an l_fill_fn
    int64_t *lane = data; int64_t from = *(int64_t *)user;                                 // lanes to write, and our input
    for (size_t i = 0; i < len; i++) lane[i] = (from + (int64_t)i) * (from + (int64_t)i);  // in place
    (void)e;                                                                               // text for a failure
    return L_OK;                                                                           // another status fails l_fill
}
static void example(void) {                                                                // five longs, never copied
    int64_t from = 1; l_val v = 0;                                                         // 0 so that l_drop is safe
    TRY(l_fill(ctx, L_I64, 5, L_NONE, squares, &from, &v, &err));                          // squares has run
    show(v);                                                                               // 1 4 9 16 25
    TRY(l_drop(ctx, v));                                                                   // yours, even after an error in squares
}
```
```text
1 4 9 16 25
```

##### `l_span`

```c signature
l_status l_span(l_ctx *ctx, l_val vec, l_type type, l_slice *out, const l_lease **owned, l_err *err);
```

Gives you the lanes of a vector without a copy. With `owned` NULL it lends
them. Otherwise it takes them out of the context: the value ends and the
lanes are yours as a lease.

- **Arguments**: `vec` is lent, or given up if a transfer succeeds. `type`
  must be exactly the vector's type.
- **Returns**: the lanes in `*out`, read-only. Lent lanes are valid until
  `vec` is dropped. A lease in `*owned` is yours: call
  `lease->release(lease)` once, when no thread reads the lanes any more. It
  outlives the connection and the context.
- **Errors**: `L_TYPE` for another type or a value that isn't a vector.
  `L_COPY` if the lanes can't be lent: a symbol vector, or a stored
  (compressed) one. Use `l_read`. A transfer also gives `L_COPY` if the
  value is shared, small (under 1 MiB) or has another attribute than
  `L_SORTED`. After an error `vec` is still yours,
  and `*out` isn't written.
- **Thread**: any to lend, owner only to take. Any thread may release a
  lease.
- **Rust** `Val::span` and `Val::into_span`, **Python** `Ctx.span`. Since
  ABI 5.

```c example
static l_status zeros(void *data, size_t len, void *user, l_err *e) {  // l_fill clears the lanes
    (void)data; (void)len; (void)user; (void)e;                        // so there is nothing to write
    return L_OK;                                                       // publish them
}
static void example(void) {                                            // lend, then take
    l_val v; l_slice s; const l_lease *lease;                          // the vector, its lanes, their owner
    TRY(l_eval(host, L_STR("3 4 5"), &v, &err));                       // a long vector
    TRY(l_span(ctx, v, L_I64, &s, NULL, &err));                        // lent until l_drop
    printf("%d\n", (int)((const int64_t *)s.data)[2]);                 // 5
    TRY(l_drop(ctx, v));                                               // s.data is no longer valid
    TRY(l_fill(ctx, L_I64, 1 << 20, L_NONE, zeros, NULL, &v, &err));   // 8 MiB, only ours
    TRY(l_span(ctx, v, L_I64, NULL, &lease, &err));                    // v has ended
    printf("%d\n", (int)lease->span.len);                              // the lanes have not
    lease->release(lease);                                             // once, on any thread
}
```
```text
5
1048576
```

##### `l_read`

```c signature
l_status l_read(const l_ctx *ctx, l_val vec, size_t off, l_type type, size_t len, void *out, l_err *err);
```

Copies lanes of a vector into your memory, and decodes them if the vector
is stored (compressed). It works for every vector. With `L_ANY` it reads a
general list instead: see [below](#the-items-of-a-list).

- **Arguments**: `vec` is lent. `off` and `len` count lanes. `type` must be
  exactly the vector's type. `out` has room for `len` lanes, and may be
  NULL if `len` is 0.
- **Returns**: the lanes at `out`. Each lane of a symbol vector is an
  `l_bytes` whose bytes belong to the vector and are valid until you drop
  it.
- **Errors**: `L_TYPE` for another type or a value that isn't a vector.
  `L_RANGE` for lanes past the end. After an error, `out` may have changed.
  For a list, `L_COPY` if its items aren't in memory; `out` is then as it was.
- **Thread**: any.
- **Rust** `Val::read` and `Val::items`, **Python** `Ctx.read`, which
  refuses `L_ANY`: `l.to_py` reads lists this way. Since ABI 5.

```c example
static void example(void) {                                              // the last two symbols
    l_val v; l_bytes name[2];                                            // symbol lanes are l_bytes
    TRY(l_eval(host, L_STR("`IBM`MSFT`AAPL"), &v, &err));                // three symbols
    TRY(l_read(ctx, v, 1, L_SYM, 2, name, &err));                        // two lanes from lane 1
    for (int i = 0; i < 2; i++)                                          // their text has a length, no NUL
        printf("%.*s\n", (int)name[i].len, (const char *)name[i].data);  // before the drop
    TRY(l_drop(ctx, v));                                                 // the text ends here
}
```
```text
MSFT
AAPL
```

###### The items of a list

With the type `L_ANY`, `vec` is a general list
(`L_LIST`), `off` and `len` count its items, and `out` has room for `len`
records of type `l_elem`. The call makes no handles, so there is nothing to
drop but the list. `kind` and `type` are those that `l_info` gives for the
item, and they say what `as` holds:

| Item | `len` | `as` |
| --- | --- | --- |
| Atom, but not a symbol or GUID | 1 | Its value, in the member of its type: `i64` for a long, timestamp or timespan, `f64` for a float or datetime, `i32` for an int, month, date, minute, second or time, `f32`, `i16`, and `u8` for a boolean, byte or char |
| Symbol atom | Bytes of its name | `data`: the name, never NULL and not ended by a NUL |
| Vector that `l_span` lends, such as a string | Lanes | `data`: the lanes |
| GUID atom, `::`, symbol vector, stored (compressed) vector, or one that `l_span` can't lend for another reason | As `l_info` | `data` is NULL: use `l_item` |
| List, dictionary, table, function | As `l_info`, but `SIZE_MAX` for a table on disk, whose rows aren't counted | `data` is NULL: use `l_item` |

- Look at `kind` and `type` first. `as.data` is a pointer only for a vector or
  a symbol atom.
- A boolean vector is looked through at each read, to be sure that it holds
  only 0 and 1.
- Each pointer borrows the list. It is valid until you drop or give away the
  list, or its context ends. Copying a record copies the pointer only.
- If the list's items aren't in memory, as in a nested column that is mapped
  from disk, the call gives `L_COPY`: use `l_item` for each.
- An L from before this feature gives `L_TYPE` for every list: use `l_item`
  there too.

```c example
static void example(void) {                                              // the items of a list, with one handle
    l_val v; l_elem it[4];                                               // the list, a record for each item
    TRY(l_eval(host, L_STR("(42;`IBM;\"text\";1 2!3 4)"), &v, &err));    // four items
    TRY(l_read(ctx, v, 0, L_ANY, 4, it, &err));                          // all of them, from item 0
    printf("%lld\n", (long long)it[0].as.i64);                           // a long atom: by value
    for (int i = 1; i < 3; i++)                                          // a symbol and a string
        printf("%.*s\n", (int)it[i].len, (const char *)it[i].as.data);   // text of len bytes
    printf("%d\n", it[3].kind == L_DICT && !it[3].as.data);              // not lent: l_item gives it
    TRY(l_drop(ctx, v));                                                 // ends every pointer above
}
```
```text
42
IBM
text
1
```

##### `l_item`

```c signature
l_status l_item(l_ctx *ctx, l_val seq, size_t index, l_val *out, l_err *err);
```

Takes one item of a vector or a list as a value of its own.

- **Arguments**: `seq` is lent. `index` starts at 0.
- **Returns**: the item in `*out`, which is yours. An item of an enum
  vector is its symbol.
- **Errors**: `L_TYPE` for an atom, a dictionary or a table, and for an
  enum whose domain no longer exists. `L_RANGE` past the end.
- **Thread**: owner only.
- **Rust** `Ctx::item`, **Python** `Ctx.item`. Since ABI 5.

```c example
static void example(void) {                                              // an item can be anything
    l_val list, one; l_meta m;                                           // a general list, an item, the facts
    TRY(l_eval(host, L_STR("(1 2 3;`a;\"text\")"), &list, &err));        // three items
    TRY(l_info(ctx, list, &m, &err));                                    // m.len: how many
    for (size_t i = 0; i < m.len; i++) {                                 // so each error below is a real one
        TRY(l_item(ctx, list, i, &one, &err));                           // item i
        show(one);                                                       // each is a value
        TRY(l_drop(ctx, one));                                           // each is yours
    }
    TRY(l_drop(ctx, list));                                              // the list too
}
```
```text
1 2 3
`a
"text"
```

#### Containers

##### `l_list`

```c signature
l_status l_list(l_ctx *ctx, const l_val *items, size_t len, l_val *out, l_err *err);
```

Makes a general list of values, which may have different types.

- **Arguments**: `items` holds `len` values. They are lent: the list takes
  its own references.
- **Returns**: the list in `*out`, which is yours.
- **Errors**: `L_ARG` for a stale item.
- **Thread**: owner only.
- **Rust** `Ctx::list`, **Python** `Ctx.list`. Since ABI 5.

```c example
static void example(void) {                              // a vector and a string
    l_val part[2], list;                                 // two items and their list
    TRY(l_eval(host, L_STR("1 2"), &part[0], &err));     // longs
    TRY(l_eval(host, L_STR("\"ab\""), &part[1], &err));  // chars
    TRY(l_list(ctx, part, 2, &list, &err));              // holds both
    l_drop(ctx, part[0]); l_drop(ctx, part[1]);          // the list has its own
    show(list);                                          // (1 2;"ab")
    TRY(l_drop(ctx, list));                              // releases the items
}
```
```text
(1 2;"ab")
```

##### `l_dict`

```c signature
l_status l_dict(l_ctx *ctx, l_val keys, l_val vals, l_val *out, l_err *err);
```

Makes a dictionary of two sequences. Two tables make a keyed table.

- **Arguments**: `keys` and `vals`, both lent and equally long.
- **Returns**: the dictionary or keyed table in `*out`, which is yours.
- **Errors**: `L_TYPE` for an atom, for one table with one vector, and for
  a parted table. `L_RANGE` for different lengths. Two tables on disk are
  counted when `l_dict` reads them, not when they were opened: if their lengths
  differ then, or a table has columns of different lengths, it is `L_RANGE`.
- **Thread**: owner only.
- **Rust** `Ctx::dict`, **Python** `Ctx.dict`. Since ABI 5.

```c example
static void example(void) {                          // symbols to longs
    l_val k, v, d;                                   // keys, values, dictionary
    TRY(l_eval(host, L_STR("`a`b"), &k, &err));      // two keys
    TRY(l_eval(host, L_STR("10 20"), &v, &err));     // two values
    TRY(l_dict(ctx, k, v, &d, &err));                // `a`b!10 20
    show(d);                                         // as L writes it
    l_drop(ctx, k); l_drop(ctx, v); l_drop(ctx, d);  // all three are yours
}
```
```text
`a`b!10 20
```

##### `l_parts`

```c signature
l_status l_parts(l_ctx *ctx, l_val value, l_val *first, l_val *second, l_err *err);
```

Splits a value into its two halves: the keys and values of a dictionary,
the key table and value table of a keyed table, the names and columns of a
table, or the symbols and `int32_t` codes of an enum vector. Outside a client
context it can also split a symbol column with the flag `L_STORED`, into its
names, in order and each once, and an `int32_t` code for each row.

- **Arguments**: `value` is lent. `first` and `second` must be two
  different pointers.
- **Returns**: both halves, which are yours.
- **Errors**: `L_TYPE` for a value without halves, for an enum whose
  domain no longer exists or isn't a symbol vector, and for a stored symbol
  column that has no codes: use `l_read`. `L_ARG` if `first` and
  `second` are equal or NULL.
- **Thread**: owner only.
- **Rust** `Ctx::parts`, **Python** `Ctx.parts`. Since ABI 5.

```c example
static void example(void) {                                  // a table is names and columns
    l_val t, names, cols;                                    // the table and its halves
    TRY(l_eval(host, L_STR("([]a:1 2;b:`x`y)"), &t, &err));  // two columns
    TRY(l_parts(ctx, t, &names, &cols, &err));               // both are yours
    show(names); show(cols);                                 // `a`b, then the list of columns
    l_drop(ctx, t); l_drop(ctx, names); l_drop(ctx, cols);   // in any order
}
```
```text
`a`b
(1 2;`x`y)
```

##### `l_table`

```c signature
l_status l_table(l_ctx *ctx, const l_column *fields, size_t len, size_t keys, l_val *out, l_err *err);
```

Makes a table from named columns.

- **Arguments**: `fields` holds `len` names and columns, all lent. The
  first `keys` of them become the key: 0 makes a plain table.
- **Returns**: the table or keyed table in `*out`, which is yours. A name
  that repeats gets a number: `a`, `a`, `a` become `a`, `a1`, `a2`.
- **Errors**: `L_ARG` for no columns, `keys` not below `len`, an empty
  name, a table as a column (text `type`) and columns of different lengths
  (text `length`). `L_TYPE` for a column that isn't a vector or a list.
- **Thread**: owner only.
- **Rust** `Ctx::table`, **Python** `Ctx.table`. Since ABI 5.

```c example
static void example(void) {                                            // names repeat, L numbers them
    l_column col[2]; l_val t;                                          // two fields, one table
    TRY(l_eval(host, L_STR("1 2"), &col[0].col, &err));                // the first column
    TRY(l_eval(host, L_STR("3 4"), &col[1].col, &err));                // the second
    col[0].name = col[1].name = L_STR("a");                            // the same name twice
    TRY(l_table(ctx, col, 2, 0, &t, &err));                            // no key
    show(t);                                                           // columns a and a1
    l_drop(ctx, col[0].col); l_drop(ctx, col[1].col); l_drop(ctx, t);  // the columns stayed ours
}
```
```text
+`a`a1!(1 2;3 4)
```

##### `l_field`

```c signature
l_status l_field(l_ctx *ctx, l_val table, l_bytes name, l_val *out, l_err *err);
```

Takes one column of a table by its name. In a keyed table the key columns
come first.

- **Arguments**: `table` and `name` are lent. The name must match exactly.
- **Returns**: the column in `*out`, which is yours.
- **Errors**: `L_MISSING` if there is no such column. `L_TYPE` for a value
  that isn't a table. `L_ARG` for an empty name or one with a NUL.
- **Thread**: owner only.
- **Rust** `Ctx::field`, **Python** `Ctx.field`. Since ABI 5.

```c example
static void example(void) {                                                   // one column of two
    l_val t, qty;                                                             // a table and a column
    TRY(l_eval(host, L_STR("([]sym:`a`b;qty:10 20)"), &t, &err));             // two columns
    TRY(l_field(ctx, t, L_STR("qty"), &qty, &err));                           // by name
    show(qty);                                                                // 10 20
    printf("%s\n", l_status_name(l_field(ctx, t, L_STR("px"), &qty, &err)));  // qty keeps its value
    l_drop(ctx, t); l_drop(ctx, qty);                                         // both are yours
}
```
```text
10 20
L_MISSING
```

##### `l_enums`

```c signature
l_status l_enums(l_ctx *ctx, l_bytes name, const int32_t *codes, size_t len, l_attr attr, l_val *out, l_err *err);
```

Makes an enum vector: codes into a global list of symbols, as `` `name$ ``
does in L.

- **Arguments**: `name` is the global's name and `codes` holds `len`
  positions in it, from 0. `L_NULL_ENUM` is the null. Both are lent.
  `L_UNIQUE` and `L_PARTED` need a domain with `` `u# `` and `L_SORTED` one
  with `` `s# ``. A null code drops `L_SORTED` without an error.
- **Returns**: the vector in `*out`, which is yours. The domain stays the
  global.
- **Errors**: `L_ARG` if the global doesn't exist or isn't a symbol vector,
  or the attribute doesn't hold. `L_RANGE` for a code past the domain.
  `L_UNSUPPORTED` from a client context.
- **Thread**: owner only.
- **Rust** `Ctx::enums`, **Python** `Ctx.enums`. Since ABI 5.

```c example
static void example(void) {                                       // three codes, two symbols
    int32_t code[] = { 1, 0, 1 }; l_val v;                        // positions in the domain
    TRY(l_eval(host, L_STR("side:`buy`sell"), &v, &err));         // the domain is a global
    TRY(l_drop(ctx, v));                                          // the global stays
    TRY(l_enums(ctx, L_STR("side"), code, 3, L_NONE, &v, &err));  // `side$...
    show(v);                                                      // `side$`sell`buy`sell
    TRY(l_drop(ctx, v));                                          // release it
}
```
```text
`side$`sell`buy`sell
```

#### Construction and parallel work

##### `l_build`

```c signature
l_status l_build(l_ctx *ctx, l_spec spec, l_build_out *out, l_err *err);
```

Starts a writer, which builds one vector in parts. A fixed writer knows its
length, and threads can fill it at once. A stream appends.

- **Arguments**: `spec` gives the lane type, the attribute, the mode and
  the length. The length of a stream is 0.
- **Returns**: `out->writer`, which is yours until `l_seal` or `l_abort`,
  and `out->grain`. Every write to a fixed writer covers whole grains of
  that many lanes. It is 0 for a stream.
- **Errors**: `L_TYPE` for `L_ANY` and `L_ENUM`. `L_ARG` for an unknown
  mode or attribute, or a stream with a length. `L_LIMIT` for too many
  lanes.
- **Thread**: owner only.
- **Rust** `Ctx::build`, **Python** `Ctx.build`. Since ABI 5.

```c example
static void example(void) {                                 // a stream of unknown length
    l_spec spec = { L_I64, L_NONE, L_STREAM, 0 };           // type, attribute, mode, length
    l_build_out b; l_val v; int64_t n[] = { 1, 2 };         // writer and grain, result, input
    TRY(l_build(ctx, spec, &b, &err));                      // b.writer is yours
    TRY(l_write(b.writer, 0, L_SLICE(L_I64, n, 2), &err));  // append 1 2
    TRY(l_write(b.writer, 0, L_SLICE(L_I64, n, 1), &err));  // append 1
    TRY(l_seal(&b.writer, &v, &err));                       // the writer has ended
    show(v);                                                // 1 2 1
    TRY(l_drop(ctx, v));                                    // release the vector
}
```
```text
1 2 1
```

##### `l_write`

```c signature
l_status l_write(l_writer *writer, size_t off, l_slice data, l_err *err);
```

Writes lanes: at lane `off` of a fixed writer, or at the end of a stream.

- **Arguments**: `data` is lent and has the writer's type. A NULL pointer
  with a length writes nulls. A write to a fixed writer starts at a
  multiple of the grain and covers whole grains. Only the write that
  reaches the end may be shorter. `off` is 0 for a stream.
- **Returns**: nothing besides the status.
- **Errors**: `L_TYPE` for another type. `L_RANGE` for lanes past the end
  or a part of a grain. `L_OVERLAP` for a grain that is written already.
  `L_ARG` for a stream with an `off`, a boolean other than 0 and 1, or a
  symbol with a NUL. `L_THREAD` for a stream off the owner. After an error
  no lane is written.
- **Thread**: any for a fixed writer, also at the same time on separate
  grains. Owner only for a stream. All writes must return before `l_seal`,
  `l_abort` or `l_stop`. Otherwise the writer's memory may stay
  allocated until the process ends.
- **Rust** `Writer::write`, **Python** `Writer.write`. Since ABI 5.

```c example
static void example(void) {                                  // write once, not twice
    l_spec spec = { L_F64, L_NONE, L_FIXED, 3 };             // exactly three floats
    l_build_out b; l_val v; double x[] = { 1, 2, 3 };        // shorter than one grain
    TRY(l_build(ctx, spec, &b, &err));                       // b.grain is above 3
    TRY(l_write(b.writer, 0, L_SLICE(L_F64, x, 3), &err));   // the whole vector
    printf("%s\n", l_status_name(                            // the grain is taken
        l_write(b.writer, 0, L_SLICE(L_F64, x, 3), &err)));  // nothing changes
    TRY(l_seal(&b.writer, &v, &err));                        // publish it
    show(v);                                                 // 1 2 3f
    TRY(l_drop(ctx, v));                                     // release it
}
```
```text
L_OVERLAP
1 2 3f
```

##### `l_seal`

```c signature
l_status l_seal(l_writer **writer, l_val *out, l_err *err);
```

Finishes a writer and publishes its vector, which can't change afterwards.

- **Arguments**: `writer` points at your writer pointer. The writer ends,
  also after an error, and the pointer becomes NULL. Only `L_THREAD` leaves
  both.
- **Returns**: the vector in `*out`, which is yours. A client context may
  return a stored (compressed) vector: `l_read` reads it, `l_span` gives
  `L_COPY`.
- **Errors**: `L_INCOMPLETE` if some grain of a fixed writer isn't written.
  `L_ENGINE` (or `L_LIMIT`) if the attribute doesn't hold. `L_ARG` for a
  NULL `writer`, one that points at NULL, or a NULL `out`.
- **Thread**: owner only, after every write has returned.
- **Rust** `Writer::seal`, **Python** `Writer.seal`. Since ABI 5.

```c example
static void example(void) {                                 // a hole is an error
    l_spec spec = { L_I64, L_NONE, L_FIXED, 2 };            // two lanes
    l_build_out b; l_val v; l_status s;                     // the writer, and no value
    TRY(l_build(ctx, spec, &b, &err));                      // nothing is written
    s = l_seal(&b.writer, &v, &err);                        // so there is nothing to publish
    printf("%s %d\n", l_status_name(s), b.writer == NULL);  // the writer has ended anyway
}
```
```text
L_INCOMPLETE 1
```

##### `l_abort`

```c signature
l_status l_abort(l_writer **writer);
```

Discards a writer and all that was written to it.

- **Arguments**: `writer` points at your writer pointer, which becomes
  NULL. A pointer that is NULL already is `L_OK`.
- **Returns**: nothing besides the status.
- **Errors**: `L_ARG` if `writer` itself is NULL. `L_THREAD` off the owner:
  the writer stays.
- **Thread**: owner only, after every write has returned.
- **Rust** `Writer::abort`, or drop the `Writer`. **Python**
  `Writer.abort`. Since ABI 5.

```c example
static void example(void) {                          // change your mind
    l_spec spec = { L_I64, L_NONE, L_FIXED, 1000 };  // a thousand lanes
    l_build_out b;                                   // the writer and its grain
    TRY(l_build(ctx, spec, &b, &err));               // reserves the memory
    TRY(l_abort(&b.writer));                         // gives it back
    printf("%d\n", b.writer == NULL);                // the pointer is cleared
}
```
```text
1
```

##### `l_pfor`

```c signature
l_status l_pfor(l_ctx *ctx, size_t len, size_t grain, l_pfor_fn work, void *user, l_err *err);
```

Runs your function over the range from 0 up to `len`, in pieces, and returns
when every piece is done. Pieces run in parallel only on L's interpreter
thread, in a client context on that thread too. A call on another thread, and
any call through `libl`, runs them one after another on the calling thread.

- **Arguments**: `work(begin, end, user, err)` gets at most `grain` indices
  at a time and may run on several threads at once, so guard what `user`
  points at. A `len` of 0 runs nothing.
- **Returns**: nothing besides the status.
- **Errors**: the status and text of the first piece that fails. No new
  piece starts after it. `L_ARG` for a NULL `work` or a `grain` of 0.
- **Thread**: owner only, but `work` may call `l_pfor` with the same `ctx` on
  any thread: see [Scheduling rules](#scheduling-rules). `work` must make no
  other owner-only call. It may call `l_info`, `l_unbox`, `l_span` without
  `owned`, `l_read` and `l_write` to a fixed writer.
- **Rust** `Ctx::pfor`, **Python** `Ctx.pfor`. Since ABI 5.

```c example
static l_status piece(size_t begin, size_t end, void *user, l_err *e) {    // an l_pfor_fn
    double lane[4096];                                                     // room for a piece of one grain
    for (size_t i = begin; i < end; i++) lane[i - begin] = (double)i / 2;  // our work
    return l_write(user, begin, L_SLICE(L_F64, lane, end - begin), e);     // from any thread
}
static void example(void) {                                                // fill a million floats in parallel
    l_spec spec = { L_F64, L_NONE, L_FIXED, 1000000 };                     // the length is known
    l_build_out b; l_val v, top;                                           // the writer, the vector, its maximum
    TRY(l_build(ctx, spec, &b, &err));                                     // b.grain lanes at a time
    if (b.grain > 4096) { l_abort(&b.writer); return; }                    // lane[] holds one grain
    TRY(l_pfor(ctx, spec.len, b.grain, piece, b.writer, &err));            // all pieces are written
    TRY(l_seal(&b.writer, &v, &err));                                      // publish them
    TRY(l_call(host, L_NAME("max"), &v, 1, &top, &err));                   // the last lane
    show(top);                                                             // 499999.5
    l_drop(ctx, v); l_drop(ctx, top);                                      // both are yours
}
```
```text
499999.5
```

#### Wire frames

##### `l_dumps`

```c signature
l_status l_dumps(l_ctx *ctx, l_val val, l_wire wire, l_val *out, l_err *err);
```

Encodes a value as one IPC frame, for a file, a queue or a socket of your
own.

- **Arguments**: `val` is lent. `wire` is `L_AUTO` or `L_CLASSIC` for the
  classic frame, or `L_V4`, the newer one, which can carry compressed columns.
- **Returns**: the frame in `*out`, a byte vector, which is yours.
- **Errors**: `L_TYPE` for a value that is or holds a function. `L_ARG` for
  another `wire`. `L_LIMIT` for a frame that is too large.
- **Equal values can have different frames**: a frame also says which columns L
  knows to be ascending. To compare two values ask L with `{x~y}`, or compare
  the lanes that `l_read` gives. Don't compare or hash the frames.
- **Thread**: owner only.
- **Rust** `Ctx::dumps`, **Python** `Ctx.dumps`. Since ABI 5.

```c example
static void example(void) {                         // the bytes of a long
    l_val v, frame; int64_t n = 1;                  // the value and its frame
    TRY(l_atom(ctx, L_I64, &n, &v, &err));          // the long 1
    TRY(l_dumps(ctx, v, L_CLASSIC, &frame, &err));  // 8 of header, 1 of type, 8 of data
    show(frame);                                    // a byte vector
    l_drop(ctx, v); l_drop(ctx, frame);             // both are yours
}
```
```text
0x0100000011000000f90100000000000000
```

##### `l_loads`

```c signature
l_status l_loads(l_ctx *ctx, l_bytes bytes, l_val *out, l_err *err);
```

Decodes one IPC frame of either format, `L_CLASSIC` or `L_V4`.

- **Arguments**: `bytes` is lent and holds exactly one frame.
- **Returns**: the value in `*out`, which is yours. It keeps nothing of
  `bytes`.
- **Errors**: `L_ARG` for bytes that aren't one whole, valid frame.
  `L_REMOTE` for a frame that carries an error, with its text. `L_LIMIT`
  for a frame above the memory limit.
- **Thread**: owner only.
- **Rust** `Ctx::loads`, **Python** `Ctx.loads`. Since ABI 5.

```c example
static void example(void) {                                                        // there and back
    l_val v, frame, back; l_slice s;                                               // a value, its frame, a copy
    TRY(l_eval(host, L_STR("`a`b!(1 2;\"xy\")"), &v, &err));                       // any data
    TRY(l_dumps(ctx, v, L_V4, &frame, &err));                                      // encode
    TRY(l_span(ctx, frame, L_BYTE, &s, NULL, &err));                               // lend the bytes
    TRY(l_loads(ctx, L_BYTES(s.data, s.len), &back, &err));                        // decode
    show(back);                                                                    // equal to v
    printf("%s\n", l_status_name(l_loads(ctx, L_BYTES(s.data, 5), &back, &err)));  // cut short
    l_drop(ctx, v); l_drop(ctx, frame); l_drop(ctx, back);                         // all three are yours
}
```
```text
`a`b!(1 2;"xy")
L_ARG
```

#### Header helpers and plugin entry points

These are not among the 32 exports. The first two are `static inline`
functions in `l.h`. Your plugin defines the others with `L_ABI` and
`L_PLUGIN`, and L calls them.

##### `l_status_name`

```c signature
static inline const char *l_status_name(l_status s);
```

Gives the name of a status.

- **Arguments**: any status, also one from a newer library.
- **Returns**: a static string, never NULL: `"L_OK"` to `"L_INCOMPLETE"`,
  or `"L_UNKNOWN"` for a code that this header doesn't have. Don't free it.
- **Errors**: none.
- **Thread**: any, also without a context.
- **Rust** `Status::name`, **Python** `l.status_name`. Since ABI 5.

```c example
static void example(void) {                                       // names for the log
    printf("%s %s\n", l_status_name(L_COPY), l_status_name(99));  // known and unknown
}
```
```text
L_COPY L_UNKNOWN
```

##### `l_nulls`

```c signature
static inline l_status l_nulls(l_writer *writer, size_t off, l_type type, size_t len, l_err *err);
```

Writes `len` nulls: `l_write` with a NULL pointer.

- **Arguments**: `type` is the writer's type. `off` and `len` follow the
  rules of `l_write`.
- **Returns**: nothing besides the status.
- **Errors**: those of `l_write`.
- **Thread**: as `l_write`.
- **Rust** `Writer::nulls`, **Python** `Writer.nulls`. Since ABI 5.

```c example
static void example(void) {                                  // a gap in a stream
    l_spec spec = { L_I64, L_NONE, L_STREAM, 0 };            // appends longs
    l_build_out b; l_val v; int64_t n = 5;                   // one real lane
    TRY(l_build(ctx, spec, &b, &err));                       // start it
    TRY(l_write(b.writer, 0, L_SLICE(L_I64, &n, 1), &err));  // 5
    TRY(l_nulls(b.writer, 0, L_I64, 2, &err));               // two nulls
    TRY(l_seal(&b.writer, &v, &err));                        // publish
    show(v);                                                 // 5 0N 0N
    TRY(l_drop(ctx, v));                                     // release
}
```
```text
5 0N 0N
```

##### `l_abi` and `l_plugin_NAME`

```c
int l_abi(void);                                                                             // from L_ABI()
l_status l_plugin_NAME(l_ctx *ctx, const l_val *args, size_t len, l_val *out, l_err *err);   // from L_PLUGIN(NAME)
```

`l_abi` tells L which ABI a plugin was compiled for. L calls it before
anything else. It refuses an earlier ABI with `ffi:abi-version` and a later one
with `upgrade`.
`l_plugin_NAME` is your function. L binds it with
`` `:./lib 2:(`NAME;n) ``, where `n` is its number of arguments.

- **Arguments**: `ctx`, `args` and the `len` values in it are lent for the
  call.
- **Returns**: with `L_OK`, `*out` must be a value that is yours, and L
  takes it. `l_keep` an argument to return it.
- **Errors**: any other status raises the text of `err` in L, or
  `sdk: callback failed` if there is none. `L_OK` without a value raises
  `sdk: callback must return an owned value`.
- **Thread**: L calls it on the thread that evaluates, also on several at
  once under `peach`. That thread is the owner of `ctx`.
- **The file's name**: `./lib` stands for `lib.so`, on macOS too. Leave the
  ending out: L always adds it. A tool that makes `lib.dylib` needs a copy
  named `lib.so`.
- **A plain C function**, without `l.h`, is bound by letters for its types:
  `` `:./lib 2:(`add2;"i";"i") ``. L takes the name as you write it, then tries
  it with `.so`, and on macOS with `.dylib` only. Write `lib.so` in full there.
- **Rust** `l::abi!` and `l::plugin!`. Python has none. Since ABI 5.
- **A function that writes files**: bind it with
  `` `:./lib 2:(`NAME;n;`writes) ``. The word tells L what it can't see by
  itself. Such a function has one argument, a list: the table or the source
  files first, the target second, then what it likes; names are symbols.
  A remote client of a server under `-b`, and a call inside `reval`, then
  get `'access`.
  Under `-u`, L checks only the first two items of the argument against the
  server's folder: a plugin that takes a file's name later in the list must
  check it itself. A list of tables is refused there with `'access`; one
  table at a time is taken.
  An L older than this release doesn't know the word and refuses the
  binding with `'ffi:argtypes-not-C`.
- **A function that reads files**: `-u` doesn't limit which files a plugin
  reads, and `-b` limits writing only. If that matters, load no plugin that
  reads files on such a server. To limit what a client may do, start the
  server with both: neither flag is enough alone.

Save this as `twice.c`:

```c plugin
#include <l.h>                                  // the C SDK
L_ABI()                                         // defines l_abi, once in a plugin
L_PLUGIN(twice) {                               // defines l_plugin_twice
    int64_t n; l_status s;                      // the argument's lane, and our status
    if (len != 1) return L_ARG;                 // bound with one argument
    s = l_unbox(ctx, args[0], L_I64, &n, err);  // L_TYPE for anything but a long
    if (s != L_OK) return s;                    // L raises the text in err
    n *= 2;                                     // the work
    return l_atom(ctx, L_I64, &n, out, err);    // *out goes to L
}
```

Build it without a provider, because L brings the calls, and use it from
L:

```sh
cc -std=c99 -shared -fPIC -fvisibility=hidden -I"$L_SDK/include" \
  twice.c -o twice.so                                                           # On macOS add -undefined dynamic_lookup
printf '%s\n' 'twice:`:./twice 2:(`twice;1)' 'show twice 21' > twice.q          # Bind it with one argument
./l twice.q -q < /dev/null                                                      # Run the script and leave
```
```text
42
```

Keep `-fvisibility=hidden`: without it, a function of yours that has the
name of one of L's own is replaced by L's. `L_ABI` and `L_PLUGIN` make
visible what L has to find.

### Types and records

Every record that carries `size` and `abi` grows within ABI 5: a library
takes any `size` from ABI 5's first `sizeof` up, reads a field only when its
whole extent is within `size`, and defaults fields a caller's older header
lacks. Start every record from its `L_*_OPTS` initializer.

Since ABI 5: all types and fields of this table.

| Name | What it is | Key fields | Rust | Python |
| --- | --- | --- | --- | --- |
| `l_ctx` | Opaque context: owns values, their memory and one owner thread. From `l_start`, ends at `l_stop`. | — | `Ctx` | `l.Ctx` |
| `l_conn` | Opaque connection: where `eval`, `call`, `send` and `recv` go. From `l_open`, ends at `l_close`. | — | `Conn`; `Watch` for `L_WATCH` | `l.Conn` |
| `l_writer` | Opaque vector under construction. From `l_build`, ends at `l_seal` or `l_abort`. | — | `Writer` | `l.Writer` |
| `l_val` | `uint64_t` opaque value token, meaningful only to its context. 0 is never valid, so 0 means none. | — | `Val` (owned), `ValRef` (borrowed) | `l.Val` |
| `l_status` | `int32_t` result of every call. `L_OK` is 0. | — | `Status`, inside `Error` | `l.Status`; failures raise `l.Error` |
| `l_bytes` | Counted bytes; never NUL-terminated. Text, names, paths and symbol lanes. | `data`, `len` | `&[u8]`; `Sym` for a symbol lane | `str` or `bytes` |
| `l_err` | Optional diagnostic. Success sets `len` to 0. Not NUL-terminated and may hold NUL: print with `"%.*s"` and `L_ERR_ARG`. | `len`, `message[L_ERR_CAP]` | `Error { status, message }` | `l.Error` (`.status`, `.message`, `.message_bytes`) |
| `l_mode` | `uint32_t`: `L_CLIENT` or `L_EMBED`. | — | `Start` | `l.Mode` |
| `l_opts` | Options for `l_start`; `size` at least 40. | `size`, `abi`, `mode`, `workers` (0: `L_NW`, else one for each physical core), `flags`, `home` | `Start`, `Embed { workers, home, read_only, signals, console }` | arguments of `l.start` |
| `l_endpoint` | `uint32_t`: where a connection goes, `L_HOST` through `L_WATCH`. | — | `Open`, `Endpoint` | `l.Endpoint` |
| `l_wire` | `uint32_t`: frame format, `L_AUTO`, `L_CLASSIC` or `L_V4`. | — | `Wire` | `l.Wire` |
| `l_conn_opts` | Options for `l_open`; `size` at least 88, 120 with the watch fields. `reserved` and `reserved2` must be 0. | `size`, `abi`, `endpoint`, `address`, `user`, `pass`, `connect_ms`, `io_ms`, `wire`, `port`, `flags`, `reserved`; for `L_WATCH`: `watch` (@88), `arg` (@96), `release` (@104), `fd` (@112), `reserved2` | `Open`, `Ipc { endpoint, credentials, connect_ms, io_ms, wire, interrupt }`, `WatchOpts` | arguments of `ctx.open` |
| `l_watch_fn` | `l_status (*)(l_ctx *ctx, l_conn *host, int fd, void *arg, l_err *err)`: called when a watched fd is readable, with a fresh context and its `L_HOST` connection freed on return. | — | a closure `FnMut(&Ctx, &mut Conn, RawFd) -> Result<Flow>` | `watch=fn(ctx, host, fd)` |
| `l_free_fn` | `void (*)(void *arg)`: a watch's release, called once after its last call. | — | dropping the closure | dropping the `watch` function |
| `l_type` | `uint32_t`: a lane type, `L_ANY` through `L_ENUM`. | — | `Lane::TYPE` of the Rust lane type | `l.Type` |
| `l_kind` | `uint32_t`: a value's shape, `L_ATOM` through `L_OTHER`. | — | `Meta.kind` (`u32`) | `l.Kind` |
| `l_attr` | `uint32_t`: a vector attribute, `L_NONE` through `L_GROUPED`. | — | `Attr` | `l.Attr` |
| `l_meta` | What `l_info` returns: 32 bytes, 16-byte aligned, no padding. | `kind`, `type`, `attr`, `flags`, `len` (rows for a table), `reserved` (0) | `Meta` | `l.Meta` (`kind`, `type`, `attr`, `flags`, `len`) |
| `l_elem` | One item of a general list, from `l_read` with `L_ANY`: 24 bytes. | `kind`, `type`, `len`, `as` | `l::Item`; `sys::l_elem` | — (`l.to_py` uses it) |
| `l_cell` | The union in `l_elem.as`: an atom's value, or a pointer that borrows the list. | `data`, `i64`, `f64`, `i32`, `f32`, `i16`, `u8` | `sys::l_cell` | — |
| `l_meta_is_32` | Compile-time check, used only where `static_assert` is missing: the build fails unless `l_meta` is 32 bytes (and 16-aligned on GCC and clang). | — | — | — |
| `l_slice` | A typed run of lanes. | `type`, `len`, `data` | `&[T]` for a lane type `T` | a buffer or a sequence, plus a type |
| `l_fill_fn` | `l_status (*)(void *data, size_t len, void *user, l_err *err)`: `l_fill`'s callback. | — | `FnOnce(&mut [T]) -> Result<()>` | `fn(view)`, a writable memoryview |
| `l_lease` | An owned span and its release function. | `span`, `release` | `OwnedSpan<T>` | `l.Lease` (`.release()`) |
| `l_release_fn` | `void (*)(const l_lease *lease)`: frees a lease; call it exactly once, from any thread. | — | dropping the `OwnedSpan` | `lease.release()` |
| `l_column` | One named column for `l_table`. | `name`, `col` | `(&[u8], ValRef)` | `(name, column)` pair or a dict entry |
| `l_build_mode` | `uint32_t`: `L_FIXED` or `L_STREAM`. | — | `Build` | `l.BuildMode` |
| `l_spec` | What `l_build` makes. | `type`, `attr`, `mode`, `len` | `Build` plus the lane type `T` and `Attr` | `l.Spec(type, attr=l.NONE, mode=l.FIXED, len=0)` |
| `l_build_out` | What `l_build` returns. | `writer`, `grain` (positive for fixed, 0 for a stream) | `Writer` (`w.grain()`) | `l.Writer` (`w.grain`) |
| `l_target` | What `l_call` applies: exactly one of a name and a function value. | `text`, `fn` | `Target::Name`, `Target::Handle` | a `str`/`bytes` name or an `l.Val` |
| `l_pfor_fn` | `l_status (*)(size_t begin, size_t end, void *user, l_err *err)`: one range of `l_pfor`. | — | `Fn(Range<usize>) -> Result<()> + Sync` | `fn(begin, end)` |
| `l_plugin_fn` | `l_status (*)(l_ctx *ctx, const l_val *args, size_t len, l_val *out, l_err *err)`: the shape `L_PLUGIN` defines. | — | `Plugin` | — |

The records of the options, with every field:

```c example
static void example(void) {                                                    // fill in options by hand
    l_mode mode = L_CLIENT; l_ctx *client; l_conn *far;                        // a client this time
    l_opts opts = { sizeof(l_opts), L_ABI_VERSION, mode, 0, 0, { NULL, 0 } };  // as L_CLIENT_OPTS
    l_conn_opts to = { sizeof(l_conn_opts), L_ABI_VERSION };                   // the other fields are 0
    l_endpoint endpoint = L_TCP; l_wire wire = L_AUTO;                         // where, and the frame format
    printf("%u %u %u %u %u %d\n", opts.size, opts.abi, opts.mode,              // 40 5 0
        opts.workers, opts.flags, (int)opts.home.len);                         // 0 0 0 for a client
    to.endpoint = endpoint; to.address = L_STR("127.0.0.1"); to.port = 5010;   // the server
    to.user = L_STR("me"); to.pass = L_STR("secret");                          // the login
    to.connect_ms = 2000; to.io_ms = 5000; to.wire = wire;                     // waits in ms, and the format
    to.flags = L_INTERRUPT;                                                    // a signal ends a wait for a reply
    printf("%u %u %u %u %d\n", to.size, to.abi, to.reserved, to.reserved2,     // 120 5 0 0
        !to.watch && !to.arg && !to.release && !to.fd);                        // these are for L_WATCH
    TRY(l_start(&opts, &client, &err));                                        // no L in this one
    TRY(l_open(client, &to, &far, &err));                                      // log in to the server
    TRY(l_stop(client));                                                       // closes far too
}
```
```text
40 5 0 0 0 0
120 5 0 0 1
```

An item of a list, whose value is in the union `l_cell`:

```c example
static void example(void) {                                                    // one record for each item
    l_val v; l_elem it[2]; l_cell x;                                           // the list, its items, a value
    TRY(l_eval(host, L_STR("(7h;\"abc\")"), &v, &err));                        // a short and a string
    TRY(l_read(ctx, v, 0, L_ANY, 2, it, &err));                                // both
    x = it[0].as;                                                              // eight bytes, copied
    printf("%d %d %d\n", it[0].kind == L_ATOM, it[0].type == L_I16, x.i16);    // 1 1 7
    printf("%zu %.3s\n", it[1].len, (const char *)it[1].as.data);              // 3 abc
    TRY(l_drop(ctx, v));                                                       // it[1].as.data ends here
}
```
```text
1 1 7
3 abc
```

A watch, with its callback and its release function:

```c example
static l_status on_read(l_ctx *c, l_conn *h, int fd, void *arg, l_err *e) {                // an l_watch_fn
    char byte[64]; ssize_t n = read(fd, byte, sizeof byte);                                // fd doesn't block
    (void)c; (void)h; (void)e;                                                             // a context and L, for this call only
    if (n <= 0) return n < 0 ? L_AGAIN : L_CLOSED;                                         // nothing now, or the end
    *(int *)arg += (int)n;                                                                 // keep state in arg
    return L_OK;                                                                           // keep the watch
}
static void on_end(void *arg) { printf("released after %d bytes\n", *(int *)arg); }        // an l_free_fn
static void example(void) {                                                                // L reads a pipe
    int end[2], seen = 0; l_conn *w; l_val none;                                           // the pipe, the count, the watch
    l_watch_fn call = on_read; l_free_fn release = on_end;                                 // the two callback types
    if (pipe(end)) exit(1);                                                                // any readable descriptor will do
    l_conn_opts opts = L_WATCH_OPTS(end[0], call, &seen, release);                         // endpoint L_WATCH
    opts.flags = L_KEEP_FD;                                                                // the descriptor stays open and ours
    printf("%d %d %d\n", opts.endpoint == L_WATCH, opts.fd == end[0], opts.arg == &seen);  // set
    TRY(l_open(ctx, &opts, &w, &err));                                                     // L watches it now
    if (write(end[1], "abc", 3) != 3) exit(1);                                             // make it readable
    TRY(l_recv(w, 1000, &none, &err));                                                     // one pass of L's loop: on_read runs
    TRY(l_close(w));                                                                       // on_end runs
    close(end[0]); close(end[1]);                                                          // L_KEEP_FD left them to us
}
```
```text
1 1 1
released after 3 bytes
```

The records and types of values:

```c example
static void example(void) {                                                    // a table from records
    int32_t qty[] = { 10, 20, 30 }; l_err e; l_meta m;                         // lanes, a text, a description
    l_type type = L_I32; l_attr attr = L_SORTED; l_kind kind = L_TABLE;        // the three small types
    l_slice lanes; l_bytes name; l_column col; l_val v, t; l_status s;         // all by hand
    lanes.type = type; lanes.len = 3; lanes.data = qty;                        // as L_SLICE(L_I32, qty, 3)
    name.data = (const uint8_t *)"qty"; name.len = 3;                          // as L_STR("qty")
    TRY(l_array(ctx, lanes, attr, &v, &err));                                  // a sorted vector
    TRY(l_info(ctx, v, &m, &err));                                             // describe it
    printf("%u %u %u %u %d %d\n", m.kind, m.type, m.attr, m.flags & L_STORED,  // 2 6 1 0
        (int)m.len, (int)m.reserved);                                          // 3 0
    col.name = name; col.col = v;                                              // one column
    TRY(l_table(ctx, &col, 1, 0, &t, &err));                                   // a table of it
    TRY(l_info(ctx, t, &m, &err));                                             // 3 rows
    s = l_field(ctx, t, L_STR("px"), &v, &e);                                  // fails, and v is as before
    printf("%d %d %d\n", m.kind == kind, s, e.len == 0 || e.message[0] != 0);  // 1 4 1
    l_drop(ctx, v); l_drop(ctx, t);                                            // both are yours
}
```
```text
2 6 1 0 3 0
1 4 1
```

The records of writers, calls and leases:

```c example
static l_status zeros(void *data, size_t len, void *user, l_err *e) {             // l_fill has cleared them
    (void)data; (void)len; (void)user; (void)e;                                   // nothing to do
    return L_OK;                                                                  // publish
}
static l_status look(size_t begin, size_t end, void *user, l_err *e) {            // an l_pfor_fn
    (void)user; (void)e;                                                          // no state, no failure
    return begin < end ? L_OK : L_ARG;                                            // a piece is never empty
}
static void example(void) {                                                       // every field, once
    l_build_mode mode = L_STREAM; l_fill_fn fill = zeros; l_pfor_fn work = look;  // three types
    l_spec spec; l_build_out b; l_target f; l_val v, n; const l_lease *lease;     // three records
    int64_t one = 1; l_writer *w; l_release_fn release;                           // a lane, a writer, a function
    spec.type = L_I64; spec.attr = L_NONE; spec.mode = mode; spec.len = 0;        // a stream of longs
    TRY(l_build(ctx, spec, &b, &err));                                            // fills both fields of b
    w = b.writer; printf("%d\n", (int)b.grain);                                   // 0 for a stream
    TRY(l_write(w, 0, L_SLICE(L_I64, &one, 1), &err));                            // append
    TRY(l_seal(&w, &v, &err));                                                    // through any copy of the pointer
    f.text = L_STR("count"); f.fn = 0;                                            // as L_NAME("count")
    TRY(l_call(host, f, &v, 1, &n, &err));                                        // count v
    show(n); l_drop(ctx, v); l_drop(ctx, n);                                      // 1
    TRY(l_pfor(ctx, 100, 10, work, NULL, &err));                                  // ten pieces
    TRY(l_fill(ctx, L_F64, 1 << 20, L_NONE, fill, NULL, &v, &err));               // 8 MiB of zeros
    TRY(l_span(ctx, v, L_F64, NULL, &lease, &err));                               // take them
    release = lease->release; printf("%d\n", (int)lease->span.len);               // 1048576
    release(lease);                                                               // once
}
```
```text
0
1
1048576
```

A plugin entry has the type `l_plugin_fn`. This one is called directly, as
L would call it. With a compiler in C99 mode, `l_meta_is_32` exists:

```c example
L_ABI()                                                            // defines l_abi
L_PLUGIN(first) {                                                  // defines l_plugin_first
    if (len == 0) return L_ARG;                                    // no argument to return
    return l_keep(ctx, args[0], out, err);                         // an argument is lent: keep it
}
typedef struct { L_ALIGN(16) char byte; } cell;                    // aligned like l_meta
L_LINKAGE L_EXPORT int answer(void) { return 42; }                 // how L_ABI declares a function
static void example(void) {                                        // call what L would call
    l_plugin_fn entry = l_plugin_first; l_val v, r;                // the entry, argument and result
    printf("%d %d %d %d\n", l_abi(), (int)sizeof(cell), answer(),  // 5 16 42
        (int)sizeof(l_meta_is_32));                                // 1: l_meta has the right layout
    TRY(l_eval(host, L_STR("`a`b"), &v, &err));                    // an argument
    TRY(entry(ctx, &v, 1, &r, &err));                              // as L does
    show(r); l_drop(ctx, v); l_drop(ctx, r);                       // `a`b
}
```
```text
5 16 42 1
`a`b
```

### Every `L_` name

Values are exactly as `l.h` defines them. In Python every constant but
`ABI_VERSION` and `ERR_CAP` is also a member of the group named in its heading
(`l.Status.ARG == l.ARG == 1`).

#### Start modes, initializers and flags

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_CLIENT` | `0` | `l_opts.mode`: a client; queries go to an L process over IPC. Takes no `workers`, `flags` or `home`. | `Start::Client` | `l.CLIENT` (`l.Mode`) |
| `L_EMBED` | `1` | `l_opts.mode`: the interpreter runs in this process; one per process. | `Start::Embed(Embed { .. })` | `l.EMBED` (`l.Mode`) |
| `L_CLIENT_OPTS` | `{ sizeof(l_opts), L_ABI_VERSION, L_CLIENT, 0, 0, { NULL, 0 } }` | Initializer for a client `l_opts`. | `Start::Client` | `l.start()` |
| `L_EMBED_OPTS` | `{ sizeof(l_opts), L_ABI_VERSION, L_EMBED, 0, 0, { NULL, 0 } }` | Initializer for an embedded `l_opts`. | `Start::Embed(Embed::default())` | `l.start(l.EMBED)` |
| `L_READ_ONLY` | `1u << 0` | Start flag (embedded): refuse writes from remote IPC clients, as the L executable does with `-b`. | `Embed { read_only: true, .. }` | `l.READ_ONLY` (`l.StartFlag`) |
| `L_SIGNALS` | `1u << 1` | Start flag (embedded): install the interpreter's SIGINT (stop the running query) and SIGALRM (end it, as the time limit of `\T` does) handlers in place of the host's, plus a SIGSEGV/SIGBUS crash summary where those keep the default action. | `Embed { signals: true, .. }` | `l.SIGNALS` (`l.StartFlag`) |
| `L_CONSOLE` | `1u << 2` | Start flag (embedded): probe stdin; on a terminal the console takes rows and columns from `LINES` and `COLUMNS` and edits lines when `TERM` allows. | `Embed { console: true, .. }` | `l.CONSOLE` (`l.StartFlag`) |

```c example
static void example(void) {                                        // L runs already, so a second start is refused
    l_opts one = L_CLIENT_OPTS, two = L_EMBED_OPTS; l_ctx *more;   // both kinds
    two.flags = L_READ_ONLY | L_SIGNALS | L_CONSOLE;               // flags of an embedded context
    printf("%d %d\n", one.mode == L_CLIENT, two.mode == L_EMBED);  // set by the macros
    printf("%s\n", l_status_name(l_start(&two, &more, &err)));     // L starts once in a process
}
```
```text
1 1
L_BUSY
```

#### Endpoints

Since ABI 5. The example under
[Connection initializers](#connection-initializers) opens them, and the one of
a watch under [Types and records](#types-and-records) opens `L_WATCH`.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_HOST` | `0` | This process: no address, no login. Needs an embedded or plugin context; `l_eval`/`l_call` run only on the interpreter thread. | `Open::Host` | `l.HOST` |
| `L_TCP` | `1` | TCP to `address` (host) and `port`. | `Endpoint::Tcp { host, port }`, `Open::tcp(host, port)` | `l.TCP` |
| `L_LOCAL` | `2` | Same machine by port: a same-user Unix socket with shared memory and mapped replies when supported, else loopback TCP (the socket unavailable, its owner unreadable included, or owned by another user). | `Endpoint::Local(port)` | `l.LOCAL` |
| `L_UDS_PORT` | `3` | A Unix socket named by the port. | `Endpoint::UdsPort(port)` | `l.UDS_PORT` |
| `L_UDS_PATH` | `4` | A Unix socket at the filesystem path in `address`. A path too long for the socket address is `L_RANGE`. | `Endpoint::UdsPath(path)` | `l.UDS_PATH` |
| `L_SHM` | `5` | Shared memory: needs Linux, a same-user socket and a peer with mapped replies, else `L_UNSUPPORTED`. Small replies and ineligible values still travel in the ring. | `Endpoint::Shm(port)` | `l.SHM` |
| `L_WATCH` | `6` | L's event loop reads your descriptor and calls `watch` when it is readable. Needs an interpreter and the interpreter thread. | `Open::watch(fd, f)`, `WatchOpts` | `l.WATCH` |

#### Connection initializers

Since ABI 5. `L_WATCH_OPTS` is in the example of a watch under
[Types and records](#types-and-records).

Each sets `size`, `abi` and `endpoint`, leaves `user` and `pass` empty,
`connect_ms` and `io_ms` 0, `wire` `L_AUTO`, and `flags`, `reserved` and the
watch fields 0, except as noted. Change fields after initializing.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_HOST_OPTS` | `{ sizeof(l_conn_opts), L_ABI_VERSION, L_HOST, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0, L_AUTO, 0, 0, 0, NULL, NULL, NULL, 0, 0 }` | In this process; no address, no port. | `Open::Host` | `ctx.open(l.HOST)` |
| `L_TCP_OPTS(host, port)` | `{ sizeof(l_conn_opts), L_ABI_VERSION, L_TCP, (host), { NULL, 0 }, { NULL, 0 }, 0, 0, L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }` | TCP; `host` is an `l_bytes` (`L_STR` or `L_BYTES`). | `Open::tcp(host, port)` | `ctx.open(l.TCP, host, port)` |
| `L_LOCAL_OPTS(port)` | `{ sizeof(l_conn_opts), L_ABI_VERSION, L_LOCAL, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0, L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }` | Same machine by port: socket, else loopback TCP. | `Open::Ipc(Ipc::new(Endpoint::Local(port)))` | `ctx.open(l.LOCAL, port=port)` |
| `L_UDS_PORT_OPTS(port)` | `{ sizeof(l_conn_opts), L_ABI_VERSION, L_UDS_PORT, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0, L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }` | A Unix socket named by the port. | `Open::Ipc(Ipc::new(Endpoint::UdsPort(port)))` | `ctx.open(l.UDS_PORT, port=port)` |
| `L_UDS_PATH_OPTS(path)` | `{ sizeof(l_conn_opts), L_ABI_VERSION, L_UDS_PATH, (path), { NULL, 0 }, { NULL, 0 }, 0, 0, L_AUTO, 0, 0, 0, NULL, NULL, NULL, 0, 0 }` | A Unix socket at a path; `path` is an `l_bytes`. | `Open::Ipc(Ipc::new(Endpoint::UdsPath(path)))` | `ctx.open(l.UDS_PATH, path)` |
| `L_SHM_OPTS(port)` | `{ sizeof(l_conn_opts), L_ABI_VERSION, L_SHM, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0, L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }` | Shared memory to a Linux same-user peer. | `Open::Ipc(Ipc::new(Endpoint::Shm(port)))` | `ctx.open(l.SHM, port=port)` |
| `L_WATCH_OPTS(fd, fn, arg, release)` | `{ sizeof(l_conn_opts), L_ABI_VERSION, L_WATCH, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0, L_AUTO, 0, 0, 0, (fn), (arg), (release), (fd), 0 }` | A watch of `fd` calling `fn(ctx, host, fd, arg, err)`; `release(arg)` once at the end. A NULL `fn`, an fd below 3 or not open, `L_INTERRUPT` or any IPC field is `L_ARG`; fd 1010 or more is `L_RANGE`; an fd L already reads is `L_BUSY`. | `WatchOpts::new(fd, f)`, `Open::watch(fd, f)` | `ctx.open(l.WATCH, fd=fd, watch=fn)` |

Each endpoint in turn, on Linux. No server has a socket at the last path:

```c example
static void example(void) {                                                       // six ways to L
    l_conn_opts to[] = { L_HOST_OPTS, L_TCP_OPTS(L_STR("127.0.0.1"), 5010),       // here, and TCP
        L_LOCAL_OPTS(5010), L_UDS_PORT_OPTS(5010), L_SHM_OPTS(5010),              // this machine
        L_UDS_PATH_OPTS(L_STR("/tmp/no-such.sock")) };                            // a file that isn't there
    l_endpoint is[] = { L_HOST, L_TCP, L_LOCAL, L_UDS_PORT, L_SHM, L_UDS_PATH };  // in order
    for (int i = 0; i < 6; i++) {                                                 // open and close each
        l_conn *c = NULL; l_status s = l_open(ctx, &to[i], &c, &err);             // try it
        printf("%d %s\n", to[i].endpoint == is[i], l_status_name(s));             // the macro set it
        if (s == L_OK) TRY(l_close(c));                                           // only an open one
    }
}
```
```text
1 L_OK
1 L_OK
1 L_OK
1 L_OK
1 L_OK
1 L_IO
```

#### Connection flags (`l_conn_opts.flags`)

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_INTERRUPT` | `1u << 0` | A signal during a reply wait closes the connection and returns `L_CLOSED`, whatever `SA_RESTART` says. Without it, reply waits retry. Connect and login ignore signals either way. Not valid on `L_WATCH`. | `Ipc { interrupt: true, .. }` | `l.INTERRUPT` (`l.ConnFlag`), as `flags=` |
| `L_KEEP_FD` | `1u << 1` | `L_WATCH` only: ending the watch leaves the descriptor open (still non-blocking). | `WatchOpts::keep_fd(fd, f)` | `l.KEEP_FD` (`l.ConnFlag`), or `keep_fd=True` |

`L_INTERRUPT` is in the example of `l_conn_opts` and `L_KEEP_FD` in the
example of a watch, both under [Types and records](#types-and-records).

#### Waits (milliseconds)

Since ABI 5.

0 is always each wait's default. `connect_ms`: 0 is 10 s, `> 0` is the bound.
`io_ms`: 0 sets no deadline on reply waits and 30 s on sends, `> 0` bounds
both. A send's deadline is a stall timer that any progress restarts. A reply
or send past its deadline closes the connection (`L_TIMEOUT`). `l_recv`'s
`ms`: 0 waits forever.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_WAIT_FOREVER` | `-1` | No bound: on `connect_ms`, no connect or login bound; on `io_ms`, no deadline on replies or sends; on `l_recv`, wait forever. | `l::WAIT_FOREVER` | `l.WAIT_FOREVER` (`l.Wait`); `None` in `ctx.open` and `conn.recv` |
| `L_NO_WAIT` | `-2` | `l_recv` only: poll, `L_AGAIN` until a whole message is ready. On `connect_ms` or `io_ms` it is `L_ARG`, as is any other negative. | `l::NO_WAIT` | `l.NO_WAIT` (`l.Wait`) |

```c example
static void example(void) {                                           // no limit to connect, no wait to receive
    l_conn_opts to = L_LOCAL_OPTS(5010); l_conn *far; l_val v;        // this machine
    to.connect_ms = L_WAIT_FOREVER;                                   // wait for a slow server
    TRY(l_open(ctx, &to, &far, &err));                                // connected
    printf("%s\n", l_status_name(l_recv(far, L_NO_WAIT, &v, &err)));  // nobody sent anything
    to.connect_ms = L_NO_WAIT;                                        // connecting can't be polled
    printf("%s\n", l_status_name(l_open(ctx, &to, &far, &err)));      // refused, far is as before
    TRY(l_close(far));                                                // the first connection
}
```
```text
L_AGAIN
L_ARG
```

#### Wire formats (`l_wire`)

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_AUTO` | `0` | The provider chooses the format (the initializers' default). | `Wire::Auto` | `l.AUTO` (`l.Wire`) |
| `L_CLASSIC` | `1` | The classic IPC frame. | `Wire::Classic` | `l.CLASSIC` (`l.Wire`) |
| `L_V4` | `2` | The newer frame, which can carry stored (compressed) values. | `Wire::V4` | `l.V4` (`l.Wire`) |

```c example
static void example(void) {                                               // one value, three requests
    l_wire format[] = { L_AUTO, L_CLASSIC, L_V4 }; l_val v, frame, back;  // the formats
    TRY(l_eval(host, L_STR("til 4"), &v, &err));                          // the value
    for (int i = 0; i < 3; i++) {                                         // encode and decode
        l_slice s; TRY(l_dumps(ctx, v, format[i], &frame, &err));         // a byte vector
        TRY(l_span(ctx, frame, L_BYTE, &s, NULL, &err));                  // lend its bytes
        TRY(l_loads(ctx, L_BYTES(s.data, s.len), &back, &err));           // any format
        show(back); l_drop(ctx, frame); l_drop(ctx, back);                // 0 1 2 3
    }
    TRY(l_drop(ctx, v));                                                  // done
}
```
```text
0 1 2 3
0 1 2 3
0 1 2 3
```

#### Statuses (`l_status`)

Since ABI 5.

| Name | Value or form | Meaning | Usual cause | Rust | Python |
| --- | --- | --- | --- | --- | --- |
| `L_OK` | `0` | Success: every output is set and `err->len` is 0. | — | `Status::OK` | `l.OK` |
| `L_ARG` | `1` | The call is malformed. | A NULL handle, a value from another context, `size` too small, a nonzero `reserved`, an unknown flag, a negative wait other than `L_WAIT_FOREVER` (`L_NO_WAIT` is valid only in `l_recv`), both `text` and `fn` in a target, unequal table columns. | `Status::ARG` | `l.ARG`; raises `l.ArgError` (also `ValueError`) |
| `L_TYPE` | `2` | Wrong type or kind. | `l_unbox`, `l_span` or `l_read` with a type other than the value's; `l_field` on a non-table. | `Status::TYPE` | `l.TYPE`; `l.TypeMismatch` (also `TypeError`) |
| `L_RANGE` | `3` | Outside the valid range. | An `l_item` index or `l_read` window past the end, an enum code past its domain, a fixed write that is not whole grains, keys and values of different lengths, fd 1010 or more, too many call arguments, a socket path too long. | `Status::RANGE` | `l.RANGE`; `l.RangeError` (also `IndexError`) |
| `L_MISSING` | `4` | A looked-up name is not there. | `l_field` with no such column. | `Status::MISSING` | `l.MISSING`; `l.Missing` (also `KeyError`) |
| `L_UNSUPPORTED` | `5` | Not available on this provider, endpoint or platform. | `L_HOST` or `l_enums` from a client, a reply over IPC that is or holds a function, `L_SHM` outside Linux, `L_FN` over IPC, `l_send` on `L_HOST`, `l_start`, `l_stop`, `l_send`, `l_recv` or `l_sock` inside a plugin, `l_recv` on a watch while another call of its context runs, `abi` 0 or another ABI. | `Status::UNSUPPORTED` | `l.UNSUPPORTED`; `l.Unsupported` (also `NotImplementedError`) |
| `L_COPY` | `6` | The lanes cannot be lent or transferred; the value is still live. | `l_span` on a stored (compressed) or symbol vector, or a transfer of a vector that is not eligible and exclusive: use `l_read`. `l_read` with `L_ANY` on a list whose items are not in memory: use `l_item`. | `Status::COPY` | `l.COPY`; `l.CopyRequired` |
| `L_AGAIN` | `7` | Nothing is ready yet; the connection is kept. | `l_recv` with `L_NO_WAIT`, or a signal during `l_recv`. From a watch callback: keep the watch. | `Status::AGAIN` | `l.AGAIN`; `l.Again` (also `BlockingIOError`) |
| `L_TIMEOUT` | `8` | A deadline passed. | `l_recv`'s own `ms` (connection kept); a reply or send deadline (connection closed). | `Status::TIMEOUT` | `l.TIMEOUT`; `l.Timeout` (also `TimeoutError`) |
| `L_CLOSED` | `9` | The connection or context is closed. | The peer left, an earlier failure closed it, a signal under `L_INTERRUPT`, a watch that has ended, an embedded `l_start` after `l_stop`, a context or connection from before a [fork](#fork). From a watch callback: end the watch quietly. | `Status::CLOSED` | `l.CLOSED`; `l.Closed` (also `ConnectionError`) |
| `L_THREAD` | `10` | Wrong thread; nothing was done. | An owner-only call off the owner, `l_eval`/`l_call` on `L_HOST` off the interpreter thread, `l_stop` of a plugin context. | `Status::THREAD` | `l.THREAD`; `l.WrongThread` |
| `L_BUSY` | `11` | Something is already active; nothing was done. | A second embedded `l_start`, `l_stop` inside another call of its context, a descriptor L already reads, `l_close`/`l_recv`/`l_stop` inside the watch's own callback. | `Status::BUSY` | `l.BUSY`; `l.Busy` |
| `L_IO` | `12` | The operating system reported an I/O failure, or an IPC reply is damaged. | A socket read or write error, a reply that is not a valid L frame. | `Status::IO` | `l.IO`; `l.IOFailure` (also `OSError`) |
| `L_REMOTE` | `13` | The other L process answered with an error (text in `err`). | An L error in a query over IPC, or a refused login. | `Status::REMOTE` | `l.REMOTE`; `l.RemoteError` |
| `L_ENGINE` | `14` | The in-process interpreter reported an error (text in `err`). | An L error in `l_eval` or `l_call` on `L_HOST`. | `Status::ENGINE` | `l.ENGINE`; `l.EngineError` |
| `L_LIMIT` | `15` | A size or resource limit. | A refused allocation, a value, list or frame too large, too many columns, `'limit` in-process. | `Status::LIMIT` | `l.LIMIT`; `l.LimitError` |
| `L_CALLBACK` | `16` | A callback failed without a status of its own. | A plugin returning `L_OK` without a value, a Rust panic, a Python exception that is not an `l.Error`. | `Status::CALLBACK` | `l.CALLBACK`; `l.CallbackError` |
| `L_OVERLAP` | `17` | Two writes to a fixed writer overlap; nothing was committed. | `l_write` to grains already written. | `Status::OVERLAP` | `l.OVERLAP`; `l.Overlap` |
| `L_INCOMPLETE` | `18` | A fixed writer was sealed with grains unwritten; the writer is used up. | `l_seal` before every grain was written. | `Status::INCOMPLETE` | `l.INCOMPLETE`; `l.Incomplete` |
| `L_UNKNOWN` | the string `"L_UNKNOWN"` (not a constant) | What `l_status_name` returns for a code past `L_INCOMPLETE`. | A status from a newer library. | `Status::name()` | `l.status_name(code)` |

```c example
static void example(void) {                                                                      // the codes are 0 to 18, without a gap
    l_status all[] = { L_OK, L_ARG, L_TYPE, L_RANGE, L_MISSING, L_UNSUPPORTED, L_COPY, L_AGAIN,  // 0 to 7
        L_TIMEOUT, L_CLOSED, L_THREAD, L_BUSY, L_IO, L_REMOTE, L_ENGINE, L_LIMIT, L_CALLBACK,    // 8 to 16
        L_OVERLAP, L_INCOMPLETE };                                                               // 17 and 18
    int n = (int)(sizeof all / sizeof *all), same = 1;                                           // how many
    for (int i = 0; i < n; i++) same &= all[i] == i;                                             // each equals its place
    printf("%d %d %s\n", n, same, l_status_name(all[n - 1]));                                    // the last one's name
}
```
```text
19 1 L_INCOMPLETE
```

#### Element types (`l_type`)

Since ABI 5.

Each lane's C layout is shown. Timestamp, month, date and datetime count from
2000.01.01; timespan, minute, second and time are durations or times of day.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_ANY` | `0` | No lane type: the generic null `::` is an `L_ATOM` of type `L_ANY`. In `l_read` it asks for the items of a general list. | `l::sys::L_ANY` | `l.ANY` (`l.Type`) |
| `L_BOOL` | `1` | Boolean, `uint8_t` 0 or 1. | `Bool` | `l.BOOL` |
| `L_GUID` | `2` | GUID, 16 bytes. | `Guid([u8; 16])` | `l.GUID` |
| `L_BYTE` | `4` | Byte, `uint8_t`. | `u8` | `l.BYTE` |
| `L_I16` | `5` | Short, `int16_t`. | `i16` | `l.I16` |
| `L_I32` | `6` | Int, `int32_t`. | `i32` | `l.I32` |
| `L_I64` | `7` | Long, `int64_t`. | `i64` | `l.I64` |
| `L_F32` | `8` | Real, `float`. | `f32` | `l.F32` |
| `L_F64` | `9` | Float, `double`. | `f64` | `l.F64` |
| `L_CHAR` | `10` | Char, one byte (`char`). | `Char(u8)` | `l.CHAR` |
| `L_SYM` | `11` | Symbol: an `l_bytes` per lane, borrowing the value on the way out; read with `l_read`. | `Sym` | `l.SYM` |
| `L_TIMESTAMP` | `12` | Timestamp, `int64_t` nanoseconds. | `Timestamp(i64)` | `l.TIMESTAMP` |
| `L_MONTH` | `13` | Month, `int32_t` months. | `Month(i32)` | `l.MONTH` |
| `L_DATE` | `14` | Date, `int32_t` days. | `Date(i32)` | `l.DATE` |
| `L_DATETIME` | `15` | Datetime, `double` days. | `Datetime(f64)` | `l.DATETIME` |
| `L_TIMESPAN` | `16` | Timespan, `int64_t` nanoseconds. | `Timespan(i64)` | `l.TIMESPAN` |
| `L_MINUTE` | `17` | Minute, `int32_t` minutes. | `Minute(i32)` | `l.MINUTE` |
| `L_SECOND` | `18` | Second, `int32_t` seconds. | `Second(i32)` | `l.SECOND` |
| `L_TIME` | `19` | Time, `int32_t` milliseconds. | `Time(i32)` | `l.TIME` |
| `L_ENUM` | `20` | Enum: `int32_t` codes into a symbol domain (`l_enums`, `l_parts`). | `EnumCode(i32)` | `l.ENUM` |

In C each type has a null lane, `L_NULL_` and the type's name:

| Name | Value |
| --- | --- |
| `L_NULL_BOOL`, `L_NULL_BYTE` | 0, which is also an ordinary value. |
| `L_NULL_GUID` | `{0}`, the initializer of a `uint8_t[16]`. |
| `L_NULL_CHAR` | A space. |
| `L_NULL_SYM` | An empty name: test `len == 0`. |
| `L_NULL_I16`, `L_NULL_I32`, `L_NULL_I64` | The type's minimum. |
| `L_NULL_F32`, `L_NULL_F64` | A NaN: test with `isnan`; both need `<math.h>`. |
| `L_NULL_TIMESTAMP`, `L_NULL_TIMESPAN` | `L_NULL_I64`. |
| `L_NULL_DATETIME` | `L_NULL_F64`. |
| `L_NULL_MONTH`, `L_NULL_DATE`, `L_NULL_MINUTE`, `L_NULL_SECOND`, `L_NULL_TIME`, `L_NULL_ENUM` | `L_NULL_I32`. |

An atom of each type, made of its null:

```c example
static void example(void) {                                                                   // one null of each type
    uint8_t bo = L_NULL_BOOL, by = L_NULL_BYTE, ch = L_NULL_CHAR, gu[16] = L_NULL_GUID;       // bytes
    int16_t i16 = L_NULL_I16; int32_t i32 = L_NULL_I32; int64_t i64 = L_NULL_I64;             // integers
    float f32 = L_NULL_F32; double f64 = L_NULL_F64; l_bytes sym = L_NULL_SYM;                // NaNs, no name
    int64_t ts = L_NULL_TIMESTAMP, sp = L_NULL_TIMESPAN; double dt = L_NULL_DATETIME;         // long, float
    int32_t mo = L_NULL_MONTH, da = L_NULL_DATE, mi = L_NULL_MINUTE;                          // int lanes
    int32_t se = L_NULL_SECOND, ti = L_NULL_TIME, en = L_NULL_ENUM;                           // int lanes
    struct { l_type type; const void *lane; } all[] = {                                       // a type and one lane of it
        { L_BOOL, &bo }, { L_GUID, gu }, { L_BYTE, &by }, { L_I16, &i16 }, { L_I32, &i32 },   // 1 to 6
        { L_I64, &i64 }, { L_F32, &f32 }, { L_F64, &f64 }, { L_CHAR, &ch }, { L_SYM, &sym },  // 7 to 11
        { L_TIMESTAMP, &ts }, { L_MONTH, &mo }, { L_DATE, &da }, { L_DATETIME, &dt },         // 12 to 15
        { L_TIMESPAN, &sp }, { L_MINUTE, &mi }, { L_SECOND, &se }, { L_TIME, &ti } };         // 16 to 19
    l_val v; l_meta m;                                                                        // each value in turn
    for (size_t i = 0; i < sizeof all / sizeof *all; i++) {                                   // 18 types
        TRY(l_atom(ctx, all[i].type, all[i].lane, &v, &err));                                 // copies the lane
        show(v); TRY(l_drop(ctx, v));                                                         // L's own spelling
    }
    TRY(l_eval(host, L_STR("dom:`a`b"), &v, &err)); TRY(l_drop(ctx, v));                      // an enum needs a domain
    TRY(l_enums(ctx, L_STR("dom"), &en, 1, L_NONE, &v, &err));                                // and has no atom from C
    TRY(l_info(ctx, v, &m, &err));                                                            // its type
    printf("%d ", m.type == L_ENUM); TRY(l_drop(ctx, v));                                     // 1
    TRY(l_eval(host, L_STR("::"), &v, &err));                                                 // the generic null
    TRY(l_info(ctx, v, &m, &err));                                                            // has no lane type
    printf("%d\n", m.type == L_ANY); TRY(l_drop(ctx, v));                                     // 1
}
```
```text
0b
00000000-0000-0000-0000-000000000000
0x00
0Nh
0Ni
0N
0Ne
0n
" "
`
0Np
0Nm
0Nd
0Nz
0Nn
0Nu
0Nv
0Nt
1 1
```

#### Kinds (`l_kind`, in `l_meta.kind`)

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_ATOM` | `1` | One lane. | `l::sys::L_ATOM` | `l.ATOM` (`l.Kind`) |
| `L_VECTOR` | `2` | A typed vector. | `l::sys::L_VECTOR` | `l.VECTOR` |
| `L_LIST` | `3` | A general list. | `l::sys::L_LIST` | `l.LIST` |
| `L_DICT` | `4` | A dictionary. | `l::sys::L_DICT` | `l.DICT` |
| `L_TABLE` | `5` | A table; `len` is the row count. | `l::sys::L_TABLE` | `l.TABLE` |
| `L_KEYED` | `6` | A keyed table. | `l::sys::L_KEYED` | `l.KEYED` |
| `L_OTHER` | `7` | Anything else, such as a function. | `l::sys::L_OTHER` | `l.OTHER` |

```c example
static void example(void) {                                                     // one value of each kind
    struct { l_bytes source; l_kind kind; } all[] = {                           // source text and what it makes
        { L_STR("42"), L_ATOM }, { L_STR("1 2 3"), L_VECTOR },                  // one lane, many lanes
        { L_STR("(1;`a)"), L_LIST }, { L_STR("`a`b!1 2"), L_DICT },             // mixed items, a dictionary
        { L_STR("([]a:1 2)"), L_TABLE }, { L_STR("([k:1 2]a:3 4)"), L_KEYED },  // tables
        { L_STR("{x+1}"), L_OTHER } };                                          // a function
    for (int i = 0; i < 7; i++) {                                               // look at each
        l_val v; l_meta m; TRY(l_eval(host, all[i].source, &v, &err));          // make it
        TRY(l_info(ctx, v, &m, &err));                                          // describe it
        printf("%d", m.kind == all[i].kind); TRY(l_drop(ctx, v));               // 1 each time
    }
    printf("\n");                                                               // seven kinds
}
```
```text
1111111
```

#### Attributes and claims (`l_attr`)

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_NONE` | `0` | No attribute. | `Attr::None` | `l.NONE` (`l.Attr`) |
| `L_SORTED` | `1` | `` `s# ``: ascending. | `Attr::Sorted` | `l.SORTED` |
| `L_UNIQUE` | `2` | `` `u# ``: no repeats. | `Attr::Unique` | `l.UNIQUE` |
| `L_PARTED` | `3` | `` `p# ``: equal items adjacent; `l_fill` rebuilds the lanes to apply it. | `Attr::Parted` | `l.PARTED` |
| `L_GROUPED` | `4` | `` `g# ``: grouped, with an index. | `Attr::Grouped` | `l.GROUPED` |

```c example
static void example(void) {                                              // the same data with each attribute
    l_attr all[] = { L_NONE, L_SORTED, L_UNIQUE, L_PARTED, L_GROUPED };  // the five
    int64_t n[] = { 1, 2 }; l_val v;                                     // satisfies them all
    for (int i = 0; i < 5; i++) {                                        // one vector each
        TRY(l_array(ctx, L_SLICE(L_I64, n, 2), all[i], &v, &err));       // L checks the claim
        show(v); TRY(l_drop(ctx, v));                                    // L writes the attribute
    }
}
```
```text
1 2
`s#1 2
`u#1 2
`p#1 2
`g#1 2
```

#### Meta flags (`l_meta.flags`)

Since ABI 5.

A set flag is a known fact; a clear flag says nothing.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_STORED` | `1u << 0` | The vector is stored (compressed), so `l_span` answers `L_COPY`. | `l::sys::L_STORED` | `l.STORED` (`l.MetaFlag`) |
| `L_NO_NULLS` | `1u << 1` | The value is known to hold no nulls: set on an empty `L_I16`..`L_F64` vector and on one whose null scan found none. | `Meta::no_nulls()` | `l.NO_NULLS` (`l.MetaFlag`) |

```c example
static void example(void) {                                                     // an empty vector, and one that a client built
    l_val v; l_meta m; l_opts opts = L_CLIENT_OPTS; l_ctx *client;              // a second context
    l_spec spec = { L_I64, L_NONE, L_FIXED, 1 << 20 }; l_build_out b;           // a million null longs
    TRY(l_eval(host, L_STR("0#0"), &v, &err));                                  // no lane, so no null
    TRY(l_info(ctx, v, &m, &err)); TRY(l_drop(ctx, v));                         // its flags
    printf("%d %d\n", (m.flags & L_NO_NULLS) != 0, (m.flags & L_STORED) != 0);  // 1 0
    TRY(l_start(&opts, &client, &err)); TRY(l_build(client, spec, &b, &err));   // a writer there
    TRY(l_nulls(b.writer, 0, L_I64, spec.len, &err));                           // all of it null
    TRY(l_seal(&b.writer, &v, &err));                                           // a client compresses it
    TRY(l_info(client, v, &m, &err));                                           // so l_span would give L_COPY
    printf("%d %d\n", (m.flags & L_NO_NULLS) != 0, (m.flags & L_STORED) != 0);  // 0 1
    TRY(l_stop(client));                                                        // v goes too
}
```
```text
1 0
0 1
```

#### Writer modes (`l_build_mode`)

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_FIXED` | `0` | A writer of `len` lanes, written in grains from any thread. | `Build::Fixed(len)` | `l.FIXED` (`l.BuildMode`) |
| `L_STREAM` | `1` | A writer that appends on the owner thread; `len` must be 0. | `Build::Stream` | `l.STREAM` (`l.BuildMode`) |

```c example
static void example(void) {                                                                   // the grain tells the modes apart
    l_spec fixed = { L_I64, L_NONE, L_FIXED, 100 }, stream = { L_I64, L_NONE, L_STREAM, 0 };  // both
    l_build_out f, s;                                                                         // two writers
    TRY(l_build(ctx, fixed, &f, &err)); TRY(l_build(ctx, stream, &s, &err));                  // open at once
    printf("%d %d\n", f.grain > 0, s.grain > 0);                                              // whole grains, or any length
    TRY(l_abort(&f.writer)); TRY(l_abort(&s.writer));                                         // not needed
}
```
```text
1 0
```

#### ABI, limits and diagnostics

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_ABI_VERSION` | `5` | The ABI this header declares; goes in every record's `abi` field and is what `l_abi` returns. | `l::sys::L_ABI_VERSION` | `l.ABI_VERSION` |
| `L_ERR_CAP` | `256` | The most diagnostic bytes `l_err.message` holds. | `l::sys::L_ERR_CAP` | `l.ERR_CAP` |
| `L_ERR_ARG(e)` | `(int)(e).len, (const char *)(e).message` | Expands to the two arguments for `"%.*s"`; reads `e` twice. | `Error`'s `Display` (`{}`) | `str(error)` |

```c example
static void example(void) {                                                                 // a header from another ABI
    l_opts opts = L_CLIENT_OPTS; l_ctx *c; l_err e;                                         // a text of our own
    printf("%d %d\n", (int)opts.abi == L_ABI_VERSION, (int)sizeof e.message == L_ERR_CAP);  // 1 1
    opts.abi = L_ABI_VERSION + 1;                                                           // a future one
    l_status s = l_start(&opts, &c, &e);                                                    // the library doesn't have it
    printf("%s\n", l_status_name(s));                                                       // the caller can check for this
    s = l_eval(host, L_STR("'oops"), &(l_val){ 0 }, &e);                                    // an error with a text
    printf("%.*s\n", L_ERR_ARG(e));                                                         // its length and its bytes
}
```
```text
1 1
L_UNSUPPORTED
oops
```

#### Bytes, slices and call targets

Since ABI 5.

The C forms are compound literals; under C++ they are `l_bytes{ ... }`,
`l_slice{ ... }` and `l_target{ ... }` with the same members.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_STR(s)` | `((l_bytes){ (const uint8_t *)("" s), sizeof("" s) - 1 })` | An `l_bytes` of a string literal, without its NUL. Literals only. | `b"text"` or any `AsRef<[u8]>` | a `str` or `bytes` |
| `L_BYTES(p, n)` | `((l_bytes){ (const uint8_t *)(p), (size_t)(n) })` | An `l_bytes` of `n` bytes at runtime pointer `p`. | `&buf[..n]` | a bytes-like object |
| `L_SLICE(t, p, n)` | `((l_slice){ (l_type)(t), (size_t)(n), (p) })` | An `l_slice` of `n` lanes of type `t` at `p`; `p` NULL is a null run for `l_write`. | `&[T]` | a buffer or sequence, with a type argument |
| `L_NAME(s)` | `((l_target){ L_STR(s), 0 })` | An `l_call` target naming a function by a literal dotted name. | `"name"` or `Target::Name(b"name")` | a `str` name |
| `L_FN(v)` | `((l_target){ { NULL, 0 }, (v) })` | An `l_call` target applying a function value `v` (`L_HOST` or `L_WATCH`). | `Target::Handle(v.as_ref())` | an `l.Val` |

```c example
static void example(void) {                                                      // text and lanes by length
    char typed[] = "til 4 and more"; int64_t n[] = { 1, 2, 3 };                  // text with a tail, lanes
    l_val v, f, r;                                                               // values, a function, a result
    TRY(l_eval(host, L_BYTES(typed, 5), &v, &err)); show(v); l_drop(ctx, v);     // til 4
    TRY(l_array(ctx, L_SLICE(L_I64, n, 3), L_NONE, &v, &err));                   // three lanes
    TRY(l_call(host, L_NAME("sum"), &v, 1, &r, &err)); show(r); l_drop(ctx, r);  // by name
    TRY(l_eval(host, L_STR("{x*x}"), &f, &err));                                 // a literal's length is known
    TRY(l_call(host, L_FN(f), &v, 1, &r, &err)); show(r); l_drop(ctx, r);        // by value
    l_drop(ctx, v); l_drop(ctx, f);                                              // the last two
}
```
```text
0 1 2 3
6
1 4 9
```

#### Plugin macros

Since ABI 5. Both are in the plugin under
[`l_abi` and `l_plugin_NAME`](#l_abi-and-l_plugin_name) and in the last example
under [Types and records](#types-and-records).

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_ABI()` | `L_LINKAGE L_EXPORT int l_abi(void) { ... return L_ABI_VERSION; }`, holding a `volatile` reference to `l_start` | Defines the ABI witness once per plugin; the host supplies `l_start` at load time. | `l::abi!()` | — |
| `L_PLUGIN(name)` | `L_LINKAGE L_EXPORT l_status l_plugin_##name(l_ctx *ctx, const l_val *args, size_t len, l_val *out, l_err *err)` | Opens the definition of entry point `l_plugin_name`, which L binds with `2:`. | `l::plugin!(name, handler)` | — |

#### Export and portability helpers

Since ABI 5.

| Name | Value or form | Meaning | Rust | Python |
| --- | --- | --- | --- | --- |
| `L_EXPORT` | `__attribute__((visibility("default")))` on GCC and clang; empty elsewhere | Marks each exported call (and the plugin functions) as visible. | — | — |
| `L_ALIGN(n)` | `__attribute__((aligned(n)))` on GCC and clang; else `alignas(n)` (C++11), `_Alignas(n)` (C11), `__declspec(align(n))` (MSVC); else `#error` | Gives `l_meta` its 16-byte alignment; a compiler with none of these fails the build instead of misaligning. | — | — |
| `L_LINKAGE` | `extern "C"` under C++; empty in C | C linkage for the functions `L_ABI` and `L_PLUGIN` define. | — | — |

`L_ABI`, `L_PLUGIN`, `L_EXPORT`, `L_ALIGN` and `L_LINKAGE` are in the last
example under [Types and records](#types-and-records).
