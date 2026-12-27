/ test_ch_qfuzz.q: random queries on a lazy table against the table in memory it
/ was written from, as bytes. Each query runs in the budget, where granules are
/ pruned, and must answer as memory does, an error by its name; and under one of
/ two small budgets, in parts, where it may also be refused.
/ $FZ_N: queries (1000); $FZ_SEED (1). A failure prints its query.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, eq and .ch
system"l ",dir,"part.q"                                                         / .mtw.tab writes a MergeTree table from tables in memory
N:$[count e:getenv`FZ_N;"J"$e;1000]                                             / how many queries
system"S ",$[count e:getenv`FZ_SEED;e;"1"]                                      / the same ones for the same seed

/ ── the tables: two parts with overlapping keys, nulls, NaN, infinities ───────
n:2000                                                                          / rows a part
mk:{[o]`k`d xasc([]k:"i"$o+asc n?40;d:2013.07.01+n?5;                           / the key: 40 values from o, five days
 j:n?(1 2 3 0N);f:n?(1.5 -2.5 0n 0w);s:n?`a`bb``ccc;                            / nulls, a NaN, an infinity, the empty symbol
 v:"i"$o+til n;x:n?5;e:n?10;b:n?5;g:n?100.0)}                                   / v is the row within the part
p1:mk 0;p2:mk 20;.mtw.nul:`j;tw:p1,p2                                           / in memory...
lz:.ch.read .mtw.tab[D;`p2;`k`d;64;0b;(p1;p2)]                                  / ...and as files
SB:20000 3000j                                                                  / two small budgets, under the bytes of one column

/ ── what a query is made of ───────────────────────────────────────────────────
/ globals and views: an atom, one item, as long as the table, a wrong length
GA:7;G1:enlist 3;GV:(count tw)#1 2;GW:1 2 3                                     / as variables
VA::GA+0                                                                        / and as views: the atom
V1::G1+0                                                                        / one item
VV::GV+0                                                                        / an item a row
VW::GW+0                                                                        / three
GF:{x+1};GS:{sums x};sym:`a`bb`ccc;GE:`sym$`bb                                  / a function of a row, one of a column; an enumerated atom
k:3;d:2013.07.03;h.foo:2                                                        / globals with the names of columns, and a namespace
gn:("GA";"G1";"GV";"GW";"VA";"V1";"VV";"VW")                                    / their names
r1:{x rand count x}                                                             / one of a list
KI:("7i";"40i";"59i";"0i";"-3i";"100i";"0Ni";"21i";"38i";"7";"20.5";"GA")       / keys: there, at the ends, outside, null, of other types
ki:{r1 KI,enlist string[rand 60],"i"}                                           / or any
kc:{r1("k=",ki[];"k<",ki[];"k>",ki[];"k<=",ki[];"k>=",ki[];"k<>",ki[];          / a clause on the key: comparisons
 "k in ",r1("7 8i";"0#0i";"59 0 30i";"0N 3i";"GI");"k=x";"null k";              / sets, one of them empty
 "k within ",r1("9 3i";"3 9i";"(0N;3i)";"(50i;0N)";"57 70i";"(GA;9)");          / ranges, one the wrong way round
 "(k<",ki[],")|k>",ki[];"not k>",ki[];ki[],"<k";"k>e+50")}                      / what pruning may not take for a comparison
GI:3 40                                                                         / a set by name
OC:("d=2013.07.02";"d within 2013.07.02 2013.07.03";"d>2013.07.03";             / clauses on other columns: dates
 "d in 2013.07.01 2013.07.09";"j=2";"null j";"j<2";"j in 0N 3";                 / nulls
 "j within (0N;1)";"not null j";"f>0";"f<0";"null f";"f=0w";                    / floats
 "f within 0n 0w";"f=0n";"s=`bb";"s in `a`ccc";"s like \"b*\"";"null s";        / symbols
 "s<>`";"s=GE";"x>2";"v within 100 2100i";"v<50i";"v>3950i";"0<x*e";            / numbers
 "e>x";"v=max v";"v>avg v";"x=(max;x)fby e";"differ s";                         / what one row does not decide
 "i>3000";"i<100";"i within 1990 2010";"1b";"0b";"d.dd=2";                      / the row number; no column; a part of a date
 "{x>2}[x]";"(\"c\"$65+e)like\"B*\"";"(string s)like\"b*\"")                    / a function; a text of all rows; a text a row
oc:{r1 OC,("x>",r1 gn;"x in ",r1 gn;"x=",r1 gn)}                                / or a global
wh:{c:{$[x="k";kc[];oc[]]}each neg[count c]?c:(rand[3]#"k"),rand[3]#"o";        / none to two of each, in any order
 $[count c;" where ",","sv c;""]}                                               / as text
CL:("k";"v";"s";"f";"j";"d";"x+e";"v*x";"0.5*v+x";"neg v";"?[k<30i;v;x]";       / columns
 "null j";"string s";"v*x*e";"g";"e mod 3";"j^0";"i";"k+i";"0.5*v+i";           / and what is made of them
 "GF v";"GF each v";"GS v";"d.month";"h.foo*v";"`$string s";"5"),               / by functions, parts, namespaces
 raze{("v+",x;"(count k)#",x;x)}each gn                                         / and of globals
AG:("count i";"sum v";"sum x";"max f";"min j";"first s";"last v";"max d";       / aggregates that have a part a batch
 "count distinct e";"avg x";"min k";"sum v*x";"(sum v)%count i";                / and some that have not
 "first f";"last j";"sum j";"count j";"max s";"min s";"first v";"last s";       / first and last need the order
 "max v*x";"sum 0.5*v+x";"med v";"avg j";"min d";"first k";"sum x*e*b";         / a median has no parts
 "count distinct s";"max g";"min f";"first d";"last i";"min i";"sum v*i";       / the row number
 "GS v";"sum GS v";"sum GF each v";"3 sublist desc v";"max d.month";            / functions; the largest
 "(max v)-min v";"sum v in 1 2 3";"sum null j";"any null f";"dev x"),           / what is made of aggregates
 raze{("sum v*",x;"max x+",x;"sum ",x)}each gn                                  / of globals too
BY:("d";"s";"e";"5 xbar k";"null j";"j";"f";"d,s";"b";"k";"x+e";"s,e";          / groups
 "i mod 2";"i:s";"d.month";"`$string s";"\"i\"$v mod 3"),                       / named like the row number; made of text
 raze{(x;"(count k)#",x;"x+",x)}each gn                                         / or a global itself

/ ── the generator ─────────────────────────────────────────────────────────────
nm:{[l]","sv{"c",string[x],":",y}'[til count l;l]}                              / a list of items, each with a name of its own
some:{(1+rand x)?y}                                                             / one to x of y
sl:{w:wh[];m:rand 8;$[m=0;"select from @",w;                                    / whole rows
 m in 1 2;"select ",nm[some[3;CL]]," from @",w;                                 / some columns
 m in 3 4;"select ",nm[some[3;AG]]," from @",w;                                 / aggregates
 m=5;"select ",nm[some[3;AG]]," by ",nm[some[2;BY]]," from @",w;                / by groups
 m=6;"exec ",r1[CL,AG]," from @",w;                                             / a list or an atom
 "select ",nm[some[2;CL]]," by ",r1[BY]," from @",w]}                           / lists by groups
gb:{any x in"GV"}                                                               / does a query name a global or a view?
gg:{w:$[rand 2;wh[];""];g:r1 gn;m:rand 6;                                       / one that does
 $[m=0;"select n:count i by c:",g," from @",w;                                  / as the group
  m=1;"select sum v by c:(count k)#",g," from @",w;                             / cut to the rows
  m=2;"select w:v+",g," from @",w;m=3;"select sum v*",g," from @",w;            / beside a column
  m=4;"select from @ where x>",g;"exec x+",g," from @",w]}                      / as a bound
gq:{q:sl[];$[(0=x mod 3)&not gb q;gg[];q]}                                      / every third query names one

/ ── the comparison ────────────────────────────────────────────────────────────
run:{[q;nm;c]if[c;fresh[]];@[{(1b;-8!value x)};ssr[q;"@";nm];{(0b;x)}]}         / c: on a cold cache; bytes or the error
hs:{0<count ss[x;y]}                                                            / does text x hold text y?
FL:("sum 0.5";"avg j";"0.5[*]v";"dev";"[*]g")                                   / sums of floats: in parts exact only to the last bits
near:{all raze over{$[x~y;1b;abs[type x]in 8 9h;1e-12>abs(x-y)%1|abs y;         / so compared to 1e-12 there
 0b]}''[vals x;vals y]}                                                         / and exactly elsewhere
vals:{x:-9!x;$[type[x]in 98 99h;value flip 0!x;enlist x]}                       / the columns of an answer
fl:{[q;a;b]$[(any("g"in q),hs[q]each FL)&a[0]&b 0;@[near a 1;b 1;0b];0b]}       / does that excuse a?
refu:0                                                                          / refusals
one:{[q]b:run[q;"tw";0b];a:run[q;"lz";rand 0b];                                 / memory; lazy, cold or warm
 T["[in the budget] ",q,di[a;b];a~b];s:bud[r1 SB;run[q;"lz"];rand 0b];          / and in parts
 refu+:r:s~(0b;"ch-toolarge");T["[in parts] ",q,di[s;b];r|(s~b)|fl[q;s;b]]}     / right or refused
say:{150 sublist$[x 0;-3!-9!x 1;"'",x 1]}                                       / an answer as text
di:{$[x~y;"";"\n     got  ",say[x],"\n     want ",say y]}                       / both, when they differ
one each gq each til N;                                                         / all of them
-1"  ",string[N]," queries, ",string[refu]," refused under the small budgets";  / a line for the log
T["a good part of them is answered in parts";refu<3*N div 4]                    / half of the generator's queries cannot be
fin"CHQFUZZ"                                                                    / no query differed
