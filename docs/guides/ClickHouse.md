# Read and write ClickHouse files from L

Use the [ClickHouse plugin](../../fdi/clickhouse/README.md) to query files
in ClickHouse's `Native` format and the folders of its `MergeTree` tables as
L tables, and to save tables as `Native` files. The plugin reads the files
themselves: it needs no server and starts none. This example writes three
trades in two blocks, reads the quantities and checks that the whole table
came back unchanged.

## Contents

- [Install the plugin](#install-the-plugin)
- [Load the plugin, write a table and read it back](#load-the-plugin-write-a-table-and-read-it-back)
- [Compression](#compression)
- [Read an existing file](#read-an-existing-file)
- [Types and limits](#types-and-limits)
- [Reference: every name of `.ch`](#reference-every-name-of-ch)
- [The library's own functions](#the-librarys-own-functions)
- [`MergeTree` tables](#mergetree-tables)
- [Troubleshooting](#troubleshooting)

## Install the plugin

[Set up the plugin](../../fdi/clickhouse/SETUP.md): download one archive, unpack it and
start L in its folder. There is nothing to build. The commands of this page run
there.

## Load the plugin, write a table and read it back

`\l ch.q` defines the `.ch` functions, which aren't part of L itself. From
another folder, give its path: `\l /path/to/ch.q`. You can leave the line out
when L finds `ch.q` itself: in the folder of `L_CH_LIB` or one folder up, or
in `$LHOME/l64` (`m64` on a Mac) with the other files of the archive. `LHOME`
is `~/l` unless you set it. L then loads the file the first time that you use
a `.ch` name; if it isn't there, that is an error that starts with
`load ch.q`. L never takes a plugin from the folder you work in unless you
load it. Write the line if you use `.ch` inside `peach`.

Use a fresh output path: writing to an existing file replaces it.

```sh
cat > trades.q <<'Q'                                                            # Keep the L symbols literal
\l ch.q                                                                         / The functions .ch.*
f:`:trades.native.zst                                                           / Use a file symbol in this directory
t:([]sym:`IBM`MSFT`IBM;qty:10 30 20)                                            / Pair each symbol with a long quantity
op:`rg`codec!(2;`zstd)                                                          / Write at most two rows per block
show .ch.write[t;(f;op)]                                                        / Print the output path
show first (.ch.meta f)`rg                                                      / Read the block sizes from the headers
r:.ch.read f                                                                    / Open a lazy table
show count r                                                                    / Count rows from the headers
show r`qty                                                                      / Read just the quantities
show select sum qty by sym from r                                               / Query it like any table of L
show t~.Q.pqm r                                                                 / Load all columns and compare the tables
Q
../l trades.q -q < /dev/null                                                    # Run the script in quiet mode
```

Expect this.

```text
`:trades.native.zst
2 1
3
10 30 20
sym | qty
----| ---
IBM | 30
MSFT| 30
1b
```

If the first line is an error with `ch-lib`, `ch.q` found no
library that it can load; the error names the file or the folders it tried.
Put the files in one folder, and take the archive for your platform. To use
a library elsewhere, set `L_CH_LIB` to its path before you start L. The last
`1b` checks the data.

For the defaults, use `.ch.write[t;f]`. To change them, pass the path
and options together as the second argument. A third argument raises
`'rank`.

| Option | Value |
|---|---|
| `rg` | Positive row count per block, default 65,536 |
| `codec` | `none` (default), `lz4` or `zstd` |
| `level` | Compression level for zstd, 1 to 22, default 1 |

Any other name is refused. The name of the file changes nothing: L tells
from the content how a file is packed.

The scripts in [`examples`](../../fdi/clickhouse/examples) show each option
and the functions below, with the output they print.

## Compression

| Codec | Read in a table's parts and in framed `Native` files | Read as a whole file (`.native.lz4`, `.native.zst`) | Write | Levels |
|---|---|---|---|---|
| none | yes | yes | `none`, the default | |
| LZ4 | yes, LZ4HC too | yes | `lz4` | |
| ZSTD | yes | yes | `zstd` | 1 to 22, default 1 |
| Delta, DoubleDelta, Gorilla, T64, ALP | yes | | no | |
| A chain, such as `CODEC(Delta, ZSTD)` | yes, of the codecs above | | no | |

A framed `Native` file is one that `clickhouse compressor` packed. A file or
part names its own codec, so you give none when you read.

You need to install nothing for this: `libl_clickhouse` carries its codecs
inside. On Linux the library needs only the C library and `libgcc_s`. To
build it from source you need Rust and a C compiler, because the zstd crate
compiles zstd's C source. The other codecs are written in Rust.

| Error | Meaning and what to do |
|---|---|
| `nyi: clickhouse codec FPC`, or another name | The plugin can't read this codec. The names are `AES_128_GCM_SIV`, `AES_256_GCM_SIV`, `DEFLATE_QPL`, `FPC`, `GCD`, `GDeflate`, `MinLZ`, `MISA77`, `PCO`, `Quantized`, `SZ3`, `Wallaby` and `ZXC`; a newer codec shows its number, such as `0x9b`. Read the other columns, or let the server write the column again with a codec from the table above: `ALTER TABLE t MODIFY COLUMN x Float64 CODEC(ZSTD)`, then `OPTIMIZE TABLE t FINAL`. |
| ``ch_write: opt `codec `gzip (want `none`lz4`zstd)`` | The plugin doesn't write this codec. Take one of the listed names. |
| ``ch_write: opt `level out of range for `zstd`` | Take a level from 1 to 22. |
| `ch_meta: FILE: not a regular file`, also with `ch_read` or `ch_stream` | The name belongs to a pipe, a device or, inside a part, a folder. Only a file, a part or a table can be read. |
| `ch_meta: FILE: Resource temporarily unavailable (os error 11)` | On the file server itself: another program or a remote client has the file open to write and holds a lease on it. Try again a moment later: the attempt asks for the lease back. |
| `ch_write: FILE: File too large (os error 27)` | The file would pass the limit that the process has (`ulimit -f`). An old file is still in place. Raise the limit before you start L. |

L itself needs a system library in one case: to open block-compressed column
files that another database wrote with gzip, snappy or zstd. The
[Parquet guide](Parquet.md#compression) lists the libraries.

## Read an existing file

Use `.ch.read f` with your file symbol, or with the folder of a
[`MergeTree` table](#mergetree-tables). Keep the files available while you
query the table. L reads the headers first and loads columns as you use
them. Use `.Q.pqm r` to bring the entire table into memory.

* For several files, pass a vector of file symbols in the order you
  want, or a pattern such as `.ch.read "part*.native"`. Patterns
  match only the filename and return files in sorted order. Column
  names, order and L types must agree across files.
* A `MergeTree` table on several disks has a folder on each of them. One
  folder gives only the rows of its disk.
* Folders of several `MergeTree` tables, such as the shards of one, can be
  read in one call. A folder that is named twice, also by a link, is read
  once. L can't tell two disks of one server from two shards or two
  backups. So when a part of one folder covers a part of another, or both
  hold the same part, and the folders end in the same two names, the call
  is an error that names both. Then read each folder on its own.
  Folders whose last two names differ are taken for different tables, and
  all their rows are read.
* To read one block, use ``.ch.rg[f;enlist `qty;0;1]``. This returns
  the first two quantities in the example as a one-column table.
  Block numbers start at zero and the upper bound is exclusive.
  Use `()` for all columns.
* A single materialized read can return at most 2,147,483,647 rows. L uses
  one eighth of physical memory by default as the budget for lazy queries.
  Set `.ch.budget` in bytes to change it. A query that needs more runs in
  parts, if its filters go row by row and its aggregates can be joined. One
  that can't, such as a median or a query that uses the row number `i`,
  raises `'ch-toolarge`. Among these are queries that repeat a value to the
  length of a column, such as `(count k)#7`, and those that use a function of
  your own on each row. `each` is fine with `count`, `first`, `last`, `max`,
  `min` and `sum`, as in `count each url`. For the others, raise `.ch.budget`,
  or select the columns first and go on in memory.
* The budget decides whether a query runs in parts. It is no hard limit.
  `select[n]`, `n#t` and `first t` read the rows they name at once. A text
  counts as 16 bytes a row, however long it is, and a packed file is unpacked
  whole when its blocks can't be read one by one. With long texts, or packed
  files of hundreds of MB, a query can take many times the budget.
* A changed file is noticed: the next query on the table reads it again. If
  a file is replaced during a query, that query raises `'ch-changed`. Run it
  again. Put a new file in place by a rename, as `.ch.write` does. A file
  that another program is still writing can give rows of both the old and the
  new file, without an error.
* After `ALTER TABLE ... ADD COLUMN`, the next `.ch.read` has the new column. A
  table that you hold in a variable keeps the columns it was read with.
* `ij` and `lj` don't take a lazy table on the left and raise `'splay`.
  Select first: `(select sym,qty from r) ij c`.
* To convert one file or table to a splayed L table, `.ch.stream[f;dst]`
  writes a window of rows at a time and returns the row count. The same row
  limit applies. `dst` can be a new directory, an empty one, or a splayed
  table, which is replaced. The plugin refuses anything else, such as a
  directory with other files in it, and leaves it as it was. Text columns
  become plain symbol columns, without a `sym` file.
* Replacing takes longer than writing to a new path. The new table is built
  beside the old one and is on the disk before the old one goes, so after a
  crash you have one of them, whole. For 20 million rows in 8 columns
  (926 MB) this took 1.4 s instead of 0.5 s, and for 10 rows 8 ms instead
  of 0.15 ms, on the network disk of a cloud server. `.ch.write` replaces a
  file in the same way. A process that is killed on the way can leave its
  unfinished copy beside the target, as `TARGET.PID.N.tmp`. Check that the
  target is there and right before you delete the copy.

## Types and limits

Write an unkeyed table with unique column names. Zero rows are fine.
Use symbols for text. The writer rejects char and list columns,
including lists of strings. Enumerated symbols read back as symbols.

| L type | ClickHouse type written | Read back as |
|---|---|---|
| boolean, guid | `Bool`, `UUID` | the same |
| byte | `UInt8` | short |
| short, int, long | `Int16`, `Int32`, `Int64` | the same |
| real, float | `Float32`, `Float64` | the same |
| symbol | `String` | the same |
| date | `Date32` | the same |
| timestamp | `DateTime64(9, 'UTC')` | the same |
| month, minute, second, time | `Int32` | int |
| timespan | `Int64` | long |
| datetime | `Float64` | float |

A `Native` file has no place for L's own type names, so cast the last four
rows back yourself: `"m"$` for a month, `"u"$`, `"v"$` and `"t"$` for the
times of day, `"n"$` for a timespan and `"z"$` for a datetime.

A column of short, int, long, date or timestamp that holds a null, or of a
type stored in one of these integers, is written as `Nullable`. Boolean and
guid have no null in L, an empty symbol is written as an empty string, and
a float null as NaN. Dates have to lie between 1900.01.01 and 2299.12.31,
timestamps between 1900.01.01 and 2262.04.11. Others, `0Wd` and `0Wp` too,
raise an error that names the column.

When reading, the types become these.

| ClickHouse type | L type | Written back as |
|---|---|---|
| `Bool`, `UUID` | boolean, guid | the same |
| `Int8`, `UInt8` | short | `Int16` |
| `Int16`, `Int32`, `Int64` | short, int, long | the same |
| `UInt16` | int | `Int32` |
| `UInt32`, `IPv4` | long | `Int64` |
| `UInt64` | long up to 2⁶³ − 1 | `Int64` |
| `Float32`, `Float64` | real, float | the same |
| `Decimal` of at most 18 digits, none behind the point | long | `Int64` |
| every other `Decimal` of at most 38 digits | float, the nearest one | `Float64` |
| `Date`, `Date32` | date | `Date32` |
| `DateTime`, `DateTime64` | timestamp | `DateTime64(9, 'UTC')` |
| `String`, `FixedString`, `Enum8`, `Enum16` | symbol | `String` |
| `Nullable(T)`, `LowCardinality(T)` | as `T` | as `T`; `Nullable` where there is a null |

* A `UInt64` of 2⁶³ or more raises an error. To read the full range, use
  ``.ch.raw.read (f;();(enlist `wide)!enlist 1b)``. This returns `UInt64`
  columns as decimal symbols, which `.ch.write` writes as `String`.
* An IPv4 address is its number: `127.0.0.1` reads as 2130706433.
* `DateTime` and `DateTime64` read as UTC, whatever zone the column names.
  A `DateTime64` outside 1707.09.22 to 2292.04.10 raises an error.
* A null in a `Bool`, `String` or `UUID` column becomes `0b`, the empty
  symbol and the zero guid, so it can't be told from a real one. In the
  other types it becomes L's null. A NaN reads as a null.
* The lowest `Int16`, `Int32` or `Int64` is L's null and reads as one. The
  highest reads as `0W`, and the lowest but one as `-0W`.
* The zero bytes at the end of a `FixedString` are dropped. A `String` with
  a zero byte inside can't be a symbol and raises an error: read it with
  the option `strings`.
* Text becomes symbols, and L never frees a symbol. For long or mostly
  distinct text, ask for lists of characters:
  ``.ch.read(f;(enlist `strings)!enlist `note`url)``, or `1b` for all text
  columns.
* These types raise `nyi: clickhouse type` with the type's name when
  `.ch.read` checks the columns: `Array`, `Map`, `Tuple`, `Nested`,
  `IPv6`, integers of 128 and 256 bits, `Decimal` of more than 38 digits,
  `BFloat16`, `Time`, `Time64`, intervals, geometry types, `Variant`,
  `Dynamic`, `JSON`, `QBit` and aggregate states. To skip such a column,
  request just the ones you need with ``.ch.raw.read (f;`id`qty)``.

## Reference: every name of `.ch`

`f` is a file symbol, the folder of a `MergeTree` table or of one of its
parts, a list of them, or a text with a pattern for the file names. A block
is a block of a `Native` file or a granule of a `MergeTree` part.

**Since:** the first release of the plugin's archive, for all names on this page.

| Name | What it does and returns |
| --- | --- |
| `.ch.read f`, `.ch.read(f;options)` | A lazy table: a column is read when a query first needs it. The one option is `strings`: the text columns to read as lists of characters, or `1b` for all |
| `.ch.write[t;file]`, `.ch.write[t;(file;options)]` | Writes a table and returns `file` |
| `.ch.stream[file;folder]` | Writes one file or `MergeTree` table as a splayed table. Returns the number of rows |
| `.ch.meta f` | A dictionary: names, types, rows and sizes, from the headers |
| `.ch.rg[f;cols;from;to]` | The columns `cols`, or `()` for all, of the blocks from `from` up to, but not with, `to`, as a table in memory. `from` and `to` can be lists, for several ranges |
| `.ch.has[]` | A dictionary: for each of the five functions of the library, whether it is there |
| `.ch.reg f` | The handle of a source, which it makes known if it is new. `get` of a handle is the lazy table |
| `.ch.unreg h` | Forgets a source and the columns kept for it. Returns nothing |
| `.ch.src t` | The handle of a lazy table |
| `.ch.lib[]` | The path of the library in use, without its `.so` |
| `.ch.clear[]` | Drops the columns that lazy tables have kept in memory, unpacked files, and what is known of a table's parts. Returns nothing |
| `.ch.stat[]` | A dictionary: known sources, columns kept, their bytes, the budget and the counters |
| `.ch.st`, `.ch.st0[]` | Counters: blocks read, blocks that a filter could skip, bytes read and columns decoded. `st0` sets them to zero |
| `.ch.budget` | A number that you set: the most bytes that a query on a lazy table may hold. 0 at the start, for an eighth of the memory |
| `.ch.raw.read`, and `rg`, `meta`, `write`, `stream` | The [library's own functions](#the-librarys-own-functions) |

A result is an L value of your own. A lazy table needs its files as long as
you use it. An error is an L error. A wrong path is `'ch-nofile` with the path, an
argument of the wrong type `'ch-arg` and an unknown handle `'ch-nosrc`; the
library's errors start with the name of its function, such as `ch_read:`,
or with the column. Inside `peach` use `.ch.raw.read`. The other functions are
for L's main thread.

These errors are about the files:

| Error | Meaning and what to do |
|---|---|
| `ch-nofile: PATH` | No file or folder has this name, or none fits the pattern. A relative path counts from the folder that L runs in. |
| `PATH: no MergeTree parts` | The table has no rows yet, or this isn't a table's own folder. |
| `nyi: lightweight UPDATE: PART` | An `UPDATE` waits beside the parts that it changes. Run `OPTIMIZE TABLE t FINAL` on the server, then read again. |
| `nyi: PART: an ALTER of the table has not reached this part` | The server still rewrites the part. Wait, or run `OPTIMIZE TABLE t FINAL`. |
| `A and B: one table on two disks, or two tables?` | Both folders can hold the same rows. Read each on its own. |
| `damaged file`, `empty file`, `unexpected eof`, `lz4 frame` | The file isn't in the `Native` format, or its end is missing. Write or copy it again. |
| `changed while it was read`, `ch-changed` | The file was replaced, or the server merged a part away. Run the query again. |

```q example
\l ch.q                                                                         / Defines the functions
f:`:demo.native                                                                 / One file for every call
t:([]id:1 2 3;sym:`IBM`MSFT`IBM;px:1.5 2.5 3.5)                                 / Three rows
show .ch.write[t;(f;enlist[`rg]!enlist 2)]                                      / Two blocks
r:.ch.read f                                                                    / Lazy: no column yet
show select sum px by sym from r                                                / Reads two of the three columns
show .ch.st`cols_dec                                                            / As the counter says
show .ch.stream[f;`:demo]                                                       / A splayed table in the folder demo
show (.ch.meta f)`cols`types`rows`rg                                            / The rows of each block come last
show .ch.rg[f;`id`px;1;2]                                                       / The second block
h:.ch.src r                                                                     / The handle of the lazy table
show h~.ch.reg f                                                                / The same source, so the same handle
show count get h                                                                / A handle leads back to the table
show .ch.stat[]`srcs`cols                                                       / One source, two columns kept
.ch.clear[]                                                                     / Forget the columns, not the source
show .ch.stat[]`srcs`cols                                                       / None kept
.ch.st0[]                                                                       / Every counter back to zero
show value .ch.st                                                               / All four of them
.ch.budget:1000000000                                                           / A billion bytes
show .ch.stat[]`budget                                                          / In use from the next query on
s:.ch.read(f;enlist[`strings]!enlist`sym)                                       / sym as text
show exec sym from s where id<3                                                 / Two lists of characters
show .ch.raw.read(f;`px)                                                        / One list as the argument
```

```text
`:demo.native
sym | px
----| ---
IBM | 5
MSFT| 2.5
2
3
`id`sym`px
"jsf"
3
,2 1
id px
------
3  3.5
1b
3
1 0
1 0
0 0 0 0
1000000000
"IBM"
"MSFT"
px
---
1.5
2.5
3.5
```

```q example
\l ch.q                                                                         / Binds the library
show value .ch.has[]                                                            / read, write, stream, meta and rg
show .ch.lib[]like"*libl_clickhouse"                                            / The path has no .so at its end
.ch.write[([]id:1 2);`:demo.native];                                            / A source to make known
h:.ch.reg`:demo.native                                                          / Its handle
.ch.unreg h                                                                     / Forgotten, with its columns
show .ch.stat[]`srcs                                                            / None is left
```

```text
11111b
1b
0
```

## The library's own functions

`.ch` is a layer over five functions that `libl_clickhouse` exports. You
need them only to use the library without `ch.q`. Each takes one argument: a
list where there are several. `files` is a file or folder symbol or a list
of them, read as one table, and `cols` the names to read, or `()` for all.

| Function | Argument | What it returns |
| --- | --- | --- |
| `ch_meta` | `files` | A dictionary: names, types, rows and sizes, from the headers. It reads no data. |
| `ch_read` | `(files;cols)` or `(files;cols;options)` | The rows as a table |
| `ch_rg` | `(files;cols;from;to)` or `(files;cols;from;to;options)` | The rows of the blocks from `from` up to, but not with, `to`. They are counted over all files. |
| `ch_write` | `(table;file)` or `(table;file;options)` | `file`, once it is complete. It replaces an old file. |
| `ch_stream` | `(file;folder;names)` | The number of rows, written as a splayed table to `folder`. `names` are the columns of the table that is there already, or `()`. |

The options are a dictionary. Those of `ch_write` are the ones of `.ch.write`.
`ch_read` and `ch_rg` have five:

| Option | Value and what it does |
| --- | --- |
| `wide` | `1b`: `UInt64` columns come as decimal symbols, so that numbers of 2⁶³ and more can be read |
| `codes` | `1b`: the answer is a dictionary of columns. A symbol column in it is a list of two: its names, each once, and a number for each row that says which |
| `zip` | `1b`: columns of numbers stay compressed in memory. L works on them as on any other, and they take less room |
| `strings` | The names of text columns, or `1b` for all: the answer is a dictionary of columns. A text column in it is a list of two: where each text begins, and all characters in one vector |
| `where` | A list of conditions that rows have to meet |

With `where`, rows that fail a condition are dropped before the other columns
are read, which saves most of the work when few rows pass. A condition is a list of three. On text it is ``(`like;`url;"*shop*")``
or ``(`ne;`note;`)``, not empty. On whole numbers, dates and timestamps it is
one of `eq`, `le`, `ge`, `lt` and `gt` with a value, as in ``(`ge;`qty;10)``,
or `within` with two. Stars may stand at the ends only. The answer can still
hold rows that fail: a condition of another form drops nothing, and neither does
a Native file. So apply the same filter to what comes back. Run this in the plugin's folder:

```q example
ch_read:`:./libl_clickhouse 2:(`ch_read;1)                                      / The function alone, without ch.q
f:`:examples/server/data/d/t                                                    / A small table from a real server
c:((`within;`a;5 12);(`like;`s;"v1*"))                                          / Both have to hold
r:ch_read(f;`a`s`d;enlist[`where]!enlist c)                                     / d is read only where a and s pass
show select from r where a within 5 12,s like"v1*"                              / The rows that pass, whatever was dropped before
```

```text
a  s  d
----------------
6  v1 2024.03.05
11 v1 2024.03.10
```

Each returns a value that is yours and keeps nothing of its argument. A
wrong argument or a damaged file is an L error. They use L's worker threads
themselves. L finds the arity in `2:`, which wants the library's path
without its `.so`. The word `writes` says that a function writes files; an L
older than this release doesn't know it and refuses the binding:

```q example
lib:`:./libl_clickhouse                                                         / The library in this folder
ch_meta:lib 2:(`ch_meta;1)                                                      / Every function takes one argument
ch_read:lib 2:(`ch_read;1)                                                      / A list where there are several
ch_rg:lib 2:(`ch_rg;1)                                                          / Some blocks only
ch_write:lib 2:(`ch_write;1;`writes)                                            / Makes a Native file: `writes tells L so
ch_stream:lib 2:(`ch_stream;1;`writes)                                          / Makes a splayed table
t:([]id:1 2 3;px:1.5 2.5 3.5)                                                   / Three rows
show ch_write(t;`:demo.native)                                                  / The path, once the file is complete
show key ch_meta`:demo.native                                                   / What is known without reading data
show ch_read(`:demo.native;`px)                                                 / One column
show ch_rg(`:demo.native;();0;1)                                                / All columns of the first block
show ch_stream(`:demo.native;`:demo;())                                         / A new table, so there are no names
```

```text
`:demo.native
`files`cols`types`rows`rg`bytes`stats`ubytes`enc`ids`ord`turn`defs`dids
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

## `MergeTree` tables

Pass the folder of a table, such as `/var/lib/clickhouse/data/db/t`, or of
one part in it, such as `all_1_1_0`. L needs permission to read it. The
plugin reads the parts that are in use, by partition and then by the first
block that their names give, and passes over the rows that a `DELETE` has marked. A folder whose name isn't a
part's is passed over, such as `backup_all_1_1_0`. Don't keep a copy in the
table's folder under a name that could be a part's, such as `old_1_1_0`: its
rows are read as well. Wide and Compact parts
both work.

`fdi/clickhouse/examples/server` holds a small table from a real server. Run
this in the plugin's folder.

```q example
\l ch.q                                                                         / Defines the functions
t:.ch.read`:examples/server/data/d/t                                            / The table's folder
show count t                                                                    / From the parts' own notes
show select a,s,n,d,e from t where a within 5 7                                 / a is the table's key
show .ch.st`rg_read`rg_pruned                                                   / Granules read, granules skipped
```

```text
22
a s  n  d          e
--------------------
5 v0    2024.03.04 y
6 v1 60 2024.03.05 x
7 v2 70 2024.03.06 y
1 5
```

* **Skipping.** A filter on the first columns of `ORDER BY` skips granules
  that can't match. It doesn't for a key column of type `String`,
  `FixedString`, `Enum`, `UUID` or `LowCardinality`, for a column inside an
  expression such as `toDate(t)`, or if any key column is `Nullable` or
  `DESC`. The rows are right with every key.
* **A server at work.** You can read a table while its server writes. The
  next query sees new parts, and a running one keeps the parts it started
  with. The server deletes merged parts after some minutes; a query that
  takes longer raises an error that names the part. Run it again.
* **Added columns.** Older parts give the type's default for a column added
  without an expression. A lazy table keeps its columns: read it again to
  see a new one.
* **Changes that aren't applied yet.** Rows that a waiting `ALTER TABLE ...
  UPDATE` or `DELETE` will change read as they are now. A part that a `RENAME COLUMN` has
  not reached is an error, because its names no longer say which column is
  meant. One case can't be seen: on a replicated table, a column renamed to a
  new name while another is added under the old one, in one `ALTER`. Until the
  part is rewritten, the new name reads as the default and the old name gives
  the old values.

| Error | Meaning and what to do |
|---|---|
| `ch_meta: FOLDER: no MergeTree parts` | The folder holds no part: a table that never had a row, or another folder. |
| `ch_meta: nyi: PART lacks column x` | The column was added with `DEFAULT` or `MATERIALIZED`, after the part was written, or a waiting `ALTER` would fill it. Let the server write its parts again with `OPTIMIZE TABLE t FINAL`. |
| `ch_meta: nyi: PART: an ALTER of the table has not reached this part` | A `RENAME COLUMN` is waiting, or, on a replicated table, a `DROP COLUMN`. Wait until the server has rewritten the part, or force it with `OPTIMIZE TABLE t FINAL`. |
| `ch_meta: FILE.sql: ...` | The server's definition of the table is there and can't be read. Without it a column added later would be missing. Give yourself the right to read it, as for the parts. |
| `ch_meta: nyi: lightweight UPDATE: PART` | An `UPDATE` is stored beside the rows. `OPTIMIZE TABLE t FINAL` on the server applies it. |

## Troubleshooting

| Error | Meaning and what to do |
|---|---|
| `ch-lib: FILE` or `ch-lib: set L_CH_LIB; ...` | `ch.q` found no library. Put `libl_clickhouse.so` beside it, or set `L_CH_LIB` to the library's path. |
| `ch-nofile` | The path or pattern matches nothing. |
| `ch-toolarge` | The query needs all rows at once and they exceed the budget. Raise `.ch.budget`, or select fewer rows or columns first. |
| `ch-changed: a file was replaced meanwhile` | Run the query again. |
| `ch_read: FILE: the file was replaced meanwhile`, also with `ch_rg` or `ch_stream` | The same as `ch-changed`: the file changed during the read. Run it again. |
| `ch-changed: FILE has no column x` | The file was replaced by one without the column `x`, which the query needs. Read it again with `.ch.read`. |
| `ch_read: no column x` | `FILE` has no such column. `cols .ch.read FILE` lists those it has. |
| `x: nyi: clickhouse type T` | L has no column for the type of `x`. Read the others with `.ch.raw.read`. |
| `ch_meta: schema FILE` | The columns or L types of `FILE` differ from those of the first file. Read it on its own. |
| `ch_read: UInt64 N overflows i64` | Use the option `wide`. |
| `ch_read: wide column x mixes UInt64 with another type` | `x` is `UInt64` in some of the files only, so `wide` can't give one type. Read the files one by one. |
| `ch_meta: damaged file: ...`, `unexpected eof` or `lz4 frame: ...` | The file isn't a `Native` file, or it is incomplete. A plain `.native` file that was cut exactly between two blocks can't be recognized: the format has no end mark. |
| `ch_write: not a table`, `ch_write: duplicate column x` | `.ch.write` takes an unkeyed table whose names all differ. Use `0!` on a keyed one. |
| `nyi: list column`, `nyi: column type 10` | `.ch.write` takes symbols for text, and no lists. Cast strings with `` `$ ``. |
| `ch_stream: ..., so nothing was replaced` | The target isn't a splayed table, or holds more than one. Choose another folder. |
| `noupdate` or `sys` inside `peach` | `.ch.read`, `.ch.meta` and queries on a lazy table belong to the main thread, because they keep what they read. Inside `peach` use `.ch.raw.read`, or read the rows into memory first. A read-only call (`reval`, or any under `-b`) can't open a file for the first time either: open the table before it, or use `.ch.raw.read`. |
| `access` or `nofile` for a client of a server with `-u` | A lazy table is refused there. Use `.ch.raw.read`. |
| `wsfull` | The unpacked file or a column needs more memory than there is. |
