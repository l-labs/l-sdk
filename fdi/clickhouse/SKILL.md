---
name: l-clickhouse
description: Read ClickHouse's files as tables of L, the in-memory column database, and write Native files, with the plugin l-clickhouse (ch.q, .ch.read, .ch.write), without a ClickHouse server. Use it to query a .native, .native.lz4 or .native.zst file or the folder of a MergeTree table with a filter, to exchange tables with a ClickHouse server through Native files, to convert to a splayed L table, or to cure errors such as ch-lib, ch-toolarge, "nyi clickhouse type", "nyi clickhouse codec" or "no MergeTree parts". Load it for "ClickHouse file", "MergeTree", "FORMAT Native", ".ch.", "libl_clickhouse". Not for SQL in ClickHouse's dialect on L tables (l-sql), for Parquet files (l-parquet), nor to send queries to a ClickHouse server.
---

# ClickHouse files in L

`.ch.read` opens a file in ClickHouse's `Native` format, or the folder of a `MergeTree`
table, as an L table, and reads a column when a query first needs it. `.ch.write` saves a
`Native` file. The plugin needs no server and nothing installed.

## Set up

Put two files of one [release](https://github.com/l-labs/l-sdk/releases) into an empty
folder: the L executable, saved as `l`, and the archive
`l-clickhouse-*-lin-x86_64.tar.gz` (Linux) or `l-clickhouse-*-mac-arm64.tar.gz` (Apple
silicon).
```sh setup
chmod u+x ./l                                                                   # The L executable of the release
tar -xzf l-clickhouse-*.tar.gz                                                  # One folder: ch.q, plan.q, libl_clickhouse.so and examples
cd l-clickhouse-*/                                                              # ch.q finds the other two in its own folder
```

Each task is a complete script: save it as `task.q` there and run
`../l task.q -q -s 8 < /dev/null` (`-s 8`: eight worker threads). From another folder load
`\l /path/to/ch.q`. To check the set-up run task 1.

## Tasks

**1. Write a table, read it back.** A path is a symbol that begins with `:`. Make one from
a text with `` hsym`$"/data/x.native" ``. An existing file is replaced, whole or not at all.
```q example
\l ch.q                                                                         / Defines .ch
t:([]sym:`IBM`AMD`IBM;qty:10 30 20;px:140.5 20 141)                             / An unkeyed table: 0! before a keyed one
f:`:trades.native                                                               / In the current folder
.ch.write[t;f];                                                                 / Returns f
r:.ch.read f                                                                    / Reads only the headers
show select sum qty by sym from r                                               / Query it like any table: reads two of three columns
m:select from r                                                                 / All of it in memory: m no longer needs the file
show m~t                                                                        / Nothing was lost
```
```text
sym| qty
---| ---
AMD| 30
IBM| 30
1b
```

**2. A `MergeTree` table from its folder**, such as `/var/lib/clickhouse/data/db/table`. You
need the right to read it; its server may be running. The archive has a small one.
```q example
\l ch.q                                                                         / Defines .ch
t:.ch.read`:examples/server/data/d/t                                            / The table's folder, or one part in it
show count t                                                                    / Without the rows that a DELETE has marked
show select a,s,n,d from t where a within 5 7                                   / a leads the table's ORDER BY
show .ch.st`rg_read`rg_pruned                                                   / So most granules were skipped
```
```text
22
a s  n  d
------------------
5 v0    2024.03.04
6 v1 60 2024.03.05
7 v2 70 2024.03.06
1 5
```

**3. Exchange with a server** through `Native` files. On the server's side:
```sh
clickhouse-client -q "SELECT * FROM db.t FORMAT Native" > t.native              # Then .ch.read`:t.native
clickhouse-client -q "INSERT INTO db.t FORMAT Native" < out.native              # After .ch.write[t;`:out.native]
```

The server matches columns by name and converts types where it can. Compress with `zstd`
or `lz4` (`level` is for `zstd`): `.ch.read` sees by itself how a file is packed.
```q example
\l ch.q                                                                         / Defines .ch
t:([]id:1 2;day:2026.01.05 0Nd;at:2026.01.05D09:30 2026.01.05D09:31)            / With a null
.ch.write[t;(`:out.native.zst;`codec`level!(`zstd;3))];                         / Path and options are one argument
m:.ch.meta`:out.native.zst                                                      / A dictionary, from the headers
show m`cols`types`rows                                                          / Names, a letter for each type of L, rows
show t~select from .ch.read`:out.native.zst                                     / The server sees Int64, Nullable(Date32), DateTime64(9)
```
```text
`id`day`at
"jdp"
2
1b
```

**4. A folder of files with a filter.** A text with `*` in the **file name** (not in the
folder) gives all matching files as one table. They must agree in names, order and types.
```q example
\l ch.q                                                                         / Defines .ch
system"mkdir -p days";                                                          / .ch.write makes no folder
f:{hsym`$"days/",string[x],".native"}                                           / days/2026.01.05.native and so on
w:{.ch.write[([]day:3#x;sym:`A`B`C;qty:1 2 3*x-2026.01.04);f x]}                / Three rows a day
w each 2026.01.05+til 3;                                                        / Three files
t:.ch.read"days/*.native"                                                       / In the order of their names; a list of symbols works too
show select from t where day>=2026.01.06,qty>4                                  / The cheapest condition first
show exec distinct sym from t                                                   / One column of all files
```
```text
day        sym qty
------------------
2026.01.06 C   6
2026.01.07 B   6
2026.01.07 C   9
`A`B`C
```

**5. Text without symbols.** Text comes as symbols, which L never frees. For long or mostly
different texts ask for lists of characters.
```q example
\l ch.q                                                                         / Defines .ch
.ch.write[([]id:1 2 3;url:`$("/a?x=1";"/b?x=2";"/a?x=3"));`:hits.native];       / A file from anywhere
t:.ch.read(`:hits.native;enlist[`strings]!enlist`url)                           / Names of columns, or 1b for all texts
show select id,url from t where url like"/a*"                                   / like works on both
```
```text
id url
-----------
1  "/a?x=1"
3  "/a?x=3"
```

**6. Files larger than memory.** A query with row by row filters and sums that can be
joined runs in parts by itself. Anything else goes block by block with `.ch.rg`.
```q example
\l ch.q                                                                         / Defines .ch
f:`:big.native                                                                  / Pretend that it is big
.ch.write[([]id:til 1000;x:1000#1 2 3 4f);(f;enlist[`rg]!enlist 100)];          / Ten blocks of 100 rows
.ch.budget:4000                                                                 / So small only to show the parts
show select n:count i,s:sum x by g:id mod 2 from .ch.read f where id<500        / In parts
show .ch.st`rg_read`rg_pruned                                                   / Read and skipped: Native files have no index, MergeTree has (task 2)
n:count first(.ch.meta f)`rg                                                    / How many blocks there are: rg has a list for each file
part:{[f;i].ch.rg[f;`id`x;i;i+1]}                                               / Two columns of block i: from i up to, not with, i+1
show sum{exec sum x*id from part[x;y]}[f]each til n                             / One block in memory at a time
```
```text
g| n   s
-| -------
0| 250 500
1| 250 750
10 0
1250000f
```

**7. In parallel**, use `.ch.raw.read` inside `peach`; `.ch.read` belongs to the main
thread. Its one argument is a list: the file, the columns or `()` for all, and options.
With `strings` it answers a dictionary, in which a text column is a pair: where each text
starts, and all characters.
```q example
\l ch.q                                                                         / Must be loaded before peach
{.ch.write[([]k:x;v:til 4);hsym`$"p",string[x],".native"]}each 0 1 2;           / Three files
one:{exec sum v*k from .ch.raw.read(x;`k`v)}                                    / Reads into memory at once
show one peach`:p0.native`:p1.native`:p2.native                                 / A file for each worker
.ch.write[([]url:`$("/a?x=1";"/b?x=2";"/a?x=3"));`:u.native];                   / And one with texts
urls:{u:.ch.raw.read[(x;`url;enlist[`strings]!enlist`url)]`url;u[0]_u 1}        / Cut the characters at the starts
show count each group raze{(x?"?")#x}each'urls peach enlist`:u.native           / No symbol for a url
```
```text
0 6 12
"/a"| 2
"/b"| 1
```

**8. Convert to a splayed L table**, a window of rows at a time. Another L process opens it
with `get` and needs no plugin for that.
```q example
\l ch.q                                                                         / Defines .ch
show .ch.stream[`:examples/server/data/d/t;`:out]                               / The folder must be new, empty or a splayed table
show count select from get`:out/                                                / Opens at once, by a map of its files
```
```text
22
22
```

**9. Prepare a table for writing.** Text has to be symbols; keys, texts and lists are
refused. Times of day, months, spans and bytes lose their type: cast them after reading.
`` `$ `` cuts blanks at both ends of a text.
```q example
\l ch.q                                                                         / Defines .ch
t:([id:1 2]note:("first";"second");at:09:30:00.000 16:00:00.000)                / A key, texts, times
show @[.ch.write[;`:t.native];t;{x}]                                            / A keyed table
.ch.write[update`$note from 0!t;`:t.native];                                    / No key, texts to symbols
r:.ch.read`:t.native                                                            / at is an int now: milliseconds
show update string note,"t"$at from r                                           / "u" minute, "v" second, "m" month, "n" timespan
```
```text
"ch_write: not a table: unkey it with 0!"
id note     at
------------------------
1  "first"  09:30:00.000
2  "second" 16:00:00.000
```

**10. From another program.** In a server that has loaded `ch.q`, any client can send
``select from .ch.read`:/data/x.native``; the path is the server's.

## Types

| ClickHouse | L | Written from L as |
|---|---|---|
| `Int8`, `UInt8`, `UInt16`, `UInt32` | short, short, int, long | `Int16`, `Int16`, `Int32`, `Int64` |
| `UInt64` | long; an error from 2^63 on | `Int64` |
| `Int16` to `Int64`, `Float32`, `Float64`, `Bool`, `UUID` | the same | the same; `Nullable` where there is a null |
| `Decimal` up to 38 digits | float; long up to 18 digits without a scale | `Float64`, `Int64` |
| `Date`, `Date32` | date | `Date32` |
| `DateTime`, `DateTime64`, any zone | timestamp in UTC | `DateTime64(9, 'UTC')` |
| `String`, `FixedString`, `Enum`, `LowCardinality(String)` | symbol | `String` |

`Array`, `Map`, `Tuple`, `JSON`, `IPv6`, 128 bit integers and the like are an error for the
whole table, `.ch.meta` included: name the other columns, ``.ch.raw.read(f;`id`px)``. A null `Bool`, `String` or
`UUID` can't be told from false, empty or zero. `.ch.meta` gives L's types alone; the
server's own names for them are in the file `columns.txt` of each part.

## Rules that people break

- A lazy table needs its files. Delete them only after `select from r`.
- One option needs `enlist` on both sides, as in task 5. `.ch.write[t;f;op]` is a `rank` error.
- A `MergeTree` table on several disks has a folder on each: read them all, as a list.
- Rows are read as the parts hold them. What the engine does at a merge or at `FINAL`
  (`ReplacingMergeTree` and others) isn't done. The last version of each key `k`:
  `` select by k from `ver xasc select from t ``.
- An `ALTER` that waits isn't applied. `OPTIMIZE TABLE t FINAL` on the server finishes it.
- Never keep a copy of a part inside the table's folder. `.ch.write` writes no parts.
- Only L's main thread may use `.ch.read` and tables from it.

## Errors

| You see | Cure |
|---|---|
| `ch-lib: ..` | The library isn't beside `ch.q`: put it there or set `L_CH_LIB` to its path before L starts |
| `load ch.q ..` | You used `.ch` without `\l ch.q` |
| `ch-nofile: PATH`, `No such file or directory` | The path or pattern matches nothing |
| `not a MergeTree table`, `no MergeTree parts` | The folder is empty, or is not the table's own |
| `damaged file: ..`, `empty file`, `lz4 frame: ..` | Not a `Native` file, for example a CSV file, or an incomplete one |
| `x: nyi: clickhouse type T` | Read the other columns with `.ch.raw.read` |
| `nyi: clickhouse codec T` | The same, or let the server write the column with `CODEC(ZSTD)` |
| `ch-toolarge` | Raise `.ch.budget`, or go block by block: task 6 |
| `ch-changed: ..` | The file was replaced, or a part merged away, meanwhile: run it again |
| `ch_write: not a table`, `nyi: list column`, `nyi: column type 10` | Task 9 |
| `noupdate` or `sys` | `.ch.read` inside `peach`: task 7. Or a file's first `.ch.read` inside `reval` or under `-b`: open the table before, or use `.ch.raw.read`. Inside `reval` name the file by its whole path: a relative one gives `sys` every time |
| `splay` | `ij` and `lj` want rows in memory on the left: `(select from r) lj k` |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | Take a newer release |

## Probes

The plugin's calls show in the probes of the L that loaded it. On Linux x86-64, with root
and [ltrace](https://github.com/l-labs/ltrace) 0.4.1 or newer, `sudo ./ltrace PID calls.bt 10` times them
(row `plugin`). [`calls.bt`](https://github.com/l-labs/l-sdk/blob/main/ffi/c/examples/calls.bt)
is a file of the LSDk repository. `.ch.st` counts granules read and skipped without a tracer.
The probe `lfdi:decode__done` of the plugin itself tells codec, time, rows and bytes of each
column that it reads: [README](https://github.com/l-labs/l-sdk/blob/main/fdi/clickhouse/README.md#probe-for-a-tracer).
How to: [tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md).

## More

[Every name, option and type](https://github.com/l-labs/l-sdk/blob/main/docs/guides/ClickHouse.md) ·
[examples](https://github.com/l-labs/l-sdk/tree/main/fdi/clickhouse/examples)
