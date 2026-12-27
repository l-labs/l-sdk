# `ffi/sql`: PostgreSQL and ClickHouse SQL for L

The plugin runs SQL over the tables of L, in PostgreSQL's or ClickHouse's
dialect. It is a shared library, `libl_sql.so`, and [`sql.q`](sql.q), which
loads it and gives you the namespace `.sql`. The library is written in Rust on
the SQL engine Apache DataFusion and the L SDK.

This page is the reference: [the `.sql` functions](#the-sql-functions),
[types](#types), [known limits](#known-limits) and
[every SQL function](#reference-every-function). Its first steps are in the
[guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/SQL.md).

**[Set it up](https://github.com/l-labs/l-sdk/blob/main/ffi/sql/SETUP.md)**: one
archive to unpack, or a build of your own.

| Path | What it is |
| --- | --- |
| `sql.q` | The functions `.sql`; it loads the library beside it |
| `SETUP.md` | The installation, the first query and the usual errors |
| `examples/` | Scripts that each show one task and what it prints |
| `probes.bt`, `probes.d` | What a tracer reads, on Linux and on macOS: see [Probes](#probes-for-a-tracer) |
| `LICENSE`, `NOTICE`, `THIRD_PARTY.txt` | Ours, and those of the crates inside the library. `notices.py` writes the last one |
| `tests/`, `bench/`, `src/`, `c/` | The checks, a timing script and the library's source: only in the repository, like the Cargo files and `exports.lin`, the names that the library shows |

## Contents

- [Start](#start)
- [What Is Left Out](#what-is-left-out)
- [The `.sql` Functions](#the-sql-functions)
  - [Tables of Your Own](#tables-of-your-own)
  - [The Last Statement and the Totals](#the-last-statement-and-the-totals)
  - [Errors](#errors)
- [Usage](#usage)
- [Table Building & Metadata Coverage](#table-building--metadata-coverage)
- [Types](#types)
- [Numbers, Division and Overflow](#numbers-division-and-overflow)
- [Known Limits](#known-limits)
- [What Makes a Query Fast](#what-makes-a-query-fast)
- [Reference: every function](#reference-every-function)
  - [Maths](#maths)
  - [Conditions and nulls](#conditions-and-nulls)
  - [Text](#text)
  - [Regular expressions](#regular-expressions)
  - [Dates and times](#dates-and-times)
  - [Arrays](#arrays)
  - [Structs and maps](#structs-and-maps)
  - [Types and the engine](#types-and-the-engine)
  - [Aggregates](#aggregates)
  - [Window functions](#window-functions)
  - [Operators](#operators)
  - [Special forms](#special-forms)
  - [Conversions](#conversions)
  - [Dates and times of ClickHouse](#dates-and-times-of-clickhouse)
  - [Conditions, numbers and text of ClickHouse](#conditions-numbers-and-text-of-clickhouse)
  - [Aggregates of ClickHouse](#aggregates-of-clickhouse)
  - [Aggregates with a condition](#aggregates-with-a-condition)
  - [Functions that plans show](#functions-that-plans-show)
  - [Types in `pg`](#types-in-pg)
  - [Types in `ch`](#types-in-ch)
  - [Parts of a query](#parts-of-a-query)
  - [Statements](#statements)
  - [Tables about tables](#tables-about-tables)
- [Threads, Memory and Stopping](#threads-memory-and-stopping)
- [Probes for a Tracer](#probes-for-a-tracer)
- [With L's Debugger](#with-ls-debugger)

## Start

Download `l-sql-VERSION-lin-x86_64.tar.gz` or `l-sql-VERSION-mac-arm64.tar.gz`
from the [releases](https://github.com/l-labs/l-sdk/releases). It unpacks to one
folder, with nothing to build. Two of its files matter: `libl_sql.so`, the
library, and `sql.q`, which loads it. Keep them in one folder, start L there
and type:

```q
\l sql.q
trades:([] sym:`AAPL`MSFT`AAPL; px:185.5 420 186.5; sz:100 50 20)
.sql.q[`pg; "SELECT sym, sum(sz) AS vol FROM trades GROUP BY sym ORDER BY sym"]
```

```
sym  vol
--------
AAPL 120
MSFT 50
```

From another folder, load `sql.q` by its path. A library elsewhere is named by
`L_SQL_LIB=/path/to/libl_sql.so` in the environment. Its name ends in `.so` on
macOS too.

## What Is Left Out

Data comes from L tables only. File formats, external tables and
`COPY ... TO 'file'` are not built in, nor are Parquet, Avro, reading
compressed files and hashing functions such as `md5`.

## The `.sql` Functions

All SQL execution, planning, and parsing entry points take an explicit dialect
symbol as their first argument: `` `pg `` (PostgreSQL) or `` `ch `` (ClickHouse).
`` `postgres ``, `` `postgresql ``, `` `ansi ``, the empty symbol and `::` mean `` `pg `` as well,
and `` `clickhouse `` means `` `ch ``. Another name is the error `unknown SQL dialect`.

| Function | Signature | Purpose & Return |
| :--- | :--- | :--- |
| `.sql.query` | `[dialect; sql]` | Runs one statement on the tables and views of the workspace. A query returns a table, never a keyed one. `INSERT` and `CREATE TABLE` return the name of the table as a symbol, `CREATE VIEW` and `DROP` a small table of names. |
| `.sql.q` | `[dialect; sql]` | Shorthand alias that calls `.sql.query[dialect; sql]`; curries cleanly (e.g. ``pg:.sql.q`pg``, ``ch:.sql.q`ch``). |
| `.sql.queryTables` | `[dialect; tbls; sql]` | The same with tables of your own, `tbls`, which go before those of the workspace. An `INSERT` into one of them returns the new table. |
| `.sql.explain` | `[dialect; sql]` | Plans a statement and runs nothing. Returns a dictionary: `dialect`, `normalized` (the statement as the engine gets it), `rewrites`, `pushed` (what L itself computes), `logical_plan` and `physical_plan`. |
| `.sql.explainTables` | `[dialect; tbls; sql]` | The same with tables of your own. |
| `.sql.parse` | `[dialect; sql]` | Reads a statement and looks up no table. Returns a dictionary: `ok`, `dialect`, `normalized`, `tables`, `rewrites`, `error`, `line` and `col`. |
| `.sql.tables` | `[]` | A table of all tables and SQL views: `table`, `kind` (`in_memory`, `keyed`, `splayed`, `partitioned`, `parquet` or `view`), `rows`, `cols` and `keys`. |
| `.sql.meta` | `[tbl_or_sym]` | A table of the columns of a table or view, given by name or as a value: `col`, `l_type` (L's letter for the type), `sql_type`, `arrow_type` (the type in the engine), `nullable`, `is_key`, `attr`, `stored` (is it compressed?) and `bridge` ([how the engine gets it](#the-last-statement-and-the-totals)). |
| `.sql.last` | `[]` | [A dictionary about the last statement](#the-last-statement-and-the-totals). |
| `.sql.stat` | `[]` | [Totals](#the-last-statement-and-the-totals) since the start or the last `.sql.reset[]`. |
| `.sql.reset` | `[]` | Sets the totals to 0, empties `.sql.history` and **drops all SQL views**. Returns `1b`. |
| `.sql.profile` | `[fn]` | Runs `fn[]` with the trace on. Returns a dictionary: `result`, `profile` (`.dbg.profile[]`) and `last` (`.sql.last[]`). |

### Tables of Your Own

`.sql.query`, `.sql.q` and `.sql.explain` find every global table by its name.
A table that has no global name, such as a local variable of a function, a
computed table or a variable at the debugger's prompt, is given to
`.sql.queryTables` or `.sql.explainTables`:

- **A dictionary of names and tables**: `` `a`b!(tblA; tblB) `` makes `a` and `b`
  known to the statement.
- **One table**, keyed or not: the statement calls it `tbl`, `data` or `t`.
- These names go before global ones of the same name, for this call only. Any
  other table is still found in the workspace, so both can be joined.
- A compressed table stays compressed on its way in.

### The Last Statement and the Totals

`.sql.last[]` returns these entries. Times are in microseconds.

| Entry | What it is |
|---|---|
| `qid` | The number of the statement since L started |
| `dialect`, `sql`, `normalized` | The dialect, your text, and the text that the engine got |
| `status` | `` `ok ``, or the phase that failed: `parse`, `catalog`, `plan`, `pushdown`, `exec`, `materialize` |
| `error`, `line`, `col` | The text of the error and its place in the statement; 0 if none is known |
| `parse_us` | Reading the text |
| `plan_us` | Planning |
| `pushdown_us` | What L itself computed: filters and groups |
| `bridge_us` | Handing L's columns to the engine |
| `exec_us` | What the engine computed |
| `materialize_us` | Making the L table of the answer |
| `total_us` | The whole statement |
| `rows_in` | Rows that the engine got from L |
| `rows_out`, `cols_out` | Rows and columns of the answer, or rows that were written |
| `pushed_tables`, `pushed_exprs` | The tables, and for each what L was asked to compute |
| `bridge_cols`, `bridge_modes` | The columns, and how the engine got each |
| `physical_plan` | The plan that ran |

A column reaches the engine in one of these ways: `zero_copy`, lent as it is;
`zero_copy_bitmap`, lent, with a map of its nulls; `epoch_shift`, copied because
dates and times count from another day; `dict_or_string`, symbols and texts;
`stored_decode`, unpacked from its compressed form.

`.sql.stat[]` adds up over all statements. The names that end in `_ns` are
nanoseconds of the phases above. `queries` and `errors` count statements;
`zero_copy_cols`, `bitmap_cols`, `epoch_cols`, `dict_cols` and `decoded_cols`
count columns by the way above; `pushed_filters` and `pushed_aggs` count
conditions and groups that L computed; `rows_in` and `rows_out` count rows.

### Errors

A statement that fails raises an L error and changes nothing.

| Text | When |
|---|---|
| `sql[PHASE LINE:COL]: text` | The usual form. `LINE:COL` is left out where the place isn't known. |
| `wsfull` | The statement needs more memory than L may use. `.sql.last[]` has the full text. |
| `stop` | Ctrl-C, or the time limit of `\T` |
| `unknown SQL dialect 'x' (expected ..)` | The first argument is no dialect |
| `sql_exec: ..`, `sql_explain: ..`, `sql_parse: ..` | An argument has the wrong type |
| `sql-tables` | `tbls` is neither a table nor a dictionary of names and tables |
| `sql-lib: no .. (L_SQL_LIB)`, `sql-lib: no libl_sql.so beside ..` | The library isn't there |

`.sql.explain`, `.sql.explainTables` and `.sql.meta` name a missing table
without the `sql[..]` in front: `table 'x' not found`. `.sql.parse` raises no
error for a wrong statement: `ok` is `0b`, and `error` has the text.

## Usage

All SQL entry points take an explicit dialect symbol: `` `pg `` (PostgreSQL) or `` `ch `` (ClickHouse).
The folder `examples` has short scripts that show one task each with its output.

```q
\l sql.q

/ The tables that the examples below use
trades:([] sym:`AAPL`NVDA`AAPL`MSFT; ts:2026.12.01D09:30+0D00:01*til 4; px:185.5 140.25 186 420; sz:100 50 20 10; side:`B`S`B`B; venue:`X`X`Y`Y)
tblA:([] id:1 2 3; a:10 20 30)
tblB:([] id:2 3 4; b:`x`y`z)
localTbl:select from trades where sz>5

/ PostgreSQL (`pg) over global L tables; .sql.q calls .sql.query
.sql.q[`pg; "SELECT sym, count(*) AS n, sum(px * sz) AS notional FROM trades GROUP BY sym ORDER BY sym"]
.sql.query[`pg; "SELECT sym, avg(px) AS avg_px FROM trades GROUP BY sym"]

/ ClickHouse (`ch): PREWHERE, -If combinators, argMax, uniqExact, quantile, LIMIT BY, SETTINGS
.sql.q[`ch; "SELECT sym, countIf(px > 100.0) AS hi, sumIf(sz, side = 'B') AS bvol, argMax(px, ts) AS last_px, uniqExact(venue) AS nv, quantile(0.5)(px) AS med FROM trades PREWHERE sym IN ('AAPL', 'NVDA') GROUP BY sym ORDER BY sym SETTINGS max_threads = 4"]

/ Curried shorthand if desired
pg: .sql.q`pg
ch: .sql.q`ch
pg "SELECT count(*) FROM trades"

/ Query explicit local or debugger-frame tables (sym!tables dict, or a single table aliased as tbl/data/t)
.sql.queryTables[`pg; `a`b!(tblA; tblB); "SELECT * FROM a JOIN b ON a.id = b.id"]
.sql.queryTables[`pg; localTbl; "SELECT avg(px) AS avg_px FROM tbl WHERE sz > 10"]

/ Build, populate, and inspect L tables & views directly from SQL
.sql.q[`pg; "CREATE TABLE orders (id BIGINT PRIMARY KEY, sym VARCHAR, ts TIMESTAMP, px DOUBLE PRECISION, g UUID)"]
.sql.q[`pg; "INSERT INTO orders (id, sym, px) VALUES (1, 'AAPL', 185.5), (2, 'MSFT', 420.0)"]
.sql.q[`pg; "CREATE TABLE summary AS SELECT sym, sum(sz) AS vol FROM trades GROUP BY sym ORDER BY sym"]
.sql.q[`ch; "CREATE TABLE ticks (sym LowCardinality(String), ts DateTime64(9), px Float64, tags Array(Int64)) ENGINE = Memory ORDER BY (sym)"]
.sql.q[`pg; "CREATE VIEW v_buys AS SELECT sym, px, sz FROM trades WHERE side = 'B'"]
.sql.q[`pg; "DROP VIEW v_buys"]
.sql.q[`pg; "DROP TABLE orders"]

/ Catalog and metadata introspection (SQL + L)
.sql.tables[]
.sql.meta`trades
.sql.meta localTbl
.sql.q[`pg; "DESCRIBE trades"]
.sql.q[`ch; "DESCRIBE TABLE trades"]
.sql.q[`pg; "SHOW TABLES"]
.sql.q[`pg; "SHOW VIEWS"]
.sql.q[`pg; "SHOW COLUMNS FROM trades"]
.sql.q[`pg; "SELECT table_name, table_type FROM information_schema.tables WHERE table_schema = 'public'"]
.sql.q[`ch; "SELECT table_name FROM system.tables WHERE table_schema = 'public'"]

/ Look at plans: what is computed, and what L itself computes
.sql.explain[`pg; "SELECT sym, sum(sz) FROM trades WHERE sym = 'AAPL' AND px > 100.0 GROUP BY sym"]
.sql.explain[`ch; "SELECT sym, sumIf(sz, side = 'B') FROM trades PREWHERE px > 100.0 GROUP BY sym"]
.sql.explainTables[`pg; localTbl; "SELECT sym, sum(sz) FROM tbl GROUP BY sym"]

/ Fast syntax & rewrite check without touching tables
.sql.parse[`pg; "SELECT sym, sum(sz) FROM trades GROUP BY sym"]
.sql.parse[`ch; "SELECT sym, px FROM trades ORDER BY px DESC LIMIT 2 BY sym"]
```

## Table Building & Metadata Coverage

- **Statements that write**: `CREATE [OR REPLACE] TABLE [IF NOT EXISTS]` (empty schema DDL and `AS SELECT` / CTAS, `PRIMARY KEY` makes a keyed table, `UUID` a guid column, ClickHouse's `ORDER BY` sorts the table), `INSERT [OVERWRITE] INTO` (full and partial column lists with typed L null padding, keyed upsert and unkeyed append), `DROP TABLE [IF EXISTS]`, `CREATE [OR REPLACE] VIEW`, and `DROP VIEW [IF EXISTS]`.
- **INSERT**: every value is cast to the L type of its column (month, minute, char, strings, enumerations and arrays included); one that does not fit is an error that names the column. In the `` `ch `` dialect the cast is ClickHouse's: it cuts a fraction, and a number too large for a `Float32` is infinite. A row of an existing key replaces the old row, and the last row of a repeated key wins; a null key is an error. Numbers written in a `VALUES` list round half away from zero, float columns round half to even; the items of arrays do the same. Rows for a table bound by `.sql.queryTables` go to that table: the new table is the answer, and the workspace is not touched. An `INSERT` appends in place, whatever the size of the table. Only a table that another variable holds too is copied first, and that variable keeps the old rows.
- **Array and `BYTEA` columns of an empty table**: L keeps no type for them until they have rows, so the rows of the first `INSERT` decide it, and
  nothing is cast: 1.5 in the first row of an `Array(Int64)` stays 1.5. Cast in that `INSERT`, or make the table with `CREATE TABLE .. AS SELECT`.
- **PRIMARY KEY** must name the first columns of the table, in their order, because L keeps key columns first, and a column beside the key is needed; anything else is an error.
- **Views** read the workspace: `CREATE VIEW` refuses a table bound by `.sql.queryTables`. A view that reads `t` reads the call's own `t` when a later call binds one. A name that is a view and, assigned later in L, also a table is an error. A client of a server that was started with `-b` can't change a table, but it can create and drop views.
- **Column options**: `NOT NULL`, `UNIQUE` and the digits in `varchar(n)`, `numeric(p, s)`, `timestamp(p)`, `DateTime` and `DateTime64(p)` are accepted and not enforced, because an L column has no place for them. `DEFAULT`, `GENERATED`, `CHECK` and ClickHouse's `MATERIALIZED`, `ALIAS`, `EPHEMERAL` and `CODEC` are errors.
- **Failures change nothing**: a statement checks and builds everything first and stores last. `DROP` checks every name first and removes only tables (`DROP TABLE`) or views (`DROP VIEW`); `CREATE` never replaces a variable or a function, nor a view by a table.
- **Answers**: a statement that writes answers with names, never with rows: `INSERT` and `CREATE TABLE` with the table's name as a symbol, `CREATE VIEW` and `DROP` with a small table of names. An `INSERT` into a table given to `.sql.queryTables` answers with the new table, which is stored nowhere else. `.sql.last[]` has the number of rows written in `rows_out`.
- **Namespaces**: a plain name belongs to the current namespace of L (`\d`), for reading, `CREATE`, `INSERT` and `DROP` alike. A query can also read a table by its full name (`SELECT * FROM ".ns.t"`), and `INSERT` can write to it; `CREATE` and `DROP` refuse such a name.
- **Not supported**, each with an error that says so: `TRUNCATE`, `COPY`, `SHOW CREATE`, `CREATE INDEX`, `UPDATE`, `DELETE`, `TEMP` tables and views, `FOR UPDATE`, `ON CLUSTER`, `DROP .. CASCADE`, options of `CREATE VIEW`, and engines other than MergeTree, Memory and Log.
- **Values from outside** belong in a table, never in the text of a query: ``.sql.queryTables[`pg; enlist[`arg]!enlist ([]name:enlist x); "SELECT t.* FROM t, arg WHERE t.name = arg.name"]`` finds the rows whose name is the text `x`, whatever `x` holds. There are no `$1` or `?` parameters. If a value has to be in the text, double each `'` in it, and in the `` `ch `` dialect each backslash too.
- **Quotes**: a quoted text ends at its own quote. In `pg` a backslash in `'..'` is a letter like any other, and `E'..'` reads escapes; `ch` reads ClickHouse's escapes in texts and in names in backquotes.
- **Names**: `public.t` is `t`. In PostgreSQL an unquoted name is lower case and a quoted name is exact, for tables and columns (`SELECT "bidSize" FROM "Trades"`). In ClickHouse names always keep their case (`SELECT bidSize FROM Trades`).
- **Metadata & Catalog**: `.sql.tables[]`, `.sql.meta[tbl_or_sym]`, `DESCRIBE` / `DESCRIBE TABLE`, `SHOW TABLES` and `SHOW VIEWS` (the workspace's own, also with `LIKE`), `SHOW COLUMNS`, and the [tables about tables](#tables-about-tables) of `information_schema` and `system`.

## Types

| L column | SQL type | Comes back as |
| --- | --- | --- |
| boolean `b` | `BOOLEAN` | boolean. L has no null boolean: SQL `NULL` reads `0b` |
| byte `x` | `TINYINT UNSIGNED` | byte; `NULL` reads `0x00` |
| short, int, long `h i j` | `SMALLINT`, `INTEGER`, `BIGINT` | the same type. `0W` and `-0W` are ordinary numbers in SQL |
| real, float `e f` | `REAL`, `DOUBLE` | the same type; decimals become floats |
| char `c` | `VARCHAR` | a char vector when the query returns the column itself, where `NULL` reads a blank; strings when it computes text from it |
| symbol `s`, enumeration | `VARCHAR` (dictionary) | symbols; the empty symbol is `NULL` |
| strings | `VARCHAR` | a list of char vectors; `NULL` reads `""` |
| date, month `d m` | `DATE` | date; a month column that the query returns as it is stays a month |
| timestamp, datetime `p z` | `TIMESTAMP` | timestamp; a datetime column that the query returns as it is stays a datetime |
| time, second, minute `t v u` | `TIME` | the column's own type when the query returns it as it is; time for `TIME(3)` or coarser; timespan for every other `TIME` |
| timespan `n` | `INTERVAL` | timespan |
| guid `g` | `UUID` | guid; the null guid is `NULL` |
| byte vectors | `BYTEA` | byte vectors; `NULL` reads `0#0x00` |
| lists of vectors of one type | `ARRAY` | the same lists |

- The type of a column depends on the statement and the tables' types, never on the values. A column that a query returns, filters,
  sorts, groups, joins, or puts through `min`, `max`, `first_value`, `last_value`, `lag`, `lead`, `coalesce` or a `UNION` (also a recursive one) keeps that type when every
  value beside it is of the same L type; a function, a `CASE`, a cast
  or arithmetic gives the SQL type's own. `CREATE TABLE t (x TIME)` makes an L time column; `CREATE TABLE ... AS SELECT` keeps the type of the query, a timespan for a plain `TIME`.
- A symbol column comes back as symbols, and so do the names in `SHOW TABLES`, `SHOW COLUMNS` and `information_schema`. Text that a query computes (`||`, `upper`,
  `CAST(.. AS text)`, a literal, a `UNION` or `coalesce` of a symbol column with other text, `array_agg`) and plain text columns come back
  as strings, so a query never adds its results to L's symbol table for ever. `CREATE TABLE t (s VARCHAR)` makes a symbol column.
- `0Wd`, `0Wp`, `0Wt`, `0Wn` and their negatives are SQL's infinities: they compare, sort, group and join, and
  `DATE 'infinity'` and `TIMESTAMP '-infinity'` name them (in `INSERT` too; the bare text `'infinity'` is an error there). Arithmetic, casts and functions over an infinite value raise an error,
  in a constant as in a column; a cast to the value's own type keeps it. A filter that the planner turns into a comparison of the
  column, such as `extract(year FROM d) = 2020`, raises none where L evaluates it: an infinite value is in no year.
- A minute, second or time of L is a count and may lie outside a day (`30:00`, `-00:05`). SQL has no `TIME` for it: it compares, sorts,
  groups, joins and comes back as it is, and a function, a cast or arithmetic over it raises an error.
- A timestamp past 2262-04-11 (or before 1707) and a finer or larger value than the L type holds raise an error, never another value.
- The lowest `SMALLINT`, `INTEGER` and `BIGINT` (-32768, -2^31, -2^63) are L's nulls: as a result or in an `INSERT` they raise an error that
  names the column.
- An interval with months raises an error as a result, because a month has no fixed length. Two intervals are
  compared by months, then days, then time, so `'1 month' = '30 days'` and `'30 hours' > '1 day'` are false, where PostgreSQL counts 30 days and
  24 hours. A difference of two timestamps is compared by its length.
- In the `` `pg `` dialect text read as a `TIMESTAMP` loses its offset (`'2026-01-05 10:00:00+05'` is 10:00), a constant `TIMESTAMPTZ` is kept as its moment in UTC (05:00; text from a column loses the offset), and text read as `BYTEA` is `'\x0405'` or the letters themselves.
- Text compared with a `UUID` is read as one; text that is no uuid is an error.
- A mixed list, a list of dictionaries, a function, and text that is not UTF-8 have no SQL form: a query that reads such a
  column fails and names it. Queries that leave the column out work.

## Numbers, Division and Overflow

L has no `numeric` type. Where PostgreSQL would answer with a `numeric`, the answer is a float, close to that
value to about 15 digits. `+`, `-` and `*` of two decimals are exact to that many digits (`0.1 + 0.2 = 0.3` is true); see Known Limits for the rest.
A column of `UNION` or `VALUES` that mixes integers and fractions is such a float; `VALUES` refuses an integer that it cannot hold.

| Expression | `` `pg `` | `` `ch `` |
|:---|:---|:---|
| `+`, `-`, `*` and `sum` on integers | an error when the result does not fit its type | 64 bits wrap (an answer of -2^63 is an error); narrower integers are widened to 64 bits |
| `sum` of a `bigint` past 2^63 | an error (there is no wider type to hold it) | wraps |
| `sum(k) * 4` past 2^63, or a `sum` of such sums | **wraps without an error**: write `CAST(sum(k) AS bigint) * 4` for an error, or cast to `double precision` | wraps |
| `1.0 / 0` | `0w` | `0w` |
| `7 / 2` | `3`; an integer divided by 0 is an error | `3.5`; `intDiv(7, 2)` is `3` |
| `sum(bigint) / count(*)`, `avg(int) / 2`, `5 / 2.0` | not cut, as for `numeric` | not cut |
| `date - date` | a number of days | a number of days |
| `date + interval`, `date - interval` | a timestamp | a date for a literal of whole days or months, otherwise a timestamp |
| `round(2.5)` | `3` for a literal and other numerics, `2` for `double precision` | `2` |
| `CAST(2.5 AS int)` | rounds like `round` | cuts to `2` |
| `x % y`, `mod(x, y)` | exact for integers; of numerics from their first 15 digits, so `mod(1e38, 0.1)` is not `0` | exact for integers; a float otherwise |
| `ln(0)`, `log(-1)` | an error | `-0w`; `nan`, which is null in L, as `sqrt(-1)` |

In the `` `pg `` dialect every integer `+`, `-` and `*` is checked, so an expression such as `sum(k * 2)` is computed by the SQL engine
and not by L; a plain `sum(k)` still is computed by L.

Every column of L can hold nulls, so an aggregate without rows (`sum`, `sumIf`, `max`) is null in both dialects, as for a `Nullable` column of ClickHouse. A boolean cannot: a condition that is null shows as false.

`round(x, n)` also takes a `double precision` x. A view keeps the rules of the dialect it was created in.
In the `` `ch `` dialect:

- **A name of the select list stands for its expression** in `WHERE`, `GROUP BY`, `HAVING` and the other items, also where a column has that name:
  `SELECT toStartOfHour(ts) AS ts, count() FROM t GROUP BY ts` groups by the hour. Write `t.ts` for the column. In `` `pg `` the column goes first.
- **`LIMIT` and `LIMIT BY` behind a `UNION` belong to its last `SELECT`.** For the whole answer write `SELECT * FROM (.. UNION ALL ..) LIMIT 10`. `ORDER BY` without a limit orders the whole answer.
- **Nulls**: `x IN (..)` and `x NOT IN (..)` are null for a null `x`, and a null in the set is ignored. `any`, `anyLast`, `first_value`, `last_value`, `argMax`, `argMin` and `groupArray` leave nulls out. `ORDER BY` puts them last in both directions.
- **Functions** are those whose meaning is known to be ClickHouse's; any other name is an error, also where `` `pg `` has a function of that name.
- `toDateTime` cuts to whole seconds. `toDate` of a number from 65536 on reads seconds, below it days.

- **Infinities**: arithmetic on infinite floats can give NaN (`0w - 0w`, `0 * 0w`), and L treats NaN as null. Where L computes an aggregate
  of such an expression, as in `sum(a - b)`, it skips that row, while PostgreSQL would answer NaN. `count(a - b)` may leave the row out as well.
  Which of the two computes it depends on the statement, so the answer can change with a `LIMIT` in a subquery or a join. Over a partitioned table a plain
  `sum(a)` or `avg(a)` leaves out a partition that holds both `0w` and `-0w`.
- **`sum` and `avg` of floats over a moving frame** (`ROWS BETWEEN 9 PRECEDING AND CURRENT ROW`) subtract the row that leaves. A value about 1e16 times larger
  than the others takes their digits with it, also for the rows after it.
- **Minus zero** equals 0 everywhere, as in PostgreSQL. Which of the two an answer shows can differ: `SELECT DISTINCT -x`, a `GROUP BY` of it, or
  a cast through `numeric`.
- **The last digit** of a `sum`, `avg`, `stddev` or `corr` of floats can differ from PostgreSQL's, because the rows are added in another order.
- **The smallest floats**: L reads a float closer to zero than about 1e-307 as zero, and so also a difference of two floats that is that small.
  A filter, a `GROUP BY` or a `count(DISTINCT x)` that L computes may therefore take two such values for equal.
- **`avg` of a `bigint`** adds floats, which hold about 15 digits. Where very large values cancel each other, the small rest can be lost:
  the average of 9007199254740993, -9007199254740992 and 1 is 0, though their `sum` is 2.

## Known Limits

What a query answers today where another answer might be expected, and what to write instead. In `` `pg ``:

| You write | What happens | Write instead |
|:---|:---|:---|
| `b <> 0 AND a / b > 1` | can raise "Divide by zero": the terms of an `AND` have no fixed order | `a / nullif(b, 0) > 1` |
| `0.1 * 3 = 0.3`, `floor(0.29 * 100)`, `0.3 / 0.1 = 3` | false, `28`, false: a decimal with an integer, a division and a `sum` of decimals are computed in binary | `round(0.1 * 3, 10) = 0.3`, `floor(round(0.29 * 100, 10))` |
| `extract(year FROM d) / 2` | `1010` for 2021: `extract` and `date_part` count as integers | `extract(year FROM d) / 2.0` |
| `factorial(5) / 7` | cut, for the same reason | `factorial(5) / 7.0` |
| `-a ^ 2` | `-(a ^ 2)` | `(-a) ^ 2` |
| `CAST(x AS varchar(3))`, `CAST(x AS char(3))` | the length is ignored | `left(x, 3)` |
| `CAST(ts AS timestamp(0))` | cuts, does not round | `date_trunc('second', ts + interval '500 milliseconds')` |
| `CAST(ts AS text)` | a `T` between date and time | `replace(CAST(ts AS text), 'T', ' ')` |
| `GROUP BY ROLLUP(a + 1)`, `CUBE`, `GROUPING SETS` | an error for an expression | name the expression in a subquery and group by the name |
| `SELECT b = 'yes'` for a boolean `b` | an error (it works in `WHERE`) | `b = true` |
| `SELECT a, a`, `SELECT 1, 1`, `SELECT count(*), count(*)`, `SELECT ts, ts::time`, `SELECT a AS c, k AS c` | an error, in an `INSERT` too | give each column its own alias; `VALUES (1, 1)` is fine |
| `a FULL JOIN b USING (k)`, `RIGHT JOIN .. USING`, `NATURAL FULL JOIN` | an error | `a FULL JOIN b ON a.k = b.k` with `coalesce(a.k, b.k)` |
| `EXCEPT ALL`, `INTERSECT ALL` | an error | `row_number()` over the columns on both sides, then `EXCEPT` |
| `IN` or `EXISTS` with a query inside an aggregate or a join condition; a correlated query that returns a value without an aggregate; `LEFT JOIN LATERAL .. LIMIT 1` | an error | a join, or `row_number()` in a subquery |
| `interval '1 day' * 3`, `age(..)`, `md5(..)`, `mode()`, `percentile_disc(..)` | an error | `interval '3 days'` |
| `extract(week FROM a - b)` | an error; `day`, `hour`, `minute`, `second`, `milliseconds` and `epoch` work | `extract(day FROM a - b) / 7` |
| `SELECT .. FROM t JOIN u USING (k) WHERE k > 1` | an error: `k` is ambiguous there | `WHERE t.k > 1` |
| `date_part('decade', d)`, `date_trunc('decade', ts)`, `to_char(1.5, '9.9')` | an error | |
| `(a, b) NOT IN (SELECT x, y ..)` | an error | `NOT EXISTS (SELECT 1 .. WHERE x = a AND y = b)` |
| `CAST(c AS text[])` where `c` is an array of floats, also one that a cast made (`ARRAY[1, 2]::double precision[]::text[]`); `ARRAY[1, 2]::int[][]` | an error | cast the values where the array is made: `ARRAY[1::text, 2::text]`, `ARRAY[1, 2]::int[]` |
| `coalesce(d, '2026-01-02')` where `d` is a date or a timestamp | an error | `coalesce(d, DATE '2026-01-02')`, `coalesce(ts, TIMESTAMP '2026-01-02')` |
| `ARRAY[ARRAY[1.5, 2.5], ARRAY[3, 4]]::int[]` | an error | `ARRAY[ARRAY[1.5, 2.5]::int[], ARRAY[3, 4]::int[]]` |
| `array_to_string(ARRAY[2.5]::numeric[], ',')` | `2.5000000000` | `ARRAY[2.5]::double precision[]` |
| `round` or a cast to an integer of a `numeric` with more than about 14 digits | near a half it rounds up: `CAST(0.49999999999999994 AS int)` is 1 | `CAST(0.49999999999999994::double precision AS int)` |
| `extract(epoch FROM interval '14 months')` | a month counts 30 days, also twelve of them | give the interval in days |
| `CAST(2.50 + 4 AS text)`, `(1e3 / 4)::text` | `6.5`, `250`: a `numeric` does not remember its zeros | `CAST((2.50 + 4)::numeric(10, 2) AS text)` |
| `corr(x, y)` where all `x` are equal | null; PostgreSQL can answer a number made of rounding | |
| `to_char(ts, 'YYYY-MM-DD')` | an error: the pattern is one of `strftime` | `to_char(ts, '%Y-%m-%d')` |
| `SELECT generate_series(1, 3)` | one row that holds a list | `SELECT * FROM generate_series(1, 3)` |
| `s \|\| 'x'` in the second part of `WITH RECURSIVE`, where the first gives a symbol column `s` | an error | `s \|\| ''` in the first part |
| `SELECT a INTO t9 FROM t`, `FETCH FIRST 2 ROWS ONLY` | an error | `CREATE TABLE t9 AS SELECT a FROM t`, `LIMIT 2` |
| `TABLESAMPLE`, in ClickHouse `SAMPLE` | an error | `WHERE random() < 0.1`, or `ORDER BY random() LIMIT 100` |

In `` `ch ``:

| You write | What happens | Write instead |
|:---|:---|:---|
| `argMax(a, s)`, `argMin(a, s)` for a text `s` | an error | order by a number, a date or a time |
| `SELECT DISTINCT s .. LIMIT 1 BY a`, or `ORDER BY a`, where `a` is not selected | an error | select the column too |
| `LIMIT 1 BY s LIMIT 2` | an error | `SELECT * FROM (.. LIMIT 1 BY s) AS q ORDER BY s LIMIT 2` |
| `LIMIT 1 OFFSET 1 BY s` | an error | `row_number() OVER (PARTITION BY s ORDER BY a) AS r` in a subquery, and `WHERE r = 2` around it |
| `substring('日本', 1, 1)`, `reverse`, `upper('é')` | work on letters, not on bytes | |
| `t ASOF JOIN q ON ..`, `(SELECT max(q.ts) FROM q WHERE q.sym = t.sym AND q.ts <= t.ts)`, in `` `pg `` too | an error | L's own ``aj[`sym`ts; t; q]`` |
| `toStartOfInterval(ts, INTERVAL 5 MONTH)` | an error; any number of seconds, minutes, hours or days, and one week, month, quarter or year work | |
| `quantiles`, `topK`, `arrayMap`, `md5`, `arraySort` and others | an error that names the function | |
| `WITH 50 AS lim SELECT ..`, `numbers(5)`, `ts + 60` | an error | the value itself, `generate_series(0, 4)`, `ts + INTERVAL 60 SECOND` |
| a `LEFT JOIN` row without a partner, `sum` over no rows | null, not 0 (`join_use_nulls` is on) | `ifnull(x, 0)` |
| `toString(ts)` | a `T` between date and time | `replace(toString(ts), 'T', ' ')` |
| `EXCEPT`, `INTERSECT` | an error without `DISTINCT` | `EXCEPT DISTINCT` |
| `sum(x) FILTER (WHERE c)` | an error | `sumIf(x, c)` |
| `sum(x > 5)`, `true + 1`, `NOT 1`, `NULL AND 0`, `(x > 5) > 3` | an error: a condition is not a number | `countIf(x > 5)`, `if(x > 5, 1, 0)` |
| `count(DISTINCT a, b)`, `uniq(a, b)` | an error | `SELECT count(*) FROM (SELECT DISTINCT a, b FROM t) AS q` |
| `SEMI JOIN`, `ANY JOIN`, `JOIN u USING k` | an error | `LEFT SEMI JOIN`, a `LIMIT 1 BY k` subquery, `USING (k)` |
| `GROUP BY a WITH ROLLUP`, `WITH TOTALS` | an error | `GROUP BY ROLLUP (a)` |
| `floor(x, 1)` | an error | `floor(x * 10) / 10` |
| `length(groupArray(x))` over no rows | null, not 0 | `ifnull(length(groupArray(x)), 0)` |
| `SELECT a AS b, b AS a` where a clause uses the names | an error: they stand for each other | `t.a`, or other names |
| `tanh(x)`, `toFloat32(x)` | the last digits differ: `tanh` is more exact here, and a `Float32` is shown with all its digits | |
| `formatDateTime`, `toStartOfWeek`, `addDays`, `toDateTime(x, 'UTC')`, `dateDiff('month', ..)` | an error | `to_char`, `date_trunc`, `+ interval` |
| `DateTime64(3, 'Asia/Tokyo')` and other zones | an error; `'UTC'`, `'Etc/UTC'` and `'GMT'` are taken | for the local time of a column `t`: `(t AT TIME ZONE 'UTC') AT TIME ZONE 'Asia/Tokyo'` |
| `DateTime('UTC')` | an error, with any zone | `DateTime` |
| `dateDiff('day', a, b)` of times with a zone, `t AT TIME ZONE 'Asia/Tokyo'` | days begin at midnight UTC | the local time of both, as above |
| an integer where a time is expected | no error: nanoseconds since 1970 in `dateDiff`, `toUnixTimestamp`, `toStartOfInterval` and `toStartOfSecond` to `toStartOfDay`; days in `toStartOfMonth`, `toStartOfQuarter`, `toStartOfYear`, `toYYYYMM`, `toYYYYMMDD` | `toDateTime(k)`, `toDate(k)` |
| `dateDiff('ns', a, b)` over more than 292 years | an error: the count is past 2^63 - 1 | a longer unit |
| `toUInt64(x)` past 2^63 - 1, `-toUInt64(x)` | an error: L has no wider integer than a long | `toFloat64(x)`, `-toInt64(x)` |
| a literal past 2^63 - 1 in arithmetic, `9223372036854775808 + 1`, in `` `pg `` too | a float: about 15 digits stay | keep integers within 64 bits |
| `TRY_CAST(x AS bigint unsigned)` past 2^63 - 1, in `` `pg `` too | an error, not null | `TRY_CAST(x AS bigint)` |
| `nan` | sorts first, not last, in `ORDER BY`; an answer shows it as null, so `GROUP BY` and `DISTINCT` can show a null twice | `if(isNaN(x), NULL, x)` |
| `quantileTDigest`, `quantileDeterministic` | the exact quantile, as `quantile` | |

## What Makes a Query Fast

- **Only the columns that a statement uses are read**, and a compressed column
  is not unpacked before it is needed.
- **L computes filters and groups where it can**: a `WHERE` that compares
  columns with constants, and a `GROUP BY` of one table with plain aggregates,
  `FILTER` and the `-If` forms among them. They run on L's compressed columns
  and skip partitions as in L itself. `pushed` in `.sql.explain` shows what L
  computes; the engine does the rest. The answer is the same in both: `=`,
  `<>` and `IN` on floats stay with the engine, which compares them exactly.
- **Numbers, timespans and guids are lent to the engine without a copy** when
  they aren't compressed. Only the map of their nulls is made.
- **Dates, times and compressed columns are copied** in one pass, on all of
  L's threads.
- **Symbols** go to the engine as a list of the different symbols and a number
  for each row. The empty symbol is `NULL` there and comes back as the empty
  symbol.
- **Nothing is kept** between two statements: no plan and no answer.
- **The first rows of each group**, such as `row_number() OVER (...) AS r` with
  `WHERE r <= 5` around it, need a sort of the whole table. The time follows
  the size of the table, not the number of rows kept.
- **A sum of a compressed column** is computed by L without unpacking it, but
  only for the plain column: `sum(sz * 2)` unpacks it and is many times slower
  than the same sum in L's own language.
- **A small query costs 0.15 to 0.5 ms** to read, plan and answer in a loop of
  the same statement, and about 1.3 ms after other work, however small the
  table. Where that matters, use L's own language.
- **Joins** put the smaller side into memory for lookup. The sides are compared
  by their row counts alone: a table counts all of its rows, and a filtered one
  is taken to keep a fifth of them.

## Reference: every function

SQL knows no difference between `toYear` and `toyear`. `In` says in which
dialect a function works. An argument in square brackets may be left out.

An answer behind the arrow is written as L's `-3!` writes it: `2f` is a float,
`5i` an int, `5h` a short, `0N` a null, `0b` false, `"ab"` a text and `1 2 3` an
array. A query with several rows shows its first column. An answer that begins
with `'` is an error, and `..` at its end stands for more text. An example
without `SELECT` stands for `SELECT example AS x`.

**Nulls**: a null argument makes the answer null, unless the entry says something
else about nulls. A text that chooses something, such as the unit of
`date_part`, must be written out: a null there is an error. A null condition
shows as `0b`, because L has no null boolean.

The functions come from two places. The plugin registers those with
ClickHouse's names and changes the rounding, the overflow and the text of
numbers, as [Numbers](#numbers-division-and-overflow) says. All others are the
engine's own. `SHOW FUNCTIONS` lists both. A name that isn't in the tables below
is an error in either dialect.

The examples read this table:

```q tables
t:([]g:`a`a`b`b;k:1 2 3 0N;x:1.5 2.5 4 0n;y:2 4 1 5f;b:1101b;
  s:("ab";"cd";"ef";"");d:2026.01.05 2026.01.31 2026.02.01 0Nd)
```

### Maths

A `real` stays a `real` where the table says float; every other number becomes a `double precision`.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `abs(x)` | type of x | The value without its sign. The lowest integer of a type is an error | both | `abs(-3)` → `3` |
| `ceil(x)` | float | The nearest whole number that isn't below x | both | `ceil(1.2)` → `2f` |
| `floor(x)` | float | The nearest whole number that isn't above x | both | `floor(-1.2)` → `-2f` |
| `round(x[, n])` | float | Rounds to n digits after the point, 0 without n; a negative n rounds before the point. See [Numbers](#numbers-division-and-overflow) for halves | both | `round(3.14159, 2)` → `3.14`<br>`pg`: `round(1250.0, -2)` → `1300f`<br>`ch`: `round(1250.0, -2)` → `1200f` |
| `trunc(x[, n])` | float | Cuts after n digits | both | `trunc(-1.79, 1)` → `-1.7` |
| `sign(x)`, also `signum` | float | -1, 0 or 1 | both | `sign(-7)` → `-1f` |
| `sqrt(x)` | float | Square root. A negative x is null | both | `sqrt(9)` → `3f` |
| `cbrt(x)` | float | Cube root | both | `cbrt(27)` → `3f` |
| `exp(x)` | float | e to the power x | both | `exp(0)` → `1f` |
| `ln(x)` | float | Natural logarithm. In `pg` an x of 0 or less is an error, for every logarithm; in `ch` 0 gives `-0w` and less gives null | both | `ln(1)` → `0f` |
| `log(x)` | float | Logarithm to base 10; `log(b, x)` takes the base first. In `ch` it is the natural logarithm, see below | `pg` | `log(100)` → `2f`<br>`log(2, 8)` → `3f`<br>`log(0)` → `'sql[exec]: Execution error: cannot take logarithm of zero` |
| `log10(x)` | float | Logarithm to base 10 | both | `log10(1000)` → `3f` |
| `log2(x)` | float | Logarithm to base 2 | both | `log2(8)` → `3f` |
| `power(x, y)`, also `pow` | float | x to the power y | both | `power(2, 10)` → `1024f` |
| `factorial(n)` | bigint | Factorial. An error for a negative n and from 21 on | both | `factorial(5)` → `120`<br>`factorial(21)` → `'sql[exec]: Execution error: Overflow happened on FACTORIAL(21)` |
| `gcd(a, b)` | bigint | Greatest common divisor | both | `gcd(12, 18)` → `6` |
| `lcm(a, b)` | bigint | Least common multiple | both | `lcm(4, 6)` → `12` |
| `mod(a, b)` | as `a % b` | The rest of a division, with the sign of a. A b of 0 is an error | both | `mod(-7, 3)` → `-1`<br>`mod(7, 0)` → `'sql[exec]: Arrow error: Divide by zero error` |
| `pi()` | double | The number pi | both | `round(pi(), 4)` → `3.1416` |
| `random()` | double | A random number from 0 up to 1, a new one for each row | both | `random() < 1` → `1b` |
| `rand()` | double | The same as `random` | `pg` | `rand() < 1` → `1b` |
| `degrees(x)` | float | Radians to degrees | both | `degrees(pi())` → `180f` |
| `radians(x)` | float | Degrees to radians | both | `radians(180) = pi()` → `1b` |
| `sin(x)` | float | Sine | both | `sin(0)` → `0f` |
| `cos(x)` | float | Cosine | both | `cos(0)` → `1f` |
| `tan(x)` | float | Tangent | both | `tan(0)` → `0f` |
| `cot(x)` | float | Cotangent | `pg` | `round(cot(1), 4)` → `0.6421` |
| `asin(x)` | float | Arc sine; null outside -1 to 1 | both | `round(asin(1), 4)` → `1.5708` |
| `acos(x)` | float | Arc cosine; null outside -1 to 1 | both | `acos(1)` → `0f` |
| `atan(x)` | float | Arc tangent | both | `round(atan(1), 4)` → `0.7854` |
| `atan2(y, x)` | float | Arc tangent of y / x in the right quadrant | both | `round(atan2(1, -1), 4)` → `2.3562` |
| `sinh(x)` | float | Hyperbolic sine | both | `sinh(0)` → `0f` |
| `cosh(x)` | float | Hyperbolic cosine | both | `cosh(0)` → `1f` |
| `tanh(x)` | float | Hyperbolic tangent | both | `tanh(0)` → `0f` |
| `asinh(x)` | float | Inverse hyperbolic sine | both | `asinh(0)` → `0f` |
| `acosh(x)` | float | Inverse hyperbolic cosine; null below 1 | both | `acosh(1)` → `0f` |
| `atanh(x)` | float | Inverse hyperbolic tangent; null outside -1 to 1 | both | `atanh(0)` → `0f` |
| `isnan(x)` | boolean | Is the number a NaN? L's float null reaches SQL as `NULL`, not as a NaN | both | `isnan('NaN'::double precision)` → `1b` |
| `iszero(x)` | boolean | Is the number 0? | `pg` | `iszero(0.0)` → `1b` |
| `nanvl(x, y)` | float | x, or y where x is a NaN | `pg` | `nanvl('NaN'::double precision, 2.0)` → `2f` |
| `to_hex(n)` | text | An integer in hexadecimal digits | `pg` | `to_hex(255)` → `"ff"` |

### Conditions and nulls

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `coalesce(x, ...)` | type of x | The first argument that isn't null | both | `coalesce(NULL, 5, 6)` → `5` |
| `nullif(x, y)` | type of x | Null where x equals y, otherwise x. A null y gives x | both | `nullif(5, 0)` → `5`<br>`nullif(0, 0)` → `0N` |
| `nvl(x, y)`, also `ifnull` | type of x | x, or y where x is null | `pg` | `nvl(NULL, 7)` → `7` |
| `nvl2(x, y, z)` | type of y | y where x isn't null, z where it is | `pg` | `nvl2(1, 'yes', 'no')` → `"yes"` |
| `greatest(x, ...)` | type of x | The largest argument. Nulls are left out | both | `greatest(3, 9, 4)` → `9` |
| `least(x, ...)` | type of x | The smallest argument. Nulls are left out | both | `least(3, NULL, 4)` → `3` |

### Text

Positions count letters from 1. A symbol column is text as well.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `ascii(s)` | integer | The number of the first letter | both | `ascii('A')` → `65i` |
| `chr(n)` | text | The letter with that number. A number that no letter has is an error | `pg` | `chr(65)` → `,"A"` |
| `bit_length(s)` | integer | Length in bits | `pg` | `bit_length('abc')` → `24i` |
| `octet_length(s)` | integer | Length in bytes | both | `octet_length('é')` → `2i` |
| `character_length(s)`, also `char_length` | integer | Length in letters | both | `character_length('é')` → `1i` |
| `length(s)` | integer | Length in letters | `pg` | `length('é')` → `1i` |
| `lower(s)` | text | In small letters | both | `lower('AbC')` → `"abc"` |
| `upper(s)` | text | In capitals | both | `upper('AbC')` → `"ABC"` |
| `initcap(s)` | text | Each word with a capital first | both | `initcap('new york')` → `"New York"` |
| `concat(s, ...)` | text | The arguments one behind the other, numbers too. A null counts as empty in `pg` and makes the answer null in `ch` | both | `pg`: `concat('a', NULL, 1)` → `"a1"`<br>`ch`: `concat('a', NULL, 1)` → `""` |
| `concat_ws(sep, s, ...)` | text | The same with sep between them. Nulls after sep are left out in `pg` and make the answer null in `ch` | both | `pg`: `concat_ws('-', 'a', NULL, 'b')` → `"a-b"`<br>`ch`: `concat_ws('-', 'a', NULL, 'b')` → `""` |
| `contains(s, part)` | boolean | Is part in s? | `pg` | `contains('abc', 'bc')` → `1b` |
| `starts_with(s, part)` | boolean | Does s begin with part? | `pg` | `starts_with('abc', 'ab')` → `1b` |
| `ends_with(s, part)` | boolean | Does s end with part? | `pg` | `ends_with('abc', 'bc')` → `1b` |
| `strpos(s, part)` | integer | Where part begins in s, 0 if nowhere | `pg` | `strpos('abcabc', 'ca')` → `3i` |
| `instr(s, part)` | integer | The same as `strpos` | both | `instr('abc', 'z')` → `0i` |
| `position(part IN s)` | integer | The same, in the words of the SQL standard | both | `position('b' IN 'abc')` → `2i` |
| `find_in_set(s, list)` | integer | The place of s in a text of values with commas between them, 0 if none | `pg` | `find_in_set('b', 'a,b,c')` → `2i` |
| `left(s, n)` | text | The first n letters; a negative n drops the last ones | both | `left('abcde', 2)` → `"ab"`<br>`left('abcde', -2)` → `"abc"` |
| `right(s, n)` | text | The last n letters; a negative n drops the first ones | both | `right('abcde', 2)` → `"de"` |
| `substr(s, from[, n])`, also `substring` | text | n letters from a position on, or all of them. A negative n is an error in `pg`; `ch` has [rules of its own](#functions-that-plans-show) | both | `substr('abcde', 2, 3)` → `"bcd"` |
| `split_part(s, sep, n)` | text | The n-th piece between separators, from the end for a negative n; empty if there is none. 0 is an error | `pg` | `split_part('a,b,c', ',', 2)` → `,"b"` |
| `substring_index(s, sep, n)` | text | All before the n-th separator; a negative n counts from the end | both | `substring_index('a.b.c', '.', 2)` → `"a.b"` |
| `substr_index(s, sep, n)` | text | The same as `substring_index` | `pg` | `substr_index('a.b.c', '.', -1)` → `,"c"` |
| `btrim(s[, set])` | text | Without the letters of set, or blanks, at both ends | `pg` | `btrim('xxabxx', 'x')` → `"ab"` |
| `trim(s[, set])` | text | The same as `btrim` | both | `trim('  ab ')` → `"ab"` |
| `ltrim(s[, set])` | text | At the start only | both | `ltrim('xxab', 'x')` → `"ab"` |
| `rtrim(s[, set])` | text | At the end only | both | `rtrim('ab  ')` → `"ab"` |
| `lpad(s, n[, fill])` | text | Filled at the start to n letters, or cut to n | both | `lpad('7', 3, '0')` → `"007"` |
| `rpad(s, n[, fill])` | text | Filled at the end to n letters, or cut to n | both | `rpad('ab', 4, '.')` → `"ab.."` |
| `repeat(s, n)` | text | s n times | both | `repeat('ab', 3)` → `"ababab"` |
| `replace(s, old, new)` | text | Every old replaced by new | both | `replace('banana', 'an', 'o')` → `"booa"` |
| `translate(s, from, to)` | text | Letter for letter; one without a partner is dropped | both | `translate('banana', 'an', 'o')` → `"booo"` |
| `overlay(s PLACING new FROM p [FOR n])` | text | n letters from p on replaced by new | both | `overlay('abcdef' PLACING 'XY' FROM 2 FOR 3)` → `"aXYef"` |
| `reverse(s)` | text | From the last letter to the first | both | `reverse('abc')` → `"cba"` |
| `levenshtein(a, b)` | integer | How many letters to change, add or drop to make b of a | `pg` | `levenshtein('kitten', 'sitting')` → `3i` |
| `string_to_array(s, sep[, nul])`, also `string_to_list` | text[] | The pieces between separators; a piece equal to nul is null | `pg` | `string_to_array('a,b', ',')` → `(,"a";,"b")` |
| `encode(bytes, form)` | text | Bytes as text. form is `'hex'`, `'base64'` or `'base64pad'` | `pg` | `encode('ab'::bytea, 'hex')` → `"6162"` |
| `decode(s, form)` | bytea | The bytes of such a text | `pg` | `decode('6162', 'hex')` → `0x6162` |
| `uuid()` | text | A new random id | `pg` | `length(uuid())` → `36i` |

### Regular expressions

Patterns are those of the Rust `regex` crate: no look-around and no back-references. `flags` is a text of letters, among them `i` for either case and `g` for all matches in `regexp_replace`. A point also matches a line break, as in both servers. In the new text of a replacement `\1` to `\9` are the groups, `\\` is a backslash and `$` is a dollar sign; the whole match is `\&` in `pg` and `\0` in `ch`. A pattern that can't be read is an error.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `regexp_like(s, re[, flags])` | boolean | Does the pattern match somewhere? Flags that are null count as none | `pg` | `regexp_like('Abc', '^a', 'i')` → `1b`<br>`regexp_like('a', '(')` → `'sql[plan]: Optimizer rule 'simplify_expressions' failed caused by Error during ..` |
| `regexp_match(s, re[, flags])` | text[] | The groups of the first match, or the match itself without groups; null without a match | `pg` | `regexp_match('ab12', '([a-z]+)([0-9]+)')` → `("ab";"12")` |
| `regexp_replace(s, re, new[, flags])` | text | The first match replaced, or all with `g`; `\1` in new is the first group | `pg` | `regexp_replace('a1b2', '[0-9]', '#')` → `"a#b2"`<br>`regexp_replace('a1b2', '[0-9]', '#', 'g')` → `"a#b#"` |
| `regexp_count(s, re[, from[, flags]])` | bigint | How many matches | `pg` | `regexp_count('a1b22', '[0-9]')` → `3` |
| `regexp_instr(s, re[, from[, nth[, flags[, group]]]])` | bigint | Where the nth match begins, 0 if nowhere | `pg` | `regexp_instr('ab12', '[0-9]')` → `3` |

### Dates and times

A `timestamp` has no zone; `now` and its relatives are UTC. Parts and units are texts such as `'year'`, `'month'`, `'day'`, `'hour'`.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `now()` | timestamp | The moment the statement began | `pg` | `now() > TIMESTAMP '2026-01-01'` → `1b` |
| `current_timestamp` | timestamp | The same, without brackets | both | `current_timestamp > TIMESTAMP '2026-01-01'` → `1b` |
| `current_date`, also `today()` | date | The day the statement began | both | `current_date > DATE '2026-01-01'` → `1b` |
| `current_time` | time | The time of day the statement began | `pg` | `current_time >= TIME '00:00'` → `1b` |
| `date_part(part, x)`, in `pg` also `datepart` | integer, `epoch` double | One part of a date, time, timestamp or interval: also `quarter`, `week`, `doy`, `dow` (Sunday is 0), `epoch`. `extract(part FROM x)` is the same. Another part is an error | both | `date_part('month', DATE '2026-05-07')` → `5i` |
| `date_trunc(unit, x)`, also `datetrunc` | timestamp | Cut to the start of a unit: `microsecond` to `year`, `week` begins on Monday. A null x gives a null | both | `date_trunc('month', TIMESTAMP '2026-05-07 10:00:00')` → `2026.05.01D00:00:00.000000000` |
| `date_bin(step, x[, origin])` | timestamp | The start of the interval of that length that x lies in, counted from origin or 1970 | both | `pg`: `date_bin(INTERVAL '15 minutes', TIMESTAMP '2026-01-05 09:40:00')` → `2026.01.05D09:30:00.000000000`<br>`ch`: `date_bin(INTERVAL 15 MINUTE, TIMESTAMP '2026-01-05 09:40:00')` → `2026.01.05D09:30:00.000000000` |
| `make_date(y, m, d)` | date | A date from its parts. No such day: an error | `pg` | `make_date(2026, 1, 5)` → `2026.01.05`<br>`make_date(2026, 2, 30)` → `'sql[exec]: Execution error: Unable to parse date from 2026, 2, 30` |
| `make_time(h, m, s)` | time | A time from its parts | `pg` | `make_time(9, 30, 0)` → `09:30:00.000` |
| `to_char(x, format)` | text | Text of a date or time in `strftime`'s codes; one of PostgreSQL's patterns is an error | both | `to_char(DATE '2026-01-05', '%d.%m.%Y')` → `"05.01.2026"`<br>`pg`: `to_char(DATE '2026-01-05', 'YYYY')` → `'sql[plan]: Error during planning: to_char takes a strftime pattern, such as '%Y-%m-%d ..`<br>`ch`: `to_char(DATE '2026-01-05', 'YYYY')` → `"YYYY"` |
| `date_format(x, format)` | text | The same as `to_char` | `pg` | `date_format(DATE '2026-01-05', '%Y/%m')` → `"2026/01"` |
| `to_date(s[, format, ...])` | date | A date from text, in ISO form or in the first format that fits, or from a number of days since 1970 | `pg` | `to_date('05.01.2026', '%d.%m.%Y')` → `2026.01.05`<br>`to_date('x')` → `'sql[exec]: Arrow error: Parser error: Unable to cast to Date32 for converting from i64 ..` |
| `to_time(s[, format, ...])` | time | A time from text | `pg` | `to_time('09:30:15')` → `0D09:30:15.000000000` |
| `to_timestamp(x[, format, ...])` | timestamp | From text, or from seconds since 1970 | `pg` | `to_timestamp(60)` → `1970.01.01D00:01:00.000000000` |
| `to_timestamp_seconds(x[, format, ...])` | timestamp | The same, cut to seconds | `pg` | `to_timestamp_seconds(60)` → `1970.01.01D00:01:00.000000000` |
| `to_timestamp_millis(x[, format, ...])` | timestamp | A number counts milliseconds | `pg` | `to_timestamp_millis(1500)` → `1970.01.01D00:00:01.500000000` |
| `to_timestamp_micros(x[, format, ...])` | timestamp | A number counts microseconds | `pg` | `to_timestamp_micros(1500)` → `1970.01.01D00:00:00.001500000` |
| `to_timestamp_nanos(x[, format, ...])` | timestamp | A number counts nanoseconds | `pg` | `to_timestamp_nanos(1500)` → `1970.01.01D00:00:00.000001500` |
| `from_unixtime(n[, zone])` | timestamp | From seconds since 1970 | `pg` | `from_unixtime(86400)` → `1970.01.02D00:00:00.000000000` |
| `to_unixtime(x[, format, ...])` | bigint | Seconds since 1970 of text, a date or a timestamp | `pg` | `to_unixtime(DATE '1970-01-02')` → `86400` |
| `to_local_time(x)` | timestamp | A timestamp with a zone as the local time there | `pg` | `to_local_time(TIMESTAMP '2026-01-05 10:00:00' AT TIME ZONE 'Asia/Tokyo')` → `2026.01.05D10:00:00.000000000` |
| `timezone(zone, x)` | timestamp | `x AT TIME ZONE zone` as a function | `pg` | `timezone('UTC', TIMESTAMP '2026-01-05 10:00:00')` → `2026.01.05D10:00:00.000000000` |

### Arrays

`ARRAY[1, 2]` makes one, `a[1]` reads the first item, `a[1:2]` a part. Most functions named `array_...` have a second name `list_...`. Null items are kept unless the text says otherwise.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `make_array(x, ...)`, also `make_list` | array | An array of the arguments, which take one type and may be null | `pg` | `make_array(1, 2, 3)` → `1 2 3` |
| `array_length(a[, dim])`, in `pg` also `list_length` | bigint | How many items, or those of a deeper level | both | `array_length(ARRAY[5, 6, 7])` → `3` |
| `cardinality(a)` | bigint | How many items in all levels together | both | `cardinality(ARRAY[5, 6, 7])` → `3` |
| `array_dims(a)`, also `list_dims` | bigint[] | The length of each level | `pg` | `array_dims(ARRAY[ARRAY[1, 2], ARRAY[3, 4]])` → `2 2` |
| `array_ndims(a)`, also `list_ndims` | bigint | How many levels | `pg` | `array_ndims(ARRAY[ARRAY[1, 2], ARRAY[3, 4]])` → `2` |
| `array_empty(a)`, also `list_empty` | boolean | Is it without items? | `pg` | `array_empty(ARRAY[1])` → `0b` |
| `array_element(a, n)`, also `array_extract`, `list_element`, `list_extract` | type of an item | The n-th item, from the end for a negative n; null if there is none | `pg` | `array_element(ARRAY[5, 6, 7], -1)` → `7` |
| `array_slice(a, from, to[, step])`, also `list_slice` | array | Items from one place to another, both included | `pg` | `array_slice(ARRAY[5, 6, 7, 8], 2, 3)` → `6 7` |
| `array_any_value(a)`, also `list_any_value` | type of an item | The first item that isn't null | `pg` | `array_any_value(ARRAY[NULL, 6, 7])` → `6` |
| `array_append(a, x)`, also `list_append`, `array_push_back`, `list_push_back` | array | x behind the last item. A null array counts as empty, and x may be null | `pg` | `array_append(ARRAY[1, 2], 3)` → `1 2 3` |
| `array_prepend(x, a)`, also `list_prepend`, `array_push_front`, `list_push_front` | array | x before the first item, with nulls as in `array_append` | `pg` | `array_prepend(0, ARRAY[1, 2])` → `0 1 2` |
| `array_concat(a, b, ...)`, also `array_cat`, `list_concat`, `list_cat` | array | One array behind the other; null arrays are left out | `pg` | `array_concat(ARRAY[1], ARRAY[2, 3])` → `1 2 3` |
| `array_pop_back(a)`, also `list_pop_back` | array | Without the last item | `pg` | `array_pop_back(ARRAY[1, 2, 3])` → `1 2` |
| `array_pop_front(a)`, also `list_pop_front` | array | Without the first item | `pg` | `array_pop_front(ARRAY[1, 2, 3])` → `2 3` |
| `array_has(a, x)`, also `array_contains`, `list_has`, `list_contains` | boolean | Is x an item? | `pg` | `array_has(ARRAY[1, 2], 2)` → `1b` |
| `array_has_all(a, b)`, also `list_has_all` | boolean | Is every item of b in a? | `pg` | `array_has_all(ARRAY[1, 2, 3], ARRAY[1, 3])` → `1b` |
| `array_has_any(a, b)`, also `list_has_any`, `arrays_overlap` | boolean | Have they an item in common? | `pg` | `array_has_any(ARRAY[1, 2], ARRAY[2, 9])` → `1b` |
| `array_position(a, x[, from])`, also `list_position`, `array_indexof`, `list_indexof` | bigint | Where x stands first; null if nowhere. A null x finds a null item | `pg` | `array_position(ARRAY[5, 6, 5], 6)` → `2` |
| `array_positions(a, x)`, also `list_positions` | bigint[] | Every place where x stands. A null x finds the null items | `pg` | `array_positions(ARRAY[5, 6, 5], 5)` → `1 3` |
| `array_distinct(a)`, also `list_distinct` | array | Each item once | `pg` | `array_distinct(ARRAY[2, 1, 2])` → `2 1` |
| `array_union(a, b)`, also `list_union` | array | The items of both, each once | `pg` | `array_union(ARRAY[1, 2], ARRAY[2, 3])` → `1 2 3` |
| `array_intersect(a, b)`, also `list_intersect` | array | The items that both have | `pg` | `array_intersect(ARRAY[1, 2], ARRAY[2, 3])` → `,2` |
| `array_except(a, b)`, also `list_except` | array | The items of a that b hasn't | `pg` | `array_except(ARRAY[1, 2], ARRAY[2, 3])` → `,1` |
| `array_compact(a)`, also `list_compact` | array | Without its null items | `pg` | `array_compact(ARRAY[1, NULL, 3])` → `1 3` |
| `array_remove(a, x)`, also `list_remove` | array | Without the first item equal to x | `pg` | `array_remove(ARRAY[1, 2, 1], 1)` → `2 1` |
| `array_remove_n(a, x, n)`, also `list_remove_n` | array | Without the first n of them | `pg` | `array_remove_n(ARRAY[1, 1, 1], 1, 2)` → `,1` |
| `array_remove_all(a, x)`, also `list_remove_all` | array | Without all of them | `pg` | `array_remove_all(ARRAY[1, 2, 1], 1)` → `,2` |
| `array_replace(a, old, new)`, also `list_replace` | array | The first old replaced. A null old finds a null item, and new may be null | `pg` | `array_replace(ARRAY[1, 2, 1], 1, 9)` → `9 2 1` |
| `array_replace_n(a, old, new, n)`, also `list_replace_n` | array | The first n of them, with nulls in the same way | `pg` | `array_replace_n(ARRAY[1, 1, 1], 1, 9, 2)` → `9 9 1` |
| `array_replace_all(a, old, new)`, also `list_replace_all` | array | All of them, with nulls in the same way | `pg` | `array_replace_all(ARRAY[1, 2, 1], 1, 9)` → `9 2 9` |
| `array_repeat(x, n)`, also `list_repeat` | array | x n times; x may be null | `pg` | `array_repeat(7, 3)` → `7 7 7` |
| `array_resize(a, n[, x])`, also `list_resize` | array | Cut to n items, or filled with x or nulls | `pg` | `array_resize(ARRAY[1, 2], 4, 0)` → `1 2 0 0` |
| `array_reverse(a)`, also `list_reverse` | array | From the last item to the first | `pg` | `array_reverse(ARRAY[1, 2, 3])` → `3 2 1` |
| `array_sort(a[, order[, nulls]])`, also `list_sort` | array | Sorted. order is `'ASC'` or `'DESC'`, nulls `'NULLS FIRST'` or `'NULLS LAST'` | `pg` | `array_sort(ARRAY[2, 3, 1], 'DESC')` → `3 2 1` |
| `array_max(a)`, also `list_max` | type of an item | The largest item; nulls are left out | `pg` | `array_max(ARRAY[2, 3, 1])` → `3` |
| `array_min(a)` | type of an item | The smallest item; nulls are left out | `pg` | `array_min(ARRAY[2, 3, 1])` → `1` |
| `array_sum(a)`, also `list_sum` | double | The sum of the items; nulls are left out | `pg` | `array_sum(ARRAY[2, 3, 1])` → `6f` |
| `array_avg(a)`, also `list_avg` | double | Their average; nulls are left out | `pg` | `array_avg(ARRAY[2, 3, 1])` → `2f` |
| `array_product(a)`, also `list_product` | double | Their product; nulls are left out | `pg` | `array_product(ARRAY[2, 3, 4])` → `24f` |
| `array_add(a, b)`, also `list_add` | array | Item for item, a + b. Another length is an error | `pg` | `array_add(ARRAY[1.5, 2.0], ARRAY[1.0, 1.0])` → `2.5 3` |
| `array_subtract(a, b)`, also `list_subtract` | array | Item for item, a - b | `pg` | `array_subtract(ARRAY[1.5, 2.0], ARRAY[1.0, 1.0])` → `0.5 1` |
| `array_scale(a, x)`, also `list_scale` | array | Each item times x | `pg` | `array_scale(ARRAY[1.5, 2.0], 2.0)` → `3 4f` |
| `array_normalize(a)`, also `list_normalize` | array | The array divided by its length as a vector. Null if an item is null or all are 0 | `pg` | `array_normalize(ARRAY[3.0, 4.0])` → `0.6 0.8` |
| `array_distance(a, b)`, also `list_distance` | double | The distance of two points | `pg` | `array_distance(ARRAY[0.0, 0.0], ARRAY[3.0, 4.0])` → `5f` |
| `inner_product(a, b)`, also `dot_product` | double | The sum of the products item for item. Null if an item is null | `pg` | `inner_product(ARRAY[1.0, 2.0], ARRAY[3.0, 4.0])` → `11f` |
| `cosine_distance(a, b)` | double | 1 less the cosine of the angle between them. Null if one has only zeros | `pg` | `cosine_distance(ARRAY[1.0, 0.0], ARRAY[0.0, 1.0])` → `1f` |
| `array_to_string(a, sep[, nul])`, in `pg` also `list_to_string`, `array_join`, `list_join` | text | The items as text with sep between them; nulls are left out, or written as nul | both | `array_to_string(ARRAY[1, NULL, 3], ',', '-')` → `"1,-,3"` |
| `flatten(a)` | array | An array of arrays as one array | `pg` | `flatten(ARRAY[ARRAY[1, 2], ARRAY[3]])` → `1 2 3` |
| `unnest(a)` | rows | One row for each item; also in `FROM` | both | `SELECT unnest(ARRAY[5, 6]) AS x` → `5 6` |
| `arrays_zip(a, b, ...)`, also `list_zip` | array of structs | The items at the same place together | `pg` | `array_length(arrays_zip(ARRAY[1, 2], ARRAY[3, 4]))` → `2` |
| `range(from, to[, step])` | array | Numbers, dates or timestamps up to, but not including, to. In `FROM` it gives rows | `pg` | `range(1, 4)` → `1 2 3` |
| `generate_series(from, to[, step])` | array | The same, to included. In `FROM` it gives rows | both | `generate_series(1, 7, 3)` → `1 4 7` |

### Structs and maps

A struct is a dictionary in L, a column of them a table. Give each field a name.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `struct(x, ...)`, also `row` | struct | A struct of the arguments, whose fields are called `c0`, `c1` and so on. `AS` inside the brackets is an error | `pg` | `get_field(struct(1, 2), 'c1')` → `2` |
| `named_struct(name, x, ...)` | struct | A struct with the names given | `pg` | `get_field(named_struct('a', 1, 'b', 2), 'a')` → `1` |
| `get_field(s, name, ...)` | type of the field | One field of a struct, or the value of a key of a map; `s['a']` is the same. No such field is an error, no such key gives a null | `pg` | `get_field(named_struct('a', 5), 'a')` → `5` |
| `map(keys, values)` | map | A map from an array of keys and one of values. A key twice is an error | `pg` | `map_keys(map(ARRAY['a', 'b'], ARRAY[1, 2]))` → `(,"a";,"b")` |
| `map_keys(m)` | array | Its keys | `pg` | `map_keys(map(ARRAY['a'], ARRAY[1]))` → `,,"a"` |
| `map_values(m)` | array | Its values | `pg` | `map_values(map(ARRAY['a', 'b'], ARRAY[1, 2]))` → `1 2` |
| `map_entries(m)` | array of structs | Its pairs | `pg` | `array_length(map_entries(map(ARRAY['a', 'b'], ARRAY[1, 2])))` → `2` |
| `map_extract(m, key)`, also `element_at` | array | The value of a key in an array of one item. An empty array where the key isn't there or is null | `pg` | `map_extract(map(ARRAY['a', 'b'], ARRAY[1, 2]), 'b')` → `,2` |

### Types and the engine

Type names here are those of Apache Arrow, in which the engine holds its columns: `Int64`, `Utf8`, `Timestamp(ns)`.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `arrow_typeof(x)` | text | The engine's type of a value, also of a null | `pg` | `arrow_typeof(1.5::real)` → `"Float32"` |
| `arrow_cast(x, type)` | that type | A cast to a type by such a name | `pg` | `arrow_cast(5, 'Float32')` → `5e` |
| `arrow_try_cast(x, type)` | that type | The same, null where it fails | `pg` | `arrow_try_cast('a', 'Int64')` → `0N` |
| `cast_to_type(x, y)` | type of y | A cast to the type that y has; y may be null | `pg` | `cast_to_type('5', 1)` → `5` |
| `try_cast_to_type(x, y)` | type of y | The same, null where it fails | `pg` | `try_cast_to_type('a', 1)` → `0N` |
| `arrow_field(x)` | struct | Name, type and notes of a column | `pg` | `get_field(arrow_field(5), 'data_type')` → `"Int64"` |
| `arrow_metadata(x[, key])` | map or text | The notes that a column carries: `l.type`, its type in L, is one. Null for a key that isn't there | `pg` | `SELECT arrow_metadata(k, 'l.type') FROM t LIMIT 1` → `,"j"` |
| `with_metadata(x, key, text, ...)` | type of x | x with such notes | `pg` | `arrow_metadata(with_metadata(5, 'unit', 'kg'), 'unit')` → `"kg"` |
| `union_extract(u, name)` | type of the member | A member of a value that may have one of several types. No column of L has such a type, so every call is an error | `pg` | `union_extract(1, 'a')` → `'sql[plan]: Execution error: union_extract first argument must be a union, got Int64 instead` |
| `union_tag(u)` | text | The name of the member that such a value holds; an error in the same way | `pg` | `union_tag(1)` → `'sql[exec]: Execution error: union_tag only support unions, got Int64` |
| `input_file_name()` | text | The file that a row comes from. Rows come from tables here, so it is an error | `pg` | `input_file_name()` → `'sql[exec]: Execution error: input_file_name() is source dependent and cannot be ..` |
| `file_row_index()` | bigint | The place of the row in that file: an error for the same reason | `pg` | `file_row_index()` → `'sql[exec]: Execution error: file_row_index() is source dependent and cannot be ..` |
| `version()` | text | The engine's name and version | `pg` | `version() LIKE 'Apache DataFusion%'` → `1b` |

### Aggregates

They leave nulls out. Over no rows `count`, `regr_count`, `approx_distinct`, `uniq` and `uniqExact` are 0 and all others null. In `pg` each takes `DISTINCT` where it makes sense, `ORDER BY` inside its brackets and `FILTER (WHERE ..)` behind them; `ch` has the `-If` names below. Each can be a [window function](#window-functions).

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `count(x)` | bigint | How many values; `count(*)` counts rows | both | `SELECT count(k) FROM t` → `3`<br>`SELECT count(*) FROM t` → `4` |
| `sum(x)` | bigint or float | The sum. An integer sum past 64 bits is an error in `pg` and wraps in `ch` | both | `SELECT sum(k) FROM t` → `6` |
| `avg(x)` | double | The average | both | `SELECT avg(k) FROM t` → `2f` |
| `mean(x)` | double | The same as `avg` | `pg` | `SELECT mean(k) FROM t` → `2f` |
| `min(x)` | type of x | The smallest value | both | `SELECT min(x) FROM t` → `1.5` |
| `max(x)` | type of x | The largest value | both | `SELECT max(d) FROM t` → `2026.02.01` |
| `median(x)` | number | The middle value, or the average of the middle two | both | `SELECT median(x) FROM t` → `2.5` |
| `percentile_cont(p) WITHIN GROUP (ORDER BY x)` | double | The value at a share p from 0 to 1, between two values if need be | `pg` | `SELECT percentile_cont(0.25) WITHIN GROUP (ORDER BY y) FROM t` → `1.75` |
| `quantile_cont(x, p)` | double | The same as a plain call | `pg` | `SELECT quantile_cont(y, 0.25) FROM t` → `1.75` |
| `approx_percentile_cont(p[, size]) WITHIN GROUP (ORDER BY x)` | double | About the same with little memory; a larger size is more exact | `pg` | `SELECT approx_percentile_cont(0.5) WITHIN GROUP (ORDER BY y) FROM t` → `3.25` |
| `approx_percentile_cont_with_weight(w, p[, size]) WITHIN GROUP (ORDER BY x)` | double | The same, each value counted w times | `pg` | `SELECT approx_percentile_cont_with_weight(y, 0.5) WITHIN GROUP (ORDER BY y) FROM t` → `4.375` |
| `approx_median(x)` | double | About the median | `pg` | `SELECT approx_median(y) FROM t` → `3.25` |
| `approx_distinct(x)` | bigint | About how many different values | `pg` | `SELECT approx_distinct(b) FROM t` → `2` |
| `var_samp(x)`, also `var`, in `pg` also `variance`, `var_sample` | double | Variance of a sample; null for one value | both | `SELECT var_samp(y) FROM t` → `3.333333` |
| `var_pop(x)`, in `pg` also `var_population` | double | Variance of all | both | `SELECT var_pop(y) FROM t` → `2.5` |
| `stddev_samp(x)`, in `pg` also `stddev` | double | Standard deviation of a sample; null for one value | both | `SELECT round(stddev_samp(y), 4) FROM t` → `1.8257` |
| `stddev_pop(x)` | double | Standard deviation of all | both | `SELECT round(stddev_pop(y), 4) FROM t` → `1.5811` |
| `covar_samp(y, x)`, in `pg` also `covar` | double | Covariance of a sample, from the rows where both have a value | both | `SELECT covar_samp(y, k) FROM t` → `-0.5` |
| `covar_pop(y, x)` | double | Covariance of all | both | `SELECT round(covar_pop(y, k), 4) FROM t` → `-0.3333` |
| `corr(y, x)` | double | Correlation, -1 to 1 | both | `SELECT round(corr(y, k), 4) FROM t` → `-0.3273` |
| `regr_count(y, x)` | bigint | Rows in which both have a value | `pg` | `SELECT regr_count(y, k) FROM t` → `3` |
| `regr_avgx(y, x)` | double | Average of x in those rows | `pg` | `SELECT regr_avgx(y, k) FROM t` → `2f` |
| `regr_avgy(y, x)` | double | Average of y in those rows | `pg` | `SELECT round(regr_avgy(y, k), 4) FROM t` → `2.3333` |
| `regr_slope(y, x)` | double | Slope of the line fitted to them | `pg` | `SELECT regr_slope(y, k) FROM t` → `-0.5` |
| `regr_intercept(y, x)` | double | Where that line meets x = 0 | `pg` | `SELECT round(regr_intercept(y, k), 4) FROM t` → `3.3333` |
| `regr_r2(y, x)` | double | The square of the correlation | `pg` | `SELECT round(regr_r2(y, k), 4) FROM t` → `0.1071` |
| `regr_sxx(y, x)` | double | Sum of the squares of x around its average | `pg` | `SELECT regr_sxx(y, k) FROM t` → `2f` |
| `regr_syy(y, x)` | double | Sum of the squares of y around its average | `pg` | `SELECT round(regr_syy(y, k), 4) FROM t` → `4.6667` |
| `regr_sxy(y, x)` | double | Sum of the products of both | `pg` | `SELECT regr_sxy(y, k) FROM t` → `-1f` |
| `bool_and(b)`, in `pg` also `every` | boolean | Are all true? | both | `SELECT bool_and(b) FROM t` → `0b` |
| `bool_or(b)` | boolean | Is one of them true? | `pg` | `SELECT bool_or(b) FROM t` → `1b` |
| `bit_and(n)` | type of n | All integers combined with AND, bit by bit | both | `SELECT bit_and(k) FROM t` → `0` |
| `bit_or(n)` | type of n | With OR | both | `SELECT bit_or(k) FROM t` → `3` |
| `bit_xor(n)` | type of n | With exclusive OR | both | `SELECT bit_xor(k) FROM t` → `0` |
| `string_agg(s, sep)` | text | The texts with sep between them | both | `SELECT string_agg(s, '+' ORDER BY s) FROM t` → `"+ab+cd+ef"` |
| `array_agg(x)` | array | The values in one array. Nulls stay in it in `pg`, `ch` leaves them out | `pg` | `SELECT array_agg(k ORDER BY k DESC NULLS LAST) FROM t` → `3 2 1 0N` |
| `any_value(x)` | type of x | One of the values that aren't null | both | `SELECT any_value(k) FROM t WHERE k = 2` → `2` |
| `first_value(x)` | type of x | The first one in the order of `ORDER BY` inside the brackets; also null. `IGNORE NULLS` behind the call leaves nulls out | `pg` | `SELECT first_value(k ORDER BY y DESC) IGNORE NULLS FROM t` → `2` |
| `last_value(x)` | type of x | The last one, in the same way | `pg` | `SELECT last_value(k ORDER BY y) IGNORE NULLS FROM t` → `2` |
| `nth_value(x, n)` | type of x | The n-th one, from the end for a negative n; null if there is none | both | `SELECT nth_value(k, 2 ORDER BY k) FROM t` → `2` |
| `grouping(x)` | integer | 1 in a row that `ROLLUP`, `CUBE` or `GROUPING SETS` made without x, otherwise 0 | both | `SELECT grouping(b) FROM t GROUP BY ROLLUP (b) ORDER BY 1` → `0 0 1i` |

### Window functions

`f(..) OVER (PARTITION BY g ORDER BY x)` gives every row an answer from its group. A frame such as `ROWS BETWEEN 2 PRECEDING AND CURRENT ROW` chooses the rows for an aggregate, `first_value`, `last_value` and `nth_value`; with `ORDER BY` and no frame it ends at the current row.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `row_number()` | bigint | The number of the row, from 1 | both | `SELECT row_number() OVER (ORDER BY y DESC) FROM t ORDER BY y` → `4 3 2 1` |
| `rank()` | bigint | Its rank; equal rows share one and leave a gap | both | `SELECT rank() OVER (ORDER BY b) FROM t ORDER BY 1` → `1 2 2 2` |
| `dense_rank()` | bigint | The same without gaps | both | `SELECT dense_rank() OVER (ORDER BY b) FROM t ORDER BY 1` → `1 2 2 2` |
| `percent_rank()` | double | (rank - 1) / (rows - 1) | both | `SELECT percent_rank() OVER (ORDER BY y) FROM t WHERE k > 0 ORDER BY 1` → `0 0.5 1` |
| `cume_dist()` | double | The share of rows up to this one, equals included | both | `SELECT cume_dist() OVER (ORDER BY y) FROM t ORDER BY 1` → `0.25 0.5 0.75 1` |
| `ntile(n)` | bigint | n parts of about the same size, numbered from 1 | both | `SELECT ntile(2) OVER (ORDER BY y) FROM t ORDER BY 1` → `1 1 2 2` |
| `lag(x[, n[, other]])` | type of x | x of the row n before, 1 without n; other or null where there is none. `IGNORE NULLS` skips nulls | both | `SELECT lag(k, 1, 0) OVER (ORDER BY k) FROM t WHERE k > 0 ORDER BY k` → `0 1 2` |
| `lead(x[, n[, other]])` | type of x | x of the row n behind | both | `SELECT lead(k) OVER (ORDER BY k) FROM t WHERE k > 0 ORDER BY k` → `2 3 0N` |

### Operators

They bind as in PostgreSQL: `^`, then `*` `/` `%`, then `+` `-`, then the others, then comparisons, `NOT`, `AND`, `OR`. A null on either side gives a null, except in the rows that name nulls. The text of numbers and overflow is in [Numbers](#numbers-division-and-overflow).

| Operator | What it does | In | Examples |
|---|---|---|---|
| `a + b`, `a - b`, `a * b` | Arithmetic. Integers stay integers | both | `7 - 2` → `5` |
| `a / b` | Division. In `pg` two integers give an integer, and a divisor of 0 is an error | both | `pg`: `7 / 2` → `3`<br>`ch`: `7 / 2` → `3.5` |
| `a % b` | The rest, with the sign of a | both | `-7 % 3` → `-1` |
| `a ^ b` | Power. A minus before a is applied last: write `(-2) ^ 2` | `pg` | `2 ^ 10` → `1024f` |
| `a & b`, `a \| b` | Bits of integers: AND, OR | both | `6 & 3` → `2`<br>`6 \| 3` → `7` |
| `a # b` | Bits: exclusive OR | `pg` | `6 # 3` → `5` |
| `a << n`, `a >> n` | Bits moved by n places | `pg` | `6 << 2` → `24` |
| `=`, `<>`, `!=`, `<`, `<=`, `>`, `>=` | Comparisons. Text goes by its bytes, a `(a, b)` item by item in `pg` | both | `1 != 2` → `1b` |
| `IS DISTINCT FROM`, `IS NOT DISTINCT FROM` | Comparisons in which null equals null | both | `1 IS DISTINCT FROM NULL` → `1b` |
| `IS NULL`, `IS NOT NULL` | Is it null? | both | `NULL IS NULL` → `1b` |
| `IS TRUE`, `IS FALSE`, `IS UNKNOWN` and with `NOT` | Tests of a condition; unknown is null | both | `(1 > 2) IS FALSE` → `1b` |
| `AND`, `OR`, `NOT` | Conditions. `false AND NULL` is false, `true OR NULL` true | both | `true AND false` → `0b` |
| `x BETWEEN a AND b`, `NOT BETWEEN` | a <= x and x <= b | both | `2 BETWEEN 1 AND 3` → `1b` |
| `x IN (a, b)`, `x IN (SELECT ..)`, `NOT IN` | Is x one of them? | both | `2 IN (1, 2)` → `1b` |
| `EXISTS (SELECT ..)` | Does the query give a row? | both | `EXISTS (SELECT 1)` → `1b` |
| `x = ANY(array)` | Is x an item? Other comparisons work too | `pg` | `5 = ANY(ARRAY[5, 6])` → `1b` |
| `LIKE`, `NOT LIKE` | A pattern for the whole text: `%` is any text, `_` one letter, `\` takes the next sign as it is; in `ch` it does so before `%`, `_` and `\` only and is a letter elsewhere | both | `'abc' LIKE 'a%'` → `1b` |
| `ILIKE`, `NOT ILIKE` | The same for either case | both | `'abc' ILIKE 'A__'` → `1b` |
| `SIMILAR TO` | A regular expression for the whole text | `pg` | `'abc' SIMILAR TO '(a\|x)bc'` → `1b` |
| `~`, `~*`, `!~`, `!~*` | Does a regular expression match somewhere? With `*` in either case, with `!` not | `pg` | `'abc' ~ '^a'` → `1b`<br>`'abc' ~* '^A'` → `1b` |
| `a \|\| b` | Texts one behind the other; with an array, items or arrays | both | `'a' \|\| 'b'` → `"ab"` |
| `a @> b`, `a <@ b` | Has a every item of b, or b every item of a? | `pg` | `ARRAY[1, 2, 3] @> ARRAY[1]` → `1b` |
| `a[n]`, `a[from:to]` | An item, or a part of an array | `pg` | `(ARRAY[5, 6, 7])[2]` → `6` |
| `date - date` | A number of days | `pg` | `DATE '2026-02-01' - DATE '2026-01-05'` → `27` |
| `t + interval`, `t - interval` | A time moved. A month moves to the same day, or to the last one of a shorter month | both | `pg`: `DATE '2026-01-31' + INTERVAL '1 month'` → `2026.02.28D00:00:00.000000000` |
| `timestamp - timestamp` | The time between, a timespan of L | `pg` | `TIMESTAMP '2026-01-05 10:00:00' - TIMESTAMP '2026-01-05 09:30:00'` → `0D00:30:00.000000000` |

### Special forms

| Form | What it does | In | Examples |
|---|---|---|---|
| `CASE WHEN c THEN x .. ELSE y END` | The value behind the first condition that holds, or y, or null without `ELSE` | both | `CASE WHEN 1 > 2 THEN 'one' ELSE 'two' END` → `"two"` |
| `CASE x WHEN a THEN y .. END` | The same with comparisons of x | both | `CASE 3 WHEN 3 THEN 'three' END` → `"three"` |
| `CAST(x AS type)`, `x::type` | x as another type; an error if it can't be | both | `CAST('5' AS int)` → `5i` |
| `TRY_CAST(x AS type)` | The same, null if it can't be | both | `TRY_CAST('a' AS int)` → `0Ni` |
| `EXTRACT(part FROM x)` | `date_part` | both | `EXTRACT(year FROM DATE '2026-01-05')` → `2026i` |
| `SUBSTRING(s FROM a FOR n)` | `substr`; either part may be left out | both | `SUBSTRING('abcde' FROM 2 FOR 3)` → `"bcd"` |
| `TRIM(LEADING c FROM s)` and `TRAILING`, `BOTH` | `ltrim`, `rtrim`, `btrim` | both | `TRIM(BOTH 'x' FROM 'xxabx')` → `"ab"` |
| `x AT TIME ZONE zone` | A timestamp read as local time in a zone, or one with a zone shown in another | `pg` | `TIMESTAMP '2026-01-05 10:00:00+02' AT TIME ZONE 'Asia/Tokyo'` → `2026.01.05D01:00:00.000000000` |
| `(SELECT ..)` | A query of one row and one column as a value | both | `(SELECT 5)` → `5` |
| `INTERVAL '2 hours'` | A length of time; `ch` also writes `INTERVAL 2 HOUR` | both | `pg`: `INTERVAL '2 hours'` → `0D02:00:00.000000000`<br>`ch`: `INTERVAL 2 HOUR` → `0D02:00:00.000000000` |

### Conversions

`toString`, `toInt64` and the others whose column `In` says both can be called in `pg` too, in any case. A null gives a null.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `toInt8(x)` | tinyint | An integer of 8 bits. A fraction is cut and higher bits are dropped; text that is no number is an error | both | `toInt8(300)` → `44h`<br>`toInt8('a')` → `'sql[exec]: Execution error: toint8: Cast error: a value does not fit into Int64: Cast ..` |
| `toInt16(x)` | smallint | 16 bits | both | `toInt16(70000)` → `4464h` |
| `toInt32(x)` | integer | 32 bits | both | `toInt32('42')` → `42i` |
| `toInt64(x)` | bigint | 64 bits | both | `toInt64(2.9)` → `2` |
| `toUInt8(x)` | tinyint unsigned | 8 bits, not negative | both | `toUInt8(-1)` → `0xff` |
| `toUInt16(x)` | smallint unsigned | 16 bits | both | `toUInt16(-1)` → `65535i` |
| `toUInt32(x)` | integer unsigned | 32 bits | both | `toUInt32(-1)` → `4294967295` |
| `toUInt64(x)` | bigint unsigned | 64 bits. An answer past 2^63 - 1 is an error, because L has no wider integer | both | `toUInt64(7)` → `7` |
| `toFloat32(x)` | real | A float of 32 bits | both | `toFloat32('1.5')` → `1.5e` |
| `toFloat64(x)` | double | A float of 64 bits | both | `toFloat64(3)` → `3f` |
| `toString(x)` | text | The value as text | both | `toString(1.5)` → `"1.5"` |
| `toDate(x)` | date | From text, a time or a number: below 65536 it counts days since 1970, from there on seconds | both | `toDate('2026-01-05')` → `2026.01.05`<br>`toDate(86400)` → `1970.01.02`<br>`toDate('x')` → `'sql[exec]: Execution error: todate: Cast error: Cannot cast string 'x' to value of Date32 type` |
| `toDateTime(x)` | timestamp | From text, a date or seconds since 1970, cut to whole seconds | both | `toDateTime('2026-01-05 09:30:15.7')` → `2026.01.05D09:30:15.000000000`<br>`toDateTime(60)` → `1970.01.01D00:01:00.000000000` |

### Dates and times of ClickHouse

An argument is a date, a timestamp or text of one. An integer counts nanoseconds since 1970, or days in the functions that answer with a date.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `toStartOfSecond(t)` | timestamp | Cut to the second | both | `toStartOfSecond('2026-05-07 09:44:15.7')` → `2026.05.07D09:44:15.000000000` |
| `toStartOfMinute(t)` | timestamp | To the minute | both | `toStartOfMinute('2026-05-07 09:44:15')` → `2026.05.07D09:44:00.000000000` |
| `toStartOfFiveMinutes(t)` | timestamp | To 5 minutes | both | `toStartOfFiveMinutes('2026-05-07 09:44:15')` → `2026.05.07D09:40:00.000000000` |
| `toStartOfTenMinutes(t)` | timestamp | To 10 minutes | both | `toStartOfTenMinutes('2026-05-07 09:44:15')` → `2026.05.07D09:40:00.000000000` |
| `toStartOfFifteenMinutes(t)` | timestamp | To 15 minutes | both | `toStartOfFifteenMinutes('2026-05-07 09:44:15')` → `2026.05.07D09:30:00.000000000` |
| `toStartOfHour(t)` | timestamp | To the hour | both | `toStartOfHour('2026-05-07 09:44:15')` → `2026.05.07D09:00:00.000000000` |
| `toStartOfDay(t)` | timestamp | To midnight | both | `toStartOfDay('2026-05-07 09:44:15')` → `2026.05.07D00:00:00.000000000` |
| `toStartOfMonth(t)` | date | The first of the month | both | `toStartOfMonth('2026-05-07')` → `2026.05.01` |
| `toStartOfQuarter(t)` | date | The first day of the quarter | both | `toStartOfQuarter('2026-05-07')` → `2026.04.01` |
| `toStartOfYear(t)` | date | The first of January | both | `toStartOfYear('2026-05-07')` → `2026.01.01` |
| `toMonday(t)` | date | The Monday of the week | `ch` | `toMonday(toDate('2026-05-07'))` → `2026.05.04` |
| `toStartOfInterval(t, INTERVAL n unit)` | timestamp or date | Cut to any number of seconds, minutes, hours or days, or to 1 week, month, quarter or year. Hours count from midnight, the others from 1970 | `ch` | `toStartOfInterval(toDateTime('2026-05-07 09:44:15'), INTERVAL 20 MINUTE)` → `2026.05.07D09:40:00.000000000`<br>`toStartOfInterval(now(), INTERVAL 5 MONTH)` → `'sql[parse 1:1]: toStartOfInterval takes a time and INTERVAL n SECOND, MINUTE, HOUR or ..` |
| `toYear(t)` | bigint | The year | `ch` | `toYear(toDate('2026-05-07'))` → `2026` |
| `toQuarter(t)` | bigint | 1 to 4 | `ch` | `toQuarter(toDate('2026-05-07'))` → `2` |
| `toMonth(t)` | bigint | 1 to 12 | `ch` | `toMonth(toDate('2026-05-07'))` → `5` |
| `toDayOfYear(t)` | bigint | 1 to 366 | `ch` | `toDayOfYear(toDate('2026-05-07'))` → `127` |
| `toDayOfMonth(t)` | bigint | 1 to 31 | `ch` | `toDayOfMonth(toDate('2026-05-07'))` → `7` |
| `toDayOfWeek(t)` | bigint | Monday is 1, Sunday 7 | `ch` | `toDayOfWeek(toDate('2026-05-07'))` → `4` |
| `toHour(t)` | bigint | 0 to 23 | `ch` | `toHour(toDateTime('2026-05-07 09:44:15'))` → `9` |
| `toMinute(t)` | bigint | 0 to 59 | `ch` | `toMinute(toDateTime('2026-05-07 09:44:15'))` → `44` |
| `toSecond(t)` | bigint | 0 to 59 | `ch` | `toSecond(toDateTime('2026-05-07 09:44:15'))` → `15` |
| `toYYYYMM(t)` | bigint | Year and month as one number | both | `toYYYYMM('2026-05-07')` → `202605` |
| `toYYYYMMDD(t)` | bigint | Year, month and day as one number | both | `toYYYYMMDD('2026-05-07')` → `20260507` |
| `toUnixTimestamp(t)` | bigint | Seconds since 1970 | both | `toUnixTimestamp('1970-01-02 00:00:00')` → `86400` |
| `fromUnixTimestamp(n)` | timestamp | From seconds since 1970. One past the year 2262 is an error | both | `fromUnixTimestamp(60)` → `1970.01.01D00:01:00.000000000`<br>`fromUnixTimestamp(99999999999)` → `'sql[exec]: Execution error: timestamp out of range` |
| `dateDiff(unit, a, b)` | bigint | How many borders of a unit lie between a and b. Units: `'nanosecond'`, `'microsecond'`, `'millisecond'`, `'second'`, `'minute'`, `'hour'`, `'day'`, `'week'` and their plural and short forms; another one is an error | both | `dateDiff('hour', '2026-01-05 09:59:00', '2026-01-05 11:00:00')` → `2`<br>`dateDiff('month', '2026-01-05', '2026-02-05')` → `'sql[exec]: Execution error: dateDiff: unsupported unit 'month'` |
| `date_diff(unit, a, b)` | bigint | The same as `dateDiff` | `ch` | `date_diff('day', '2026-01-05', '2026-02-05')` → `31` |
| `now()` | timestamp | The moment the statement began, cut to the second | `ch` | `now() > toDateTime('2026-01-01 00:00:00')` → `1b` |

### Conditions, numbers and text of ClickHouse

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `if(c, x, y)` | type of x | x where the condition holds, otherwise y, also where it is null | `ch` | `if(2 > 1, 'yes', 'no')` → `"yes"` |
| `multiIf(c1, x1, c2, x2, ..., y)` | type of x1 | The value behind the first condition that holds, or the last value. A null condition doesn't hold | `ch` | `multiIf(1 > 2, 'a', 2 > 1, 'b', 'c')` → `,"b"` |
| `ifNull(x, y)` | type of x | x, or y where it is null | `ch` | `ifNull(NULL, 5)` → `5` |
| `isNull(x)` | boolean | Is it null? | `ch` | `isNull(NULL)` → `1b` |
| `isNotNull(x)` | boolean | Isn't it null? | `ch` | `isNotNull(5)` → `1b` |
| `intDiv(a, b)` | bigint | A division cut to a whole number. A b of 0, and an answer past 64 bits, are errors | both | `intDiv(7, 2)` → `3`<br>`intDiv(7, 0)` → `'sql[exec]: Execution error: intdiv: Compute error: division by zero`<br>`intDiv('7', 2)` → `'sql[exec]: Execution error: intDiv: two numbers are needed` |
| `intDivOrZero(a, b)` | bigint | The same, 0 where b is 0 | both | `intDivOrZero(7, 0)` → `0` |
| `divide(a, b)` | double | `a / b` as floats; a b of 0 gives an infinity | both | `divide(7, 2)` → `3.5`<br>`divide(1, 0)` → `0w` |
| `modulo(a, b)` | as `a % b` | The rest of a division | both | `modulo(7, 3)` → `1` |
| `bitAnd(a, b)` | integer | AND bit by bit | `ch` | `bitAnd(6, 3)` → `2` |
| `bitOr(a, b)` | integer | OR | `ch` | `bitOr(6, 3)` → `7` |
| `bitXor(a, b)` | integer | Exclusive OR | `ch` | `bitXor(6, 3)` → `5` |
| `log(x)` | double | Natural logarithm; 0 gives `-0w`, less gives null | `ch` | `log(1)` → `0f`<br>`log(0)` → `-0w` |
| `ceiling(x)` | float | Another name for `ceil` | `ch` | `ceiling(1.2)` → `2f` |
| `truncate(x[, n])` | double | Cuts after n digits | `ch` | `truncate(1.79, 1)` → `1.7` |
| `empty(x)` | boolean | Is a text or an array empty? | both | `empty('')` → `1b` |
| `notEmpty(x)` | boolean | Is there something in it? | both | `notEmpty('a')` → `1b` |
| `length(x)` | bigint | Bytes of a text, items of an array | `ch` | `length('é')` → `2` |
| `lengthUTF8(s)` | integer | Letters of a text | `ch` | `lengthUTF8('é')` → `1i` |
| `startsWith(s, part)` | boolean | Does it begin with part? | `ch` | `startsWith('abc', 'ab')` → `1b` |
| `endsWith(s, part)` | boolean | Does it end with part? | `ch` | `endsWith('abc', 'bc')` → `1b` |
| `lcase(s)` | text | The same as `lower` | `ch` | `lcase('AbC')` → `"abc"` |
| `ucase(s)` | text | The same as `upper` | `ch` | `ucase('AbC')` → `"ABC"` |
| `leftPad(s, n[, fill])` | text | The same as `lpad` | `ch` | `leftPad('7', 3, '0')` → `"007"` |
| `rightPad(s, n[, fill])` | text | The same as `rpad` | `ch` | `rightPad('ab', 4, '.')` → `"ab.."` |
| `trimLeft(s)` | text | The same as `ltrim` | `ch` | `trimLeft('  ab')` → `"ab"` |
| `trimRight(s)` | text | The same as `rtrim` | `ch` | `trimRight('ab  ')` → `"ab"` |
| `replaceAll(s, old, new)` | text | The same as `replace` | `ch` | `replaceAll('banana', 'an', 'o')` → `"booa"` |
| `match(s, re)` | boolean | Does the pattern match somewhere? | `ch` | `match('abc', 'b.')` → `1b` |
| `replaceRegexpOne(s, re, new)` | text | The first match replaced | `ch` | `replaceRegexpOne('a1b2', '[0-9]', '#')` → `"a#b2"` |
| `replaceRegexpAll(s, re, new)` | text | All matches | `ch` | `replaceRegexpAll('a1b2', '[0-9]', '#')` → `"a#b#"` |
| `regexp_replace(s, re, new)` | text | All matches, here without `'g'` | `ch` | `regexp_replace('a1b2', '[0-9]', '#')` → `"a#b#"` |
| `has(a, x)` | boolean | Is x an item of the array? | `ch` | `has([1, 2], 2)` → `1b` |
| `arrayConcat(a, b, ...)` | array | One array behind the other; null arrays are left out | `ch` | `arrayConcat([1], [2, 3])` → `1 2 3` |
| `arrayJoin(a)` | rows | One row for each item | `ch` | `SELECT arrayJoin([5, 6]) AS x` → `5 6` |

### Aggregates of ClickHouse

They leave nulls out.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `uniq(x)` | bigint | How many different values, counted exactly | both | `SELECT uniq(b) FROM t` → `2` |
| `uniqExact(x)` | bigint | The same | both | `SELECT uniqExact(g) FROM t` → `2` |
| `argMin(x, by)` | type of x | x of the row where `by` is smallest. A text in `by` is an error; a row with a null in either is left out | both | `SELECT argMin(k, y) FROM t` → `3` |
| `argMax(x, by)` | type of x | x of the row where `by` is largest | both | `SELECT argMax(k, y) FROM t` → `2`<br>`SELECT argMax(k, s) FROM t` → `'sql[exec]: Execution error: argMin and argMax cannot order by a value of type Utf8` |
| `quantile(p)(x)` | double | The value at a share p from 0 to 1, 0.5 without p, between two values if need be. All values are kept, so it is exact. A p outside 0 to 1 is an error | `ch` | `SELECT quantile(0.25)(y) FROM t` → `1.75`<br>`SELECT quantile(2)(y) FROM t` → `'sql[exec]: Execution error: quantile: the level is one number from 0 to 1` |
| `quantileDeterministic(p)(x)` | double | The same as `quantile` | `ch` | `SELECT quantileDeterministic(0.25)(y) FROM t` → `1.75` |
| `quantileTDigest(p)(x)` | double | The same as `quantile` | `ch` | `SELECT quantileTDigest(0.25)(y) FROM t` → `1.75` |
| `quantileExact(p)(x)` | double | The value itself at place p * rows, never one between two | `ch` | `SELECT quantileExact(0.25)(y) FROM t` → `2f` |
| `any(x)` | type of x | One of the values | `ch` | `SELECT any(k) FROM t WHERE k = 2` → `2` |
| `anyLast(x)` | type of x | One of the values, the last if the rows are in order | `ch` | `SELECT anyLast(k) FROM t WHERE k = 2` → `2` |
| `first_value(x)` | type of x | The first value; `ORDER BY` inside the brackets gives the order | `ch` | `SELECT first_value(k ORDER BY y) FROM t` → `3` |
| `last_value(x)` | type of x | The last value | `ch` | `SELECT last_value(k ORDER BY y) FROM t` → `2` |
| `groupArray(x)`, also `array_agg` | array | The values in one array | `ch` | `SELECT length(groupArray(k)) FROM t` → `3` |
| `groupUniqArray(x)` | array | Each value once | `ch` | `SELECT length(groupUniqArray(b)) FROM t` → `2` |
| `sumOrNull(x)` | bigint or float | The same as `sum`, which is null over no rows here | `ch` | `SELECT sumOrNull(k) FROM t` → `6` |
| `avgOrNull(x)` | double | The same as `avg` | `ch` | `SELECT avgOrNull(k) FROM t` → `2f` |
| `sumDistinct(x)` | bigint or float | The sum of the different values | `ch` | `SELECT sumDistinct(k) FROM t` → `6` |
| `countDistinct(x)` | bigint | How many different values | `ch` | `SELECT countDistinct(b) FROM t` → `2` |
| `avgDistinct(x)` | double | Their average | `ch` | `SELECT avgDistinct(k) FROM t` → `2f` |
| `stddevPop(x)` | double | The same as `stddev_pop` | `ch` | `SELECT round(stddevPop(y), 4) FROM t` → `1.5811` |
| `stddevSamp(x)` | double | The same as `stddev_samp` | `ch` | `SELECT round(stddevSamp(y), 4) FROM t` → `1.8257` |
| `varPop(x)` | double | The same as `var_pop` | `ch` | `SELECT varPop(y) FROM t` → `2.5` |
| `varSamp(x)` | double | The same as `var_samp` | `ch` | `SELECT varSamp(y) FROM t` → `3.333333` |
| `covarPop(y, x)` | double | The same as `covar_pop` | `ch` | `SELECT round(covarPop(y, k), 4) FROM t` → `-0.3333` |
| `covarSamp(y, x)` | double | The same as `covar_samp` | `ch` | `SELECT covarSamp(y, k) FROM t` → `-0.5` |

### Aggregates with a condition

The last argument is the condition, and only rows where it holds count. It takes the place of `FILTER (WHERE ..)`, which `ch` hasn't.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `countIf([x,] c)` | bigint | How many rows, or how many values of x | `ch` | `SELECT countIf(y > 1) FROM t` → `3` |
| `sumIf(x, c)` | bigint or float | Their sum; null if there is none | `ch` | `SELECT sumIf(y, b) FROM t` → `11f` |
| `avgIf(x, c)` | double | Their average | `ch` | `SELECT avgIf(y, b) FROM t` → `3.666667` |
| `minIf(x, c)` | type of x | The smallest | `ch` | `SELECT minIf(y, k > 1) FROM t` → `1f` |
| `maxIf(x, c)` | type of x | The largest | `ch` | `SELECT maxIf(y, k > 1) FROM t` → `4f` |
| `anyIf(x, c)` | type of x | One of them | `ch` | `SELECT anyIf(y, k = 3) FROM t` → `1f` |
| `anyLastIf(x, c)` | type of x | One of them, the last if the rows are in order | `ch` | `SELECT anyLastIf(y, k = 3) FROM t` → `1f` |
| `uniqIf(x, c)` | bigint | How many different ones | `ch` | `SELECT uniqIf(g, k > 1) FROM t` → `2` |
| `uniqExactIf(x, c)` | bigint | The same | `ch` | `SELECT uniqExactIf(g, k > 2) FROM t` → `1` |
| `groupArrayIf(x, c)` | array | The values in one array | `ch` | `SELECT groupArrayIf(k, k = 3) FROM t` → `,3` |
| `argMinIf(x, by, c)` | type of x | x where `by` is smallest | `ch` | `SELECT argMinIf(k, y, k < 3) FROM t` → `1` |
| `argMaxIf(x, by, c)` | type of x | x where `by` is largest | `ch` | `SELECT argMaxIf(k, y, k < 3) FROM t` → `2` |
| `quantileIf(p)(x, c)` | double | The quantile of these values | `ch` | `SELECT quantileIf(0.5)(y, k > 0) FROM t` → `2f` |
| `quantileExactIf(p)(x, c)` | double | As `quantileExact` | `ch` | `SELECT quantileExactIf(0.5)(y, k > 0) FROM t` → `2f` |
| `quantileDeterministicIf(p)(x, c)` | double | The same as `quantileIf` | `ch` | `SELECT quantileDeterministicIf(0.5)(y, k > 0) FROM t` → `2f` |
| `quantileTDigestIf(p)(x, c)` | double | The same as `quantileIf` | `ch` | `SELECT quantileTDigestIf(0.5)(y, k > 0) FROM t` → `2f` |

### Functions that plans show

The plugin puts these in place of others, and `.sql.explain` shows them. They can be called, but nobody has to.

| Function | Gives | What it does | In | Examples |
|---|---|---|---|---|
| `time_ms(x, n)` | time | A time rounded to n digits of a second, at most 3: `CAST(x AS TIME(n))` | both | `time_ms(TIME '09:30:15.6789', 1)` → `09:30:15.700` |
| `time_round(x, n)` | time | The same up to 9 digits | both | `time_round(TIME '09:30:15.6789', 3)` → `0D09:30:15.679000000` |
| `quantile_val(x, p)` | double | `quantile(p)(x)` | both | `SELECT quantile_val(y, 0.25) FROM t` → `1.75` |
| `quantile_exact(x, p)` | double | `quantileExact(p)(x)` | both | `SELECT quantile_exact(y, 0.25) FROM t` → `2f` |
| `ch_interval(t, n, seconds)` | timestamp | `toStartOfInterval`: n units of so many seconds. A count or unit of 0 or less is an error | both | `ch_interval('2026-05-07 09:44:15', 20, 60)` → `2026.05.07D09:40:00.000000000`<br>`ch_interval('2026-05-07 09:44:15', 0, 60)` → `'sql[exec]: Execution error: ch_interval: a count and a unit above 0 are needed` |
| `ch_length(x)` | bigint | `length` of `ch` | both | `ch_length('é')` → `2` |
| `ch_substring(s, from, n)` | text | `substring` of `ch` with a place or a length that isn't a plain number: both may be negative. A negative length leaves out as many letters at the end | both | `ch_substring('abcde', -2, 1)` → `,"d"` |

### Types in `pg`

`CAST` and `::` take these names, and so does `CREATE TABLE`. The second column says what the type is in L. A digit in brackets, as in `varchar(3)`, is accepted without effect except in `numeric(p, s)`, `time(p)` and `timestamp(p)`.

| Type | What it does | In | Examples |
|---|---|---|---|
| `BOOLEAN`, `BOOL` | boolean | `pg` | `1::boolean` → `1b` |
| `TINYINT` | short | `pg` | `5::tinyint` → `5h` |
| `SMALLINT`, `INT2` | short. A value outside the range is an error, for every integer | `pg` | `5::smallint` → `5h` |
| `INTEGER`, `INT`, `INT4` | int | `pg` | `2.5::int` → `3i` |
| `BIGINT`, `INT8` | long | `pg` | `5::bigint` → `5` |
| `TINYINT UNSIGNED`, `SMALLINT UNSIGNED`, `INTEGER UNSIGNED`, `BIGINT UNSIGNED` | byte, int, long, long | `pg` | `CAST(5 AS tinyint unsigned)` → `0x05` |
| `REAL`, `FLOAT4`, `FLOAT` | real | `pg` | `1.5::real` → `1.5e` |
| `DOUBLE PRECISION`, `FLOAT8`, `DOUBLE` | float | `pg` | `1.5::double precision` → `1.5` |
| `NUMERIC(p, s)`, `DECIMAL(p, s)` | float, rounded to s digits | `pg` | `1.257::numeric(10, 2)` → `1.26` |
| `TEXT`, `VARCHAR`, `CHAR`, `STRING` | string; a symbol column in `CREATE TABLE` | `pg` | `125::text` → `"125"` |
| `BYTEA`, `BLOB`, `BINARY`, `VARBINARY` | byte vector | `pg` | `'\x0405'::bytea` → `0x0405` |
| `DATE` | date | `pg` | `'2026-01-05'::date` → `2026.01.05` |
| `TIME`, `TIME(p)` | timespan; time for p up to 3 | `pg` | `'09:30:15.5'::time(3)` → `09:30:15.500` |
| `TIMESTAMP`, `TIMESTAMP(p)`, `TIMESTAMP WITH TIME ZONE` | timestamp, always in UTC | `pg` | `'2026-01-05 09:30:00'::timestamp` → `2026.01.05D09:30:00.000000000` |
| `INTERVAL` | timespan | `pg` | `'2 hours'::interval` → `0D02:00:00.000000000` |
| `UUID` | guid | `pg` | `'00000000-0000-0000-0000-000000000001'::uuid` → `00000000-0000-0000-0000-000000000001` |
| `type[]` | a vector or a list | `pg` | `ARRAY[1.5, 2.5]::int[]` → `2 3i` |

### Types in `ch`

Case doesn't matter. The names of `pg` work too where these have none of their own.

| Type | What it does | In | Examples |
|---|---|---|---|
| `Int8`, `Int16`, `Int32`, `Int64` | short, short, int, long | `ch` | `CAST(5 AS Int32)` → `5i` |
| `UInt8`, `UInt16`, `UInt32`, `UInt64` | byte, int, long, long | `ch` | `CAST(5 AS UInt8)` → `0x05` |
| `Float32`, `Float64` | real, float | `ch` | `CAST(1.5 AS Float64)` → `1.5` |
| `Decimal(p, s)` | float | `ch` | `CAST('1.25' AS Decimal(10, 2))` → `1.25` |
| `Bool` | boolean | `ch` | `CAST(1 AS Bool)` → `1b` |
| `String`, `FixedString(n)` | string; a symbol column in `CREATE TABLE` | `ch` | `CAST(125 AS String)` → `"125"` |
| `Date`, `Date32` | date | `ch` | `CAST('2026-01-05' AS Date)` → `2026.01.05` |
| `DateTime` | timestamp cut to seconds | `ch` | `CAST('2026-01-05 09:30:15.7' AS DateTime)` → `2026.01.05D09:30:15.000000000` |
| `DateTime64(p)`, `DateTime64(p, 'UTC')` | timestamp cut to p digits | `ch` | `CAST('2026-01-05 09:30:15.7' AS DateTime64(3))` → `2026.01.05D09:30:15.700000000` |
| `UUID` | guid | `ch` | `CAST('00000000-0000-0000-0000-000000000001' AS UUID)` → `00000000-0000-0000-0000-000000000001` |
| `Array(T)` | a vector or a list | `ch` | `CAST([1, 2] AS Array(Int32))` → `1 2i` |
| `Nullable(T)`, `LowCardinality(T)` | the same as T | `ch` | `CAST(5 AS Nullable(Int32))` → `5i` |

### Parts of a query

| Part | What it does | In | Examples |
|---|---|---|---|
| `WITH q AS (..)` | Names a query for the rest of the statement | both | `WITH q AS (SELECT k FROM t) SELECT sum(k) FROM q` → `6` |
| `WITH RECURSIVE q AS (.. UNION ALL ..)` | The second part reads the rows that it made before | both | `WITH RECURSIVE n AS (SELECT 1 AS i UNION ALL SELECT i + 1 FROM n WHERE i < 4) SELECT sum(i) FROM n` → `10` |
| `SELECT DISTINCT` | Each row once | both | `SELECT DISTINCT b FROM t ORDER BY b` → `01b` |
| `SELECT DISTINCT ON (g)` | The first row of each g in the order of `ORDER BY` | `pg` | `SELECT DISTINCT ON (g) y FROM t ORDER BY g, y DESC` → `4 5f` |
| `JOIN .. ON`, `JOIN .. USING (k)` | `INNER`, `LEFT`, `RIGHT`, `FULL`, `CROSS`, `NATURAL`, and `LEFT` or `RIGHT` with `SEMI` or `ANTI`. A null equals nothing | both | `SELECT count(*) FROM t AS p JOIN t AS q ON p.g = q.g` → `8` |
| `FROM generate_series(a, b[, step])` | A table of numbers or times, b included | both | `SELECT * FROM generate_series(1, 3)` → `1 2 3` |
| `FROM range(a, b[, step])` | The same without b | `pg` | `SELECT * FROM range(1, 4)` → `1 2 3` |
| `FROM (VALUES (..), (..)) AS v (x)` | A table written out | both | `SELECT * FROM (VALUES (1), (2)) AS v (x) ORDER BY x` → `1 2` |
| `WHERE c` | Rows for which c is true | both | `SELECT y FROM t WHERE k = 2` → `4f` |
| `PREWHERE c` | The same as `WHERE`; with both, both must hold | `ch` | `SELECT y FROM t PREWHERE k = 2` → `4f` |
| `GROUP BY` | A row for each group; a null is a group. An item can be a number: that column | both | `SELECT sum(y) FROM t GROUP BY g ORDER BY g` → `6 6f` |
| `GROUP BY ROLLUP (a, b)`, `CUBE`, `GROUPING SETS` | Subtotals and totals as well | both | `SELECT sum(y) FROM t GROUP BY ROLLUP (g) ORDER BY 1` → `6 6 12f` |
| `HAVING c` | Groups for which c is true | both | `SELECT max(y) FROM t GROUP BY g HAVING max(y) > 4` → `5f` |
| `QUALIFY c` | Rows for which c is true, where c may hold window functions | both | `SELECT y FROM t QUALIFY row_number() OVER (PARTITION BY g ORDER BY y) = 1 ORDER BY y` → `1 2f` |
| `WINDOW w AS (..)` | Names a window for `OVER w` | both | `SELECT sum(y) OVER w FROM t WINDOW w AS (ORDER BY y) ORDER BY 1` → `1 3 7 12f` |
| `UNION`, `UNION ALL` | The rows of both queries, each once or all | both | `SELECT 1 AS x UNION ALL SELECT 2 ORDER BY x` → `1 2` |
| `EXCEPT`, `INTERSECT` | Rows that the second query hasn't, or has too. `ch` needs `DISTINCT` behind the word | `pg` | `SELECT 1 AS x EXCEPT SELECT 2` → `1` |
| `ORDER BY x DESC NULLS LAST` | In order. Without `NULLS`, `pg` puts nulls last, and first with `DESC`; `ch` always last | both | `SELECT k FROM t ORDER BY k DESC NULLS LAST` → `3 2 1 0N` |
| `LIMIT n OFFSET m` | n rows after the first m; `ch` also writes `LIMIT m, n` | both | `SELECT y FROM t ORDER BY y LIMIT 2 OFFSET 1` → `2 4f` |
| `LIMIT n BY g` | The first n rows of each g | `ch` | `SELECT y FROM t ORDER BY y LIMIT 1 BY g` → `1 2f` |
| `SETTINGS max_threads = 1`, `FORMAT name` | Read and left out: the answer is a table of L. Settings about speed, memory, logs and printing are read, as `max_threads`, `max_memory_usage`, `optimize_*`, `log_*`, `output_format_*` and `index_granularity`; any other one, such as `limit`, `join_use_nulls` or `ttl_only_drop_parts`, is an error: take it out of the statement | `ch` | `SELECT 5 AS x SETTINGS max_threads = 4 FORMAT JSON` → `5` |

### Statements

| Statement | What it does and returns |
|---|---|
| `SELECT ..`, `VALUES ..`, `WITH .. SELECT ..` | A table |
| `CREATE TABLE t (x BIGINT, ..)` | An empty table. Returns its name. `OR REPLACE` puts it in place of an old one, `IF NOT EXISTS` keeps the old one, and without either an existing one is an error |
| `CREATE TABLE t AS SELECT ..` | A table with the answer of a query |
| `INSERT INTO t [(x, ..)] VALUES ..`, `INSERT INTO t SELECT ..` | Adds rows, and replaces those of the same key. Returns the table's name |
| `INSERT OVERWRITE INTO t ..` | Puts the rows in place of all others |
| `DROP TABLE [IF EXISTS] t, ..` | Removes tables. Returns a table with the column `dropped`. A missing one is an error without `IF EXISTS` |
| `CREATE VIEW v AS SELECT ..` | Gives a query a name. Returns a table with the columns `view` and `status`: `created`, or `exists` where `IF NOT EXISTS` kept the old one |
| `DROP VIEW [IF EXISTS] v, ..` | Removes views. Returns a table with the column `dropped` |
| `DESCRIBE t`, in `ch` also `DESCRIBE TABLE t` | The table that `.sql.meta` returns |
| `SHOW TABLES [LIKE 'p%']`, `SHOW VIEWS [LIKE 'p%']` | Your tables and views, or the views alone, in the columns of `information_schema.tables` |
| `SHOW COLUMNS FROM t` | Their names and types, in the columns of `information_schema.columns` |
| `SHOW FUNCTIONS [LIKE 'p%']` | The functions, a row for each combination of argument types |

[Table Building](#table-building--metadata-coverage) has the rules of each.
Statements that aren't here have no use: each call is a session of its own, so
a setting or a transaction ends with it.

```q example
\l sql.q
pg:.sql.q`pg
show pg"CREATE TABLE stock (sym VARCHAR PRIMARY KEY, qty BIGINT)"
show pg"INSERT INTO stock VALUES ('AAPL', 5), ('MSFT', 7)"
show pg"CREATE TABLE big AS SELECT sym, qty FROM stock WHERE qty > 6"
show pg"INSERT OVERWRITE INTO big VALUES ('IBM', 9)"
show big
show pg"CREATE VIEW v AS SELECT qty FROM stock"
show pg"SELECT sum(qty) AS total FROM v"
show exec table_name from pg"SHOW VIEWS"
show pg"DROP VIEW v"
show pg"DROP TABLE IF EXISTS big, nosuch"
show select col,l_type,sql_type,is_key from pg"DESCRIBE stock"
show exec column_name from pg"SHOW COLUMNS FROM stock"
show 0<count pg"SHOW FUNCTIONS LIKE 'abs'"
```

```text
`stock
`stock
`big
`big
sym qty
-------
IBM 9
view status
------------
v    created
total
-----
12
,`v
dropped
-------
v
dropped
-------
big
col l_type sql_type is_key
--------------------------
sym s      VARCHAR  1
qty j      BIGINT   0
`sym`qty
1b
```

### Tables about tables

| Table | What it holds |
|---|---|
| `information_schema.tables` | A row for each table and view: `table_catalog`, `table_schema` (`public` for yours), `table_name`, `table_type`. `system.tables` in `ch` is the same table |
| `information_schema.columns` | A row for each column, with its table, place and type. `system.columns` in `ch` is the same table |
| `information_schema.views` | The views, with the text of each in `definition` |
| `information_schema.schemata` | The schemas |
| `information_schema.routines`, `information_schema.parameters` | The functions and their arguments, from which `SHOW FUNCTIONS` is made |
| `information_schema.df_settings` | The settings of the engine |

There is no `pg_catalog` and no other table of `system`: a query that reads one
is an error. The names of columns are those of the SQL standard and the same in
both dialects.

```q example
\l sql.q
t:([]a:1 2;b:`x`y)
q:"SELECT table_name, table_type FROM information_schema.tables "
q,:"WHERE table_schema = 'public'"
show .sql.q[`pg;q]
q:"SELECT column_name, data_type FROM system.columns WHERE table_name = 't'"
show .sql.q[`ch;q]
```

```text
table_name table_type
---------------------
t          BASE TABLE
column_name data_type              
-----------------------------------
a           Int64                  
b           Dictionary(Int32, Utf8)
```

## Threads, Memory and Stopping

- **Threads**: a query runs on as many worker threads as `-s` (or `\s N`) says; `-s 0` means one. Call `.sql` from
  the interpreter thread: from `peach` at `-s 2` and above it raises an error.
- **Memory**: L's `-w` limit covers what the plugin allocates beside L's own data; without `-w` the limit is three
  quarters of the machine. A query that needs more raises `'wsfull` (`.sql.last[]` has the full text) and nothing is
  written to disk. The heap is looked at between batches and every 10 ms, so it can pass the limit briefly.
  With `-w` set, a statement that nearly reaches the limit can end the process, as an `upsert` in q does.
- **`array_agg` with an `ORDER BY` a symbol inside** is slow with many groups: 8 million rows in 1,000 groups with 2 million different symbols
  take about 100 seconds with one worker. Ordered by a number they take 2.5 seconds.
- **More than 2 GB of symbols**: one list with more is an error, and several lists that have more together are answered slowly. A table column with more
  than 2 GB of different symbols is refused.
- **Huge texts without `-w`** can end the process: `string_agg` with a separator of 30,000 characters over a million rows did, and a sort of 400,000
  texts of 30,000 bytes. With `-w` such a query usually raises `'wsfull`.
- **The order of rows**: without `ORDER BY` they can come in any order, as in other SQL databases, also in `CREATE TABLE .. AS`, `INSERT .. SELECT` and under `LIMIT`; add `ORDER BY` to keep one. Rows with equal sort keys come in no fixed order; add a column to `ORDER BY` if you need one.
- **The size of an answer**: a column of texts or of lists can have about 16.7 million rows at most in an answer; a longer one is an error.
- **Text columns**: a char column (`c`) is read as strings, about 10 ms for a
  million rows, also where a filter or a `GROUP BY` needs only the column; a symbol column does not have that cost.
- **Ctrl-C** and a time limit (`\T`) end a running query with `'stop`. A worker finishes the block of rows it is on first, so the
  next query finds the workers free. A join stops after at most 128 batches of 65,536 rows. `ORDER BY` with a `LIMIT` of millions of rows
  in a subquery stops only at its end.
- **Long statements**: a chain of `AND` or `OR` may have 16,000 terms, and any other chain of operators 16,384 tokens; a longer
  one is an error. The views of one query share the limit. `IN (...)` and `VALUES` lists may have any length. The time for a long chain of
  `+` or `||`, for many `WITH` queries, and for thousands of ranges joined by `OR`, grows with the square of its length: 2,000 float additions
  can take seconds. A table of the values and a join, or a `sum`, is the better form. Brackets may be nested 50 deep.

## Probes for a Tracer

The library has 14 probes with the provider name `lsql`: points in its code that
a tracer can watch while L runs. They fire whenever a tracer is attached, and
need no setting. While nobody watches, they cost next to nothing.

| Probe (`lsql:*`) | Arguments (`arg0..arg4`) | Purpose |
| :--- | :--- | :--- |
| `query__start` | `qid, text, dialect, mode, bound_tables` | A statement begins. `dialect`: 0 `pg`, 1 `ch`. `mode`: 0 run, 1 explain. `bound_tables`: how many tables the call gave |
| `query__done` | `qid, dur_ns, rows_out, cols_out, status` | It ends. `status`: 0, or the phase that failed, as in `error` |
| `parse__start` | `qid, dialect, sql_len` | Reading the text begins |
| `parse__done` | `qid, dur_ns, rewrites, tables_ref, status` | The text is read. `rewrites`: a bit for each form that only ClickHouse has and that was put into other words, 0 in `pg`; `.sql.parse` names them. `tables_ref`: how many tables it names |
| `plan__start` | `qid, tables` | Planning begins |
| `plan__done` | `qid, dur_ns, plan, pushed_filters, pushed_cols` | The plan is ready: its text, the conditions that L takes, and the columns that are read |
| `pushdown__start` | `qid, table, total_cols, proj_cols, filter_cnt` | L starts on a table: columns that it has, columns that are read, conditions |
| `pushdown__done` | `qid, table, dur_ns, rows_in, rows_out` | L has filtered or grouped it |
| `bridge__col` | `qid, column, l_type, rows, how` | A column goes to the engine. `how`: 0 `zero_copy`, 1 `zero_copy_bitmap`, 2 `epoch_shift`, 3 `dict_or_string`, 4 `stored_decode` |
| `exec__start` | `qid, partitions` | The engine starts, on so many parts |
| `exec__done` | `qid, dur_ns, batches, rows_out, bytes_out` | The engine has its answer: pieces, rows and bytes |
| `materialize__start` | `qid, rows, cols` | The answer is made a table of L |
| `materialize__done` | `qid, dur_ns, rows_out, bytes_written, parallel_cols` | That table is ready. `parallel_cols`: columns written by several threads |
| `error` | `qid, phase, text, line, col` | A statement fails. `phase`: 1 the text can't be read; 2 a table isn't there or can't be used; 3 L failed on a table; 4 planning; 5 running, or storing what was written; 6 the answer can't be made a table of L |

Ready-to-run tracers ship beside the plugin; both need root:
- Linux x86-64: `probes.bt`. The library in the download shows its 14 probes, but
  the L in the download is packed: its file shows none, and a tracer has to look
  into the running process. [ltrace](https://github.com/l-labs/ltrace) 0.4.1 or
  newer does that: see the guide below. With an L that isn't packed,
  `sudo bpftrace probes.bt $PWD/libl_sql.so /proc/PID/exe` is enough, where `PID`
  is the process id of L.
- macOS on Apple silicon: `sudo dtrace -s probes.d -p PID`.

Without root, `.sql.last[]` and `.sql.stat[]` have the same times. The
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md#sql) shows a session.

## With L's Debugger

- **An error of SQL stops like any other** when error stops are on (`\e 1`): at
  the function of L that made the call, with its local variables in reach.
- **Query a local table at the prompt** with
  ``.sql.queryTables[`pg; localTbl; "SELECT ... FROM tbl ..."]``.
- **Times beside those of your functions**: set `.sql.trace: 1b`, or use
  `.sql.profile[{...}]`. Each statement is then an entry `.sql.query` in
  `.dbg.profile[]` and a row in `.sql.history`, and L's own probe `l:mark` fires
  with its text and rows. The probes above don't need this setting.
