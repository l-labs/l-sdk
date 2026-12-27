# libl_parquet (`fdi/parquet`)

Apache Parquet reader and writer plugin for L, built as a Rust `cdylib`
against the 32-call L native SDK (`l-native` with `default-features = false`)
and loaded via `2:`.

**[Set it up](https://github.com/l-labs/l-sdk/blob/main/fdi/parquet/SETUP.md)**:
one archive to unpack, or a build of your own.

| Path | What it is |
| --- | --- |
| `pq.q` | The functions `.pq`; it needs `plan.q`, which the archive has beside it and a checkout in `fdi/shared` |
| `examples/` | Scripts that each show one task and what it prints |
| `tests/`, `src/` | The checks, and the library's source: only in the repository, like the Cargo files |
| `LICENSE`, `NOTICE` | Ours, and those of the crates inside the library |

The library exports `l_abi` and five plugin entry points
(`l_plugin_pq_meta`, `l_plugin_pq_read`, `l_plugin_pq_rg`,
`l_plugin_pq_stream`, `l_plugin_pq_write`). [`pq.q`](pq.q) binds them and
holds the `.pq` functions; it needs [`plan.q`](https://github.com/l-labs/l-sdk/blob/main/fdi/shared/plan.q), beside it or
in `../shared`. L loads `pq.q` on the first use of a `.pq` name, if it
lies beside the library that `L_PQ_LIB` names, one folder up from there, or in
`$LHOME/l64` (`m64` on a Mac).

## Contents

- [Compression](#compression)
- [Replacing a table or a file](#replacing-a-table-or-a-file)
- [Probe for a tracer](#probe-for-a-tracer)
- [Tests](#tests)
- [Hooks](#hooks)
- [Documentation](#documentation)

## Compression

The library carries its codecs inside: on Linux it needs only the C library,
`libm` and `libgcc_s`. Building it takes Rust and a C compiler, for the C
source of zstd.

| | Codecs |
|---|---|
| Read | none, zstd, snappy, lz4, gzip, brotli |
| Write | `none`, `zstd` at level 1 to 22 (default 1), `snappy`, `lz4`, `gzip` at level 0 to 9 (default 6) |

The guide's
[section on compression](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Parquet.md#compression)
lists the errors and says what to do.

## Replacing a table or a file

Writing to a new path does not wait for the disk. Replacing an existing table
or file does: the new data is on the disk before the old is deleted, so
replacing a table of 2e7 rows and 8 columns (1.1 GB) took 2.3 s instead of
0.46 s, and one of 10 rows 11 ms instead of 0.4 ms, measured on an NVMe disk.

## Probe for a tracer

L has probes of its own, which show each call of the plugin and its time: the
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md#parquet)
says how to watch them. Without a tracer, `.pq.st` counts the row groups that were
read and skipped.

On Linux the library has a probe, `lfdi:decode__done`: a point in its code that
a tracer can watch while L runs. It fires once for each task that has read a
piece of a column, never for a row. While nobody watches it costs one look at a
number in memory for each task.

| Argument | What it is |
| --- | --- |
| `arg0` | The codec, a text: `none`, `snappy`, `gzip`, `brotli`, `lz4` or `zstd`; several are joined with `+` |
| `arg1` | The time of the task in ns: reading, unpacking and converting |
| `arg2` | Rows that it gave to L |
| `arg3` | Bytes that it read from the file, compressed, with the headers of the pages |
| `arg4` | The column, a text, or `*` for a task that read several |

Small columns that Arrow's reader reads share a task. It can't tell their times
apart, so it fires once, with `*` and the sum of their bytes. `.pq.stream` fires
once for each row group, also with `*`, or with the name if the file has one
column. Its time includes writing the table.
A dictionary that several tasks need counts in each of them. A column can be read
a second time, for example when its dictionary lacks a value; then it fires
again. A task that fails doesn't fire: the error of L tells why.

This prints the time in microseconds and the bytes of each column. `LIB` is the
path of the library, and `PID` the process of L, which must have loaded it:
`sudo bpftrace -p PID recipe.bt`, and Ctrl-C at the end. The
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md#which-column-costs-the-time)
shows a run.

```c
usdt:LIB:lfdi:decode__done {
  @us[str(arg4), str(arg0)] = stats((uint64)arg1 / 1000);
  @bytes[str(arg4)] = sum(arg3); }
```

## Tests

Run the Rust unit tests from the root of the repository:

```sh
cargo test --release --lib --manifest-path fdi/parquet/Cargo.toml               # Run the plugin's library tests in release mode
```

Then run the tests in L, on the library that Cargo built or the one that
`L_PQ_LIB` names. `L` is the path of the L executable:

```sh
L=/path/to/l sh fdi/parquet/tests/run.sh                                        # Types, codecs, ways to read and errors
```

With `L_PQ_LIB` and `L_CH_LIB` set it also runs
[`fdi/shared/tests/api.q`](https://github.com/l-labs/l-sdk/blob/main/fdi/shared/tests/api.q): `.pq` and `.ch` have the same
functions, answers and errors. `fdi/parquet/tests/files` holds files that other
programs wrote; they are read, and also cut short and changed at random, which has to
end in an error or a table and never stops L.

The last test attaches a tracer to an L of its own and checks what the probe
says. It needs Linux, `sudo` without a password, and `L_BPFTRACE`, the command of
[bpftrace](https://github.com/bpftrace/bpftrace). Without them it says that it
didn't run.

## Hooks

`pq.q` loads `plan.q` and sets ``.Q.fdi[`pq]``: the seven functions L calls for
a table whose columns are a `:pq:` handle. They are get, count, one column,
every column, select, meta and the first rows in some order.

## Documentation

See [`docs/SDK.md`](https://github.com/l-labs/l-sdk/blob/main/docs/SDK.md#export-a-plugin) for the SDK plugin
ABI. The [Parquet guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Parquet.md) installs the plugin
from a release and covers `.pq` usage, write options and type mapping.
The scripts in [`examples`](examples) each read or write files of their own
and show what they print.
