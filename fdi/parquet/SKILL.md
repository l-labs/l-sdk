---
name: l-parquet
description: Read and write Apache Parquet files as tables of L, the in-memory column database, with the plugin l-parquet (pq.q, .pq.read, .pq.write). Use it to query a Parquet file or a folder of files with a filter, read only some columns or row groups, look at a file's schema and row counts, save an L table as Parquet with zstd, snappy, lz4 or gzip, convert Parquet to a splayed L table, or cure errors such as pq-lib, pq-toolarge, pq_write or nyi. Load it for ".parquet", ".pq.", "libl_parquet", "row group". Not for ClickHouse Native files or MergeTree tables (l-clickhouse), for SQL text (l-sql, after loading), nor for Parquet in pandas or Rust without L.
---

# Parquet files in L

`.pq.read` opens a file as an L table and reads a column when a query first needs it.
`.pq.write` saves a table. The plugin carries its codecs and needs nothing installed.

## Set up

Put two files of one [release](https://github.com/l-labs/l-sdk/releases) into an empty
folder: the L executable, saved as `l`, and the archive `l-parquet-*-lin-x86_64.tar.gz`
(Linux) or `l-parquet-*-mac-arm64.tar.gz` (Apple silicon).
```sh setup
chmod u+x ./l                                                                   # The L executable of the release
tar -xzf l-parquet-*.tar.gz                                                     # One folder: pq.q, plan.q, libl_parquet.so and examples
cd l-parquet-*/                                                                 # pq.q finds the other two in its own folder
```

Each task is a complete script: save it as `task.q` there and run
`../l task.q -q -s 8 < /dev/null` (`-s 8`: eight worker threads). From another folder load
`\l /path/to/pq.q`. To check the set-up run task 1.

## Tasks

**1. Write a table, read it back.** A path is a symbol that begins with `:`. Make one from
a text with `` hsym`$"/data/x.parquet" ``. An existing file is replaced, whole or not at
all, also while others read it.
```q example
\l pq.q                                                                         / Defines .pq
t:([]sym:`IBM`AMD`IBM;qty:10 30 20;px:140.5 20 141)                             / An unkeyed table: 0! before a keyed one
f:`:trades.parquet                                                              / In the current folder
.pq.write[t;f];                                                                 / Returns f
r:.pq.read f                                                                    / Reads only the footer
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

**2. A folder of files with a filter.** A text with `*` in the **file name** (not in the
folder) gives all matching files as one table. They must agree in names, order and types.
```q example
\l pq.q                                                                         / Defines .pq
system"mkdir -p days";                                                          / .pq.write makes no folder
f:{hsym`$"days/",string[x],".parquet"}                                          / days/2026.01.05.parquet and so on
w:{.pq.write[([]day:3#x;sym:`A`B`C;qty:1 2 3*x-2026.01.04);f x]}                / Three rows a day
w each 2026.01.05+til 3;                                                        / Three files
t:.pq.read"days/*.parquet"                                                      / In the order of their names; a list of symbols works too
show count t                                                                    / From the footers
show select from t where day>=2026.01.06,qty>4                                  / The cheapest condition first
show exec distinct sym from t                                                   / One column of all files
```
```text
9
day        sym qty
------------------
2026.01.06 C   6
2026.01.07 B   6
2026.01.07 C   9
`A`B`C
```

**3. Look into a file** without reading its data. A file with a type that L lacks is refused.
```q example
\l pq.q                                                                         / Defines .pq
t:([]time:2026.01.05D09:30+til 5;sym:5#`a`b;px:1 0n 3 4 5f)                     / Five rows
.pq.write[t;(`:x.parquet;enlist[`rg]!enlist 2)];                                / Two rows in a row group
m:.pq.meta`:x.parquet                                                           / A dictionary, from the footer
show m`cols`types`rows`rg                                                       / Names, a letter for each type, rows; rows of each group, a list for each file
show m[`cols]!sum each m[`stats][;`null]                                        / Nulls; stats has min, max and null of each column, by group
show meta .pq.read`:x.parquet                                                   / The columns, as for any table
```
```text
`time`sym`px
"psf"
5
,2 2 1
time| 0
sym | 0
px  | 1
c   | t f a
----| -----
time| p
sym | s
px  | f
```

**4. Compress, choose the row groups.** Path and options go together as one argument.
```q example
\l pq.q                                                                         / Defines .pq
t:([]sym:100000#`IBM`AMD;qty:til 100000)                                        / Something to compress
.pq.write[t;`:plain.parquet];                                                   / The default codec is none, with 1048576 rows a group
op:`codec`level`rg!(`zstd;3;50000)                                              / zstd, snappy, lz4, gzip; level for zstd and gzip
.pq.write[t;(`:small.parquet;op)];                                              / Smaller groups let a filter skip more
show hcount[`:small.parquet]<hcount`:plain.parquet                              / Sizes on disk
show(select from .pq.read`:small.parquet)~t                                     / The file names its own codec
```
```text
1b
1b
```

**5. Files larger than memory.** A query with row by row filters and sums that can be
joined runs in parts by itself, and skips the row groups whose smallest and largest value
rule out a filter on numbers, dates or times. It does so once the columns exceed
`.pq.budget`, in bytes; the default, 0, is an eighth of the memory. A smaller table is read
whole and its columns are kept. Anything else, such as a median, is refused with
`pq-toolarge`: go group by group with `.pq.rg`, or take the rows of one key into memory, if
they fit into the budget, and work on those: `` med exec x from select x from t where k=3 ``.
```q example
\l pq.q                                                                         / Defines .pq
f:`:big.parquet                                                                 / Pretend that it is big
.pq.write[([]id:til 1000;x:1000#1 2 3 4f);(f;enlist[`rg]!enlist 100)];          / Ten groups
.pq.budget:4000                                                                 / So small only to show the parts
show select n:count i,s:sum x by g:id mod 2 from .pq.read f where id<500        / In parts
show .pq.st`rg_read`rg_pruned                                                   / Read and skipped; .pq.st0[] sets the counters to 0
n:count first(.pq.meta f)`rg                                                    / How many groups there are: rg has a list for each file
part:{[f;i].pq.rg[f;`id`x;i;i+1]}                                               / Two columns of group i: from i up to, not with, i+1
show sum{exec sum x*id from part[x;y]}[f]each til n                             / One group in memory at a time
```
```text
g| n   s
-| -------
0| 250 500
1| 250 750
5 5
1250000f
```

**6. In parallel**, use `.pq.raw.read` inside `peach`; `.pq.read` belongs to the main
thread. Its one argument is a list: the file, and the columns or `()` for all.
```q example
\l pq.q                                                                         / Must be loaded before peach
{.pq.write[([]k:x;v:til 4);hsym`$"p",string[x],".parquet"]}each 0 1 2;          / Three files
one:{exec sum v*k from .pq.raw.read(x;`k`v)}                                    / Reads into memory at once
show one peach`:p0.parquet`:p1.parquet`:p2.parquet                              / A file for each worker
```
```text
0 6 12
```

**7. Convert to a splayed L table**, one row group at a time. To sort a large file, sort the
splayed table column by column; `.pq.write` takes a table from `get` as well.
```q example
\l pq.q                                                                         / Defines .pq
.pq.write[([]sym:`b`a`b;px:1 2 3f);`:in.parquet];                               / A file from anywhere
show .pq.stream[`:in.parquet;`:out]                                             / The folder must be new, empty or a splayed table
show select from get`:out/                                                      / Opens at once, by a map of its files
```
```text
3
sym px
------
b   1
a   2
b   3
```

**8. Prepare a table for writing.** Text has to be symbols (`` `$ `` cuts blanks at both ends);
keys, texts and lists are refused, and so are times beyond 2262.
```q example
\l pq.q                                                                         / Defines .pq
t:([id:1 2]note:("first";"second");until:2026.01.05D00 0Wp;tags:(1 2;3 4))      / Three problems
show @[.pq.write[;`:t.parquet];t;{x}]                                           / A keyed table
u:update`$note from delete tags from 0!t                                        / No key, texts to symbols, no list column
u:update until:0Np from u where until=0Wp                                       / "No end" becomes a null
.pq.write[u;`:t.parquet];                                                       / Now it can be written
show select from .pq.read`:t.parquet                                            / Back in L
show exec string note from .pq.read`:t.parquet                                  / Text again
```
```text
"pq_write: not a table"
id note   until
---------------------------------------
1  first  2026.01.05D00:00:00.000000000
2  second
"first"
"second"
```

**9. Read files of other programs.** Text comes as symbols, which L never frees: for a
column of mostly different texts leave it out. Types that L lacks are an error for the
whole file, `.pq.meta` included; name the columns that you want and the rest doesn't matter:
``.pq.raw.read(`:f.parquet;`id`px)``. It takes a list of files too, but no pattern:
``.pq.raw.read(` sv'`:dir,'key`:dir;`id`px)``. A time zone is gone: add its hours before you
take days or months.

**10. From another program.** In a server that has loaded `pq.q`, any client can send
``select from .pq.read`:/data/x.parquet``; the path is the server's.

## Types

| Parquet or Arrow | L | Written from L as |
|---|---|---|
| string, large string, dictionary | symbol | string |
| int8, uint8, uint16, uint32 | short, short, int, long | int16, int16, int32, int64 |
| uint64 | long; an error past 2^63-1 | int64 |
| float16, decimal | real; float, or long without a scale | float32; float64 |
| timestamp, any unit or zone | timestamp in UTC | timestamp in ns |
| time in s or ms; in us or ns | time; timespan | time in ms; duration in ns |
| date32, bool, int16 to int64, float, double, uuid | date, boolean, short to long, real, float, guid | the same |

L's month (for others an int32, months from 2000.01), minute, second and byte come back as
they were when L reads the file.
Not read: nested types, `date64`, binary, null columns, encrypted files. A null boolean
reads as `0b`, a null string as the empty symbol.

## Rules that people break

- A lazy table needs its file. Replace or delete the file only after `select from r`: a
  table from before shows the rows of the new one.
- A list of options is a dictionary: one option needs `enlist` on both sides, as in task 3.
- `.pq.write[t;f;op]` is a `rank` error: `.pq.write[t;(f;op)]`.
- Other programs should write under another name and rename: a half written file can read
  wrong. `.pq.write` does that by itself.
- Only L's main thread may use `.pq.read` and tables from it.
- Keep `pq.q`, `plan.q` and `libl_parquet.so` in one folder, all from L's release.

## Errors

| You see | Cure |
|---|---|
| `pq-lib: ..` | The library isn't beside `pq.q`: put it there or set `L_PQ_LIB` to its path before L starts |
| `load pq.q ..` | You used `.pq` without `\l pq.q` |
| `pq-nofile: PATH`, `No such file or directory` | The path or pattern matches nothing, or is a folder |
| `Invalid Parquet file`, `file too small` | Not a Parquet file, or a damaged one |
| `pq-toolarge` | Raise `.pq.budget`, or go group by group: task 5 |
| `pq-changed: ..` | The file was replaced and has other columns: `.pq.read` again |
| `pq_write: not a table` | `0!t` |
| `nyi: list column` | From `.pq.write`: task 8 |
| `nyi: column type 10` | From `.pq.write`: a column of single characters, ``update `$'c from t`` |
| `Parquet TIME requires minutes and seconds within one day` | A null in place of `0Wu` or `0Wv` |
| `nyi: column x type ..` | From a read: task 9 |
| `.. is outside 1707.09.22 to 2262.04.11 ..` | A null in place of `0Wp` or `0Wd` |
| `noupdate` or `sys` | `.pq.read` inside `peach`: task 6. Or a file's first `.pq.read` inside `reval` or under `-b`: open the table before, or use `.pq.raw.read`. Inside `reval` name the file by its whole path: a relative one gives `sys` every time |
| `splay` | `ij` and `lj` want rows in memory on the left: `(select from r) lj k` |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | Take a newer release |

## Probes

The plugin's calls show in the probes of the L that loaded it. On Linux x86-64, with root
and [ltrace](https://github.com/l-labs/ltrace) 0.4.1 or newer, `sudo ./ltrace PID calls.bt 10` times them
(row `plugin`). [`calls.bt`](https://github.com/l-labs/l-sdk/blob/main/ffi/c/examples/calls.bt)
is a file of the LSDk repository. `.pq.st` counts groups read and skipped without a tracer.
The probe `lfdi:decode__done` of the plugin itself tells codec, time, rows and bytes of each
column that it reads: [README](https://github.com/l-labs/l-sdk/blob/main/fdi/parquet/README.md#probe-for-a-tracer).
How to: [tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md#parquet).

## More

[Every name, option and type](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Parquet.md) ·
[examples](https://github.com/l-labs/l-sdk/tree/main/fdi/parquet/examples)
