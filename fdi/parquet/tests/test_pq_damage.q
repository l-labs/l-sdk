/ test_pq_damage.q: a damaged file gives an error or a table; it never ends L, and
/ the next file is read as if nothing had been. A crate that reads Parquet can panic
/ on such data: the library catches that and the error says so, and what the crate
/ prints goes to the error output. The files of files/ and one of
/ .pq.write are cut at many lengths, then changed at random until time is up.
/ $PQ_FUZZ_S: seconds of random changes (5); $PQ_FUZZ_SEED (-7)
/ $PQ_FUZZ_AT: a file that always names the change being tried; when a process ends
/ without a last line, it says why.
R:{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"../../"                / the plugins' folder
system"l ",R,"clickhouse/tests/t.q"                                             / the counts, a directory of its own, the last line
system"l ",dir,"../pq.q"                                                        / the functions under test
opt:{[k;d]$[count e:getenv k;e;d]}                                              / a setting, or its default
AT:hsym`$opt[`PQ_FUZZ_AT;D,"at"]                                                / what is being tried now
system"S ",opt[`PQ_FUZZ_SEED;"-7"]                                              / the same sequence each time
own:([]id:til 5000;s:5000?`4;px:5000?1.)                                        / three types
.pq.write[own;(F"own.parquet";`rg`codec!(1000;`zstd))];                         / in five groups
FS:(F"own.parquet"),{` sv x,y}[d]each key d:hsym`$dir,"files"                   / ours, and those of other programs
BY:read1 each FS                                                                / the true bytes
rd:{[f].pq.clear[];@[{[f]l:.pq.read f;(1b;.Q.pqm l;.pq.stream[f;F"sp"])};f;     / the footer, every column, a splayed table...
 {(0b;x)}]}                                                                     / ...or the error
W:F"x.parquet";GOOD:{W 1:x;-8!2#rd W}each BY                                    / what the whole files give
T["the whole files are read";all{first -9!x}each GOOD]                          / or the rest proves nothing
N:`error`same`other!0 0 0                                                       / how the tries ended
try:{[i;b;w]AT 0:enlist(1_string FS i)," ",w;W 1:b;r:rd W;                      / file i with the bytes b, described by w
 N[$[not first r;`error;GOOD[i]~-8!2#r;`same;`other]]+:1;}                      / an error, the same table, or another one
{[i]b:BY i;n:count b;{[i;b;l]try[i;l#b;"cut at ",string l]}[i;b]each            / each file, cut...
 distinct asc(n-1+til 12),(til 12),100?n}each til count FS;                     / ...in the first and last bytes, and anywhere
mut:{[b]n:count b;p:$[first 1?2;first 1?n;n-1+first 1?n&2000];                  / half of the changes hit the footer, at the end
 $[0=m:first 1?3;@[b;p;:;first 1?0x00];                                         / any byte
  1=m;@[b;p;{0b sv(0b vs x)<>0b vs y};first 1?0x01020408102040];                / one bit
  @[b;p+til 8&n-p;:;first 1?0xff00]]}                                           / or a count that is huge or zero
END:.z.p+1000000000*"J"$opt[`PQ_FUZZ_S;"5"]                                     / when to stop
while[.z.p<END;i:first 1?count FS;b:(1+first 1?4)mut/a:BY i;                    / one to four changes
 try[i;b;"bytes ",(-3!p)," now ",-3!b p:where not a=b]]                         / the words are the way back to it
-1"  ",-3!N;                                                                    / other: a table without an error, not the true one
T["enough tries to prove something";500<sum N]                                  / also on a slow machine
T["a cut file is an error";300<N`error]                                         / almost every cut loses the footer
{[i]W 1:BY i;T["then: ",1_string FS i;GOOD[i]~-8!2#rd W]}each til count FS;     / the library kept nothing of the damage
fin"test_pq_damage"                                                             / the line that run.sh reads
