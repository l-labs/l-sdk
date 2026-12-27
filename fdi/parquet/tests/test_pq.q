/ test_pq.q: what .pq promises: a table comes back as it was, by its bytes, in
/ every type, codec and way to read, and what can't be done is said by name.
/   l test_pq.q       $L_PQ_LIB: the library; without it the one cargo built
R:{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"../../"                / the plugins' folder
system"l ",R,"clickhouse/tests/t.q"                                             / the counts, a directory of its own, the last line
system"l ",dir,"../pq.q"                                                        / the functions under test; it ends in 'pq-lib without a library
B:{(-8!x)~-8!y}                                                                 / the same type, order and every bit; ~ would allow rounding
E:{[f;x]@[f;x;{x}]}                                                             / the answer, or the text of the error
W:{[n;t;o].pq.write[t;(F n;o)];.Q.pqm .pq.read F n}                             / write, and read all of it into memory
\S 7                                                                            / the same rows each time
n:100000                                                                        / more than a page of a column holds
t:([]id:til n;s:n?`4;px:n?100.;q:n?1000i;b:n?0b;d:2026.01.01+n?300)             / six types
/ ── types ──────────────────────────────────────────────────────────────────
V:`bool`guid`byte`short`int`long`real`float`sym!(101b;3?0Ng;0x00ff7f;           / three of each
 -5 0 0Nh;-5 0 0Ni;-5 0 0N;-1.5 0 0Ne;-1.5 0 0n;`a``b)                          / the last or the middle is a null where there is one
V,:`ts`span!((2026.01.01D01;0Np;1999.12.31D23:59:59.999999999);                 / nanoseconds survive
 (1D;0Nn;-0D00:00:00.000000001))                                                / and a span below zero
V,:`date`month!((2026.01.01;0Nd;1970.01.01);(2026.01m;0Nm;1999.12m))            / before 1970 and 2000 too
V,:`minute`second`time!((00:01;0Nu;23:59);(00:00:01;0Nv;23:59:59);              / within a day
 (00:00:00.001;0Nt;23:59:59.999))                                               / all that Parquet has a place for
{[k]T["type ",string k;B[c;W["ty.parquet";c:([]c:V k);()!()]]]}each key V;      / one column each, alone in its file
T["datetime comes back as timestamp";12h=type W["z.parquet";                    / the guide says so
 ([]z:(2026.01.01T12:00;0Nz));()!()]`z]                                         / Parquet has one type for both
dom:`a`b                                                                        / the domain of an enumeration is L's own
T["an enumeration as its symbols";B[([]s:`a`b`a);                               / so the file has the symbols
 W["e.parquet";([]s:`dom$`a`b`a);()!()]]]                                       / and needs no domain to be read
T["no row";(0#t)~W["o.parquet";0#t;()!()]]                                      / names and types are still there; 0# adds an attribute, so not by its bytes
/ ── options ────────────────────────────────────────────────────────────────
{[c]T["codec ",string c;B[t;W["c.parquet";t;(enlist`codec)!enlist c]]]}each     / the same rows from each
 `none`zstd`snappy`lz4`gzip;                                                    / all that it writes
T["no dictionary, no statistics";B[t;W["n.parquet";t;`dict`stats!00b]]]         / the plain form of every column
g:W["g.parquet";t;(enlist`rg)!enlist 10000]                                     / groups of ten thousand rows
T["ten groups";B[t;g]&10000 10000~count each                                    / the first and the tenth are full
 .pq.rg[F"g.parquet";`id]./:(0 1;9 10)]                                         / each read by itself
/ ── ways to read ───────────────────────────────────────────────────────────
f:F"g.parquet"                                                                  / the file with ten groups
T["groups 2 and 3";B[select id,px from t where id within 20000 39999;           / by position, the end excluded
 .pq.rg[f;`id`px;2;4]]]                                                         / two of the columns
q:{select n:count i,sum px by s from x where id<15000,b}                        / reads some groups and four columns
T["a query over the file";B[q t;q .pq.read f]]                                  / as over the table in memory
.pq.clear[];.pq.st0[];.pq.budget:100000                                         / less than a column takes, so the query runs in parts
T["groups left out by their bounds";(exec sum q from t where id>=90000)=        / the right answer
 exec sum q from .pq.read f where id>=90000]                                    / it is all in the last group
T["nine of ten";1 9~.pq.st`rg_read`rg_pruned]                                   / and only that one was read
.pq.budget:0j                                                                   / the default again
.pq.write[update id+n from t;F"h.parquet"];                                     / a second file of the same form
u:t,update id+n from t                                                          / both as one table
T["two files as one table";B[u;.Q.pqm .pq.read f,F"h.parquet"]]                 / in the order that was given
T["a pattern";B[u;.Q.pqm .pq.read D,"[gh].parquet"]]                            / in the order of the names
T["to a splayed table, its rows";n=.pq.stream[f;F"sp"]]                         / the count is the answer
T["and what they hold";t~select from get F"sp/"]                                / symbols stand there as an enumeration, so not by the bytes
/ ── many columns ───────────────────────────────────────────────────────────
mc:flip(`$"c",/:string til 3000)!3000#(til 5;5?1.;`a`b```c;5?0Ng;5#1b)          / five types that are read in different ways, and their order counts
T["3000 columns";B[mc;W["m.parquet";mc;(enlist`rg)!enlist 2]]]                  / in three groups
k:`c2999`c7`c1501                                                               / not in the order of the file
T["some of them";B[?[mc;();0b;k!k];.pq.raw.read(F"m.parquet";k)]]               / in the order asked for
/ ── errors ─────────────────────────────────────────────────────────────────
T["no such file, by name";                                                      / not an empty table
 E[.pq.read;F"none.parquet"]~"pq-nofile: ",D,"none.parquet"]                    / the whole path
T["no file for a pattern";E[.pq.read;D,"none*"]~"pq-nofile: ",D,"none*"]        / the pattern as it was looked for
F["bad.parquet"]0:enlist"no";                                                   / text under a name that promises more
T["not a Parquet file";has[E[.pq.read;F"bad.parquet"];"Parquet file"]]          / the library says what it expected
w:{E[.pq.write x;y]}                                                            / a write that may fail
T["an unknown codec";has[w[t;(F"x.parquet";(enlist`codec)!enlist`rot13)];       / it isn't taken for none
 ("codec";"rot13")]]                                                            / both words
T["a column of texts";10h=type w[([]c:("ab";"c"));F"x.parquet"]]                / symbols are the way
T["no file is left of a write that failed";()~key F"x.parquet"]                 / nor a part of one
.pq.write[t;F"k.parquet"];w[([]p:1#0Wp);F"k.parquet"];                          / a value that the file can't hold
T["an old file stays";B[t;.Q.pqm .pq.read F"k.parquet"]]                        / as it was
/ ── a part's total that is null counts, as in memory ───────────────────────
/ Row groups of 2 rows: the first one's sum of f is NaN (0w and -0w). An L without
/ .Q.jn joins the parts in another way, so there this is not asked, and said.
nt:([]g:0 0 0 0 1 1 1 1;f:0w -0w 5 5 1 2 3 4f;w:8#1f)                           / four parts
.pq.write[nt;(F"nul.parquet";(enlist`rg)!enlist 2)];                            / as a file
nq:("select sum f from t";"select avg f by g from t";"select prd f from t";     / totals, whole and by group
 "select w wsum f,s:sum f by g from t")                                         / also of two columns
ask:{[t;q]@[value;ssr[q;"from t";"from ",string t];{x}]}                        / the answer, or the error
if[`jn in key`.Q;.pq.clear[];.pq.budget:1;h:.pq.read F"nul.parquet";            / a budget of one byte: a part at a time
 {T["null total: ",x;B[ask[`nt;x];ask[`h;x]]]}each nq;.pq.budget:0j];           / as the table in memory
if[not`jn in key`.Q;-1"not run  null totals: this L has no .Q.jn"];             / an older one
fin"test_pq"                                                                    / the line that run.sh reads
