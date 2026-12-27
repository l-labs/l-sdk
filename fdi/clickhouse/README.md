# libl_clickhouse (`fdi/clickhouse`)

Reader and writer plugin for L for files in ClickHouse's `Native` format, and
reader for the folders of `MergeTree` tables. It is built as a Rust `cdylib`
against the 32-call L native SDK (`l-native` with `default-features = false`)
and loaded via `2:`.

**[Set it up](https://github.com/l-labs/l-sdk/blob/main/fdi/clickhouse/SETUP.md)**:
one archive to unpack, or a build of your own.

| Path | What it is |
| --- | --- |
| `ch.q` | The functions `.ch`; it needs `plan.q`, which the archive has beside it and a checkout in `fdi/shared` |
| `examples/` | Scripts that each show one task and what it prints |
| `tests/`, `src/` | The checks, and the library's source: only in the repository, like the Cargo files |
| `LICENSE`, `NOTICE` | Ours, and those of the crates inside the library |

The library exports `l_abi` and five plugin entry points
(`l_plugin_ch_meta`, `l_plugin_ch_read`, `l_plugin_ch_rg`,
`l_plugin_ch_stream`, `l_plugin_ch_write`), which `ch.q` binds under `.ch`.

The download, `l-clickhouse-VERSION-lin-x86_64.tar.gz` or
`l-clickhouse-VERSION-mac-arm64.tar.gz`, unpacks to one folder and has nothing
to build. Start L there, with the L executable of the same release:

```q
\l ch.q                                                                         / Defines .ch and finds the library beside it
.ch.write[([]sym:`A`B`A;qty:1 2 3);`:demo.native];                              / Make a file to read
show select sum qty by sym from .ch.read`:demo.native                           / Query it
```

```text
sym| qty
---| ---
A  | 4
B  | 2
```

The [ClickHouse guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/ClickHouse.md)
describes every function, option and type, and the errors that you can cure.

## Contents

- [Compression](#compression)
- [Replacing a table or a file](#replacing-a-table-or-a-file)
- [Probe for a tracer](#probe-for-a-tracer)
- [Tests](#tests)
- [Hooks](#hooks)
- [Documentation](#documentation)

## Compression

The library carries its codecs inside: on Linux it needs only the C library
and `libgcc_s`. Building it takes Rust and a C compiler, for the C source of
zstd.

| | Codecs |
|---|---|
| Read, in `MergeTree` parts and framed `Native` files | none, LZ4, LZ4HC, ZSTD, Delta, DoubleDelta, Gorilla, T64, ALP and chains of them |
| Read, whole files | `.native.lz4`, `.native.zst` |
| Write | `none`, `lz4`, `zstd` at level 1 to 22, default 1 |

Another codec raises `nyi: clickhouse codec` with its name. The guide's
[section on compression](https://github.com/l-labs/l-sdk/blob/main/docs/guides/ClickHouse.md#compression)
lists them and says what to do.

## Replacing a table or a file

Writing to a new path does not wait for the disk. Replacing an existing table
or file does: the new data is on the disk before the old is deleted, so
replacing a table of 2e7 rows and 8 columns (926 MB) took 1.4 s instead of
0.5 s, and one of 10 rows 8 ms instead of 0.15 ms, measured on the network
disk of a cloud server.

## Probe for a tracer

L has probes of its own, which show each call of the plugin and its time: the
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md)
says how to watch them. Without a tracer, `.ch.st` counts the granules that were read
and skipped.

On Linux the library has a probe, `lfdi:decode__done`: a point in its code that
a tracer can watch while L runs. It fires once for each task that has read a
piece of a column, never for a row. While nobody watches it costs one look at a
number in memory for each task.

| Argument | What it is |
| --- | --- |
| `arg0` | The codec, a text: `lz4`, `zstd`, `none`, or a chain such as `delta+zstd`; `packed` and `-` are explained below |
| `arg1` | The time of the task in ns: reading, unpacking and converting. For text also finding equal texts, or making symbols |
| `arg2` | Rows that it gave to L |
| `arg3` | Bytes that it read from the file, compressed. -1 is unknown |
| `arg4` | The column, a text |

A MergeTree table is stored in blocks, and the bytes are those of the whole
blocks that the task unpacked; marks aren't counted. A block that two tasks need
counts in each that unpacks it. With 0 bytes and the codec `-` the task needed no
block: the last one was still there, or the part doesn't have the column. A
`Native` file has no codec for a column, so its codec is `none`. If the file as a
whole is compressed, it was unpacked before: then the codec is `packed` and the
bytes are -1. A text column can be read a second time, when it has too many
different texts for a dictionary; then it fires again. A task that fails doesn't
fire: the error of L tells why. Nor does the option `where` of `.ch.raw.read`
while it tests a column's values: what it reads for that is told nowhere.

This prints the time in microseconds and the bytes of each column. `LIB` is the
path of the library, and `PID` the process of L, which must have loaded it:
`sudo bpftrace -p PID recipe.bt`, and Ctrl-C at the end. The
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md#which-column-costs-the-time)
shows a run.

```c
usdt:LIB:lfdi:decode__done {
  @us[str(arg4), str(arg0)] = stats((uint64)arg1 / 1000);
  if ((int64)arg3 > 0) { @bytes[str(arg4)] = sum(arg3); } }
```

## Tests

Run the Rust unit tests from the root of the repository:

```sh
cargo test --release --lib --manifest-path fdi/clickhouse/Cargo.toml            # Run the plugin's library tests in release mode
```

Then run the tests in L on the library that Cargo built, each with no worker
thread and with eight. `L` is the path of the L executable. An argument picks
the tests whose names hold it:

```sh
L=/path/to/l sh fdi/clickhouse/tests/run.sh types                               # Leave out the argument to run them all
```

They read tables that three versions of the server recorded, and check that
the library exports its five entries and imports nothing beyond the SDK calls.

The last test attaches a tracer to an L of its own and checks what the probe
says. It needs Linux, `sudo` without a password, and `L_BPFTRACE`, the command of
[bpftrace](https://github.com/bpftrace/bpftrace). Without them it says that it
didn't run.

[`fdi/shared/tests/api.q`](https://github.com/l-labs/l-sdk/blob/main/fdi/shared/tests/api.q) tests that `.ch` and `.pq`
have the same functions, answers and errors. It needs both libraries:

```sh
L_PQ_LIB=/path/to/libl_parquet.so L_CH_LIB=/path/to/libl_clickhouse.so \
  /path/to/l fdi/shared/tests/api.q -s 8                                        # Run every function of both plugins on the same rows
```

## Hooks

`ch.q` loads [`plan.q`](https://github.com/l-labs/l-sdk/blob/main/fdi/shared/plan.q), which it shares with the Parquet
plugin, and sets ``.Q.fdi[`ch]``: the seven functions L calls for a table whose
columns are a `:ch:` handle. They are get, count, one column, every column,
select, meta and the first rows in some order. L loads `ch.q` itself when a
script first uses a `.ch` name or such a handle. It looks for `ch.q` beside the
library that `L_CH_LIB` names, one folder up from there, and in `$LHOME/l64`
(`m64` on a Mac).

## Documentation

See [`docs/SDK.md`](https://github.com/l-labs/l-sdk/blob/main/docs/SDK.md#export-a-plugin)
for the SDK plugin ABI. The
[ClickHouse guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/ClickHouse.md)
installs the plugin from a release and covers `.ch` usage, write options and
type mapping. The scripts in [`examples`](examples) show what they print. Each
reads or writes files of its own, or the small `MergeTree` table in
`examples/server`, and runs with `l examples/NAME.q -q`.
