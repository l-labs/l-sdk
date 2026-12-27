/ test_ch_fx.q: every table of fx, which real servers wrote, read by L and compared
/ with the server's own answer. A case fails when its files are missing or older
/ than its .sql, when nothing was compared, and when one value differs.
/ $CH_FX: another fixture directory; $CH_FX_CASE: only the cases like this pattern.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, eq and .ch
system"l ",dir,"fx.q"                                                           / the unpacked files: FX, V the servers, C the cases
ex:{not()~key hsym`$x}                                                          / does a file or directory exist?

/ ── the server's text as L values ─────────────────────────────────────────────
ESC:"0abfnrtv"!"\000\007\010\014\n\r\t\013"                                     / the escapes of its text; others stand for themselves
une:{if[not"\\"in x;:x];r:"";while[count x;                                     / undo them, one character at a time
 $["\\"=first x;[c:x 1;r,:$[c in key ESC;ESC c;c];x:2_x];                       / a backslash and the letter after it
  [r,:first x;x:1_x]]];r}                                                       / anything else is itself
fxs:{while["\\0"~-2#x;x:-2_x];x}                                                / FixedString: L drops the zero padding
ip:{$[4=count p:"."vs x;256 sv"J"$p;0N]}                                        / dotted IPv4 to the long L gives
flt:{$[x~"nan";"";ssr[x;"inf";"0w"]]}                                           / the server's nan is L's float null
/ cst: texts s as L's type t; ct is the server's type
cst:{[t;ct;s]nl:s~\:"\\N";                                                      / \N is null in every type
 r:$[t=11h;`$une each$[ct like"*FixedString*";fxs each s;s];                    / strings, enums and fixed strings are symbols
  t=1h;s~\:"true";t=12h;"P"$ssr[;" ";"D"]each s;                                / booleans and times
  ct like"*IPv4*";ip each s;t in 8 9h;upper[.Q.t t]$flt each s;                 / addresses and floats
  upper[.Q.t t]$s];                                                             / the rest is a plain cast
 r:@[r;where nl;:;$[t=11h;`;t=1h;0b;first 0#r]];                                / L has no null boolean; a null string is `
 if[not t in 1 11h;if[any b:null[r]&not nl|s~\:"nan";                           / text that L cannot parse is not a null
  '"cannot cast ",first s where b]];r}                                          / so say which text it was

/ ── one case ──────────────────────────────────────────────────────────────────
/ col: "" when column a equals the server's text, else the first row that does not
col:{[nm;ct;a;s]a:na a;t:abs type a;if[0h=type a;:nm,": a mixed list"];         / every column L reads is typed
 e:cst[t;ct;s];if[eq[a;e];:""];                                                 / bytes, so 0n, -0.0 and the last bit count
 if[count[a]<>count e;:nm,": ",string[count a]," rows"];                        / not a value at all
 i:first where not(-8!'a)~'-8!'e;                                               / the first row that differs
 nm,"[",string[i],"]: L ",(-3!a i),", server ",s i}                             / and both its values
one:{[v;c]sql:FX,c,".sql";d:FX,v,"/",c,"/";l:read0 hsym`$sql;                   / the case and the files built from it
 if[not ex d,"expected.tsv";:"not built: run fx.py"];                           / a missing case is a failure, never a skip
 if[not(raze string md5"c"$read1 hsym`$sql)~first read0 hsym`$d,"sql.md5";      / the files must come from this very sql
  :"older than its .sql: run fx.py"];                                           / otherwise the answer is for another case
 f:$[ex d,"data/d/t";"data/d/t";                                                / the table...
  string first k where(k:key hsym`$d)like"t.native*"];                          / ...or the file the case wrote
 if[not count f;:"no table t and no t.native file"];                            / neither: the case was built wrong
 .ch.clear[];q:$[count q:opt[l;"q"];q;"select from t"];                         / no column may come from an earlier case
 r:@[{[f;q]`t set .ch.read hsym`$f;(1b;0!value q)}[d,f];q;{(0b;x)}];            / the read and the query, or the error text
 if[count w:opt[l;"err"];:$[first r;"no error, expected ",w;                    / a case that must be refused
  (r 1)like w;"";"error ",r 1]];                                                / by this very error
 if[not first r;:"error ",r 1];if[98h<>type r:r 1;:"no table"];                 / any other error is a failure
 x:"\t"vs'read0 hsym`$d,"expected.tsv";if[3>count x;x:x,\:()];                  / names, types, then the rows
 if[not(string cols r)~une each x 0;                                            / the same columns in the same order
  :"columns ",(" "sv string cols r),", server "," "sv x 0];                     / both lists
 n:count m:2_x;if[(0=n)&not(enlist"0")~opt[l;"rows"];                           / no rows proves nothing unless the case says so
  :"nothing to compare"];                                                       / as when the answer is cut off
 if[n<>count r;:"rows ",string[count r],", server ",string n];                  / count first: it is the clearer message
 z:.[col;;{"compare: ",x}]each flip(x 0;x 1;value flip r;                       / every column by its bytes
  $[n;flip m;(count x 0)#enlist()]);                                            / an empty one still has a type
 $[count z:z where 0<count each z;"; "sv z;""]}                                 / all the columns that differ
TE:{[nm;e]T[nm,": ",e;0=count e]}                                               / a check that gives a text: right when it is empty

/ ── all of them ───────────────────────────────────────────────────────────────
P:$[count e:getenv`CH_FX_CASE;e;enlist"*"]                                      / the pattern asked for
{[c]{[c;v]TE[v," ",c;@[one[v];c;{"driver: ",x}]]}[c]each ver c}each             / each case by each of its servers
 C where C like P;                                                              / an error of this file is a failure too
if[P~enlist"*";{[v]{[v;c]if[not$[c in C;v in ver c;0b];                         / files with no case left are a failure too
 TE[v," ",c;"no such case for this version"]]}[v]each                           / nobody would read them
 string key hsym`$FX,v}each V]                                                  / what is in the archive

/ ── this file itself: each way a case can be wrong must be seen ───────────────
FY:FX;c:"native_kinds";v:last V;S:FXD,"/s/"                                     / one good case; a place to spoil a copy of it
cp:{system"rm -rf '",FXD,"/s'; mkdir -p '",S,v,"' && cp '",FY,c,".sql' '",      / a new copy
 S,"' && cp -R '",FY,v,"/",c,"' '",S,v,"/'"}                                    / its question and its files
X:{[nm;how;l]cp[];system how;.[`FX;();:;S];r:one[v;c];.[`FX;();:;FY];           / spoil it, run it, and put the path back
 TE["a test sees ",nm;$[r like l;"";"it said '",r,"'"]]}                        / the message must be the right one
E:"'",S,v,"/",c,"/expected.tsv'"                                                / the answer that gets spoiled
XS:(("a good case";"true";"");("a missing case";"rm -r '",S,v,"/",c,"'";        / the copy itself is right; no files
  "not built*");("a changed case";"sed -i.b 's/One/A/' '",S,c,".sql'";          / files of another question
  "older*");("an empty answer";"sed -i.b 3,99d ",E;"nothing to compare");       / names and types alone
 ("a missing row";"sed -i.b 8d ",E;"rows 6, server 5");                         / one row short
 ("a changed value";"sed -i.b '4s/plain/plaim/' ",E;"s[[]1]*");                 / one letter in one cell
 ("a changed bit";"sed -i.b '3s/0\\.1/0.10000000000000002/' ",E;                / one unit in the last place
  "f64[[]0]*");("a renamed column";"sed -i.b '1s/ni/nj/' ",E;"columns*"))       / names count
if[P~enlist"*";X ./:XS]                                                         / not when one case was asked for
fin"CHFX"                                                                       / no case at all is a failure as well
