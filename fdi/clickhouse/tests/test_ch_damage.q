/ test_ch_damage.q: files that end early, and files that hold what L cannot take as
/ it is: a cut at the border of a packed block, a column whose name is too long for
/ a file, granules without row counts, a zero byte in a text, a rename under way.
/ Each must be an error that says what it is, never fewer rows or another value.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / the counts of T, and .ch
system"l ",dir,"part.q"                                                         / .mtw writes MergeTree parts
system"l ",dir,"fx.q"                                                           / the recorded files: FX, V the servers
rd:{.ch.clear[];@[{.Q.pqm .ch.read x};x;{x}]}                                   / a whole table, or the error text
le4:{reverse 0x0 vs"i"$x};u4:{(0x0 sv reverse x)mod 2147483648}                 / a number as four bytes, low first; and back, less the high bit

/ ── 1. an lz4 file cut where one of its packed blocks ends ────────────────────
/ The decoder takes such an end for the end of the file. bo: these borders: after
/ the frame's header, and after each block; the last one is before the end mark.
/ The flags say what a header and a block have besides: bit 3 a size, 0 a
/ dictionary, 4 a sum a block.
bo:{[x]f:0b vs x 4;p:7+(8*f 4)+4*f 7;r:enlist p;                                / 7: the magic number, two bytes of flags, their sum
 while[0<n:u4 x p+til 4;p+:4+n+4*f 3;r,:p];r}                                   / a length of 0 is the end mark
cb:{[nm;x;o]g:F"cut.native.lz4";p:bo x;                                         / x: a whole file, o: its table
 g 1:x;T[nm,": whole, ",string[count p]," borders";eq[nt o;@[nt;rd g;{x}]]];    / it reads, so the borders mean something
 r:{[g;x;p]g 1:p#x;rd g}[g;x]each p;b:where not 10h=type each r;                / cut at each of them
 T[nm,": an error at each";0=count b];                                          / not one table
 T[nm,": it says so: ",-3!first r;all has[;"lz4 frame"]each r]}                 / in the decoder's words
/ three Native blocks of 100 rows, each packed alone and stored as it is: a cut
/ leaves whole blocks, so nothing but the end mark shows that rows are missing
t:([]k:til 300;v:300?1000);                                                     / the rows
 bk:{.ch.write[x;F"b.native"];read1 F"b.native"}each 100 cut t                  / a Native file is its blocks, one after another
fr:0x04224d18604082,raze[{(@[le4 count x;3;:;0x80]),x}each bk],0x00000000       / a frame's header; the length with the bit for "stored"; the end mark
cb["whole blocks";fr;t];                                                        / an error at each border
 T["...of which a cut leaves some";(count each bk)~-4+1_deltas bo fr]           / the borders are the blocks'
.ch.write[u:([]k:til 200000;v:200000?1000000);                                  / 3.2 MB
 (F"w.native.lz4";`codec`rg!(`lz4;50000))];                                     / the plugin's own writer
cb["our own file";read1 F"w.native.lz4";u]                                      / blocks of the usual size
{g:hsym`$FX,x,"/native_lz4/t.native.lz4";                                       / the recorded case
 cb["a file of ",x;read1 g;rd g]}each V;                                        / and the servers'

/ ── 2. a name that is too long for a file ─────────────────────────────────────
/ above 127 letters a server stores the column under a hash of its name, which the
/ part does not list; a server told not to do that uses the name
nl:{`$x#"abcdefghij"};w:{flip(`k,x)!(til 100;"j"$100?1000)}                     / a name of x letters; a table with a column of that name
mt:{[nm;t].mtw.tab[D;nm;1#`k;16;1b;enlist t]}                                   / write it as a part
t:w n:nl 127;T["127 letters";eq[nt t;@[nt;rd mt[`n1;t];{x}]]]                   / the longest that keeps its name
t:w n:nl 140;h:mt[`n2;t];                                                       / L itself writes any name up to 255
 T["140 letters under their own name";eq[nt t;@[nt;rd h;{x}]]]                  / the file is there, so it is read
sd:string n;p:(1_string h),"/all_1_1_0/"                                        / the part
{system"mv '",p,sd,x,"' '",p,                                                   / its data and its marks
 "0123456789abcdef0123456789abcdef",x,"'"}each(".bin";".cmrk2");                / as a server stores it
.ch.clear[];                                                                    / a part once read is remembered, with its files' names
r:rd h;T["140 letters under a hash: ",-3!r;has[r;("nyi";60#sd)]]                / which column; L cuts an error at 255 bytes, so the reason may be gone
T["...the other column is read";                                                / by the call that takes a list of columns
 (til 100)~@[{.ch.raw.read[(enlist x;1#`k)]`k};h;{x}]]                          / it has its own file

/ ── 3. granules of a fixed number of rows (index_granularity_bytes = 0) ───────
h:mt[`g1;([]k:til 100;v:til 100)];p:(1_string h),"/all_1_1_0/"                  / a part of today's form
{b:14_-8!"j"$raze flip(16*til 7;7#0);(hsym`$p,x,".mrk")1:b;                     / the older marks: where a granule is, not how many rows it has
 system"rm '",p,x,".cmrk2'"}each("k";"v");                                      / and none of the new
r:rd h;T["granules without row counts: ",-3!r;                                  / not a word about a missing file
 has[r;("nyi";"index_granularity_bytes";"g1")]]                                 / the setting that makes them, and where

/ ── 4. a zero byte in a text ──────────────────────────────────────────────────
/ a symbol ends at a zero byte, so the column has to be read as strings; one Native
/ block by hand: columns, rows, name, type, data
le8:{14_-8!"j"$x,()};s1:{("x"$count x),"x"$x}                                   / longs; a text with its length
Z:("ab";"a\000b";"";"b\000")                                                    / inside, and at the end
nat:{[ty;b]g:F"nul.native";g 1:0x0104,s1["zed"],s1[ty],b;g}                     / one column zed of four rows
fx4:raze{"x"$4#x,4#"\000"}each Z                                                / as FixedString(4): filled up with zeros
NT:(("String";raze s1 each Z;Z);                                                / (type; bytes; what has to come back): each text with its length
 ("Nullable(String)";0x00000100,raze s1 each Z;Z);                              / the bytes; a flag a row first: the third is null
 ("FixedString(4)";fx4;("ab";"a\000b";"";1#"b"));                               / zeros at the end are filling
 ("LowCardinality(String)";                                                     / a dictionary of its own
 (le8 1 1536 4),(raze s1 each Z),le8[4],0x00010203;Z);                          / version, kind of codes, a dictionary of four, four codes
 ("Enum8('ab' = 0, 'a\\0b' = 1, '' = 2, 'b\\0' = 3)";0x00010203;Z))             / the names are in the type
{[ty;b;z]g:nat[ty;b];r:rd g;                                                    / as symbols
 T["a zero byte in ",ty,": ",-3!r;has[r;("zed";"strings")]];                    / which column, and the option
 r:rd(g;(1#`strings)!enlist 1#`zed);                                            / with it
 T["...as strings: ",-3!r;$[98h=type r;z~{x,()}each r`zed;0b]]}./:NT;           / every byte
r:rd nat["String";raze s1 each("ab";"c";"";"ab")];                              / the first case again
 T["the same without one: ",-3!r;eq[r;([]zed:`ab`c``ab)]]                       / so the bytes above are right

/ ── 5. a rename that has not reached a part ───────────────────────────────────
/ A replicated table keeps its mutations in another place, so no mutation_ file
/ says that one is waiting. The part still has the column under its old name.
h:mt[`rn;([]k:til 100;v:til 100)];s:F"ch_db/metadata/default/rn.sql";           / a table, and the statement it was made with
ddl:"c"$read1 s;as:{s 1:"x"$ssr[ddl;"`v`";x];rd h};                             / the table read with another text for its column v
r:as"`w`";T["renamed: ",-3!r;has[r;("with column v";"rn")]];                    / an error with the part and its column, not a column of zeros
r:as"`w` Int64,\n`v`";T["added: ",-3!r;                                         / a new column; the part has nothing the table lost
 $[98h=type r;(100#0)~r`w;0b]&(til 100)~r`v];                                   / so its old rows hold the default
s 1:"x"$ddl;T["as it was";(til 100)~rd[h]`v]                                    / the statement put back
system"sleep 0.1";cn:{cols .ch.read h};                                         / the folder is old enough to be known by its times
T["known";`k`v~cn[]];s 1:"x"$ssr[ddl;"`v`";"`w` Int64,\n`v`"];                  / a column added: the statement changes, the folder does not
T["a new column is seen: ",-3!r;`k`w`v~r:cn[]];                                 / without .ch.clear
system"sleep 0.1";cn[];s 1:"x"$ddl;T["and gone again: ",-3!r;`k`v~r:cn[]];      / the same the other way
system"sleep 0.1";cn[];hdel s;T["no statement: ",-3!r;`k`v~r:cn[]];             / the part alone
s 1:"x"$ssr[ddl;"`v`";"`w` Int64,\n`v`"];                                       / and a statement where there was none
T["a statement made later: ",-3!r;`k`w`v~r:cn[]];s 1:"x"$ddl;                   / seen as well
h:mt[`r2;([]k:til 100;v:til 100;z:neg til 100)];                                / a part with two columns that an ALTER can mix up
s:F"ch_db/metadata/default/r2.sql";ddl:"c"$read1 s;                             / its statement
MF:(1_string h),"/mutation_2.txt";                                              / where a server keeps the commands that wait, unless the table is replicated
mu:{hsym[`$MF]1:"x"$"format version: 1\ncommands: ",x,"\n"};                    / such a file
Zc:"`z` Int64";sw:{ssr[ssr[x;", ",Zc;""];"`v`";"`z`"]};                         / the statement without the old z, and with v under its name
to:{s 1:"x"$x;rd h};wt:{has[x;("has not reached";"r2")]};                       / read under a statement; the error of a part that waits
T["another statement";(count[ddl]-count Zc)=2+count sw ddl];                    / one column less, and v under another name of one letter
T["replicated, z dropped, v now z: ",-3!r;wt r:to sw ddl];                      / the part's z is the dropped one
mu"DROP COLUMN z, RENAME COLUMN v TO z";                                        / the same where the server tells it
T["the same with its file: ",-3!r;wt r:to sw ddl];                              / no other answer
mu"RENAME COLUMN v TO t, RENAME COLUMN z TO v, RENAME COLUMN t TO z";           / two names changed places: none is missing
T["v and z swapped: ",-3!r;wt r:to ddl];                                        / only the file knows
mu"DROP COLUMN z";r:to ssr[ddl;", ",Zc;""];                                     / a drop alone leaves no doubt
T["a drop that waits: ",-3!r;(([]k:til 100;v:til 100))~nt r];                   / the column is gone, the others are as they were
mu"DELETE WHERE k = 1000";T["a delete that waits";3=count cols to ddl];         / it names no column anew
hdel hsym`$MF;r:to ssr[ddl;", ",Zc;""];                                         / without a file nobody says that it was only a drop
T["a drop on a replicated table: ",-3!r;wt r];to ddl;                           / so it is an error until the part is rewritten
/ ── 6. what is there but cannot be read, or belongs to another table layout ───
h:mt[`u1;([]k:til 100;v:til 100)];u:1_string h;p:u,"/all_1_1_0/";               / a good table and its part
J:"serialization.json";ok:{r:rd h;$[10h=type r;0b;(til 100)~r`v]};              / how strings and sparse columns are stored; is the table read whole?
T["a good table";ok[]];                                                         / before anything is changed
system"mv '",p,J,"' '",p,"no'; mkdir '",p,J,"'";                                / a directory of that name: there, and not readable for anybody
T["a file that cannot be read: ",-3!r;has[r:rd h;enlist J]];                    / an error with its name, not a part without the file
system"rmdir '",p,J,"'";                                                        / now it is not there, as in the parts of old servers
T["one that is not there";ok[]];                                                / this is no error, and nothing was kept from the failed read
w:F"ch_db/metadata/default/u1.sql";m:1_string w;b:read1 w;                      / the statement the table was made with
hdel w;system"mkdir '",m,"'";                                                   / a directory of that name
T["a statement that cannot be read: ",-3!r;has[r:rd h;enlist"u1.sql"]];         / no table with fewer columns
system"rmdir '",m,"'";T["a table without one";ok[]];w 1:b;                      / the parts alone, as documented
system"mv '",p,"no' '",p,J,"'; ln -s all_3_3_0 '",u,"/all_3_3_0'";              / a part that leads to itself
T["a part that cannot be entered: ",-3!r;has[r:rd h;enlist"all_3_3_0"]];        / an error, never the rows of the others alone
system"rm '",u,"/all_3_3_0'";T["and without it";ok[]];                          / the table is whole again
f:hsym`$u,"/format_version.txt";b:@[read1;f;0#0x00];f 1:"x"$"0\n";              / the layout with days in the names of the parts
T["the old layout: ",-3!r;has[r:rd h;enlist"old layout"]];                      / its names would be read as other blocks
$[count b;f 1:b;hdel f];T["and today's";ok[]]                                   / as it was
T["a number as text: ",-3!r;has[r:@[.ch.read;(h;(1#`strings)!1#`k);{x}];        / only texts can be read as lists of characters
  ("no text";"k")]]                                                             / the error names the column

/ ── 7. several folders: disks of one table, shards, backups, the same one twice ─
t1:([]k:til 8;v:10+til 8);t2:([]k:100+til 8;v:20+til 8);                        / the rows of two inserts
dk:{[r;nm;l]1_string .mtw.tab[D,r;nm;1#`k;4;1b;l]};                             / a table under root r
mv:{[d;a;b]system"mv '",d,"/",a,"' '",d,"/",b,"'"};                             / give a part another name
tw:{rd hsym each`$x};                                                           / read folders in one call
er:{[r;a;b]has[r;(a;b;"or two tables?")]};                                      / an error that names both
A:dk["da/";`t;(t1;t2)];B:dk["db/";`t;enlist t1,t2];                             / both parts on one disk, their merge on the other
mv[B;"all_1_1_0";"all_1_2_1"];                                                  / named after the blocks that it covers
T["two disks: ",-3!r;er[r:tw(A;B);A;B]];                                        / one table or two: L cannot know
T["in the other order";er[tw(B;A);A;B]];                                        / the same error
T["each folder alone";all(t1,t2)~/:nt each rd each hsym each`$(A;B)];           / is a table
{[x]f:"'",A,"/all_2_2_0/",x,"' ";g:"'",D,"away' ";                              / one file of the second part
 system"mv ",f,g;r:rd hsym`$A;system"mv ",g,f;                                  / a copy that was cut short, and then whole again
 T["a part without ",x,": ",-3!r;has[r;("all_2_2_0";x)]]                        / its rows are missed by name, not left out
 }each("count.txt";"columns.txt");                                              / what every part has
S:dk["s1/";`t;enlist t1,t2];U:dk["s2/";`t;(t1;t2)];                             / two shards, each with blocks from 1
mv[S;"all_1_1_0";"all_1_5_1"];                                                  / the first merged five inserts
T["two shards: ",-3!r;er[r:tw(S;U);S;U]];                                       / 16 rows of the second would be missing
V1:dk["v1/";`t;enlist t1];V2:dk["v2/";`t;enlist t2];                            / shards of one part each
T["shards with parts of one name";(t1,t2)~nt tw(V1;V2)];                        / other hashes, so other rows: all are read
mv[V2;"all_1_1_0";"all_2_2_0"];                                                 / other blocks
T["parts that do not overlap";(t1,t2)~nt tw(V1;V2)];                            / no doubt about any row
system"mkdir -p '",D,"k/'; cp -R '",D,"da' '",D,"k/'";                          / a backup of the first
K:ssr[A;"da/";"k/da/"];T["two backups: ",-3!r;er[r:tw(A;K);A;K]];               / its rows would count twice
T["the same folder twice";(t1,t2)~nt tw(A;A)];                                  / each row once
system"ln -s '",A,"' '",D,"lnk7'";                                              / another name for it
T["and by a link";(t1,t2)~nt tw(A;D,"lnk7")];                                   / still once
O:dk["dc/";`o;enlist t1];T["another table covers nothing";                      / its part all_1_1_0 lies in the merged one's blocks
 24=count tw(B;O)]                                                              / 16 rows and 8

/ ── 8. the names of an enum changed by an ALTER, which rewrites no part ───────
EC:"/wide_kinds";v:last V;e:FX,v,EC;                                            / a table as the last server wrote it
q:hsym`$e,"/metadata/d/t.sql";g:hsym`$e,"/data/d/t";o:"c"$read1 q;              / its statement and its directory
en:{[a;b]q 1:"x"$ssr[o;a;b];r:rd g;$[10h=type r;r;string r`e]};                 / column e with other names in the statement
w:en["`e`";"`e`"];T["as recorded: ",-3!count each group w;"y"in raze w];        / it holds x and y
T["a value added";w~en["'y' = 2";"'y' = 2, 'w' = 3"]];                          / the old part goes on being read
T["a name changed: ",-3!distinct r;(ssr[;"y";"z"]each w)~r:                     / by number, as the server reads it
  en["'y' = 2";"'z' = 2"]];                                                     / one stored value never has two names
T["a value removed: ",-3!r;has[r:en["'y' = 2";"'y' = 3"];                       / the part holds a number without a name
  enlist"enum e lacks a value"]];                                               / an error that names the column
q 1:"x"$o;T["the statement put back";w~en["`e`";"`e`"]]                         / as recorded
fin"CHDAMAGE"                                                                   / no damaged file gave a table
