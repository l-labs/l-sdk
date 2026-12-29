/ test_ch_plan.q: every place the planner could change an answer. The queries are
/ in plan.txt, with what each must do; here are the tables they run on, the
/ globals they name, and what the counters must say about pruning.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, eq, bud and .ch
system"l ",dir,"part.q"                                                         / .mtw.tab writes a MergeTree table from tables in memory
tb:{[nm;k;g;fin;ps].ch.read .mtw.tab[D;nm;k;g;fin;ps]}                          / write one and open it: name, key, rows a granule, end key, parts

/ ── the tables ────────────────────────────────────────────────────────────────
n:2000                                                                          / rows a part
mk:{[o]`k`d xasc([]k:"i"$o+asc n?40;d:2013.07.01+n?5;                           / the key: 40 values from o, five days
 j:n?(1 2 3 0N);f:n?(1.5 -2.5 0n 0w);s:n?`a`bb``ccc;                            / nulls, a NaN, an infinity, the empty symbol
 v:"i"$o+til n;x:n?5;e:n?10;b:n?5;i__:n?5;g:n?100.0)}                           / i__: once a name of the planner's own
p1:mk 0;p2:mk 20;tw:p1,p2;.mtw.nul:`j                                           / two parts whose keys overlap
lz:tb[`p2;`k`d;64;0b;(p1;p2)];ee:.ch.S .ch.src lz                               / no end key: the last granule of a part has no bounds
SB:15000 3000j                                                                  / two small budgets, under the bytes of one column
T["4000 rows in 64 granules";(4000=count lz)&64=count ee`rg]                    / what the rest relies on
T["one column is over the first small budget";SB[0]<sum .ch.pb[ee;`k]]          / or no query would run in parts
T["the first granule has bounds, a part's last one none";                       / so both ways are tried
 01b~null ee[`stats;0;`max]0 31]                                                / the greatest key of granules 0 and 31
T["the table read is the table written";eq[tw;.Q.pqm lz]]                       / without this no later row means anything
fk:nt`f xasc([]f:(100#0n),(50#-0w),(asc 300?100.0),50#0w;v:"i"$til 500)         / a float key: NaN sorts first
lzf:tb[`fk;1#`f;16;1b;enlist fk]                                                / every granule has bounds here
nm:nt([]k:"i"$asc 256?20;x:256?5;e:256?5;c:256?5;b:256?5;a:256?5;               / the names the planner's lambdas use...
 n:256?5;g:256?5;t:256?5;i:"i"$1000+til 256)                                    / ...and a column i, which the row number hides
lzn:tb[`nm;1#`k;16;0b;enlist nm]                                                / one part
td:nt([]k:"i"$asc 512?20;d:2012.12.30+512?600;v:"i"$512?28)                     / d has the parts d.year, d.month and d.dd
td:td,'flip(`$("d.year";"d.zz";"v.x"))!(512?9i;512?9i;512?5i)                   / a stored d.year loses to the part; v.x is no part, so it is read
lzd:tb[`td;1#`k;16;0b;enlist td]                                                / the dots are in the file's names too
T["the other three are read as written";all eq .'((fk;nt .Q.pqm lzf);           / attributes apart
 (nm;nt .Q.pqm lzn);(td;nt .Q.pqm lzd))]                                        / each against its twin
T["a one-part table's leading key arrives parted, no other column";             / what the server promises of its order
 (`p,9#`)~attr each value flip .Q.pqm lzn]                                      / and nothing of the other columns

/ ── the globals and views the queries name ────────────────────────────────────
GA:7;G1:enlist 3;G3:1 2 3;GV:4000#1 2;GW:100 2100;GF:2.5                        / an atom, one item, three, one a row, two bounds, a float
GB:1b;GN:0b;GI:1 4;DI:`a`b!1 4                                                  / two booleans, a set, a dictionary
VA::GA+0                                                                        / a view that is an atom
VW::G3+0                                                                        / three items
VV::GV+0                                                                        / an item a row
VS::exec count i from lz where s=`bb                                            / one with a lazy select of its own
VQ::0<exec count i from lz where s=`a                                           / and one that is a condition
FS:{sums x};FO:{x+1}                                                            / a function of a whole column, and of one row
sym:`a`bb`ccc;EA:`sym$`bb;EV:`sym$`bb`a                                         / an enumerated atom and list
h.foo:1 2 3i;h.bar:2                                                            / a namespace h beside no column h
GX:`k`x`v`s`c`w!(5;0;3i;`bb;2;1 2)                                              / globals named like columns: the columns win where a table has them
set'[key GX;value GX];                                                          / x is 0: a table without column x reads that

/ ── the queries ───────────────────────────────────────────────────────────────
/ q with @ replaced by table t: (1b;the answer's bytes) or (0b;the error)
run:{[q;t]fresh[];@[{(1b;-8!ua value x)};ssr[q;"@";t];{(0b;x)}]}                / cold: a warm cache prunes nothing; attributes apart
no:(0b;"ch-toolarge")                                                           / a refusal
say:{200 sublist$[x 0;-3!-9!x 1;"'",x 1]}                                       / an answer as text
near:{$[x[0]&y 0;all raze{$[x~y;1b;1e-12>abs(x-y)%1|abs y]}'[                   / equal but for the last bits: 1e-12 of the value
 raze value flip 0!-9!x 1;raze value flip 0!-9!y 1];0b]}                        / number by number
chk:{[nm;ok;a;b]T[nm,$[ok;"";"\n     got  ",say[a],"\n     want ",say b];       / both answers when they differ
 ok]}                                                                           / nothing more when they agree
refu:0;ans:0                                                                    / how often a small budget refused, and answered
one:{[t;l]m:l 0;q:2_l;a:run[q;t 0];b:run[q;t 1];chk[q;a~b;a;b];                 / in the budget: always as in memory
 s:{[q;t;b]bud[b;run q;t]}[q;t 0]each SB;r:s~\:no;                              / in parts, twice
 refu+:sum r;ans+:sum not r;w:r|$[m="~";near[;b]each s;s~\:b];                  / right or refused...
 if[m="+";w[0]&:not r 0];if[m="-";w[0]&:r 0];                                   / ...and the first budget has to do as the line says
 {[q;b;w;s;z]chk["[budget ",string[z],"] ",q;w;s;b]}[q;b]'[w;s;SB];}            / a row each
tn:("lz";"tw")                                                                  / the tables in use, by name
{$[x like"% *";tn::" "vs 2_x;(0=count x)|x like"#*";;one[tn;x]]}each            / a line names tables, is a remark, or is a query
 read0 hsym`$dir,"plan.txt";                                                    / the file, line by line
T["the small budgets answered ",string[ans]," and refused ",string refu;        / both are printed when it fails
 ans>refu]                                                                      / a planner that refuses everything is no planner

/ ── what is read ──────────────────────────────────────────────────────────────
pr:{[q]fresh[];value q;.ch.st`rg_pruned}                                        / granules that query q left out, in the budget
{T["prunes: ",x;0<pr x]}each("select w:sum v*x from lz where k=40i";            / a plain column of the key
 "select w:sum 0.5*v+x from lz where k=40i";                                    / an expression in the select list
 "select w:0.5*i__+e from lz where k=40i";                                      / a name like i
 "select n:count i,sum v by d from lz where k=40i";                             / counting rows is not asking which
 "select count i from lz where k=40i";                                          / nor is it alone
 "select from lz where k=40i,1b";"select from lz where k=40i,x<GA";             / beside a clause that always holds, or a global atom
 "select from lz where k in 40 41i");                                           / a set
{T["does not prune: ",x;0=pr x]}each(                                           / or the answer would change
 "select n:count where i>3000 from lz where k>50i";                             / the row number is the table's
 "select w:0.5*v+i from lz where k=59i";                                        / also inside an expression
 "select from lz where v=max v,k=40i";                                          / the largest of the whole table, not of what is left
 "select from lz where{x>5}[k]";"select from lz where{x=y}[k;40i]");            / a user's function is not looked into
/ a long expression is one folded node, and a narrow console once cut its text
cw:system"c";system"c 10 30"                                                    / so narrow that the last name is cut off
LE:"select w:0.5*v+x+e+b+j+g+@ from lz where k=59i"                             / seven names, the last one open
T["narrow console: i at the end is seen";0=pr ssr[LE;"@";"i"]]                  / or rows would get wrong numbers
T["narrow console: no i, so it prunes";0<pr ssr[LE;"@";"x"]]                    / and nothing is taken for one
system"c "," "sv string cw;                                                     / as it was

/ ── where a query runs ────────────────────────────────────────────────────────
QW:{-8!select sum v by s from x where k<9i}                                     / the same query for both tables
r:.Q.pqm lz;T["in a worker, on columns already read";                           / two workers
 all QW[tw]~/:{QW lz}peach 0 0]                                                 / it writes no global there
.ch.clear[];if[1<abs system"s";T["in a worker, on columns not read: 'noupdate"; / only the main thread can keep them; without a second thread it is the main one
 all`noupdate=`$@[{QW lz};;{x}]peach 0 0]]                                      / the guide's word, not the library's
system"d .nsx";lim:9i;q2:{select sum v by s from x where k<lim};system"d ."     / lim is a name of this namespace alone
q1:{select sum v by s from x where k<.nsx.lim}                                  / the same limit, spelled in full
T["a global of a namespace, in full";eq . q1 each(lz;tw)]                       / the root's names are not enough
q3:{[f;x]@[f;x;{x}]}[.nsx.q2]                                                   / by its short name, or the error
T["...by its short name: as memory answers";(~). q3 each(lz;tw)]                / the hook runs in a namespace of its own
r:bud[SB 0;q3;lz];T["...and in parts: ",40 sublist -3!r;                        / nothing of the plugin's may answer to lim
 (r~"ch-toolarge")|eq[r;q3 tw]]                                                 / right or refused

/ ── a string mode makes its own source ────────────────────────────────────────
h:hsym`$4_string .ch.src lz                                                     / the table's directory
t1:.ch.read h;y:type exec s from t1 where k=0i                                  / a plain table, and a column of it in the cache
sm:{.ch.read(h;(1#`strings)!enlist x)};t2:sm`s                                  / the same path with column s as strings
T["the table already held keeps its symbols";                                   / before and after
 11 11h~y,type exec s from t1 where k=0i]                                       / its columns were not dropped or changed
T["the string table has the symbols' text";eq[string exec s from tw;            / row for row
 exec s from t2]]                                                               / a list of texts
T["a plain read afterwards is plain";11h=type exec s from .ch.read h]           / the mode is not the path's
T["one path in one mode is one source";(.ch.src t2)~.ch.src sm`s]               / no second cache
T["...and another mode another";not(.ch.src t2)~.ch.src sm 1b]                  / 1b: every symbol column

/ ── what L has no column for, and columns only L has ──────────────────────────
.mtw.tn["i"]:"Array(Int32)"                                                     / a type L cannot hold...
ha:.mtw.tab[D;`arr;1#`k;16;1b;enlist([]k:til 32;a:"i"$til 32)]                  / ...in column a
.mtw.tn["i"]:"Int32"                                                            / as before
T["the error names the type and the call that still reads: ",-3!r;              / nothing is left out in silence
 has[r:@[.ch.read;ha;{x}];("nyi";"Array";".ch.raw.read")]]                      / three words of it
T["...which reads the other column";(til 32)~                                   / as it says
 @[{(.ch.raw.read(.ch.files x;enlist`k))`k};ha;{x}]]                            / without a word about a
et:([]k:til 9;s:9#EV);.ch.write[et;F"en.native"];                               / an enumerated column
T["an enumerated column is written as its symbols";                             / the file knows no sym list
 eq[na et`s;na exec s from .ch.read F"en.native"]]                              / so they come back plain
kt:([id:`a`b`c]w:1 2 3);lt:([]k:til 9;l:`kt$9#`c`a)                             / a column linked to a keyed table: row numbers inside
r:@[{.ch.write[x;F"ln.native"];.Q.pqm .ch.read F"ln.native"};lt;{x}]            / written and read
T["a linked column: its keys or an error, never row numbers: ",                 / what the numbers mean stays behind
 40 sublist -3!r;$[10h=type r;1b;eq[9#`c`a;na r`l]]]                            / an answer has to be the keys
fin"CHPLAN"                                                                     / every row of plan.txt as marked
