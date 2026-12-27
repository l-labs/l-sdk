/ ch.q: ClickHouse Native files and MergeTree parts as lazy L tables.
/ .
/ L loads this file on the first use of a .ch name; \l ch.q does it by hand. The
/ library binds on first use: $L_CH_LIB (its path; the .so may be left out), else
/ beside this file: libl_clickhouse, <mac|lin>/libl_clickhouse, the release's
/ libl_clickhouse-<os>-<arch>, target/release/libl_clickhouse (a cargo build).
/ With none, the load and every call end in 'ch-lib: and the folders tried.
/ plan.q belongs beside this file, or in ../shared. A load changes no setting of
/ the process, and a second load keeps its state.

k)if[~`fdi in!`.Q;'"ch.q needs a newer L: this one has no .Q.fdi"]              / before anything is defined
\d .ch
NS:"ch";FM:"clickhouse"                                                         / what plan.q goes by: the name, the format
k)D:{$[#i:&x="/";(1+*|i)#x;""]}@$@[{*|-77!(16;::)};::;`]                        / the directory of this file, the one loading now
k){$[#x@:&{-11=@!`$":",x}'x;-77!(16;`$*x);                                      / the common half, into .ch
 '"ch.q: no plan.q beside it"]}D,/:("plan.q";"../shared/plan.q")                / ...from the first place that has it
exs:{not 0N~first szs hs x}                                                     / a source can be a directory: a MergeTree table
ab0:ab;ab:{s:ab0 x;$[(1<count s)&"/"=last s;-1_s;s]}                            / ...with or without a / at its end
/ ── sources: what S holds of one ──────────────────────────────────────────────
reg0:{[k;f;z]m:@[.ch.raw.meta;f;{'x,$[count x ss"nyi: clickhouse type";         / read the header; a type L has no column for stops it...
  ": .ch.raw.read(files;cols) reads the other columns";""]}];r:raze m`rg;       / ...so name the call that still reads; rows per granule
 b:$[count r;flip raze m`bytes;(count m`cols)#enlist 0#0j];                     / per-col disk bytes per granule
 u:$[not count r;b;$[`ubytes in key m;flip raze m`ubytes;4*b]];                 / decoded byte estimate per granule per column
 u:x:u|(twv tt?m`types)*\:r;if[count si:where"s"=m`types;u[si]:(u si)&\:8j*r];  / floor at width; a symbol is 8 bytes at most
 g:$[`enc in key m;m`enc;(count m`cols)#0b];o:$[`ord in key m;m`ord;-1j];       / dict-enc hint & leading ORDER BY col index
 s:$[k in key SO;SO k;0b];ty:m`types;                                           / the columns to read as text: 1b each symbol column, or names
 sc:$[s~1b;(m`cols)where"s"=ty;s~0b;0#`;(),s];                                  / ...they stay out of L's symbol table
 if[count w:sc except m`cols;'"ch_read: no column ",string first w];            / ...a name that is none of the source's
 if[count w:sc where not"s"=ty(m`cols)?sc;                                      / only a text can be read as text
  '"ch_read: no text: ",string first w];                                        / ...a number would lose its bounds
 if[count sc;i:(m`cols)?sc;ty[i]:"C";u[i]:(x i)+\:64j*r];                       / a text is its bytes and about 64 more in memory
 z:$[`ids in key m;m`ids;z];n:$[`turn in key m;m`turn;(count r)#0];             / prefer adapter stat token over caller -90!; the turn of each granule
 .ch.S[k]:(`files`parts`cols`types`rows`rg`bytes`ub`enc`stats`sz`ord`strs,      / store it; parts: the sources its granules were counted in...
  `turn`defs`dids)!(f;m`files;m`cols;ty;m`rows;r;b;u;g;m`stats;z;o;sc;n;        / ...which every read names; defs: the statements that define the tables
  m`defs;m`dids);}                                                              / ...and their state: an ALTER that adds a column changes no folder
/ ── how a column is read and kept ─────────────────────────────────────────────
cds:{[e;n]any(e[`enc]i)&"s"=e[`types]i:(e`cols)?n}                              / ask for (dictionary;codes) when a symbol column of n has them
sfp:{$[0h<>type x;0b;2<>count x;0b;(7h=type x 0)&10h=type x 1]}                 / flat raw string pair: (offs_KJ; flat_KC)
fdp:{$[0h<>type x;0b;3<>count x;0b;                                             / flat string dict: (offs_KJ; flat_KC; codes)
 (7h=type x 0)&(10h=type x 1)&(type x 2)in 4 5 6h]}                             / codes may be KG/KH/KI depending on cardinality
unpk1:{$[sfp x;$[count x 0;(x 0)_(x 1);()];fdp x;$[count x 2;                   / unpack flat pair/dict into "C" char lists;
 ((x 0)_(x 1))"j"$x 2;()];kfp x;kfd x;x]}                                       / share KC refs via codes; kfp -> X4 KEYS via kfd
mko:{[e;m;wz;wc]sc:m inter e`strs;mc:m except sc;ok:0#`;ov:();hc:cds[e;mc];     / build format-decoding opts dict for read/rg
 if[hc|wc&0<count sc;ok:ok,`codes;ov:ov,enlist 1b];                             / codes=1b on sym cols & "C" group-by windows
 if[wz;ok:ok,`zip;ov:ov,enlist 1b];                                             / zip=1b seals fixed cols 1-by-1 via -18! in C
 if[count sc;ok:ok,`strings;ov:ov,enlist sc];$[count ok;ok!ov;()]}              / opt-in "C" columns stay out of global symtab
enc:{[e;i;v]v:$[kfp v;$[65536>=count v 0;kfd v;(v 0)"j"$v 1];sfp v;unpk1 v;     / column i as it is cached: a small dictionary stays one...
  fdp v;unpk1 v;0h=type v;v;-18!v];                                             / ...texts are lists, the rest is coded by L
 $[(i=e`ord)&0h<>type v;@[`p#;v;v];v]}                                          / the key's first column is parted, when it is
rdz:{[e;m]ct[`rg_read;count e`rg];w:where differ e`turn;                        / one read of the whole of columns m; w: where a turn of files begins
 if[1<count w;:raze rgt0[e;m;;;mko[e;m;0b;0b]]'[w;                              / more packed files than fit in memory together: one turn after the other
  1_w,count e`rg]];o:mko[e;m;1b;0b];                                            / ...each let go before the next is unpacked
 @[.ch.raw.read;(e`parts;m),$[count o;enlist o;()];                             / options only when there are any
  {'$[x like"*L_THREAD*";"noupdate";x]}]}                                       / in peach, where only a kept column can be used, 'noupdate
clear0:clear;clear:{clear0[];@[.ch.raw.meta;0#`;::];}                           / the library drops its unpacked files too, and what it knows of parts; no library has none
rgr:{[e;n;lo;hi;o].ch.raw.rg(e`parts;n;lo;hi),$[count o;enlist o;()]}           / a window as the library gives it; o: () asks for plain columns
rgt0:{[e;n;lo;hi;o]t:rgr[e;n;lo;hi;o];                                          / a window read; changes no global, so a worker may call it
 $[99h=type t;flip n!unpk1 each t n;t]}                                         / a dictionary answer holds packed columns: unpack them
rgt:{[k;e;n;lo;hi]nr:sum hi-lo;ct[`rg_read;nr];ct[`cols_dec;nr*count n];        / main-thread window read with exact accounting
 ct[`bytes_read;sum(pb[e;n])raze{x+til y-x}'[lo;hi]];                           / sum byte estimate across selected granules
 rgt0[e;n;lo;hi;mko[e;n;0b;0b]]}                                                / compute opts on main thread before adapter call
/ ── the select ────────────────────────────────────────────────────────────────
wn:{[e;n;g]h:B[]%2*1|abs system"s";                                             / the windows of all workers together take half the budget
 bat[e;n;g;$[any n in e`strs;33554432j&h;h];                                    / granules g in windows; texts take more in a worker than they decode to
  (e`turn)g]}                                                                   / no window spans two turns: the library unpacks one after the other
k)runs:{[g]{(*x;1+*|x)}'(0,1+&~1=(1_g)-(-1)_g)_g}                               / maximal contiguous [lo,hi) granule runs
k)evq:{[t;c;b;a]-6!(.;?;,(t;c;b;a))}                                            / ?[t;c;b;a] in L's own engine: names are the caller's globals, never ours
fus:{[c;b;a]1_-111!(0;c;b;a)}                                                   / clauses as L folds them for a table in memory: same bits, same speed
evf:{[t;c;b;a]evq[t]. fus[c;b;a]}                                               / ...and run once
k)iscnt:{[c;b;a]$[~(~#c)&(b~0b)&99=@a;0b;~1=#a;0b;(,(#:;`i))~. a]}              / bare `select count i from t` -> O(1) footer fact
dc:{(x`cols)!x`types}                                                           / the types of a source by column
ua0:{[e;d;x]$[not -11h=type x;0Nh;not x~rd[d;x];0Nh;                            / the type .Q.ua sums column x in...
 not 7h=t:"h"$.Q.t?d x;t;                                                       / ...a long's sum can wrap, so ask the bounds...
 .[{[e;x]v:raze((e`stats)(e`cols)?x)`min`max;                                   / ...each granule's least and greatest...
   $[any null v;0b;not(max v|neg v)>0W div 1+e`rows]};(e;x);{0b}];0h;7h]}       / ...safe: 0h, keep the long sum; else widen
ia:{$[x~(count;`i);();(type x)in 0 99h;ia each x;x]}                            / a select list less its `count i`: that needs no row number
sel:{[t;c;b;a]if[-11h=type t;t:value t];k:reg src t;                            / the select hook: t is the lazy table or its name
 e:own[S k;tc:-108!t];d:dc e;                                                   / tc: t's own columns, which can be fewer than the source's
 if[iscnt[c;b;a];:flip(key a)!enlist 1#e`rows];                                 / bare count i from the header
 nw:nq[d;c],nq[d;b];n:$[count a;tc where tc in nw,nq[d;a];tc];                  / the columns the query reads; no select list: all
 if[not count n;n:1#tc first iasc sum each(e`ub)(e`cols)?tc];                   / no column named: read the narrowest
 gone[S k;n];g:til count e`rg;                                                  / before their bytes are added up; g: the granules to read
 if[(0<count c)&(not`i in nw,nq[d;ia a])&(0<count e`rg)&                        / granules can go, unless a row number is asked for...
  not all(ck[k;]each n)in key C;                                                / ...or every column is in the cache
  g:@[{ini . 3#x;yes rl[1b]each x 3;gr . x 1 3};                                / the granules worth reading
   (k;e;n;c);                                                                   / the clauses go in raw: they are proved here
   til count e`rg];                                                             / no proof, no pruning: the answer is memory's, and its error too
  if[not count g;:evq[rgt[k;e;n;0;0];c;b;a]]];                                  / no granule: the typed answer over no row
 if[(99h=type a)&(99h=type b)&not all(ck[k;]each n)in key C;                    / groups, and not every column is in the cache
  if[count r:gtx[k;e;c;b;a;n;g];:chk[e]r]];                                     / by a text: the reader's dictionary has the groups and their order
 if[(count g)<count e`rg;if[not B[]<psz[e;n;g];w:runs g;                        / what is left fits the budget: one read
  :chk[e]evf[rgt[k;e;n;w[;0];w[;1]];c;b;a]]];                                   / chk last: a file replaced during the read is an error
 if[not B[]<sum pb[e;n];:evf[mat[k;n];c;b;a]];                                  / in budget: the columns, then L's own select
 chk[e]sel1[k;e;c;b;a;n;nw]}                                                    / over the budget: in parts, or refused
sel1:{[k;e;c;b;a;n;nw]d:dc e;ex:0b;c:now c;b:now b;a:now a;                     / a select in parts, with its proof; every part sees the same .z.p
 if[(b~())&99h<>type a;ex:1b;b:0b;a:(enlist`x)!enlist a];                       / an exec of one column is a select of it
 if[not(b~0b)|((a~())|99h=type a)&(type b)in -1 99h;no[]];                      / an exec with by, or of several columns: no plan
 if[`i in nw;no[]];                                                             / a row number counts from the start of a batch
 av:$[count a;value a;()];qv:.Q.qa each av;                                     / the select list, and which of it is an aggregate
 ini[k;e;n];yes rl[1b]each c,$[99h=type b;value b;()];                          / every where and by, row by row
 st:$[(0<count av)&all qv;[yes ra each av;1b];                                  / aggregates that join...
  (b~0b)&$[count a;(any dp each av)&(not any qv)&not`i in nq[d;a];1b];          / ...or rows, with a column among them to give their number...
   [yes rl[1b]each av;0b];no[]];                                                / ...or neither: refused
 g:{[e;c;z]gr[e;c]}[e;c];                                                       / asked in the plan below, when it is complete
 if[not st;r:str1[k;e;c;a;n;g];:$[ex;r`x;r]];                                   / rows
 r:str2[k;e;c;b;a;n;g];$[ex;$[.Q.qn first av;first r`x;r`x];r]}                 / groups; an exec of one aggregate is an atom
pmap:{[e;st;fn;w]t:(e`turn)w[;0];if[1<count distinct t;                         / windows w on the workers, one turn of files after another, so that...
  :raze .z.s[e;st;fn]each(where differ t)cut w];                                / ...a packed file stays until its last window is read
 $[1>=count w;fn each w;(not st)|8>=count w;fn peach w;                         / cap "C" string peach to <=8 worker arenas
 raze{x each y}[fn]peach(((count w)+7)div 8)cut w]}                             / avoids 32x per-worker <64M buddy slab retention
lm2:{[q;s;ug]m:where(q 6)in ug;gr:(q 0)`rg;                                     / phase-2 late-mat fetch: <=128 granules/call
 bt:rgt0[q 0;q 1;ug;ug+1;q 5]@((0,-1_sums gr ug)ug?(q 6)m)+(q 7)m;              / 32T Rust l_pfor on one bounded chunk at a time
 r:$[count q 2;evq[bt;();0b;q 2];bt];if[(count r)<>count bt;no[]];              / verify a-clause preserved row count
 if[(q 3)<m0:(first s)+(q 4)*count r;no[]];(m0;(s 1),enlist r)}                 / enforce output budget as rows accumulate
str1:{[k;e;c;a;n;g]g:g[];nc:(e`cols)inter nq[dc e;c];                           / rows; nc: the columns the filter reads
 em:{[q;z]evq[rgt[q 0;q 1;q 2;0;0];q 3;0b;q 4]}[(k;e;n;c;a)];                   / the answer over no row
 if[not count g;:em[]];f:fus[c;0b;a];c:f 0;a:f 2;                               / folded once, for every batch
 if[(0<count nc)&(count nc)<count n;                                            / two reads: the filter's columns, then the others where a row passed
  w1:wn[e;nc;g];nr:count g;ct[`rg_read;nr];ct[`cols_dec;nr*count nc];           / batch on nc (1 col -> ~193 windows, not 1544)
  ct[`bytes_read;sum(pb[e;nc])g];q1:(e;nc;c;mko[e;nc;0b;0b]);                   / precompute opts on main thread for peach safety
  fm:{[q;v]bt:rgt0[q 0;q 1;v 0;v 1;q 3];                                        / filter predicate columns only inside worker
   ix:evq[bt;q 2;();`i];if[not count ix;:(0#0j;0#0j)];                          / the rows that pass, by their place in this window
   b0:0,-1_sums((q 0)`rg)v[0]+til v[1]-v 0;g0:b0 bin ix;(v[0]+g0;ix-b0 g0)}[q1] / map local idx -> global granule+offset
  ;rs:0,sums e`rg;                                                              / the rows before each granule
  wd:tw(e`types)@(e`cols)?n;hs:last{[e;st;fm;wd;s;v]                            / wd: the least that a row of the answer takes
   h:pmap[e;st;fm;v];m:(first s)+sum count each h[;0];                          / m: the rows that passed so far
   if[B[]<wd*m;no[]];(m;(s 1),h)}[e;any nc in e`strs;fm;wd]/[                   / refused as soon as they cannot fit
   (0j;());(where differ(sums(16|wd)*(rs w1[;1])-rs w1[;0])div B[])cut w1];     / ...a look whenever that many rows could fill the budget, 16 bytes for a place
  gg:raze hs[;0];go:raze hs[;1];                                                / the matching pairs: granule, and place in it
  if[not count gg;:em[]];                                                       / no row passed
  q2:(e;n;a;B[];wd;mko[e;n;0b;0b];gg;go);ug:distinct gg;                        / what the second read needs; ug: the granules it reads
  by:(sums(pb[e;n])ug)div 1|"j"$B[]%2;                                          / ...together at most half the budget
  :raze(lm2[q2]/[(0j;());(where differ                                          / fetch the granules with a row that passed
   flip(by;(til count ug)div 128))cut ug])1];                                   / ...at most 128 in one call
 raze(ru[(k;e;n;c;a;B[];tw(e`types)@(e`cols)?n)]/[(0j;());wn[e;n;g]])1}         / single-phase fallback when all cols are in c
ru:{[q;s;v]bt:rgt[q 0;q 1;q 2;v 0;v 1];rw:evq[bt;q 3;0b;()];                    / single-phase row batch + row-preservation proof
 r:$[count q 4;evq[rw;();0b;q 4];rw];if[(count r)<>count rw;no[]];              / a row in, a row out, or refused
 if[(q 5)<m:(first s)+(q 6)*count r;no[]];(m;(s 1),enlist r)}                   / the rows kept so far have to fit the budget, too
gpl:{[e;d;n;b;x]v:value b;                                                      / how a window is grouped by b; x: the clauses beside it
 i:where{$[-11h=type x;x in y;0b]}[;e`strs]each v;k:v i;                        / the groups that are a text column as it stands go by its code...
 w:`$((1+max count each string n)#"#"),/:string k;                              / ...under names longer than any column's
 m:n where n in raze nq[d]each x,v(til count v)except i;                        / the columns that something else reads
 if[not count m,k;m:n];                                                         / none at all: what is read anyway has the rows to count
 (e;n;mko[e;n;0b;any nq[d;b]in e`strs];(key b)!@[v;i;:;w];i;k;w;m)}             / text as dictionary and codes when a group reads it
grp:{[q;f;t]k:t q 5;m:q 7;                                                      / window t as it was read, grouped by plan q and clauses f; k: the texts that are grouped
 r:evq[flip(m,q 6)!(unpk1 each t m),{$[fdp x;x 2;unpk1 x]}each k;f 0;           / a code for each: numbers are grouped, not texts
  q 3;f 2];if[not count q 4;:r];h:flip key r;                                   / no such group: that is the answer
 (flip(key h)!@[value h;q 4;{$[fdp y;((y 0)_ y 1)"j"$x;x]};k])!value r}         / each group's text, once
gtx:{[k;e;c;b;a;n;g]if[1<count b;:()];q:gpl[e;dc e;n;b;(c;a)];                  / groups by one text that nothing else reads: in ONE window...
 if[(not count(q 5)except q 7)|1<count distinct(e`turn)g;:()];                  / ...of one turn, for its codes then are the groups
 if[B[]<psz[e;n;g]-52*sum(e`rg)g;:()];w:runs g;                                 / 12 bytes a row beside the texts, where lists take 64
 ct[`rg_read;count g];ct[`cols_dec;(count g)*count n];                          / counted as any read
 ct[`bytes_read;psz[e;n;g]];t:rgr[e;n;w[;0];w[;1];q 2];                         / no group is made twice and no text is sorted
 if[$[fdp y:t first q 5;B[]<(64*count y 0)+(2*count y 1)+4*count y 2;1b];:()];  / too many texts for a dictionary, or for the budget as lists: another way
 r:grp[q;fus[c;b;a];t];                                                         / the groups by code
 (`s#key r)!value r}                                                            / codes ascend as the texts do: marked as L marks one group
str2:{[k;e;c;b;a;n;g]d:dc e;u:.Q.ua[a;qq:0>type b;ua0[e;d]];ca:first u;         / groups: a child select a batch, then one over the children's rows
 if[$[count ca;not all{$[`i in nq[y;x];(count)~first x;1b]}[;d]each value ca;   / no child, no plan...
  1b];no[]];                                                                    / ...nor with a child that reads the row number, unless it only counts
 on:mko[e;n;0b;any nq[d;b]in e`strs];w:wn[e;n;g[]];                             / text as dictionary and codes when a group reads it
 nr:sum(w,enlist 0 0)[;1]-(w,enlist 0 0)[;0];ct[`rg_read;nr];                   / counted here: a worker sets no global
 ct[`cols_dec;nr*count n];ct[`bytes_read;sum(pb[e;n])raze{x+til y-x}.'w];       / columns and bytes of every window
 q:gpl[e;d;n;$[qq;()!();b];(c;ca)];f:fus[c;0b;ca];                              / the child's plan
 mp:{[q;f;v]0!grp[q;f;rgr[q 0;q 1;v 0;v 1;q 2]]}[q;f];                          / one window's groups
 r:$[count w;pmap[e;any n in e`strs;mp;w];()];                                  / in the order of the windows: first and last need it
 kn:$[qq;();`$"#",/:string til count b];                                        / a group goes by its place: its name may be i, stand twice or be a global's
 $[count r:raze r where 0<count each r;                                         / the children of all windows as one table
  jn[flip(kn,(count kn)_ cols r)!value flip r;$[qq;b;(key b)!kn];last u];       / b, not 0b: a distinct stays one
  evq[rgt0[e;n;0;0;on];c;b;a]]}                                                 / no batch keeps a row: the select itself, so that an empty answer has its types
/ ── the API ───────────────────────────────────────────────────────────────────
read:{o:(0#`)!();if[(0h=type x)&(2=count x)&99h=type last x;o:last x;x:first x] / .ch.read path | (path;`strings!cols|1b)
 ;if[count w:(key o)except`strings;'"ch_read: unknown opt `",string first w];   / a misspelt option must not pass
 s:$[`strings in key o;o`strings;0b];                                           / string mode: none, all (1b) or the columns named
 if[not(abs type s)in 1 11h;'"ch_read: opt `strings wants 1b or symbols"];      / ...and nothing else
 tbl$[11h=type x;regl[x;s];s~0b;reg x;regl[files x;s]]}                         / a string mode makes its own source: no table already held changes
/ ── what L calls: get, count, column, all columns, select, meta ───────────────
k).Q.fdi[`ch]:HK,(sel;mtf;top)                                                  / registered
\d .
.ch.xp`ch_read;.ch.has 0;                                                       / last, all being defined: with no library, or a wrong one, the load ends in the reason; bind now, not in a worker
