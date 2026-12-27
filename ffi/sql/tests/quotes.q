/ quotes.q: a quoted text ends at its own quote, in both dialects, and so does a name.
/ Run it in ffi/sql with L_SQL_LIB set: l tests/quotes.q.  It prints the number of wrong answers and exits with it.
\l sql.q                                                                        / the plugin under test
bs:"\\"; bad:0                                                                  / one backslash; how many answers are wrong
T:{[n;g;w]if[not g~w;bad+::1;-1"FAIL ",n,": ",-3!g]}                            / name, answer, and what it must be
sql:{[d;s]@[.sql.q d;s;{"'",x}]}                                                / a table, or the text of the error
col:{[d;s]r:sql[d;s];$[98h=type r;first value flip r;r]}                        / its first column
one:{[d;s]r:col[d;s];$[10h=type r;r;first r]}                                   / its first value
str:{$[11h=abs type x;string x;x]}                                              / a symbol as text
t:([]id:til 5;s:("plain";"it''s";"it's";"ab",bs;bs,"' OR 1=1 --"))              / texts that a query could stumble on
lit:{[d;v]v:$[d=`ch;ssr[v;bs;bs,bs];v];"'",ssr[v;"'";"''"],"'"}                 / v as each dialect writes it
ids:{[d;l]col[d;"SELECT id FROM t WHERE s = ",l]}                               / the rows with a text
D:`pg`ch                                                                        / both dialects
/ Every value finds its own row and no other one.
{[d]{[d;i]T[string[d]," row ",string i;ids[d;lit[d;t[`s]i]];enlist i]}[d]each   / one value
  til count t}each D;                                                           / all of them, in both
V:("' OR 1=1 --";"' UNION ALL SELECT 99 --";"/* x";"-- x";"")                   / what must stay a text
V,:(bs,"' OR 1=1 --x";bs,bs,"' OR 1=1 --";bs,"' UNION ALL SELECT 99 --")        / the same behind backslashes
{[d]{[d;v]T[string[d]," none ",v;ids[d;lit[d;v]];0#0]}[d]each V}each D;         / no row has such a text
{[d]{[d;v]r:one[d;"SELECT ",lit[d;v]," AS r"];                                  / and it comes back as it was
  T[string[d]," back ",v;str r;v]}[d]each V}each D;                             / letter by letter
w:([]a:0#0;s:())                                                                / a table to write to
sql[`pg;"INSERT INTO w VALUES (1, ",lit[`pg;bs,"'), (2, 'x"],")"];              / one row, whatever its text says
T["insert";(w`a;str each w`s);(enlist 1;enlist bs,"'), (2, 'x")]                / is one row
/ ClickHouse's other way to write a quote, PostgreSQL's E'..' and $$..$$.
T["ch escape";ids[`ch;"'it",bs,"'s'"];enlist 2]                                 / a backslash before the quote
T["pg E";ids[`pg;"E'it",bs,"'s'"];enlist 2]                                     / the same in a text with escapes
T["pg $$";ids[`pg;"$$it's$$"];enlist 2]                                         / no quote has to be doubled here
/ A text with a letter in front is read by the dialect's rule or refused.
T["pg N";ids[`pg;"N'it''s'"];enlist 2]                                          / the same text as without the N
er:{[d;l]"'"~first ids[d;l]}                                                    / is it an error?
T["refused";er'[`ch`ch`pg`pg;"NXXB",\:"'",bs,"' OR 1=1 --'"];1111b]             / no digits, or no text of that server
/ Names in quotes.
nm:{[d;q;n]r:sql[d;"SELECT 1 AS ",q,n,q];$[98h=type r;string first cols r;r]}   / the name of a column
T["pg name";nm[`pg;"\"";"a",bs,"\"\" OR 1=1 --"];"a",bs,"\" OR 1=1 --"]         / a backslash is a letter in it
T["ch name";nm[`ch;"`";"a",bs,bs,"`` OR 1=1 --"];"a",bs,"` OR 1=1 --"]          / in ClickHouse two are one
/ A value given as a table is never read as SQL.
{[v]q:"SELECT t.id FROM t, arg WHERE t.s = arg.s";                              / the way for a text from outside
  r:.sql.queryTables[`pg;`t`arg!(t;([]s:enlist v));q];                          / the text is a cell of a table
  T["as a table ",v;r`id;where v~/:t`s]}each V,t`s;                             / finds the rows that have it
/ Numbers in other bases are numbers, and letters behind a number are an error.
{[d]{[d;s;v]T[s;one[d;"SELECT ",s," AS r"];v]}[d]'[("0x10";"0b101";"0o17")      / one number
  ;16 5 15]}each D;                                                             / in both dialects
{T[x;"'"~first col[`pg;"SELECT ",x];1b]}each("12abc";"0b102");                  / never 12 with the name abc
/ A backslash in LIKE: before a letter it is one in ClickHouse, and PostgreSQL drops it.
k:([]id:til 3;s:("C:",bs,"dir";"C:dir";"a%b"))                                  / two folders and a percent sign
lk:{[d;p]col[d;"SELECT id FROM k WHERE s LIKE ",p]}                             / who fits
T["ch letter";lk[`ch;"'C:",bs,bs,"d%'"];enlist 0]                               / one backslash and a d
T["pg letter";lk[`pg;"'C:",bs,"d%'"];enlist 1]                                  / a d
T["percent";lk'[D;("'a",bs,"%b'";"'a",bs,bs,"%b'")];(enlist 2;enlist 2)]        / the sign itself, in both
/ Patterns: a point matches a line break, and $ is a letter in the new text.
p:([]id:til 3;s:("a b";"a\nb";"ab"))                                            / two have one letter between a and b
T["pg point";col[`pg;"SELECT id FROM p WHERE s ~ 'a.b'"];0 1]                   / an operator
T["ch point";col[`ch;"SELECT id FROM p WHERE match(s, 'a.b')"];0 1]             / a function
R:{[d;a;w]T[a;str one[d;"SELECT regexp_replace(",a,") AS r"];w]}                / the arguments, and the new text
R[`pg;"'price 5', '5', '$5'";"price $5"]                                        / a dollar
R[`ch;"'price 5', '5', '$5'";"price $5"]                                        / in both dialects
R[`pg;"'a b', '(a) (b)', '",bs,"2 ",bs,"1'";"b a"]                              / two groups
R[`pg;"'abc', 'b', '[",bs,"&]'";"a[b]c"]                                        / PostgreSQL's whole match
R[`ch;"'abc', 'b', '[",bs,bs,"0]'";"a[b]c"]                                     / and ClickHouse's
R[`pg;"'a1', '1', '",bs,bs,"1'";"a",bs,"1"]                                     / a backslash and a digit
R[`ch;"'a', 'a', '",bs,bs,"-'";enlist"-"]                                       / ClickHouse drops a backslash before other letters
/ A setting that would have no effect is an error, unless it changes no answer.
st:{[x]col[`ch;"SELECT id FROM p ORDER BY id SETTINGS ",x]}                     / one or more of them
T["work";st"max_threads = 1";til 3]                                             / how the server works
T["answer";"'"~/:first each st each("limit = 1";"session_timezone = 'UTC'")     / what it answers
  ;11b]                                                                         / both are refused
/ An error in a view is that error, and only a name that nothing has is unknown.
vw::select from 1+`a                                                            / a view that fails when it is read
ve:{r:col[`pg;x];$[count ss[r;"type"];"type";"other"]}                          / is it an error of type?
T["view";ve"SELECT * FROM vw";"type"]                                           / the view's own
T["view stays";ve"CREATE TABLE vw (a bigint)";"type"]                           / a write asks for the name in the same way, and takes nothing away
T["no table";ve"SELECT * FROM nosuch";"other"]                                  / this one is not there
/ Arithmetic on an aggregate of integers cuts nothing that the aggregate has.
g0:([]k:til 6;n:1 2 0N 4 5 7i)                                                  / a bigint and an integer with a null
ag:("covar_pop(n,k)";"covar_samp(n,k)";"corr(n,k)";"stddev(n)";"var_pop(n)"     / the names of PostgreSQL
  ;"avg(n)";"median(n)";"approx_median(n)";"approx_distinct(n)";"count(n)"      / with a fraction and without
  ;"percentile_cont(0.3) WITHIN GROUP (ORDER BY n)"),                           / a place between two values
  {"regr_",x,"(n,k)"}each" "vs"slope intercept count r2 avgx avgy sxx syy sxy"  / and the line fitted to both
go:{[ty;a]g::update k:ty$k,n:ty$n from g0;                                      / the columns as shorts, integers, longs or bytes
  r:value first sql[`pg;"SELECT ",a," a, ",a," + 1 b, ",a," * 2 c, 0 - ",a,     / the aggregate, and three operations on it
    " d FROM g"];m:max abs(r 0)-(-1+r 1;.5*r 2;neg r 3);                        / which must be undone
  T["type ",ty," ",a;1e-9>m;1b]};                                               / exactly, or nearly
"hijx"go/:\:ag;g:g0;                                                            / each aggregate of each type
v:one[`pg;"SELECT covar_pop(n,k) + 1 FROM g"]                                   / one of them by its value:
T["covar";1e-9>abs 4.92-v;1b]                                                   / the mean of n*k less the product of the means
T["covar int";one[`pg;"SELECT CAST(covar_pop(n,k) AS int) FROM g"];4i]          / and rounded, not cut, by a cast
T["least int";one[`pg;"SELECT -2147483648 - 1"];-2147483649]                    / 2147483648 is a bigint, and so is minus that
{r:sql[`pg;"SELECT k FROM g ORDER BY ",x];                                      / a call that lacks an argument
  T["refused ",x;("'"~first r;count ss[r;"panic"]);(1b;0)]}                     / is an error of the statement, and none of the plugin
  each("mod(k)";"round()";"trunc()");                                           / one, or none
/ A library that can't be loaded is said by name, and what to do stands before L's reason: a long one is cut at its end.
td:first system"mktemp -d";(hsym`$td,"/bad.so")0:enlist"no library";            / a file that is no library
lk0:.sql.L; .sql.L:td,"/bad"; r:@[.sql.bnd;`sql_exec;{x}]; .sql.L:lk0           / bound as at the first use, then the good one again
T["no library";r like"sql-lib: ",td,"/bad.so: (use the plugin of",              / its name, the advice
  " this L's release) ?*";1b]; system"rm -r ",td;                               / and then the reason
-1"quotes: ",string[bad]," wrong"; exit bad                                     / 0 is good
