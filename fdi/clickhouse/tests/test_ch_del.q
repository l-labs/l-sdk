/ test_ch_del.q: rows a DELETE left in the files, through every plan. The parts are
/ the servers' own (fx, the del_* cases). The table in memory is one whole read,
/ which test_ch_fx.q compares with the server's answer; its row count is checked
/ here again. Each query must equal it in the budget and under two small ones,
/ or under those be refused.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T and .ch; the fixtures are beside
system"l ",dir,"fx.q"                                                           / the unpacked files: FX, and V the servers
refu:0;ans:0                                                                    / what the small budgets did
CS:{x where x like"del_*"}C                                                     / the cases with deleted rows
run:{[q;t]@[{(1b;-8!ua nt value x)};ssr[q;"@";t];{(0b;x)}]}                     / an answer without attributes, or the error
lit:{$[-11h=type x;"`$",-3!string x;-3!x]}                                      / a value as text of a query
/ the queries for one table: whole, by key, by each other column, in groups
qs:{[tw]c:cols tw;ks:string k:first c;m:lit tw[k]count[tw]div 2;                / m: a key from the middle
 f:{[tw;c]v:tw c;$[(0=count v)|0h=type v;();                                    / a list of lists has no literal here
  enlist"select from @ where ",string[c],"=",                                   / a filter on this column
 lit first v where not null v]}[tw]each 1_c;                                    / the first value there is
 g:{[ks;tw;c]$[11h=type tw c;                                                   / symbols only
 enlist"select n:count i,m:max ",ks," by ",string[c],                           / groups by each symbol column
  " from @";()]}[ks;tw]each 1_c;                                                / which are coded
 ("select from @";"select n:count i from @";"select from @ where ",ks,">",m;    / whole; counted; behind the middle
  "select from @ where ",ks,"<=",m;"select last ",ks,",first ",ks," from @";    / before it; the ends
  "select ",ks," from @ where ",ks," within(",m,";",lit[last tw k],")";         / from it to the end
  "exec ",ks," from @ where ",ks,">",m;                                         / a list, not a table
 "select n:count i from @ where ",ks,">",m),                                    / one column; counted
  raze[f],raze g}                                                               / one list of texts
one:{[v;c]nm:v," ",c;d:FX,v,"/",c;                                              / one server, one case
 if[()~key hsym`$d,"/data/d/t";:T[nm,": not built";0b]];                        / no files is a failure
 .ch.clear[];lz::.ch.read hsym`$d,"/data/d/t";                                  / globals, for the texts name them
 tw::nt 0!select from lz;n:count tw;                                            / the lazy table and its twin
 if[not any read0[hsym`$FX,c,".sql"]like"-- q:*";                               / where the server's question was the whole table...
  T[nm,": as many rows as the server";                                          / its answer is one line a row
 n=-2+count read0 hsym`$d,"/expected.tsv"]];                                    / ...less names and types
 T[nm,": count, the header and count i agree";                                  / without the deleted ones
 all n=(count lz;first exec n from select n:count i from lz)];                  / three ways to count
 T[nm,": the row numbers have no gap";(til n)~exec i from lz];                  / a deleted row has none
 T[nm,": no column of flags";not(`$"_row_exists")in cols lz];                   / it is the server's own
 if[0=n;:()];                                                                   / nothing left to ask
 {[nm;q]b:run[q;"tw"];.ch.clear[];T[nm," ",q;b~run[q;"lz"]];                    / cold, or nothing is pruned
  {[nm;q;b;z].ch.clear[];a:bud[z;run q;"lz"];$[a~(0b;"ch-toolarge");refu+:1;    / z: the budget
   [ans+:1;T[nm," ",q,": budget ",string z;                                     / answered: then it has to be right
 a~b]]]}[nm;q;b]each 200 24j}[nm]each qs tw;}                                   / a few granules, and less than one
{one[x]each CS}each V;                                                          / every server's files of every case
T["the small budgets answered ",string[ans],                                    / a line for the log
 " and refused ",string refu;ans>refu]                                          / not only refusals
fin"CHDEL"                                                                      / no deleted row came back
