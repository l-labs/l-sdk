# Query L tables with SQL

Use the [SQL plugin](../../ffi/sql/README.md) to query L tables in
PostgreSQL's or ClickHouse's SQL, and to make tables and add rows. The
data stays in L: SQL reads the tables of your workspace, and an answer
is an L table. This example joins two tables, adds a row and catches an
error.

## Contents

- [Install the plugin](#install-the-plugin)
- [Query, write and catch an error](#query-write-and-catch-an-error)
- [Choose a dialect](#choose-a-dialect)
- [Know these rules](#know-these-rules)
- [Reference: every name of `.sql`](#reference-every-name-of-sql)
- [More](#more)

## Install the plugin

[Set up the plugin](../../ffi/sql/SETUP.md): download one archive, unpack it and
start L in its folder. There is nothing to build. The commands of this page run
there.

## Query, write and catch an error

```sh
cat > first.q <<'Q'                                                             # Keep the L symbols literal
\l sql.q                                                                        / The functions .sql.*
clients:([]id:1 2;name:`Ada`Ben)                                                / One row a client
orders:([]client:1 2 1;day:2026.01.05 2026.01.31 2026.02.01;amount:10 20 30)    / Three orders
pg:.sql.q`pg                                                                    / PostgreSQL's dialect
q:"SELECT c.name, o.amount FROM orders o JOIN clients c ON c.id = o.client "    / Join the two
q,:"WHERE o.day < DATE '2026-02-01' ORDER BY o.day"                             / January, in order
show pg q                                                                       / A table of L
pg"INSERT INTO orders VALUES (2, '2026-02-03', 40)";                            / Add a row
show select sum amount by client from orders                                    / L sees it at once
-1 @[pg;"SELECT amount / 0 FROM orders";{"caught: ",x}];                        / An error is an L error
Q
../l first.q -q < /dev/null                                                     # Run the script in quiet mode
```

Expect this.

```text
name amount
-----------
Ada  10
Ben  20
client| amount
------| ------
1     | 40
2     | 60
caught: sql[exec]: Arrow error: Divide by zero error
```

If you see `sql-lib: no libl_sql.so beside`, the two files lie in
different folders: move them together, or set `L_SQL_LIB` to the
library's path before you start L. The library's name ends in `.so`, on macOS
too.

## Choose a dialect

A function that takes text takes the dialect first: `` `pg `` for PostgreSQL and
`` `ch `` for ClickHouse. The same words can mean different things in the
two, for example `7 / 2` is 3 in PostgreSQL and 3.5 in ClickHouse.

| Function | What it does |
|---|---|
| ``.sql.q[`pg;text]`` | Runs a statement and gives its answer |
| ``.sql.queryTables[`pg;d;text]`` | The same, on the tables of the dictionary `d`: for tables that have no global name |
| ``.sql.explain[`pg;text]`` | Shows the plan and runs nothing |
| ``.sql.parse[`pg;text]`` | Reads the statement and touches no table |
| `.sql.tables[]` | Lists the tables and views that SQL sees |
| ``.sql.meta`trades`` | Shows a table's columns and their types in SQL |
| `.sql.last[]` | Reports the last statement: its status, rows and the time of each phase |
| `.sql.stat[]` | Adds up all statements since the start or the last `.sql.reset[]` |
| `.sql.profile[f]` | Runs `f[]` and returns its answer and its times |

`.sql.q` is short for `.sql.query`, and `.sql.explainTables` is
`.sql.explain` on the tables of a dictionary. Set `.sql.trace:1b` to keep
the last `.sql.histMax` statements in the table `.sql.history`.

Every SQL function of both dialects has an entry with an example in the
plugin's [README](../../ffi/sql/README.md#reference-every-function), and
`SHOW FUNCTIONS` lists them.

## Know these rules

* Without `ORDER BY` the order of the rows isn't promised.
* A null is a null of L. L has no null for booleans, so a null boolean
  comes back as `0b`.
* In PostgreSQL's dialect `+`, `-`, `*` and `sum` on whole numbers are an error
  when the result doesn't fit its type, and so is a division by zero. One case
  isn't checked: a sum used further, as in `sum(k) * 4`, can wrap. In
  ClickHouse's dialect integers of 64 bits wrap without an error.
* `PRIMARY KEY` makes a keyed table. A row whose key is there already
  replaces the old row.
* Give values from outside, such as what a user typed, as a table with
  `.sql.queryTables` and join or compare with it. There are no parameters.
  In a statement of your own making, double each `'` in a text, and in
  ClickHouse's dialect each `\` too.
* Text that SQL computes comes back as strings. A symbol column that goes
  through unchanged stays a symbol column.
* SQL reads and writes tables of L only. To read files, load them first,
  for example with the [Parquet plugin](Parquet.md).

## Reference: every name of `.sql`

`d` is the dialect, `` `pg `` or `` `ch ``, and `text` a string with one statement.

| Name | What it does and returns |
|---|---|
| `.sql.query[d;text]` | Runs a statement. A query returns a table. `INSERT` and `CREATE TABLE` return the name of the table as a symbol, `CREATE VIEW` and `DROP` a small table of names. |
| `.sql.q[d;text]` | Runs a statement: the short name of `.sql.query` |
| `.sql.queryTables[d;tables;text]` | Runs a statement over `tables`: a dictionary of names and tables, or one table, which SQL then sees as `t`, `tbl` and `data`. An `INSERT` into one of them returns the new table |
| `.sql.explain[d;text]` | The plan of a statement, which doesn't run |
| `.sql.explainTables[d;tables;text]` | The plan over `tables` |
| `.sql.parse[d;text]` | The statement as the dialect reads it. It looks up no table. |
| `.sql.tables[]` | A table of the tables and views that SQL sees |
| ``.sql.meta`name`` | A table of the columns of one table, with their SQL types |
| `.sql.last[]` | A dictionary about the last statement: status, rows and times in microseconds |
| `.sql.stat[]` | A dictionary of totals since the start or the last reset |
| `.sql.reset[]` | Sets the totals of `.sql.stat[]` to 0, empties the history and drops the views |
| `.sql.profile[f]` | Runs `f[]` with the trace on. Returns a dictionary: `result`, `profile` and `last` |
| `.sql.trace` | A boolean that you set: `1b` keeps a history, and shows each statement in `.dbg.profile[]` and to L's probe `mark`. `0b` at the start. The plugin's [own probes](Tracing.md#sql) don't need it |
| `.sql.histMax` | A number that you set: how many statements the history keeps, 256 at the start |
| `.sql.history` | A table with a row for each statement while the trace is on: time, dialect, rows, microseconds, status and text |

An answer is an L value of your own. An error is an L error, and the statement
has changed nothing. Its text is `sql[PHASE LINE:COL]: ..`, with four kinds of
exceptions: `wsfull` where memory runs out, `stop` after Ctrl-C or a time limit,
and texts of their own for a wrong argument and for a table that
`.sql.explain` or `.sql.meta` doesn't find. The README has the
[list](../../ffi/sql/README.md#errors). Only L's main thread may call these
functions.

**Since:** the first release, for all of them.

```q example
\l sql.q
trades:([]sym:`a`b`a;qty:10 20 30)
show .sql.query[`pg;"SELECT sum(qty) AS total FROM trades"]
show .sql.q[`ch;"SELECT count() AS n FROM trades WHERE qty > 15"]
small:([]x:1 2 3)
show .sql.queryTables[`pg;enlist[`s]!enlist small;"SELECT max(x) AS m FROM s"]
show 0<count .sql.explain[`pg;"SELECT * FROM trades"]
show 0<count .sql.explainTables[`pg;small;"SELECT * FROM t"]
show 0<count .sql.parse[`pg;"SELECT 1"]
show `trades in raze value flip .sql.tables[]
show count .sql.meta`trades
```

```text
total
-----
60
n
-
2
m
-
3
1b
1b
1b
1b
2
```

```q example
\l sql.q
.sql.reset[];
.sql.histMax:2
.sql.trace:1b
one:{.sql.q[`pg;"SELECT 1 AS x"]}
do[3;one[]];
show count .sql.history
.sql.trace:0b
r:.sql.profile one
show r`result
show .sql.last[]`status
show 99h=type .sql.stat[]
```

```text
2
x
-
1
`ok
1b
```

`sql.q` is a layer over six functions that `libl_sql` exports. You need them
only to use the library without it. Each takes one argument, and the facts
above hold for them too.

| Function | Argument | Used by |
|---|---|---|
| `sql_exec` | `(text;d;tables)`, with `::` for the global tables | `.sql.query`, `.sql.tables`, `.sql.meta` |
| `sql_explain` | `(text;d;tables)` | `.sql.explain` |
| `sql_parse` | `(text;d)` | `.sql.parse` |
| `sql_last` | `::` | `.sql.last` |
| `sql_stat` | `::` | `.sql.stat` |
| `sql_reset` | `::` | `.sql.reset` |

```q example
lib:`:./libl_sql
bind:{lib 2:(x;1)}
sql_exec:bind`sql_exec
sql_explain:bind`sql_explain
sql_parse:bind`sql_parse
sql_last:bind`sql_last
sql_stat:bind`sql_stat
sql_reset:bind`sql_reset
show sql_exec("SELECT 6*7 AS x";`pg;::)
show 0<count sql_explain("SELECT 1";`pg;::)
show 0<count sql_parse("SELECT 1";`pg)
show sql_last[::]`status
show 99h=type sql_stat[::]
sql_reset[::];
```

```text
x
--
42
1b
1b
`ok
1b
```

## More

The plugin's [README](../../ffi/sql/README.md) lists the types, the
functions, the statements and the known limits. More scripts, each with the output it
prints, are in [`ffi/sql/examples`](../../ffi/sql/examples).
