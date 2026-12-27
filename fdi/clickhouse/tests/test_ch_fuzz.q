/ test_ch_fuzz.q: a damaged file must give an error or a table; it must never end
/ the process, nor reach a fault that the library has to catch. Files that real
/ servers wrote (fx) are cut at many lengths, then changed at random until time is
/ up.
/ $CH_FUZZ_S: seconds of random changes (10); $CH_FUZZ_CUT: lengths a file (400);
/ $CH_FUZZ_SEED (-7); $CH_FUZZ_CASE: only the cases like this pattern (*).
/ $CH_FUZZ_AT: a file that always names the change being tried; when a process ends
/ without a last line, it says why.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, F and .ch
system"l ",dir,"fx.q"                                                           / the unpacked files: FX, V the servers
opt:{[k;d]$[count e:getenv k;e;d]}                                              / a setting, or its default
v:last V;R:FX,v,"/"                                                             / the newest server's cases, which are a copy already
CS:{x where x like opt[`CH_FUZZ_CASE;enlist"*"]}string key hsym`$R              / their names
ls:{[d]k:key hsym`$d;$[()~k;();-11h=type k;enlist d;                            / nothing, a file, or a directory
 raze ls each d,/:"/",'string k]}                                               / every file under d
src:{[c]$[count key hsym`$R,c,"/data/d/t";R,c,"/data/d/t";                      / what the case reads: its table
 R,c,"/",string first k where(k:key hsym`$R,c)like"t.native*"]}                 / or its file
/ kd: the kind of a file, for the report
kd:{$[x like"*t.native*";`native;x like"*.bin";`bin;x like"*mrk*";`marks;       / data and marks
 x like"*idx";`index;`text]}                                                    / keys and bounds; names, types and counts
FF:raze{[c]s:src c;f:ls s;                                                      / checksums.txt too: it gives the sizes that the budget goes by
 ([]c:(count f)#enlist c;s:(count f)#enlist s;f)}each CS                        / case, source, file
FF:update b:{read1 hsym`$x}each f from FF                                       / the true bytes
FF:update k:kd each f from select from FF where 0<count each b                  / an empty file has nothing to damage
rd:{.ch.clear[];@[{l:.ch.read hsym`$x;(1b;(.Q.pqm l;                            / every column, whatever its size...
 select from l))};x;{(0b;x)}]}                                                  / ...and through the budget, which goes by the sizes; or the error text
G:(distinct FF`s)!{-8!rd x}each distinct FF`s                                   / what the whole files give
N:([k:`$()]runs:0#0;err:0#0;same:0#0;other:0#0;panic:0#0)                       / the report
SEEN:();AT:hsym`$opt[`CH_FUZZ_AT;D,"at"]                                        / the first few faults; what is being tried now
try:{[i;b;w]r:FF i;(h:hsym`$r`f)1:b;x:(count[R]_r`f)," ",w;                     / file i with bytes b, described by w
 AT 0:enlist x;a:rd r`s;p:$[a 0;0b;a[1]like"*a fault in here"];                 / say it, then do it; p: the library's word for a fault that it caught
 o:$[a 0;(-8!a)~G r`s;0b];if[p&10>count SEEN;SEEN,:enlist x];                   / an error, the same table, or another one
 `N upsert(r`k),(0^value N r`k)+1,"j"$(not[a 0]&not p;o;a[0]&not o;p);          / count it
 h 1:r`b;}                                                                      / put the true bytes back
CUT:"J"$opt[`CH_FUZZ_CUT;"400"]                                                 / every length up to CUT bytes, and CUT lengths of a longer file
{[i]b:FF[i;`b];n:count b;l:$[n>CUT;asc distinct CUT?n;til n];                   / the lengths to try
 {[i;b;l]try[i;l#b;"cut at ",string l]}[i;b]each l}each til count FF;           / each file
/ mut: any byte, one bit, or eight bytes that make a huge or a zero count
mut:{[b]n:count b;p:first 1?n;$[0=m:first 1?4;@[b;p;:;first 1?0x00];            / any byte
 1=m;@[b;p;{0b sv(0b vs x)<>0b vs y};first 1?0x01020408102040];                 / one bit
 2=m;@[b;p+til 8&n-p;:;0xff];@[b;p+til 8&n-p;:;0x00]]}                          / a count of eight bytes
system"S ",opt[`CH_FUZZ_SEED;"-7"]                                              / the same sequence each time
END:.z.p+1000000000*"J"$opt[`CH_FUZZ_S;"10"]                                    / when to stop
while[.z.p<END;i:first 1?count FF;m:1+first 1?4;b:m mut/a:FF[i;`b];             / any file, one to four changes
 try[i;b;"bytes ",(-3!p)," now ",-3!b p:where a<>b]]                            / the words are the way back to it
show N                                                                          / other: a table without an error, not the true one
{T["fault: ",x;0b]}each SEEN;                                                   / each names a file and a change
T["no fault in ",string[n:sum exec runs from N]," runs";                        / in all of them
 0=sum exec panic from N]                                                       / also when there were more than ten
T["enough runs to prove something";100<n]                                       / an empty fixture would pass
fin"CHFUZZ"                                                                     / no answer from a file that was not one
