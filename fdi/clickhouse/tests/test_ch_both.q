/ test_ch_both.q: this plugin and the one for Parquet in one process, loaded in
/ both orders: each has to answer its own tables, by itself and in one query. Each
/ order runs in a new process, for a load cannot be undone.
/ $L_PQ_LIB: the Parquet library; $CH_PQ: its q file, when L has none built in and
/ it is not in ../../parquet.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"t.q"          / the helpers alone
PQ:$[count p:getenv`CH_PQ;p;dir,"../../parquet/pq.q"]                           / the other plugin's file
PQ:$[not()~key hsym`$PQ;"system\"l ",PQ,"\"";""]                                / as a line of a script; none when L brings it
CH:"system\"l ",dir,"../ch.q\""                                                 / and ours
E:.z.X 0;if[(any"/"=E)&not"/"=E 0;E:(first system"pwd"),"/",E]                  / this L, for the children
/ what a child does after the loads: write one table by each plugin and ask both
Q:("t:([]k:til 5000;v:5000?100;s:5000?`a`bb`ccc)";                              / the rows, known to the child
 "F:{hsym`$\"",D,"\",x};na:{`#$[(type x)within 20 76h;value x;x]}";             / a path; a column without attribute and enumeration
 "nt:{$[98h=type x;flip na each flip x;99h=type x;nt 0!x;0>type x;x;na x]}";    / an answer without them
 ".ch.write[t;F\"t.native\"];.pq.write[t;F\"t.parquet\"];";                     / the same rows in both formats
 "c:.ch.read F\"t.native\";p:.pq.read F\"t.parquet\";r:()";                     / two lazy tables
 "f:{[g]w:nt g t;r::r,(w~nt g c;w~nt g p)}";                                    / what g gives for each, against memory
 "f each({select from x};{(0!meta x)`c`t};count;{x`s})";                        / whole; names and types; rows; one column
 "f{select from x where k<9}";                                                  / rows
 "f{exec sum v from x}";                                                        / a sum
 "f{select sum v by s from x}";                                                 / groups
 "f{select n:count i by s,v mod 3 from x where k>99}";                          / groups of two
 "f{select v,k from x where s=`bb,v>50}";                                       / two filters
 "r,:(count t)=exec count i from c where k in exec k from p";                   / one inside the other
 "r,:(count t)=exec count i from p where k in exec k from c";                   / each as the outer one
 ".ch.budget:9000;.pq.budget:9000;.ch.clear[];.pq.clear[]";                     / from here in parts, each by its own budget
 "f{exec sum v from x}";                                                        / a sum again
 "-1\"both \",raze string r;exit 0")                                            / 1 for each that is right
run:{[nm;l]F["both.q"]0:(l where 0<count each l),Q;                             / the loads in one order, then the rest
 r:last system"'",E,"' '",D,"both.q' -s 2 < /dev/null 2>&1 | tail -3";          / its last line
 T[nm,": ",r;r~"both ",22#"1"]}                                                 / nine questions and one again to each, and the two together
run["Parquet, then ClickHouse";(PQ;CH)]                                         / the second finds the first one's hooks
run["ClickHouse, then Parquet";(CH;PQ)]                                         / and the other way round
fin"CHBOTH"                                                                     / two orders, one line each
