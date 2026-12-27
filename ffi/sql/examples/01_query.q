/ 01_query.q: load the plugin and query a table of L with SQL.
/ Run it in this folder: l 01_query.q -q
/ The plugin's library is found beside sql.q, or where L_SQL_LIB says it is.
/ A line that begins with /> is what the statement above it prints.

\l ../sql.q                                                                     / Defines .sql.q and the rest
trades:([]sym:`AAPL`MSFT`AAPL;px:185.5 420 186.5;sz:100 50 20)                  / A table of L

/ The first argument names the dialect: `pg for PostgreSQL, `ch for ClickHouse.
q:"SELECT sym, sum(sz) AS vol FROM trades GROUP BY sym ORDER BY sym"            / One row for each symbol
show .sql.q[`pg;q]                                                              / The answer is a table of L
/> sym  vol
/> --------
/> AAPL 120
/> MSFT 50

/ ClickHouse's own functions, here a sum that takes the rows of one condition.
q:"SELECT sumIf(sz, px > 186) AS big, count() AS n FROM trades"                 / Without GROUP BY
show .sql.q[`ch;q]                                                              / So the answer has a single row
/> big n
/> -----
/> 70  3

/ An answer goes on in q like any other table.
r:.sql.q[`pg;"SELECT sym, px * sz AS val FROM trades"]                          / A column computed in SQL
show select sum val by sym from r                                               / Totalled in q
/> sym | val
/> ----| -----
/> AAPL| 22280
/> MSFT| 21000
exit 0                                                                          / The script is done: no prompt
