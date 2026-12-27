/ 02_folder.q: query several Native files as one table.
/ Run it from any folder: l examples/02_folder.q -q
/ It loads ch.q from the folder above, and ch.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

f:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse f)?"/")_f),"../ch.q"                                   / Relative to the script, not to where L was started
d:first system"mktemp -d"                                                       / The pattern below must match our files only
p:{hsym`$d,"/day",string[x],".native"}                                          / day1.native, day2.native and so on
w:{.ch.write[([]day:3#2025.12.31+x;sym:`A`B`C;qty:x*1 2 3);p x]}                / x is the number of the day
w each 1 2 3;                                                                   / Three files with the same columns

t:.ch.read d,"/day*.native"                                                     / All files that match, in the order of their names
show count t                                                                    / Three rows each
/> 9
show select from t where day within 2026.01.02 2026.01.03,qty>3                 / Rows of the second and the third file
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
u:.ch.read p each 3 1                                                           / A list of files keeps the order you give
show exec distinct day from u                                                   / The third day first
/> 2026.01.03 2026.01.01
w 4;                                                                            / One more file for the pattern
show count .ch.read d,"/day*.native"                                            / A new read looks at the folder again
/> 12
.ch.write[([]day:1#2026.01.05;sym:1#`A;qty:1#1i);p 5];                          / qty is an int here, and a long in the others
e:@[.ch.read;d,"/day*.native";{x}]                                              / Every file must have the same columns and types
show(e like"ch_meta: schema*";e like"*/day5.native")                            / The error names the file that differs
/> 11b
system"rm -r ",d;                                                               / t reads its files on demand, so not before this
exit 0                                                                          / Status 0 tells the shell that all went well
