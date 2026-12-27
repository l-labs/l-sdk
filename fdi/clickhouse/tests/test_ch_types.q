/ test_ch_types.q: Native files written and read again: every type .ch.write
/ takes, nulls, the three codecs, many blocks, windows, lists of files, and the
/ values that are refused.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, eq and .ch
RD:{.Q.pqm .ch.read x}                                                          / a whole file as a table in memory

/ ── 1. every type, with nulls, by every codec ─────────────────────────────────
n:25000                                                                         / five blocks of 5000
c:`b`g`h`i`j`e`f`s`u`d`p`tm                                                     / one column a type, named by its letter; u a guid, tm a time
t:flip c!(n?01b;"x"$n?256;n?(-5000h;0h;5000h;0Nh);                              / boolean, byte, short
 n?(-100000i;0i;100000i;0Ni);n?(-10000000000j;0j;10000000000j;0N);              / int, long
 "e"$n?(-1.5;0.0;3.25;0n);n?(-100.5;0.0;200.75;0n);                             / real, float: 0n is a NaN there
 n?`alpha`beta``gamma`delta;@[n?0Ng;5*til n div 5;:;0Ng];                       / symbol with the empty one; guid with a null in five
 n?(2013.07.01;2020.01.01;2026.12.20;0Nd);                                      / date
 n?(2013.07.01D00:00:00.123456;2020.01.01D12:34:56.789;0Np);                    / timestamp
 n?(00:00:00.000;12:34:56.789;0Nt))                                             / time
w:@[t;`g`tm;:;("h"$t`g;"i"$t`tm)]                                               / what comes back: a byte as UInt8, so short; a time as Int32
{[f;o].ch.write[t;$[count o;(F f;o);F f]];r:RD F f;                             / write, read whole
 T[f,": names and row count";(c~cols r)&n=count r];                             / the shape first
 {[f;r;x]T[f,": column ",string x;eq[w x;r x]]}[f;r]each c;}'[                  / then each column, bit for bit
 ("none.native";"lz4.native.lz4";"zst.native.zst";"blk.native");                / packed as its name says
 (();`codec`rg!(`lz4;4096);`codec`rg!(`zstd;5000);`codec`rg!(`none;5000))];     / one block, and many

/ ── 2. header facts and windows ───────────────────────────────────────────────
m:.ch.meta F"blk.native"                                                        / from the block headers
T["meta: rows, and five blocks that add up to them";                            / the first thing a query asks
 (n=m`rows)&(5=count r)&n=sum r:first m`rg]                                     / rg: rows a block
k:.ch.rg F"blk.native"                                                          / columns and blocks of one file
x:([]i:t`i;j:t`j;s:t`s)                                                         / the columns the windows ask for
T["blocks 1 and 2";eq[k[`i`s;1;3];(`i`s#x)5000+til 10000]]                      / one window
T["blocks 0, 3, 4";eq[k[`j`s;0 3;1 5];(`j`s#x)(til 5000),15000+til 10000]]      / two in one call, in order
T["no block: no row, but the types";eq[k[`i`s;0;0];0#`i`s#x]]                   / as an over-budget query asks for it

/ ── 3. 80,000 distinct strings ────────────────────────────────────────────────
u:`$"https://example.com/page/",/:string[til 80000],\:"/detail"                 / more than a 2-byte code can name
.ch.write[([]id:til 80000;url:u);(F"high.native";`codec`rg!(`none;16384))];     / in five blocks
r:RD F"high.native"                                                             / one dictionary from five
T["80000 distinct strings";eq[r;([]id:til 80000;url:u)]]                        / each in its row
T["like over that column";111=sum r[`url]like"*/page/123*"]                     / 123, 1230 to 1239, 12300 to 12399

/ ── 4. no rows ────────────────────────────────────────────────────────────────
.ch.write[e:([]a:0#0i;b:0#0j;c:0#`);F"empty.native"];                           / a header and nothing else
T["a table with no row keeps names and types";eq[e;RD F"empty.native"]]         / not an error

/ ── 5. lists of files ─────────────────────────────────────────────────────────
tA:([]k:til 1000;v:1000?100j);tB:([]k:1000+til 1500;v:1500?100j)                / rows that say which file they are from
.ch.write[tA;F"part_a.native"];.ch.write[tB;F"part_b.native"];                  / names in the order of the rows
T["a pattern reads its files in the order of their names";                      / part_a first
 eq[nt tA,tB;nt RD F"part_*.native"]]                                           / whatever the directory says
T["a list reads them in its own";                                               / b before a
 eq[nt tB,tA;nt RD F each("part_b.native";"part_a.native")]]                    / the caller's order
.ch.stream[F"blk.native";F"spl"];                                               / the same file as a splayed table
T["streamed into a splay";eq[RD F"blk.native";select from get F"spl/"]]         / the answer of a read; test_ch_stream.q has the rest

/ ── 6. what the format cannot hold is refused by name; a null stays one ───────
L:F"lim.native"                                                                 / written over again and again
wv:{[c;v]r:@[{.ch.write[x;L];RD L};flip(`a,c)!(til count v;v);{x}];             / write column c, read it
 $[10h=type r;r;eq[v;r c]]}                                                     / the error, or whether it came back
no:{[c;v;w].ch.write[o:([]a:1 2);L];r:wv[c;v];                                  / an old file is there first
 T["refused: ",(-3!v),": ",-3!r;                                                / never changed in silence
  has[r;("ch_write: ";"column ",string c;w;"is outside 1900.01.01 to ")]];      / the column, the value and the range
 T["...and the old file stays: ",-3!v;eq[o;RD L]];}                             / nothing was replaced
no[`p]'[(2024.01.01D 0Wp;(0Np;-0Wp);enlist 2262.04.11D23:47:16.854775808;       / infinities; one ns too late
  enlist 1899.12.31D23:59:59.999999999;2024.01.01D 2280.01.01D);                / one ns too early; far past the end
 ("0Wp";"-0Wp";"2262.04.11D23:47:16.854775808";                                 / the value as L prints it
  "1899.12.31D23:59:59.999999999";"2280.01.01D00:00:00.000000000")];            / each to the ns
no[`d]'[(2024.01.01 0Wd;(0Nd;-0Wd);enlist 2300.01.01;enlist 1899.12.31);        / the same for dates
 ("0Wd";"-0Wd";"2300.01.01";"1899.12.31")];                                     / by the day
T["the first and the last timestamp";                                           / a table of the three
 wv[`p;2262.04.11D23:47:16.854775807 1900.01.01D 0Np]]                          / the edges themselves are fine
T["the first and the last date";wv[`d;2299.12.31 1900.01.01 0Nd]]               / and with a null
hdr:{.ch.write[([]c:x);L];"c"$read1 L}                                          / the bytes of a file, the type's name in clear
{T["only a null makes a column Nullable: ",string .Q.t abs type x;              / a type a letter
  (hdr[x]like"*Nullable(*")&not hdr[1_x]like"*Nullable(*"]}                     / with the null, and without it
 each"hijnmuvtdp"$\:0N 1 2;                                                     / with the null, and without
{T["the null of ",(.Q.t abs type x)," comes back";                              / the lowest number of its type there
 eq[x;(RD .ch.write[([]c:x);L])`c]]}each                                        / beside infinities, which are plain numbers there
 (0N 1 -0W 0W;0N 1 -0W 0Wi;0N 1 -0W 0Wh);                                       / long, int, short

/ ── 7. a zero byte ────────────────────────────────────────────────────────────
/ L's symbols end at a zero byte, its strings do not: test_ch_mergetree.q has the
/ files of a server that hold one.
fin"CHTYPES"                                                                    / every type both ways
