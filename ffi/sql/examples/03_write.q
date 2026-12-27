/ 03_write.q: make tables of L and add rows to them with SQL.
/ Run it in this folder: l 03_write.q -q
/ A line that begins with /> is what the statement above it prints.

\l ../sql.q                                                                     / The plugin itself is loaded by the first statement
pg:.sql.q`pg                                                                    / PostgreSQL's dialect from here on

/ A primary key makes a keyed table of L.
pg"CREATE TABLE stock (sym VARCHAR PRIMARY KEY, qty BIGINT, seen DATE)";        / No rows yet
pg"INSERT INTO stock VALUES ('AAPL', 5, '2026-01-02'), ('MSFT', 7, NULL)";      / Two rows
show stock                                                                      / An ordinary table of L: q sees it at once
/> sym | qty seen
/> ----| --------------
/> AAPL| 5   2026.01.02
/> MSFT| 7

/ A row whose key is there already replaces the old one.
pg"INSERT INTO stock (sym, qty) VALUES ('AAPL', 6)";                            / seen isn't named: null
show stock                                                                      / Still two rows
/> sym | qty seen
/> ----| --------
/> AAPL| 6
/> MSFT| 7

/ A table made from the answer of a query, and one of L filled by SQL.
pg"CREATE TABLE many AS SELECT sym, qty FROM stock WHERE qty > 6";              / A new table
log_:([]sym:0#`;qty:0#0)                                                        / Made in q, empty
pg"INSERT INTO log_ SELECT sym, qty FROM stock ORDER BY sym";                   / Filled in SQL
show many                                                                       / The one row above 6
/> sym  qty
/> --------
/> MSFT 7
show log_                                                                       / Both rows
/> sym  qty
/> --------
/> AAPL 6
/> MSFT 7
exit 0                                                                          / The tables were in memory only, so they go with L
