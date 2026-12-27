/ plan.q — what the FDIs of L share: the library and its calls, the sources, their
/ cached columns, the user's functions over them, the pruning of row groups by
/ their min and max, and the proof that a query may run one batch at a time.
/ It opens no namespace. A plugin does \d .<its own>, then sets
/   NS  its name: "pq" gives the handles :pq:<path>, the errors 'pq-..., L_PQ_LIB
/   FM  the format: "parquet" gives libl_parquet
/   D   the directory of its q file, where the library is looked for first
/ and loads this file, which defines everything in that namespace. The plugin adds
/   reg0[k;f;z]  read the headers of files f into S[k]; z: their identity by szs
/   enc[e;i;v]   column i of source e as it is cached, from v as the library gave it
/   rdz[e;m]     the library's read of whole columns m
/   sel[t;c;b;a] the select, and its entry in .Q.fdi
/ S[k] holds at least files cols types rows rg ub stats and sz.

/ ── paths and file identity ────────────────────────────────────────────────
k)pth:{s:$[-11=@x;$x;10=@x;x;'NS,"-arg"]                                        / Symbol or string -> path
 $[(0<#s)&":"=*s;1_s;s]}                                                        / ...no leading colon
k)hs:{`$":",x}                                                                  / A path string as a file symbol
k)dr:{$[#i:&x="/";(1+*|i)#x;""]}                                                / The directory of a path, its / kept
k)exs:{-11=@!hs x}                                                              / Is there a file (a directory answers 0b)
k)ab:{$["/"=*x;x;(."\\cd"),"/",x]}                                              / A path made absolute
k)szs:{{@[{-90!x};x;0N]}'x}                                                     / Each file's identity, null when it is gone
k)ck:{[k;c]`$($#k),":",(k:$k),$c}                                               / A cache key; the length keeps a#bc and ab#c apart

/ ── the library ────────────────────────────────────────────────────────────
k)LE:"L_",(.q.upper NS),"_LIB"                                                  / The variable that names it
k)loc:{e:getenv`$LE;o:$[`m64~.z.o;"mac";"lin"]                                  / Find the library; 2: takes it without .so
 if[#e;s:pth e;if[".so"~-3#s;s:-3_s]                                            / The named one is final
  if[~exs s,".so";'NS,"-lib: ",s,".so"];:s]                                     / ...a named file that is absent is said by name
 l:"libl_",FM                                                                   / Its name
 c:(D,/:(l;o,"/",l;l,"-",o,$[`arm~.z.arch;"-arm64";"-x86_64"];                  / Beside the plugin's q file
  "target/release/",l))                                                         / ...never the folder someone works in: a file there could be anything
 if[#r:c@&exs'c,\:".so";:*r]                                                    / The first that exists
 'NS,"-lib: set ",LE,"; no ",l,".so in ",", "/:?dr'c}                           / None: the folders tried (L cuts an error at 255 bytes)
k)L:""                                                                          / Its path, once found
k)lib:{$[#L;L;L::loc[]]}                                                        / ...found on first use
k)X:(0#`)!()                                                                    / The exports bound so far
k)wr:{(|/x like/:("*_write";"*_stream"))#`writes}                               / The word for one that writes files: L can't see that by itself
k)bnd:{p:hs lib[];@[{x 2:(y;$[y like"*_write";-1;1]),wr y}[p];x;                / Bind one: the writer takes columns as stored
 {'NS,"-lib: ",L,".so: ",FIT,x}]}                                               / ...no library at all, one of another release, or an L without the word, is said by name
k)FIT:"(use the plugin of this L's release) "                                   / What to do about it, before the reason of L: L cuts a long text, and macOS names the path three times
k)xp:{$[x in!X;X x;[X[x]:bnd x;X x]]}                                           / An export, bound once
k)E:`read`write`stream`meta`rg                                                  / The library's exports
k)has:{n!{~`none~@[xp;x;{`none}]}'`$(NS,"_"),/:$n:E}                            / Which of them it has
k){.[`$".",NS,".raw.",$x;();:;{xp[x]y}`$NS,"_",$x]}'E;                          / raw.*: its own calls, each bound when first made

/ ── state, made once: loading this file again keeps it ─────────────────────
k)if[~`budget in!`$".",NS;budget:0j]                                            / Streaming budget in bytes; 0: 1/8 of RAM.  One set before the load stands
k)if[~`S in!`$".",NS;S:(0#`)!();N:0j;SO:(,`)!,(::)                              / S: source -> header; N: the next file list's id; SO: its options
 st:`rg_read`rg_pruned`bytes_read`cols_dec!0 0 0 0j                             / Counters
 C:(0#`)!();CZ:(0#`)!();CQ:0#`]                                                 / Cached columns, their bytes, their order
k)st0:{st::0*st;}                                                               / Zero the counters
k)kp:{[f;x].[f;x;{if[~x~"noupdate";'x]}];}                                      / Keep something by f . x; where L lets a request set no global, go on without
k)ct:{kp[{st[x]+:y};(x;y)]}                                                     / Add y to counter x
k)B:{$[0<budget;budget;[kp[{budget::x};,b:"j"$(.Q.w[]`mphy)%8];b]]}             / The budget in force

/ ── sources ────────────────────────────────────────────────────────────────
k)drp:{[k]w:ck[k;]'(S k)`cols                                                   / Drop a source's cached columns
 C::w _ C;CZ::w _ CZ;CQ::CQ@&~CQ in w;}                                         / ...their sizes and their order
k)ids:{{@[{-90!x};x;0#0j]}'x}                                                   / The state of each file; none for one that is gone
k)same:{[k;z]e:S k;$[~z~e`sz;0b;~`defs in!e;1b;~#d:e`defs;1b;(e`dids)~ids d]}   / Is source k as it was read? z: its files' identity now, and the files that define it
k)rev:{[k]f:(S k)`files;                                                        / A registered source again:
 if[~same[k;z:szs f];drp k;reg0[k;f;z]];k}                                      / ...a replaced file is read anew, its columns dropped
k)reg:{s:pth x;if[(NS,":")~(1+#NS)#s;s:(1+#NS)_s]                               / A path, a glob or a handle -> its key `:<NS>:<path>
 if[(0<#s)&"@"=*s;k:hs NS,":",s;if[~k in!S;'NS,"-nosrc"];:rev k]                / @<id> is a registered file list
 k:hs NS,":",s:ab s;f:files s                                                   / Absolute; the glob is expanded now
 u:szs f;if[k in!S;$[(f~(S k)`files)&same[k;u];:k;drp k]]                       / Same files, unchanged: as it is
 reg0[k;f;u];k}                                                                 / Else read
k)regl:{[x;o]f:hs'ab'pth'x                                                      / The same for a list of files, with options o
 {if[~exs p:pth x;'NS,"-nofile: ",p]}'f                                         / Each must exist
 i:&{[f;o;a]$[(a in!SO)&f~(S a)`files;o~SO a;0b]}[f;o]'!S                       / The same list and options, registered before
 if[#i;:rev(!S)@*i]                                                             / ...is reused
 k:hs NS,":@",$N;N::N+1;SO[k]:o                                                 / Ids are never reused
 reg0[k;f;szs f];k}                                                             / Read
k)tbl:{+(S[x]`cols)!x}                                                          / The lazy table over a key
k)isq:{$[~98=@x;0b;~-11=@v:-23!x;0b;(NS,":")~(1+#NS)#1_$v]}                     / Is x such a table
k)src:{-23!x}                                                                   / Its key
k)own:{[e;c]if[c~e`cols;:e];i:(e`cols)?c                                        / Source e with the columns c, those of a table over it
 @[e;`types`bytes`ub`enc`stats;{x y}[;i]],(,`cols)!,c}                          / ...the facts that are kept by column; a column that is gone has nulls
k)gone:{[e;n]if[#m:n@&~n in e`cols;                                             / A query needs columns n: a file replaced since can lack one
 'NS,"-changed: ",(1_$*e`files)," has no column ",$*m]}                         / ...so say which file, and the first column it lacks
k)unreg:{[k]drp k;S::k _ S;SO::k _ SO;}                                         / Forget a source

/ ── columns: read once, encoded, cached within the budget ──────────────────
k)cput:{[k;u;t]e:S k;i:(e`cols)?u                                               / Encode the columns u of t, count and cache them, all at once: each step walks the whole cache
 v:enc[e]'[i;t u]                                                               / Encode
 z:+/'(e`ub)i                                                                   / Their decoded bytes
 ct[`cols_dec;#u];ct[`bytes_read;+/z]                                           / The counters: columns decoded, and their bytes
 if[#j:&~z>B[]%4;kp[{[w;v;z]C::C,w!v;CZ::CZ,w!z;                                / Cache them, but for one that is over a quarter of the budget
  CQ::(CQ@&~CQ in w),w;ev[]};(ck[k;]'u j;v j;z j)]]                             / ...the newest last
 u!v}                                                                           / The columns
k)ev:{s:|+\|CZ CQ;j:&(s>B[]%2)&(!#s)<-1+#s                                      / Evict the oldest past half the budget; s: the bytes from each to the newest
 if[#j;k:CQ j;C::k _ C;CZ::k _ CZ;CQ::(#j)_CQ];}                                / ...the last one stays
k)chk:{[e;r]f:e`files;p:$[`parts in!e;e`parts;f]                                / Answer r stands only if every source is still the one registered:
 s:$[`defs in!e;(4#'e`dids)~4#'ids e`defs;1b]                                   / ...the definition of a table and each part that was read,
 $[s&&/{[p;f;a;b]i:$[f in p;!4;2 3];((5#a)i)~(5#b)i}[p]'[f;e`sz;szs f];         / ...a file, by size, time and inode; a table that gains parts by its folder
  r;'NS,"-changed: a file was replaced meanwhile"]}                             / ...else the rows can be of two states
k)mat:{[k;n]gone[S k;n];g:(h:ck[k;]'n)in!C                                      / Columns n as a table
 a:(n@&g)!C h@&g                                                                / Those in the cache, taken before a new one can evict them
 if[#u:?n@&~g;a,:cput[k;u;rdz[S k;u]]]                                          / The others, in one read
 chk[S k;+n!a n]}                                                               / ...an answer only if no file was replaced
k)col:{[k;c]$[#c;(mat[k;c,()])c;()]}                                            / One column, or a list of them
k)mt:{k:reg src x;mat[k;-108!x]}                                                / A lazy table read into memory
k)clear:{C::(0#`)!();CZ::(0#`)!();CQ::0#`;}                                     / Empty the column cache
k)stat:{`srcs`cols`cbytes`budget`st!((#S);(#C);                                 / What is held, and the counters
 $[#CZ;+/(. CZ);0j];B[];st)}                                                    / ...cbytes is the decoded size of what is cached

/ ── the user's functions ───────────────────────────────────────────────────
k)files:{if[11=@x;:(0#`),/files'x];s:ab pth x;d:dr s;g:(#d)_s                   / A path or glob -> its files
 if[exs s;:,hs s]                                                               / A file of just this name, even with * or [ in it
 if[~|/g in"*?[";'NS,"-nofile: ",s]                                             / A plain path must exist
 e:!hs -1_d                                                                     / The directory's names
 e@:&e like\:g                                                                  / ...that match
 if[~#e;'NS,"-nofile: ",s]                                                      / None is an error
 hs'd,/:$e@<e}                                                                  / In order
k)write:{[t;p]o:()                                                              / write[t;path] or write[t;(path;options)]
 if[(0=@p)&2=#p;o:p 1;p:p 0]                                                    / The pair: the path, then the options
 if[isq t;t:mt t]                                                               / A lazy table writes its rows
 $[#o;raw.write(t;hs pth p;o);raw.write(t;hs pth p)]}                           / ...options are passed only when given
k)stream:{[s;d]d:hs pth d;                                                      / Copy a file into a table directory, by row groups
 raw.stream(hs pth s;d;@[.:;`/:d,`.d;`$()])}                                    / ...with the names of the table it may replace
k)meta:{raw.meta files x}                                                       / The header
k)rg:{[f;c;lo;hi]raw.rg(f;c;lo;hi)}                                             / Columns c of row groups lo..hi-1 of a file
k)mtf:{e:own[S reg src x;c:-108!x]                                              / meta of a lazy table, from the header
 (+(,`c)!,c)!+`t`f`a!(e`types;(#c)#`;(#c)#`)}                                   / ...which proves no attribute
k)HK:({tbl reg x};{(S reg x)`rows};{[s;c]col[reg s;c]};mt)                      / What L calls: get, count, column, all columns
k).Q.pqm:{s:$[-11=@s:-23!x;`$*":"\:1_$s;`]                                      / The rows of any plugin's lazy table, the name scripts use
 $[s in!.Q.fdi;(.Q.fdo[s]3)x;'"pq-arg"]}                                        / ...by its scheme: L loads a plugin that is not there yet

/ ── types and widths ───────────────────────────────────────────────────────
k)tt:"*bg*xhijefcspmdznuvt"                                                     / The type chars, by type number
k)twv:.Q.twv                                                                    / Their widths; an unknown one counts 16
k)tw:{+/twv tt?x}                                                               / Type chars -> bytes a row

/ ── a column that arrives as (dictionary;codes) ────────────────────────────
k)kfp:{$[~0=@x;0b;~2=#x;0b;~11=@x 0;0b;(@x 1)in 4 5 6h]}                        / Is x such a pair
k)kfd:{w:-18!x;$[kfp w;-18!(x 0)"j"$x 1;w]}                                     / The pair as a column, by its codes when L takes them
k)co:(,`codes)!,1b                                                              / The read option that asks for pairs
k)zo:(,`zip)!,1b                                                                / The read option that asks for L's stored form

/ ── footer facts ───────────────────────────────────────────────────────────
k)pb:{[e;n]+/(e`ub)@(e`cols)?n}                                                 / Decoded bytes of columns n, per row group
k)psz:{[e;n;g]+/(pb[e;n])g}                                                     / The same over the row groups g

/ ── the join of a query's parts ─────────────────────────────────────────────
k)jn:$[`jn in!`.Q;.Q.jn;{[r;b;m]-6!(.;?;,(r;();b;m))}]                          / The groups b and totals m over the parts' rows r: L's, which counts a part's total that is null as memory does; else a plain select

/ ── pruning ────────────────────────────────────────────────────────────────
k)opd:((=);(<);(>);within;in)!0 1 2 5 6                                         / Verbs match by identity: trying one would run user code
k)lem:.q.parse"<="                                                              / <= as the parser builds it
k)gem:.q.parse">=";CL:(0#`)!""                                                  / >= likewise; CL: the query's columns and types
k)opid:{$[x~lem;3;x~gem;4;^i:opd x;7;i]}                                        / A verb's id, 7 for one that cannot prune
k)pst:"hijefpdnt"                                                               / The types whose min and max can prune
k)pr1:{[e;g;p]u:(#g)#1b                                                         / Which row groups g may hold a row constraint p keeps
 if[~3=#p;:u]                                                                   / Not (verb;column;value): keep them all
 j:opid[*p];if[j=7;:u]                                                          / A verb that cannot prune
 cl:p 1;if[~-11=@cl;:u]                                                         / Not a column
 i:(e`cols)?cl;if[(i=#e`cols)|~cl~rd[CL;cl];:u]                                 / Not one of this file's
 if[~(c:(e`types)i)in pst;:u]                                                   / A type whose statistics do not serve
 v:p 2                                                                          / The value
 if[-11=@v;:u]                                                                  / A bare symbol is a name, not a value
 if[(0=@v)&1=#v;v:*v]                                                           / A quoted value
 if[(0<@v)&1=#v;v:*v]                                                           / A one-item list
 vt:@v;if[(vt>19)|(vt<-19)|vt=0;:u]                                             / No plain value
 if[((0<vt)&~j in 5 6)|(c="p")&15<abs vt;:u]                                    / Timestamp against a time of day drops the date
 f:{[j;v;mn;mx]$[j=0;(~mn>v)&~mx<v;j=1;mn<v;j=2;mx>v;                           / Can [mn;mx] hold a match: = < >
  j=3;~mn>v;j=4;~mx<v;j=5;(~mn>v 1)&~mx<v 0;                                    / ...<= >= within
  {[v;a;b]|/(~a>v)&~v>b}[v]'[mn;mx]]}[j;v]                                      / ...in
 s:(e`stats)i;mn:(s`min)g;mx:(s`max)g;z:c$0N                                    / The statistics; z the null
 (^mn)|(^mx)|f[mn;mx]|((c in"ef")|~0=(s`null)g)&f[z;z]}                         / No statistics keeps; nulls sort lowest, so z is asked too
k)prune:{[e;c;g]if[~#c;:g]                                                      / The row groups of g that every constraint may match
 m:&/{[e;g;p]@[{pr1[x 0;x 1;x 2]};(e;g;p);(#g)#1b]}[e;g]'c                      / One that fails to plan keeps all
 ct[`rg_pruned;(#g)-+/m]                                                        / The counter of row groups ruled out
 g@&m}                                                                          / The kept
k)bat:{[e;n;g;h;t]if[~#g;:()]                                                   / Runs of row groups under h bytes, as (lo;hi)
 g:(0,1+&(~1=(1_g)-(-1)_g)|~(1_t)=(-1)_t)_g                                     / A pruned gap ends a run, and so does a new t, a number for each of g
 ,/{[h;p;r]i:({[h;s;v]$[(0<s 1)&h<s[1]+v;                                       / Cut a run where it passes the cap
   (1+s 0;v);(s 0;s[1]+v)]}[h]\[(0j;0j);p r])[;0]                               / ...never under one row group
   {(*x;1+*|x)}'(0,1+&~(1_i)=(-1)_i)_r}[1|"j"$h;pb[e;n]]'g}                     / ...numbered runs become their first and one past their last

/ ── the streaming proof ────────────────────────────────────────────────────
k)rd:{[d;x]h:*`\:x;$[h~x;x;.Q.hpv[h;@[(d h)$;();()];x];h;x]}                    / The one column of d that name x reads (ts.date reads ts)
k)nq:{[d;x],/{[d;x]{[d;x]$[x in!d;x;*`\:x]}[d]'rd[d]'(),.Q.ql x}[d]'$[99=@x;    / The columns a clause reads: a by or select dict, an
 . x;x]}                                                                        / ...exec's list or name, a where list
k)rlv:(+;-;*;%;&;|;=;<;>;^;$;-:;~:;^:;_:;%:;$:;abs;sqrt;log;                    / The row-local verbs
 exp;sin;cos;tan;asin;acos;atan;sinh;cosh;tanh;in;within;                       / ...the answer for a row needs that row alone
 like;div;xexp;.q.neg;.q.not;.q.null;.q.string;.q.floor;                        / ...the .q names stand for their definitions, as a parse tree holds them
 .q.ceiling;.q.signum;.q.reciprocal;.q.mod;.q.xbar;.q.xlog;                     / ...signs, inverses, remainders, steps and logarithms
 .q.upper;.q.lower;.q.and;.q.or)                                                / ...no sum and no sort: those look at other rows
k)eal:rlv,(#:;*:;last;|/;&/;+/)                                                 / ...and the verbs that `each` may put on a row: its text or list is the row's own
k)dp:{|/(rd[CL]'(),.Q.ql x)in`i,!CL}                                            / Does x read the rows; if not, it is one value
k)hd:{$[.Q.qb x;1b;$[(?)~h:*x;4=#x;.q.each~h;(3=#x)&.Q.IN[x 1;eal];             / Is x built of maps, distinct and lists alone,
  0=@h;$[(*lem)~*h;                                                             / ...f each column, for an f of that list
  (&/.Q.IN[;rlv]'1_h)&~|/.Q.IN[;(in;within;like;$)]'1_h;0b];                    / ...so asking its value writes nothing
  .Q.IN[h;rlv,(?:;enlist;,)]];                                                  / ...or distinct, enlist or join
 &/hd'1_x;0b]}                                                                  / ...and so are all its operands
k)now:{$[99=t:@x;(!x)!now'(. x);0=t;$[0=@w:now'x;w;x];~-11=t;x;                 / A clause with the names of .z that stand for one value, as .z.p,
 ~($x)like".z.*";x;~0>@v:. x;x;-11=@v;,v;v]}                                    / ...replaced by it: each batch would ask again, and get another time
k)ask:{[r;x]$[2~r;~10=@.[{-6!(.;?;,(rgt . x,0 0;();();y))};x;""];               / r 2: is tree x, on no rows, other than one text
 0>t:@x:$[99=@x:-6!x;. x;x];1b;r;0b;0=t;&/1b,0>@:'x;                            / Else: is x's value one that a row may meet:
 t within 1 76]}                                                                / ...an atom, or right of in, within, like a list of atoms
k)tx:{AV,:,(2;(EB;x));1b}                                                       / Note tree x for that test
k)rt:{$[.Q.qb x;dp x;@[x;0;:;|/*:'x:rt'x]]}                                     / Which nodes of x read the rows: x's shape, a node's answer at its head
k)rl:{[r;x]$[hd x;rk[r;x;rt x];0b]}                                             / THE PROOF: x on a batch is the batch's rows of x
k)rk:{[r;x;t]$[~*t;[AV,:,(r;x);1b];~r;0b;.Q.qb x;1b;                            / One value: noted, asked once, last; a column: yes
 .Q.IN[h:*x;(?:;enlist;,)];0b;                                                  / Distinct and lists are not row by row
 .q.each~h;rk[1b;x 2;t 2];                                                      / f each x is row by row when x is
 ~$[h~(?);(*t 1)|&/*:'t 2 3;                                                    / ?[c;x;y] is as long as c, or as x and y
  h~($);$[*t 1;0b;tx x 2];(like)~h;tx x 1;1b];0b;                               / A text is one value to $ and like, not a row each
 .Q.IN[h;(in;within;like)];rk[1b;x 1;t 1]&rk[0b;x 2;t 2];                       / Their right side is the same for every batch
 &/rk[1b]'[@[x;0;:;1b];t]]}                                                     / A map: every operand row by row
k)ra:{$[.Q.qb x;~dp x;.Q.IN[*x;rlv];&/ra'1_x;~dp x;0b;                          / The same for an aggregate clause: maps of
 .Q.qk x;rl[1b;x[2;1]];.Q.qd x;rl[1b;x[1;1]];                                   / ...the first or last n, or a count of distinct
 .Q.IN[*x;.Q.a0]&~.q.med~*x;&/rl'[1b;1_x];0b]}                                  / ...or an aggregate that joins (med does not)

/ ── the row groups that clauses leave ───────────────────────────────────────
k)no:{'NS,"-toolarge"}                                                          / The one refusal of a query over the budget
k)yes:{if[~&/1b,x;no[]]}                                                        / Proved, or refused
k)ini:{[k;e;n]CL::(e`cols)!e`types;EB::(k;e;n);AV::();}                         / What the proof reads, and where it notes what to ask
k)gr:{[e;c]p:c@&~dp'c;yes ask .'AV;v:{-6!x}'p;yes -1h=@:'v;                     / The row groups that proved clauses c leave; p first: asking can run a view, whose select sets CL
 $[&/1b,v;prune[e;c;!#e`rg];0#0]}                                               / ...a clause that reads no row is one boolean, for all rows or for none

/ ── the first rows in some order ────────────────────────────────────────────
k)bt2:{[e;n;g]bat[e;n;g;B[]%2;$[`turn in!e;(e`turn)g;(#g)#0]]}                  / The row groups g as runs of at most half the budget
k)rgs:{[k;e;n;g]w:bt2[e;n;g];,/{[k;e;n;w]rgt[k;e;n;*w;w 1]}[k;e;n]'w}           / Columns n of the row groups g, as one table
k)lo1:{[k;e;x;j;g]i:(e`cols)?x;s:(e`stats)i;u:(s`min`max)[;g]                   / For each of g a value that none of its rows in column x comes before
 if[~((e`types)i)in"ef";if[~|/(|/^u)|~0=(s`null)g;:u j]]                        / ...from the statistics, if they are there and no row is null
 f:({$[|/^x;*x@&^x;&/x]};|/)j;                                                  / ...else from the rows: up, a null comes first; j: down
 w:bt2[e;,x;g];,/{[k;e;x;f;w]v:rgt[k;e;,x;*w;w 1]x;                             / ...a window at a time
  f'(0,-1_+\(e`rg)(*w)+!w[1]-*w)_v}[k;e;x;f]'w}                                 / ...cut at the row groups
k)fst:{[k;e;c;x;j;n;g]u:lo1[k;e;x;j;g];o:$[j;>u;<u];g@:o;u@:o;                  / The rows that are the first n by column x, where c holds: the best row groups come first
 m:?x,nq[CL;c];c@:&dp'c;z:1|_(B[]%2)%1||/pb[e;m]g;                              / m: the columns to test; z: the most row groups in one step
 q:(k;e;c;x;j;n;g;u;m;0,+\e`rg;z);                                              / ...and the first row of each
 (fs1[q]/[{[q;s]$[~(s 2)<#q 6;0b;(q 5)>#*s;1b;                                  / On while a row group is left and rows are missing...
  ~($[q 4;<;>])[(q 7)s 2;*|*s]]}[q];(();0#0;0;16)])1}                           / ...or its best is no worse than the n-th; an equal one can come earlier in the file
k)fs1:{[q;s]v:*s;h:~(q 5)>#v;i:(s 2)+!(s 3)&(#q 6)-s 2;                         / One step; s: values, rows, row groups done, how many now
 if[h;i@:&~($[q 4;<;>])[(q 7)i;last v]];g:(q 6)i;g@:<g;                         / ...h: n rows are held, so worse row groups are left out
 t:rgs[q 0;q 1;q 8;g];                                                          / ...the columns, in the order of the file
 w:$[h;,(((lem;gem)q 4);q 3;last v);()],q 2;                                    / ...the cheap test against the n-th goes before the clauses
 w:-6!(.;?;,(t;w;();`i));l:0,-1_+\((q 1)`rg)g;b:l bin w;                        / ...which are asked once, for the places of the rows
 v,:(t q 3)w;p:(s 1),((q 9)g b)+w-l b;                                          / ...counted from the start of the source
 o:<p;v@:o;p@:o;o:((q 5)&#v)#$[q 4;>v;<v];                                      / Equal values stand in the order of the file
 (v o;p o;(s 2)+(s 3)&(#q 6)-s 2;(q 10)&2*s 3)}                                 / ...and the next step takes twice as many
k)at:{[k;e;n;p]if[~#p;:rgt[k;e;n;0;0]];r:0,+\e`rg;b:r bin p;                    / Columns n of the rows p, which ascend
 g:?b;if[B[]<2*psz[e;n;g];no[]];                                                / ...only the row groups that hold one
 rgs[k;e;n;g](0,-1_+\(e`rg)g)[g?b]+p-r b}                                       / ...then the rows
k)tp1:{[t;c;b;a;n;o;j;m]k:reg src t;e:own[S k;-108!t];gone[e;m];                / The rows as they stand, in the order of the one column o 1
 ini[k;e;m];yes rl'[1b;c];g:gr[e;c];x:o 1;                                      / ...when the clauses go row by row
 p:$[#g;fst[k;e;c;x;j;n;g];0#0];                                                / ...the rows first, the other columns after
 chk[e]@?[at[k;e;m;p@<p];();b;a;n;o]}                                           / ...L puts them in order, as ever
k)top:{[t;c;b;a;n;o]c:now c;k:reg src t;d:(e`cols)!(e:S k)`types;w:-108!t       / ?[t;c;b;a;n;o], where a row is fetched only if it can be among the n
 m:nq[d;o],nq[d;b],$[#a;nq[d;a];w];if[~&/m in w;:?[mt t;c;b;a;n;o]]             / m: the columns it reads; a row number needs the whole table
 m:w@&w in m:m,nq[d;c];if[&/ck[k;]'[m]in!C;:?[mat[k;m];c;b;a;n;o]]              / All of them are in the cache: L picks there
 if[(b~0b)&(~0<@n)&(2=#o)&$[#a;&/-11=@:'. a;1b];                                / Rows as they stand...
  if[(-11=@x:o 1)&0<n;j:(<:;>:)?*o;if[(j<2)&(d x)in pst;                        / ...in the order of one column, up or down
   r:.[tp1;(t;c;b;a;n;o;j;m);{if[x~"stop";'x];x}];if[~10=@r;:r]]]]              / ...a query it does not serve goes the long way, which has the error too
 ?[sel[t;c;0b;m!m];();b;a;n;o]}                                                 / L picks from the rows left, in the file's order as ever
