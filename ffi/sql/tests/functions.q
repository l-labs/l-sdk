/ functions.q: run the statements of statements.txt and print each answer.
/ functions.py writes that file and tables.q, and reads what is printed.
/ A line holds a dialect, a tab and a statement.  An answer is the text that
/ -3! makes of the first column; of its value alone if there is one row.

\l sql.q                                                                        / the plugin under test
\l tables.q                                                                     / the tables that the reference names
val:{v:first value flip 0!.sql.q[`$x 0;x 1];$[1=count v;first v;v]}             / x: dialect and statement
one:{@['[-3!;val];x;{"'",x}]}                                                   / an error is shown with a quote before it
out:{-1 ssr[one"\t"vs x;"\n";" "];}                                             / one line for each statement, whatever it says
out each read0`:statements.txt;                                                 / in the order of the file
-1"functions of the engine:";                                                   / the second part of the output
f:.sql.q[`pg;"SHOW FUNCTIONS"]                                                  / every function that a session has
-1 distinct f`function_name;                                                    / as text, one on a line
exit 0                                                                          / no prompt
