/ part.q: write a small MergeTree table from tables in memory, for the tests.
/ Wide parts, no codec, one block a granule.  .mtw.tab[root;name;key;gran;fin;parts]
/ answers the table's directory; parts is a list of tables, one part each, already
/ in key order.  Types: h i j e f d as Int16 Int32 Int64 Float32 Float64 Date, a
/ symbol as String; a column named in .mtw.nul is Nullable.  fin: write the last
/ row's key as a closing index entry (without it the last granule has no bounds).
\d .mtw
nul:0#`                                                                         / Columns to write as Nullable
tn:"hijefds"!("Int16";"Int32";"Int64";"Float32";"Float64";"Date";"String")      / L type -> the type's name
ty:{[c;v]s:tn .Q.t abs type v;$[c in nul;"Nullable(",s,")";s]}                  / A column's type name
raw:{$[11h=type x;"x"$raze string x;14h=type x;14_-8!"h"$10957+"i"$x;14_-8!x]}  / A vector's bytes as stored (a date is days from 1970)
K:{0x0 sv x}each(0xc3a5c85c97cb3127;0xb492b66fbe98f273;0x9ae16a3b2f90404f;      / CityHash128 1.0.2, the sum before every block: its constants
 0xc949d7c7509e6557;0x9ddfea08eb382d69)                                         / ...the four of its mixing steps, and the one of its last
bx:{0b sv(0b vs x)<>0b vs y};rt:{0b sv neg[y]rotate 0b vs x}                    / xor; rotate right, on a long's 64 bits
mx:{bx[x;0b sv(47#0b),17#0b vs x]};le:{reverse 0x0 vs x}                        / x xor x>>47; a long's bytes, low first
f8:{[s;o]0x0 sv reverse s o+til 8};f4:{[s;o]0x0 sv(4#0x00),reverse s o+til 4}   / 8 and 4 bytes at o as a number
h16:{[u;v]k:K 4;k*mx k*bx[v;mx k*bx[u;v]]}                                      / two numbers to one
wk:{[s;o;x;y]z:f8[s;o+24];x+:f8[s;o];y:rt[y+x+z;21];c:x;                        / 32 bytes into a pair
 x+:f8[s;o+8]+f8[s;o+16];(x+z;y+c+rt[x;44])}                                    / ...seeded with the pair x y
cty:{[s]m:count s;x:$[m<16;bx[f8[s;0];m*K 0];bx[f8[s;0];K 3]];                  / the sum of bytes s (9 or more: a block's header)
 y:$[m<16;bx[f8[s;m-8];K 1];f8[s;8]];s:$[m<16;0#s;16_s];n:count s;              / x y: the seed, from the first 16 bytes or the ends of fewer
 if[n<128;a:x;b:y;c:0;d:0;                                                      / a short tail: by its length
  $[n<=16;[a:K[1]*mx a*K 1;                                                     / 16 bytes or fewer: one number t stands for them
    t:$[n>8;bx[h16[f8[s;0];rt[n+f8[s;n-8];n]];f8[s;n-8]];                       / 9 to 16: the first 8 and the last 8
     n>=4;h16[n+8*f4[s;0];f4[s;n-4]];                                           / 4 to 8: the same by fours
     n>0;K[2]*mx bx[K[2]*("j"$s 0)+256*"j"$s n div 2;                           / 1 to 3: the first, the middle...
       K[3]*n+4*"j"$last s];K 2];                                               / ...and the last; none: a constant
    c:t+b*K 1;d:mx a+$[n>=8;f8[s;0];c]];                                        / c d: the second pair of the state
   [c:h16[K[1]+f8[s;n-8];a];d:h16[b+n;c+f8[s;n-16]];a+:d;p:0;                   / 17 to 127: seeded from the end...
    while[p<n-16;a:K[1]*bx[a;K[1]*mx K[1]*f8[s;p]];b:bx[b;a];                   / ...then 16 bytes a turn, the first 8...
     c:K[1]*bx[c;K[1]*mx K[1]*f8[s;p+8]];d:bx[d;c];p+:16]]];                    / ...and the next 8
  a2:h16[a;c];b2:h16[d;b];:le[bx[a2;b2]],le h16[b2;a2]];                        / four numbers to two, as 16 bytes
 z:n*K 1;v0:f8[s;0]+K[1]*rt[bx[y;K 1];49];v:(v0;f8[s;8]+K[1]*rt[v0;42]);        / 128 bytes and more: two pairs of state
 w:(x+K[1]*rt[y+z;35];K[1]*rt[x+f8[s;88];53]);p:0;                              / ...and three single numbers x y z
 while[n>=128;do[2;x:bx[K[1]*rt[x+y+v[0]+f8[s;p+16];37];w 1];                   / 64 bytes a turn
   y:bx[K[1]*rt[y+v[1]+f8[s;p+48];42];v 0];z:rt[bx[z;w 0];33];                  / ...x y z mixed first...
   u:wk[s;p;K[1]*v 1;x+w 0];w:wk[s;p+32;z+w 1;y];                               / ...then both pairs...
   v:u;t:z;z:x;x:t;p+:64];n-:128];                                              / ...and x and z change places
 y+:z+K[0]*rt[w 0;37];x+:K[0]*rt[z+v 0;49];t:32;                                / the state after the last whole turn
 while[t<n+32;y:v[1]+K[0]*rt[y-x;42];w:(w[0]+f8[s;16+p+n-t];w 1);               / the last bytes, 32 a turn, from the end
  x:w[0]+K[0]*rt[x;49];w:(w[0]+v 0;w 1);v:wk[s;p+n-t;v 0;v 1];t+:32];           / ...so a turn can overlap bytes already used
 x:h16[x;v 0];y:h16[y;w 0];le[y+h16[x+v 1;w 1]],le h16[x+w 1;y+v 1]}            / the whole state to 16 bytes
blk:{b:0x02,(14_-8!"i"$(9+count x;count x)),x;cty[b],b}                         / One uncompressed block: checksum, method, sizes, bytes
wr:{[f;b](hsym`$f)1:b;}                                                         / Write bytes to a file
sub:{[d;s;g;r]b:{$[count x;blk x;0#0x00]}each g;o:0,sums count each b;          / A substream: a block a granule...
 wr[d,s,".bin";raze b];                                                         / ...its data file...
 wr[d,s,".cmrk2";blk 14_-8!"j"$raze((-1_o),'0,'r),enlist(last o;0;0)];}         / ...and its marks, with the closing mark
col:{[d;g;c;v]r:count each w:g cut v;z:null v;                                  / A column in granules of g rows
 if[c in nul;sub[d;string[c],".null";{"x"$x}each g cut z;r];                    / Nullable: the flags first...
  v:$[type[v]in 8 9h;@[v;where z;:;0f];0^v];w:g cut v];                         / ...and a stored zero under each null
 if[11h=type v;sub[d;string[c],".size";{14_-8!count each string x}each w;r]];   / A string: its lengths, then the bytes
 sub[d;string c;raw each w;r];}                                                 / The values
sbs:{[c;v]s:$[c in nul;enlist".null";()],$[11h=type v;enlist".size";()];        / The substreams of a column, in file order
 s:s,enlist"";h:string[count s]," substreams for column `",string[c],"`:";      / the values come last; h: the line over them
 enlist[h],"\t",/:string[c],/:s}                                                / one line each, after a tab
part:{[d;k;g;fin;t]system"mkdir -p '",d,"'";c:cols t;n:count t;                 / One part directory d from table t, key columns k
 wr[d,"count.txt";"x"$string[n],"\n"];                                          / Rows
 wr[d,"checksums.txt";md5"c"$-8!t];                                             / a server lists its hashes here; only equal rows give equal ones
 h:{[c;v]"`",string[c],"` ",ty[c;v]}'[c;value flip t];                          / `name` Type lines
 l:(string count c)," columns:";f:{[d;n;x]wr[d,n;"x"$"\n"sv x,enlist""]}[d];    / f: write lines to a file of the part
 f["columns.txt";("columns format version: 1";l),h];                            / the names and types
 f["columns_substreams.txt";("columns substreams version: 2";l),                / which files...
  raze sbs'[c;value flip t]];                                                   / ...belong to which column
 wr[d,"serialization.json";"x"$"{\"types_serialization_versions\":",            / strings are written as lengths and bytes...
  "{\"string\":1},\"version\":1}"];                                             / ...which is version 1
 col[d;g]'[c;value flip t];                                                     / Every column
 i:(g*til ceiling n%g),$[fin;n-1;()];                                           / Index rows: each granule's first, and the last
 wr[d,"primary.cidx";blk raze{[t;k;r]raze{raw 1#x}each t[r]k}[t;k]each i];}     / The key of each, fixed width
tab:{[root;nm;k;g;fin;ps]nm:string nm;m:root,"ch_db/metadata/default/";         / a table nm with key columns k, g rows a granule, under root
 d:root,"ch_db/data/default/",nm,"/";system"mkdir -p '",m,"' '",d,"'";          / the two trees a server keeps
 wr[d,"format_version.txt";"x"$"1"];t:first ps;                                 / what makes the directory a table; t: its columns
 h:", "sv{[c;v]"`",string[c],"` ",ty[c;v]}'[cols t;value flip t];               / the columns of the statement
 kk:", "sv string k;wr[m,nm,".sql";"x"$"ATTACH TABLE _ UUID ",                  / the reader finds the key in this file
  "'11111111-2222-3333-4444-555555555555'\n(\n",h,"\n)\nENGINE = MergeTree\n",  / any id will do
  "PRIMARY KEY (",kk,")\nORDER BY (",kk,")\n",                                  / rows are in this order in every part
  "SETTINGS index_granularity = ",string[g],"\n"];                              / rows a granule
 {[d;k;g;fin;t;j]j:string j;part[d,"all_",j,"_",j,"_0/";k;g;fin;t]              / a part's name: the inserts it holds, and how often it was merged
  }[d;k;g;fin]'[ps;1+til count ps];                                             / numbered from 1
 hsym`$-1_d}                                                                    / the table, as .ch.read takes it
\d .
