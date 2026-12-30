# ffi: other languages talking to L

`ffi/` holds L's foreign function interfaces: one directory per language,
each with its own README. `fdi/` beside it holds the foreign data
interfaces, the file formats L reads and writes. [docs/SDK.md](../docs/SDK.md)
is the guide to the 32-call native ABI that the C, Rust and Python SDKs share,
and [docs/guides](../docs/guides) runs each language from a release;
[LICENSE](LICENSE) covers every directory here but [`sql/`](sql), which is under
the [Apache License 2.0](sql/LICENSE).

**[`c/`](c)**: the C SDK. [`l.h`](c/l.h) is its one public header (C99, C++17,
ABI 5). Two providers implement it, shipped as libraries with each release:
`libembedl`, which embeds L in the calling process, and `libl`, the IPC-only
client. A program links one of them, never both. A plugin loaded with `2:`
links neither: it gets its SDK calls from the host.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

**[`rust/`](rust)**: the Rust SDK, the `l-native` crate (library name `l`):
raw declarations in `l::sys` and typed wrappers over them, with the ABI locked
against `l.h` in [`abi.lock`](rust/abi.lock). A plugin builds it with
`default-features = false` and links neither provider. Beside the client
examples it has a [plugin and a feed handler](rust/README.md#examples).

**[`python/`](python)**: the Python SDK, the `l` package (PyO3 over the Rust
crate). Two wheels install it: `l-native` loads `libembedl`, `l-client`
(in `python/client`) loads `libl`. [lPy](python/lpy) lets L and Python call
each other in one process.

**[`sql/`](sql)**: the SQL plugin, `libl_sql` with `sql.q`. It queries L tables
in PostgreSQL's or ClickHouse's SQL.

**[Client examples](#examples)**: the same small programs in C, Rust
and Python (connect, call, build, read, async, errors, threads),
each run against an L server.

**[`dbg/lsp/`](../dbg/lsp/README.md)**: a language server for q, run by L. The same
page sets up the servers of C, Rust and Python.

**[`dbg/vscode/`](../dbg/vscode/README.md)**: the editor client. A VS Code extension that attaches
to an L process's debug port over DAP; the release ships it as a `.vsix`. It
also debugs the [L side of a Python program](python/lpy/README.md#debugging).

**[`../fdi/`](../fdi)**: foreign data formats. [`fdi/parquet`](../fdi/parquet)
is `libl_parquet`, the Apache Parquet reader and writer, a Rust plugin over
the Rust SDK whose functions are `.pq`. [`fdi/clickhouse`](../fdi/clickhouse)
is `libl_clickhouse`, the same for ClickHouse's files, under `.ch`.

The release packs the C and Rust pieces into one SDK archive per platform
and CPU, such as `l-sdk-<version>-lin-avx2.tar.gz`, with its own README.
The plugins come as archives of their own, `l-parquet`, `l-clickhouse` and
`l-sql`, and [lPy](python/lpy/SETUP.md) as a Python wheel. The [tracing guide](../docs/guides/Tracing.md) shows how to watch
each of these interfaces at work.

## Contents

- [Examples](#examples)
  - [Run them](#run-them)
  - [Reading the code](#reading-the-code)

## Examples

Small programs that talk to an L server through the client SDK, written
three times: in C against [`l.h`](c/l.h) and `libl`, in Rust against the
[`l` crate](rust/l.rs) in client mode, and in Python against the
`l-client` wheel (`import l`). The same number does the same thing in
every language, so you can read one and find its twin in the other two.

| # | C | Rust | Python | Shows |
| --- | --- | --- | --- | --- |
| 01 | [01_connect.c](c/examples/client/01_connect.c) | [01_connect.rs](rust/examples/client/01_connect.rs) | [01_connect.py](python/examples/client/01_connect.py) | Start a client, connect, evaluate, read the answer, close |
| 02 | [02_call.c](c/examples/client/02_call.c) | [02_call.rs](rust/examples/client/02_call.rs) | [02_call.py](python/examples/client/02_call.py) | Call a named function with arguments; read the table back column by column |
| 03 | [03_build.c](c/examples/client/03_build.c) | [03_build.rs](rust/examples/client/03_build.rs) | [03_build.py](python/examples/client/03_build.py) | Build three vectors, a dictionary and a table here; store them with `send` and `call` |
| 04 | [04_read.c](c/examples/client/04_read.c) | [04_read.rs](rust/examples/client/04_read.rs) | [04_read.py](python/examples/client/04_read.py) | Borrow a large vector without a copy (`span`); copy in blocks (`read`) on `L_COPY`; try to keep a lease past stop |
| 05 | [05_async.c](c/examples/client/05_async.c) | [05_async.rs](rust/examples/client/05_async.rs) | [05_async.py](python/examples/client/05_async.py) | Send without waiting for a reply; receive with a timeout; poll the connection's descriptor |
| 06 | [06_errors.c](c/examples/client/06_errors.c) | [06_errors.rs](rust/examples/client/06_errors.rs) | [06_errors.py](python/examples/client/06_errors.py) | Refused connection, remote error, timeouts, type, range, missing field, closed connection |
| 07 | [07_threads.c](c/examples/client/07_threads.c) | [07_threads.rs](rust/examples/client/07_threads.rs) | [07_threads.py](python/examples/client/07_threads.py) | One context and one connection per thread |

Each program connects over TCP to the port in its first argument and the host
in its second. Without them it takes the environment variables `L_PORT` and
`L_HOST`, and then port 5010 and `127.0.0.1`, the server of these pages.
A program prints what it got and exits nonzero on any failure; an
SDK failure is printed with its status name (`L_IO: ...`). Every program
defines whatever it needs on the server first, so a bare server is enough.
06 also needs local port 1 to refuse a connection.

### Run them

Do [Set up](../README.md#set-up) and start its server. Then run number 01 with
the README's command for [C](../README.md#c), [Rust](../README.md#rust) or
[Python](../README.md#python), and put another name in it for the others: the
Cargo targets are called `client_02_call` and so on.

[`c/examples/run_all.sh`](c/README.md#examples) runs every C example and starts
the servers itself.

### Reading the code

Every code line carries a comment at column 81 saying what the line does,
what it owns or lends, and which status it can return. The rules behind them:

- A context owns every value and connection it made, on the thread that
  started it. `l_stop` (Rust: dropping `Ctx`; Python: leaving `with`) frees
  them all, so the C examples chain calls with `if (!s)` and stop once.
  A long-running client frees a value as soon as it is done with it:
  `l_drop` in C (05), dropping the `Val` in Rust, `ctx.drop(v)` in Python
  (which also frees a value when its object is collected).
- Values outlive the connection that returned them, until they are dropped
  or their context stops.
- Nothing converts: `unbox`, `span` and `read` need the exact type.
- A `recv` timeout keeps the connection; a reply, or a stalled send, past
  `io_ms` closes it.
- A general list, such as a column of strings, needs no handle for each item:
  `l_read` with `L_ANY` in C ([`08_items.c`](c/examples/08_items.c)),
  `Val::items` in Rust. `l.to_py` does it in Python.
- `span` borrows; `L_COPY` means the storage cannot be lent (it is stored
  compressed, or unaligned), so use `read`. 04 prints which path each
  vector took, and tries to move one vector into a lease that outlives the
  context. `lease          not transferable here` is a pass too: L still
  shares that vector, so it can only be copied.

The full contract is in [docs/SDK.md](../docs/SDK.md) and
[the SDK header](c/l.h).
