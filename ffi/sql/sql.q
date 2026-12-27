/ sql.q -- L's SQL interface (.sql) backed by libl_sql (Apache DataFusion).
/ Supports PostgreSQL (`pg) and ClickHouse (`ch) dialects, DDL/DML table
/ building, workspace metadata, zero-copy column lending, native L predicate
/ and aggregate pushdown, BPF USDT probes (lsql:*), and .dbg integration.

/ Everything below lives in .sql
\d .sql

dr:{$[count i:where x="/";(1+last i)#x;""]}                                     / the folder of a path, with its slash
exs:{-11h=type key hsym`$x}                                                     / is there such a file
pth:{s:$[-11h=type x;string x;10h=type x;x;'"sql-arg"];                         / a path may be a symbol or a string
 $[(count s)&":"=first s;1_s;s]}                                                / the colon of a file symbol is no part of it
selfdir:dr first -3#value{x}                                                    / This file's folder: a function knows the file it came from
/ Where libl_sql is: L_SQL_LIB, beside this file, or the build tree's bin
loc:{e:getenv`L_SQL_LIB;                                                        / what the user set
 if[count e;s:pth e;if[".so"~-3#s;s:-3_s];                                      / 2: wants the name without .so
  if[not exs s,".so";'"sql-lib: no ",s,".so (L_SQL_LIB)"];:s];                  / it must be there: a wrong setting is never passed over
 os:$[.z.o like"m*";"mac";"lin"]; sd:selfdir;                                   / the platform, and the folder of this file
 c:sd,/:("libl_sql";"libl_sql-",$[os~"mac";"mac-arm64";"lin-x86_64"];           / a release puts it beside this file, by either name
  os,"/libl_sql";"../../../bin/ffi/sql/",os,"/libl_sql");                       / or in a folder for the platform; last, a build tree
 h:c where exs each c,\:".so";                                                  / those that hold it
 if[not count h;                                                                / in none of the four places
  '"sql-lib: no libl_sql.so beside ",sd,"sql.q (or set L_SQL_LIB)"];            / say where it was looked for, and what to set
 first h}                                                                       / the first one wins

L:""                                                                            / the library in use, once it is known
lib:{$[count L;L;.sql.L:loc[]]}                                                 / look for it at the first call only
X:(0#`)!()                                                                      / the functions of the library that are bound so far

/ Bind sql_exec and sql_explain with arity -1 so L passes stored
/ (compressed) columns directly without eager decompression.
bnd:{p:hsym`$lib[];ar:$[x in`sql_exec`sql_explain;-1;1];                        / bind one by its name
 @[{x 2:y}[p];(x;ar);{'"sql-lib: ",L,".so: (use the plugin of ",                / a file that is no such library is said by name
  "this L's release) ",x}]}                                                     / what to do about it stands before L's reason, whose end L may cut
xp:{$[x in key X;X x;[.sql.X[x]:bnd x;X x]]}                                    / the bound function, bound at its first use

/ Normalize explicit table bindings passed to queryTables / explainTables:
/   - sym!tables dict  -> each key binds as that SQL table name (`a`b!(t1;t2))
/   - single table     -> bound under aliases `tbl, `data, and `t
/   - (::)             -> workspace globals & views only (used by query/explain)
/ Bound names shadow globals for that call; any other table in the SQL still
/ falls back to workspace globals and views.
normEnv:{                                                                       / x: what the caller gave as tables
 if[(::)~x;:x];                                                                 / nothing: the globals
 if[98h=type x;:`tbl`data`t!(x;x;x)];                                           / one table under three names
 if[99h=type x;                                                                 / a dictionary or a keyed table
  if[11h=type key x;:x];                                                        / names to tables: as it is
  if[98h=type key x;:`tbl`data`t!(x;x;x)]];                                     / a keyed table is one table
 '"sql-tables"}                                                                 / nothing else is accepted

/ ── Debugger & tracing state ───────────────────────────────────────────────
trace:0b                                                                        / 1b: keep a history and fire the marks of .dbg
histMax:256                                                                     / the statements that the history keeps
history:([]ts:`timestamp$();dialect:`symbol$();rows:`long$();                   / one row for each statement under trace
 total_us:`float$();status:`symbol$();sql:())                                   / its time, how it ended, and its text

rec:{[sql;ok]                                                                   / put a statement into the history; ok: it did not fail
 lastR:xp[`sql_last][::]; n:$[ok;lastR`rows_out;0];                             / a write answers a name, so its rows come from the report
 .dbg.probe[`.sql.rows;n];                                                      / show the count to a tracer
 row:([]ts:enlist .z.p;dialect:enlist lastR`dialect;rows:enlist n;              / when it ended, and what the report says of it
  total_us:enlist lastR`total_us;status:enlist lastR`status;sql:enlist sql);    / the text is the caller's own
 .sql.history:$[histMax<=count history;1_history;history],row;}                 / the oldest row leaves when it is full

run0:{[d;sql;env]                                                               / run a statement: dialect, text, tables
 if[not trace;:xp[`sql_exec](sql;d;env)];                                       / the usual way
 .dbg.probe[`.sql.sql;sql];                                                     / show the text to a tracer
 .dbg.tick`.sql.query;                                                          / the clock starts
 r:@[{[s;d;e](1b;xp[`sql_exec](s;d;e))}[sql;d];env;{[e](0b;e)}];                / (1b;answer) or (0b;error)
 .dbg.tock`.sql.query;                                                          / the clock stops, after an error too
 rec[sql;first r];                                                              / into the history
 $[first r;r 1;'r 1]}                                                           / the answer, or the error again

/ ── Public SQL API (`pg or `ch dialect) ────────────────────────────────────
/ Rank-2 entry points (query, q, explain) resolve workspace globals & views
/ automatically and preserve 1-arg dialect currying (e.g. pg:.sql.q`pg).
/ Rank-3 entry points (queryTables, explainTables) exist because L lambdas have
/ fixed rank and global lookup cannot see function-local variables, debugger
/ frame locals at l>), anonymous table expressions, or ad-hoc SQL aliases.
query:{[dialect;sql] run0[dialect;sql;::]}                                      / run over the globals
q:{[dialect;sql] query[dialect;sql]}                                            / the short name of query
queryTables:{[dialect;tbls;sql] run0[dialect;sql;normEnv tbls]}                 / run over tables that the caller gives
explain:{[dialect;sql] xp[`sql_explain](sql;dialect;::)}                        / the plan of a statement, which does not run
explainTables:{[dialect;tbls;sql] xp[`sql_explain](sql;dialect;normEnv tbls)}   / the same over given tables
stat:{[] xp[`sql_stat][::]}                                                     / the counters since the start or the last reset
reset:{[] .sql.history:0#history; xp[`sql_reset][::]}                           / history, counters and the last report; SQL's views are dropped too

/ Bind .q-reserved names (`parse, `meta, `tables, `last) via functional amend
@[`.sql;`parse`meta`tables`last;:;(                                             / four names that cannot be assigned directly
 {[dialect;sql] xp[`sql_parse](sql;dialect)};                                   / parse: how a statement is read
 {[tbl] xp[`sql_exec](`meta;tbl)};                                              / meta: the columns of a table and their SQL types
 {[] xp[`sql_exec](`tables;::)};                                                / tables: every table that SQL can see
 {[] xp[`sql_last][::]})];                                                      / last: the report of the last statement

/ Run f[] with .sql.trace enabled and return (.dbg.profile[]; .sql.last[])
profile:{[f]                                                                    / f: a function without arguments
 p0:trace;                                                                      / the setting to put back
 .sql.trace:1b;                                                                 / on while f runs
 r:@[{(1b;x[])};f;{(0b;x)}];                                                    / (1b;answer) or (0b;error)
 .sql.trace:p0;                                                                 / as it was
 if[not first r;'r 1];                                                          / the error of f
 `result`profile`last!(r 1;.dbg.profile[];.sql.last[])}                         / its answer, the marks and the last report

/ Back to the root
\d .
