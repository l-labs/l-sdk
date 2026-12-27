/ test_ch_stream.q: .ch.stream replaces a splayed table and nothing else. It once
/ deleted whatever directory it was given. Files beside and inside a target must
/ keep their bytes, and a target that is refused must keep every file it had.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, eq and .ch
sh:{system"(cd '",D,"' && ",x,")"}                                              / a shell command in the test's own directory; L stays where it is
/ every path under x with its kind, and a file's checksum: equal before and after
/ means that nothing was deleted, added, changed or moved
snap:{sh"find ",x," | LC_ALL=C sort | while read -r p; do ",                    / one line a path
 "if [ -L \"$p\" ]; then echo \"$p l\"; ",                                      / a link
 "elif [ -d \"$p\" ]; then echo \"$p d\"; ",                                    / a directory
 "else echo \"$p $(cksum < \"$p\")\"; fi; done"}                                / a file and what is in it
put:{F[x]0:enlist"keep me"}                                                     / a file that is not L's
st:{[s;d]@[{.ch.stream . x};(F s;F d);{x}]}                                     / rows written, or the error text
is:{[t;d]eq[t;@[{select from get x};F d,"/";()]]}                               / is table t what stands at d?
ls:{asc string key F x}                                                         / the names in a directory
t:([]a:til 9;s:9#`x`yy);u:([]b:3#1.5)                                           / two tables with no column in common
.ch.write[t;F"t.native"];.ch.write[u;F"u.native"];                              / the two sources
put"beside";                                                                    / a file that every case must leave alone

/ ── 1. created or replaced ────────────────────────────────────────────────────
T["a new table";is[t;"tab"]&9~st["t.native";"tab"]]                             / rows, and what they are
T["replaced by another";is[u;"tab"]&3~st["u.native";"tab"]]                     / its .d says it is a table
T["...with only the new files";(".d";enlist"b")~ls"tab"]                        / a and s are gone
T["a trailing slash is the same table";is[t;"tab"]&9~st["t.native";"tab/"]]     / L writes paths both ways
sh"mkdir empty";                                                                / made by somebody else
 T["an empty directory";is[t;"empty"]&9~st["t.native";"empty"]]                 / nothing in it can be lost
T["directories that are not there";is[t;"p/q/r"]&9~st["t.native";"p/q/r"]]      / they are made
/ tables L itself wrote, with the files it keeps beside a nested column
nw:{[d;x](F d,"/")~@[(F d,"/")set;x;{x}]}                                       / did L write it?
{[d;x]T["L writes ",d;nw[d;x]];                                                 / then the plugin must know all its files
 T["...and it is replaced";is[u;d]&3~st["u.native";d]];                         / whole
 T["...with none of its files left";(".d";enlist"b")~ls d]}'[                   / b# and b## too
 ("plain";"strings";"longs";"symlists";"nocols");(t;([]a:1 2;s:("ab";"cde"));   / lists of text have a second file
 ([]a:1 2;j:(1 2;3 4 5));([]a:1 2;s:(`a`b;`c`d`a));([]a:`long$()))];            / ...lists of symbols a third
{[c]w:flip(`$"c",'string til c)!c#enlist til 3;d:"w",string c;                  / L packs a .d of 64 names or more
 T["L writes ",string[c]," columns";nw[d;w]];                                   / every width is a table
 T["...and they are replaced";is[t;d]&9~st["t.native";d]];                      / L reads the names, so packing is no matter
 T["...with none of their files left";(".d";enlist"a";enlist"s")~ls d]}each     / as many as there were
 3 16 63 64 65 200 1000;                                                        / around the border
T["two at once in workers";9 9~{@[{.ch.stream . x};x;{x}]}peach                 / one new, one replaced
 (F"t.native"),/:F each("p1";"plain")]                                          / different targets
sh"mkdir db";nw["db/e";.Q.en[F"db"]([]a:1 2;s:`a`b)];                           / a table whose symbols are in a file beside it
T["an enumerated table";is[u;"db/e"]&3~st["u.native";"db/e"]]                   / replaced by plain columns
T["...and its sym file stays";`sym in key F"db"]                                / other tables may use it

/ ── 2. the plugin's own call: one file, one directory, the old names ──────────
rw:{@[.ch.raw.stream;x;{x}]};two:F each("t.native";"u.native")                  / its error text
T["a list of files is refused";                                                 / a pattern can match many
 has[rw(two;F"many");"one file and one directory"]]                             / never the first of them alone
T["a list of targets, too";                                                     / one source, two places
 has[rw(two 0;F each("many";"more"));"one file and one directory"]]             / no guess
T["...and nothing is written";not any`many`more in key F""]                     / not even an empty folder
T["one of each";is[t;"many"]&9~rw(two 0;F"many")]                               / a new table needs no names
b:snap"many";r:rw(two 1;F"many")                                                / it is there now, and no names are given
T["a table that is there, without its names: ",-3!r;has[r;"many"]&b~snap"many"] / only L can say that it is one
r:rw(two 1;F"many";`a`zz);                                                      / s is not among them
 T["...with wrong names: ",-3!r;has[r;"many"]&b~snap"many"]                     / a file they do not name is not L's
T["...with its names";is[u;"many"]&3~rw(two 1;F"many";`a`s)]                    / what .ch.stream passes

/ ── 3. refused by name, and untouched ─────────────────────────────────────────
no:{[nm;d]b:snap".";r:st["t.native";d];                                         / every file of the test, before and after
 T[nm,": refused by name: ",-3!r;has[r;d]];T[nm,": nothing changed";b~snap"."]} / two rows a case
sh"mkdir -p home/docs hdb/2024.01.01 hdb/2024.01.02 symonly";                   / directories that are no table
put each("home/important.txt";"home/docs/x.txt");                               / with files somebody wants
no["a directory of files";"home"];no["a directory of directories";"p"];         / the case that lost data
{F["hdb/",x,"/t/"]set .Q.en[F"hdb"]t}each("2024.01.01";"2024.01.02");           / a database with two days
no["a database";"hdb"];no["a day of it";"hdb/2024.01.01"];                      / tables one and two levels down
F["symonly/sym"]set`a`b;no["a database with only a sym file";"symonly"];        / one file, and it is L's
own:{st["u.native";x]}                                                          / a table to spoil
own"mix";put"mix/notes";no["a table with a file that is not its";"mix"];        / one name too many
own"dot";put"dot/.notes";no["a table with a hidden file";"dot"];                / key does not show it to everybody
own"sub";sh"mkdir 'sub/b#'";put"sub/b#/x";                                      / a directory with the name of a file L writes
no["a table with a directory";"sub"];                                           / there may be anything in it
own"lnk";sh"rm lnk/b; ln -s ../beside lnk/b";                                   / b is a link now
 no["a column that is a link";"lnk"];                                           / its data is somebody else's
own"dlk";sh"mv dlk/.d real.d; ln -s ../real.d dlk/.d";                          / the names are elsewhere
 no["a .d that is a link";"dlk"];                                               / so are its names
own"nod";sh"rm nod/.d";no["columns without a .d";"nod"];                        / nothing says that they are a table
own"bad";put"bad/.d";no["a .d that is no list";"bad"];                          / text
own"cut";sh"head -c 9 cut/.d > cut.d; mv cut.d cut/.d";                         / half a header
no["a .d that is cut short";"cut"];                                             / L cannot read it
sh"ln -s home tohome; ln -s tab totab; ln -s nowhere dangling";                 / links as targets
no["a link to a directory";"tohome"];no["a link to a table";"totab"];           / whose directory is it?
no["a link to nothing";"dangling"];no["a file";"beside"];                       / neither is a directory
no["a path that ends in a dot";"home/."];no["in two dots";"home/docs/.."];      / another name of something
no["a table's dot";"tab/."];                                                    / it cannot be renamed
T["the files that are not L's";all{(enlist"keep me")~@[read0;F x;()]}each       / read again at the end
 ("beside";"home/important.txt";"home/docs/x.txt")]                             / byte for byte

/ ── 4. a column's name never leaves the directory ─────────────────────────────
nc:{[n]sh"mkdir n";                                                             / a table with a and a column named n
 r:@[.ch.write[;F"n.native"];flip(`a,`$n)!2#enlist til 3;{x}];                  / a file may hold any name
 b:snap".";r:st["n.native";"n/t"];sh"mv n n",string NN+:1;                      / each case's directory is kept, numbered
 T["column ",(-3!n),": refused by name: ",-3!r;has[r;"column"]];                / a column is a file in a splay
 T["column ",(-3!n),": nothing written";(count b)=count snap"."]}               / nowhere
NN:0;nc each("../x";"../../beside";"a/b";"/x";"..";enlist".";".d");             / up, down, the root, and L's own name

/ ── 5. a writer that fails or is killed leaves the old table ──────────────────
big:([]a:til 3000000;b:3000000?1f);.ch.write[big;F"big.native"];                / long enough to be caught in the middle
st["t.native";"keep"];                                                          / the table to keep
E:.z.X 0;if[(any"/"=E)&not"/"=E 0;E:(first system"pwd"),"/",E]                  / this L, for the child
/ child.q streams big over keep; kill.sh runs it and kills it, with a signal it
/ cannot catch, as soon as a directory of its own is beside keep
F["child.q"]0:("system\"l ",dir,"../ch.q\"";                                    / the plugin, from its folder
 "r:@[{.ch.stream . x};(`$\":",D,"big.native\";`$\":",D,"keep\");{x}]";         / the same call
 "-1 $[10h=type r;\"ERR \",r;\"DONE\"];exit 0");                                / what it came to
F["kill.sh"]0:("'",E,"' child.q -s 1 < /dev/null > child.out 2>&1 & p=$!";      / in the background
 "n=0; while [ $n -lt 1000000 ]; do set -- keep.*; [ -d \"$1\" ] && break";     / keep.<pid>...: where it writes
 "kill -0 $p 2>/dev/null || break; n=$((n+1)); done";                           / or it has ended already
 "kill -9 $p; wait $p 2>/dev/null; echo rc $?");                                / 137: killed
scr:{count sh"find . -name 'keep.*' -type d"}                                   / how many such directories there are
b:snap"keep";r:last sh"sh kill.sh 2>/dev/null"                                  / before; the kill
T["killed while it wrote";                                                      / by signal 9
 (r~"rc 137")&(1=scr[])&0=count sh"grep DONE child.out || true"]                / not before, not after
T["...the old table stays";(b~snap"keep")&is[t;"keep"]]                         / no file of it was touched
/ a cap on the size of a file stands in for a full disk
r:sh"sh -c \"trap '' XFSZ; ulimit -f 8192; ",                                   / 4 or 8 MB a file, and each needs 24; a packed L needs 2.5 to start
  "exec '",E,"' child.q -s 1\" < /dev/null 2>&1"                                / the same child
T["a full disk is an error: ",-3!last r;any r like"ERR ch_stream*"]             / not a short table
T["...and the old table stays";(b~snap"keep")&is[t;"keep"]]                     / nothing half new
T["...and it takes its own directory away";1=scr[]]                             / the killed one's is still there
n:st["big.native";"keep"];T["then the replace works";(3000000~n)&               / a leftover is no obstacle
 eq[nt big;nt select from get F"keep/"]]                                        / every row
T["...and leaves the killed writer's directory";1=scr[]]                        / it may hold the only copy of something

/ ── 6. a file is replaced by a file only; no symbol is made ───────────────────
.ch.write[t;F"u.native"];                                                       / over another file
 T["a file replaces a file";eq[t;.Q.pqm .ch.read F"u.native"]]                  / .ch.write
b:snap".";r:@[.ch.write[t];F"home";{x}]                                         / a directory as the target of a file
T["but no directory: ",-3!r;(10h=type r)&b~snap"."]                             / nothing in it was lost
.ch.write[([]s:`$"zq",/:string til 20000;j:til 20000);F"many.native"];          / its symbols are in this process now...
F["sy.q"]0:("system\"l ",dir,"../ch.q\";a:.Q.w[]`syms";                         / ...so another one streams it and counts
 ".ch.stream[`$\":",D,"many.native\";`$\":",D,"sy\"]";                          / strings go from file to file
 "-1 string .Q.w[][`syms]-a;-1 string count get`$\":",D,"sy\";exit 0");         / new symbols, rows
r:"J"$-2#sh"'",E,"' sy.q < /dev/null"                                           / two numbers
T["20000 distinct strings make few symbols: ",-3!r;(100>r 0)&20000=r 1]         / a symbol is never freed
fin"CHSTREAM"                                                                   / no table was lost
