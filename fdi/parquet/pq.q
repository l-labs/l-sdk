/ pq.q — the Parquet FDI for L: the .pq API over libl_parquet.  L loads it on the
/ first use of a .pq name, a `:pq: handle or a Parquet file; \l pq.q does it by
/ hand.  The library binds on first use: $L_PQ_LIB (its path; the .so may be left
/ out), else beside this file: libl_parquet, <mac|lin>/libl_parquet, the release's
/ libl_parquet-<os>-<arch>, target/release/libl_parquet (a cargo build). With
/ none, the load and every call end in 'pq-lib: and the folders tried.
/ plan.q belongs beside this file, or in ../shared.

k)if[~`fdi in!`.Q;'"pq.q needs a newer L: this one has its own .pq"]            / Before anything is defined
\d .pq                                                                          / Everything below is .pq unless named absolutely
k)NS:"pq";FM:"parquet"                                                          / What plan.q goes by: the name, the format
k)D:{$[#i:&x="/";(1+*|i)#x;""]}@$@[{*|-77!(16;::)};::;`]                        / The directory of this file, the one loading now
k){$[#x@:&{-11=@!`$":",x}'x;-77!(16;`$*x);                                      / The planner and helpers, into .pq
 '"pq.q: no plan.q beside it"]}D,/:("plan.q";"../shared/plan.q")                / ...from the first place that has them

/ ── sources ────────────────────────────────────────────────────────────────
k)FL:`files`cols`types`rows`rg`bytes`ub`enc`stats`sz                            / What S holds of a source
k)reg0:{[k;f;z]m:.pq.raw.meta f;z:$[`ids in!m;m`ids;z]                          / Read the footers of files f; the identity they saw
 r:,/m`rg                                                                       / Rows per row group, over all files
 b:$[#r;+,/m`bytes;(#m`cols)#,0#0j]                                             / Stored bytes, one list a column
 u:$[~#r;b;$[`ubytes in!m;+,/m`ubytes;4*b]]                                     / Decoded bytes, else four times the stored
 u:u|(twv tt?m`types)*\:r                                                       / ...never under the width in memory
 g:$[`enc in!m;m`enc;(#m`cols)#0b]                                              / Columns coded in every row group
 .pq.S[k]:FL!(f;m`cols;m`types;m`rows;r;b;u;g;m`stats;z);}                      / Store the source

/ ── columns: read once, encoded, cached within the budget ──────────────────
k)pc:0N                                                                         / Does the library know `codes: null until asked
k)pq0:{[s;o;e]$[^.pq s;$[^r:.[{[o;e]99=@.pq.raw.rg(1#e`files;                   / Ask once, on an empty window
 1#e`cols;0;0;o)};(o;e);0N];0b;[kp[{.pq[x]:y};(s;r)];r]];.pq s]}                / ...an error leaves it unasked
k)pcp:pq0[`pc;co]                                                               / `codes
k)pz:0N                                                                         / Does it know `zip
k)pzp:pq0[`pz;co,zo]                                                            / `zip
k)cds:{[e;n]$[~#n;0b;~|/((e`enc)i)&"s"=(e`types)i:(e`cols)?n;0b;                / Ask for pairs over columns n:
 pcp e]}                                                                        / ...one is a coded string column throughout
k)enc:{[e;i;v]$[kfp v;kfd v;-18!v]}                                             / How a column is cached
k)rdz:{[e;m]ct[`rg_read;#e`rg];                                                 / Read columns m whole, with the options that fit
 o:$[pzp e;$[cds[e;m];co,zo;zo];cds[e;m];co;()];                                / ...pairs, L's stored form, both or neither
 @[.pq.raw.read;(e`files;m),$[#o;,o;()];                                        / ...a library that knows neither gets no options
  {'$[x like"*L_THREAD*";"noupdate";x]}]}                                       / ...in peach, where only a kept column can be used, 'noupdate

/ ── row groups: read a window ───────────────
k)rgt:{[k;e;n;lo;hi]ct[`rg_read;hi-lo];ct[`cols_dec;(hi-lo)*#n]                 / Columns n of row groups lo..hi-1
 ct[`bytes_read;+/(pb[e;n])lo+!hi-lo]                                           / The decoded bytes of these row groups
 t:$[cds[e;n];.pq.raw.rg(e`files;n;lo;hi;co);                                   / Coded when the footer allows
  .pq.raw.rg(e`files;n;lo;hi)]                                                  / ...else as plain columns
 $[99=@t;+n!{[t;c]$[kfp v:t c;kfd v;v]}[t]'n;t]}                                / A pair becomes its column

/ ── the select: in budget from memory, over budget by batches ──────────────
k)sel:{[t;c;b;a]if[-11=@t;t:. t]                                                / ?[t;c;b;a] of a lazy table
 k:reg src t;e:own[S k;-108!t]                                                  / Its source, cut to the columns t has
 if[$[~(~#c)&(b~0b)&99=@a;0b;~1=#a;0b;(,(#:;`i))~. a];                          / Count i is a footer fact
  :+(!a)!,1#e`rows]                                                             / ...one row, under the name the select gives it
 d:(e`cols)!e`types;nw:nq[d;c],nq[d;b];                                         / The columns where and by read
 n:$[#a;(e`cols)@&(e`cols)in nw,nq[d;a];e`cols]                                 / ...and select
 if[~#n;n:1#(e`cols)@*<+/'e`ub]                                                 / None: the smallest one gives the rows
 gone[S k;n]                                                                    / Before their bytes are added up
 if[~B[]<+/pb[e;n];:-6!(.;?;,-111!(mat[k;n];c;b;a))]                            / In budget: the same select, in memory
 chk[e;sel1[k;e;c;b;a;n;nw]]}                                                   / Over it: by batches, all of them of the same files
k)sel1:{[k;e;c;b;a;n;nw]c:now c;b:now b;a:now a;                                / A select by batches, where it is proved; all of them see the same .z.p
 .pq.CL:(e`cols)!e`types;.pq.EB:(k;e;n);.pq.AV:();ex:0b;                        / What the proof reads and notes
 if[(b~())&~99=@a;ex:1b;b:0b;a:(,`x)!,a]                                        / An exec of one column is planned as its select
 if[~(b~0b)|((a~())|99=@a)&(@b)in -1 99h;'"pq-toolarge"]                        / An exec by, an exec of several: no plan
 pl:b~0b;av:$[#a;. a;()]                                                        / Plain, no by; the select's trees
 if[`i in nw;'"pq-toolarge"]                                                    / i is a place in the whole table
 if[~&/1b,rl'[1b;c,$[99=@b;. b;()]];'"pq-toolarge"]                             / Where and by must be row by row
 w:{[e;n;g;v;z]$[~(&/-1h=@:'v:1b,{-6!x}'v)&&/1b,ask .'AV;                       / What reads no row is asked once, last
  '"pq-toolarge";&/v;                                                           / ...such a where clause holds for all or for none
  bat[e;n;g;B[]%2;(#g)#0];()]}[e;n;prune[e;c;!#e`rg];c@&~dp'c]                  / ...true: batches of what pruning keeps; false: no batch
 if[$[#a;(&/qv:.Q.qa'av)&&/ra'av;0b];                                           / All aggregates that join
  r:str2[k;e;c;b;a;n;w];:$[ex;$[.Q.qn@*av;*r`x;r`x];r]]                         / ...through str2; an exec takes its column x out of the answer
 if[pl&$[#a;(~`i in nq[CL;a])&(|/dp'av)&&/(~qv)&rl'[1b;av];                     / All row by row
  1b];r:str1[k;e;c;b;a;n;w];:$[ex;r`x;r]]                                       / ...through str1; an exec takes its column x
 '"pq-toolarge"}                                                                / Not proved
k)str1:{[k;e;c;b;a;n;w]if[~#w:w[];w:,0 0]                                       / Rows: filter each batch and join
 x:-111!(n;c;b;a);,/(ru[(k;e;n;x 1;x 3;B[];                                     / ...x 1 is the where, x 3 the select, B[] the cap
  tw[(e`types)@(e`cols)?n])]/[(0j;());w])1}                                     / ...the width of a row; `,/` joins the answers
k)ru:{[q;s;v]bt:rgt[q 0;q 1;q 2;v 0;v 1]                                        / One batch, and its proof:
 rw:-6!(.;?;,(bt;q 3;0b;()))                                                    / The rows kept
 r:$[#q 4;-6!(.;?;,(rw;();0b;q 4));rw]                                          / The select over them
 if[~(#r)=#rw;'"pq-toolarge"]                                                   / ...must answer one row for each
 if[(q 5)<m:(*s)+(q 6)*#r;'"pq-toolarge"]                                       / The answer itself must stay in budget
 (m;(s 1),,r)}                                                                  / ...the bytes so far, and the answers so far
k)str2:{[k;e;c;b;a;n;w]u:.Q.ua[a;qq:0>@b;{[e;x]$[~-11h=@x;0Nh;                  / Aggregates: a child select a batch, then one
 ~x~rd[CL;x];0Nh;~7h=t:"h"$.Q.t?.pq.CL x;t;                                     / ...over their answers.  The type of a column,
 .[{[e;x]v:,/((e`stats)(e`cols)?x)`min`max;$[|/^v;0b;                           / ...and whether a sum of longs cannot overflow
  ~(|/v|-v)>0W div 1|+/,/e`rows]};(e;x);{0b}];0h;7h]}[e]];                      / ...by its min and max
 ca:*u;ma:*|u                                                                   / The child's trees, and the last select's
 if[$[#ca;~&/{$[`i in nq[CL;x];(#:)~*x;1b]}'. ca;1b];                           / i only as a count
  '"pq-toolarge"]                                                               / ...elsewhere i is a place in the whole table
 f:{[k;e;n;b;x;v]-6!(.;?;,(rgt[k;e;n;v 0;v 1];x 1;b;x 3))}[k;e;n]               / The child over one batch
 k:$[qq;();`$"#",'$!#b]                                                         / Groups go by place: a name may stand twice
 $[#r:,/0!'f[$[qq;()!();b];-111!(n;c;b;ca)]'w[];                                / Run them
  jn[+(k,(#k)_!r)!. r:+r;$[qq;b;(!b)!k];ma];                                    / ...and join
  f[b;(n;c;b;a);0 0]]}                                                          / No row: the select itself on none, for the types

/ ── the API ────────────────────────────────────────────────────────────────
k)read:{$[11=@x;tbl regl[x;()];tbl reg x]}                                      / A lazy table over a path, a glob or a list

/ ── what L calls: get, count, column, all columns, select, meta ────────────
k).Q.fdi[`pq]:HK,(sel;mtf;top)                                                  / Registered
\d .                                                                            / Back to the root
k).pq.xp`pq_read;.pq.has 0;                                                     / Last, all being defined: with no library, or a wrong one, the load ends in the reason; bind now, not in a worker
