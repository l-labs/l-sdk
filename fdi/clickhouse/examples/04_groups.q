/ 04_groups.q: group and filter a file that is larger than the budget.
/ Run it from any folder: l examples/04_groups.q -q
/ It loads ch.q from the folder above, and ch.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

f:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse f)?"/")_f),"../ch.q"                                   / Relative to the script, not to where L was started
show all value .ch.has[]                                                        / Has the library every call?
/> 1b
f:hsym`$first system"mktemp"                                                    / One file is enough here
n:200000                                                                        / Rows of 24 bytes: 4.8 MB in memory
t:([]id:til n;sym:n#`A`B`C`D;px:n#1 2 3 4 5f)                                   / id grows, sym and px repeat
.ch.write[t;(f;enlist[`rg]!enlist 10000)];                                      / Twenty blocks
r:.ch.read f                                                                    / No column yet
q:{select n:count i,hi:max px,avg px by sym from x}                             / An aggregate that works part by part
show q r                                                                        / Within the budget: L reads the columns, then groups
/> sym| n     hi px
/> ---| -----------
/> A  | 50000 5  3
/> B  | 50000 5  3
/> C  | 50000 5  3
/> D  | 50000 5  3

/ With less memory the same query reads a few blocks at a time.
.ch.clear[]                                                                     / Forget the columns that the first query kept
.ch.budget:1000000                                                              / A megabyte: less than the columns need
show q[t]~q r                                                                   / The same answer as from memory
/> 1b
show select from r where id within 100000 100002                                / A filter goes in parts as well
/> id     sym px
/> -------------
/> 100000 A   1
/> 100001 B   2
/> 100002 C   3
show @[{select med px by sym from x};r;{"refused: ",x}]                         / A median needs all rows of a group at once
/> "refused: ch-toolarge"
.ch.budget:0                                                                    / Back to the default
show select med px by sym from r                                                / Now it fits
/> sym| px
/> ---| --
/> A  | 3
/> B  | 3
/> C  | 3
/> D  | 3
show .ch.stat[]`srcs`cols                                                       / One file is known, and two of its columns are kept
/> 1 2
.ch.st0[]                                                                       / Every counter back to zero
show any 0<value .ch.st                                                         / Nothing was read since
/> 0b
hdel f;                                                                         / No folder to remove, just the file
exit 0                                                                          / Nothing is left to do
