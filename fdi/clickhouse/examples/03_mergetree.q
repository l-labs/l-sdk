/ 03_mergetree.q: read a MergeTree table from its folder.
/ Run it from any folder: l examples/03_mergetree.q -q
/ It loads ch.q from the folder above, and ch.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

f:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse f)?"/")_f),"../ch.q"                                   / Relative to the script, not to where L was started
/ The folder server holds a small table that a ClickHouse server wrote: the
/ parts in data/d/t and the statement that made it in metadata/d/t.sql.

w:hsym`$((neg(reverse f)?"/")_f),"server/data/d/t"                              / The table's folder, not that of one part
t:.ch.read w                                                                    / Finds the parts and reads what they say of themselves
show count t                                                                    / Known without reading a column
/> 22
show meta t                                                                     / The types that L gives the columns
/> c | t f a
/> --| -----
/> a | i
/> s | s
/> ns| s
/> n | j
/> z | f
/> zs| s
/> d | d
/> e | s
/> f | s
/> l | s
/> ln| s
show select a,s,n,d,e from t where a within 5 7                                 / The key column a tells which granules can hold them
/> a s  n  d          e
/> --------------------
/> 5 v0    2024.03.04 y
/> 6 v1 60 2024.03.05 x
/> 7 v2 70 2024.03.06 y
show .ch.st`rg_read`rg_pruned                                                   / One granule of four rows was read, five were not
/> 1 5
show select n:count i,sum n by e from t                                         / Groups by the names of an Enum column
/> e| n  n1
/> -| -------
/> x| 11 1100
/> y| 11 550
show .ch.rg[w;`a`s;1;2]                                                         / The second granule: rows 4 to 7
/> a s
/> ----
/> 4 v4
/> 5 v0
/> 6 v1
/> 7 v2
exit 0                                                                          / Nothing was written, so nothing is removed
