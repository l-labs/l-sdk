/ test_ch_text.q: groups by a text column that is read as text. In parts, a window
/ groups the numbers that its dictionary gives to the texts, and its texts come
/ back once a group. Each answer must equal the one that L gives in memory.
/ Two files with dictionaries of their own hold the same texts in another order.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / the helpers and the plugin
W:("";1#"a";1#"b";"a\000";"a\000b";"ab";"\377\200";"http://x/1";"http://x/12")  / empty, one letter, a zero byte, high bytes, common starts
W,:{"http://site/",(string x),"?",(x mod 40)#"q"}each til 300                   / and longer ones, no two alike
mk:{[n;o]([]k:o+til n;t:W((7*til n)+o)mod count W;u:W(til n)mod 11;             / t: many texts; u: few
  s:`a`b``c(til n)mod 4;f:?[0=(til n)mod 5;0n;.5*til n];                        / f, j: nulls among them
  j:?[0=(til n)mod 7;0N;til n])}                                                / a symbol, and numbers with nulls
A:mk[6000;0];B:mk[5000;11];T0:A,B                                               / two files; their first texts differ, so the dictionaries do
vi:{$[x<128;1#"x"$x;("x"$128+x mod 128),.z.s x div 128]};tx:{vi[count x],"x"$x} / the format: a count, and a text
cl:{[t;c]v:t c;tx[string c],$[9h=y:type v;tx["Float64"],14_-8!v;7h=y;           / a column: its name, its type, its values
  tx["Int64"],14_-8!`#v;tx["String"],raze tx each$[y;string v;v]]}              / as they lie in memory, texts one by one
wr:{[t;f]f 1:raze{vi[count cols x],vi[count x],raze cl[x]each cols x}           / a file of blocks
  each 700 cut t}                                                               / which are its granules
wr[A;F"a.native"];wr[B;F"b.native"]                                             / the plugin itself writes no lists of texts
O:(enlist`strings)!enlist`t`u;L:.ch.read((F"a.native";F"b.native");O)           / read as text
Q:("select n:count i by t from x";                                              / one text
 "select n:count i,sum f,first k,last k,min j,max j by t from x";               / first and last depend on the order of the rows
 "select n:count i,avg f by u,s from x";"select n:count i by s,t from x";       / a text beside a symbol, on either side
 "select n:count i by c:1,t from x";"select n:count i by t,u from x";           / a constant, as in ClickBench; two texts
 "select n:count i by t,w:t from x";                                            / the same text twice
 "select n:count i by w:count each t from x";                                   / a function of it
 "select n:count i by t,w:count each t from x";                                 / both
 "select n:count i by t from x where 0<count each t";                           / a filter on the text itself
 "select n:count i by t from x where t like\"*site*\",k>100";                   / ...with a number
 "select n:count i by u from x where k<0";                                      / no row
 "select n:count i by u from x where k=5999";                                   / one row in one window
 "select first t,last u,n:count i by u from x";                                 / the grouped text read by an aggregate, too
 "exec count i by t from x";"select n:sum k by t from x where s=`a")            / an exec; a sum
ans:{[q;x]@[{value ssr[x;" x";" ",y]}[q];x;{(`err;x)}]}                         / the answer, or the error
NP:enlist"exec*"                                                                / no plan in parts: an exec by
one:{[b;q]w:ans[q;"T0"];r:bud[b;ans[q];"L"];                                    / against the rows in memory
 if[(b>0)&any q like/:NP;w:(`err;"ch-toolarge")];                               / these are refused by name over the budget
 T["budget ",(string b),": ",q;(-8!w)~-8!r]}                                    / byte for byte, marks included
one ./:0 400000 100000 40000 cross enlist each Q                                / in memory, then in ever smaller windows
e:.ch.S last key .ch.S;v:value .ch.rgr[e;`t`u;0;1;.ch.mko[e;`t`u;0b;1b]]        / positive control: what a window holds
T["a window has a dictionary and codes";all .ch.fdp each v]                     / so the rows above did go by code
T["no text twice in it";all{(count d)=count distinct d:(x 0)_ x 1}each v]       / or first and last could take the wrong row
fin"CHTEXT"                                                                     / the count, and the exit code
