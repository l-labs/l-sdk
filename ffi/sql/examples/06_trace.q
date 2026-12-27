/ 06_trace.q: where the time of a statement goes, and a history of statements.
/ Run it in this folder: l 06_trace.q -q
/ A line that begins with /> is what the statement above it prints.
/ The times themselves differ from run to run, so this script does not print them.

\l ../sql.q                                                                     / Trace and history are off at first
t:([]sym:100000#`A`B`C`D;px:100000#1 2 3 4 5f)                                  / 100000 rows
q:"SELECT sym, sum(px) AS s FROM t WHERE px > 4 GROUP BY sym ORDER BY sym"      / One filter, one group key
pg:.sql.q`pg                                                                    / The dialect is given once

/ .sql.last tells about the last statement; its times are in microseconds.
.sql.reset[];                                                                   / Start at zero
pg q;                                                                           / The answer is not needed here
r:.sql.last[]                                                                   / One entry for each fact of the report
show k where(k:key r)like"*_us"                                                 / Its phases, and the total
/> `parse_us`pushdown_us`bridge_us`plan_us`exec_us`materialize_us`total_us
show`status`rows_in`rows_out`pushed_tables#r                                    / L filtered and grouped: SQL got four rows
/> status       | `ok
/> rows_in      | 4
/> rows_out     | 4
/> pushed_tables| ,`t

/ .sql.stat adds up all statements since the start or the last .sql.reset.
pg q;                                                                           / Once more
show`queries`errors`rows_out`pushed_aggs#.sql.stat[]                            / Two statements
/> queries    | 2
/> errors     | 0
/> rows_out   | 8
/> pushed_aggs| 2

/ With .sql.trace the statements go into the table .sql.history.
.sql.histMax:3                                                                  / Keep the last three; without this line, 256
.sql.trace:1b                                                                   / From here on
pg each("SELECT 1 AS a";"SELECT 2 AS a";"SELECT 3 AS a");                       / Three statements
@[pg;"SELECT nope FROM t";{}];                                                  / One that fails
.sql.trace:0b                                                                   / No more
show select status,rows,sql from .sql.history                                   / The oldest left
/> status rows sql
/> --------------------------------
/> ok     1    "SELECT 2 AS a"
/> ok     1    "SELECT 3 AS a"
/> plan   0    "SELECT nope FROM t"
show cols .sql.history                                                          / Also when, which dialect and how long
/> `ts`dialect`rows`total_us`status`sql

/ .sql.profile runs a function under trace and returns its times.
p:.sql.profile{pg q}                                                            / A function without arguments
show key p                                                                      / Its answer, the marks of .dbg and .sql.last[]
/> `result`profile`last
show p`result                                                                   / The answer
/> sym s
/> ---------
/> A   25000
/> B   25000
/> C   25000
/> D   25000
show select name,calls from p`profile                                           / Marks since the start: five statements
/> name       calls
/> ----------------
/> .sql.query 5
exit 0                                                                          / Leaves without saving the history
