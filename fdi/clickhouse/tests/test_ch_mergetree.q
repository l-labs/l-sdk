/ test_ch_mergetree.q: the MergeTree tables of fx (real servers wrote them, and
/ test_ch_fx.q compares their values with the servers' answers), read every other
/ way: a granule at a time, some of the columns, through every filter, and with
/ files cut short. Then parts made here byte by byte, and tables that change while
/ they are read. Answers are compared as bytes.
/ $CH_FX: another fixture directory; $CH_FX_CASE: only the cases like this pattern.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, eq, bud and .ch
system"l ",dir,"fx.q"                                                           / the unpacked files: FX, V the servers, C the cases
system"l ",dir,"part.q"                                                         / .mtw writes parts as a server does
P:$[count e:getenv`CH_FX_CASE;e;enlist"*"]                                      / the pattern asked for
dct:{na each$[98h=type x;flip x;x]}                                             / a read's answer as name -> column
raw:{[f;c]dct .ch.raw.read(f;c)}                                                / whole columns, by name

/ ── every case of every server ────────────────────────────────────────────────
/ rows: rows is the sum of rg, and every column has that many
rows:{[m;w]n:sum r:raze m`rg;(n=m`rows)&(all 0<=r)&all n=count each w}          / m the facts, w the columns
/ wins: each granule and each run from the first one gives its own rows, in all
/ columns or in one
wins:{[f;m;w]c:key w;g:count r:raze m`rg;o:0,sums r;i:til g;                    / o: the first row of each granule
 k:distinct flip(i,g#0;(1+i),1+i);                                              / (from;to) granules
 all raze{[f;w;o;c;k]n:{[w;a;b]b#'a _'w}[w;o k 0;(o k 1)-o k 0];                / what the window must hold
  one:{[f;c;k]dct .ch.raw.rg(f;c;enlist k 0;enlist k 1)};                       / the window as it is read
  (eq[value n;value one[f;c;k]]),{[f;one;n;k;c]                                 / all columns at once
   eq[n c;first value one[f;enlist c;k]]}[f;one;n;k]each c                      / and each alone
  }[f;w;o;c]each k}                                                             / every window
/ forms: a symbol column as packed text, as codes, and as both is the same
/ column, whole and by window
FO:{((1#`codes)!1#1b;(1#`strings)!enlist 1#x;`strings`codes!(1#x;1b))}          / the options for column x
dec:{$[11h=abs type x;x;.ch.kfp x;(x 0)"j"$x 1;`$.ch.unpk1 x]}                  / any of the packed forms as symbols
forms:{[f;m;w]o:0,sums raze m`rg;n:count o;                                     / n: one more than the granules
 k:distinct flip((til n-1),0 0;(1+til n-1),(n-1),n-2);                          / each granule, all of them, all but the last
 k:k where k[;0]<k[;1];                                                         / only windows with a granule
 all raze/[{[f;w;o;k;c]{[f;w;o;k;c;p]g:{`#dec first value dct x};               / g: a read's one column
   eq[w c;g .ch.raw.read(f;enlist c;p)],{[f;w;o;c;p;g;k]a:o k;                  / whole
    eq[(a[1]-a 0)#a[0]_w c;                                                     / the rows of window k
     g .ch.raw.rg(f;enlist c;enlist k 0;enlist k 1;p)]}[f;w;o;c;p;g]each k      / as they are read
   }[f;w;o;k;c]each FO c}[f;w;o;k]each where 11h=type each w]}                  / each form of each symbol column
/ filt: every filter on every column, by values that are there and are not
OPS:first each parse each("k=1";"k<1";"k>1";"k<=1";"k>=1")                      / the comparisons
flts:{[c;v]v:distinct v;if[40<n:count v;v:v floor n*til[40]%40];                / up to 40 values of column c
 q:$[11h=type v;enlist;::];o:$[type[v]in 2 11h;1#OPS;OPS];                      / a symbol constant is enlisted; symbols and guids have no order
 (raze{[c;q;o;x]{[c;x;o](o;c;x)}[c;q x]each o}[c;q;o]each v),                   / each comparison with each value
  enlist(in;c;enlist v,())}                                                     / and with all of them
sel:{[t;w]nt 0!?[t;enlist w;0b;()]}                                             / one filtered select
filt:{[f;m]t:.ch.read f;all raze{[t;m;c]{[t;m;w]fresh[];                        / cold, so that granules are pruned
  eq[sel[t;w];sel[m;w]]}[t;m]each flts[c;m c]}[t;m]each cols m}                 / lazy against memory
/ bnd: every bound that is given holds for the rows of its granule
bnd:{[m;w]r:raze m`rg;all raze{[r;s;v]a:s`min;b:s`max;                          / v: the column
 if[(type a)in 1 2 11h;:enlist 1b];g:(0,-1_sums r)cut v;                        / cut into granules
 h:where not(null a)|(null b)|0=r;                                              / only granules with both bounds are pruned
 {[v;a;b]all(not v<a)&not v>b}'[g h;a h;b h],1b}[r]'[m`stats;value w]}          / no row outside
/ copy: a case's directory copied to x, so that nothing cached matches
copy:{[d;x]s:FXD,x;system"rm -rf '",s,"'; cp -R '",d,"' '",s,"'";s}             / the copy's path
/ cuts: a file cut to half or to nothing gives the same answer or an error of the
/ plugin in the words for such a file
EM:()                                                                           / every error seen: (file; its new size; the text)
cuts:{[d;w]c:key w;                                                             / every file of the table
 fs:(1+count d)_'system"find '",d,"/data' -type f -size +0 | LC_ALL=C sort";    / by its path in d
 all{[d;w;c;x]g:copy[d;"/s"],"/",x 0;b:read1 hsym`$g;                           / one file and what to leave of it: 0 or 1 halves
  (hsym`$g)1:(x[1]*count[b]div 2)#b;r:@[raw[;c];`$FXD,"/s/data/d/t";{x}];       / cut it, read all columns
  if[10h=type r;EM,:enlist(x 0;x 1;r)];ok:$[10h=type r;cutm[x 0;r];eq[r;w]];    / said so, or it did not matter
  if[not ok;-1"    ",x[0]," cut to ",string[x 1]," halves: ",150 sublist -3!r]; / which and how
  ok}[d;w;c]each(enlist each fs)cross 0 1}                                      / nothing and half
KM:(("*/count.txt";("bad count.txt";"add up to count.txt"));                    / what may be said of a file, by its name: no number; another one
 ("*/format_version.txt";1#enlist"format_version.txt is not 1");                / the layout of the table's directory
 ("*/columns.txt";1#enlist"columns.txt");("*/serialization.json";               / names and types
  1#enlist"serialization.json");("*/columns_substreams.txt";                    / which columns are sparse
  ("streams";"compact marks";"past EOF"));("*.bin";1#enlist"past EOF");         / which files a column has; a block behind the end
 ("*mrk*";("compressed block";"compressed header";"no mark for granule";        / marks: packed ones cut...
  "add up to count.txt";"bad mrk2 len")))                                       / ...or too few
cutm:{[f;r]any has[r]each raze KM[;1]where f like/:KM[;0]}                      / does error r say one of these of file f? No other file may matter
/ huge: marks and a count.txt that agree on far too many rows: an error, and L goes on
huge:{[d;w]c:key w;l:system"find '",d,"/data' -name '*.mrk2'",                  / the marks
  " -o -name count.txt";                                                        / and the count: the files that say how many rows
 if[not any l like"*.mrk2";:1b];                                                / packed marks cannot be changed in place
 all{[d;c;l;n]s:copy[d;"/h"];{[n;f]f:hsym`$f;                                   / n: the count to claim
   $[f like"*.txt";f 0:enlist string n;                                         / as text
    f 1:@[read1 f;16+til 8;:;reverse 0x0 vs n]]}[n]each s,/:(count d)_/:l;      / as the rows of the first mark
  r:@[raw[;c];`$s,"/data/d/t";{x}];if[10h=type r;EM,:enlist("huge";n;r)];       / read it
  ok:hugm r;if[not ok;-1"    ",string[n]," rows: ",150 sublist -3!r];ok         / which count
  }[d;c;l]each 4000000000 5000000000 4611686018427387904 -1}                    / past 32 bits, and past any memory
hugm:{[r](r~"wsfull")|any has[r]each("nyi: a granule of";                       / no memory, or more rows than a read counts...
 "add up to count.txt";"past EOF")}                                             / ...or files that do not have them
one:{[v;c]nm:v," ",c;d:FX,v,"/",c;p:hsym f:`$d,"/data/d/t";                     / one case of one server
 if[any(read0 hsym`$FX,c,".sql")like"-- err:*";:()];                            / test_ch_fx.q checks the refusals
 if[()~key p;:()];fresh[];                                                      / a Native case has no table directory
 m:@[.ch.raw.meta;f;{x}];w:@[raw f;$[99h=type m;m`cols;0#`];{x}];               / the facts, and every column
 if[not(99h=type m)&99h=type w;                                                 / it must be readable
  :T[nm,": refused: ",80 sublist$[10h=type m;m;-3!w];0b]];                      / one of the two is an error text
 x:{[nm;w;f;a]T[nm,": ",w;.[f;a;{-1"    ",x;0b}]]}[nm];                         / one property; an error is a failure
 x["rows and rg";rows;(m;w)];x["bounds";bnd;(m;w)];                             / the planner trusts both
 x["windows";wins;(f;m;w)];x["packed forms";forms;(f;m;w)];                     / what a query in parts reads
 x["filters";filt;(p;flip w)];                                                  / and what comes out
 x["a huge count";huge;(d;w)];x["a cut file";{all cuts[x;y]};(d;w)];}           / damage is never a silent answer
{[c]{[c;v].[one;(v;c);{[n;x]T[n,": driver: ",x;0b]}v," ",c]}[c]each V}each      / an error here is a failure too
 C where C like P;                                                              / each case by each server

/ ── sparse columns in a Compact part with one mark a column ───────────────────
/ Positions, an end marker, then the values; the last stored row can be the last
/ of its granule. 4 rows a granule, 2 granules.
H:FXD,"/made/";le8:{14_-8!"j"$x};wr:.mtw.wr                                     / where they go; longs as bytes; write a file
endm:{[n]r:();v:n;do[8;r,:"x"$128+v mod 128;v:v div 128];r,0x40}                / n rows to the granule's end, with the marker's flag
sj:{[k;c;d]"{\"kind\":\"",k,"\",\"name\":\"",c,"\",\"num_defaults\":",d,        / one column of serialization.json
 ",\"num_rows\":8}"}                                                            / of the part's 8 rows
sp:{[nm;ty;enc;zs]d:H,nm,"/";system"mkdir -p '",d,"'";g:count zs;               / zs: for each granule the rows with a value, and the values
 wr[d,"count.txt";"x"$string[4*g],"\n"];                                        / rows
 wr[d,"columns.txt";"x"$"columns format version: 1\n2 columns:\n",              / a is plain, z sparse
  "`a` Int32\n`z` ",ty,"\n"];                                                   / ty: the type of z
 wr[d,"serialization.json";"x"$"{\"columns\":[",sj["Default";"a";"1"],",",      / which says so
  sj["Sparse";"z";"6"],"],\"version\":0}"];                                     / 6 of 8 are the default
 a:{.mtw.blk 14_-8!"i"$(4*x)+til 4}each til g;                                  / a: 0 1 2 ...
 z:{[enc;pv]p:pv 0;.mtw.blk("x"$p-(count p)#0,1+-1_p),                          / the gaps before each value...
  endm[4-$[count p;1+last p;0]],raze enc each pv 1}[enc]each zs;                / ...the rest of the granule, the values
 o:0,sums count each b:raze a{(x;y)}'z;wr[d,"data.bin";raze b];                 / one file, a block a column and granule
 wr[d,"data.mrk3";raze{[o;i]le8(o 2*i;0;o 1+2*i;0;4)}[o]each til g];            / where each begins
 hsym`$-1_d}                                                                    / the part, as a path
spt:{[nm;ty;enc;zs;w]r:@[{exec z from .ch.read x};sp[nm;ty;enc;zs];{x}];        / write one and read z
 T["sparse ",nm,": ",-3!r;(-8!w)~-8!`#r]}                                       / w: the 8 values
f8:{reverse 0x0 vs x};st:{("x"$count x),"x"$x}                                  / a float's bytes; a string with its length
spt["f16";"Float64";f8;((1#1;1#2.5);(1#2;1#3.5));0 2.5 0 0 0 0 3.5 0]           / rows 1 and 6
spt["f36";"Float64";f8;((1#3;1#2.5);(1#2;1#3.5));0 0 0 2.5 0 0 3.5 0]           / 3 is the last of the first granule
spt["f37";"Float64";f8;((1#3;1#2.5);(1#3;1#3.5));0 0 0 2.5 0 0 0 3.5]           / the last of both
spt["f23";"Float64";f8;((2 3;1.5 2.5);(0#0;0#0f));0 0 1.5 2.5 0 0 0 0]          / two values, then a granule of none
spt["s36";"String";st;((1#3;enlist"hit");(1#2;enlist"two"));````hit```two`]     / text
d:sp["nm";"Float64";f8;((1#1;1#2.5);(1#2;1#3.5))]                               / one more, to spoil
j:"c"$read1 g:hsym`$H,"nm/serialization.json"                                   / the file that names the sparse column
g 1:"x"$ssr[j;"\"z\"";"\"zz\""];r:@[.ch.raw.meta;enlist d;{x}]                  / it now names one that is not there
T["a sparse name that no column has: ",-3!r;                                    / z would be read as if it were plain
 has[r;("serialization.json";"no column";"zz")]]                                / where, what, which

/ ── a table the server is writing to: a query keeps the parts of its plan ─────
tk:{[a;n]([]k:"i"$a+til n;v:a+til n)}                                           / n rows from key a
p1:tk[1000;500];p2:tk[2000;500];p0:tk[0;500]                                    / two parts, and one to come
lv:{[]system"rm -rf '",H,"live'";.mtw.tab[H,"live/";`lv;1#`k;64;1b;(p1;p2)]}    / the table, new
add:{[j;t].mtw.part[(1_string h),"/all_",string[j],"_",string[j],"_0/";         / the server adds a part numbered j
 1#`k;64;1b;t]}                                                                 / with rows t
gone:{system"mv '",(1_string h),"/all_2_2_0' '",H,"gone",string[GN+:1],"'"}     / ...and drops the second
GN:0;h:lv[];m:.ch.raw.meta enlist h;w:{dct .ch.raw.rg(x;`k`v;1;2)}              / w: granule 1 of parts or a table
T["the facts name the parts";                                                   / in the order of their granules
 m[`files]~hsym`$(1_string h),/:("/all_1_1_0";"/all_2_2_0")]                    / whole paths
a:w m`files;add[0;p0]                                                           / a read, and a part that sorts first
T["a part that sorts earlier moves no window";eq[a;w m`files]]                  / read by the parts' names
T["...by the directory it would";not eq[a;w enlist h]]                          / which is why the plugin keeps the names
gone[];r:@[w;m`files;{x}]                                                       / one of them goes
T["a part that is gone is an error that names it: ",-3!r;has[r;"all_2_2_0"]]    / not a shorter answer
/ the same through a query: the change comes after the plan, before the first read
b0:.ch.bat;r0:.ch.runs;o:.ch.budget                                             / the last steps of a plan, in parts and in the budget
mid:{[f;q].ch.bat:{[f;e;n;g;h;t]f[];b0[e;n;g;h;t]}[f];                          / do f there...
 .ch.runs:{[f;g]f[];r0 g}[f];                                                   / do f there
 r:@[value;q;{x}];.ch.bat:b0;.ch.runs:r0;r}                                     / the answer or the error
same:{eq[$[98h=type x;dct x;x];$[98h=type y;dct y;y]]}                          / attributes apart
W:"where k>=1100i,0=v mod 10"                                                   / a filter the key can prune by, and one it cannot
Q:{[nm;bu;q]h::lv[];lz::.ch.read h;tw::p1,p2;fresh[];.ch.budget:bu;             / a new table each time, cold
 T[nm,": a part added meanwhile";same[mid[{add[0;p0]};q,"lz ",W];               / not in this answer
  value q,"tw ",W]];.ch.budget:o;fresh[];                                       / the two parts of the plan
 T[nm,": ...is in the next";same[value q,"lz where 0=v mod 10";                 / a new plan
  value q,"p0,p1,p2 where 0=v mod 10"]];fresh[];                                / all three
 .ch.budget:bu;r:mid[gone;q,"lz ",W];.ch.budget:o;                              / one goes after the plan
 T[nm,": a part removed meanwhile: ",-3!r;has[r;"all_2_2_0"]]}                  / by name
Q["a sum in parts";4000j;"exec sum v from "]                                    / an aggregate a batch
Q["rows in parts";4000j;"select from "]                                         / rows a batch
Q["pruned, in the budget";o;"select n:count i,sum v from "]                     / one read

/ ── keys that hold what L calls null, in the servers' own parts ───────────────
KN:("null k";"not null k";"k=N";"k<N";"k>N";"k<=N";"k>=N";"k in(N;Z)";"k<Z";    / N: the null, Z: a value
 "k=Z";"k>Z";"k<=Z";"k within(N;Z)")                                            / pruned or not, the rows must be the same
{[v;c;n;z]f:hsym`$FX,v,"/",c,"/data/d/t";tw::.Q.pqm lz::.ch.read f;             / one table of four rows
 T[v," ",c,": 4 rows";4=count tw];                                              / or the queries prove little
 {[nm;n;z;w]q:"select from @ where ",ssr[ssr[w;"N";n];"Z";z];fresh[];           / one query, cold
  a:@[value;ssr[q;"@";"lz"];{x}];b:value ssr[q;"@";"tw"];                       / lazy, memory
  T[nm,": ",w;eq[a;b]]}[v," ",c;n;z]each KN}./:                                 / each query
 raze{[r](enlist each V),\:r}each(("key_nan_mixed";"0n";"0.");                  / by each server: NaN among floats
 ("key_min_int";"0N";"0");("key_empty_string";"`";"`b"));                       / the least long; the empty string
/ how many nulls a granule has is never given as 0 where there is one
{[v]s:{[v;c]f:enlist hsym`$FX,v,"/",c,"/data/d/t";                              / three tables with such keys
  first each(first .ch.raw.meta[f]`stats)`null}[v]each                          / the counts of the first part
  ("key_nan_mixed";"key_min_int";"key_empty_string");                           / bounds that must not mislead
 T[v,": null counts: ",-3!s;(all null s 0)&(null first s 1)&                    / not known where there may be one
  (0=s[1;1])&all null s 2]}each V;                                              / 0 where the bounds rule it out

/ ── packed files joined to one, as cat does it ────────────────────────────────
/ every frame is read, as the server does
{[v;x]d:FX,v,"/",x 0;f:"\"",d,"/",x[1],"\"";g:FXD,"/j",x 1;                     / a case, its file
 system"sh -c 'cat ",f," ",f," > \"",g,"\"'";                                   / the file twice
 r:@[{nt select from .ch.read hsym`$x}each;(d,"/",x 1;g);{x}];                  / once and twice
 T[v,": two frames in ",x[1],": ",$[10h=type r;r;string count r 1];             / the error, or the rows
  $[10h=type r;0b;(raze 2#enlist r 0)~r 1]]}/:\:[V;                             / the same rows again
 (("native_lz4";"t.native.lz4");("native_zstd";"t.native.zst"))];               / lz4 and zstd

/ ── columns L has no type for: the others are read, whatever stands before ────
{[v]r:@[{.ch.raw.read(enlist hsym`$x;`a`s`b)};                                  / three of five columns
  FX,v,"/native_nested/t.native";{x}];                                          / nested ones between them
 T[v,": a Native file with nested columns: ",$[10h=type r;r;"read"];            / they are stepped over
  $[98h=type r;(value flip r)~("i"$til 20;`$string til 20;til 20);0b]]}each V;  / by value
{[v]r:@[{.ch.raw.read(enlist hsym`$x;`a`b)};                                    / two columns
  FX,v,"/wide_first/data/d/t";{x}];                                             / a Wide part
 T[v,": a part that begins with JSON and Tuple(): ",$[10h=type r;r;"read"];     / types with no file of the plain kind
  $[98h=type r;(value flip r)~("i"$til 10;`$string til 10);0b]]}each            / their ten rows
 V inter("24.8.14.39";"25.3.6.56");                                             / the servers that have the case
{[c;v]r:.ch.raw.read(enlist hsym`$FX,v,"/",c,"/data/d/t";1#`u;(1#`wide)!1#1b);  / wide: a UInt64 as text
 T[v," ",c,": UInt64 as text, a sparse column's other rows are 0";              / not empty
  (r`u)~`$string@[100#0;5;:;7]]}/:[;V]each("sparse_enum";"sparse_enum_wide");   / one value in 100
/ ── a part put back in place, as from a backup: no folder above it changes ───
bk:{[h].mtw.part[(1_string h),"/all_2_2_0/";1#`k;64;1b;update v:neg v from p2]} / the second part, with other values
s1:sum neg p2`v;h:lv[];hp:hsym`$(1_string h),"/all_2_2_0";                      / what it holds then; its own path
system"sleep 0.1";                                                              / a folder younger than 20 ms is read again each time
lz:.ch.read h;lp:.ch.read hp;fresh[];u:{exec sum v from x}each(lz;lp);bk h;     / two tables over it, both read once
T["a table read before a part was put back";(sum[p1`v]+s1)=exec sum v from lz]  / its new values
T["...the part itself, named as the source";s1=exec sum v from lp]              / no folder above it to look at
T["...both had other values before";u~sum each(p1[`v],p2`v;p2`v)]               / so something did change
T["...and the raw read";(sum[p1`v]+s1)=sum dct[.ch.raw.read(enlist h;1#`v)]`v]  / the library keeps nothing of the old part
{[nm;bu;q]h::lv[];lz::.ch.read h;fresh[];.ch.budget:bu;                         / a new table, cold
 r:mid[{bk h};q,"lz ",W];.ch.budget:o;fresh[];                                  / after the plan, before the first read
 T[nm,": a part put back meanwhile: ",-3!r;has[r;"changed"]]}./:                / no answer from two states
 (("a sum in parts";4000j;"exec sum v from ");                                  / by batches
 ("a select in memory";o;"select k,v from "))                                   / in one read
/ a copy that someone keeps beside the parts is not one of them
h:lv[];{system"cp -R '",(1_string h),"/all_1_1_0' '",(1_string h),"/",x,"'"}    / the first half of the rows, again
 each("backup_all_1_1_0";"backup_202401_1_1_0";"all_1_1_0_old";"all_9_8_0");    / names that the server ignores
T["a copy beside the parts is not read";1000=count .ch.read h]                  / each row once
/ a merge or a download that is under way is not a part
h:lv[];{system"cp -R '",(1_string h),"/all_1_1_0' '",(1_string h),"/",x,        / copies under the names the server gives them
 "_all_1_1_0'"}each("tmp-fetch";"tmp_merge";"delete_tmp");                      / coming, being made, going
T["what is under way is not a part";1000=count .ch.read h]                      / its two parts alone
if[count getenv`CH_EM;-1 each{x[0]," ",string[x 1]," ",x 2}each EM]             / $CH_EM: print every error text seen
fin"CHMT"                                                                       / every table of parts read as written
