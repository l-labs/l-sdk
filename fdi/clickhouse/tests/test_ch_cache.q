/ test_ch_cache.q: the column cache may forget a column, never change an answer:
/ under a small cap, across .ch.clear[], and when a file is replaced between the
/ plan of a query and its reads. Answers are compared with the table in memory.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / t.q, ch.q
system"l ",dir,"part.q"                                                         / .mtw.tab writes a MergeTree table from tables in memory
tb:{[nm;k;g;t].ch.read .mtw.tab[D;nm;enlist k;g;0b;enlist t]}                   / write one part and open it: name, key, rows a granule, table
same:{eq[nt 0!x;nt 0!y]}                                                        / the first granule column arrives parted: no matter here

/ ── 1. a budget that keeps three of eight columns ──────────────────────────────────
n:4000                                                                          / 32,000 bytes for a column of longs
tw:`k xasc([]k:"i"$asc n?60;j:n?100;f:n?10.0;s:n?`a`bb`ccc;v:"i"$til n;         / eight columns...
 x:n?5;e:n?10;g:n?1.0)                                                          / ...of several widths
lz:tb[`ev;`k;64;tw];.ch.budget:250000;cap:125000                                / the kept columns have half the budget
q:{"select ",string[x]," from @"}each cols tw                                   / no where: whole columns, which is what the cache holds
two:{same . value each ssr[x;"@";]each("lz";"tw")}                              / is query x right?
T["each column in turn";all two each q]                                         / every one pushes another out
T["the cache kept to its half";cap>=sum value .ch.CZ]                           / CZ: bytes a column
T["...with some columns in it, not all";(count .ch.C)within 1,-1+count cols tw] / so something was forgotten
T["its three lists name the same columns";all(asc key .ch.C)~/:                 / they are changed one after another
 (asc key .ch.CZ;asc .ch.CQ)]                                                   / sizes, and the order
T["each in turn again";all two each q]                                          / forgotten columns are read again
T["all in one query";two"select from @"]                                        / more than the cap holds
T["groups over every column";                                                   / seven aggregates
 two"select sum v,max f,min j,last s,sum x,sum e by k from @"]                  / the same, by name
T["the cache still keeps to its half";cap>=sum value .ch.CZ]                    / after the large ones too
.ch.budget:0;.ch.clear[]                                                        / the default again

/ ── 2. a result outlives the cache it came from ───────────────────────────────
.ch.write[tm:([]s:(`$"s",/:string til 70000)til[280000]div 4;j:til 280000);     / 70000 symbols: a code is 4 bytes
 F"many.native"];lm:.ch.read F"many.native"                                     / as a Native file
r:exec("hdr";s)from lm;.ch.clear[]                                              / a list whose first item is a text
T["a list that begins with text keeps its symbols";eq[r;("hdr";tm`s)]]          / it was once taken for a dictionary and its codes
m:280000                                                                        / 70000 values again, as a MergeTree part
bw:([]k:"i"$til m;u:`$"u",/:string til[m]div 4;w:`$"w",/:string(m-til m)div 4)  / two such columns
bz:tb[`en;`k;8192;bw];r:select k,u from bz                                      / the first one read
T["cached as plain symbols";11h in type each value .ch.C]                       / a coded form of so many values gains nothing
T["the answer is plain symbols, and right";                                     / its type, then its values
 (11h=type r`u)&same[r;select k,u from bw]]                                     / no enumeration leaves the plugin
T["no name was made in the root";not any key[`.]like"ch*"]                      / an earlier form kept domains there
rs:0 1 65535 65536 69999i;h:select from r where k in rs                         / rows around the border of 2-byte codes
.ch.clear[]                                                                     / the cache lets go
T["held across .ch.clear[]";                                                    / the memory is still theirs
 same[r;select k,u from bw]&same[h;select k,u from bw where k in rs]]           / the result, and one cut from it
r2:select k,w from bz                                                           / the second wide column
T["the second column";same[r2;select k,w from bw]]                              / its own values
T["...changed nothing in the first";same[r;select k,u from bw]]                 / they once shared a domain
.ch.clear[];.ch.budget:4000000;r3:select k,w from bz;r4:select k,u from bz      / the query fits, but each column is over a quarter
T["nothing is kept";0=count .ch.C];.ch.budget:0                                 / so the next cell reads twice
T["read under a cache that keeps nothing";                                      / both, one after the other
 same[r3;select k,w from bw]&same[r4;select k,u from bw]]                       / a query needs no cache
do[40;.ch.clear[];x:select u,w from bz where k<3i]                              / again and again
T["after 40 clears: a new read";same[select k,u,w from bz;bw]]                  / nothing wears out
T["...and the held results";                                                    / from before the clears
 same[r;select k,u from bw]&same[r2;select k,w from bw]]                        / still theirs
T["a whole table in memory";same[.ch.mt bz;bw]]                                 / .ch.mt, the hook of .Q.pqm
{T["two wide columns, budget ",string x;bud[x;{.ch.clear[];                     / budgets that hold one of the two
 same[select u,w from bz;select u,w from bw]};0]]}each 4600000 6000000 9000000; / the second one's arrival emptied the first
.ch.clear[];T["groups on a wide column";                                        / codes are what a group works on
 same[select n:count i by u from bz where k<5i;                                 / after all that
 select n:count i by u from bw where k<5i]]                                     / two groups

/ ── 3. packed files, read in turns that fit in memory ─────────────────────────
z:{f:F"z",string[x],".native.zst";.ch.write[([]a:(1000*x)+til 1000;b:1000#x);   / three files of ten blocks
 (f;`codec`rg!(`zstd;100))];f}each til 3                                        / a says the row, b the file
lz:.ch.read z;e:.ch.S .ch.src lz                                                / e: the facts of the source
T["small files share a turn";(e`turn)~30#0]                                     / they fit together
f3:@[e;`turn;:;raze 10#'til 3]                                                  / as if each file filled a turn
ba:{bud[1000000000j;.ch.wn[;`a`b;til 30];x]}                                    / the windows of all blocks, with a budget for all
T["a window ends with its turn";ba[f3]~(0 10;10 20;20 30)]                      / a file is unpacked once
T["...and not without one";ba[e]~enlist 0 30]                                   / one read
T["rows keep their order over the turns";                                       / pmap: windows to workers
 (til 30)~raze .ch.pmap[f3;0b;{x[0]+til x[1]-x 0};(0 10;10 20;20 30)]]          / each window's own numbers
sq:{bud[4000j;value;"exec sum a from lz where b<2"]}                            / in parts: files 0 and 1
T["a query in parts over packed files";(sum til 2000)~sq[]]                     / their a
.ch.clear[];T["...and after .ch.clear[] let the unpacked bytes go";             / the same query
 (sum til 2000)~sq[]]                                                           / they are unpacked again

/ ── 4. a file replaced between the plan and the reads ─────────────────────────
h:F"rep.native";wr:{.ch.write[([]k:til 4000;v:4000#x);(h;(1#`rg)!1#100)]}       / every value is x, so a sum tells the file
b0:.ch.bat;r0:.ch.runs                                                          / the last steps of a plan, in parts and in the budget
hk:{.ch.bat:{[f;e;n;g;h;t]f[];b0[e;n;g;h;t]}x;.ch.runs:{[f;g]f[];r0 g}x}        / do x there
un:{.ch.bat:b0;.ch.runs:r0}                                                     / as they were
rp:{[q]wr 1;system"sleep 0.05";l::.ch.read h;hk{wr 2};r:@[value;q;{x}];un[];r}  / ones when planned, twos when read
qs:"exec sum v from l where k>=0"                                               / every row
.ch.budget:2000j                                                                / both queries in parts
T["a sum: ",-3!r;(r:rp qs)like"ch-changed*"]                                    / 4000 or 8000 or an error, but never between
T["rows: ",-3!r;(r:rp"select from l where k<9")like"ch-changed*"]               / the plan's blocks are the old file's
T["the next query reads the new file";8000=value qs]                            / nothing has to be cleared
.ch.budget:0j;.ch.clear[];T["...in the budget too";8000=value qs]               / the default way
/ a table is a directory behind a link, and EXCHANGE TABLES turns the link round
xd:{first system"dirname $(find '",D,"x",x,                                     / count.txt is in the part, one level down
 "' -name count.txt | head -1) | xargs dirname"}                                / the directory of table x
{[n;v].mtw.tab[D,"x",n,"/";`t;1#`k;64;0b;                                       / a table under a directory of its own
 enlist([]k:"i"$til 4000;v:4000#v)]}'[("1";"2");1 2];                           / two tables, ones and twos
ln:{system"ln -sfn '",xd[x],"' '",D,"lnk'"};ln"1"                               / the link to one of them
.ch.budget:2000j;l:.ch.read F"lnk";T["a table behind a link";4000=value qs]     / the first
hk{ln"2"};r:@[value;qs;{x}];un[]                                                / turned round in the middle
T["turned to another table meanwhile: ",-3!r;                                   / files of one table must not mix with another's
 $[10h=type r;r like"ch-changed*";4000=r]]                                      / an error, or the first table's rows alone
T["the next query reads the other table";8000=value qs]                         / through the same link
fin"CHCACHE"                                                                    / the plugin's cache was right all along
