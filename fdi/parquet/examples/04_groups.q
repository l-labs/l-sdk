/ 04_groups.q: footers, row groups, several files and a splayed table.
/ Run it from any folder: l examples/04_groups.q -q
/ It loads pq.q from the folder above, and pq.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

p:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse p)?"/")_p),"../pq.q"                                   / Relative to the script, not to where L was started
show all value .pq.has[]                                                        / Has the library every call? The first .pq name loads it
/> 1b
d:first system"mktemp -d"                                                       / Two files and a splayed table go here
p:{hsym`$d,"/",string[x],".parquet"}                                            / Turns `a and `b into file names
t:([]id:til 6;px:10 11 12 13 14 15f)                                            / Six rows are easy to follow by eye
.pq.write[t;(p`a;(enlist`rg)!enlist 2)];                                        / In three groups of two rows
o:`rg`codec`level`dict`stats!(3;`gzip;9;0b;0b)                                  / Two groups, packed hard, no dictionaries, no min and max
.pq.write[update id+6 from t;(p`b;o)];                                          / id goes on at 6, so the files do not overlap

/ The footer says what a file holds; no column is read.
m:.pq.meta p`a                                                                  / A dictionary
show m`cols                                                                     / In the order of the file
/> `id`px
show m`types                                                                    / The types of L, a letter each
/> "jf"
show m`rows                                                                     / The sum of the groups below
/> 6
show m`rg                                                                       / Two rows each, as asked for above
/> 2 2 2
show first m`stats                                                              / For id: smallest, largest and count of nulls by group
/> min | 0 2 4
/> max | 1 3 5
/> null| 0 0 0

/ Read some groups: from the first number up to, but not including, the second.
show .pq.rg[p`a;`id`px;1;3]                                                     / Groups 1 and 2
/> id px
/> -----
/> 2  12
/> 3  13
/> 4  14
/> 5  15
show count .pq.rg[p`a;();0;1]                                                   / () asks for every column
/> 2

/ Several files are one table, in the order that you give.
r:.pq.read p each`b`a                                                           / b comes first
show exec id from r                                                             / Reads the column id of both
/> 6 7 8 9 10 11 0 1 2 3 4 5
show .pq.stat[]`srcs`cols                                                       / One source is known, one column is in memory
/> 1 1
.pq.clear[]                                                                     / Forget the columns; r stays usable
show .pq.stat[]`srcs`cols                                                       / The source is still known
/> 1 0

/ Tables larger than the budget are read group by group; others are read at once.
.pq.st0[]                                                                       / Set the counters to zero
.pq.budget:100                                                                  / Bytes; far too few for the columns id and px
show select sum px from r where id<2                                            / Groups that cannot hold such an id are skipped
/> px
/> --
/> 21
show .pq.stat[][`st]`rg_read`rg_pruned                                          / Groups read and skipped
/> 3 2
.pq.budget:0                                                                    / Back to an eighth of the memory

/ A splayed table of L from a file, one group at a time.
show .pq.stream[p`a;hsym`$d,"/tab"]                                             / How many rows were written
/> 6
show get[hsym`$d,"/tab/"]`px                                                    / One of its columns
/> 10 11 12 13 14 15f
show .[.pq.stream;(p`a;hsym`$d);{"refused"}]                                    / A folder with other files is left alone
/> "refused"
system"rm -r ",d;                                                               / Also the splayed table
exit 0                                                                          / End here, or L would wait for input
