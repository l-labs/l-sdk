/ fx.q: the recorded tables of fx, unpacked for one test into its own directory.
/ fx.py builds the archives with real servers. The test ends here, with exit code
/ 1, when an archive is missing or damaged, or when a case is not in it.
/ Before: t.q. After: FX the fixtures, FXD a directory for spoiled copies,
/ V the servers, C the cases.
FXS:$[count e:getenv`CH_FX;e;dir,"fx"],"/"                                      / archives and cases lie beside the script
FXD:-1_D                                                                        / never the source tree itself
FX:FXD,"/fx/"                                                                   / what a test reads
V:read0 hsym`$FXS,"versions.txt"                                                / one version a line
C:{-4_'string x where x like"*.sql"}key hsym`$FXS                               / the names without .sql
opt:{[l;k]p:"-- ",k,":";$[count r:l where l like p,"*";                         / a "-- key: value" line of a case...
 trim(count p)_first r;()]}                                                     / ...or ()
ver:{[c]$[count o:opt[read0 hsym`$FXS,c,".sql";"only"];" "vs o;V]}              / the versions one case is for
bad:{-1"  FAIL ",x,": run fx.py";system"rm -rf '",FXD,"'";exit 1}               / no test passes without its files
system"mkdir '",FX,"'; cp '",FXS,"'*.sql '",FXS,"versions.txt' '",FX,"'";       / the questions
{f:FXS,x,".tar.gz";if[()~key hsym`$f;bad f," is missing"];                      / and what the servers wrote
 r:system"tar xzf '",f,"' -C '",FX,"' 2>/dev/null; echo $?";                    / 0: all of it
 if[not(enlist"0")~last r;bad f," is damaged"]}each V;                          / every server's archive
{[c]{[c;v]if[()~key hsym`$FX,v,"/",c,"/expected.tsv";                           / every case, whatever the test runs
 bad v,".tar.gz has no ",c]}[c]each ver c}each C;                               / by its answer
