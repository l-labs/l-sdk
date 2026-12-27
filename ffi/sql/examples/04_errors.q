/ 04_errors.q: catch an error, and check a statement without running it.
/ Run it in this folder: l 04_errors.q -q
/ A line that begins with /> is what the statement above it prints.

\l ../sql.q                                                                     / Everything SQL lives in .sql
t:([]a:1 2 0;b:10 20 30)                                                        / A small table with a zero
try:{[s]@[.sql.q`pg;s;{"caught: ",x}]}                                          / The answer, or the error's text

-1 try"SELECT a FROM";                                                          / No SQL: a table should follow
/> caught: sql[parse]: sql parser error: Expected: identifier, found: EOF
-1 try"SELECT nope FROM t";                                                     / A column that isn't there
/> caught: sql[plan]: Schema error: No field named nope.
/> Valid fields are t.a, t.b.
-1 try"SELECT b / a FROM t";                                                    / Integers: a zero below is an error
/> caught: sql[exec]: Arrow error: Divide by zero error
show try"SELECT a, b FROM t WHERE a > 1"                                        / The next statement works as usual
/> a b
/> ----
/> 2 20

/ .sql.parse reads a statement and touches no table.
r:.sql.parse[`pg;"SELECT a FROM t WHERE b > 15"]                                / Good SQL
show r`ok`tables                                                                / It is good, and it wants the table t
/> 1b
/> ,`t
r:.sql.parse[`pg;"SELECT a FRM t WHERE"]                                        / Bad SQL: no error is raised
show r`ok`line`col                                                              / It is bad: where, by line and column
/> 0b
/> 1
/> 14
exit 0                                                                          / 0, although errors were caught above
