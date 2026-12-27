/ 02_folder.q: query the files of a folder as one table.
/ Run it from any folder: l examples/02_folder.q -q
/ It loads pq.q from the folder above, and pq.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

p:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse p)?"/")_p),"../pq.q"                                   / Relative to the script, not to where L was started
d:first system"mktemp -d"                                                       / The pattern below must match our files only
p:{hsym`$d,"/day",string[x],".parquet"}                                         / day1.parquet, day2.parquet and so on
w:{.pq.write[([]day:3#2025.12.31+x;sym:`A`B`C;qty:x*1 2 3);p x]}                / x is the number of the day
w each 1 2 3;                                                                   / Three files with the same columns

t:.pq.read d,"/day*.parquet"                                                    / All files that match, in the order of their names
show count t                                                                    / Three rows each
/> 9
show select from t where day within 2026.01.02 2026.01.03,qty>3                 / The first day's file has no such row
/> day        sym qty
/> ------------------
/> 2026.01.02 B   4
/> 2026.01.02 C   6
/> 2026.01.03 B   6
/> 2026.01.03 C   9
show select sum qty by sym from t                                               / One sum over three files
/> sym| qty
/> ---| ---
/> A  | 6
/> B  | 12
/> C  | 18
system"rm -r ",d;                                                               / t reads its files on demand, so not before this
exit 0                                                                          / Status 0 tells the shell that all went well
