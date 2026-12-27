/ 05_tables.q: tables without a global name, plans, and what SQL knows of a table.
/ Run it in this folder: l 05_tables.q -q
/ A line that begins with /> is what the statement above it prints.

\l ../sql.q                                                                     / Its functions run on tables of this workspace
trades:([]sym:`g#`A`B`A;px:10 20 30f)                                           / A table of L, with an index on sym

/ .sql.q is short for .sql.query. Both see the tables of the workspace.
q:"SELECT sum(px) AS total FROM trades"                                         / Used twice below
show .sql.query[`pg;q]~.sql.q[`pg;q]                                            / The same answer
/> 1b

/ A table inside a function has no global name: hand it over in a dictionary.
f:{[t]                                                                          / t is known here only
  s:"SELECT x.sym, x.n, t.px FROM x JOIN trades t ON x.sym = t.sym ";           / x is its name in SQL
  .sql.queryTables[`pg;(enlist`x)!enlist t;s,"ORDER BY t.px"]}                  / trades is still seen
show f([]sym:`A`C;n:1 2)                                                        / C has no trade
/> sym n px
/> --------
/> A   1 10
/> A   1 30

/ A plan shows what will be done, and nothing runs.
q:"SELECT px FROM trades WHERE sym = 'A'"                                       / A filter that L can do itself
e:.sql.explain[`pg;q]                                                           / A dictionary
show key e                                                                      / What it tells
/> `dialect`normalized`rewrites`pushed`logical_plan`physical_plan
-1 first e`pushed;                                                              / What L does before SQL sees a row: here everything
/> trades [1/2 cols, 1 filters]: {[lTbl;lArg] ?[lTbl;enlist (=;`sym;(enlist lArg 0));0b;(enlist `px)!enlist `px]}
u:([]sym:`A`B;px:1 2f;qty:3 4)                                                  / Another table with the same columns and one more
e:.sql.explainTables[`pg;(enlist`trades)!enlist u;q]                            / The plan, with u in the place of trades
-1 first e`pushed;                                                              / SQL gets one column of three
/> trades [1/3 cols, 1 filters]: {[lTbl;lArg] ?[lTbl;enlist (=;`sym;(enlist lArg 0));0b;(enlist `px)!enlist `px]}

/ What SQL sees.
show .sql.tables[]                                                              / Tables and views
/> table  kind      rows cols keys
/> -------------------------------
/> trades in_memory 3    2    0
/> u      in_memory 2    3    0
show .sql.meta`trades                                                           / The columns and their types in SQL
/> col l_type sql_type arrow_type              nullable is_key attr stored bridge
/> --------------------------------------------------------------------------------------
/> sym s      VARCHAR  Dictionary(Int32, Utf8) 1        0      g    0      dict_or_string
/> px  f      DOUBLE   Float64                 0        0           0      zero_copy
show`col`l_type`sql_type#.sql.meta([]a:1 2;b:01b)                               / Also of a table without a name
/> col l_type sql_type
/> -------------------
/> a   j      BIGINT
/> b   b      BOOLEAN
exit 0                                                                          / Nothing was stored on disk
