/ 01_read.q: read one Parquet file, whole or in part.
/ Run it from any folder: l examples/01_read.q -q
/ It loads pq.q from the folder above, and pq.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

p:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse p)?"/")_p),"../pq.q"                                   / Relative to the script, not to where L was started
d:first system"mktemp -d"                                                       / mktemp gives a new name, so nothing is overwritten
f:hsym`$d,"/trades.parquet"                                                     / The verbs of .pq take a path as a file symbol
.pq.write[([]sym:`IBM`MSFT`IBM`AAPL;qty:10 30 20 5;px:140 420 141 185f);f];     / Four rows to read back

t:.pq.read f                                                                    / Reads the footer only: columns come when they are used
show count t                                                                    / From the footer
/> 4
show select sym,px from t where qty>8                                           / Reads qty to choose the rows, then sym and px
/> sym  px
/> --------
/> IBM  140
/> MSFT 420
/> IBM  141
show select sum qty by sym from t                                               / Grouped like any table of L
/> sym | qty
/> ----| ---
/> AAPL| 5
/> IBM | 30
/> MSFT| 30
m:.Q.pqm t                                                                      / Every column in memory: the file isn't needed any more
system"rm -r ",d;                                                               / m no longer needs the file
show exec max px from m                                                         / It is all in memory: the maximum is right
/> 420f
exit 0                                                                          / A script does not end L by itself
