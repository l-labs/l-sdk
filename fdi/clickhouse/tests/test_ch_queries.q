/ test_ch_queries.q: the queries people run on a log of page views, on Native files:
/ text columns read as strings, filters by like, groups by what a function makes of
/ a text, the largest groups, joins to small tables. Answers are compared with the
/ table in memory, as bytes; a budget of 1 MB makes each run in parts as well.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, bud, fresh and .ch
refu:0                                                                          / how often the small budget refused
/ q: [name; a function of the table; the lazy table; its twin]
q:{[nm;f;l;m]w:f m;g:@[f;l;{x}];T[nm,di[g;w];eq[g;w]];fresh[];                  / as in memory
 g:bud[1000000j;{@[x 0;x 1;{x}]};(f;l)];r:g~"ch-toolarge";refu+:r;              / in parts, cold
 T[nm,", in parts",$[r;"";di[g;w]];r|eq[g;w]]}                                  / right, or refused
di:{$[eq[x;y];"";": ",(100 sublist -3!x)," for ",100 sublist -3!y]}             / both, when they differ
/ uh: the host of a URL, as a symbol: a function the plugin does not know
uh:{[s]if[8>count s;:`$s];p:$["http://"~7#s;7;"https://"~8#s;8;0];if[p=0;:`$s]; / no scheme: the text itself
 r:p _ s;r:$["www."~4#r;4_r;r];i:r?"/";`$$[i in 0,count r;s;i#r]}               / up to the first slash; without one the text

/ ── the table: 1,000 pages and some searches, five campaigns, small tables ────
n:120000;ur:("https://example.com/p/",/:string til 1000),                       / rows; the addresses
 ("http://www.google.com/search?q=",/:string til 40),                           / a www that uh drops
 ("https://sub.google.com/maps/",/:string til 20),                              / a second host of one name
 ("https://news.ycombinator.com/item?id=",/:string til 200),enlist""            / and none
u:ur n?count ur;t:([]cid:"i"$1+n?100;uid:n?5000;sp:n?`alpha`beta``gamma`;       / who, and by which campaign
 v:n?1000;url:u;ref:u)                                                          / as the answer has to be: texts
.ch.write[update url:`$url,ref:`$ref from t;                                    / symbols go in
 (F"hits.native.lz4";`codec`rg!(`lz4;4096))];                                   / in 30 blocks
fresh[];h:.ch.read(F"hits.native.lz4";(1#`strings)!enlist`url`ref)              / two columns as strings
T["meta says C for them";"ijsjCC"~(0!meta h)`t];T["...and no column was read";  / a type is in the header
 0=.ch.st`cols_dec]                                                             / by the plugin's own count

/ ── texts ─────────────────────────────────────────────────────────────────────
q["like";{select count i from x where url like"*google*"};h;t]                  / a pattern on the packed text
q["like, the first url and the rows a campaign";                                / which starts with a filter on symbols
 {`c xdesc select m:first asc url,c:count i by sp from x                        / by the number of rows
  where sp<>`,url like"*google*"};h;t]                                          / two filters
q["like, not like, and different users";                                        / a second pattern that takes rows away
 {`c xdesc select c:count i,u:count distinct uid by sp from x where sp<>`,      / distinct has no part a batch
  url like"*google*",not url like"*.google.*"};h;t]                             / the sub host
q["the mean length by user group";{select l:avg count each url,c:count i        / lengths without the texts
 by cid from x where 0<count each url};h;t]                                     / whole numbers, so the mean is exact
q["a cast to symbol after the filter";{`c xdesc select c:count i                / only the rows that are left are cast
 by url:`$url from x where cid=7i,0<count each url};h;t]                        / about 1,200
q["a function on each text";{`c xdesc select c:count i,m:first asc ref          / any function will do
 by k:uh each ref from x where 0<count each ref};h;t]                           / a group a host
q["whole rows by a pattern";{`uid`v xasc select from x                          / every column of a few rows
 where url like"*maps*"};h;t]                                                   / one in 60
q["a filter on the groups";{5#`l xdesc select from(select                       / a query of a query
  l:avg count each ref,c:count i,m:first asc ref by k:uh each ref from x        / three aggregates
  where 0<count each ref)where c>100};h;t]                                      / hosts with enough rows

/ ── the largest, some after them, in order ────────────────────────────────────
q["five largest groups";{5#`c xdesc select c:count i by cid from x};h;t]        / ties stay in the order of the key
q["the five after three";{5#3_`c xdesc select c:count i by cid from x};h;t]     / a second page
q["ten smallest numbers";{10#`v xasc select v,sp from x where sp<>`};h;t]       / ties stay in the order of the rows
q["ten first symbols";{10#`sp xasc select sp from x where sp<>`};h;t]           / sorted by text, not by code
q["a mean and different users";{select a:(sum uid)%count i,                     / one row
 u:count distinct uid from x};h;t]                                              / about 5,000

/ ── joins: a lazy table on the left is L's to read, or to refuse as 'splay ────
dim:([cid:"i"$1+til 50]tier:"h"$1+(til 50)mod 5;wt:10+til 50)                   / half of the users have a row
j:{[nm;f;l;m]g:@[f;l;{x}];T[nm," on a join: ",di[g;f m];(g~"splay")|eq[g;f m]]} / never fewer rows
j["groups";{`c xdesc select c:count i,w:sum wt,s:sum v by tier from x ij dim};  / sums of both sides
 h;t]                                                                           / the 30 blocks
j["the largest groups";{3#`c xdesc select c:count i,s:sum v by tier             / and a limit
 from x ij dim};h;t]                                                            / three of five

/ ── many symbols, long texts, other alphabets ─────────────────────────────────
n:25000;lh:(180#"a"),".example.org"                                             / a host of 192 letters
rs:("https://www.",/:lh,/:"/p/",/:string til 30),(enlist lh),                   / with a path, bare
 (enlist"http://notrail.example.org"),                                          / no slash at the end
 ("https://рф-тест.example.org/путь/",/:string til 25),enlist""                 / letters of two bytes
sps:(`$"kw_",/:string til 5200),`                                               / more symbols than 4,096
e:([]uid:n?4000;sp:sps n?count sps;ref:rs n?count rs)                           / texts again
.ch.write[update ref:`$ref from e;(F"edge.native.lz4";`codec`rg!(`lz4;4096))];  / in 7 blocks
g:.ch.read(F"edge.native.lz4";(1#`strings)!enlist 1#`ref)                       / ref as strings
q["5,200 symbols";{select sp from x};g;e]                                       / a dictionary a block, joined to one
q["...in groups";{`sp xasc select c:count i by sp from x where sp<>`};g;e]      / sorted by text
q["long, bare and Cyrillic hosts";{5#`l xdesc select from(select                / a text's length is in bytes
  l:avg count each ref,c:count i,m:first asc ref by k:uh each ref from x        / the host by a function
  where 0<count each ref)where c>10};g;e]                                       / every host but the empty one

/ ── what the cache holds ──────────────────────────────────────────────────────
fresh[];r:select sum v by cid from h                                            / reads two columns
T["a column of few values is held packed";                                      / -17! says whether a list is
 first -17!.ch.C .ch.ck[.ch.src h;`cid]]                                        / 100 of them
T["...and counted";0<.ch.stat[]`cbytes];.ch.clear[]                             / bytes in memory
T["none after .ch.clear[]";0=.ch.stat[]`cbytes]                                 / the count follows
n:320000;ps:`$"p_",/:string 100000+til 70000                                    / more symbols than a 2-byte code can name
w:([]id:"i"$til n;sp:@[n#`;4*til 80000;:;80000#ps];v:1+(til n)mod 100)          / on every fourth row
.ch.write[w;(F"many.native";`codec`rg!(`none;32000))];                          / from memory
 hw:.ch.read F"many.native"                                                     / not packed, 10 blocks
q["70,000 symbols in order";{10#`sp xasc select sp from x where sp<>`};hw;w]    / the first ten
r:exec sp from hw;T["...are held as plain symbols";                             / codes would gain nothing
 11h=type .ch.C .ch.ck[.ch.src hw;`sp]]                                         / in the cache
dim:([sp:500#ps]topic:"h"$1+(til 500)mod 7;bid:10+til 500)                      / a table for 500 of them
j["70,000 symbols";{`rev xdesc select c:count i,rev:sum bid by topic            / keys that are symbols
 from x ij dim where sp<>`};hw;w]                                               / plain on both sides
-1"  refused under the small budget: ",string refu;                             / a line for the log
/ ── a part's total that is null counts, as in memory ───────────────────────
/ Blocks of 2 rows: the first one's sum of f is NaN (0w and -0w). An L without
/ .Q.jn joins the parts in another way, so there this is not asked, and said.
nt:([]g:0 0 0 0 1 1 1 1;f:0w -0w 5 5 1 2 3 4f;w:8#1f)                           / four parts
.ch.write[nt;(F"nul.native";(enlist`rg)!enlist 2)];                             / as a file
nq:("select sum f from t";"select avg f by g from t";"select prd f from t";     / totals, whole and by group
 "select w wsum f,s:sum f by g from t")                                         / also of two columns
ask:{[t;q]@[value;ssr[q;"from t";"from ",string t];{x}]}                        / the answer, or the error
if[`jn in key`.Q;fresh[];.ch.budget:1;h:.ch.read F"nul.native";                 / a budget of one byte: a part at a time
 {T["null total: ",x;(-8!ask[`nt;x])~-8!ask[`h;x]]}each nq;.ch.budget:0j];      / as the table in memory
if[not`jn in key`.Q;-1"not run  null totals: this L has no .Q.jn"];             / an older one
fin"CHQUERIES"                                                                  / the long examples agree
