/ 02_join_dates.q: join two tables and keep the rows of one month.
/ Run it in this folder: l 02_join_dates.q -q
/ A line that begins with /> is what the statement above it prints.

\l ../sql.q                                                                     / Finds its library by itself
clients:([]id:1 2 3;name:`Ada`Ben`Cleo)                                         / One row a client
orders:([]client:1 2 1 3 1;day:2026.01.05 2026.01.31 2026.02.01 2026.01.09 0Nd; / Five orders
  amount:10 20 30 40 50f)                                                       / The last one has no date yet

q:"SELECT c.name, count(*) AS n, sum(o.amount) AS total FROM orders o "         / A count and a sum for each name
q,:"JOIN clients c ON c.id = o.client "                                         / Which rows belong together
q,:"WHERE o.day >= DATE '2026-01-01' AND o.day < DATE '2026-02-01' "            / January
q,:"GROUP BY c.name ORDER BY c.name"                                            / Without ORDER BY no order is promised
show .sql.q[`pg;q]                                                              / The order without a date is in no month
/> name n total
/> ------------
/> Ada  1 10
/> Ben  1 20
/> Cleo 1 40

/ A LEFT JOIN keeps a client without an order in February; its sum is null.
q:"SELECT c.name, sum(o.amount) AS total FROM clients c "                       / Every client
q,:"LEFT JOIN orders o ON c.id = o.client AND o.day >= DATE '2026-02-01' "      / Or none
q,:"GROUP BY c.name ORDER BY c.name"                                            / One row a client
show .sql.q[`pg;q]                                                              / Ben and Cleo have no order there
/> name total
/> ----------
/> Ada  30
/> Ben
/> Cleo
exit 0                                                                          / Close L instead of waiting for input
