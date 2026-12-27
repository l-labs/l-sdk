# L IPC client measurements

## Contents

- [Automatic local reads](#automatic-local-reads)
- [Cost of the copy](#cost-of-the-copy)
- [100 million rows over `L_LOCAL`](#100-million-rows-over-l_local)
- [Reproduce](#reproduce)

## Automatic local reads

An `L_LOCAL` connection on Linux can receive large columns without reading
them from a socket. The server copies each such column once into a new memory
file and passes its descriptor. The client maps the file into its own memory.
Each reply is a new file, so a repeated request copies again and maps again.

An `L_SHM` connection does the same, but fails if the server doesn't support it.
See [connection options and limits](SDK.md#mapped-replies-on-linux) for the
columns that qualify.

## Cost of the copy

These times are from one Linux x86-64 machine. The client reads a vector of
16,777,217 floats (128 MiB) from a new server and sums it.

| Connection | First read | Repeated |
| --- | ---: | ---: |
| `L_LOCAL` | 22.3 ms | 22.6–24.1 ms |
| `L_TCP` | 86–110 ms | 86–110 ms |

The copy costs about 10 ms per 128 MiB, most of it the kernel's zeroing
of fresh memory. The server copies when it replies, not when it makes a
column.

## 100 million rows over `L_LOCAL`

Eight columns of 64-bit integers occupy **6,400,000,000 bytes** (5.96 GiB). The
server copies them into eight files. The copy stays in shared memory, beside
the server's own table, until the client releases it. The usual
[IPC limits](SDK.md#mapped-replies-on-linux) apply. Measure it on your machine
with the
[100-million-row command](../ffi/python/bench/ipc/README.md#verify-a-100-million-row-table).

A reply is the client's own copy. It keeps its values when the server changes
the table and after the connection closes, for as long as you hold it. Several
threads can read from a server at once, each with a context and a connection
of its own: see
[Using IPC from multiple threads](SDK.md#using-ipc-from-multiple-threads).

## Reproduce

Run this from the root of this repository, with `L_LIB_DIR` set to the
release SDK's `lib/`, the release's L executable saved as `l` and its
client wheel in the current directory.

```sh
# Start the IPC benchmark
# Use the local executable and Linux client library
# Measure shared memory with the client wheel
# Pin the two processes and repeat bulk reads
python3 ffi/python/bench/ipc/run.py \
  --sdk-root "$PWD" --exe ./l --lib "$L_LIB_DIR/libl.so" \
  --python-wheel l_client-*-cp310-abi3-*.whl --transports shm \
  --server-cpu 8 --client-cpu 10 --runs 7 --bulk-iterations 21 \
  --bulk-warmup 3 --server-data --table-mib 64 --peak-rss --json auto.json      # Warm up before recording table timings and peak memory
```

Choose two available CPUs. Omit `--table-mib 64` for the 2 MiB vector. Use a
new JSON file per run. An `L_LOCAL` connection uses mapped replies where it
can; `--mapped` makes the run fail when the server doesn't have them.

Use `--scan` in place of `--server-data` for the separate TCP upload
workflow. See [IPC benchmark instructions](../ffi/python/bench/ipc/README.md)
for timing boundaries.

The USDT probe `sdk__reply` names how each reply landed. With `how` 3, the server copied each
column once into a sealed file and offered the files; `x` is the column count.
With `how` 2, the client mapped a column; `x` is its type. With `how` 1, the lanes stayed in place.
Profile separately from latency runs.
