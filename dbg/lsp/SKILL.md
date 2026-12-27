---
name: l-q
description: Write and run scripts in q, the language of L (the in-memory column database). Use it to write or repair a .q file, to compute on vectors and tables, to query with select, exec, update and by, to join tables by key or by time, to read and write CSV, binary files and partitioned databases, to handle errors, dates and nulls, to find out why a script fails, or to debug one. Load it for "q", ".q", "select ... by ... from", "aj", "xbar", "0:", ".Q.dpft", "'type", "'rank", "'length". For a program in C (l-c), Rust (l-rust) or Python (l-python, l-lpy) that talks to L, for SQL (l-sql) and for Parquet (l-parquet) or ClickHouse files (l-clickhouse) take their skills as well.
---

# q: scripts for L

A script is a text file with one statement after another; L runs them from the top. q works
on whole vectors and tables: most loops of other languages are one expression here.

## Set up

Take the L executable for your machine from a [release](https://github.com/l-labs/l-sdk/releases)
and save it as `l`. Then a script runs like this:
```sh setup
chmod u+x ./l                                                                   # L is this one file
printf 'show 2+3\nshow til 4\n' > first.q                                       # Two statements
./l first.q -q < /dev/null                                                      # The script first, then the flags; -q: no banner
```
L stops after the script because its input is empty. `show X` prints a value. An error prints
its name and what L was doing, ends L with status 1, and nothing after it runs.

Check a file without running it, if you have the [language server](README.md) of LSDk:
`QINIT=/dev/null ./l dbg/lsp/lsp.q -q FILE.q < /dev/null` prints `FILE:LINE:COLUMN: fault`.

**Form of a script.** A statement begins in column 1; its further lines are indented, also the
closing `}`. A comment is a `/` at the start of a line or after a blank. `;` separates, and a
`;` at the end keeps an expression from printing.

## Tasks

**1. Evaluation, vectors and nulls.** q has no precedence: each expression is read from the
right, so `2*3+4` is 14. Put the simpler part on the left, or use brackets.
```q example
show 2*3+4                                                                      / The right side first: 2*7
show (2*3)+4                                                                    / Brackets say otherwise
v:3 1 2 0N 5                                                                    / Numbers with blanks between them are a vector; 0N is a null
show v*10                                                                       / Each one; a null stays a null
show(sum v;avg v;count v;sum null v)                                            / Sums leave nulls out, count doesn't
show v where v>1                                                                / Take what a condition says
show 0^v                                                                        / Fill the nulls
show asc v                                                                      / Nulls sort first
show(v 0;v 4 0;v 9)                                                             / By place, from 0; past the end is a null
show 7 div 2;show 7 mod 2;show 7%2                                              / % divides and gives a float; / begins a comment
show 1=1 2 1                                                                    / = compares each
show(1 2~1 2;1 2~1 3)                                                           / ~ compares the whole, and gives one answer
```
```text
14
10
30 10 20 0N 50
11
2.75
5
1
3 2 5
3 1 2 0 5
`s#0N 1 2 3 5
3
5 3
0N
3
1
3.5
101b
10b
```

**2. Types.** The type of a value is a number: negative for a single one, positive for a
vector, 0 for a mixed list, 98 for a table, 99 for a dictionary or a keyed table.
```q example
show type each(1;1i;1.5;`a;"a";2026.01.05;09:30:00.000;2026.01.05D09:30;1b)     / Single ones
show type each(1 2;1 2f;`a`b;"ab";(1;`a);([]a:1 2);`a`b!1 2)                    / Lists, a table, a dictionary
show"j"$2.7                                                                     / A cast by the type's letter; it rounds
show"J"$("12";"x";"")                                                           / A capital reads text; what isn't a number is a null
show"D"$"2026-01-05"                                                            / A date from text
show`$"IBM"                                                                     / Text to a symbol: a name, quick to compare
show string`IBM`AMD                                                             / And back: a list of texts
show 1 2 3=1 2 3f                                                               / Types may differ here
show 1 2 3~1 2 3f                                                               / But not here
show(first 0#1 2;first 0#`a`b)                                                  / An empty vector keeps its type, and so its null
```
```text
-7 -6 -9 -11 -10 -14 -19 -12 -1h
7 9 11 10 0 98 99h
3
12 0N 0N
2026.01.05
`IBM
"IBM"
"AMD"
111b
0b
0N
`
```

**3. Functions.** Parameters are in `[]`; without them they are `x`, `y`, `z`. The last
expression is the answer. A function sees its own names and the global ones, never those of
the function around it: pass them on.
```q example
area:{[w;h]w*h}                                                                 / Two parameters
show area[3;4]                                                                  / Brackets and ; for more than one
show area[2]each 1 2 3                                                          / A part of the arguments gives a new function
show{x*x}each 1 2 3                                                             / One call for each; here x*x alone would do
show{x+y}/[0;1 2 3 4]                                                           / From the left, with a start
show(+\)1 2 3 4                                                                 / Each step's result
sign:{$[x>0;`up;x<0;`down;`flat]}                                               / Condition;answer pairs, and the rest
show sign each 5 -2 0                                                           / $ takes one condition, so each
above:{[lim;v]{[lim;x]x>lim}[lim]each v}                                        / lim goes into the inner function by hand
show above[2;1 2 3]                                                             / As v>2 does it
total:0;add:{total+:x;total}                                                    / +: on a name that isn't local changes the global
add each 1 2 3;show total                                                       / Prefer an answer to this
f:{[n]r:();i:0;while[i<n;r,:i*i;i+:1];r}                                        / Loops exist, and are seldom needed
show f 4                                                                        / til[4]*til 4 does the same
```
```text
12
2 4 6
1 4 9
10
1 3 6 10
`up`down`flat
001b
6
0 1 4 9
```

**4. Tables.** `([]name:list;..)` makes one. `by` groups, and its columns become the key;
`0!` turns them into plain columns.
```q example
t:([]sym:`IBM`AMD`IBM`AMD;px:140 20 150 0n;qty:10 50 30 5)                      / Four rows
show select from t where sym=`IBM,qty>10                                        / Conditions one after the other: each sees what is left
show select vwap:qty wavg px,n:count i by sym from t                            / i is the row's number
show exec sum qty by sym from t                                                 / exec gives a dictionary or a vector
show update val:px*qty from t                                                   / A new table; t stays
update qty:0 from`t where null px;show t                                        / With the name, t itself changes
delete from`t where null px;show count t                                        / Rows out
`t insert(`IBM;160f;7);show last t                                              / One row in, in the order of the columns
show`qty xdesc t                                                                / Sorted
show select[2]sym,px from t                                                     / The first two rows
c:`px;show t c;show cols t                                                      / A column by a name that you compute; the names
```
```text
sym px  qty
-----------
IBM 150 30
sym| vwap  n
---| -------
AMD| 20    2
IBM| 147.5 2
AMD| 55
IBM| 40
sym px  qty val
----------------
IBM 140 10  1400
AMD 20  50  1000
IBM 150 30  4500
AMD     5
sym px  qty
-----------
IBM 140 10
AMD 20  50
IBM 150 30
AMD     0
3
sym| `IBM
px | 160f
qty| 7
sym px  qty
-----------
AMD 20  50
IBM 150 30
IBM 140 10
IBM 160 7
sym px
-------
IBM 140
AMD 20
140 20 150 160f
`sym`px`qty
```

**5. Joins.** `lj` looks rows up in a keyed table. `aj` takes the last row at or before a
time: the right table has to be sorted by the time in each symbol.
```q example
t:([]sym:`a`b`a;time:09:30:01 09:30:02 09:30:05;qty:100 200 300)                / Trades
name:([sym:`a`b]name:`Alpha`Beta)                                               / A table with a key
show t lj name                                                                  / All rows of t; a null where none fits
q1:([]sym:`a`a`b;time:09:30:00 09:30:04 09:30:03;bid:10 11 20f)                 / Quotes
show aj[`sym`time;t;`sym`time xasc q1]                                          / The time comes last in the list of columns
show t ij([sym:1#`b]lot:1#5)                                                    / Only the rows that have a partner
show(select sym,qty from t),([]sym:1#`c;qty:1#1)                                / Rows of the same columns together
```
```text
sym time     qty name
----------------------
a   09:30:01 100 Alpha
b   09:30:02 200 Beta
a   09:30:05 300 Alpha
sym time     qty bid
--------------------
a   09:30:01 100 10
b   09:30:02 200
a   09:30:05 300 11
sym time     qty lot
--------------------
b   09:30:02 200 5
sym qty
-------
a   100
b   200
a   300
c   1
```

**6. Dates and times.** They are numbers with a form, so they add, subtract and compare.
```q example
p:2026.01.05D09:30:00.250                                                       / A timestamp, in UTC, to the nanosecond
show(`date$p;`time$p;`month$p;`hh$p)                                            / Its parts
show p+0D00:05                                                                  / Five minutes later
show 2026.03.01-2026.02.01                                                      / Days
show 2026.01.31+til 3                                                           / The next days
show 5 xbar`minute$09:31 09:34 09:36                                            / Down to steps of five
t:([]time:2026.01.05D09:30+0D00:01*0 3 6;px:1 2 3f)                             / Three rows
show select last px by 0D00:05 xbar time from t                                 / Bars of five minutes
show(2026.01.05 mod 7)=0 1                                                      / 0 is Saturday, 1 is Sunday
```
```text
2026.01.05
09:30:00.250
2026.01m
9i
2026.01.05D09:35:00.250000000
28i
2026.01.31 2026.02.01 2026.02.02
09:30 09:30 09:35
time                         | px
-----------------------------| --
2026.01.05D09:30:00.000000000| 2
2026.01.05D09:35:00.000000000| 3
00b
```

**7. Text.** A text is a vector of characters, so a list of texts is a list of vectors.
```q example
s:"IBM,140.5,10"                                                                / One line
show","vs s                                                                     / Cut
show"-"sv("ab";"cd")                                                            / Join a list of texts
show"SFJ"$","vs s                                                               / A type for each field: symbol, float, long
show ssr["a-b-c";"-";"+"]                                                       / Replace
show("IBM";"INTC";"AMD")like"I*"                                                / A pattern: * ? []
show upper"abc";show trim"  a "                                                 / And more: lower, ltrim, rtrim
show"abc"~"abc"                                                                 / Compare texts with ~; = compares letters and wants equal lengths
show(type"a";type enlist"a")                                                    / One letter in quotes is a character, not a text
-1"px=",string 140.5;                                                           / Print a line without quotes; -2 prints to standard error
```
```text
"IBM"
"140.5"
"10"
"ab-cd"
`IBM
140.5
10
"a+b+c"
110b
"ABC"
,"a"
1b
-10 10h
px=140.5
```

**8. Files.** `0:` reads and writes text, `set` and `get` keep any value. The name of a file
is a symbol with a colon: `` `:trades.csv ``, or `hsym` of a symbol.
```q example
t:([]sym:`IBM`AMD;date:2026.01.05 2026.01.06;px:140.5 0n;qty:10 50)             / A table with a null
`:t.csv 0:csv 0:t                                                               / Table to lines, lines to the file
show read0`:t.csv                                                               / The lines
show t~("SDFJ";enlist csv)0:`:t.csv                                             / Types of the columns; enlist: the first line has names
show(" SF ";enlist csv)0:("a,sym,px,b";"1,x,2.5,3")                             / A blank leaves a column out; lines work too
`:t.bin set t;show get`:t.bin                                                   / Any value, with its types
f:hsym`$"out/",string[2026.01.05],".txt"                                        / A path from parts; set and 0: make the folder
f 0:("one";"two");show count read0 f                                            / A list of texts
show @[read0;`:nothere.txt;{"no file: ",x}]                                     / What L says if it isn't there
```
```text
`:t.csv
"sym,date,px,qty"
"IBM,2026-01-05,140.5,10"
"AMD,2026-01-06,,50"
1b
sym px
-------
x   2.5
sym date       px    qty
------------------------
IBM 2026.01.05 140.5 10
AMD 2026.01.06       50
2
"no file: nothere.txt: No such file or directory"
```

**9. A database on disk**, a folder for each date. `.Q.dpft` sorts by the column that you
name and marks it; loading maps the files, so a query reads only the columns it needs.
```q example
day:{[d]trade::([]sym:`IBM`AMD`IBM;px:1 2 3f;qty:10 20 30);                     / .Q.dpft wants a global
 .Q.dpft[`:db;d;`sym;`trade]}                                                   / Folder, date, column to sort by, name
day each 2026.01.05 2026.01.06                                                  / Two folders
\l db                                                                           / Load it: trade is all days now, and the folder is db
show date                                                                       / The days
show select sum qty by sym from trade where date=2026.01.06,sym=`IBM            / The date first: other days aren't opened
show select n:count i by date from trade                                        / Over all days
```
```text
`trade`trade
2026.01.05 2026.01.06
sym| qty
---| ---
IBM| 40
date      | n
----------| -
2026.01.05| 3
2026.01.06| 3
```

**10. Errors.** `'text` raises one. `@[f;x;g]` calls `f x` and, after an error, `g` with its
text; `.[f;(x;y);g]` does it for more arguments.
```q example
root:{if[x<0;'"negative: ",string x];sqrt x}                                    / Raise with your own text
show @[root;9;{"failed: ",x}]                                                   / No error
show @[root;-1;{"failed: ",x}]                                                  / The text comes as x
show .[{x+y};(1;`a);{x}]                                                        / L's own: type
show @[root;;0n]each 4 -1 16                                                    / A value in place of a function: the answer after an error
```
A script for others to call:
```q job.q
o:.Q.opt .z.x                                                                   / The words after the script: -n 5 gives n!"5"
if[not`n in key o;-2"usage: l job.q -q -n NUMBER";exit 2]                       / Say how, on standard error, and set the status
n:"J"$first o`n                                                                 / Options are texts
show sum til n                                                                  / The work
exit 0                                                                          / Explicit: it also ends when a port or a timer is on
```
```sh example
./l job.q -q -n 5 < /dev/null                                                   # Your own options stand after L's
./l job.q -q < /dev/null 2>&1 || echo "status $?"                               # A caller sees that it failed
```
```text
10
usage: l job.q -q -n NUMBER
status 2
```

**11. A server and its clients.** `-p` opens a port; without an address it is open to other
machines. A client sends a text, or a function's name with its arguments.
```q server.q
trades:([]sym:`IBM`AMD`IBM;px:140 20 150f)                                      / Data
best:{[s]exec max px from trades where sym=s}                                   / Functions that clients may call
```
```sh setup
./l server.q -q -p 127.0.0.1:5010 < /dev/null &                                 # Only for this machine
```
```q example
h:hopen`:127.0.0.1:5010                                                         / A handle
show h"count trades"                                                            / A text runs there
show h(`best;`IBM)                                                              / Better: arguments stay values, no text to build
neg[h](insert;`trades;(`AMD;21f));h""                                           / neg: don't wait; an empty question makes sure that it went out
show h"exec last px from trades"                                                / The new row
show @[h;"1+`a";{"server says: ",x}]                                            / Its errors come back
hclose h                                                                        / Done
```
```text
3
150f
21f
"server says: type"
```

## Find an error

L prints the error's name, the operation and its arguments, not the line:
```sh example
printf 'f:{x+1}\ng:{f x}\nshow 1\nshow g`a\nshow 2\n' > bad.q                   # The fourth line is wrong
./l bad.q -q < /dev/null 2>&1 || echo "status $?"                               # Errors go to standard error
```
```text
1
...
+
`a
1
status 1
```
`.Q.trp[f;x;g]` calls `f x` and, after an error, `g` with the text and the calls; `.Q.sbt`
turns those into lines with file, line and column. So this finds the place in any script:
```q where.q
.Q.trp[system;"l ",first .z.x;{-1 x,"\n",.Q.sbt y;exit 1}]                      / Run the script that is named; after an error show its calls
```
```sh example
./l where.q bad.q -q < /dev/null || echo "status $?"                            # The innermost call comes first
```
```text
1
type
#0  f  bad.q:1:4  f:{x+1}
#1  g  bad.q:2:4  g:{f x}
#2  script  bad.q:4:1  show g`a
...
status 1
```

**Look into a function while it runs.** `.dbg.log[place;text]` prints a text on standard error each
time the place is reached, with each `{...}` replaced by its value, and stops nothing. It needs no
terminal and no change in the function. The place is a function or `"FILE.q:LINE"`.
```q look.q
cost:{[px;n]                                                                    / The function to watch
  gross:px*n;                                                                   / What is worked out here?
  gross+1.5}                                                                    / Its answer
.dbg.log[`cost;"px {px} n {n} gives {px*n}"];                                   / Print this at each call, before its first statement
show cost'[10 20f;100 50]                                                       / Two calls
.dbg.delete[::];                                                                / No more texts from here on
.dbg.tick`total;v:sum til 1000000;.dbg.tock`total;                              / A timer with a name
show exec calls from .dbg.profile[]                                             / Its columns total, tavg and tmax are in microseconds
```
```sh example
./l look.q -q < /dev/null 2>&1                                                  # The texts, then the answer
```
```text
px 10f n 100 gives 1000f
px 20f n 50 gives 1000f
1001.5 1001.5
,1
```
On a terminal, `./l FILE.q -e 1` stops where an error is raised, and `.dbg.wait[];` in the script
stops there: then `bt` shows the calls, `locals` the variables, `next` and `step` go on. Without a
terminal neither stops. VS Code and Neovim attach to a port. The
[debugger's guide](https://github.com/l-labs/l-sdk/blob/main/dbg/README.md) has every command.

**Watch an L that is running**, without a restart: L has probes for its queries, errors,
connections and memory, which a tracer on Linux reads as root. The
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md) says how.
`` .dbg.probe[`name;x] `` in a script fires one of your own and answers `x`.

## Faults that people run into

| What you see | Cause and cure |
| --- | --- |
| `'type` | An operation on the wrong kind, ``1+`a``. In `([]a:1)` a column has to be a list: `([]a:1#1)` |
| `'length` | Two vectors of different lengths; for texts use `~` or `like`, not `=` |
| `'rank` | More arguments than the function takes. In `{select from x where sym=y}` the `y` isn't counted, as it stands only in the query: write `{[x;y]..}` |
| An error that is a name, `'px` | Nothing has that name here: a typing error, a column that the table hasn't got, or a local of the function around this one |
| All rows come back from `{[sym]select from t where sym=sym}` | In a query a column goes before a local of the same name: call the parameter `s` |
| Rows with nulls in `where px<2` | A null is below every number: add `not null px` |
| `'type` from `x -1` | That is `x` applied to `-1`. Write `x-1` or `x - 1` |
| `'type` from `"-"sv("a";"b")` | `"a"` is a character and the list one text, `"ab"`: write `enlist"a"` |
| `if` gives no value | `if[c;..]` only acts; `$[c;a;b]` answers |
| `0w` or `0W` in a result | A division by zero is no error: `9%0`, `5 div 0` |
| Only a banner or an error with the script's name | A flag stood before the script: `l FILE.q -q`, not `l -q FILE.q` |
| The script doesn't end | It has a port or a timer, or waits for its input: `< /dev/null`, and `exit 0` at the end |
| A change is lost | `update .. from t` answers a new table: assign it, or write `` from`t `` |

## More

[names.txt](names.txt) has L's names, each with its form, a sentence and mostly an example, one in a line:
`grep "^aj" dbg/lsp/names.txt`. In L itself, `` .Q.s1 X `` gives a value as text and `\ts EXPR` the
time and the memory of an expression.
