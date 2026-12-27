/ 03_write.q: write a table of L as a Parquet file, with and without options.
/ Run it from any folder: l examples/03_write.q -q
/ It loads pq.q from the folder above, and pq.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

p:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse p)?"/")_p),"../pq.q"                                   / Relative to the script, not to where L was started
d:first system"mktemp -d"                                                       / Both files go here, for one rm at the end
n:100000                                                                        / Enough rows to fill several groups
t:([]sym:n#`IBM`MSFT;qty:n#til 500;day:n#2026.01.05)                            / Repeated values are stored once
f:hsym`$d,"/plain.parquet"                                                      / To compare sizes with
.pq.write[t;f];                                                                 / With the defaults
g:hsym`$d,"/small.parquet"                                                      / A second file, for the options
.pq.write[t;(g;`codec`rg!(`zstd;40000))];                                       / Compressed, at most 40000 rows a group

show(.pq.meta g)`rg                                                             / How many rows each group holds
/> 40000 40000 20000
show(hcount g)<hcount f                                                         / Smaller on disk
/> 1b
show t~.Q.pqm .pq.read g                                                        / Options change the file, not the table
/> 1b
show .[.pq.write;(1!t;f);{"refused: ",x}]                                       / A keyed table has no Parquet form
/> "refused: pq_write: not a table"
system"rm -r ",d;                                                               / Example files need not stay
exit 0                                                                          / Back to the shell
