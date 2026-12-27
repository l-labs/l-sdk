# Read and write Parquet files from L

Use the [Parquet plugin](../../fdi/parquet/README.md) to query Apache
Parquet files as L tables and save tables as Parquet. This example
writes three trades in two row groups, reads the quantities and checks
that the whole table came back unchanged.

## Contents

- [Install the plugin](#install-the-plugin)
- [Load the plugin, write a table and read it back](#load-the-plugin-write-a-table-and-read-it-back)
- [Compression](#compression)
- [Read an existing file](#read-an-existing-file)
- [Types and limits](#types-and-limits)
- [Reference: every name of `.pq`](#reference-every-name-of-pq)
- [The library's own functions](#the-librarys-own-functions)

## Install the plugin

[Set up the plugin](../../fdi/parquet/SETUP.md): download one archive, unpack it and
start L in its folder. There is nothing to build. The commands of this page run
there.

## Load the plugin, write a table and read it back

`\l pq.q` defines the `.pq` functions, which aren't part of L itself. From
another folder, give its path: `\l /path/to/pq.q`. You can leave the line out
when L finds `pq.q` itself: in the folder of `L_PQ_LIB` or one folder up, or
in `$LHOME/l64` (`m64` on a Mac) with the other files of the archive. `LHOME`
is `~/l` unless you set it. L then loads the file the first time that you use
a `.pq` name; if it isn't there, that is an error that starts with
`load pq.q`. L never takes a plugin from the folder you work in unless you
load it. Write the line if you use `.pq` inside `peach`.

The first `show` checks that all five functions of the library are there. Use
a fresh output path: writing to an existing file replaces it.

```sh
cat > trades.q <<'Q'                                                            # Keep the L symbols literal
\l pq.q                                                                         / The functions .pq.*
show all value .pq.has[]                                                        / Check all five functions
f:`:trades.parquet                                                              / Use a file symbol in this directory
t:([]sym:`IBM`MSFT`IBM;qty:10 30 20)                                            / Pair each symbol with a long quantity
op:`rg`codec!(2;`zstd)                                                          / Write at most two rows per group
show .pq.write[t;(f;op)]                                                        / Print the output path
show first (.pq.meta f)`rg                                                      / Read the group sizes from the footer
r:.pq.read f                                                                    / Open a lazy table
show count r                                                                    / Count rows from the footer
show r`qty                                                                      / Read just the quantities
show t~.Q.pqm r                                                                 / Load all columns and compare the tables
Q
../l trades.q -q < /dev/null                                                    # Run the script in quiet mode
```

Expect these six lines.

```text
1b
`:trades.parquet
2 1
3
10 30 20
1b
```

If there is an error with `pq-lib` or the first result is `0b`, `pq.q` found no
library that it can load. The error names the file or the folders that it
tried. Keep the files of the archive in one folder, and take the archive for
your platform. To use a library elsewhere, set `L_PQ_LIB` to its path before
you start L. The last `1b` checks the data.

For the defaults, use `.pq.write[t;f]`. To change them, pass the path
and options together as the second argument. A third argument raises
`'rank`.

| Option | Value |
|---|---|
| `rg` | Positive row count per group, default 1,048,576 |
| `codec` | `none` (default), `zstd`, `snappy`, `lz4` or `gzip` |
| `level` | Compression level, default 1 for zstd and 6 for gzip |
| `dict` | Allow dictionary encoding, default `1b` |
| `stats` | Write column chunk statistics, default `1b` |
| `uint` | Dictionary of column names to unsigned widths in bits (8, 16, 32 or 64) |

The scripts in [`examples`](../../fdi/parquet/examples) show each option
and each function below, with the output it prints.

## Compression

| Codec | Read | Write | Levels |
|---|---|---|---|
| `none` | yes | yes, the default | |
| `zstd` | yes | yes | 1 to 22, default 1 |
| `snappy` | yes | yes | |
| `lz4` | yes | yes | |
| `gzip` | yes | yes | 0 to 9, default 6 |
| `brotli` | yes | no | |

A file names its own codec, so you give none when you read.

You need to install nothing for this: `libl_parquet` carries its codecs
inside. On Linux the library needs only the C library, `libm` and
`libgcc_s`. To build it from source you need Rust and a C compiler,
because the zstd crate compiles zstd's C source. The other codecs are
written in Rust.

| Error | Meaning and what to do |
|---|---|
| ``pq_write: opt `codec `brotli (want `none`zstd`snappy`lz4`gzip)`` | The plugin doesn't write this codec. Take one of the listed names. |
| ``pq_write: opt `level out of range for `gzip`` | Take a level from the table above. |
| `pq_write: column until: 0Wp is outside 1707.09.22 to 2262.04.11, what L and Parquet both hold` | Replace the value: ``update until:0Np from t where until=0Wp``. |
| `pq_write: FILE: not a regular file` | The name belongs to a folder, a pipe or a device. Take another name. |
| `pq_meta: FILE: not a regular file`, also with `pq_read` or `pq_stream` | The same when you read: only a file, or a link to one, can be read. |
| `pq_meta: FILE: Resource temporarily unavailable (os error 11)` | On the file server itself: another program or a remote client has the file open to write and holds a lease on it. Try again a moment later: the attempt asks for the lease back. |
| `pq_write: FILE: File too large (os error 27)` | The file would pass the limit that the process has (`ulimit -f`). An old file is still in place. Raise the limit before you start L. |
| `pq-nofile: PATH` | No file has this name, or none fits the pattern. A relative path counts from the folder that L runs in. |
| `pq-changed: a file was replaced meanwhile` | Run the query again. |
| `pq_read: FILE: the file was replaced meanwhile`, also with `pq_rg` or `pq_stream` | The same as `pq-changed`: the file changed during the read. Run it again. |
| `pq_read: damaged data, or a fault in here`, also with another function | The file is damaged. Write or copy it again. If another program reads it whole, tell us: the fault is ours. |
| `pq_read: NYI: The codec type LZO is not supported yet` | The plugin can't read this codec. Write the file again with one from the table, in the program that made it. |

L itself is different in one case. To open block-compressed column files that
another database wrote with gzip, snappy or zstd, L uses the system's `libz`
(or `libdeflate`), `libsnappy` and `libzstd`. Files compressed with lz4, and
all that L writes itself, need no library.

| Codec | Library on Linux | Debian, Ubuntu | RHEL, Fedora | macOS |
|---|---|---|---|---|
| gzip | `libdeflate.so.0` or `libz.so.1` | `zlib1g` | `zlib` | part of macOS |
| snappy | `libsnappy.so.1` | `libsnappy1v5` | `snappy` | `brew install snappy` |
| zstd | `libzstd.so.1` | `libzstd1` | `libzstd` | `brew install zstd` |

On macOS, L looks for the `.dylib` files in `/usr/lib`, `/opt/homebrew/lib`
and `/usr/local/lib`. Without the library, reading such a file fails with
`zstd libs required to decompress FILE`, or the same with `zlib` or
`snappy`. Install the package and start L again: it looks for the libraries
once.

## Read an existing file

Use `.pq.read f` with your file symbol. Keep the file available while
you query the table. L reads the footer first and loads columns as you
use them. Use `.Q.pqm r` to bring the entire table into memory.

* For several files, pass a vector of file symbols in the order you
  want, or a pattern such as `.pq.read "part*.parquet"`. Patterns
  match only the filename and return files in sorted order. Column
  names, order and L types must agree across files.
* To read one group, use ``.pq.rg[f;enlist `qty;0;1]``. This returns
  the first two quantities in the example as a one-column table.
  Group numbers start at zero and the upper bound is exclusive.
  Use `()` for all columns.
* A single materialized read can return at most 2,147,483,647 rows.
  Use smaller row-group ranges for larger inputs or if a query raises
  `'pq-toolarge`. L uses one eighth of physical memory by default as
  the budget for lazy queries. Set `.pq.budget` in bytes to change it.
  Among the refused ones are queries that repeat a value to the length of a
  column, such as `(count k)#7`, and those that use a function of your own on
  each row. `each` is fine with `count`, `first`, `last`, `max`, `min` and
  `sum`, as in `count each sym`. For the others, raise `.pq.budget`, or select
  the columns first and go on in memory.
* The budget decides whether a query runs in parts. It is no hard limit:
  `select[n]`, `n#t` and `first t` read the rows they name at once, and a
  column of long texts takes more memory than L counts for it beforehand.
* A lazy table keeps the columns that its file had when you read it. The
  next query on a changed file reads it again. If a column that the query
  needs has gone, it raises `'pq-changed: FILE has no column x`. Read the
  file again with `.pq.read`.
* If a file is replaced during a query, that query raises
  `'pq-changed: a file was replaced meanwhile`. Run it again. Put a new file
  in place by a rename, as `.pq.write` does. A file that another program is
  still writing can give rows of both the old and the new file, without an
  error.
* To convert one file to a splayed L table, `.pq.stream[f;dst]` writes
  one group at a time and returns the row count. The same row limit
  applies. `dst` can be a new directory, an empty one, or a splayed
  table, which is replaced. The plugin refuses anything else, such as a
  directory with other files in it, and leaves it as it was.

## Types and limits

Write an unkeyed table with unique column names. Zero rows are fine.
Use symbols for text. The writer rejects char and list columns,
including lists of strings. Enumerated symbols read back as symbols.

| L type | Parquet or Arrow type written by default |
|---|---|
| boolean, guid | Boolean, UUID |
| byte, short, int, long | UInt8 with an L tag, Int16, Int32, Int64 |
| real, float | Float32, Float64 |
| symbol | UTF-8 string; any other bytes are an error |
| date, month | Date32, tagged Int32 months since January 2000 |
| minute, second, time | Time in milliseconds, tagged for minute and second |
| timestamp, datetime | Timestamp in nanoseconds, both read back as timestamp |
| timespan | Int64 with Arrow duration metadata in nanoseconds |

Keep minute and second values within one day. A `time` goes out as it is, and
other programs may refuse one of 24 hours or more, `0Wt` too. Timestamps and
datetimes have to lie between 1707.09.22 and 2262.04.11, which is what both L and the
file can hold. Others, `0Wp`, `0Wd` and their negatives too, raise an error that names
the column, and an old file stays as it is. For "no end", write a null or the last
day that fits.

When reading files from other tools, allow for these conversions.

* Int8 and untagged UInt8 widen to short, UInt16 to int and UInt32
  to long. UInt64 reads as long up to 2⁶³ − 1. Larger values raise
  a type error. To read the full range, use
  ``.pq.raw.read (f;();(enlist `wide)!enlist 1b)``.
  This returns UInt64 columns as decimal symbols. To write them back,
  specify width 64 for those columns in `uint`.
* Float16 reads as real. Decimal128 with scale zero and precision up
  to 18 reads as long. Every other decimal, also of 256 bits, reads as float,
  which is the nearest one or the next to it. A file whose stored Arrow schema
  names decimal32 or decimal64 is read by Parquet's own types: its Arrow
  durations are longs in the file's unit.
* A date or time that a timestamp of L can't hold reads as null. L holds
  1707.09.22 to 2292.04.10, so `9999-12-31`, which many tools write for "no end",
  is a null: ask for `null until` beside `until>.z.p`. This holds for
  INT64 and for the older INT96 alike.
* A column of 64-bit dates (Arrow's `date64`) raises `'nyi`. One of 32 bits
  reads as date.
* Time in microseconds or nanoseconds reads as timespan. A fixed
  16-byte binary column reads as guid.
* L rejects files with no columns. Nested types, untyped null columns
  and unannotated variable-length binary columns raise `'nyi` when
  `.pq.read` checks the schema. To skip unsupported columns, request
  just the ones you need with ``.pq.raw.read (f;enlist `qty)``.

Parquet nulls in boolean and string columns become `0b` and the empty
symbol. They write back as false and the empty string. A null in
an L-tagged byte column raises a type error. The default writer stores
`0Nh` as −32768 and real NaNs as values. It writes int and long nulls,
float NaNs and the zero guid as Parquet nulls.

## Reference: every name of `.pq`

`f` is a file symbol, a list of them, or a text with a pattern for the file
names.

**Since:** the first release of the plugin's archive, for all names on this page.

| Name | What it does and returns |
| --- | --- |
| `.pq.read f` | A lazy table: a column is read when a query first needs it |
| `.pq.rg[f;cols;from;to]` | The columns `cols`, or `()` for all, of the row groups from `from` up to, but not with, `to`, as a table in memory |
| `.pq.meta f` | A dictionary: names, types, rows and sizes, from the footers |
| `.pq.write[t;file]`, `.pq.write[t;(file;options)]` | Writes a table and returns `file` |
| `.pq.stream[file;folder]` | Writes a file as a splayed table, one group at a time. Returns the number of rows |
| `.pq.has[]` | A dictionary: for each of the five functions of the library, whether it is there |
| `.pq.clear[]` | Drops the columns that lazy tables have kept in memory |
| `.pq.budget` | A number that you set: the most bytes that a query on a lazy table may hold. 0 at the start, for an eighth of the memory |
| `.pq.lib[]` | The path of the library that is in use, without its `.so` |
| `.pq.reg f` | Reads the footers of `f`, unless L has them and the files are unchanged. Returns the key of this source, a symbol that begins with `:pq:` |
| `.pq.src t` | The key of the lazy table `t` |
| `.pq.unreg key` | Forgets a source: its footers and its columns in memory |
| `.pq.st` | Counters of the work on lazy tables: `rg_read` and `rg_pruned` in row groups, `bytes_read`, `cols_dec` for columns decoded |
| `.pq.st0[]` | Sets the counters to 0 |
| `.pq.stat[]` | A dictionary: the sources, the columns in memory and their bytes, the budget and the counters |
| `.pq.raw.read`, and `rg`, `meta`, `write`, `stream` | The [library's own functions](#the-librarys-own-functions) |

A result is an L value of your own. A lazy table needs its files as long as
you use it. An error is an L error whose text starts with `pq`. Inside
`peach` use `.pq.raw.read`, with `pq.q` loaded by `\l` before, or read the
rows into memory first. The other functions are for L's main thread: a query on
a lazy table keeps the columns it reads, and inside `peach` it can end in
`'noupdate`. A read-only call (`reval`, or any under `-b`) can't open a file for the first time
either: open the table before it, or use `.pq.raw.read`. For a client of a
server with `-u` a lazy table is refused: there too use `.pq.raw.read`.

```q example
\l pq.q
show value .pq.has[]
t:([]id:1 2 3;px:1.5 2.5 3.5)
show .pq.write[t;(`:demo.parquet;enlist[`rg]!enlist 2)]
show select sum px from .pq.read`:demo.parquet
show .pq.rg[`:demo.parquet;`id;1;2]
show (.pq.meta`:demo.parquet)`rows
show .pq.stream[`:demo.parquet;`:demo]
show .pq.raw.read(`:demo.parquet;`px)
show last` vs hsym`$.pq.lib[]
.pq.st0[]
k:.pq.reg`:demo.parquet
r:.pq.read`:demo.parquet
show k~.pq.src r
show sum r`id
show .pq.st`cols_dec
show key .pq.stat[]
.pq.unreg k
.pq.clear[]
.pq.budget:1000000000
```

```text
11111b
`:demo.parquet
px
---
7.5
id
--
3
3
3
px
---
1.5
2.5
3.5
`libl_parquet
1b
6
1
`srcs`cols`cbytes`budget`st
```

## The library's own functions

`.pq` is a layer over five functions that `libl_parquet` exports. You need
them only to use the library without `pq.q`. Each takes one
argument: a list where there are several. `files` is a file symbol or a list
of them, read as one table, and `cols` the names to read, or `()` for all.

| Function | Argument | What it returns |
| --- | --- | --- |
| `pq_meta` | `files` | A dictionary: names, types, rows and sizes, from the footers. It reads no data. |
| `pq_read` | `(files;cols)` or `(files;cols;options)` | The rows as a table |
| `pq_rg` | `(files;cols;from;to)` or `(files;cols;from;to;options)` | The rows of the row groups from `from` up to, but not with, `to`. They are counted over all files. |
| `pq_write` | `(table;file)` or `(table;file;options)` | `file`, once it is complete. It replaces an old file. |
| `pq_stream` | `(file;folder;names)` | The number of rows, written as a splayed table to `folder`. `names` are the columns of the table that is there already, or `()`. |

The options are a dictionary. Those of `pq_write` are the ones of `.pq.write`.
`pq_read` and `pq_rg` have three, each a boolean that is off by default:

| Option | With `1b` |
| --- | --- |
| `wide` | `UInt64` columns come as decimal symbols, so that numbers of 2⁶³ and more can be read |
| `codes` | The answer is a dictionary of columns. A symbol column in it is a list of two: its names, each once, and a number for each row that says which |
| `zip` | Columns of numbers stay compressed in memory. L works on them as on any other, and they take less room |

`pq_meta`, and so `.pq.meta`, answers these keys. "By group" means over the row
groups of all files, one after the other.

| Key | What it holds |
| --- | --- |
| `files` | The files, as you gave them |
| `cols`, `types` | The names, and a letter for the L type of each |
| `rows` | The number of rows of all files |
| `rg` | For each file, the rows of each row group |
| `bytes`, `ubytes` | For each file and row group, the size of each column in bytes: in the file, and unpacked |
| `stats` | For each column a dictionary of `min`, `max` and `null`, the number of nulls, by group. A null stands where the file doesn't say |
| `enc` | For each column, `1b` if every row group stores it as a dictionary |
| `ids` | For each file five numbers, by which `.pq` sees that a file was replaced |

Each returns a value that is yours and keeps nothing of its argument. A
wrong argument or a damaged file is an L error whose text starts with `pq`.
They use L's worker threads themselves. L finds the arity in `2:`, which wants the library's path without its `.so`. The word `writes` says that a
function writes files; an L older than this release doesn't know it and refuses
the binding:

```q example
lib:`:./libl_parquet
pq_meta:lib 2:(`pq_meta;1)
pq_read:lib 2:(`pq_read;1)
pq_rg:lib 2:(`pq_rg;1)
pq_write:lib 2:(`pq_write;1;`writes)
pq_stream:lib 2:(`pq_stream;1;`writes)
t:([]id:1 2 3;px:1.5 2.5 3.5)
show pq_write(t;`:demo.parquet)
show key pq_meta`:demo.parquet
show pq_read(`:demo.parquet;`px)
show pq_rg(`:demo.parquet;();0;1)
show pq_stream(`:demo.parquet;`:copy;())
```

```text
`:demo.parquet
`files`cols`types`rows`rg`bytes`stats`ubytes`enc`ids
px
---
1.5
2.5
3.5
id px
------
1  1.5
2  2.5
3  3.5
3
```
