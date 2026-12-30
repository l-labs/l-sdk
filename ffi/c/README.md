# L SDK for C

An L value fits in a 64-bit handle. The million integers it represents
can stay exactly where they are.

[`l.h`](l.h) is the public header for C99 and C++17. It declares the 32
SDK calls, ABI 5, for 64-bit Unix systems.

| Library | Link | Use |
| --- | --- | --- |
| `libl` | `-ll` | Create values locally and query an L server |
| `libembedl` | `-lembedl` | Embed the interpreter and optionally connect to servers |

Link one provider. Both export the same symbols.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

**[Set it up](SETUP.md)**: get the SDK, compile a first program, run it.

## Contents

- [Examples](#examples)
- [Feed handler](#feed-handler)
- [Ownership in brief](#ownership-in-brief)

## Examples

| Source | Shows |
| --- | --- |
| [`01_ipc_client.c`](examples/01_ipc_client.c) | One client program: queries, a table each way, an async send, errors |
| [`02_embed.c`](examples/02_embed.c) | L in this process |
| [`03_plugin.c`](examples/03_plugin.c) | A verb for L: a moving average, loaded with `2:` |
| [`04_fuse.c`](examples/04_fuse.c) | A plugin that multiplies two columns and sums the products in one parallel pass, also over compressed columns |
| [`05_build.c`](examples/05_build.c) | A table made in parts: a writer that several threads fill, a stream, nulls, an enum column |
| [`06_feed.c`](examples/06_feed.c) | A socket feed on L's event loop |
| [`07_local.c`](examples/07_local.c) | A server on the same machine: the Unix socket and shared memory |
| [`08_items.c`](examples/08_items.c) | The items of a general list, such as a column of strings, without a handle for each |
| [`client/`](examples/client) 01 to 07 | One client topic each, [listed here](../README.md#examples) |

In a checkout, build and run them all against the L
executable: `$assets` is the folder of the downloads from Set up. The script
starts and stops the servers it needs and prints PASS or FAIL for each.

```sh
make -C ffi/c/examples                                                          # Build every example with the libraries in L_LIB_DIR
L_BIN="$assets/l" ffi/c/examples/run_all.sh                                     # Run them all; nonzero if one fails
```

## Feed handler

[`06_feed.c`](examples/06_feed.c) hands a socket to L's event
loop with `L_WATCH_OPTS` and appends each batch of lines to a table;
[`06_feed.q`](examples/06_feed.q) opens with the two commands that build
and run it. See
[Feed handlers](../../docs/SDK.md#feed-handlers-watching-a-file-descriptor).
A whole one, [`feed.c`](../../examples/feed/c/feed.c), stands between a source
and a tickerplant and goes on after either has failed: see
[Feedhandlers from end to end](../../examples/feed/README.md).

## Ownership in brief

- Initialize option records with the `L_*_OPTS` macros.
- A context owns values. A connection selects where queries run.
- A successful value output belongs to the caller. Release it with
  `l_drop` or release the context with `l_stop`.
- `l_span` borrows existing storage. On `L_COPY`, use `l_read`.
- `l_read` with `L_ANY` gives the items of a general list, without a handle
  for each. They borrow the list. `kind` and `type` say what `as` holds; a vector
  whose `as.data` is NULL can't be lent: use `l_item`.
- A C `l_fill` failure after the callback leaves an owned output for
  the caller to drop.
- Check `l_status`. `l_err` carries up to 256 diagnostic bytes.

See the [SDK guide](../../docs/SDK.md) for
[connection examples](../../docs/SDK.md#your-first-program),
[all 32 calls](../../docs/SDK.md#the-32-calls),
[ownership and errors](../../docs/SDK.md#ownership-and-errors),
[native plugins](../../docs/SDK.md#export-a-plugin) and
[USDT probes](../../docs/SDK.md#usdt-probes), with which a tracer watches a
running program.
