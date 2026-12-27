/ test_ch_load.q: what a load of ch.q may do. It changes no setting of the
/ process and no .q or .z name; a second load keeps sources, cache, counters and
/ the tables made before; without a library that binds, the load and every raw
/ call say why.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"t.q"          / the helpers alone: the first load is itself the test
CHQ:dir,"../ch.q"                                                               / the plugin's q file
ld:{@[{system"l ",x;`ok};x;{x}]}                                                / load a file: `ok or the error
eq:{(-8!x)~-8!y}                                                                / equal to the last bit

/ ── 1. nothing of the process changes ─────────────────────────────────────────
zn:`.z.pg`.z.ps`.z.ph`.z.pp`.z.po`.z.pc`.z.ts`.z.exit`.z.vs`.z.pw`.z.ws`.z.bm   / every handler
hk:`fdi`fda`pqm                                                                 / what a load sets in .Q: the hooks by plugin, the plugins to find, a lazy table's rows
gl:"gPcCtWo"                                                                    / the settings that are a letter
snap:{(system each gl;{@[value;x;`unset]}each zn;-3!value`.q;                   / settings, handlers, .q...
 (asc key`.Q)except hk;-3!hk _ value`.Q;.Q.fdi`pq;key`)}                        / ...the names and values of .Q, the other plugin's entry, the namespaces
.z.pc:{x};system"P 5"                                                           / a handler and a setting that are not the defaults
s0:snap[]                                                                       / before
T["not loaded yet: L knows its file only";(11h=type .Q.fdi`ch)&not`ch in key`]  / the engine's own table
T["the first load: ",-3!r;`ok~r:ld CHQ]                                         / the hooks go in here
s1:snap[]                                                                       / after
{T["a load leaves ",x," as it was";y]} .'                                       / a row a part of the snapshot
 flip(("the settings ",gl;"every handler";                                      / named one by one
 ".q";"the names in .Q";".Q but its hooks";"the Parquet hooks");-1_s0~'s1);     / so a failure says which
T["it makes one namespace, its own";(asc last s1)~asc(last s0),`ch]             / .pq is neither used nor loaded
T["its seven hooks are in";7=count .Q.fdi`ch]                                   / L need not look for it again
T["no name in the root";not any key[`.]like"ch*"]                               / all of it is in .ch

/ ── 2. a second load keeps what the first one made ────────────────────────────
src:([]k:"i"$til 1000;v:1000?100j;s:1000?`a`b`c)                                / a small table
f:F each("a.native";"b.native");.ch.write[src]each f;                           / in two files
system"sleep 0.1";                                                              / a file younger than 20 ms is read anew each time
lz:.ch.read f;l1:.ch.read f 0                                                   / a list of files, which has a number, and one file
q:{@[{select sum v by s from x};x;{x}]}                                         / a query that fills the cache
r0:q lz;.ch.budget:123456789j                                                   / its answer; a budget the user set
st:{(.ch.S;.ch.N;key .ch.C;.ch.st;.ch.budget;.Q.fdi`ch)}                        / sources, next number, cache, counters, budget, the hooks
a:st[]                                                                          / before the second load
T["the cache holds something";0<count .ch.C]                                    / or the next rows prove nothing
T["the second load";`ok~ld CHQ]                                                 / as a script that is loaded again does
{T["a second load keeps ",x;y]} .'flip(("the sources";"the next number";        / what a caller would notice
 "the cache";"the counters";"the budget";                                       / what queries go by
 "the hooks");a~'st[]);                                                         / ...one row a value
T["a table made before it counts";2000=@[count;lz;{x}]]                         / through the hooks again
T["...and answers";eq[r0;q lz]]                                                 / with the same bits
T["a list made after it is another source";                                     / numbers are never used twice
  not(.ch.src lz)~.ch.src .ch.read reverse f]                                   / the files in another order
.ch.budget:0j                                                                   / back to the default

/ ── 3. no library ─────────────────────────────────────────────────────────────
g:.ch.lib[],".so";set1:{setenv[`L_CH_LIB;x]}                                    / the library that binds here; name another one
T["the path without .so";(not()~key hsym`$g)&not g like"*.so.so"]               / .ch.lib[]
T["the library has the five calls";                                             / .ch.has[]
 .ch.has[]~(`read`write`stream`meta`rg)!11111b]                                 / as .pq.has[] says it
L1:D,"late/libl_clickhouse.so";set1 L1                                          / a path that is not there yet
T["a missing library is named: ",-3!r;                                          / no other library is taken instead
 has[r:ld CHQ;("ch-lib: ";"late/libl_clickhouse.so")]]                          / at the load
T["...by a raw call";r~@[.ch.raw.meta;1#f;{x}]]                                 / with the same words
T["...by .ch.lib, and .ch.has says no";(r~@[.ch.lib;::;{x}])&                   / these two ask only for the library
 not any .ch.has[]]                                                             / none of the five
T["...and by a table made before";r~q l1]                                       / no wrong answer from what is left
z:@[count;lz;{x}];T["everything is defined all the same: ",-3!z;                / the error comes last
 (`read in key`.ch)&2000~z]                                                     / and the header is still known
system"mkdir '",D,"late'; cp '",g,"' '",L1,"'";                                 / now it is there
T["a library that comes later is found by the next call";                       / no second load
 1000=@[{sum raze(.ch.raw.meta x)`rg};1#f;{x}]]                                 / the rows of the file
T["...and the old tables answer";(eq[r0;q lz])&all .ch.has[]]                   / their sources are still registered
F["bad.so"]0:enlist"no library";set1 D,"bad.so"                                 / a file that cannot be bound
T["a file that is no library is said at the load: ",-3!r;                       / as one that is absent
 has[r:ld CHQ;("ch-lib: ";"bad.so: ";"release")]]                               / which file, and what to do
T["...and has none of the calls";not any .ch.has[]]                             / without an error
r:@[.ch.raw.meta;1#f;{x}];T["...which say so: ",-3!r;has[r;                     / a first call
 ("ch-lib: ";"bad.so: ")]]                                                      / then L's reason
set1 g;T["the right one again";`ok~ld CHQ]                                      / a path that was found is kept until the next load

/ ── 4. where the library is looked for ────────────────────────────────────────
os:$[`m64~.z.o;"mac";"lin"];cw:system"cd"                                       / the platform's folder; where to come back to
sh:{system"(cd '",D,"' && ",x,")"}                                              / a shell command in the test's directory
PL:("x/own/";"x/own/",os,"/";"x/own/";"x/own/target/release/");                 / the places beside ch.q, in their order
NM:("";"";"-",os,$[`arm~.z.arch;"-arm64";"-x86_64"];"");                        / what the library's name ends in there
sh"mkdir -p none/a/b",raze{" 'a/",x,"'"}each PL;                                / one tree for all, and one with nothing
QF:" '",CHQ,"' '",dir,"../../shared/plan.q' "                                   / the two q files
{system"cp",QF,"'",D,x,"'"}each("a/x/own";"none/a/b");                          / in two folders
at:{[w;x]set1"";system"cd ",w;r:ld D,x;r:$[`ok~r;.ch.lib[];r];                  / load it from directory w, with nothing named: which one is it?
 r:$[r like"ch-lib*";r;first system"(cd '",dn[r],"' && pwd)"];                  / its folder, by its one true name
 system"cd ",cw;set1 g;r}                                                       / and back
dn:{(1+last where x="/")#x}                                                     / the folder of a path
T["none: the error names the variable and the places: ",-3!r;                   / what to do, and what was tried
 has[r:at[D,"none";"none/a/b/ch.q"];                                            / no library beside, above or below
  ("ch-lib: ";"L_CH_LIB";"none/a/b/, ")]]                                       / its own folder first
at1:{[p;e]l:D,"a/",p;system"cp '",g,"' '",l,"libl_clickhouse",e,".so'";         / put the library at place p
 r:at[D,"a/x";"a/x/own/ch.q"];                                                  / the later places have theirs already
 T["found in ",p,e,": ",-3!r;r~first system"(cd '",l,"' && pwd)"]}              / the one just put there comes first
at1 .'reverse flip(PL;NM);                                                      / from the last place to the first
T["back to the named one";`ok~ld CHQ]                                           / for the rows below
/ L finds ch.q by itself on the first use of a .ch name: each way in needs an L of
/ its own, told by the environment where the plugin is
E:.z.X 0;if[(any"/"=E)&not"/"=E 0;E:(first system"pwd"),"/",E]                  / this L
B:"auto/";W:"home/",string[.z.o],"/";sh"mkdir -p none '",W,"' '",B,os,"'";      / two folders with a plugin: a release's, and one where L is installed
{system"cp",QF,"'",D,x,"'"}each(B;W);                                           / the q files in both
{system"cp '",g,"' '",D,x,"/'"}each(B,os;W);                                    / and the library
EV:("L_CH_LIB='",D,B,os,"/libl_clickhouse.so'";"LHOME='",D,"home'");            / the two ways to say where
ch1:{[e;w;p;l]F[p]0:l,enlist"exit 0";                                           / run lines l as script p, from folder w, with the setting e
 c:"env -u L_CH_LIB -u LHOME ",e," '",E,"' '",D,p,"' -s 2 < /dev/null 2>&1";    / nothing typed, errors kept
 last system"(cd '",D,w,"' && ",c,")"}                                          / the last thing it says
P1:"r:@[{string sum exec k from .ch.read x};`:",D,"a.native;{x}];-1 r;"         / a query on the file of 1,000 rows
A1:{[nm;e;p;l]T[nm,": ",-3!r;"499500"~r:ch1[e;"none";p;l]]}                     / sum til 1000
A1["loaded by a name, one folder up from the library";EV 0;"s1.q";enlist P1];   / nothing says \l
A1["...from where L is installed";EV 1;"s2.q";enlist P1];                       / the library lies beside it there
r:ch1["HOME='",D,"none'";"auto";"auto/s6.q";enlist P1];                         / a plugin in the working folder, and beside the script
T["...but never from where the user works: ",-3!r;has[r;enlist"ch.q"]]          / an error that names the file
sh"mkdir -p 'a b'; cp auto/ch.q auto/plan.q auto/",os,"/lib* 'a b/'";           / a plugin in a folder with a blank in its name
A1["...from a folder with a blank";"L_CH_LIB='",D,"a b/libl_clickhouse.so'";    / the file, plan.q and the library
 "s7.q";enlist P1];                                                             / all three have the blank in their path
A1["...by a name inside peach";EV 0;"s3.q";                                     / a worker cannot load a file for all the others
 ("r:@[{raze{count .ch.has x}peach x};til 4;{x}]";                              / so this may fail, but must not spoil what follows
  P1)];                                                                         / the main thread's first use
A1["...and then by its handle";EV 0;"s4.q";                                     / get finds the plugin by the scheme
 ("`ch in key .ch.has[]";                                                       / any use of a name
  "r:@[{string sum exec k from get x};`$\":ch:",D,"a.native\";{x}];-1 r;")];    / the path in the handle
T["...and one plugin does not load the other: ",-3!r;                           / .pq was never asked for
 "10"~r:ch1[EV 0;"none";"s5.q";                                                 / a script of its own
  enlist"r:.ch.has[];-1 raze string`ch`pq in key`;"]]                           / the namespaces there are

/ ── 5. a join ─────────────────────────────────────────────────────────────────
d:([k:"i"$10 20 30]w:1.5 2.5 3.5)                                               / three of the keys
T["join what a select gives";eq[(select k,v from src where k<25i)ij d;          / the way the README shows
  (select k,v from l1 where k<25i)ij d]]                                        / a select is a table in memory
jo:{[nm;j]r:@[j;l1;{x}];                                                        / a lazy table on the left of a join
 T[nm," on a lazy table: the join or 'splay, never less";                       / not a row or a column may be missing
 $[10h=type r;r~"splay";eq[r;j src]]]}                                          / L decides whether it reads a lazy left side
jo["ij";{x ij d}];jo["lj";{x lj d}];                                            / rows with a partner; all rows
 jo["a select over ij";{select k,v,w from x ij d}];                             / no lost column, no lost row
fin"CHLOAD"                                                                     / a load changed nothing it should not
