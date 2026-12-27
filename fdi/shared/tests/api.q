/ api.q: .pq and .ch have one set of functions. The same rows go through every
/ function of both plugins, and the answers must be equal by their bytes, the
/ errors equal after the prefix (pq-, pq_ or ch-, ch_). A name that only one of the
/ two namespaces has is a failure, unless it stands below with its reason.
/ .
/   l api.q       $L_PQ_LIB and $L_CH_LIB: the two libraries
/   API_DROP=x    takes the name x out of .ch first: then the test has to fail
/ .
/ Both come from this repository: ../../parquet/pq.q and ../../clickhouse/ch.q.
R:{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"../../"                / the plugins' folder
system"l ",R,"clickhouse/tests/t.q"                                             / the counts, a directory of its own, the last line
R:dir,"../../";q1:R,"parquet/pq.q"                                              / whole paths from here on
.pq.budget:12345j;.ch.budget:54321j                                             / a user can set these before the first use
system"l ",q1                                                                   / it ends in 'pq-lib without a library
system"l ",R,"clickhouse/ch.q"                                                  / it ends in 'ch-lib without a library
.pq.has[];                                                                      / both libraries are bound
T["a budget set before the load stands: ",-3!r;                                 / neither load may reset it
 12345 54321j~r:(.pq.budget;.ch.budget)]                                        / as set above
.pq.budget:.ch.budget:0j                                                        / the default again
if[count d:getenv`API_DROP;![`.ch;();0b;enlist`$d]]                             / the proof that a lost name is seen

bad:{[p]n:".",string p;L:`$n,".L";l:get L;L set D,"bad";                        / a file that is no library
 r:@[get`$n,".bnd";`$string[p],"_read";{x}];L set l;r}                          / bound as at the load, then the good one again
F["bad.so"]0:enlist"no";                                                        / a line of text
{[p]T[string[p],": a wrong library is said by name: ",-3!r;                     / the user learns which file
 has[r:bad p;(string[p],"-lib: ",D,"bad.so: ";"of this L's release)")]]         / and what to do
 }each`pq`ch;                                                                   / with one text
/ ── 1. the names ──────────────────────────────────────────────────────────────
PUB:`read`write`stream`meta`rg`raw`budget`st`st0`stat`clear`reg`unreg`src`lib   / what the guides describe...
PUB,:`has                                                                       / ...is there in both
nm:{1_key x}each`pq`ch!`.pq`.ch                                                 / every name of each
xw:([]p:0#`;n:();why:());ex:{[p;n;why]xw::xw,enlist`p`n`why!(p;n;why)}          / the exceptions: a plugin, its names, the reason
ex[`pq;`FL`pc`pz`pq0`pcp`pzp;                                                   / Parquet
 "asks an older library whether it knows `codes and `zip"];                     / ClickHouse's comes with its q file
ex[`ch;`sfp`fdp`unpk1`mko;"long texts as lists: the option `strings"];          / no such option in Parquet
ex[`ch;`ab0`clear0;"a source can be a directory"];                              / a MergeTree table, whose files come and go
ex[`ch;`runs`wn`rgt0`dc`iscnt`ia;                                               / more of the planner
 "blocks are left out by their bounds within the budget too"];                  / they are small
ex[`ch;`evq`fus`evf`ua0`pmap`lm2;"the parts of a query run on the workers"];    / its library reads one block on one thread
ex[`ch;`rgr`gpl`grp`gtx;"a group by a text goes by its code"];                  / Parquet's texts are coded symbols, which L groups itself
only:{[a;b](nm[a]except nm b)except raze exec n from xw where p=a}              / names of a that b lacks, without a reason
{[a;b]T["in .",string[a]," alone: ",-3!r;0=count r:only[a;b]]}.'                / none
 (`pq`ch;`ch`pq);                                                               / both ways
{T["the function .",string[x],".",string y;y in nm x]}./:`pq`ch cross PUB;      / one by one
{[r]b:first`pq`ch except a:r`p;                                                 / an exception has to hold
 T["still .",string[a],"'s alone: ",-3!z;0=count z:n where{[a;b;n]              / which do not
  not(n in nm a)&not n in nm b}[a;b]each n:r`n]}each xw;                        / there, and not here
if[fail;fin"API"]                                                               / the rest calls them

/ ── 2. the same calls ─────────────────────────────────────────────────────────
system"mkdir '",D,"pq' '",D,"ch'";                                              / one directory each: the names in them are the same
P:`pq`ch;ns:{value` sv`,x}                                                      / the plugins; the namespace of one
fp:{[p;f]hsym`$D,string[p],"/",f}                                               / file f of plugin p
/ an answer without what has to differ: the prefix of an error, the directory, the scheme
nr:{[p;x]s:string p;$[10h=type x;ssr[$[x like s,"[-_]*";2_x;x];D,s;"DIR"];      / an error, or a path as text
 -11h=type x;`$nr[p]ssr[string x;":",s,":";":SCHEME:"];                         / a path, a handle
 99h=type x;(nr[p]key x)!nr[p]value x;                                          / the two halves of a dictionary
 (type x)in 0 11h;nr[p]each x;x]}                                               / the items of a list
both:{[f]{[f;p]nr[p]@[f;p;{x}]}[f]each P}                                       / what f says of each plugin
cmp1:{[n;f]r:both f;T[n,": ",200 sublist -3!r;(-8!r 0)~-8!r 1];r 0}             / one answer
want:{[n;f;w]T[n,": and that is right";(-8!cmp1[n;f])~-8!w]}                    / ...and which
n:5000;t:([]k:"i"$1 0,2_til n;v:n?100;f:n?1.0;s:n?`a`bb`ccc;                    / ascending but for two rows, so that L finds no attribute
 d:2020.01.01+n?999;z:2020.01.01D0+n?1000000000000;b:n?0b;h:"h"$n?9)            / more types that both formats hold
na:{`#$[(type x)within 20 76h;value x;x]}                                       / a column without its attribute and enumeration
nt:{$[98h=type x;flip na each flip x;99h=type x;nt 0!x;0h>type x;x;na x]}       / ...any answer
t:nt update v:0N from t where 0=k mod 97                                        / nulls
wr:{[p;f;t]ns[p][`write][t;(fp[p;f];(1#`rg)!1#500)]}                            / ten groups, so that bounds and parts are the same
rd:{[p;f]ns[p][`read]fp[p;f]}                                                   / a lazy table on f
want["write gives the file";wr[;"a";t];`:DIR/a];                                / with options
want["write without options";{ns[x][`write][t;fp[x;"plain"]]};`:DIR/plain];     / the short form
wr[;"b";t]each P;wr[;"c";1#t]each P;                                            / two more
system"sleep 0.1";                                                              / a file younger than 20 ms is read anew each time
want["read: all rows";{nt .Q.pqm rd[x;"a"]};t];                                 / the whole table
want["read: a list";{nt .Q.pqm ns[x][`read]fp[x]each("a";"c")};t,1#t];          / in its order
want["read: a pattern";{nt .Q.pqm ns[x][`read]fp[x;"[ab]"]};t,t];               / in the order of the names
want["write takes a lazy table";{ns[x][`write][rd[x;"a"];fp[x;"copy"]];         / written from one file to another
 nt .Q.pqm rd[x;"copy"]};t];                                                    / all of its rows
want["count";{count rd[x;"a"]};n];want["cols";{cols rd[x;"a"]};cols t];         / from the header
want["meta of the table";{exec t from meta rd[x;"a"]};exec t from meta t];      / the types
want["a column";{na rd[x;"a"]`v};t`v];                                          / one
want["get of the handle";{nt .Q.pqm get`$":",s,":",D,(s:string x),"/a"};t];     / the scheme is the plugin's name
QS:("select from x where k<9i";"select sum v,max f,n:count i by s from x";      / rows by the bounds; groups
 "exec sum v from x";"select k,z from x where s=`bb,v>50";                      / one number; two filters
 "select count i from x";"select distinct s from x";                            / the header knows; a list without repeats
 "exec f from x where h=3h";"select med v from x";                              / a column; no way to join medians
 "select from x where i<5";"select sums v from x where b")                      / row numbers; a running sum
bu:{[p;b](` sv`,p,`budget)set b}                                                / set plugin p's budget
{[q;b]cmp1[q," budget ",string b;{[q;b;p]ns[p][`clear][];                       / no column from before
 o:ns[p]`budget;bu[p;b];                                                        / the user's way to set it
 r:@[{nt value["{[x]",x,"}"]y}[q];rd[p;"a"];{x}];bu[p;o];r}[q;b]]}.'            / a refusal is an answer too
 raze QS{(x;y)}/:\:0 20000j;                                                    / in memory, and in parts
want["rg";{nt ns[x][`rg][fp[x;"a"];`k`v;2;4]};                                  / two groups
 select k,v from t where k within 1000 1999i];                                  / their rows
want["stream";{ns[x][`stream][fp[x;"a"];fp[x;"tab"]]};n];                       / the number of rows
want["...the table it made";{nt select from get` sv fp[x;"tab"],`};t];          / in a directory
want["...over that table";{ns[x][`stream][fp[x;"c"];fp[x;"tab"]]};1];           / it is replaced

/ ── 3. the registry, the cache, the counters ──────────────────────────────────
MK:`files`cols`types`rows`rg`bytes`stats`ubytes`enc`ids                         / what meta answers; .ch adds more
want["meta: its keys";{10#key ns[x][`meta]fp[x;"a"]};MK];                       / in this order
cmp1["meta: the facts";{(5#MK)#ns[x][`meta]fp[x;"a"]}];                         / sizes differ by format
hd:{ns[x][`src]rd[x;"a"]}                                                       / the handle of a
want["src and reg: a handle";hd;`:SCHEME:DIR/a];                                / the path in it
want["reg of a handle";{h~ns[x][`reg]h:hd x};1b];                               / itself
want["unreg";{h:ns[x][`src]l:rd[x;"a"];ns[x][`unreg]h;                          / forget it
 a:h in key ns[x]`S;c:count l;(a;c;h in key ns[x]`S)};(0b;n;1b)];               / a table held on the path registers it again
want["has";{ns[x][`has][]};(`read`write`stream`meta`rg)!11111b];                / every call
want["lib: a path without .so";{l:ns[x][`lib][];                                / a function
 (10h=type l)&(not()~key hsym`$l,".so")&not l like"*.so"};1b];                  / the bound file
cmp1["clear, st0, then one column";{ns[x][`clear][];ns[x][`st0][];              / from nothing
 r:sum rd[x;"a"]`k;(key a;`bytes_read _ a:ns[x]`st)}];                          / four counters; bytes are what each format says a column decodes to
cmp1["stat";{s:ns[x][`stat][];(key s;s`cols;s`budget;                           / one column, the default budget
 s[`cbytes]=s[`st]`bytes_read)}];                                               / what was read is what is kept
(` sv(hsym`$D,"splay";`))set([]a:1 2 3);                                        / a splayed table is no plugin's
r:@[.Q.pqm;get hsym`$D,"splay/";{x}];                                           / its handle is a directory
T["pqm of a splayed table: ",-3!r;"pq-arg"~r]                                   / an error, not the table itself
want["st0";{ns[x][`st0][];value ns[x]`st};4#0];                                 / zero again
rw:{[p;f;a]ns[p][`raw;f]a}                                                      / call f of the library: it takes one list
want["raw.meta";{rw[x;`meta;1#fp[x;"a"]]`rows};n];                              / files
want["raw.read";{rw[x;`read;(1#fp[x;"a"];1#`k)]};select k from t];              / ...columns
want["raw.rg";{rw[x;`rg;(1#fp[x;"a"];1#`k;0;1)]};select k from t where k<500i]; / ...from, to
want["raw.write";{rw[x;`write;(t;fp[x;"raw"])]};`:DIR/raw];                     / a table, a file
want["raw.stream";{rw[x;`stream;(fp[x;"a"];fp[x;"tab2"];0#`)]};n];              / a file, a directory, the old names

/ the first use in an L that has loaded neither: each plugin's folder, as a release has it
E:.z.X 0;if[(any"/"=E)&not"/"=E 0;E:first[system"pwd"],"/",E]                   / this L
sh:{system"(cd '",D,"' && ",x,")"}                                              / in the test's directory
sh"mkdir -p plug/parquet plug/clickhouse";                                      / one a plugin
cq:{[f;d]sh"cp '",R,f,"' '",R,"shared/plan.q' plug/",d,"/"}                     / a q file and the common half
cq'[("parquet/pq.q";"clickhouse/ch.q");("parquet";"clickhouse")];               / each to its place
SO:{[x;d]l:ns[x][`lib][],".so";                                                 / the library that is bound
 l:$["/"=l 0;l;first[system"pwd"],"/",l];                                       / by its whole path
 sh"cp '",l,"' plug/",d,"/";D,"plug/",d,"/",(1+last where"/"=l)_l               / a copy beside the q file, where L looks for that
 }'[P;("parquet";"clickhouse")];                                                / the two paths
EV:"L_PQ_LIB='",SO[0],"' L_CH_LIB='",SO[1],"' ";                                / where the two libraries are
new:{[p;l]h:"h:`$\":",string[p],":",D,string[p],"/a\"";                         / the handle of file a
 F["new.q"]0:(h;"r:@[{",l,"};h;{x}];-1(-3!r);exit 0");                          / a script with one query
 last sh EV,"'",E,"' new.q -s 2 < /dev/null 2>&1"}                              / what it prints last
nw1:{[n;l;w]T["a new L, ",n,": ",-3!r;all(-3!w)~/:r:new[;l]each P]}             / both, and right
nw1["get of a handle";"exec sum v from get x";sum t`v];                         / the handle alone
nw1["count of a table held";"count flip(1#`v)!x";n];                            / L asks the plugin
nw1["a select";"value exec sum v by b from flip(`k`v`b!x)where k<3000i";        / by its hook
 value exec sum v by b from t where k<3000i];                                   / ...as in memory
{[p;q]T["the first raw call of .",string[p]," in peach: ",-3!r;(-3!4#n)~        / a worker can bind nothing
 r:new[p;"system\"l plug/",q,"\";{sum .",string[p],                             / so the load has to
  ".raw.meta[x]`rows}peach 4#enlist ",-3!fp[p;"a"]]]}.'                         / the rows of one file, four times
 flip(P;("parquet/pq.q";"clickhouse/ch.q"));                                    / both alike
{[p;o]T["pqm loads .",string[p]," after .",string[o],": ",-3!r;(-3!sum t`v)~    / a table over a handle whose plugin is not there
 r:new[p;".",string[o],".has[];sum(.Q.pqm flip(1#`v)!x)`v"]]}.'(P;reverse P);   / the other one brought .Q.pqm

/ ── 4. the errors ─────────────────────────────────────────────────────────────
er:{[n;f]r:both f;T[n,": ",300 sublist -3!r;(10h=type r 0)&(~). r]}             / an error, and the same
er["no file";{rd[x;"none"]}];er["no file for a pattern";{rd[x;"zz*"]}];         / nothing to read
er["a list with one that is not there";{ns[x][`read]fp[x]each("a";"none")}];    / the others do not hide it
h9:{`$":",string[x],":@99"}                                                     / a list that nobody registered
er["an unknown handle";{ns[x][`reg]h9 x}];er["...in get";{count get h9 x}];     / by a function, by L
er["a wrong argument";{ns[x][`read]5}];                                         / no path
{[a]er["write with ",-3!a;{[a;p]ns[p][`write][t;(fp[p;"e"];a)]}a]}each(         / options, one mistake each
 (1#`foo)!1#1;(1#`rg)!1#0;(1#`rg)!1#-5;(1#`rg)!1#`a;(1#`rg)!1#1.5;              / an unknown one; rows of a group
 (1#`codec)!1#5;(1#`level)!1#`x;`codec`level!(`zstd;99);                        / a wrong type; out of range
 `codec`level!(`zstd;0));                                                       / the least level is 1
cd:both{ns[x][`write][t;(fp[x;"e"];(1#`codec)!1#`nope)]};                       / each names its own codecs
T["an unknown codec: ",-3!cd;(10h=type cd 0)&                                   / an error
 (~). {(first ss[x;"(want"])#x}each cd];                                        / the same words before them
er["raw.read: an unknown option";{                                              / as in write
 rw[x;`read;(1#fp[x;"a"];1#`k;(1#`foo)!1#1b)]}];                                / by its name
er["raw.read: an unknown column";{rw[x;`read;(1#fp[x;"a"];1#`zz)]}];            / it is named
er["raw.read: no such file";{rw[x;`read;(1#fp[x;"none"];1#`k)]}];               / and the system's reason
l:rd[;"b"]each P;wr[;"b";delete k from t]each P;                                / the file is replaced under a table that is held
er["a held table without its column";{select from l P?x where k<3i}];           / the file is named
er["...in memory";{.Q.pqm l P?x}];                                              / all columns
want["...the other columns";{exec sum v from l P?x};sum t`v];                   / are read
/ ── 5. names that a file or a table cannot hold ────────────────────────────────
/ Parquet text is UTF-8, ClickHouse text any bytes; a symbol file ends each name
/ with a zero byte. What does not fit is an error, never another table.
bs:([]j:til 3;s:`$("ok";"caf\351";"fin"));                                      / the second is Latin-1
r:@[.pq.write[bs];(fp[`pq;"latin"];(1#`codec)!1#`none);{x}];                    / this wrote a null
T["pq: a symbol that is not UTF-8: ",-3!r;                                      / an error that names the column
 has[r;("pq_write: column s: ";"UTF-8")]];                                      / and says why
T["...and no file";()~key fp[`pq;"latin"]];                                     / nothing is left behind
.ch.write[bs;fp[`ch;"latin"]];system"sleep 0.1";                                / every byte
T["ch: the same symbols";bs~nt .Q.pqm rd[`ch;"latin"]];                         / come back
zf:{[p;o]f:fp[p;"zero"];ns[p][`write][([]s:`a`bXc`d;j:til 3);(f;o)];            / a file with a text to change
 b:read1 f;f 1:@[b;1+ss["c"$b;"bXc"];:;0x00];f};                                / the X is a zero byte now
ZO:P!((`codec`dict`stats)!(`none;0b;0b);(1#`codec)!1#`none);                    / plain bytes, so that it can be found
zs:{[p]f:zf[p;ZO p];system"sleep 0.1";                                          / as another program could write it
 @[ns[p][`stream][f];fp[p;"ztab"];{x}]}each P;                                  / this gave 3 rows and 4 names
{T[string[x],": a zero byte in a streamed name: ",-3!y;$[10h=type y;            / an error in both
  y like"*_stream: column s: a symbol cannot hold a zero byte";0b]];            / with the column
 T["...and no table";()~key fp[x;"ztab"]]}'[P;zs];                              / nothing is left behind
dt:"z"$-3000+10000?12000f;dt[0]:0Nz;                                            / datetimes with every fraction, before and after 2000, and a null
.pq.write[([]z:dt);fp[`pq;"dt"]];system"sleep 0.1";                             / stored as timestamps
T["pq: a datetime is the timestamp of L's own cast";                            / to the last nanosecond
 ("j"$"p"$dt)~"j"$(nt .Q.pqm rd[`pq;"dt"])`z];                                  / as whole numbers, which compare exactly
st:{[x]f:fp[x;"s*r"];ns[x][`write][t;f];ns[x][`write][1#t;fp[x;"sbr"]];         / a file whose own name holds a *, and one that the pattern fits
 (count ns[x][`read]f;count ns[x][`read]fp[x;"s[b]r"])};                        / by its name, and by a pattern
T["a file by its exact name, * and all: ",-3!r;all(n,1)~/:r:st each P];         / the name goes before the pattern
/ ── 6. a query in parts is one query ───────────────────────────────────────────
tb:([]j:til 5000;v:til 5000);PW:`;CO:(1#`rg)!1#500;                             / ten groups; PW: the plugin whose file is changed
bg:{[p;n]$[p=`pq;.pq.budget:n;.ch.budget:n]};                                   / the budget in bytes
wt:{[p;nm;t]ns[p][`write][t;(fp[p;nm];CO)];system"sleep 0.1";                   / write a file, old enough to be remembered
 ns[p][`clear][];ns[p][`read]fp[p;nm]};                                         / read it, with nothing in memory
{[p]l:wt[p;"parts";tb];bg[p;20000j];                                            / half of one column
 r:count distinct exec z from select z:.z.p,j from l where 0=j mod 10;          / how many times the answer has
 bg[p;0j];T[string[p],": one .z.p for all parts: ",-3!r;1=r]}each P;            / one, as in memory
lim::{0*$[null x;0;count wt[x;"swap";update neg v from tb]]}PW;                 / a view that replaces the file while the query is planned; its value is 0
{[p]PW::`;l:wt[p;"swap";tb];bg[p;20000j];PW::p;                                 / the view has to be asked again
 r:@[{exec sum v from x where j>=lim};l;{x}];bg[p;0j];                          / the plan is of the old file, the rows are of the new one
 T[string[p],": a file replaced under a query in parts: ",-3!r;                 / in both plugins
  $[10h=type r;any r like/:("*changed*";"*replaced*");0b]]}each P;              / an error, never a sum of either
PW:`;j:50;                                                                      / a global with the name of a column
lw::exec max w from LB where w<8                                                / a view over another lazy table
{[p]LB::wt[p;"other";([]w:til 20)];l:wt[p;"parts";tb];                          / so the view is asked during the plan
 T[string[p],": a view over another table in a where: ",-3!r;                   / its own select must not change the plan
  til[7]~r:asc exec v from l where j<lw]}each P;                                / seven rows, not none
tc:([]g:50000#0 1 2;v:50000#til 100);                                           / no text column: no format takes one
{[p]l:wt[p;"const";tc];bg[p;200000j];                                           / too little memory for a whole column
 r:@[{[t;e]nt select v,c:e from t where v>90}[l];"C";{x}];bg[p;0j];             / a written letter for every row
 T[string[p],": a letter as a column, in parts: ",$[10h=type r;r;""];           / it is a quoted letter in the query, and stays one
  r~nt select v,c:"C"from tc where v>90]}each P;                                / as from the table in memory
far:{[p;v]f:fp[p;"far"];ns[p][`write][o:([]a:1 2);f];                           / a value that no file can hold...
 r:.[ns[p]`write;(([]a:1 2 3;u:v);f);{x}];system"sleep 0.1";                    / ...in one column of two
 T[string[p],": a value past the format's last: ",-3!r;$[10h=type r;            / never a null in silence
  (r like string[p],"_write: column u: *")and(r like"* is outside *")&          / the column is named, and the value
   o~nt rd[p;"far"];                                                            / and the old file is there
  0b]]};                                                                        / a written file is the fault
FV:(2026.01.01D0,0Np,0Wp;2026.01.01D0,2262.04.12D0,0Np;2026.01.01 0Nd 0Wd;      / with a null beside it
 0Np,-0Wp,2026.01.01D0;3#-0Wp;0Nd,-0Wd,2026.01.01;3#-0Wd;3#0Wp;3#0Wd);          / the other end, and each alone
{[p]far[p]each FV}each P;                                                       / both writers refuse the same
far[`pq]each"z"$(2026.01.01D0,0Np,0Wp;2262.04.13D0,0Np,2026.01.01D0);           / .ch keeps a datetime as it is
far[`pq]"z"$0n -0w 1f;                                                          / the other end of a datetime
{[p]v:2262.04.11D23:47:16.854775807,1900.01.01D0,0Np;                           / the last one that fits, and the first for .ch
 ns[p][`write][([]u:v);fp[p;"ends"]];system"sleep 0.1";                         / no error
 T[string[p],": the last timestamp that fits";v~nt exec u from rd[p;"ends"]]    / comes back, as does the null
 }each P;                                                                       / from both
{[p]g:1_string f:fp[p;"pipe"];system"mkfifo '",g,"'";                           / a name that is not a file's
 r:.[ns[p]`write;(([]a:1 2);f);{x}];                                            / nobody reads it: an open would wait for ever
 k:first system"test -p '",g,"' && echo yes || echo no";                        / what is there now
 T[string[p],": a pipe stays a pipe: ",-3!r;$[10h=type r;                       / refused
  (r like"*not a regular file")and"yes"~k;0b]];system"rm '",g,"'"}each P;       / and still there
/ ── 7. a file that is none, and a file that grows too large ───────────────────
/ Each can stop the whole program: an open that waits for ever, and the signal
/ for a write past the limit of a file's size (ulimit -f). So a function runs in
/ an L of its own, which ends after a minute; the signal has its default there,
/ whatever the shell that runs this test has set. It gives what L printed.
own:{[pre;f;p]F["own.q"]0:((string f),"`",string p;"-1\"END\";exit 0");         / END: L goes on after all of them
 sh pre,EV,"$(command -v timeout >/dev/null && echo timeout --foreground ",     / a Mac has none
 "-s KILL 60) perl -e '$SIG{XFSZ}=q(DEFAULT);exec@ARGV' '",E,                   / L has a SIGALRM of its own
 "' own.q -s 8 < /dev/null 2>&1 || true"}                                       / with workers: they write, too
nof:{[p]s:string p;(value".",s,".has")[];N:value` sv`,p;                        / the functions of one plugin
 {[N;s;f]d:":",s,"/";f:`$d,g:f;g:`$d,(-1_g),"[",(-1#g),"]";                     / g: a pattern that finds f
  o:`$d,"out";h:`$":",s,string f;k:1#`k;R:N`raw;                                / o: a table that must not come
  c:((N`read;f);(N`read;g);(N`read;(`$d,"a"),f);({count get x};h);              / as a user reads
   (N`meta;f);(N`rg;f;k;0;1);(N`stream;f;o);(R`meta;1#f);                       / the footer, a window, a table
   (R`read;(1#f;k));(R`rg;(1#f;k;0;1));(R`stream;(f;o;0#`)));                   / the library itself
  -1{[c]$[10h=type r:.[c 0;1_c;{x}];r;"no error"]}each c;                       / what each of them says
  }[N;s]each("pip";"lnk";"nul");}                                               / for each of the three
{[p]s:string p;sh"cd ",s,"; mkfifo pip; ln -s pip lnk; ln -s /dev/null nul";    / nobody writes to the pipe
 o:own["";nof;p];b:(-1_o)where not(-1_o)like s,"_*: not a regular file";        / the ones that say something else
 T[s,": a pipe, a link to it, a device are no files: ",-3!(count o;b);          / 33 calls and END
  (34=count o)&("END"~last o)&0=count b];                                       / none waits, and none ends L
 T[s,": ...and no table comes of it";()~key fp[p;"out"]]}each P;                / nor a part of one
big:{[p]s:string p;(value".",s,".has")[];N:value` sv`,p;d:":",s,"/";            / under a limit
 w:{[N;f]N[`write][get`:g;(f;(1#`codec)!1#`none)]}[N];                          / 19 MB of numbers
 m:{-1$[10h=type x;x;"no error"];};                                             / what a call says
 m each@[w;;{x}]each`$d,/:("lim";"new");                                        / over a file, and to a new name
 m .[N`stream;`$d,/:("big";"ltab");{x}];}                                       / and over a table
{[p]s:string p;m:1200000;F["g"]set g:([]k:til m;v:m?0W);                        / no codec: 19 MB
 N:ns p;N[`write][g;fp[p;"big"]];N[`write][1#t;fp[p;"lim"]];                    / a large file, and the old one
 N[`stream][fp[p;"lim"];fp[p;"ltab"]];                                          / the old table
 at:{sh"ls -AR ",x,"; cat ",x,"/lim ",x,"/ltab/* | cksum"};b:at s;              / every name, and what must stay as it is
 o:own["ulimit -f 8192;";big;p];n:("lim";"new";"ltab");                         / 4 or 8 MB, as the shell counts; a packed L unpacks itself first
 T[s,": past the limit of a file's size: ",-3!o;(4=count o)&("END"~last o)&     / L goes on
  all{[s;x;n]has[x;(s,"_";s,"/",n;"File too large")]}[s]'[3#o;n]];              / the error names the file
 T[s,": ...what was there is there, and no scratch file";b~at s]}each P;        / byte for byte

/ ── 8. the first rows of an order ──────────────────────────────────────────────
tn:([]p:0Np,2026.01.01D0+(4999?300)*1000000000;s:5000?`a`bb``c;                 / many equal values, nulls first
 j:5000?0N 1 2 3 4 5 6 7;f:5000?0n -0w 1 2.5;k:til 5000;                        / k tells which of the equal ones came
 d:5000?2026.01.01+til 9);                                                      / nine days
QN:(((>;`k;100);10;(<:;`p));((>;`k;100);10;(>:;`p));                            / (where; how many; the order)
 ((=;`s;enlist`bb);7;(<:;`j));((<;`j;4);3;(>:;`s));                             / nulls, names
 ((>;`k;0);9;(<:;`f));((>;`k;0);9;(>:;`f));((<;`k;5);10;(<:;`d));               / a NaN, an infinity; fewer rows than asked for
 ((<;`k;0);10;(<:;`d));((>;`k;9);10;(<:;(neg;`j)));                             / no row at all, an order that is no column
 ((>;`k;9);10;(iasc;`j));((>;`k;9);-4;(<:;`p));((>;`k;9);5 6;(>:;`j));          / nor a plain direction; the last ones, a range
 ((>;`k;9);0;(<:;`p));((>;`k;9);9999;(<:;`p)));                                 / none, more than there are
AN:(();`k`p!`k`p;(1#`x)!enlist(+;`k;1);(1#`x)!enlist(sum;`k));                  / all columns, two, one made of another, a sum
top1:{[h;t;c;n;o;a].[h;(t;enlist c;0b;a;n;o);{x}]};                             / the hook as L calls it
{[p]l:wt[p;"topn";tn];h:.Q.fdi[p]6;                                             / the hook that takes `select[n;<c]
 {[p;l;h;x]r:nt top1[h;l]. x;w:nt top1[{[t;c;b;a;n;o]?[t;c;b;a;n;o]};tn]. x;    / each against the table in memory
  T[string[p],": the first rows of an order: ",-3!x;r~w]}[p;l;h]each            / the same rows, in the same order
  QN cross enlist each AN}each P;                                               / 56 for each plugin
GA:(tn;enlist(>;`k;9);(1#`s)!1#`s;(1#`x)!enlist(sum;`k);2;(>:;`x));             / a group has its order after the sums, so each row counts
{[p]T[string[p],": the first groups of an order";                               / the same groups as in memory
  .[?;GA]~.[.Q.fdi[p]6;@[GA;0;:;wt[p;"topg";tn]]]]}each P;                      / in the same order
fin"API"                                                                        / the last line
