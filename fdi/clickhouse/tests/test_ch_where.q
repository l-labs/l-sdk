/ test_ch_where.q: the option `where` of read and rg. What comes back holds every
/ row that passes, in the file's order, so that L's own filter answers as it does
/ on all rows. A condition that the library can't judge drops nothing.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, eq, na and .ch
system"l ",dir,"fx.q"                                                           / the unpacked files: FX, V the servers, C the cases
N:0 0                                                                           / rows without the option and with it
dec:{$[.ch.kfp x;`#(x 0)"j"$x 1;type[x]in 0 10h;`$.ch.unpk1 x;na x]}            / a column in any form, text as symbols
raw:{[f;c;o]flip dec each$[98h=type r:.ch.raw.read(f;c;o);flip r;r]}            / whole columns, as a plain table
OPS:`eq`le`ge`lt`gt`within!(=;<=;>=;<;>;within)                                 / the verbs on numbers, by L
pas:{[t;s]v:t s 1;f:s 0;                                                        / one condition is (verb;column;value)
 $[f in key OPS;OPS[f][v;s 2];`ne~f;not null v;v like s 2]}                     / which rows of t pass one condition, by L
ok:{[t;w]t where all pas[t]each w}                                              / those that pass all
OP:{[s]((0#`)!();(1#`strings)!enlist s;(1#`codes)!1#1b)}                        / symbols, texts, codes
one:{[nm;f;t;w;o]b:raw[f;cols t;o,(1#`where)!enlist w];N+:count each(t;b);      / t: all rows
 T[nm;eq[ok[t;w];ok[b;w]]];T[nm,": types";eq[0#t;0#b]]}                         / the same rows in the same order; each column keeps its type
pat:{[v]s:string distinct v;s:s where not any each s in\:"*?[]\000";            / patterns from a column's longest text of plain letters
 s:$[count s;s first idesc count each s;""];if[0=count s;s:enlist"a"];          / or a letter, where there is none
 h:(count[s]div 2)_s;                                                           / its second half
 (("*",(1#s),"*";"*",(3#h),"*";"*",s,"*";"*",s,"~*";s,"*";(2#s),"*"),           / a letter, a piece, all of it, what is nowhere, its front
  ("*",-2#s;s;"*?*";"*[a-m]*";enlist"*"))}                                      / its end, itself, and forms that only L judges
con:{[t;s;k]p:pat t k;                                                          / the lists of conditions for text column k
 (enlist each({(`like;x;y)}[k]each p),enlist(`ne;k;`)),                         / one condition
  (((`ne;k;`);(`like;k;p 1));((`like;last s;"*a*");(`like;k;p 0)))}             / two on one column, two on two
num:{[t;k]v:t k;w:asc distinct v;m:w(count w)div 2;n:first 0#v;                 / the lists of conditions for a column of numbers or times
 b:distinct(first w;m;last w;n);                                                / bounds: ends, middle, null
 if[type[v]in 5 6 7h;b:b,("j"$m;0N;0W;3000000000)];                             / and longs, one of them too large for an int
 (enlist each raze{[k;b](;k;b)each`eq`le`ge`lt`gt}[k]each b),                   / each verb with each bound
  enlist each{(`within;x;y)}[k]each(                                            / each pair once
   (first w;m);(m;last w);(n;m);(last w;first w))}                              / pairs: open to the null, and the wrong way round
mix:{[t;s;k]v:t k;m:v(count v)div 2;p:pat t s;                                  / m: a value from the middle
 ((`like;s;p 0);(`ge;k;m);(`ne;s;`))}                                           / a number beside texts: the order they are given in doesn't matter
cse:{[v;c]f:enlist hsym`$FX,v,"/",c,"/data/d/t";nm:v," ",c," ";                 / one server, one case
 m:@[.ch.raw.meta;f;{()}];if[()~m;:()];                                         / a table the library refuses is another test's
 t:@[{raw[x;();(0#`)!()]};f;{()}];if[0=count t;:()];                            / a type that L lacks, or no row
 ty:type each flip t;s:where 11h=ty;u:where ty in 5 6 7 8 9 12 14h;             / the columns of text, of numbers and of times
 {[nm;f;t;s;w]{[nm;f;t;w;o]one[nm,(-3!w)," ",-3!key o;f;t;w;o]                  / named by its options
  }[nm;f;t;w]each OP s}[nm;f;t;s]each(raze con[t;s]each s),(raze num[t]each u), / every form, column and condition
  $[(count s)&count u;enlist mix[t;first s;last u];()]}                         / and text with number
{[c]cse[;c]each ver c}each C                                                    / every case of every server
T["the option dropped ",string[N[0]-N 1]," of ",string[N 0]," rows";N[1]<N 0]   / or it did nothing
fin"CHWHERE"                                                                    / nothing was lost
