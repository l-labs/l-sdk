/ test_ch_parts.q: a table of 1,000 parts under the usual limit of 1,024 open files.
/ The parts are copies of one that a real server wrote, under the names 1,000
/ inserts give; a part's own files do not hold its name. run.sh sets the limit.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T and .ch
system"l ",dir,"fx.q"                                                           / the unpacked files: FX, V the servers
NP:1000;L:"J"$first system"ulimit -n"                                           / parts; the limit this process has
T["the limit is on: ",string L;L within 256 1024]                               / or the test proves nothing
one:{[v;c]d:FX,v,"/",c,"/data/d/t";o:.Q.pqm .ch.read hsym`$d;                   / a table of one part, and its rows
 p:first system"ls -d '",d,"'/all_*";g:D,v,c;                                   / the part; where the copies go
 system"mkdir -p '",g,"'; cp '",d,"'/format_version.txt '",g,"/'";              / what makes a directory a table
 system"mkdir -p '",g,"/../../metadata'; i=1; while [ $i -le ",string[NP],      / one after another
  " ]; do cp -R '",p,"' '",g,"'/all_${i}_${i}_0; i=$((i+1)); done";             / named as inserts are
 .ch.clear[];t:@[.ch.read;hsym`$g;{x}];nm:v," ",c,", 1000 parts";               / the table
 if[10h=type t;:T[nm,": ",t;0b]];n:count o;                                     / it must open
 T[nm,": the rows";(NP*n)=count t];                                             / from the parts' headers
 r:@[{.Q.pqm x};t;{x}];w:(NP*n)#o;                                              / every column of every part
 T[nm,": every value",$[10h=type r;": ",r;""];eq[nt r;nt w]];                   / the one part again and again
 b:bud[20000j;{@[{exec count i from x};x;{x}]};t];                              / as a query in parts
 T[nm,": counted in parts: ",-3!b;(NP*n)~b]}                                    / right, and not refused
v:last V;one[v]each("wide_kinds";"compact_kinds");                              / many files a part; one file a part
fin"CHPARTS"                                                                    / a thousand parts, few open files
