---
name: l-sql
description: Query and change tables of L, the in-memory column database, in SQL with the plugin l-sql (sql.q, .sql.q, .sql.query), in PostgreSQL's or ClickHouse's dialect. Use it to run SELECT, JOIN, GROUP BY, window functions, INSERT, CREATE TABLE or views on L tables, to translate SQL for L, to pass user input safely, to look at a query plan, or to understand an error such as sql[plan], sql[parse], sql[exec] or sql-lib. Load it for "SQL on L", ".sql.q", "`pg", "`ch", "libl_sql". Not for a real PostgreSQL or ClickHouse server. Files are read by l-parquet or l-clickhouse first; programs that send such queries use l-python, l-c or l-rust.
---

# SQL on L tables

`.sql.q[dialect;text]` runs one statement on the tables of the L process and answers
with an L table. The dialect is `` `pg `` (PostgreSQL) or `` `ch `` (ClickHouse). The data
stays in L: there is no server, no import, no copy to keep in step.

## Set up

Put two files of one [release](https://github.com/l-labs/l-sdk/releases) into an empty
folder: the L executable, saved as `l`, and the archive `l-sql-*-lin-x86_64.tar.gz`
(Linux) or `l-sql-*-mac-arm64.tar.gz` (Apple silicon).
```sh setup
chmod u+x ./l                                                                   # The L executable of the release
tar -xzf l-sql-*.tar.gz                                                         # One folder: sql.q, libl_sql.so and examples
cd l-sql-*/                                                                     # sql.q finds the library in its own folder
```

Each task is a complete script: save it as `task.q` there and run
`../l task.q -q < /dev/null`. From another folder load `\l /path/to/sql.q`. To check the
set-up run task 1.

## Tasks

**1. Run a query.** The answer is an L table, never a keyed one
(`` `sym xkey r `` makes it so). Without `ORDER BY` the order of its rows isn't promised.
```q example
\l sql.q                                                                        / Defines .sql
trades:([]sym:`AAPL`MSFT`AAPL;px:185.5 420 186.5;qty:100 50 20)                 / Any table of L
pg:.sql.q`pg                                                                    / The dialect, once
r:pg"SELECT sym, sum(qty) AS vol FROM trades GROUP BY sym ORDER BY sym"         / Name every computed column with AS
show r                                                                          / Go on in L with it
show exec sym!vol from r                                                        / A symbol column stays one
```
```text
sym  vol
--------
AAPL 120
MSFT 50
AAPL| 120
MSFT| 50
```

**2. Join and filter by date.** Write dates as `DATE '2026-01-31'`, times as
`TIMESTAMP '2026-01-31 09:30:00'`. A long statement is a text put together with `,:`.
```q example
\l sql.q                                                                        / Defines .sql
clients:([]id:1 2 3;name:`Ada`Ben`Cleo)                                         / One row a client
orders:([]client:1 2 1;day:2026.01.05 2026.01.31 2026.02.01;amount:10 20 30f)   / Dates of L
q:"SELECT c.name, coalesce(sum(o.amount), 0) AS total FROM clients c "          / A string in a script stays on one line: join parts
q,:"LEFT JOIN orders o ON c.id = o.client AND o.day < DATE '2026-02-01' "       / A condition here keeps Cleo
q,:"GROUP BY c.name ORDER BY total DESC, c.name"                                / An order for the answer
show .sql.q[`pg;q]                                                              / In PostgreSQL's dialect
```
```text
name total
----------
Ben  20
Ada  10
Cleo 0
```

**3. Window functions**: a running sum, the previous row, the best rows of each group.
```q example
\l sql.q                                                                        / Defines .sql
t:([]sym:`a`a`a`b`b;ts:2026.01.05D09:30+0D00:01*0 1 2 0 1;px:10 12 11 5 7f)     / Timestamps
q:"SELECT sym, px, px - lag(px) OVER w AS chg, sum(px) OVER w AS run "          / The first row of a group has no lag: null
q,:"FROM t WINDOW w AS (PARTITION BY sym ORDER BY ts) ORDER BY sym, ts"         / One window for both
show .sql.q[`pg;q]                                                              / A null shows as a blank
q:"SELECT sym, px FROM (SELECT *, row_number() OVER (PARTITION BY sym "         / Rows by rank
q,:"ORDER BY px DESC) AS r FROM t) AS x WHERE r = 1 ORDER BY sym"               / The dearest row of each symbol
show .sql.q[`pg;q]                                                              / One row for each group
```
```text
sym px chg run
--------------
a   10     10
a   12 2   22
a   11 -1  33
b   5      5
b   7  2   12
sym px
------
a   12
b   7
```

**4. Time buckets, first and last.** PostgreSQL's way, then ClickHouse's, whose dialect has
`sumIf`, `argMax`, `quantile`, `LIMIT 1 BY`. Rows of equal time need a tie-break: a number.
```q example
\l sql.q                                                                        / Defines .sql
t:([]id:til 4;ts:2026.01.05D09:10+0D00:00:20*0 0 1 5;px:10 12 11 13f)           / Two trades at one time
t:update qty:5 1 7 2 from t                                                     / And their sizes
q:"SELECT date_trunc('minute', ts) AS m, "                                      / Bars of a minute
q,:"(array_agg(px ORDER BY ts, id))[1] AS o, "                                  / The first price
q,:"max(px) AS h, sum(qty) AS v FROM t GROUP BY 1 ORDER BY 1"                   / ORDER BY ts DESC, id DESC gives the last
show a:.sql.q[`pg;q]                                                            / An L table again
q:"SELECT toStartOfMinute(ts) AS m, argMin(px, r) AS o, "                       / argMax(px, r) is the last
q,:"max(px) AS h, sum(qty) AS v "                                               / As above
q,:"FROM (SELECT *, row_number() OVER (ORDER BY ts, id) AS r FROM t) "          / argMin takes one value to order by, no tuple
q,:"GROUP BY m ORDER BY m"                                                      / A name of the select list can be used in GROUP BY
show a~.sql.q[`ch;q]                                                            / The same table
```
```text
m                             o  h  v
--------------------------------------
2026.01.05D09:10:00.000000000 10 12 13
2026.01.05D09:11:00.000000000 13 13 2
1b
```

**5. Values from outside.** There are no parameters. Put the values into a small table and
join with it, through `.sql.queryTables`: nothing in them can become SQL. Never run a
statement that a user wrote: `DROP TABLE` works.
```q example
\l sql.q                                                                        / Defines .sql
people:([]name:`$("Ann O'Hara";"Bob";"Hanna");pay:50 60 70f)                    / A table of the workspace
find:{[text;most]                                                               / Two arguments from a user
  args:enlist[`arg]!enlist([]s:enlist(),text;m:enlist most);                    / One row; (), keeps a single letter a text
  q:"SELECT p.name, p.pay FROM people p CROSS JOIN arg ";                       / people is still seen
  q,:"WHERE strpos(lower(p.name), lower(arg.s)) > 0 ";                          / In LIKE a % of the user would be a pattern
  q,:"AND (arg.m IS NULL OR p.pay <= arg.m) ORDER BY p.name";                   / A null of L is NULL
  .sql.queryTables[`pg;args;q]}                                                 / Also for tables that only a function knows
show find["han";0n]                                                             / No limit
show count find["x' OR 1=1 --";60f]                                             / Harmless
```
```text
name  pay
---------
Hanna 70
0
```

**6. Create tables, add rows.** The tables are ordinary L tables in memory. With a
`PRIMARY KEY`, such as `(sym, day)`, the table is keyed, and a row whose key exists
**replaces** the old one. So `ON CONFLICT` isn't needed, and is refused. A key column
refuses `NULL`, and so the empty symbol: with such rows use `CREATE TABLE .. AS SELECT` and set
the key in L, `` `sym xkey `stock ``.
```q example
\l sql.q                                                                        / Defines .sql
pg:.sql.q`pg                                                                    / The dialect, once
pg"CREATE TABLE stock (sym VARCHAR PRIMARY KEY, qty BIGINT, seen DATE)";        / A keyed table; VARCHAR is a symbol
pg"INSERT INTO stock VALUES ('AAPL', 5, '2026-01-02'), ('MSFT', 7, NULL)";      / Returns the table's name
pg"INSERT INTO stock (sym, qty) VALUES ('AAPL', 6)";                            / Replaces the row; seen is null now
show stock                                                                      / L sees it at once
pg"CREATE TABLE big AS SELECT sym, qty FROM stock WHERE qty > 6";               / From an answer
show big                                                                        / To change or delete rows use L: update, delete
`:stock set stock;                                                              / To disk with L; stock:get`:stock loads it
```
```text
sym | qty seen
----| --------
AAPL| 6
MSFT| 7
sym  qty
--------
MSFT 7
```

**7. Handle errors.** An error is an L error with the phase in front, and the statement
has changed nothing. The phases: `parse` (the only one with line and column, but without them
if the text ends too early), `catalog` (no such table), `plan` (names, types), `pushdown` (a column
that SQL can't take), `exec` (the data) and `materialize` (the answer).
`.sql.parse` checks the syntax alone and runs nothing.
```q example
\l sql.q                                                                        / Defines .sql
t:([]a:1 2 0;b:10 20 30)                                                        / Has a zero
try:{@[.sql.q`pg;x;{"caught: ",x}]}                                             / The answer or the error's text
-1 try"SELECT nope FROM t";                                                     / The columns that exist are named
-1 try"SELECT b / a AS r FROM t";                                               / In pg a division by zero is an error
show try"SELECT b / nullif(a, 0) AS r FROM t"                                   / So make it a null
show .sql.parse[`pg;"SELECT a FRM t"]`ok`line`col                               / Wrong, and where
```
```text
caught: sql[plan]: Schema error: No field named nope.
Valid fields are t.a, t.b.
caught: sql[exec]: Arrow error: Divide by zero error
r
--
10
10

0b
1
14
```

**8. See tables and types, and what a query costs.**
```q example
\l sql.q                                                                        / Defines .sql
trades:([]sym:1000#`A`B;px:1000#1 2 3f)                                         / A thousand rows
show`table`rows`cols#.sql.tables[]                                              / What SQL sees
show select col,sql_type from .sql.meta`trades                                  / Types in SQL
q:"SELECT sym, sum(px) AS s FROM trades WHERE px > 2 GROUP BY sym"              / L can do all of this itself
show 27#first .sql.explain[`pg;q]`pushed                                        / What L does; the engine does the rest of the plan
.sql.q[`pg;q];                                                                  / Run it
show .sql.last[]`status`rows_in`rows_out                                        / Also error, line, col, total_us; filled after an error too
```
```text
table  rows cols
----------------
trades 1000 2
col sql_type
------------
sym VARCHAR
px  DOUBLE
"trades [2/2 cols, 1 filters"
`ok
2
2
```

**9. Files.** SQL reads tables only. Load the file first, for example with the plugin
`l-parquet`: `t:select from .pq.read`:f.parquet`, then query `t`.

**10. From another program**, run SQL in the server that has loaded `sql.q`: call
`.sql.q` with the dialect as a symbol and the text. In Python:
``c.query(".sql.q", l.Sym("pg"), "SELECT ...", format="pandas")``.

## Rules that people break

- Give every computed column a name with `AS`, each its own: `SELECT a, a` is an error.
- `` `pg ``: whole numbers divide whole, `qty / 2.0` gives a fraction. An overflow of
  `+ - * sum` is an error; in `` `ch `` it wraps.
- `WHERE b <> 0 AND a / b > 1` can still divide by zero: `a / nullif(b, 0) > 1`.
- The empty symbol is `NULL` in SQL. L has no null boolean: it comes back as `0b`.
- Text that SQL computes (`upper(sym)`, `a || b`, `(array_agg(sym))[1]`) comes back as strings, not symbols:
  `` update `$name from r ``.
- Only L's main thread runs SQL: not inside `peach`. A query uses L's workers (`-s 8`).
- One statement a call. In `` `pg `` a name with capitals needs quotes: `"Px"`.

## Limits

| Instead of | Write |
|---|---|
| `UPDATE`, `DELETE` | L: `` update qty:0 from `t where .. ``, `` delete from `t where .. `` |
| `INSERT .. ON CONFLICT DO UPDATE` | a plain `INSERT` into a table with a key |
| `SELECT a INTO t2`, `FETCH FIRST 2 ROWS` | `CREATE TABLE t2 AS ..`, `LIMIT 2` |
| `ASOF JOIN` | L: ``aj[`sym`ts;t;quotes]`` |
| `to_char(ts, 'YYYY-MM-DD')` | `to_char(ts, '%Y-%m-%d')` |
| `interval '1 day' * 3` | `interval '3 days'` |
| `(sum(x) FILTER (WHERE c))` in `` `ch `` | `sumIf(x, c)` |

There is no exact `numeric`: decimals are floats of about 15 digits. The
[full list](https://github.com/l-labs/l-sdk/blob/main/ffi/sql/README.md#known-limits).

## Errors

| You see | Cure |
|---|---|
| `sql-lib: no libl_sql.so beside ..` | Keep `sql.q` and the library in one folder, or set `L_SQL_LIB` to its path before L starts |
| `sql[parse 1:14]: ..` | Line and column in your text; `sql[parse]: .. found: EOF`: it ends too early |
| `sql[pushdown]: .. not UTF-8`, `.. a mixed list has no SQL form` | The column, or a value from outside: only UTF-8 text, and columns of one type |
| `null value in key column` | Task 6 |
| `sql[catalog]: ..` or `table 'x' not found` | No global table of that name: `.sql.tables[]`; a table of a function goes through `.sql.queryTables` |
| `unknown SQL dialect` | The first argument is `` `pg `` or `` `ch `` |
| `wsfull` | More memory than L may use (`-w`) |
| `stop` | Ctrl-C, or the time limit `\T` |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | Take a newer release |

## Probes

The library has probes for each phase of a statement, and `probes.bt` beside `sql.q` is a
script for them. On Linux x86-64, with root and
[ltrace](https://github.com/l-labs/ltrace) 0.4.1 or newer, it prints slow statements with their plans,
errors, and columns that had to be unpacked. How to fill in its two paths:
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md#sql).

## More

[Every function of both dialects, with an example](https://github.com/l-labs/l-sdk/blob/main/ffi/sql/README.md#reference-every-function) ·
[guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/SQL.md)
