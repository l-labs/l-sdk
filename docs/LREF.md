# L language reference

This page is generated from L's manual and isn't edited by hand.

L is an in-memory column database with an interpreter for the languages q and k. This section
is its whole language in one place: every keyword, every operator by rank, the iterators, the
namespaces that L publishes, the environment variables that it reads, its command line and its
system commands.

How to read the examples:

- `l>` is L's prompt. Type what follows it; the lines below it are what L prints.
- In a table, ` / ` in a result stands for a line break, and a result is shown whole, as on a
  console that is wide enough: `\c 100 2000`.
- The examples of a section go on from one another, so define the names of its earlier blocks
  first. A table row needs no other row.
- Every example was run. Where a result depends on the machine or the day, such as a host's name or
  the time, yours will be another. macOS has no `/etc/hostname`: take another file there.

## Contents

- [1 Keywords](#1-keywords)
  - [Join and save names](#join-and-save-names)
  - [`reval`](#reval)
  - [`save` and `load`](#save-and-load)
  - [`.Q.gc` and `-w`](#qgc-and--w)
  - [Files that are read to their end](#files-that-are-read-to-their-end)
  - [Characters in arithmetic](#characters-in-arithmetic)
  - [Strings and single characters in one list](#strings-and-single-characters-in-one-list)
  - [Names that print differently](#names-that-print-differently)
  - [Names that are L's own](#names-that-are-ls-own)
- [2 Operators, by rank](#2-operators-by-rank)
  - [Dictionary and table literals](#dictionary-and-table-literals)
  - [`$[c1;t1;c2;t2;…;e]` — the conditional](#c1t1c2t2e--the-conditional)
- [3 Iterators](#3-iterators)
- [4 `.z` — the system namespace](#4-z--the-system-namespace)
  - [`.z.fuse` — the fusion rule door](#zfuse--the-fusion-rule-door)
  - [The hooks](#the-hooks)
  - [`.z.pd` — processes for `peach`](#zpd--processes-for-peach)
- [5 `.Q` — the utility namespace](#5-q--the-utility-namespace)
  - [Members for your programs](#members-for-your-programs)
  - [Members that L itself uses](#members-that-l-itself-uses)
  - [A mixed-format HDB](#a-mixed-format-hdb)
- [6 The other namespaces](#6-the-other-namespaces)
  - [`.j` — JSON](#j--json)
  - [`.h` — HTTP and text formats](#h--http-and-text-formats)
  - [`.dbg` — timers and breakpoints](#dbg--timers-and-breakpoints)
  - [`.ffi` — C](#ffi--c)
- [7 Environment variables](#7-environment-variables)
  - [What `system` does with a shell command](#what-system-does-with-a-shell-command)
- [8 The command line, the system commands, and the release binary](#8-the-command-line-the-system-commands-and-the-release-binary)
  - [The script comes before the flags](#the-script-comes-before-the-flags)
  - [Flags](#flags)
  - [When L ends](#when-l-ends)
  - [System commands](#system-commands)
  - [The release binary](#the-release-binary)
- [9 Behaviours worth knowing](#9-behaviours-worth-knowing)
  - [Numbers and temporal lists](#numbers-and-temporal-lists)
  - [Integer aggregates](#integer-aggregates)
  - [Aggregates of tables, dicts and lists of lists](#aggregates-of-tables-dicts-and-lists-of-lists)
  - [Folds over a table](#folds-over-a-table)
  - [Taking a shape](#taking-a-shape)
  - [Fill with a dict or an atom on the right](#fill-with-a-dict-or-an-atom-on-the-right)
  - [Attributes that appear by themselves](#attributes-that-appear-by-themselves)
  - [Lambdas](#lambdas)
  - [`x f: y`](#x-f-y)
  - [An amend of a name that isn't defined](#an-amend-of-a-name-that-isnt-defined)
  - [Columns on disk](#columns-on-disk)
  - [Filling an enumerated column](#filling-an-enumerated-column)
  - [Output and prompt](#output-and-prompt)
- [10 Enumerations](#10-enumerations)
  - [An enumeration remembers its domain](#an-enumeration-remembers-its-domain)
  - [A symbol outside the domain is an error](#a-symbol-outside-the-domain-is-an-error)
  - [Verbs answer on the symbols](#verbs-answer-on-the-symbols)
  - [Selections keep the enumeration](#selections-keep-the-enumeration)
  - [Results that are not a selection answer plain symbols](#results-that-are-not-a-selection-answer-plain-symbols)
  - [The position of one symbol](#the-position-of-one-symbol)
  - [Where an enumerated file finds its domain](#where-an-enumerated-file-finds-its-domain)
  - [Writing into an enumeration enumerates what is written](#writing-into-an-enumeration-enumerates-what-is-written)
  - [`?` extends a domain and answers an enumeration](#-extends-a-domain-and-answers-an-enumeration)
  - [Re-casting and a reassigned domain](#re-casting-and-a-reassigned-domain)
  - [The enumeration never leaves the process](#the-enumeration-never-leaves-the-process)
- [11 The guid type](#11-the-guid-type)
  - [Making one](#making-one)
  - [Display and order](#display-and-order)
  - [What works](#what-works)
  - [What raises `'type`](#what-raises-type)
  - [Parquet](#parquet)

## 1 Keywords

200 names: the functions of `.q`, those built into the interpreter, and the 45 words in
`.Q.res`, which `.Q.id` avoids in column names. `lwr`, `upr`, `sgn`, `modw`, `xbarw` and `xmm` are names in k only; in q they are free for
your own use. A line that starts with `k)` is read as k.

| keyword | what it does | example | result |
|---|---|---|---|
| `abs` | the absolute value | `abs -3 0 2.5` | `3 0 2.5` |
| `acos` | arccosine, radians | `acos 1 0` | `0 1.570796` |
| `aj` | as-of join: for each left row take the last right row at or before it; a right null on a shared column overrides the left | `` aj[`t;([]t:1 3;s:`a`a);([]t:0 2;s:`a`a;p:10 20)] `` | `t s p / ------ / 1 a 10 / 3 a 20` |
| `aj0` | as-of join keeping the right table's own join column value | `` aj0[`t;([]t:1 3;s:`a`a);([]t:0 2;s:`a`a;p:10 20)] `` | `t s p / ------ / 0 a 10 / 2 a 20` |
| `ajf` | as-of join that fills: a null in the matched right row keeps the left value | `` ajf[`s`t;([]s:`a`a`a;t:1 2 3;p:1 2 3.);([]s:`a`a;t:0 2;p:0n 9.)] `` | `s t p / ----- / a 1 1 / a 2 9 / a 3 9` |
| `ajf0` | `ajf` keeping the right table's own join column value | `` ajf0[`s`t;([]s:`a`a`a;t:1 2 3;p:1 2 3.);([]s:`a`a;t:0 2;p:0n 9.)] `` | `s t p / ----- / a 0 1 / a 2 9 / a 2 9` |
| `all` | 1b if every item is non-zero | `all 1 2 3` | `1b` |
| `and` | minimum, and logical AND on booleans | `1b and 0b` | `0b` |
| `any` | 1b if any item is non-zero | `any 0 0 3` | `1b` |
| `asc` | sort ascending, stamping the `` `s `` attribute | `asc 3 1 2` | `` `s#1 2 3 `` |
| `asin` | arcsine, radians | `asin 1 0` | `1.570796 0` |
| `asof` | as-of lookup: the last row of x at or before each row of y | `([]t:1 3;p:10 20) asof ([]t:enlist 2)` | `p / -- / 10` |
| `atan` | arctangent, radians | `atan 1 0` | `0.7853982 0` |
| `attr` | the attribute on x: ``` `s ``` ``` `u ``` ``` `p ``` ``` `g ``` or ``` ` ``` | `attr asc 3 1 2` | `` `s `` |
| `avg` | arithmetic mean, nulls skipped | `avg 1 2 3 4` | `2.5` |
| `avgs` | running averages | `avgs 1 2 3 4` | `1 1.5 2 2.5` |
| `bin` | binary search: index of the last item <= y in sorted x | `0 2 4 6 bin 3 4` | `1 2` |
| `binr` | binary search: the index of the first item of sorted x that is >= y; of equal items the first. Below the range 0, above it `count x`. | `0 2 4 6 8 binr 5` | `3` |
| `by` | the grouping clause of a query. It isn't reserved: `by:5` is allowed, but `.Q.id` renames a column `by` | `` select sum v by k from ([]k:`a`b`a;v:1 2 3) `` | `k\| v / -\| - / a\| 4 / b\| 2` |
| `ceiling` | round up to a long | `ceiling 1.2 -1.2` | `2 -1` |
| `cols` | the column names of a table | `cols ([]a:1 2;b:3 4)` | `` `a`b `` |
| `cor` | correlation coefficient | `1 2 3 4 cor 2 4 6 8` | `1f` |
| `cos` | cosine, radians | `cos 0 1` | `1 0.5403023` |
| `cosh` | hyperbolic cosine | `cosh 0 1` | `1 1.543081` |
| `count` | number of items; 1 for an atom | `count 1 2 3` | `3` |
| `cov` | covariance | `1 2 3 4 cov 2 4 6 8` | `2.5` |
| `cross` | cross product: every pair | `` 1 2 cross `a`b `` | `` 1 `a / 1 `b / 2 `a / 2 `b `` |
| `csv` | the comma character, for 0: and vs | `csv` | `","` |
| `cut` | cut a list into pieces of n items, or at the given indices | `2 cut til 6` | `0 1 / 2 3 / 4 5` |
| `cvr` | what `cov`, `cor` and `scov` use where they can't take the fast way: `[x;y;c]` with c 0, 1 or 2 for the three | `cvr[1 2 3 4;2 4 6 8;1b]` | `1f` |
| `delete` | delete rows or columns from a table | `delete b from ([]a:1 2;b:3 4)` | `a / - / 1 / 2` |
| `deltas` | differences from the previous item | `deltas 1 3 6 10` | `1 2 3 4` |
| `desc` | sort descending | `desc 3 1 2` | `3 2 1` |
| `dev` | population standard deviation | `dev 1 2 3 4` | `1.118034` |
| `differ` | 1b where an item differs from its predecessor | `differ 1 1 2 2 3` | `10101b` |
| `distinct` | the distinct items, in first-seen order | `distinct 1 2 1 3 2` | `1 2 3` |
| `div` | integer division, rounding toward negative infinity | `-7 div 2` | `-4` |
| `do` | evaluate the body n times | `{x:0;do[3;x+:2];x}[]` | `6` |
| `dsave` | `(dir;partition) dsave names`: splay the named tables into a partition, with `` `p# `` on the first column; answers the names | `` {d:first system"mktemp -d /tmp/lref.XXXXXX";dt1::([]s:`a`a`b;v:1 2 3);dsave[(hsym`$d),`2026.01.01;`dt1]}[] `` | `` `dt1 `` |
| `each` | apply f to each item | `count each ("ab";"cde")` | `2 3` |
| `ej` | equi-join on the named columns | `` ej[`a;([]a:1 2;b:3 4);([]a:1 2;c:5 6)] `` | `a b c / ----- / 1 3 5 / 2 4 6` |
| `ema` | exponential moving average | `0.5 ema 1 2 3` | `1 1.5 2.25` |
| `enlist` | wrap the arguments in a one-item list | `enlist 1 2 3` | `1 2 3` |
| `eval` | evaluate a parse tree | `eval (+;2;3)` | `5` |
| `except` | the items of x that are not in y | `1 2 3 4 except 2 4` | `1 3` |
| `exec` | q-SQL exec: the column value, not a table | `exec a from ([]a:1 2 3)` | `1 2 3` |
| `exit` | end the process with status x | `exit 0` | ends L |
| `exp` | e to the power x | `exp 0 1` | `1 2.718282` |
| `fby` | aggregate a column by a grouping, inside a where clause | `` select from ([]a:1 2 3 4;g:`x`x`y`y) where a=(max;a) fby g `` | `a g / --- / 2 x / 4 y` |
| `fills` | forward-fill nulls | `fills 1 0N 0N 4` | `1 1 1 4` |
| `first` | the first item; an atom is its own first | `first 1 2 3` | `1` |
| `fkeys` | the foreign-key columns of a table and their targets | `` {`kf set ([a:1 2]b:3 4);fkeys ([]f:`kf$1 2)}[] `` | `f\| kf` |
| `flip` | transpose; dict to table and back | `` flip `a`b!(1 2;3 4) `` | `a b / --- / 1 3 / 2 4` |
| `floor` | round down to a long | `floor 1.8 -1.8` | `1 -2` |
| `from` | the clause of a query that names its table. It isn't reserved: `from:5` is allowed, but `.Q.id` renames a column `from` | `` select from ([]a:1 2) `` | `a / - / 1 / 2` |
| `get` | the value at a name, a handle or a file path | `` {a::42;get `a}[] `` | `42` |
| `getenv` | the value of an environment variable, as a char vector | `` {`LREF setenv "on";getenv `LREF}[] `` | `"on"` |
| `group` | a dict from each distinct item to the indices where it occurs | `group "abcab"` | `a\| 0 3 / b\| 1 4 / c\| ,2` |
| `gtime` | local time to UTC, for a timestamp or a datetime; any other type raises `'type` | `gtime 2026.01.01D00:00:00.000000000` | `2026.01.01D00:00:00.000000000` |
| `hclose` | close a handle | `` hclose hopen `$":fifo://dev/null" `` | (prints nothing) |
| `hcount` | the bytes of a file; [a pipe is read to its end](#files-that-are-read-to-their-end) | `` hcount `:/etc/hostname `` | `7` |
| `hdel` | delete a file | `` hdel `$":",(first system"mktemp /tmp/lref.XXXXXX") `` | `` `:/tmp/lref.Xw5YvV `` |
| `hopen` | open a file, a process (`` `::5000 ``, `` `:host:5000:user:password ``) or a pipe (`` `$":fifo://path" ``); answers the handle | `` hopen `$":",(first system"mktemp /tmp/lref.XXXXXX") `` | `3i` |
| `hsym` | make a file/host symbol out of a name | `` hsym `a.txt `` | `` `:a.txt `` |
| `iasc` | the indices that sort x ascending | `iasc 3 1 2` | `1 2 0` |
| `idesc` | the indices that sort x descending | `idesc 3 1 2` | `0 2 1` |
| `if` | evaluate the body when the condition is non-zero | `{x:0;if[1b;x:9];x}[]` | `9` |
| `ij` | inner join on the right table's key. On a column of both tables the right row wins, nulls included | `` ij[([]a:1 2;b:3 4);`a xkey ([]a:1 2;b:0N 9)] `` | `a b / --- / 1   / 2 9` |
| `ijf` | `ij` that fills: a null in the matched right row keeps the left value | `` ijf[([]a:1 2;b:3 4);`a xkey ([]a:1 2;b:0N 9)] `` | `a b / --- / 1 3 / 2 9` |
| `in` | membership: 1b where an item of x is in y | `2 5 in 1 2 3` | `10b` |
| `insert` | append rows to a named table, in place | `` {t::([]a:1 2);insert[`t;enlist 3];t}[] `` | `a / - / 1 / 2 / 3` |
| `inter` | the items of x that are also in y | `1 2 3 4 inter 2 4 6` | `2 4` |
| `inv` | matrix inverse | `inv (2 0f;0 2f)` | `0.5 0 / 0   0.5` |
| `key` | the keys of a dict, the columns of a keyed table, the names in a namespace, the files in a directory | `` key `a`b!1 2 `` | `` `a`b `` |
| `keys` | the key column names of a keyed table | `` keys `a xkey ([]a:1 2;b:3 4) `` | `` ,`a `` |
| `last` | the last item | `last 1 2 3` | `3` |
| `like` | pattern match: * ? and [] classes | `"abc" like "a*"` | `1b` |
| `lj` | left join on the right table's key: adds its columns. On a column of both tables a matched right row wins, nulls included | `` lj[([]a:1 2;b:3 4);`a xkey ([]a:1 2;c:5 6)] `` | `a b c / ----- / 1 3 5 / 2 4 6` |
| `ljf` | `lj` that fills: a null in the matched right row keeps the left value | `` ljf[([]a:1 2;b:3 4);`a xkey ([]a:1 2;b:0N 9)] `` | `a b / --- / 1 3 / 2 9` |
| `load` | put what `save` wrote back into the workspace, [see below](#save-and-load) | `` {d:first system"mktemp -d /tmp/lref.XXXXXX";lvv::`a`b;save hsym `$d,"/lvv";lvv::0;load hsym `$d,"/lvv";lvv}[] `` | `` `a`b `` |
| `log` | natural logarithm | `log 1 0` | `0 -0w` |
| `lower` | lower case, of a string, symbols or a list of them | `lower "ABC"` | `"abc"` |
| `lsq` | least-squares: x divided by matrix y | `enlist[2 4f] lsq enlist 1 2f` | `2` |
| `ltime` | UTC to local time, for a timestamp or a datetime; any other type raises `'type` | `ltime 2026.01.01D00:00:00.000000000` | `2026.01.01D00:00:00.000000000` |
| `ltrim` | drop the nulls at the start: the blanks of a string. A list of strings, a table or a dict: each item. An atom stays as it is, but a symbol, a guid or a blank raises `'type` | `ltrim "  ab"` | `"ab"` |
| `lwr` | `lower` in k | `k)lwr "ABC"` | `"abc"` |
| `mall` | `moments` of one list | `mall 1 2 3 4` | `n   \| 4 / sum \| 10 / avg \| 2.5 / var \| 1.25 / dev \| 1.118034 / svar\| 1.666667 / sdev\| 1.290994` |
| `mavg` | moving average over a window | `3 mavg 1 2 3 4` | `1 1.5 2 3` |
| `max` | the greatest item, nulls skipped; for characters a blank is the null. A float too small for the normal format can read as 0 | `max 3 1 4` | `4` |
| `maxs` | running maxima | `maxs 1 3 2 4` | `1 3 3 4` |
| `mcount` | moving count of non-nulls over a window | `3 mcount 1 0N 3 4` | `1 1 2 2` |
| `md5` | RFC 1321 digest of a char vector (a char atom: its octal escape) | `md5 "hello"` | `0x5d41402abc4b2a76b9719d911017c592` |
| `mdev` | moving standard deviation over a window | `3 mdev 1 2 3 4` | `0 0.5 0.8164966 0.8164966` |
| `mfn` | the statistic y from the states of several parts, given as columns: 0 `var`, 1 `dev`, 2 `svar`, 3 `sdev`, 4 `cov`, 5 `cor`, 6 `scov`. Queries over partitions use this and the next four | `mfn[(4 4f;2.5 2.5;0 0f;5 5f);0i]` | `1.25` |
| `mfx` | one word of `mst1 x`: `[x;y;z]` with z its number and y the statistic it is for | `mfx[1 2 3 4;0i;1i]` | `2.5` |
| `mfy` | one word of `mst2[x;y]`: `[x;y;z;k]` with k its number and z the statistic it is for | `mfy[1 2 3 4;2 4 6 8;4i;0i]` | `4f` |
| `med` | median of the non-null items; `0n` if none | `med 1 2 3 4` | `2.5` |
| `meta` | a table of column name, type, attribute and foreign key | `` meta ([]a:1 2;b:`x`y) `` | `c\| t f a / -\| ----- / a\| j / b\| s` |
| `min` | the least item, nulls skipped; for characters a blank is the null. A float too small for the normal format can read as 0 | `min 3 1 4` | `1` |
| `mins` | running minima | `mins 3 1 4 0` | `3 1 1 0` |
| `mmax` | moving maximum over a window. Nulls are skipped; a window of nothing else answers what `max` of nothing does | `3 mmax 1 3 2 4` | `1 3 3 4` |
| `mmin` | moving minimum over a window. Nulls are skipped; a window of nothing else answers what `min` of nothing does | `3 mmin 3 1 4 0` | `3 1 1 0` |
| `mmu` | matrix multiply | `(1 2f;3 4f) mmu (1 0f;0 1f)` | `1 2 / 3 4` |
| `mod` | remainder, taking the sign of the divisor | `-7 mod 3` | `2` |
| `modw` | `mod` in k | `k)7 8 modw 3` | `1 2` |
| `moments` | a dict of count, sum, mean, variance, deviation and the two sample forms; of a dict, for each of its values | `moments 1 2 3 4` | `n   \| 4 / sum \| 10 / avg \| 2.5 / var \| 1.25 / dev \| 1.118034 / svar\| 1.666667 / sdev\| 1.290994` |
| `mr` | one statistic by its number: 0 variance, 1 deviation, 2 sample variance, 3 sample deviation, else the median | `1 2 3 4 mr 0` | `1.25` |
| `mst1` | the state of a list from which `var` and the like can be computed: the count, the mean in two words, and the sum of the squared differences from it | `mst1 1 2 3 4` | `4 2.5 0 5` |
| `mst2` | the state of a pair of lists from which `cov` and `cor` can be computed: the count, both means, the sum of the products, and the two sums of squares | `mst2[1 2 3 4;2 4 6 8]` | `4 2.5 0 5 0 10 5 20` |
| `msum` | moving sum over a window | `3 msum 1 2 3 4` | `1 3 6 9` |
| `neg` | the value with the other sign | `neg 1 -2 3` | `-1 2 -3` |
| `next` | shift left by one, filling the tail with a null | `next 1 2 3` | `2 3 0N` |
| `not` | 1b where x is zero | `not 0 1 2` | `100b` |
| `null` | 1b where x is a null | `null 1 0N 3` | `010b` |
| `or` | maximum, and logical OR on booleans | `1b or 0b` | `1b` |
| `over` | fold: apply a function of two arguments along a list; with one argument, repeat it until nothing changes | `(+) over 1 2 3 4` | `10` |
| `parse` | parse a string into a parse tree | `parse "2+3"` | `+ / 2 / 3` |
| `peach` | apply f to each item, in parallel | `count peach ("ab";"cde")` | `2 3` |
| `pj` | plus join: add the right table's columns into the left's | `` pj[([]a:1 2;c:3 4);`a xkey ([]a:1 2;c:5 6)] `` | `a c / ---- / 1 8 / 2 10` |
| `prd` | product of the items | `prd 1 2 3 4` | `24` |
| `prds` | running products | `prds 1 2 3 4` | `1 2 6 24` |
| `prev` | shift right by one, filling the head with a null | `prev 1 2 3` | `0N 1 2` |
| `prior` | apply a dyad to each item and its predecessor | `(-) prior 1 3 6` | `1 2 3` |
| `rand` | a random item, or a random number below x | `{system"S 42";rand 10}[]` | `6` |
| `rank` | the position each item would take in the sorted list | `rank 3 1 2` | `2 0 1` |
| `ratios` | ratio of each item to its predecessor | `ratios 1 2 6` | `1 2 3f` |
| `raze` | join the items of a list of lists | `raze (1 2;3 4)` | `1 2 3 4` |
| `read0` | read a text file as a list of lines; [a pipe or standard input](#files-that-are-read-to-their-end) | `` read0 `:/etc/hostname `` | `"myhost"` |
| `read1` | read a file as bytes; [a pipe is read to its end](#files-that-are-read-to-their-end) | `` read1 `:/etc/hostname `` | `0x6d79686f73740a` |
| `reciprocal` | 1 divided by x | `reciprocal 2 4` | `0.5 0.25` |
| `reval` | evaluate a parse tree read-only while a client is answered (`-24!`), [see below](#reval) | `reval (+;2;3)` | `5` |
| `reverse` | reverse the order | `reverse 1 2 3` | `3 2 1` |
| `rload` | load a splayed table a `rsave` wrote | `` {d:first system"mktemp -d /tmp/lref.XXXXXX";rt2::([]a:1 2);rsave hsym `$d,"/rt2";rt2::0;rload hsym `$d,"/rt2";rt2}[] `` | `a / - / 1 / 2` |
| `rotate` | rotate a list left by x (right if negative) | `2 rotate til 5` | `2 3 4 0 1` |
| `rsave` | save a table splayed, one file per column | `` {d:first system"mktemp -d /tmp/lref.XXXXXX";rtt::([]a:1 2;b:3 4);rsave hsym `$d,"/rtt";rtt::0;rload hsym `$d,"/rtt";rtt}[] `` | `a b / --- / 1 3 / 2 4` |
| `rset` | assign a value to the global of a name | `` {rset[`a;42];a}[] `` | `42` |
| `zsv` | check three numbers for `(f;lbs;alg;lvl) set x`: `::` if they are valid, else the error | `(::)~zsv 17 2 6` | `1b` |
| `rtrim` | drop the nulls at the end, as `ltrim` does at the start | `rtrim "ab  "` | `"ab"` |
| `save` | write a global to a file; the extension picks the format, [see below](#save-and-load) | `` {d:first system"mktemp -d /tmp/lref.XXXXXX";svv::1 2 3;save hsym `$d,"/svv";svv::0;load hsym `$d,"/svv";svv}[] `` | `1 2 3` |
| `scan` | `over`, keeping every step: the running results of a fold | `(+) scan 1 2 3 4` | `1 3 6 10` |
| `scov` | sample covariance | `1 2 3 4 scov 2 4 6 8` | `3.333333` |
| `sdev` | sample standard deviation | `sdev 1 2 3 4` | `1.290994` |
| `select` | q-SQL select: a table out | `select a from ([]a:1 2 3) where a>1` | `a / - / 2 / 3` |
| `set` | assign a value to a name or write it to a file | `` {`lrefv set 42;lrefv}[] `` | `42` |
| `set` | write x to a file f, or to a splayed directory, compressed: `(f;lbs;alg;lvl) set x`, or `(f;column!(lbs;alg;lvl)) set x`; answers f. `alg` is 0 to 5, else `'nyi`; if it isn't 0, `lbs` is 12 to 20 and `lvl` within what the method knows, else `'domain`. L then chooses the encoding itself | `` {f:hsym`$"/tmp/lrefzset";r:(f;17;2;6) set 1 2 3;v:get f;hdel f;(r~f)&v~1 2 3}[] `` | `1b` |
| `setenv` | set an environment variable; the value is a char VECTOR. [A client can't](#reval) if the server runs with `-b`, nor inside `reval` | `` {`LREF setenv "on";getenv `LREF}[] `` | `"on"` |
| `sgn` | the sign as an int, in k; `signum` uses it | `k)sgn -3 0 2` | `-1 0 1i` |
| `show` | print a value; answers `::` | `show 1 2 3` | `1 2 3` |
| `signum` | -1, 0 or 1 by the sign, as ints; of a null -1 | `signum -3 0 2` | `-1 0 1i` |
| `sin` | sine, radians | `sin 0 1` | `0 0.841471` |
| `sinh` | hyperbolic sine | `sinh 0 1` | `0 1.175201` |
| `sqrt` | square root | `sqrt 4 9` | `2 3f` |
| `ss` | string search: the offsets where y occurs in x | `"abcab" ss "ab"` | `0 3` |
| `ssr` | string search and replace | `ssr["abcab";"ab";"X"]` | `"XcX"` |
| `string` | format a value as characters | `string 1 2 3` | `,"1" / ,"2" / ,"3"` |
| `sublist` | the first (or a slice) of a list | `2 sublist til 5` | `0 1` |
| `sum` | sum of the items, nulls skipped | `sum 1 2 3 4` | `10` |
| `sums` | running sums | `sums 1 2 3 4` | `1 3 6 10` |
| `sv` | join strings with a separator, or read digits in base x: `10 sv 1 2 3` is `123`. A null digit or base gives a null: `10 sv 1 0N 3` is `0N` | `"," sv ("ab";"cd")` | `"ab,cd"` |
| `svar` | sample variance | `svar 1 2 3 4` | `1.666667` |
| `system` | run a system command (`system"P 3"`) or a shell command, whose output it answers, [see below](#what-system-does-with-a-shell-command) | `system "echo hi"` | `"hi"` |
| `tables` | the table names in a namespace | `` {lreft::([]a:1 2);tables `.}[] `` | `` `s#,`lreft `` |
| `tan` | tangent, radians | `tan 0 1` | `0 1.557408` |
| `tanh` | hyperbolic tangent | `tanh 0 1` | `0 0.7615942` |
| `til` | the first x non-negative longs | `til 5` | `0 1 2 3 4` |
| `trim` | drop the nulls at both ends, as `ltrim` and `rtrim` do | `trim "  ab  "` | `"ab"` |
| `txf` | index a table keyed by name, by a list of values | `` txf[([a:1 2]b:3 4);1;`b] `` | `3` |
| `type` | the type number: negative for an atom, positive for a vector | `type 1 2 3` | `7h` |
| `uj` | union join: the two tables, columns unioned | `uj[([]a:1 2);([]a:enlist 3;b:enlist 4)]` | `a b / --- / 1 / 2 / 3 4` |
| `ujf` | `uj` that fills: a null on the right keeps the left value, where a keyed `uj` takes the null | `ujf[([k:1 2]v:10 20);([k:2 3]v:0N 30)]` | `k\| v / -\| -- / 1\| 10 / 2\| 20 / 3\| 30` |
| `ungroup` | the inverse of xgroup: one row per nested item | `ungroup ([]a:1 2;b:(1 2;3 4))` | `a b / --- / 1 1 / 1 2 / 2 3 / 2 4` |
| `union` | the distinct items of x and y | `1 2 3 union 3 4` | `1 2 3 4` |
| `update` | q-SQL update: a table out | `update a:a*2 from ([]a:1 2 3)` | `a / - / 2 / 4 / 6` |
| `upper` | upper case, of a string, symbols or a list of them | `upper "abc"` | `"ABC"` |
| `upr` | `upper` in k | `k)upr "abc"` | `"ABC"` |
| `upsert` | insert rows, replacing those whose key matches | `` (`a xkey ([]a:1 2;b:3 4)) upsert (`a xkey ([]a:enlist 2;b:enlist 9)) `` | `a\| b / -\| - / 1\| 3 / 2\| 9` |
| `value` | the values of a dict, or the value at a name, or a lambda's parts | `` value `a`b!1 2 `` | `1 2` |
| `var` | population variance | `var 1 2 3 4` | `1.25` |
| `view` | the text of a view's definition | `` {value"vw::2+3";view`vw}[] `` | `"2+3"` |
| `views` | the names of the views | `` {value"vx::2+3";views`.}[] `` | `` `s#,`vx `` |
| `vs` | split at a separator, or write a number in base x: `10 vs 123` is `1 2 3i` | `"," vs "ab,cd"` | `"ab" / "cd"` |
| `wavg` | weighted average | `1 2 3 wavg 10 20 30` | `23.33333` |
| `where` | the indices of the non-zero items, repeated by count | `where 0 2 1` | `1 1 2` |
| `while` | evaluate the body while the condition is non-zero | `{x:0;while[x<3;x+:1];x}[]` | `3` |
| `within` | 1b where x lies inside the inclusive range y | `1 5 9 within 2 6` | `010b` |
| `wj` | window join: aggregate the right table over a window per left row | `` wj[(1 2;3 4);`s`t;([]s:`a`a;t:2 4);(([]s:`a`a`a;t:1 2 3;p:10 20 30);(max;`p))] `` | `s t p / ------ / a 2 30 / a 4 30` |
| `wj1` | window join over only the rows inside each window: the row prevailing at a window's start is left out | `` wj1[(2 3;8 9);`s`t;([]s:`a`a;t:5 6);(([]s:`a`a`a;t:1 4 7;p:10 20 30);(min;`p))] `` | `s t p / ------ / a 5 20 / a 6 20` |
| `wsum` | weighted sum | `1 2 3 wsum 10 20 30` | `140f` |
| `xasc` | sort a table ascending by the named columns | `` `a xasc ([]a:3 1 2) `` | `a / - / 1 / 2 / 3` |
| `xbar` | round down to a multiple of x | `5 xbar 3 7 12` | `0 5 10` |
| `xbarw` | `xbar` in k, for whole numbers | `k)5 xbarw 3 7 12` | `0 5 10` |
| `xcol` | rename the first columns of a table, or columns by name with a dict: `` (`a`c!`x`z) xcol t ``; a name that isn't there raises `'length` | `` `x`y xcol ([]a:1 2;b:3 4) `` | `x y / --- / 1 3 / 2 4` |
| `xcols` | reorder the columns of a table | `` `b`a xcols ([]a:1 2;b:3 4) `` | `b a / --- / 3 1 / 4 2` |
| `xdesc` | sort a table descending by the named columns | `` `a xdesc ([]a:3 1 2) `` | `a / - / 3 / 2 / 1` |
| `xexp` | x to the power y | `2 xexp 10` | `1024f` |
| `xgroup` | group a table's rows by the named columns and nest the others. The keys ascend and carry `` `s# ``. A name must be a symbol: `1 xgroup t` raises `'type` | `` `g xgroup ([]g:`y`x`y;a:1 2 3) `` | `g\| a / -\| --- / x\| ,2 / y\| 1 3` |
| `xkey` | make the named columns the key of a table. With the name of a table (`` `a xkey `t ``) that global or file is changed and its name answered. A column that isn't there raises its name, and nothing is changed | `` `a xkey ([]a:1 2;b:3 4) `` | `a\| b / -\| - / 1\| 3 / 2\| 4` |
| `xlog` | logarithm of y in base x | `2 xlog 8` | `3f` |
| `xmm` | matrix multiply in k | `k)(1 2f;3 4f) xmm (1 0f;0 1f)` | `1 2 / 3 4` |
| `xprev` | shift right by x, filling with nulls | `2 xprev 1 2 3 4` | `0N 0N 1 2` |
| `xrank` | split into x buckets by rank | `2 xrank 1 2 3 4` | `0 0 1 1` |

### Join and save names

`lj` and `ljf` are the two left joins: a null on the right replaces the left's value in `lj` and
keeps it in `ljf`; where no key matches, both keep the left row. `ij` and `ijf`, `aj` and `ajf`,
`aj0` and `ajf0`, and `uj` and `ujf` are pairs of the same kind.

A right table whose key carries `s#` is looked up by step, as of: a left key between two right keys
takes the lower one's values. A keyed `uj` goes over the left table's keys once. Where both tables
have the same columns, the left's keys are distinct and a right null should replace, `upsert` or `,`
gives the same rows and is faster.

### `reval`

`reval` evaluates a parse tree as `eval` does, but read-only while L answers a client. Use it in the
handler of a server, `.z.pg:{reval(value;enlist x)}`. At the console, in a timer and in a program that
embeds L it blocks nothing.

- Blocked: a write to a global raises `'noupdate`. A write to a file, `exit`, and `2:`, which loads
  code, raise `'access`. A shell command, `\cd` with a folder, `\l`, `\x` and a setting with an
  argument, such as `\P 5`, raise `'sys`.
- Blocked too, with `'access`: to open anything. That is `hopen` of a file, a port or a host, a one-shot
  `` `::5000 "1+1" ``, and an HTTP request (`` `:http://.. ".." ``, `.Q.hg`, `.Q.hp`), also to the
  server's own port.
- Blocked too, with `'access`, because it would outlive the request: `setenv`; `.z.fuse[pat;rep]`; and,
  in `reval` alone, an answer to a request that another client waits for, `-30!(h;..)` with an `h` that
  isn't `.z.w`.
- Blocked too, with `'access` or `'noupdate`: the `.dbg` functions that set a breakpoint, a watch, a
  display or a timer, that open the debug port or hold the program. `.dbg.core` writes no file.
- Answered: reads; `.z.fuse[]`; `.Q.gc[]`; a setting without an argument (`\P`, `\p`, `\t`); `\cd`
  alone; `\w`; a timed expression (`\t e`, `\ts e`); the lists of names `\a \b \B \f \v`, with or without a namespace; and
  `\d`, with a namespace too, but not inside a `peach`.
- Open and bind beforehand. A handle that the server opened at its start (`h:hopen 5000`) can be used
  inside `reval`, for writes to a file too, and so can a function bound with `2:`, unless it is
  bound with `writes`: calling that raises `'access`. The same holds for the processes of `.z.pd`:
  give it the list of their handles, not a function that opens them.
- The rule is per thread: the call and the tasks of its own `peach` are read-only; another task of the
  same outer `peach` isn't.

`-b` on the command line makes the whole server read-only in the same way, but blocks neither system
commands nor `exit`, `hopen` or `2:`. For a client, a function bound with `writes` raises `'access`
there too, and so do `setenv` and `.z.fuse[pat;rep]`; the same `.dbg` functions are blocked. `.z.pw` and
`.z.po` run for the client that connects, so `setenv` is refused there; the server's own scripts, its
timer and `.z.pc` may use it. If a client's `exit` ends the server, `setenv` in `.z.exit` is refused as
well; after SIGTERM it works.

`.Q.trp` answers inside `reval` and under `-b` if the call that it guards works. If that call fails, it is
`'noupdate` in a server that has loaded the debugger's functions, until the server's own code has caught a
failing call with `.Q.trp` once.

A breakpoint that a client's request hits stops the server for all its clients, until somebody goes on at
its console or in the editor. That is so only if L runs on a terminal without `-q`, or while an editor is
attached to its debug port. Otherwise it doesn't stop.

Known issue: the processes of `.z.pd` under a negative `-s` are blocked by neither. A connection that
a plugin's own C code opens isn't L's and isn't blocked. `reval` keeps a client from changing data by
accident. It isn't a protection against a hostile client: let only clients connect that you trust.

### `save` and `load`

The file's extension picks the format. The value is a table, or a list of columns of one length:

| extension | what `save` writes |
|---|---|
| none | the value as `set` writes it; `load` puts it back into the workspace |
| .csv | `csv 0:` |
| .txt, .tsv | `"\t" 0:` |
| .json | one `.j.j` object a row, a keyed table without its key. `load` reads it back, numbers as floats and text as strings |
| .xml, .xls | the table as XML, and as a spreadsheet |
| .raw | a string as its one line |
| any other, .CSV too | `0:` of the value itself: a list of strings writes its lines, a table is `'type` |

A text field that holds the delimiter, `"`, LF or CR is quoted and `"` is doubled. In a column
of single characters a TAB or a CR is written as a blank, and stays one. Numbers are written
with `\P` digits; `\P 0` and `\P 17` read back exact. A simple list, a dictionary or an atom is `'type`
in a text format. `load` of a text file other than `.json` is `'nyi`: read it with `0:`.

### `.Q.gc` and `-w`

`.Q.gc[]` gives free blocks of about 2 MB and more (64 MB on macOS) back to the system and answers their
bytes. L keeps the smaller ones for values of the same size or less, and they still count under `-w`. So
when many small tables have been dropped, one large vector can end L with `wsfull` although `.Q.w[]` shows
little `used`. A higher limit helps, or a restart. Without `-w` L takes the memory from the system.
A thread that unpacks compressed values takes about 2 MB of its own, so with `-s 8` the sort of a large
list with compressed items may need some 16 MB more than with `-s 1`.

### Files that are read to their end

`read0`, `read1` and `hcount` read a FIFO, a pipe and a file of `/proc` or `/sys` to its end, since their
size says nothing about their content. That consumes what a writer sent, and waits until the writer
closes.

`read0 0`, in k also `0:0`, reads standard input. From a pipe or a file it answers everything as one
character vector, not a list of lines; at a terminal it answers one line without its line end.

### Characters in arithmetic

Arithmetic doesn't take a character for its code: `+ - * %`, `div`, `mod`, `xexp`, `xlog`, `neg`, `abs`,
`signum`, `reciprocal`, `sqrt`, `exp`, `log`, `sin` to `tanh`, `floor`, `ceiling`, `sum`, `prd`, `avg`,
`med`, `var`, `dev`, `svar`, `sdev`, `mdev`, `wsum` and `wavg` raise `'type` on a character, a string or a
list of strings, on either side and in an amend too. Cast first: `"j"$"a"` is `97`. Order does take
characters: `= < > <= >= <> & |`, `max` and `min` compare them by their code.

### Strings and single characters in one list

A string of one character is written `enlist"e"`; `"e"` is an atom. `in` and `?` look up each item of a
list that mixes atoms and strings: `("e";"ab";"cd") in ("ab";"e")` is `110b` and
`("ab";"e")?("e";"ab";"cd")` is `1 0 2`. A list that is itself an item of the set is looked up whole:
`("ab";"cd") in (("ab";"cd");"x")` is `1b`. A single atom isn't found among strings: `("ab";"e")?"e"` is
`2`.

### Names that print differently

`string upper` and `-3!upper` give the k name `upr`, and `lwr` for `lower`. To read such a text again, read
it as k: `value "k)",-3!upper`. `value "upr"` looks for a global of that name.

### Names that are L's own

`sinh` `cosh` `tanh` `cvr` `mall` `moments` `mr` `mst1` `mst2` `mfn` `mfx` `mfy` `rset` `txf` `zsv`, and in
k `upr` `lwr` `sgn` `modw` `xbarw` `xmm`.

## 2 Operators, by rank

An operator is one sign with two meanings: with an argument on its left (dyadic) or without one
(monadic). In q the monadic meaning has a name of its own, shown in bold; the sign alone works in k.

| glyph | monadic | monad example → result | dyadic | dyad example → result |
|---|---|---|---|---|
| `::` | **identity** — the argument, unchanged | `(::) 42` → `42` | **global assign** — `name::value` assigns past the local frame | `{a::7;a}[]` → `7` |
| `+` | **flip** — turn a dict of columns into a table and back, or a list of lists on its side | `` flip `a`b!(1 2;3 4) `` → `a b / --- / 1 3 / 2 4` | **add** — addition | `1 2+10 20` → `11 22` |
| `-` | **neg** — negate | `neg 10 -3` → `-10 3` | **subtract** — subtraction | `10 20-1 2` → `9 18` |
| `*` | **first** — the first item | `first 10 20 30` → `10` | **multiply** — multiplication | `2*10 20 30` → `20 40 60` |
| `%` | **reciprocal** — 1 divided by x | `reciprocal 4 2f` → `0.25 0.5` | **divide** — division, always float | `10 20%2` → `5 10f` |
| `&` | **where** — the indices of the non-zero items | `where 10101b` → `0 2 4` | **min / and** — the lesser of the two | `3 1 2&2` → `2 1 2` |
| `\|` | **reverse** — reverse the order | `reverse 1 2 3` → `3 2 1` | **max / or** — the greater of the two | `3 1 2\|2` → `3 2 2` |
| `^` | **null** — 1b where x is a null | `null 0N 2 0N` → `101b` | **fill** — replace nulls in y with x; [a dict on the left](#fill-with-a-dict-or-an-atom-on-the-right) | `0^0N 2 0N` → `0 2 0`; `` (`a`b!1 0N)^0 `` → `` `a`b!0 0 `` |
| `=` | **group** — a dict from item to indices | `group "aba"` → `a\| 0 2 / b\| ,1` | **equal** — equality, per element | `1 2 3=2` → `010b` |
| `<` | **iasc** — the grade that sorts ascending | `iasc 3 1 2` → `1 2 0` | **less** — less-than, per element | `1 2 3<2` → `100b` |
| `>` | **idesc** — the grade that sorts descending | `idesc 3 1 2` → `0 2 1` | **more** — greater-than, per element | `1 2 3>2` → `001b` |
| `$` | **string** — the text form of a value | `string 123` → `"123"` | **cast** — cast by type char, name or number | `"f"$1 2` → `1 2f` |
| `,` | **enlist** — wrap in a one-item list | `enlist 42` → `,42` | **join** — concatenate | `1 2,3 4` → `1 2 3 4` |
| `#` | **count** — the number of items | `count 10 20 30` → `3` | **take** — take the first items, starting again at the end of the list; from the end if negative; or [a shape](#taking-a-shape) | `3#10 20` → `10 20 10` |
| `_` | **floor** — round down to a long | `floor 3.7 -3.7` → `3 -4` | **drop** — drop n items, or cut at indices | `1_10 20 30` → `20 30` |
| `~` | **not** — 1b where x is zero | `not 101b` → `010b` | **match** — 1b if the two are identical, type included | `1 2~1 2` → `1b` |
| `!` | **til** — the first x longs (and `key` on a dict) | `til 5` → `0 1 2 3 4` | **dict** — make a dict, or enumerate | `` `a`b!1 2 `` → `a\| 1 / b\| 2` |
| `?` | **distinct** — the distinct items | `distinct 1 2 1` → `1 2` | **find** — the index of each y in x | `10 20 30?20` → `1` |
| `@` | **type** — the type number | `type 10 20 30` → `7h` | **index** — index or apply at one level | `10 20 30@1` → `20` |
| `.` | **value** — run a string, or the value of a name | `value "1+2"` → `3` | **index/apply** — index or apply at depth ; mind the blank, `.1` is a float | `(1 2;3 4) . 1 0` → `3` |
| `0:` | **read0** — read a text file as lines; `read0 0` reads [standard input](#files-that-are-read-to-their-end) | `` read0 `:/etc/hostname `` → `"myhost"` | **write text** — write lines to a file, a table as delimited text, or read delimited text: `("JF";",") 0: lines` | `"," 0: ([]a:1 2;b:3 4)` → `"a,b" / "1,3" / "2,4"` |
| `1:` | **read1** — read a file as bytes | `` read1 `:/etc/hostname `` → `0x6d79686f73740a` | **write bytes** — write the bytes of a vector or an atom to a file, without a header; symbols, lists, tables and dicts as `set` writes them | `` {f:`$":",first system"mktemp /tmp/lref.XXXXXX";f 1: 0x0102;read1 f}[] `` → `0x0102` |
| `2:` | **(none)** — reserved: L refuses it with `'2:` when it reads it | `{2: x}1` → `'2:` | **load lib** — bind a function of a [plugin](SDK.md#export-a-plugin), written in C or Rust: ``path 2:(`name;n)`` with n its number of arguments; ``path 2:(`name;n;`writes)`` for one that writes files | ``{`:/none 2:(`f;1)}[]`` → `'/none.so: cannot open shared object file: No such file or directory` |

### Dictionary and table literals

`([k:v;..])` is a dictionary literal: the bracket of a table literal with no
columns after it.  It follows the list and table literal rules.  Atoms of one type
make a simple vector, a key with no name gets an implicit name
(`x`, `x1`, ...), and a repeated name is renamed (`a`, `a1`).

```q
l>([a:1;b:2])
a| 1
b| 2
l>([aaa:123])
aaa| 123
l>([0;1;2])
x | 0
x1| 1
x2| 2
l>([a:1 2;b:`x`y])
a| 1 2
b| x y
l>([a:1;a:2])
a | 1
a1| 2
l>([a:([c:1;d:2]);b:3])
a| `c`d!1 2
b| 3
```

A key with no value (`b:`) makes the literal a projection, as `(1;)` does
for a list.  As with any projection, at most 8 slots may be missing a value;
a literal with 9 or more slots and a hole raises `'rank` when you give it the values.  `(::)` written as a value stays a value.

```q
l>d:([a:101;b:])
l>d 102
a| 101
b| 102
l>d each `AA`BB`CC
a   b 
------
101 AA
101 BB
101 CC
l>([k1:;k2:])[1;"a"]
k1| 1
k2| "a"
l>([a:]) 1
a| 1
l>([a:1;b:(::)])
a| 1
b| ::
```

The literal is an ordinary expression: it can be indexed, built inside a
lambda, or used inside a query.  It is the same dictionary as the one `!`
builds, byte for byte, and it round-trips through its display.

```q
l>([a:1;b:2])`b
2
l>{([a:x;b:y])}[1;2]
a| 1
b| 2
l>select from ([]x:1 2 3) where x in ([lo:1;hi:3])`lo`hi
x
-
1
3
l>-3!([a:1;b:2])
"`a`b!1 2"
l>value -3!([a:1;b:2])
a| 1
b| 2
l>(-8!([a:1;b:2]))~-8!`a`b!1 2
1b
```

The table forms are unchanged: `([]..)` is a table and `([k..]v..)` a keyed
table.  `([])` is the empty dictionary, and a `;` may come before the closing `)`.

```q
l>([]a:1 2;b:3 4)
a b
---
1 3
2 4
l>([k:1 2]v:3 4)
k| v
-| -
1| 3
2| 4
l>([]d:(([a:1;b:2]);([a:3;b:4])))
d       
--------
`a`b!1 2
`a`b!3 4
l>([])
l>count ([])
0
l>-3!([])
"(`symbol$())!()"
l>([a:1;b:2];)
a| 1
b| 2
```

### `$[c1;t1;c2;t2;…;e]` — the conditional

`$[…]` evaluates its tests left to right; the first true test answers its branch, and only that test's branch (and the tests
before it) run. A trailing lone argument is the else; with no else, a conditional whose tests are all false answers `::`
(which the console does not print). A conditional has at least three arguments (`$[c;t]` is cast); past that,
any number of test/branch pairs is allowed, at top level, in a lambda, through `value`,
`eval` or a string sent over IPC: every path answers the same. A test is an integer-valued atom, true when non-zero:
boolean, byte, char, short, int, long, or a temporal counted from 2000.01.01 (`2000.01.01` is false); an integer null is
true. A real, float or datetime, a symbol, or a vector test is `'type`.

```q
l>$[0b;0N!1;1b;0N!2]
2
2
l>$[0b;`a;0b;`b]
l>$[0b;`a;0b;`b;`c]
`c
l>{$[x;`a;y;`b]}[0b;1b]
`b
l>$[0b;1;1b;2;0b;3]
2
l>$[1;`one;`other]
`one
l>$[1.5;1;2]
'type
```

## 3 Iterators

| form | name | what it does | example | result |
|---|---|---|---|---|
| `'` | each | apply f to each item | `string each 1 2 3` | `,"1" / ,"2" / ,"3"` |
| `'` | each (dyadic) | pair the items of x and y | `1 2 3 {x+y}' 10 20 30` | `11 22 33` |
| `/:` | each-right | hold the left argument, walk the right | `10 -/: 1 2 3` | `9 8 7` |
| `\:` | each-left | hold the right argument, walk the left | `1 2 3 -\: 10` | `-9 -8 -7` |
| `/` | over | fold a dyad along a list | `(+/) 1 2 3 4` | `10` |
| `/` | over (seeded) | fold from a seed | `100 {x+y}/ 1 2 3` | `106` |
| `\` | scan | fold keeping every step | `(+\) 1 2 3 4` | `1 3 6 10` |
| `\` | scan (seeded) | fold from a seed, keeping every step | `100 {x+y}\ 1 2 3` | `101 103 106` |
| `':` | each-prior | apply a dyad to each item and its predecessor | `(-':) 10 13 12` | `10 3 -1` |
| `n f/` | do | apply f n times | `3 {x div 2}/ 100` | `12` |
| `n f\` | do trace | apply f n times, keeping every step | `3 {x div 2}\ 100` | `100 50 25 12` |
| `each` | each (keyword) | the spelling of `'` | `count each ("ab";"cde")` | `2 3` |
| `peach` | peach | each, on the worker pool | `count peach ("ab";"cde")` | `2 3` |
| `c f/` | while | apply f while the condition holds | `{x>1}{x div 2}/ 100` | `1` |
| `over` | over (keyword) | the spelling of `/`; with a function of one argument it repeats until nothing changes | `{x div 2} over 100` | `0` |
| `scan` | scan (keyword) | the spelling of `\`; what `over` does, keeping every step | `{x div 2} scan 100` | `100 50 25 12 6 3 1 0` |
| `prior` | prior (keyword) | the spelling of `':` | `(-) prior 10 13 12` | `10 3 -1` |

**Until nothing changes.** With a function `f` of one argument, `f/` and `f\` repeat it until the result stays
the same or is the first one again. Write `(f/) x`, `f/[x]` or `f over x`. Without the parentheses, `f/ x` reads as a sign
between two arguments of which the first is missing, and raises `'/`. The same holds for `+/ 1 2 3`: write
`(+/) 1 2 3` or `sum 1 2 3`.

## 4 `.z` — the system namespace

L answers the names of `.z` itself. A name either answers or raises its own name as an error, as
any undefined name does. `.z.s` answers inside a lambda, where it is the lambda itself; outside one it
raises `'nyi`.

| member | what it answers | for example |
|---|---|---|
| `.z.a` | the client's IP address as an int; at the console, this machine's | `2130706433i` |
| `.z.b` | the views and what each depends on, a dict | `` (`symbol$())!() `` |
| `.z.c` | the number of processors online | `48i` |
| `.z.d` / `.z.D` | today's date: `.z.d` in UTC, `.z.D` in local time | `2026.12.24` |
| `.z.t` / `.z.T` | the time now: `.z.t` in UTC, `.z.T` in local time | `05:03:43.150` |
| `.z.n` / `.z.N` | the timespan since midnight: `.z.n` in UTC, `.z.N` in local time | `0D05:03:43.150946000` |
| `.z.p` / `.z.P` | the timestamp now: `.z.p` in UTC, `.z.P` in local time | `2026.12.24D05:03:43.150970000` |
| `.z.z` / `.z.Z` | the datetime now: `.z.z` in UTC, `.z.Z` in local time | `2026.12.24T05:03:43.151` |
| `.z.f` | the script that the process started with; `` ` `` at the console | `` `run.q `` |
| `.z.h` | the host's name | `` `myhost `` |
| `.z.i` | the process id | `24630i` |
| `.z.k` | the date on which this program was built, not today's | `2026.12.20` |
| `.z.K` | the version of the language as a float, which q libraries ask for. A session may set it, `.z.K:3.5`. A peer that asks for `.z.K` over a handle gets it | `4f` |
| `.z.L` | L's own major version as a float. Use it to ask whether a program runs on L: `` @[{0<.z.L};::;0b] ``. It can't be set: `.z.L:x` raises `'domain`, as for every one-letter `.z` name but `.z.K` and the hooks | `1f` |
| `.z.o` | the system and word size: `l64` is Linux, `m64` macOS | `` `l64 `` |
| `.z.arch` | the instructions that the program was built for: `avx512`, `avx2`, `arm` or `scalar` | `` `avx512 `` |
| `.z.u` | the user; while a client's message runs, that client's user | `` `me `` |
| `.z.w` | the handle that the current message came in on; 0 at the console | `0i` |
| `.z.W` | the open IPC handles, each with the bytes that wait to be sent | `` (`s#`int$())!`long$() `` |
| `.z.H` | the open IPC handles, ascending | `` `s#`int$() `` |
| `.z.x` | the words of the command line that no flag took | `()` |
| `.z.r` | always `0b` | `0b` |
| `.z.X` | the whole command line, a list of strings | `("l";"a.q";"-q")` |
| `.z.q` | `1b` if L was started with `-q` | `1b` |
| `.z.e` | an empty dict, since L has no TLS | `()!()` |
| `.z.l` | an empty list | `()` |
| `.z.nw` | how many threads one operation may use; see below | `24` |
| `.z.fuse` | [the rules of fusion](#zfuse--the-fusion-rule-door): registers, switches and lists them | |
| `.z.ph` | answers an HTTP GET; assign your own function to replace the page that a browser gets | |
| `.z.profile`, `.z.tick`, `.z.tock` | old names of `.dbg.profile`, `.dbg.tick` and `.dbg.tock`; they will go away | |

**Threads.** `.z.nw` is the width of the kernels, the loops inside one operation. By default it is half
of the processors (at least 3 where there are 4 or more), but no more than the pool has threads. The pool
has one thread for each physical core that the process may use (on a Mac: each performance core), at most
48, and one less than the processors when it would take them all. `-s N` caps `.z.nw`; `L_NW=N` sets it
exactly and wins over `-s`. `\s` is another number: how many tasks a `peach` and a query over partitions
run at once. It starts as `-s`, or the size of the pool. To set `\s` while L runs doesn't move `.z.nw`.

**Reference counts.** `-16!x`, also `.Q.rc x`, counts who holds `x`. The number itself depends on how the
value was made, so only a change in it means anything. A single number or symbol has no count and reads
`0i`; an object that never goes away reads `0Wi`. Take two reads on two lines: a line can hold the value
itself.

<!-- lref:noexec -->
```q
b:1 2
-16!b               / 2 or 3
d:b
-16!b               / one more: d holds it too
```

These names don't exist in L and raise their name: `.z.pp` `.z.ac` `.z.wo` `.z.wc` `.z.ws` `.z.bm`
`.z.ex` `.z.ey` `.z.zd`.

### `.z.fuse` — the fusion rule door

A fusion rule replaces a piece of code by a faster one that answers the same, when L compiles it. `.z.fuse[pat;rep]`
registers a rule and answers its number. `.z.fuse[id;b]` switches a rule on or off and answers what it was, `0b` for a
rule that doesn't exist. `.z.fuse[]` is the table of the rules. A switch counts for code that is compiled after it. To register
the same rule again switches it on again. The same rule in two namespaces is two rules: switch it off in each. There can be
at most 256 rules in all.

```q
l>sq:{x*x}
l>id:.z.fuse[{sq x};{[x] (`fused;x*x)}]    / register: answers the rule id
l>id
0
l>f:{sq x}                                 / parsed after the rule: rewritten
l>f 3
`fused
9
l>.z.fuse[]                                / the live rule table
id pat      rep                hits active
------------------------------------------
0  "{sq x}" {[x] (`fused;x*x)} 1    1
l>.z.fuse[id;0b]                           / switch off: answers the previous state
1b
l>.z.fuse[id;0b]
0b
l>f 3                                      / f was compiled before the switch
`fused
9
l>g:{sq x}                                 / compiled after it: runs as written
l>g 3
9
l>.z.fuse[id;1b]                           / back on
0b
l>.z.fuse[id;0b]
1b
l>.z.fuse[{sq x};{[x] (`fused;x*x)}]       / the same rule again: its row re-armed
0
l>count .z.fuse[]                          / no new slot
1
l>exec active from .z.fuse[]
,1b
l>.z.fuse[99;0b]                           / no such rule
0b
l>.z.fuse[{x};{x};{x}]
'rank
l>.z.fuse[1;2]
'type
l>.z.fuse[1;{x}]                           / any other pair is a registration
'fuse
```

### The hooks

Assign a function to one of these names and L calls it. The last column is what a hook sees that prints
its arguments with `-3!`.

| hook | called | arguments | seen |
|---|---|---|---|
| `.z.pi` | with each line of the console, instead of running it | the line | `"2+3"` |
| `.z.pw` | when a client logs in; only `1b` lets it in | user; password | `` `me `` and `""` |
| `.z.po` | after a client connected | its handle | `7i` |
| `.z.pg` | with a client's synchronous message, instead of running it; the client gets its result | the message | `"2+3"` |
| `.z.ps` | with a client's asynchronous message, instead of running it | the message | `"hv::9"` |
| `.z.pc` | after a connection closed | its handle | `7i` |
| `.z.vs` | after a global was set | its name; the index, `()` for the whole value | `` `hv `` and `()` |
| `.z.ts` | at each step of the timer `\t` | the time, a timestamp | `2026.12.24D05:11:14.211000000` |
| `.z.exit` | when the process ends | the exit status | `0i` |

`.z.pw` and `.z.vs` take two arguments. With a `.z.pw` of one argument nobody can log in. To remove a hook, use
`\x .z.pg`.

### `.z.pd` — processes for `peach`

`.z.pd` names the processes that `peach` and `':` use when `-s` is negative: start with `l x.q -s -2`, or
type `\s -2`. It is a list of open IPC handles as ints with `u#`, or a function whose `.z.pd[]` answers
one. L reads it at each `peach`.

Errors in the list itself: undefined raises `.z.pd`, not a list of ints `'type`, without `u#` `'attr`, a
handle that isn't an open IPC handle `'domain`, and more than 128 handles `'limit`. With an empty list, or
one item to work on, `peach` runs as `each` in the main thread.

How it runs: each process has one request `(f;x i)` at a time and the next goes to whichever answers first.
The results come back in the order of the items. An error stops the rest: L waits for the requests that are
under way and raises the error of the first item that failed, with the text that `each` would give.

When a process dies, its item raises `'close` and isn't run again; `.z.pc` is called and the handle leaves
`.z.W`. If it died while idle, the next `peach` fails: with `'close`, or with `'domain` once L has closed the
handle. So drop a handle from `.z.pd` in `.z.pc`, and put `u#` on again. ^C closes the handles that have a
request under way and raises `'stop`.

Don't use these handles for other messages during a `peach`. A message that a process sends back meanwhile is
evaluated, as during any synchronous call; `.z.w"expr"` is answered. But a synchronous call by such a
message, on a handle whose item is under way, can take the wrong reply.

Only a `peach` that you write goes to these processes. Under a negative `-s` a query over partitions runs in
the main process, one partition after the other.

Handles over RDMA can stand in the same list. Two things differ: while L waits it also serves requests from
other RDMA clients, and a process that vanishes without closing its connection is noticed only after some
seconds.

## 5 `.Q` — the utility namespace

`.Q` has 170 members, in two tables. The first has those that are meant for your own programs.
The second has the parts that L runs queries over partitions with, and other pieces of its own. They are listed
so that you know what a name in a trace is; they can change in any release.

### Members for your programs

| member | what it does | example | result |
|---|---|---|---|
| `.Q.A` | the upper-case letters | `3#.Q.A` | `"ABC"` |
| `.Q.a` | the lower-case letters | `3#.Q.a` | `"abc"` |
| `.Q.n` | the digits | `.Q.n` | `"0123456789"` |
| `.Q.nA` | the digits, then the upper-case letters | `12#.Q.nA` | `"0123456789AB"` |
| `.Q.an` | the lower case, the upper case, `_`, then the digits | `-12#.Q.an` | `"Z_0123456789"` |
| `.Q.b6` | the 64 characters of base 64 | `-4#.Q.b6` | `"89+/"` |
| `.Q.res` | the 45 words that `.Q.id` avoids in column names | `count .Q.res` | `45` |
| `.Q.t` | the type characters, indexed by type number | `.Q.t 7 9 11` | `"jfs"` |
| `.Q.ty` | the type character of a value, upper case for an atom | `.Q.ty each (1;1 2)` | `"Jj"` |
| `.Q.twv` | the bytes of one item, by type number | `.Q.twv 1 6 7` | `1 4 8` |
| `.Q.addmonths` | add months to a date; a day that the month lacks runs into the next one | `.Q.addmonths[2024.01.31;1]` | `2024.03.02` |
| `.Q.f` | a number as text with x decimals | `.Q.f[2;3.14159]` | `"3.14"` |
| `.Q.fmt` | `.Q.fmt[width;decimals;x]`: a number as text, on the right of a field; stars if it doesn't fit | `.Q.fmt[8;2;3.14159]` | `"    3.14"` |
| `.Q.fixed` | floats as text with p decimals, `(p;x)` with p an int (`-27!`) | `.Q.fixed(2i;3.14159 2)` | `"3.14" / "2.00"` |
| `.Q.s` | the text that the console prints for a value | `.Q.s 1 2` | `"1 2\n"` |
| `.Q.s1` | the text of a value on one line, not cut (`-3!`) | `.Q.s1 (1 2;"ab")` | `"(1 2;\"ab\")"` |
| `.Q.id` | a name without the characters that a name can't have; of a table, its column names, where a repeated or reserved one gets a `1` too | `` .Q.id `$"a-b!c" `` | `` `abc `` |
| `.Q.dd` | join a path and a name | `` .Q.dd[`:db;`t] `` | `` `:db/t `` |
| `.Q.opt` | command-line words as a dict from `-name` to its words | `.Q.opt ("-p";"5000";"-x";"a";"b")` | `p\| ,"5000" / x\| "ab"` |
| `.Q.def` | what `.Q.opt` gives over a dict of defaults, each value cast to its default's type | `` .Q.def[`a`b!1 2;.Q.opt("-a";enlist"5")] `` | `a\| 5 / b\| 2` |
| `.Q.btoa` | a string, bytes or booleans as base 64 (`-32!`); anything else is `'type` | `.Q.btoa"hello"` | `"aGVsbG8="` |
| `.Q.atob` | base 64 to its bytes (`-44!`); a text that is no base 64 is `'domain` | `.Q.atob"aGVsbG8="` | `0x68656c6c6f` |
| `.Q.j10` | 10 characters of base 64 as a long | `.Q.j10"AAAAAAAAAB"` | `1` |
| `.Q.x10` | a long as 10 characters of base 64 | `.Q.x10 1` | `"AAAAAAAAAB"` |
| `.Q.j12` | 12 digits and upper-case letters as a long | `.Q.j12"00000000000Z"` | `35` |
| `.Q.x12` | a long as 12 digits and upper-case letters | `.Q.x12 35` | `"00000000000Z"` |
| `.Q.csvq` | quote a field for CSV, or `(delimiter;fields)` (`-14!`) | `.Q.csvq"a,b"` | `"\"a,b\""` |
| `.Q.ser` | a value as the bytes that go over the wire (`-8!`) | `.Q.ser 1b` | `0x010000000a000000ff01` |
| `.Q.deser` | the bytes of `.Q.ser` as a value again (`-9!`) | `.Q.deser .Q.ser 1 2` | `1 2` |
| `.Q.fu` | apply f to the distinct items of x only | `.Q.fu[{x*2};1 1 2]` | `2 2 4` |
| `.Q.fc` | apply f to shares of x in parallel and join the answers; f must map a share to its own part of the answer | `.Q.fc[{x*2};1 2 3]` | `2 4 6` |
| `.Q.ft` | apply a function of a table to a keyed table and set the key again | `.Q.ft[{update v:2*v from x};([k:1 2]v:3 4)]` | `k\| v / -\| - / 1\| 6 / 2\| 8` |
| `.Q.sx` | `.Q.ft` that also takes the name of a table and changes that table; the joins use it | `` {tq::([]a:1 2);.Q.sx[{x,x};`tq];count tq}[] `` | `4` |
| `.Q.ff` | x with the columns of y that it lacks, as nulls | `.Q.ff[([]a:1 2);([]b:1#0)]` | `a b / --- / 1   / 2` |
| `.Q.fl` | y with x's items where y has nulls; goes into dicts and tables | `.Q.fl[([]a:1 2);([]a:0N 8)]` | `a / - / 1 / 8` |
| `.Q.qt` | `1b` for a table, keyed or not | `.Q.qt ([]a:1 2)` | `1b` |
| `.Q.qp` | `1b` for a partitioned table, `0b` for a splayed one, `0` for anything else | `.Q.qp ([]a:1 2)` | `0` |
| `.Q.v` | the value of a name or a splayed path; anything else as it is | ``{vq::42;.Q.v`vq}[]`` | `42` |
| `.Q.V` | the columns of a table as a dict; of a partitioned table, those of its last partition, with all partitions as the first | `.Q.V ([]a:1 2;b:3 4)` | `a\| 1 2 / b\| 3 4` |
| `.Q.nct` | the names, columns and types of a table by its name, or of all tables for `` ` `` | `` {nq::([]a:1 2);.Q.nct`nq}[] `` | `n  c t / ------ / nq a 7` |
| `.Q.fk` | the table that a foreign key points at, or `` ` `` | `` {`kq set ([a:1 2]b:3 4);.Q.fk `kq$1 2}[] `` | `` `kq `` |
| `.Q.nn` | the number of items that aren't null | `.Q.nn 1 0N 3` | `2` |
| `.Q.mn` | by type number, the largest value of a type: what `min` of nothing answers | `.Q.mn 6 7` | `0Wi / 0W` |
| `.Q.mx` | by type number, the smallest value of a type: what `max` of nothing answers | `.Q.mx 6 7` | `-0Wi / -0W` |
| `.Q.trp` | `.Q.trp[f;x;h]`: apply f to x; an error calls h with its text and the trace, a list of frames, innermost first, each `(function;word;names;values)` | `` .Q.trp[{x+`a};1;{[e;t]e,": ",string count t}] `` | `"type: 1"` |
| `.Q.sbt` | a trace as text, one frame a line: its number, function, file, line and column, and source | `.Q.sbt ()` | `""` |
| `.Q.bt` | print the stack at the place where it is called, as `.Q.sbt` does | | |
| `.Q.gc` | give the large free blocks back to the system; answers their bytes, [see below](#qgc-and--w) | `.Q.gc[]` | `0` |
| `.Q.w` | memory in use as a dict: used, heap, peak, wmax (the limit of `-w`), mmap, mphy (the machine's), syms and symw (the symbols and their bytes) | `key .Q.w[]` | `` `used`heap`peak`wmax`mmap`mphy`syms`symw `` |
| `.Q.rc` | [the reference count](#4-z--the-system-namespace) of a value (`-16!`) | `.Q.rc 1` | `0i` |
| `.Q.zip` | compress a value in memory; one that is compressed comes back as it is (`-18!`) | `1 2 3~.Q.zip 1 2 3` | `1b` |
| `.Q.comp` | of a value, or of a global by its name: is it compressed, its bytes as stored, its bytes uncompressed (`-17!`) | `` {cq::10+til 100000;.Q.comp`cq}[] `` | `1b / 32 / 800000` |
| `.Q.codec` | how a value, or a global by its name, is compressed: -2 not at all; 100 a constant or evenly spaced numbers, 101 one frame, 103 blocks; 110 and 111 masks; 120 to 122 keys (`-55!`) | `.Q.codec til 100` | `100i` |
| `.Q.zstat` | the compression facts of a file that another program compressed, as a dict; of L's own compressed vector its size, raw bytes and `algorithm` 100; an empty dict for any other file (`-21!`) | `` count .Q.zstat`:/etc/hosts `` | `0` |
| `.Q.replay` | replay a log, `` `:log ``, or its first n messages, ``(n;`:log)`` (`-11!`). It runs the messages and, in releases after 20261220, loads no file of a database | | |
| `.Q.replayf` | ``.Q.replayf`:log``: replay a log up to the first message that can't be read to its end, without an error: `(messages run;([]at;len))`, where the unread part begins and how long it is. A message that can be read but not decoded is an error | | |
| `.Q.defer` | defer the reply to this request with `(::)`; send it later with `(h;0b;value)`, or an error with `(h;1b;text)` (`-30!`) | | |
| `.Q.bcast` | `.Q.bcast(handles;msg)` sends a message to every handle, asynchronously. If one isn't an open IPC handle it raises `'domain` and sends nothing (`-25!`) | | |
| `.Q.hinfo` | the facts of an open IPC handle, a dict; of a list of handles, a table. [Its columns](#qhinfo) | | |
| `.Q.host` | an IP address, an int, to a host's name (`-12!`) | `.Q.host 2130706433i` | `` `localhost `` |
| `.Q.addr` | a host's name to its IP address (`-13!`) | `` .Q.addr`localhost `` | `2130706433i` |
| `.Q.hg` | an HTTP GET, `.Q.hg url` with a string or a `` `:http://.. `` symbol; answers the reply's body. No TLS: an `https` url raises `'https`. No chunked replies and no `user:pass@` in the url. A reply that doesn't say its length is cut at the first read | | |
| `.Q.hp` | an HTTP POST, `.Q.hp[url;type;body]`; answers the reply's body, with the limits of `.Q.hg` | | |
| `.Q.en` | `.Q.en[dir;t]`: add the new symbols of t to the file `sym` in dir. The columns stay symbols | | |
| `.Q.ens` | `.Q.ens[dir;t;name]`: `.Q.en` with a file of another name | | |
| `.Q.par` | `.Q.par[dir;part;t]`: the path of one partition of a table | `` .Q.par[`:db;2024.01.01;`t] `` | `` `:db/2024.01.01/t `` |
| `.Q.dpft` | `.Q.dpft[dir;part;field;name]`: save a table as a partition, sorted by a field, with `` `p# `` on it | | |
| `.Q.dpfts` | `.Q.dpft` with the name of a sym file at the end, which isn't used: L's symbol columns hold their own names | | |
| `.Q.dpt` | `.Q.dpt[dir;part;name]`: save a table as a partition as it is | | |
| `.Q.hdpf` | `.Q.hdpf[h;dir;part;field]`: save every table with `.Q.dpft`, empty them, and tell the process on handle h to load the database again | | |
| `.Q.dsftg` | `.Q.dsftg[(dir;part;table);(file;offset;length);names;(types;widths);g]`: load a file of records of fixed width into a partition, in pieces | | |
| `.Q.M` | the most records that `.Q.dsftg` loads; `0W` is all | `.Q.M` | `0W` |
| `.Q.fs` | `.Q.fs[f;file]`: give a text file to f in pieces, each a list of lines. [How it cuts](#qfs) | | |
| `.Q.fsn` | `.Q.fsn[f;file;n]`: `.Q.fs` with the size of a piece in bytes; `.Q.fs` itself takes 131000 | | |
| `.Q.xs` | `.Q.xs[d;names;t]`: sort a table by columns, descending if d is `1b`; a table on disk, `` `:dir/t ``, is sorted in place. `xasc` and `xdesc` use it | `` .Q.xs[1b;1#`a;([]a:1 2)] `` | `a / - / 2 / 1` |
| `.Q.chk` | write an empty table wherever a partition of a database lacks one | | |
| `.Q.pt` | the names of the partitioned tables; `()` before a database is loaded | `count .Q.pt` | `0` |
| `.Q.cn` | the number of rows of a partitioned table, for each partition | | |
| `.Q.pcnt` | the number of rows of a partitioned table | | |
| `.Q.ind` | `.Q.ind[t;i]`: rows of a partitioned table by their number over all partitions | | |
| `.Q.view` | `.Q.view dates`: show only these partitions; `.Q.view[]` shows all again | | |
| `.Q.bv` | read a table that some partitions lack as an empty one there. [How](#qbv) | | |
| `.Q.rewrite` | switched off in this release: it raises `'switched off in this release: it can lose data; see the release notes` and touches no file. [How to write such a table again](#a-mixed-format-hdb) | | |
| `.Q.fdo` | `` .Q.fdo`pq ``: load a plugin now, instead of at its first use. Its q file is looked for beside its library (`L_PQ_LIB`, `L_CH_LIB`), one folder up, and in `$LHOME/<arch>`, where `<arch>` is `.z.o` and `LHOME` is `$HOME/l` if unset; never beside your script or in the working folder. If there is none, the error says which file to load. A load that failed is tried again at the next use | | |
| `.Q.fdi` | the plugins for foreign tables, by the word that begins their handles, `` `:<word>:<rest> ``. [Its entries](#qfdi) | `key .Q.fdi` | `` `pq`ch `` |
| `.Q.fdm` | by a file's first four bytes, a function that `get` calls for such a file: it answers the value, or `(::)` to leave the file to L | `key .Q.fdm` | `` ,`PAR1 `` |

#### `.Q.hinfo`

| column | what it says |
|---|---|
| `p` | the protocol, `"q"` |
| `f` | `"t"` for TCP, `"u"` for a Unix socket |
| `z` | `0b`: messages aren't compressed |
| `n`, `m` | the messages and the bytes that wait to be sent |
| `t` | how the data goes: `` `tcp ``, `` `uds ``, `` `shm `` or `` `rdma `` |
| `o` | `1b` if this end opened the connection |
| `a`, `b` | the peer's address and port |
| `u` | the peer's user; `` ` `` at the end that opened it |
| `c` | the options of the link, added up: 2 verbatim, 4 native, 8 ring, 64 long messages |

A handle that isn't an open IPC handle raises `'domain`. `-38!h` answers the first five columns.

#### `.Q.fs`

A piece ends at the last line end that isn't inside quotes, so a quoted CSV field never goes over two pieces. If it holds a
line end, it is still two lines of its piece. In a piece
without a `"`, each line loses the CR before its line end. In a piece with one, every CR stays, since it can belong to a
field. A byte order mark at the start of the file isn't passed on. A record that is longer than the piece
raises `'fs`: use `.Q.fsn` with a larger one.

#### `.Q.bv`

After `\l` of a database in which some partitions lack a table, call `.Q.bv[]`. It lists the tables of every
partition in `.Q.pt` and reads a missing one as an empty table with the right columns, but without attributes.
The columns come from the last partition that has the table; ``.Q.bv` `` takes the first.

It makes `.Q.vt`, which partitions lack which table, and `.Q.vp`, the empty tables. Call it again after
`.Q.view`. A later `\l` of a partitioned database runs it again with the same argument, for the new
database; if that fails, say on a damaged `.d`, the load completes with the earlier `.Q.vt` and `.Q.vp`:
repair the table and load again.

#### `.Q.fdi`

An entry is a list of six functions `(get;count;column;materialise;select;meta)`; a seventh, for `select[n;<c]`,
is optional. A plugin that isn't loaded yet has its name as its entry, as `pq` and `ch` have at the start.
The first use of a name such as `.pq.read` or `.ch.read`, or of a `` `:pq: `` or `` `:ch: `` handle, loads
it. An entry that is too short, or holds something that isn't a function, raises `'fdi`. A write through such a
handle raises `'fdi-write`.

A host that is called `pq` or `ch` can still be reached with `hopen`, or by its full name or address. A one-shot
`` `:ch:5000 "q" `` raises `'type`, since that is a plugin's handle.

### Members that L itself uses

| member | what it is |
|---|---|
| `.Q.k` | the version of the library that defines `.q`, `.Q`, `.h` and `.j` |
| `.Q.hk` | what `-N!` calls for those that are written in q: `-21!` `-25!` `-29!` `-32!` `-38!` `-44!`; any other N raises `'type` |
| `.Q.hq` | the request that `.Q.hg` and `.Q.hp` build: `.Q.hq[method;url;type;body]` |
| `.Q.S` | the lines that the console prints: `.Q.S[(rows;columns);start;x]` |
| `.Q.s2` | the lines of a value before `.Q.S` cuts them to the console |
| `.Q.sw` | the first items of a long list, half as many as the HTTP display is wide: more never show |
| `.Q.tab` | pad rows of strings to one width a column and join them with blanks |
| `.Q.t0` | put a blank line and a rule before lines that are fewer than n: the key beside a value with a heading |
| `.Q.tx` | the type of a column as a number, negative for a list of vectors |
| `.Q.tt` | the types of a table's columns, by `.Q.tx` |
| `.Q.Vh` | `.Q.V` by heads: a column of a table on disk may come back as its first rows only, with the right type and attribute; `meta`, `fkeys` and `.Q.tt` read it |
| `.Q.Cf` | make an empty file for a nested column |
| `.Q.sp` | `':`, or `'` under a negative `-s`: how the partitions are gone through |
| `.Q.gb` | the search behind `aj` and `bin` of tables: the matching row for each row asked for |
| `.Q.wsb` | `[c;y]`: the bounds of `where c in y` on an ascending column, `(c binr y;1+c bin y)` for the distinct members of y, ascending |
| `.Q.ajf0` | `[f;g;keys;left;right]`: the as-of join behind `aj`, `aj0`, `ajf` and `ajf0`; f=1 fills, g=0 takes the right table's join column |
| `.Q.ww` | the window join behind `wj` and `wj1` |
| `.Q.uj` | the union join behind `uj` and `ujf`; its first argument is `lj` or `ljf` |
| `.Q.ucb` | `[t;w;b;a;f]`: `update` and `delete` on a table |
| `.Q.ucv` | `[x;i;y;r;h]`: the columns that an `update` writes into one half of a keyed table |
| `.Q.l` | load the directory of a database: what `\l dir` calls |
| `.Q.L` | read `par.txt` and the partitions' names and set `.Q.PV`, `.Q.PD` and `.Q.pf` |
| `.Q.pk` | the kind of a partition's name by its length: 0 a date, 1 a month, 2 a year, 3 another number |
| `.Q.px` | a partition's name, a string, as a date, a month or a long |
| `.Q.po` | `1b` if a symbol can name a partition: not `` ` ``, `` `html `` or `` `par.txt ``, not like `"*$"`, `".*"` or `"*/*"`, and a name that begins with a digit only if it reads as a date, month or number and prints the same. `.Q.par` raises `'part` for any other |
| `.Q.pw` | `1b` for a directory without a `.d` that has a subdirectory with one: a partition named by a symbol |
| `.Q.pp` | the pairs of directory and value of the partitions in a list |
| `.Q.d0` | the directory of the last partition |
| `.Q.p0` | read columns of one partition: `.Q.p1` before `.Q.bv` ran |
| `.Q.p1` | read columns of one partition for a query; after `.Q.bv` an empty table where the partition lacks it |
| `.Q.p2` | run a query on one partition |
| `.Q.p` | run a query on each of some partitions |
| `.Q.ps` | where a query over a partitioned table begins |
| `.Q.cx` | the row counts of the partitions, read when first asked for and kept |
| `.Q.fp` | put the partition's column before the rows of one partition |
| `.Q.foo` | run the queries of the partitions and join their results |
| `.Q.a0` | the aggregates that a partition can answer as they are |
| `.Q.a1` | the aggregates that are rewritten first: `avg wavg var dev cov cor svar sdev scov` |
| `.Q.a2` | the rules that rewrite the aggregates of `.Q.a1` |
| `.Q.as` | the state of an `avg` in one partition: the exact sum in three words, and the number of items that aren't null |
| `.Q.aw` | one word of `.Q.as` |
| `.Q.afn` | the average from the added states |
| `.Q.nf` | `[x;y]`: x as floats, zero where y is null: the weights of a `wavg` |
| `.Q.qb` | `1b` for a leaf of a parse tree: a name, an atom or a quoted constant |
| `.Q.qd` | `1b` for `count distinct` of something |
| `.Q.xy` | the name of an expression's column in a partition's result: its place, as a symbol |
| `.Q.IN` | `1b` if x is a function and y holds it |
| `.Q.qk` | `1b` for the first rows of a sorted column, such as `5 sublist desc px` |
| `.Q.qs` | the functions `sublist`, `desc` and `asc`, by which `.Q.qk` knows the first rows of a sorted column |
| `.Q.qa` | `1b` if an expression holds an aggregate or the first rows of a sorted column |
| `.Q.qn` | `1b` if an expression holds an aggregate, also inside the first rows of a sorted column |
| `.Q.qe` | whether a clause has the form that `.Q.ps` takes: a dict, or nothing |
| `.Q.pun` | whether an expression works row by row, so that the partitions' rows can be joined |
| `.Q.pml` | whether an argument of `cov`, `cor` or `scov` works row by row, so that the partitions' rows can be joined |
| `.Q.pfa` | `[c;x]`: whether every column in an expression stands under an aggregate |
| `.Q.rw` | the operators that work row by row |
| `.Q.nc` | whether a query has to run in memory over all partitions at once |
| `.Q.N3` | the queries that `.Q.nc` found not to need that |
| `.Q.x1` | rewrite aggregates: what each partition computes |
| `.Q.x0` | rewrite aggregates: into those that can be added up |
| `.Q.x2` | rewrite aggregates: what is computed from the partitions' results |
| `.Q.ua` | `[x;q;t]`: `.Q.x1`, `.Q.x0` and `.Q.x2` for the distinct aggregates of a query |
| `.Q.c24` | the total of a column of 4-byte items, added as 8 bytes, as its own type again; a total that is too large for a temporal type is its infinity |
| `.Q.w4` | by type, how `sum` and `avg` over partitions widen a column of 4-byte items: a real to float, an int or a temporal type to long |
| `.Q.zf` | the states of the partitions as columns, empty if no partition had a row |
| `.Q.mh` | the aggregate that joins the partitions' results: `sum` for a count or a sum, else the aggregate itself |
| `.Q.ms` | the state of a `var`, `dev`, `cov` or `cor` as columns, one for each word |
| `.Q.mph` | how much data a query needs before the partitions' groups are merged in one pass; 0 always does |
| `.Q.pgf` | a grouped sum or count over the partitions in one pass |
| `.Q.pmg` | a grouped query over the partitions whose groups are merged at the end |
| `.Q.pfk` | the number by which `.Q.pmg` knows an aggregate |
| `.Q.fo` | the aggregates that `.Q.pmg` can merge: `sum min max first last` |
| `.Q.mo` | the functions that can be applied after the merge of `.Q.pmg` |
| `.Q.pl` | `1b` if an expression is one of `.Q.fo`, or `raze`, of one column |
| `.Q.pm` | whether an expression can be answered after the merge of `.Q.pmg` |
| `.Q.ev` | answer an expression that `.Q.pm` allows from the merged columns |
| `.Q.sf` | `1b` if every column of a table is a simple list |
| `.Q.no` | an expression with every column replaced by an empty one: the answer when no partition has a row |
| `.Q.hpv` | `[h;v;x]`: `1b` if the name x is the partition's column h or a part of it, such as `date.month` |
| `.Q.ql` | the names in a parse tree |
| `.Q.rn` | the names that a parse tree may read as columns, `d` for `d.month` too |
| `.Q.cr` | `[c;x]`: those of the columns c that a parse tree may read |
| `.Q.lw` | rewrite a grouped query that follows a link between tables |
| `.Q.iz` | rename the row number `i` in a parse tree, for `.Q.lw` |

After `\l` of a partitioned database `.Q` has eight more: `D` (the partitions in each directory of
`par.txt`), `PV` (all partitions), `PD` (their directories), `pf` (the name of the partition's column, such as
`` `date ``), `pv` and `pd` (those that `.Q.view` shows), `pn` (the tables' row counts) and
`u`. `vt`, `vp` and `bm` exist once `.Q.bv` has run.

These don't exist and raise their name: `.Q.trpd` `.Q.dpfgs` `.Q.dpfs` `.Q.hgs` `.Q.hps` `.Q.gz` `.Q.lo` `.Q.ld`
`.Q.li` `.Q.ll` `.Q.lu` `.Q.sha1` `.Q.ts` `.Q.prf0` `.Q.fqk` `.Q.fps` `.Q.fpn` `.Q.Xf`.

### A mixed-format HDB

A database can hold partitions in an older format, written by another program, beside those that L writes. L tells
them apart by each column file's header, so `\l`, `select`, `.Q.par` and `.Q.chk` work on both. Old here means: a file whose first
bytes are `0xfe20` or `0xfd20`, one that such a program compressed, or an enumeration that it wrote.

- `.Q.dpft`, `.Q.dpt` and `` `:db/date/t/ set `` add new partitions in L's format and leave the old ones alone. L's symbol
  columns hold their own names, so `.Q.dpft` doesn't enumerate.
- `.Q.en` and `` `:db/sym?x `` add only the missing names, at the end of the common `sym` file. `` .[`:db/sym;();,;x] `` and
  `h x` on that file append x as it is, a name that is there already too. What was in the file stays as it was, so the old partitions stay
  valid. A damaged `sym` file takes nothing and raises `'parse`.
- An old file is never changed in place. `upsert` and `insert` into its partition, an amend, an attribute, and `h x` on
  the file raise `'<path>: foreign layout (read-only): rewrite it, see the manual` with the first such column, and write
  nothing.
- `set` or `.Q.dpft` of that partition replaces it with files in L's format.
- `.Q.rewrite` is switched off in this release. It raises
  `'switched off in this release: it can lose data; see the release notes` and touches no file. Write such a table again
  by hand, as below.
- A nested column whose `#` file alone was compressed by another program can't be read or appended to.
- An append to a compressed symbol column writes the whole column again. `h x` on a plain one appends.

#### Make an old table L's own

Then it takes appends. Nothing else may read or write the database meanwhile. Load the database first, since its symbol
columns are numbers into its `sym`. Make a copy, with the `sym` file, in an empty folder: a write that is cut off leaves a table that is
part old and part new.

<!-- lref:noexec -->
```q
l>\l /data/db
l>p:.Q.par[`:.;2024.01.01;`tr]
l>system"cp -RL '",(1_string p),"' sym /backup/"
l>md5"c"$-8!?[get p;();0b;()]
l>(` sv p,`)set ?[get p;();0b;()]
```

`.Q.par` finds the day in a directory of `par.txt` too. For a splayed table in the root of the database, write
`` p:`:tr ``. Then start L again and ask the same table for its sum:

<!-- lref:noexec -->
```q
l>\l /data/db
l>p:.Q.par[`:.;2024.01.01;`tr]
l>md5"c"$-8!?[get p;();0b;()]
```

The two sums must be the same; then the copy can go. If they aren't, put the copy back. (`p set get p` can raise `'splay`,
since `get` maps the files.)

#### Check the symbol columns that release 20260802 wrote

Many symbol columns that release 20260802 appended to, or gave `` `u# ``, are read here with 6 or more rows too many and
with other symbols, without an error. The files themselves are whole. `select from t` says `'length`, but a query on fewer columns
answers wrong symbols. To find such columns, compare the row counts within each table, here a splayed one and one by date:

<!-- lref:noexec -->
```q
l>\l /data/db
l>n:{c!@[{count get x};;`$]each` sv'x,'c:get` sv x,`.d}
l>n`:ref
time| 12
sym | 18
px  | 12
l>date where 1<{count distinct value n x}each .Q.par[`:.;;`trade]each date
2026.07.01 2026.07.03
```

A symbol column with more rows than the others is such a one. Don't write it again with this release: that keeps the wrong rows
for good. Start release 20260802 with nothing else using the database, and write the column there as plain symbols, but only if
its count is right there:

<!-- lref:noexec -->
```q
l>\l /data/db
l>f:`:ref/sym
l>(count get f)=count get`:ref/px
1b
l>f set value get f
`:ref/sym
```

This release reads that right. Then set the column's attribute again, if it had one. If the counts differ there too, or you no longer have
that release, leave the file as it is and ask for help. From release 20260812 on an append is right.

- A symbol column of 64 rows or more that release 20260802 appended to can say `'parse`, in that release too. Its rows are
  still in the file: ask for help before you load that data again.
- A column of floats of 64 rows or more that release 20260802 stored compressed can say `'parse` here; the check above then
  shows `` `parse `` for it. Its values are whole. In release 20260802 write them to a new file in pieces of 63 rows, which it doesn't
  compress, and put that file in the column's place if the two are equal:

<!-- lref:noexec -->
```q
l>\l /data/db
l>v:get`:big/vwap
l>g:`:big/vwap_new
l>g set 0#0f
`:big/vwap_new
l>{.[g;();,;x]}each 63 cut v;
l>(-8!`#v)~-8!`#get g
1b
l>\mv big/vwap_new big/vwap
```

#### An example

A database with three days in an older format gets a fourth. The errors are shown without the time that L
puts before them.

<!-- lref:noexec -->
```q
l>tr:([]sym:`AAPL`NEWA;px:1.5 2.5;size:10 20;tm:09:30:00.000 09:31:00.000;ex:`N`N;seq:0 1;uid:7 8;note:("ab";"cd");tags:(enlist`red;`blu`grn))
l>.Q.dpft[`:.;2024.01.04;`sym;`tr]
`tr

l>\l .
l>.Q.pv
2024.01.01 2024.01.02 2024.01.03 2024.01.04

l>select n:count i,sum size by date from tr where date>=2024.01.03
date      | n   size 
----------| ---------
2024.01.03| 120 64270
2024.01.04| 2   30   

l>select date,sym,px,note,tags from tr where sym=`NEWA
date       sym  px  note tags   
--------------------------------
2024.01.04 NEWA 2.5 "cd" blu grn

l>s0:read1`:sym
l>.Q.en[`:.;([]sym:`ZNEW`AAPL)]
sym 
----
ZNEW
AAPL

l>8#read1`:sym
0xff010b0000000000

l>s0~(count s0)#read1`:sym
1b

l>-3#get`:sym
`blu`grn`ZNEW

l>b:read1`:2024.01.01/tr/size
l>`:2024.01.01/tr/ upsert ([]sym:enlist`AAPL;px:enlist 1f;size:enlist 1;tm:enlist 09:30:00.000;ex:enlist`N;seq:enlist 9;uid:enlist 9;note:enlist"x";tags:enlist enlist`red)
'2024.01.01/tr/sym: foreign layout (read-only): rewrite it, see the manual
l>.[`:2024.01.01/tr/size;();,;1 2 3]
'2024.01.01/tr/size: foreign layout (read-only): rewrite it, see the manual
l>h:hopen`:2024.01.01/tr/size
l>h 7 8
'/data/db/2024.01.01/tr/size: foreign layout (read-only): rewrite it, see the manual
l>hclose h
l>b~read1`:2024.01.01/tr/size
1b
```

## 6 The other namespaces

| namespace | members | what it is |
|---|---|---|
| `.q` | 154 | the functions that are [keywords](#1-keywords). `key .q` answers 155: the first is the empty name of the namespace itself |
| `.h` | 46 | the HTTP server and what writes text formats |
| `.j` | 21 | JSON |
| `.pq` | | [Parquet files](guides/Parquet.md), from the plugin: `.pq.read`, `.pq.write`, `.pq.stream`, `.pq.meta` and more. Not there before the first use of one of these names loads `pq.q` |
| `.ffi` | 1 | [a help for functions bound with `2:`](#ffi--c) |
| `.dbg` | | the debugger and the timers |
| `.m` | | doesn't exist |

### `.j` — JSON

| member | what it does | example | result |
|---|---|---|---|
| `.j.j` | a value as JSON. A null is `null`, `0w` is `inf`, and the infinity of an integer type is its largest number | `` .j.j `a`b!(1 0N;"xy") `` | `"{\"a\":[1,null],\"b\":\"xy\"}"` |
| `.j.k` | JSON as a value (also `-29!`): numbers become floats, keys symbols | `.j.k "{\"a\":[1,2]}"` | `a\| 1 2` |
| `.j.kf` | `.j.k` with your own function for the keys | `.j.kf[upper;"{\"a\":1}"]` | `,"A"\| 1` |

The others are pieces of these: `.j.e` (UTF-8 of a character's number), `.j.s` (quote), `.j.es` (escape and quote), `.j.n` and
`.j.jv` (a number, and a list of them), `.j.J` (by type, how an atom is written), `.j.q`, `.j.r` and `.j.D` (the quote,
the characters that need an escape and their escapes), `.j.st`, `.j.v`, `.j.w` and `.j.u` (what is inside quotes), `.j.d`
(split at commas), `.j.bd` (bad layout), `.j.cf` (one value), `.j.un` and `.j.rp` (read escapes).

### `.h` — HTTP and text formats

L answers an HTTP GET on its port. `/?expr` runs an expression and shows a page; `/x.csv?expr` and
`/x.jsn?expr` answer the result as CSV and as JSON. Write blanks and signs as `%20` and the like, as `.h.hu` does.

| member | what it does | example | result |
|---|---|---|---|
| `.h.val` | runs the text of each request: `value`, unless you assign another function to refuse or restrict requests | `.h.val "1+1"` | `2` |
| `.h.ev` | `.h.val` with errors caught: the value, or `` (`err;text) ``. Every request goes through it if you replace it | ``.h.ev "1+`a"`` | `` `err / "type" `` |
| `.h.iserr` | `1b` for an error that `.h.ev` caught. Your own is used only beside your own `.h.ev` | ``.h.iserr (`err;"type")`` | `1b` |
| `.h.ex` | the expression in a request's path, decoded | `.h.ex "x.csv?1%2b1"` | `"1+1"` |
| `.h.ext` | the extension in a request's path | `.h.ext "x.csv?1"` | `` `csv `` |
| `.h.rsp` | a response: `[status;ext;body]` | `` count .h.rsp["200 OK";`txt;"x"] `` | `84` |
| `.h.hn` | the same as `.h.rsp` | `` .h.hn["200 OK";`txt;"x"]~.h.rsp["200 OK";`txt;"x"] `` | `1b` |
| `.h.hy` | a response with status 200: `[ext;body]` | `` .h.hy[`txt;"x"]~.h.rsp["200 OK";`txt;"x"] `` | `1b` |
| `.h.he` | a response with status 400 and an error's text | `17#.h.he "bad"` | `"HTTP/1.1 400 Bad "` |
| `.h.hp` | a page that shows lines of text | ``.h.hp[("a";"b")]~.h.hy[`htm;.h.html .h.pre ("a";"b")]`` | `1b` |
| `.h.ok` | a response with status 200 and HTML | `` .h.ok["x"]~.h.hy[`htm;"x"] `` | `1b` |
| `.h.nf` | the response with status 404 | `22#.h.nf` | `"HTTP/1.1 404 Not Found"` |
| `.h.ty` | the MIME type of an extension; others are sent as `application/octet-stream` | `` .h.ty`csv `` | `"text/csv"` |
| `.h.tx` | the writers that `save` picks by extension | `key .h.tx` | `` `raw`csv`txt`tsv`json`xml`xls `` |
| `.h.xt` | the reader of `load`, `[ext;lines]`; it knows `json` | `` .h.xt[`json;enlist"[1,2]"] `` | `1 2` |
| `.h.cd` | a table as CSV lines | `.h.cd ([]a:1 2;b:3 4)` | `"a,b" / "1,3" / "2,4"` |
| `.h.td` | a table as lines with tabs | `.h.td ([]a:1 2;b:3 4)` | `"a\tb" / "1\t3" / "2\t4"` |
| `.h.xd` | a table as XML lines | `.h.xd ([]a:1 2)` | `"<R>" / "<r><a>1</a></r>" / "<r><a>2</a></r>" / "</R>"` |
| `.h.ed` | a table as a spreadsheet of one sheet, SpreadsheetML in two lines | `count .h.ed ([]a:1 2)` | `2` |
| `.h.edsn` | a dict of tables as a spreadsheet with a sheet for each, SpreadsheetML in two lines | `` count .h.edsn `p`q!(([]a:1 2);([]b:1 2)) `` | `2` |
| `.h.eb`, `.h.es`, `.h.ec` | pieces of a spreadsheet: `.h.eb` the workbook, `.h.es` a sheet, `.h.ec` a cell | `.h.ec 1` | `"<Cell><Data ss:Type=\"Number\">1</Data></Cell>"` |
| `.h.iso8601` | a time as a spreadsheet file writes it | `.h.iso8601 2024.01.01D00` | `"2024-01-01T00:00:00.000000000"` |
| `.h.tbl` | any value as a table | `.h.tbl 1 2` | `x / - / 1 / 2` |
| `.h.esc` | escape `& < > "` for HTML | `.h.esc "a<b"` | `"a&lt;b"` |
| `.h.xs` | escape `& < >` for XML | `.h.xs "a<b"` | `"a&lt;b"` |
| `.h.hu` | encode a text for a URL: all but letters, digits and ``_-.!$'()*+,`` | `.h.hu "a b"` | `"a%20b"` |
| `.h.uh` | decode a text that `.h.hu` encoded | `.h.uh "a%20b"` | `"a b"` |
| `.h.hug` | `[keep;text]`: encode all but the characters in keep | `.h.hug["ab";"abc"]` | `"ab%63"` |
| `.h.htc` | `[tag;text]`: an element. `.h.tg` is the same with a string as the tag | `` .h.htc[`b;"x"] `` | `"<b>x</b>"` |
| `.h.hta` | `[tag;dict]`: an opening tag with attributes, escaped. `.h.at` writes the attributes alone | `` .h.hta[`a;(1#`href)!enlist"x"] `` | `"<a href=\"x\">"` |
| `.h.htac` | `[tag;dict;text]`: an element with attributes. `.h.ta` takes a string as the tag | `` .h.htac[`a;(1#`href)!enlist"x";"y"] `` | `"<a href=\"x\">y</a>"` |
| `.h.cls` | the attribute `class` as a dict for `.h.hta` | `.h.cls "a"` | `class\| a` |
| `.h.pre` | lines as a `pre` element | `.h.pre ("a";"b")` | `"<pre>a\nb\n</pre>"` |
| `.h.html` | a text as a whole page | `.h.html "x"` | `"<html><body>x</body></html>"` |
| `.h.k2h` | a value as the console prints it, as a `pre` element | `.h.k2h 1 2` | `"<pre>1 2</pre>"` |

The page that a browser gets is built from `.h.home`, `.h.css`, `.h.sb` and `.h.sbs` (the lists of tables and
variables at its side), `.h.navl` (a list of links) and `.h.fm` (the line to type in).

### `.dbg` — timers and breakpoints

The timers, and the probe `mark` that a tracer sees ([L's probes](guides/Tracing.md)):

| name | what it does | example | result |
|---|---|---|---|
| `.dbg.tick` | start a timer by its name | ``.dbg.tick`n`` | `1b` |
| `.dbg.tock` | stop the timer that `.dbg.tick` started | ``{.dbg.tick`n;.dbg.tock`n}[]`` | `1b` |
| `.dbg.profile` | the table of the timers, in microseconds; `.dbg.profile 0` answers it and clears them | `cols .dbg.profile[]` | `` `name`total`calls`tmax`tmin`tavg`tdev`tmed`p90`p95`p99 `` |
| `.dbg.probe` | fire the probe `mark` for a tracer and answer the second argument | ``.dbg.probe[`n;42]`` | `42` |

The debugger. A program can set breakpoints and look at itself; at a stop you type commands instead, which
[the debugger's guide](../dbg/README.md) lists with their output. The rows marked "at a stop" show what they answer
in the SDK's example `dbg/vscode/examples/fills.q`, stopped in the function `cost` at the second fill:

| name | what it does | example | result |
|---|---|---|---|
| `.dbg.break` | set a breakpoint and answer its number. The place is a function, `"file.q:12"`, or a dict with `` `at`` and any of `` `if`` (a condition), `` `hit`` (stop from this hit on) and `` `log`` (print this text, don't stop) | ``{bq::{x+1};.dbg.break`bq}[]`` | `1` |
| `.dbg.log` | `.dbg.log[place;text]`: a breakpoint that prints the text, each `{..}` in it replaced by its value, and doesn't stop; answers its number | ``{bq::{x+1};.dbg.log[`bq;"x is {x}"]}[]`` | `1` |
| `.dbg.info` | `` .dbg.info`break ``, `` .dbg.info`watch `` or `` .dbg.info`display ``: what is set, as a table. A watch on a local isn't in it | ``{wq::1;.dbg.watch`wq;.dbg.info`watch}[]`` | `name / ---- / wq` |
| `.dbg.disable` | switch a breakpoint off by its number, or all with `::` | ``{bq::{x+1};.dbg.break`bq;.dbg.disable 1;exec first en from .dbg.info`break}[]`` | `0b` |
| `.dbg.enable` | switch a breakpoint on again by its number, or all with `::` | ``{bq::{x+1};.dbg.break`bq;.dbg.disable 1;.dbg.enable 1;exec first en from .dbg.info`break}[]`` | `1b` |
| `.dbg.delete` | remove a breakpoint by its number, or all with `::` | ``{bq::{x+1};.dbg.break`bq;.dbg.delete 1;count .dbg.info`break}[]`` | `0` |
| `.dbg.watch` | stop when a name is set: `name` for a global, `(frame;name)` for a local; `::` ends all | ``{wq::1;.dbg.watch`wq;count .dbg.info`watch}[]`` | `1` |
| `.dbg.wait` | `.dbg.wait[]`: hold the program here until someone at the console or in an editor goes on. Without a debug port it does nothing where there is no terminal, or with `-q` on one | `.dbg.wait[]` | |
| `.dbg.listen` | open the debug port from a program: a port, for this machine only, or `"address:port"`; answers the port. Whoever reaches it can run any code | `.dbg.listen 4711` | `4711i` |
| `.dbg.hook` | L's own stop. A host that embeds L sets `.z.dbg:.dbg.hook` and `\e 1` to stop at errors | | |
| `.dbg.status` | `.dbg.status[]`: a dict: `\e`, how many stops are open, the frame that is selected, why L stopped, the script files, and the number of breakpoints | `key .dbg.status[]` | `` `e`depth`frame`reason`files`bps `` |
| `.dbg.stack` | `.dbg.stack[]`: at a stop, the calls as a table, the innermost first | `exec name from .dbg.stack[]` | `` `cost`day`script `` |
| `.dbg.locals` | `.dbg.locals[n]`: at a stop, the parameters and variables of call n; 0 is the innermost. `()` is one that has no value yet | ``.dbg.locals[0]`n`` | `50` |
| `.dbg.eval` | `.dbg.eval[n;text]`: at a stop, run L in call n | `.dbg.eval[1;"count t"]` | `2` |
| `.dbg.display` | `.dbg.display[text]`: show an expression at each stop from now on; answers its number | `.dbg.display "px*n"` | `1` |
| `.dbg.next` | `.dbg.next[]`: at a stop, run this statement, with what it calls | | |
| `.dbg.step` | `.dbg.step[]`: at a stop, go into the function that this statement calls | | |
| `.dbg.finish` | `.dbg.finish[]`: at a stop, run until this function returns | | |
| `.dbg.continue` | `.dbg.continue[]`: at a stop, run to the next one | | |
| `.dbg.save` | `.dbg.save[path]`: at a stop, keep it in a file; answers the file's name | `.dbg.save "stop"` | `` `:stop `` |
| `.dbg.open` | `.dbg.open[path]`: look at a stop that was saved, in any L: `.dbg.stack` and `.dbg.locals` then answer from it. `.dbg.open[::]` goes back | `count .dbg.open "stop"` | `3` |
| `.dbg.snap` | `.dbg.snap[]`: the state of L as a dict: its version and build, memory, threads, the last error with its calls, and the globals with their sizes | `key .dbg.snap[]` | `` `ver`date`os`exe`bid`w`threads`trace`globals `` |
| `.dbg.core` | `.dbg.core[dir]`: write that state into a file, and beside it an image of the memory if the system allows one; L runs on. Answers the files' names. They hold your data | | |
| `.dbg.leak` | `.dbg.leak[f;n]`: run `f[]` n times, then print and answer by how much the memory grew. `unreachedBytes` is what nothing can reach any more, `globalBytes` has the globals that grew | ``.dbg.leak[{til 10};5]`unreachedBytes`` | `0` |

### `.ffi` — C

| name | what it does | example | result |
|---|---|---|---|
| `.ffi.sizeof` | the bytes of a C type by its letter, for functions bound with `2:` | `.ffi.sizeof"ijf"` | `4 8 8` |

## 7 Environment variables

L and its plugins read these. Set them before L starts.

| name | what it does | if unset |
|---|---|---|
| `L_NW` | the number of threads for the pool and for the kernels, exactly; no more than the processors that the process may use (Linux: the physical cores, macOS: the performance cores) and at most 48. `\s` starts with it if there is no `-s`. `L_NW=1` runs everything on one thread. It wins over `-s` | L chooses, see [`.z.nw`](#4-z--the-system-namespace) |
| `L_MMP` | `0`: don't advise the system about files that a query is going to read. Every answer is the same | on |
| `L_UDS` | `0`: keep `hopen` to the same machine on TCP, and don't listen on the machine's own socket (Linux `\0l.PORT`, macOS `/tmp/l.PORT`). Otherwise `hopen` to the same machine uses that socket if the listener runs as the same user | on |
| `L_NT` | `0`: log in with the plain protocol only, on either side (of a master and its replica: the master): no native messages, no ring, no RDMA. Otherwise two L processes agree on their own format after the login, which needs no conversion. Any other peer sees no difference | on |
| `L_RING` | the size of the ring of shared memory between two L processes on one machine, for each direction, as a power of 2, `12` to `30`; `0`: no ring, use the socket. The client's value counts, but a server's `0` refuses. A process with `-l` never uses a ring. A link takes up to twice this size of shared memory. Smaller rings cost a server a little more CPU for large replies. A reply of 32 MB or more stays in memory whole while any part of it is in use | `20`, 1 MB |
| `L_RDMA` | `0`: never use RDMA (RoCEv2) | used if both hosts have it |
| `L_RDMA_DEV` | the name of the RDMA device, for a host with several | the first active Ethernet port that can do it |
| `L_RDMA_GID` | the index in its GID table, for a network card with VLANs, which has one for each | the first RoCEv2 entry, IPv4 before others |
| `L_PQ_LIB` | the path of the [Parquet](guides/Parquet.md) plugin's library | looked for beside the plugin's q file, and that in `$LHOME/<arch>` |
| `L_CH_LIB` | the path of the ClickHouse plugin's library | as `L_PQ_LIB` |
| `L_SQL_LIB` | the path of the SQL plugin's library | as `L_PQ_LIB` |
| `L_PYTHON` | the Python interpreter that lPy opens inside L | the one that `p.q` is installed in, else that of `VIRTUAL_ENV`, else `python3` |
| `VIRTUAL_ENV` | the active Python environment, which lPy takes if `L_PYTHON` names none | |
| `L_PY_DIR` | the folder of lPy's own library, `lpy.so` | the one that its Python names |
| `LHOME` | L's own directory: plugins, `2:` with a plain name, and the console's history, `$LHOME/.l_history`. The history is kept only if `LHOME` is set and not empty: the last 512 lines. A missing directory is made, for you alone | `$HOME/l`, or the working folder; no history file |
| `HOME` | the place of `l/` if `LHOME` is unset | the working folder is used, without `l/` |
| `TERM` | the terminal. With `dumb` or `emacs` the console prints a prompt and reads a line, no more. Otherwise you can edit the line and go back in the history; such a line is cut at 4095 characters. A line from a pipe has no limit | the plain console |
| `NO_COLOR` | set to anything: no colours in the debugger's console | colours, if the terminal has them |
| `INSIDE_EMACS` | set by Emacs: the plain console, whatever `TERM` says | |
| `LINES` | the rows of a console on a terminal at the start (`\c`) | 25; with `-q` or without a terminal it is always 100 |
| `COLUMNS` | its columns | 80; with `-q` or without a terminal it is always 1000 |
| `QINIT` | a script to load at the start, by a name that ends in `.q` or `.k`; if it is missing, stderr says so and L starts. `/dev/null`: no script | `q.q`, if it is there |

### What `system` does with a shell command

`system` returns what the command line writes to its standard output, as a list of lines, whichever
command of the line wrote it: `system "echo a; echo b"` is `(,"a";,"b")`. Nothing of it goes to L's own output.
`last system "…"` keeps the last line only.

- **Errors.** If the line ends with a status other than 0, or by a signal, `system` raises `'os` and the text is
  lost. Add `; true` if the status doesn't matter. Standard error isn't captured, unless you join it:
  `system "cmd 2>&1"`.
- **Your own redirection loses.** `system "echo hi > f"` returns `,"hi"` and leaves `f` empty. Write files with L,
  or end the command with `; true`.
- **Background jobs.** What a job writes before the shell exits is captured. One that writes later is ended by
  `SIGPIPE`, so give it an output of its own: `system "cmd > log 2>&1 &"`.
- **The end of the line.** A `#` comment or a here-document at the end takes the capture with it. Put such a command
  in parentheses: `system "(cat <<EOF\n…\nEOF\n)"`. The same goes for a script that you source and that
  redirects descriptors of its own: `system "(true; . ./setup; cmd)"`.
- **Descriptors.** The capture uses one of the descriptors 3 to 9 that the line doesn't name beside `<` or `>`. A
  line that names all seven raises `'os` before anything runs. `ulimit -n` must be at least 11.
- **Signals.** The command runs with `SIGPIPE` as usual, so `system "yes | head -1"` returns `,,"y"`. It doesn't
  inherit the connections of L's clients.

`system` makes no file and doesn't read `TMPDIR`. L's own commands take their argument after any number of blanks:
`system "c  30 100"` is `system "c 30 100"`.

## 8 The command line, the system commands, and the release binary

### The script comes before the flags

```
l script.q -s 8
```

L takes the first word as the script if it doesn't begin with `-`. A script that comes after a flag, as in
`l -s 8 script.q`, is refused: L prints its name as an error and exits with status 1. Words that no
flag takes, such as `-date 2024.01.01`, are left in `.z.x` for `.Q.opt`.

A script that stops at an error ends L with status 1. If it runs to its end, L goes on as below.

### Flags

These take no value: `-q` (no banner and no prompt), `-b` (clients can only read, see [`reval`](#reval)) and `-Z`
(accepted, without effect).

| flag | value | what it does |
|---|---|---|
| `-p` | a port, or `host:port` | listen, see [below](#the-port); `0W` takes a free port, which `\p` tells |
| `-s` | a number, 0 or more, or negative | at most so many threads: for the kernels, and for `peach` and queries over partitions. `-s 0` and `-s 1` use one. While L runs, `\s` sets only the second: after `-s 8` and `\s 2` the kernels still use up to 8. Negative: `peach` uses the processes of [`.z.pd`](#zpd--processes-for-peach) |
| `-l` / `-L` | a name | keep a log of what clients change, and replay it at the start, see [below](#the-log) |
| `-r` | `:host:port` or a handle | follow another L as its copy |
| `-u` / `-U` | a password file | clients must log in; with `-u` they can't name files outside the server's folder, run shell commands or load libraries |
| `-c` | rows columns | the console's size |
| `-C` | rows columns | the size of what HTTP shows |
| `-t` | milliseconds | the timer that calls `.z.ts`; 0 is off, negative is `'domain` |
| `-T` | seconds | end a client's query that runs longer |
| `-w` | MB | the most memory; [free blocks that L keeps](#qgc-and--w) count too |
| `-W` | 0 to 6 | the first day of the week for `` `week$ ``; 2, Monday, by default |
| `-P` | 0 to 17 | how many digits are printed; 7 by default, 0 is as 17 |
| `-S` | a number | the seed of `?` |
| `-e` | 0, 1, or `address:port` | 1: stop in [the debugger](#dbg--timers-and-breakpoints) at an error, in a script, at the console or in a client's query; with `-q` on a terminal only while an editor is attached. A port, as `127.0.0.1:4711`, opens it for an editor: whoever reaches it can run any code |
| `-j` | 0 or 1 | 0: don't compile q functions to machine code |
| `-g` | 0 or 1 | 1: give freed large blocks back at once; 0: keep them until `.Q.gc` |
| `-o` | hours | the difference of local time to UTC; by default the system's |
| `-z` | 0 or 1 | how `"D"$` reads a date: 0 is `mm/dd/yyyy`, 1 is `dd/mm/yyyy` |

#### The port

With a host, a name or an address, L listens there alone: `-p 127.0.0.1:5000` takes no connection from another
machine, and `-p :5000` is the same. Without one, or with `0` or `0.0.0.0`, it listens on every interface. `\p host:port`
changes it while L runs; `\p` answers the port alone. An unknown host is refused with its name, and a
negative port is `'domain`. If `\p` is refused, L keeps listening as before.

`hopen` on the same machine uses the machine's own socket for that port, whatever the host. So run one server for each
port on a machine: with two on one port and different addresses, such an `hopen` reaches the one that started first.

#### The log

With `-l` L writes each message that changes something to a log, and replays the log at its start. `-L` also waits until
each one is on the disk. If the disk refuses, the caller gets `'lwrite` and the change is undone; while the
disk goes on refusing, a crash can still bring that message back at the replay. `\l` alone saves a snapshot
and then cuts the log; with `-L` the snapshot is on the disk first. A `\l` in a script that runs before or during the replay saves
nothing and leaves the log as it is. On macOS "on the disk" means in the drive's own cache. The snapshot lies beside the log,
also after `\cd` or `\l dir`, which changes into the folder it loads: for a copy elsewhere use `set`.

`-11!` runs the messages of the log you name and loads nothing else. What you have in memory changes only by those
messages. To get a whole database back, its snapshot (`db.qdb`), its `db.q` and its log, start L on it with `-l`.
Under `-l` the log holds a client's `-11!` like any other message that changes something: the next start runs it again,
and ends with an error if that file is gone. A checkpoint (`\l`) after the `-11!` ends that need. The log that this L
runs on is refused, by `.Q.replay` and `.Q.replayf` too: `own log: this L runs on it`. For a replica (`-r`) that is the
log of the server it copies. Only its count, ``-11!(-2;`:db.log)``, is given; don't let a message store it, for at the
next start the file holds more messages and the count is another. To run its messages again, replay a copy of the file.
If a replica works on a copy of the log in another folder, a message that replays the log by the first server's path is
refused there and runs on the replica: keep the log at one path, or make the other one a link to it.

Three things to know about a checkpoint:

- `\l` saves variables, not functions. A function that a client defined is gone after a checkpoint and a restart, and a
  logged message that calls it ends the start with the function's name. Define functions in `db.q`.
- The start loads the snapshot first and `db.q` after it. A `db.q` that always creates its tables empties them again,
  without an error. Create a table only if it's missing: ``if[not`t in key`.;t:([]a:0#0)]``.
- Take a checkpoint in a message of its own. A message that changes data and calls `\l` too, such as
  `a+:1;system"l"`, is logged after its own checkpoint, so the next start runs it once more, without an error.

### When L ends

L runs while something can still happen: a listener, an open connection, input that hasn't ended, or a timer (`\t`
with `.z.ts` defined). So a timer keeps running with `/dev/null` as input. The end of a pipe or a file as input
ends L, even with a listener or a timer. `\\` and `exit` end it always.

At a terminal, ^D on an empty line ends L. Without the line editor, the end of input leaves a timer or a listener running.
With `-q` it ends L.

#### A log that can't be read to its end

A `kill -9` or a power loss in the middle of a write can tear the last message. A start with `-l` or `-L` then moves
its bytes to a file beside the log, goes on with the messages before it, and says so on stderr:

```
L: db.log, byte 138, message 3: torn, or its length is wrong. 32 bytes, maybe whole messages too, moved to db.log.851408550275992; L starts without.
```

The new file holds the log's first 8 bytes and then the bytes that were moved. L never reads or deletes it. If
L is killed between the save and the cut, the next start makes a second file with the same bytes. If it's killed during
the save, an incomplete file stays, and the log is still whole.

L checks that each message can be read to its end, one after the other. If one can't and it isn't a torn end, the start
is refused and the log isn't touched. "Damaged" means only this here, and zeros where a message should begin (below). A
message that can be read but not decoded is refused too, with `L can't decode it` and without a command: see that
point below. A changed value inside a message isn't detected, nor a changed length if what follows can still be read.
The error for a damaged log is `badtail: db.log, byte 138, message 3; .Q.replayf skips it`. A line before it gives the
command that goes on with the messages before that place. The old file stays, untouched, as `db.log.bad`. First end
every other program that has the log open, every L above all: what it still writes goes into the old file. Run the
command as the user L runs as, or as root. It needs room for a copy of the log and a file system with hard links, and
stops with an error, the log unchanged, if `db.log.bad` exists or a step fails. A file `db.log.bad.new` is overwritten.
If the command stopped at a later step, a full disk for example, `db.log` and `db.log.bad` are still the same file:
`ls -i` shows one number for both. Only then delete `db.log.bad` and run the command again. If the numbers differ,
`db.log.bad` is the only whole copy: keep it:

```
L: to start without the rest: ln '/data/db.log' '/data/db.log.bad' && cp -p '/data/db.log' '/data/db.log.bad.new' && head -c 138 '/data/db.log.bad' >| '/data/db.log.bad.new' && mv -f '/data/db.log.bad.new' '/data/db.log'
```

L prints no command if the log's path holds a quote (`'`) or can't be resolved. Then run the four steps by hand with
your path; the number after `head -c` is the byte in the message.

`-11!` of such a log runs the messages before the place and then gives the error without the file:
`badtail: byte 138, message 3; .Q.replayf skips it`. Code that compares the error with `badtail` must now test how it
begins. `.Q.replayf` runs the same messages and gives no error, unless a message can't be decoded. It says where the
unread part begins and how long it is:

<!-- lref:noexec -->
```q
l>r:.Q.replayf `:db.log
l>r 0                    / messages run
2
l>r 1
at  len
-------
138 195
```

- L can't tell a torn last message from a whole one whose length was damaged. Both are moved. If the line names more
  bytes than your last message can have, look at the new file before you go on.
- A list such as ``(`upd;`t;x)`` with a wrong length, in a log whose end is torn too: the start is refused if a whole
  message with the same function (`upd`) stands between the two. If only other messages stand there, everything from
  the wrong length on is moved. The same happens without a torn end if the log's size is a whole number of pages
  (4,096 bytes; with Apple silicon 16,384). Nothing is lost: the line says "maybe whole messages too", and the new file
  holds them.
- A message torn by anything but a crash (a copy that ended early, say) can be refused as damage if a text, or a list
  that begins with a name, ends just where the file ends: up to 3 in 100. The printed command goes on.
- A torn message that carries whole messages with its own function (a batch of `upd` rows sent to `upd`) is mostly
  refused as damage. The printed command goes on.
- Nothing but zeros, 3 or more but not 6, behind the last whole message: a power loss has probably left them, and
  messages sent just before it can be missing. The last message itself can hold zeros too: look at its values. On ext4
  and XFS L moves the zeros to a file and starts, as with a torn end, and the line says `only zeros, and the message
  before can hold some too: check it` instead of `torn, or its length is wrong`. On any other file system the start is
  refused, for it can show zeros where the disk holds messages as long as another program holds the file. End every such
  program and start L once more; if it refuses again, run the printed command.
- Exactly 6 zeros at the end are read as an empty list (below); L says `the log ends in 6 zeros: a ()`. After a power loss they can also be the
  rest of a torn message whose own end is zeros: numbers 0, names empty, a text short or empty. Look at the last message
  then.
- 384 or more zero bytes where a message should begin, with anything else behind them: the start is refused, on every
  file system. A shorter hole in the middle can pass without a word.
- An empty list is six zero bytes in a log: after ``L:hopen `:db.log``, `L enlist ()` as the last thing written. Earlier
  releases also logged a client's `h()` so. One at the end of a log is read as that message. Two or more there can't be
  told from a tail of zeros: L moves them to a file on ext4 and XFS and starts without them; elsewhere it refuses the
  log, and the printed command does the same. Nothing else is lost if only empty lists stand there. 64 or more in a
  row in the middle are refused too, and there the printed command drops the messages behind them as well. If your `.z.ps` or `.z.pg` stores something for
  such messages, take a checkpoint (`\l`) with the old release before the update. If your `db.q` sets the tables
  itself, it overwrites the checkpoint at the next start: save them another way.
- A torn message that begins with a number or a list of names (your own `.z.ps` takes them) is often refused as damage.
  The printed command goes on.
- The messages behind 64 or more empty lists in the middle can be kept. Don't run the printed command. Copy the log
  (`cp -p db.log db.log.old`), start L without `-l` in that folder and run these two lines, with the byte that the refusal
  named in place of 123. Then start with `-l`. If it's refused again at a later byte, do the same with that byte and
  another name for the copy. Use this only for empty lists, not after a crash: there the zeros stand where messages were.
  L reads the whole log into memory for it.

<!-- lref:noexec -->
```q
l>o:123;b:read1`:db.log;r:o _ b
l>`:db.log 1:(o#b),(6*((r>0x00)?1b)div 6)_ r
```

- A message that begins with a text (``("upd";`t;x)``) whose length was damaged but still fits into the file: with a torn
  end, whole messages behind it can be moved too.
- On a full disk a log with a torn end, or with zeros that L moves, can't start: the moved bytes need room (`No space left
  on device`). Zeros that took no room in the log (a tail set aside in advance, or a sparse one) take their full length in
  that file. The log is untouched. Make room and start L again.
- `badtail: ...; read again it differs, or L can't decode it: the log is unchanged, start again`: the file gave other
  bytes the second time,
  or a read failed, or it grew while L saved its torn end. End the other program and start L again. If it says so every
  time, and the disk is sound, the message can be read but not decoded: it holds something that this L can't take. L
  prints no command then, and `-11!` and `.Q.replayf` give an error at that message, although its text names
  `.Q.replayf`. For message 3, say: move the log away (`mv db.log db.log.old`), start L with `-l`, run the 2 messages
  before it with ``-11!(2;`:db.log.old)`` and take a checkpoint (`\l`). If your `db.q` sets the tables itself, it overwrites the
  checkpoint at the next start: save them another way. The old file keeps the rest.
- An error of your own function ends the start too, without a command: ``'type``, `insert`, `` `t`` and the values, say.
  The log is untouched. Either `db.q` has changed and no longer fits the log, or zeros have filled up a torn last
  message. ``-11!(-2;`:db.log)`` in an L without `-l` gives the number of messages that can be read, first in its
  answer. If it's the last one that fails, say number 1001: move the log away (`mv db.log db.log.old`), start L with `-l`, run
  the messages before it with ``-11!(1000;`:db.log.old)`` and go on as in the point above.
- `own log: this L runs on it`: an older log holds a message that replays that log itself. The line before the error
  names its byte and number. To pass over such messages, first copy `db.log` and, if it's there, `db.qdb`. Then add this
  as the last line of `db.q`, for one start only:

  <!-- lref:noexec -->
  ```q
  .z.ps:{@[value;x;{if[not x like"own log*";'x]}]}
  ```

  Start with `-l` and look at your tables. Then send `\x .z.ps` and, as a message of its own, `\l`, end L and take the
  line out again: left in, it hides this error from every client that sends without waiting, and inserts replay slower.
  The checkpoint keeps your tables only if `db.q` creates them when they're missing (see "The log"). What such a message
  stored before the refused call stays; what the call itself once added is not there. If the old message trapped the
  call (``@[-11!;`:db.log;0]``), L starts without the line and says nothing, and those rows are missing too.
  A new replica (`-r`) needs the line in its `db.q` too: without it the replica prints the error and stays up with only
  the messages before that one. So does the road above over `db.log.old`: its messages name `db.log`, which is then the
  new log, and without the line ``-11!(n;`:db.log.old)`` ends with this error.
- Only one L writes a log: a second start with `-l` or `-L` on it ends at once with `db.log: Resource temporarily
  unavailable` and exit code 1, and changes nothing. The line means that another L runs on this log. The second start
  doesn't wait or try again. Any number of others may read the log meanwhile: a replica (`-r`), `-11!`, `read1`, a backup.
- The log is free again when the first L has ended, also after a crash or `kill -9`. With much memory in use that takes
  seconds, and as long as its `.z.exit` runs or a core dump is written it hasn't ended: a script that ends L and starts it
  again waits for the old process first. Programs that `system` started and that live on don't hold the log. The child
  of a plugin that forks without starting another program does, as long as it lives.
- L can't see every other writer: an L of an earlier release, a program that opens the log itself, or a server on a file
  system without locks. Two such writers overwrite each other's messages, and with messages of one size nobody notices.
  And a new L that starts on the log of such a writer can take a message that is half written for a torn end, and cut it:
  before an update, stop the older L first.
- Don't write with a file verb (`.[`, `upsert`) to a log that an L runs on. It can put a new file at the name, and the
  messages after it are lost, and a second L can start on the new file. The verb of an earlier release waits until the L
  that runs on the log ends (Ctrl-C stops it), and while it holds the file, a start is refused with the same line,
  although no L runs on the log.
- If several L start at once on one log, torn or not there yet, one goes on and the others end as above.
- A start on a torn log reads the log a second time, mostly from the disk even if it was in memory. In our measurements
  that took about 3 seconds a GB more, once, after the crash.
- If the last page of a torn log reads as zeros every time while the disk holds other bytes, L can't know it: it cuts
  the log at the torn message, and the file it keeps holds the zeros. The bytes that stood there are gone.
- A changed value inside a message isn't detected, zeros in a column included. Such a message also stays in the new log
  that the printed command makes. If only the first read was wrong, in a value or in a length behind which the log can
  still be read, the log is right, but L runs with what it read, a message can be missing, and L says nothing.

### System commands

Type these at the console, or write `system"x"`. The letters of the flags work here too: `\P 3` sets and `\P`
answers, and so do `\s \p \c \C \t \T \W \S \e \g \j \o \z`.

| command | what it does |
|---|---|
| `\\` | exit |
| `\l file` | load a script or the directory of a database |
| `\cd dir` | change the directory; `\cd` alone answers its real path, without links, and is an error if the directory was deleted or its path is longer than 4,094 bytes (macOS: 1,022) |
| `\d .ns` | change the namespace; `\d` alone answers it |
| `\a` `\b` `\f` `\v` `\B` | the names of the tables, the views, the functions, the variables, and the views that must be computed again |
| `\t expr` | the milliseconds that an expression takes; `\ts expr` adds the bytes |
| `\w` | memory: the first six numbers of `.Q.w[]`, the count of symbols and their bytes |
| `\S n` | set the seed; `\S` alone answers it, and `\S 0` is `'domain` |
| `\x .z.pg` | set a hook back to its default |
| `\1 file` `\2 file` | send standard output, or standard error, to a file |
| `\u` | read the password file again |
| `\r` | what `-r` does at the moment; `\r a b` renames the file a to b |
| `\_` | 1 if clients can only read, else 0 |
| `\q args` | start the program `q` in `$LHOME/<arch>`, where `<arch>` is `.z.o`, with these arguments, without waiting for it |
| `\` | switch between q and k |
| anything else | goes to the shell |

A seed inside a `peach` holds for one thread and until the outermost `peach` ends; then every thread goes on with the
seed it had. For numbers that don't depend on how the work was shared out, set the seed in every item. In a
nested `peach`, set it in the inner items.

### The release binary

A released L starts for 30 days after it was made. After that, and on a machine that it can't run on, it stops at
once and says why:

| what is wrong | what it prints | exit status |
|---|---|---|
| the 30 days are over, or the clock is before the release | `l: this 30-day evaluation term is invalid or expired: its term ends <date>.` The date is in UTC. | 3 |
| the processor lacks what the build needs (Linux) | `l (lv1): this build needs CPU features this machine lacks: <names>. Use the avx2 build.` On a processor below x86-64-v3 it ends `No L build runs on this CPU (below x86-64-v3).` | 4 |
| glibc is too old (Linux) | `l (lv1): needs glibc >= 2.<n> but this system provides glibc 2.<m>.` | 4 |
| the system refuses memory, a file or the start (Linux) | `l (lv1): can't start: <what>: <reason>` | 4 |
| the file's end is missing or its header is damaged | `corrupted L`: check its SHA-256 and download it again. A library says the same and ends the process that loads it | 4 |
| the file is damaged (Mac) | nothing of its own: the system ends it before it starts, and the shell prints `killed` or `Killed: 9`. The same happens to a process that loads a damaged library. Download it again | 137 |
| the system refuses the folder that L unpacks into, a file, the disk space, memory or the start (Mac) | `l (lv1): can't unpack under TMPDIR: <reason>`. The folder is `/tmp` if `TMPDIR` isn't set | 1 |

A process that already runs isn't stopped. `libl` and `libembedl`, the libraries for C, Rust and Python, have the same term
and the same conditions when a process loads them. On a Mac they are unpacked under `TMPDIR`, or `/tmp`, and a process
that can't write there stops with status 4. An app that is signed with the hardened runtime needs the entitlement
`com.apple.security.cs.disable-library-validation`.

On Linux the packed L unpacks itself into memory when it starts, and that counts towards the file size limit. So
`ulimit -f` has to allow more than its unpacked size, about 2.5 MB; otherwise the system ends it with
`File size limit exceeded`.

The AVX-512 build for Linux needs Intel Ice Lake, AMD Zen 4 or later. On an Intel Skylake or Cascade Lake it
stops and names what is missing: use the AVX2 build there.

The Linux binary ignores `LD_PRELOAD`, `LD_AUDIT` and `LD_LIBRARY_PATH`. It needs a readable `/proc` and a system that lets a
process run a file in memory. The Mac binary keeps its files in a directory of its own in `TMPDIR` while it runs, and removes them when it
ends. `TMPDIR` must be on the machine itself. See [host requirements](../README.md#choose-your-setup).

## 9 Behaviours worth knowing

### Numbers and temporal lists

An integer without a letter is a long: `type 1` is `-7h`, and `1j` is the same.

A list of temporal values takes one type. Without a letter at its end the widest wins: long before float; minute before
second before time before timespan; date before datetime before timestamp. So `00:30 01:00 1D` is a timespan and `00:30 00:30:45`
keeps the seconds. An int, `0N`, `0W`, `0n` or `0w` takes the type of the list. Values that don't fit together raise the one
where they part: `1D 2000.01.02` raises `'2000.01.02`. A letter at the end casts all: `00:30:45 01:00u` is
`00:30 01:00`.

`0Wp` and `0Np` are the infinity and the null of a timestamp. `gtime` and `ltime` take a timestamp or a datetime; a timespan is a
length of time, so it raises `'type`.

`(1 2;3 4) . 1 0` needs the blank after the dot, since `.1` is a float.

### Integer aggregates

`sum`, `prd`, `sums`, `prds`, `msum` and `mcount` of a list of booleans, bytes, shorts, ints or longs answer longs, so
nothing overflows below 64 bits: `sum 1 2i` is `3`, `prd 46341 46341i` is `2147488281`, `sums 101b` is `1 1 2`. To keep a
narrow type, cast: `"i"$sum x`.

- An aggregate of an atom is the atom: `sum 1i` is `1i`, and `2 msum 5i` is `,5i`.
- `+` and `*` of two values, a fold with your own function (`{x+y}/`) and `sum` of a list of lists keep the type.
- `sum` of dates, months, minutes, seconds or times keeps its type, and a total that doesn't fit is `0W` or `-0W` of it:
  `2020.01.01+/2020.01.01+til 5` is `2120.01.12`.
- A seed counts by its stored value: ``0Nd+/`date$()`` is `0Nd`, and `0Ni+/5 6i` is `-2147483637`. A null seed of another
  integer type answers `0N`: `0Nh+/5 6i`.
- `msum` of dates or months answers ints, which can overflow; `msum` of timestamps or timespans answers a timespan.
- A sum or product beyond 64 bits has overflowed and means nothing; a partitioned table can then answer other bits
  than a table in memory.

### Aggregates of tables, dicts and lists of lists

An aggregate of a table is the aggregate of each column, nulls skipped as there. With `n2:([]a:1 0N 3;b:1.5 0n 3f)`,
`+/[0;n2]` is `` `a`b!4 4.5 ``. `w wavg t` and `w wsum t` go by column too. An aggregate of a dict is that of its values.
`count` stays the number of rows.

An aggregate of a list of vectors works across them, item by item, and a null spreads through `+ * &`:
with `m:(1 2 0N 4;5 6 7 8;9 0N 11 12)`, `sum m` is `15 0N 0N 24` and `max m` is `9 6 11 12`. `avg m` is that sum over the
number of vectors, `5 0n 0n 8`. `med m` sorts the vectors and takes the middle, `5 6 7 8f`. `var`, `dev`, `svar`
and `sdev` go by column. Vectors of different lengths raise `'length`; an atom among them is
extended: `sum (1 2 3;10;4 5 6)` is `15 17 19`.

### Folds over a table

The operators `: + - * % & | ^ = < >` fold a table by column: `(+/)t` is the sum of each column, and a dict whose keys
are the columns is a seed for each. Any other function folds the rows, each a dict: ``{x+y`a}/[0;t]``. A scan that answers rows
gives a table again. Each-prior with your own function over a table isn't there yet and raises `'nyi`.

### Taking a shape

`n1 n2 .. nk#y` takes for any number of dimensions: `2 2 2#til 8` is `((0 1;2 3);(4 5;6 7))` and `1 2 3#0` is
`,(0 0 0;0 0 0)`. All dimensions but the last must be at least 1 and the last at least 0; anything else is `'length`.
In two dimensions one of them can be `0N`, which cuts: `0N 3#til 7` is `(0 1 2;3 4 5;,6)`. Elsewhere `0N` is `'domain`. A shape
of one item is a plain take that can't be negative.

### Fill with a dict or an atom on the right

`x^y` puts x where y is null. With a dict on the left and an atom on the right it goes by key and the atom wins:
`` (`a`b!1 0N)^0 `` is `` `a`b!0 0 ``. A list or a table on the left of an atom is `'nyi`.

### Attributes that appear by themselves

A sorted list can carry `s#` without your asking: `til n` from 64 items on, and any sorted list of 4 KB or more once it is
stored under a name. `asc` always sets it.

- `distinct` keeps `s#` and `u#`: `attr distinct til 100` is `` `s ``. `key group` of a list with `s#` has it too. `distinct` of a
  list with `g#` answers no attribute.
- A cast of an `s#` list between timestamp, date and month keeps `s#`: ``attr "d"$`s#2020.01.01D00:00+1000000000*til 10`` is
  `` `s ``. With nulls or infinities in a date or month it doesn't. No other attribute survives a cast to another type.
- `value` of an enumeration keeps its attribute.

### Lambdas

An empty place in the header is a parameter without a name: `{[a;]a}[1;2]` is `1`, `{[;b]b}[1;2]` is `2`. The function takes
that many arguments and can't read the one without a name, not with `x` either.

A name that is assigned with `:` anywhere in a function is local in all of it. Reading it before it has a value raises
its name, even if a global of that name exists, and leaves that global alone: `G:0;{H:G;G:5;H}[]` raises `'G`. If the only
assignment is `G+:1` or `G::v`, `G` is the global.

### `x f: y`

`x f: y` is `x: x f y` for every operator and for a dict or keyed table too. If it raises an error, `x` stays as it was, and an
undefined name stays undefined.

`,:` differs: it keeps the type of `x`. `v,:4.5` onto longs is `'type`, and so is `` d,:(1#`c)!1#7 `` onto a dict of floats; an
int and a long go together. A general list takes anything, and `()` takes its type from the first item. A table takes a row.

`v,:y` adds `y` as one item when `y` is nested less deeply than `v` (depth is read from the first item; `()` adds nothing), where
`v,y` always joins item by item. After `W:enlist(1 2;3 4)`, `W,:enlist 5 6` makes the last item `,5 6`, while `W:W,enlist 5 6`
makes it `5 6`. To add one row to a deeply nested list, write `v:v,enlist row`.

### An amend of a name that isn't defined

An amend that raises an error changes nothing: a name that wasn't defined isn't defined afterwards. An index that names no
item starts from `()`: `` .[`n;();-;1] `` stores `-1`, and `` @[`n;();-;1] `` stores `()`. Any other index into an undefined
name raises the name.

### Columns on disk

Each read of a splayed or partitioned table maps the column files that it needs. A file whose value isn't a list, such as an atom
or a dict stored in a column's place, raises `'type`. A query that doesn't read that column still answers.

A column file is mapped, not copied. To replace one, write a new file and rename it into place, as `set` and `.Q.dpft` do: a
query that holds the old file goes on with it. Don't shorten or change a file in place, with `truncate`, `dd` or an editor: a query that has it
mapped can end with a bus error or see changed bytes.

L keeps files that it read in a cache. If you write a file under another spelling than you read it (upper and lower case on a disk that
ignores it, two Unicode forms, or a hard link), the cache can stay old until the next `\l` of the directory.

On NFS and FUSE a full disk is often reported only when a file is closed. `set`, `0:`, `1:`, `upsert` and an append wait for
that and raise the system's error with the file's name; the file keeps what it held. A splayed table is written
column by column, so after an error the columns before the named one are new and the others old: set the table again. After a refused append they are
longer than the others: cut them, or set the table again. An open
handle reports it at `hclose`, not at each write. `-l` never asks, `-L` does.

### Filling an enumerated column

`` `a^s `` of an enumeration answers plain symbols only if `s` held a null, so don't rely on its type. `` `symbol$`a^s `` is
plain symbols always.

### Output and prompt

The plain console writes its prompt `l>` to standard error, so standard output holds results only. The line editor of a
terminal writes it to standard output. `-q` prints none.

## 10 Enumerations

An enumeration is a symbol vector checked against a *domain*, a global symbol list. L stores it as the symbols themselves and records only the domain's name, so every verb runs on symbols; what the enumeration adds is the check, the name, and the positions. The rule behind every example below: **the enumeration lives in memory, in the process that made it; it never crosses a file ([codes that a program made](#the-enumeration-never-leaves-the-process) can), the wire or a forked worker; a selection keeps it, and so does an in-place write, where a symbol outside the domain raises `'cast`; a join with plain symbols and a whole new column answer plain symbols.**

### An enumeration remembers its domain

`` `d$y `` checks every symbol against the domain `d` and answers an enumeration of it. It prints as `` `d$… ``, `type` is 20h for every enumeration, whatever its domain (an atom of one is -20h), `key` names the domain, and `value` (or `get`, `` `$ `` / `` `symbol$ ``) gives back plain symbols carrying the enumeration's attribute, `s#`, `u#`, `p#` or `g#` alike (`` `$ `` of plain symbols answers them as they are). `` `long$ `` / `` `int$ `` answer the positions in the domain, and a null symbol answers `0N`.

```q
l>d:`a`b`c
l>y:`a`b`c`b`a`b`c`c`c`c`c`c`c
l>e:`d$y
l>e
`d$`a`b`c`b`a`b`c`c`c`c`c`c`c
l>type e
20h
l>key e
`d
l>value e
`a`b`c`b`a`b`c`c`c`c`c`c`c
l>`symbol$3#e
`a`b`c
l>`long$e
0 1 2 1 0 1 2 2 2 2 2 2 2
l>`int$`d$`c`a
2 0i
l>`d$``a
`d$``a
l>`long$`d$``a
0N 0
```

### A symbol outside the domain is an error

`$` never extends the domain: use `?` for that.

```q
l>`d$`a`zz
'cast
l>`d$`zz
'cast
```

### Verbs answer on the symbols

Comparison, search, grouping and match work on the symbol values, so an enumeration and the same symbols give the same answers (`~` is `1b`). Arithmetic is `'type`, as on symbols.

```q
l>e=`b
0101010000000b
l>where e=`c
2 6 7 8 9 10 11 12
l>e in `a`c
1010101111111b
l>group 4#e
a| ,0
b| 1 3
c| ,2
l>e~y
1b
l>e+1
'type
l>meta ([]s:e)
c| t f a
-| -----
s| s    
```

### Selections keep the enumeration

Anything that selects, reorders or joins symbols of one domain keeps the enumeration: indexing, take (past the count too), drop, where, sort, reverse, rotate, `distinct`, `prev`/`next`/`xprev`, the rows `ej` and `ungroup` repeat (a flat column), `,`, `raze` and `(,/)` of enumerations of the same domain, `flip` of enumerations of one domain (each row keeps it; columns of different domains flip to plain symbols, the `,` law), row selection in qSQL, the keys and the groups of `by`, `group` and `xgroup`, `first` and `last` with `fby`, and any list built from that domain's atoms (`fills`, `select last … by`, an `each`).

```q
l>e 0 2
`d$`a`c
l>3#e
`d$`a`b`c
l>2_5#e
`d$`c`b`a
l>asc 5#e
`s#`d$`a`a`b`b`c
l>reverse 4#e
`d$`b`c`b`a
l>1 rotate 4#e
`d$`b`c`b`a
l>distinct e
`d$`a`b`c
l>e where e=`b
`d$`b`b`b
l>(2#e),2#e
`d$`a`b`a`b
l>exec s from select from ([]s:e;v:til 13) where v<3
`d$`a`b`c
l>next 4#e
`d$`b`c`b`
l>exec s from ej[`k;([]k:1 2 3 4;s:4#e);([]k:1 2;v:3 4)]
`d$`a`b
l>raze (2#e;2#e)
`d$`a`b`a`b
l>(,/)(2#e;2#e)
`d$`a`b`a`b
l>exec s from ungroup ([]g:0 1;s:(2#e;2#e))
`d$`a`b`a`b
l>flip (2#e;2_4#e)
a c
b b
l>type each flip (2#e;2_4#e)
20 20h
l>key group 4#e
`d$`a`b`c
l>exec s from select count i by s from ([]s:4#e)
`s#`d$`a`b`c
```

### Results that are not a selection answer plain symbols

`,`, `raze` and `(,/)` with plain symbols or another domain, a prior whose seed is a plain symbol or of another domain (`` `b(:)':e ``), and a vector conditional `?[b;x;y]` whose sides are not of one domain answer plain symbols.

```q
l>raze (2#e;`a`b)
`a`b`a`b
l>5#3#e
`d$`a`b`c`a`b
l>fills `d$`a``b
`d$`a`a`b
l>(2#e),`a`b
`a`b`a`b
l>first e
`d$`a
l>prev 4#e
`d$``a`b`c
l>exec s from select last s by g from ([]g:0 0 1 1;s:4#e)
`d$`b`b
l>?[1010b;4#e;4#e]
`d$`a`b`c`b
```

### The position of one symbol

An atom is an enumeration too: `` `s$`b `` and `` `s?`b `` answer `` `s$`b ``, type -20h, `key` names the domain and `` `long$ `` gives its position. An item of an enumerated vector (`e 0`, `first e`, a table cell, an `each`) is that atom. Enumerating a one-item list and taking its first gives the same position:

```q
l>s:`a`b`c
l>`s$`b
`s$`b
l>type `s$`b
-20h
l>`long$`s$`b
1
l>first`long$`s?enlist`b
1
l>first`long$`s?enlist`new
3
l>s
`a`b`c`new
l>s?`b
1
```

`` `s?enlist x `` adds `x` to the domain if it is new; once it is there, find (`s?x`) answers the same position. The same holds for a domain file: `` first`long$`:db/sym?enlist x ``. `value` of the atom answers its symbol, and in a functional query the atom is a constant, as `` enlist`b `` is.

The atom is the item of the enumeration it came from, so:

- A list built from atoms of one domain (`enlist a`, `2#a`, `(a;a)`, `a,a`, an `each` that answers them) is that domain's enumeration and `~` the `` `s$ `` of its symbols. Joined with plain symbols or with atoms of another domain, it is plain symbols.
- `~` sees the domain: `` (`s$`b)~`b `` is `0b`, and so is `` (`s$`b;1)~(`b;1) ``. A vector still matches its symbols: `` (`s$`a`b)~`a`b `` is `1b`.
- Every verb but `type`, `key`, `value`, `$` and `~` sees the symbol: `=`, `in`, `?`, `` `symbol$ ``, `string`, `sv`, indexing a table or dictionary by the atom, `set` and `-8!`. A file or a message carries the symbol and reads back as a plain symbol.
- `null` of an atom asks whether its symbol is null, as `null` of the vector does: in a domain that holds `` ` `` itself, `` null`s$` `` is `1b`.
- Every domain a process registers gives atoms, up to the 56 a process can hold; past that, `$` raises `'elim`.

### Where an enumerated file finds its domain

An enumerated atom, vector or dictionary read from a file takes its symbols from the domain file it names (for `` `sym ``, a file called `sym`). L looks for that file in the column's own directory and then up to five directories above it, and the nearest one wins. The domain file answers before a variable of the same name in the session, so a stray `sym` file in a parent directory changes what `get` returns.

- A table's own directory (one that holds a `.d`) is tried last, so a table's `sym` column is never taken for the domain of a file beside it.
- A relative path is joined to the current directory as spelled, so it finds the same domain as the absolute path spelled from there. The search does not follow symbolic links: a partition linked into a database finds that database's `sym`, not one beside the link's target. A segmented database root (a current directory holding `par.txt`) reads its own `sym` first.
- A damaged domain file raises its own error and never falls back to another domain. A compressed one with a bad block raises `decompression error at block N in <path>`. A plain one cut short, its last name missing the terminating NUL, raises `'parse`, however long it is.
- A dictionary whose keys and values are both malformed reports the keys' error.
- `upper` and `lower` of a link into a keyed table whose key is text act on the key's values.

### Writing into an enumeration enumerates what is written

An in-place write (`,:`, amend, `insert`, `upsert`, an `update` with a `where`) enumerates the value against the vector's domain, so the vector stays an enumeration: a symbol in the domain is stored as itself, an atom of another domain by its symbol, and a symbol the domain lacks raises `'cast` and writes nothing. A functional amend (`@[e;i;:;v]`, `.[e;i;:;v]`) answers the enumeration, and `e` itself is untouched. Any other type raises `'type`. A join (`` e,`b ``) and a whole new column (`` update s:`b from t ``) are not writes into the vector: they answer plain symbols.

```q
l>v:3#e
l>v,:`b
l>v
`d$`a`b`c`b
l>w:3#e
l>w[0]:`zz
'cast
l>w
`d$`a`b`c
l>w[0]:`c
l>w
`d$`c`b`c
l>@[3#e;0;:;`b]
`d$`b`b`c
l>x:3#e
l>x[0]:1
'type
l>(type x;x)
20h
`d$`a`b`c
```

### `?` extends a domain and answers an enumeration

`` `s?y `` appends any new symbols of `y` to `s` (creating `s` if it does not exist) and answers `y` enumerated against it. `` `:path/sym?y `` does the same for a domain file. An attributed argument (`s#`, `u#`, `p#`, `g#`) keeps its attribute, enumerated against `s` like any other.

```q
l>s:`x`y
l>`s?`y`z`y
`s$`y`z`y
l>s
`x`y`z
l>`new?`p`q
`new$`p`q
l>new
`p`q
l>`s?`u#`y`q
`u#`s$`y`q
```

### Re-casting and a reassigned domain

Casting an enumeration to another domain re-enumerates it. The domain is recorded by name: after `d3` is reassigned, `key` still names it and `value` still answers the symbols the vector holds, but casting back to positions raises `'cast` rather than answering positions in the new domain.

```q
l>d2:`c`b`a
l>`d2$4#e
`d2$`a`b`c`b
l>type `d2$4#e
20h
l>d3:`a`b
l>e3:`d3$`a`b
l>d3:`x`y
l>key e3
`d3
l>value e3
`a`b
l>`long$e3
'cast
```

### The enumeration never leaves the process

An enumeration exists only in memory, in the process that made it. `-8!`, IPC, files, and splayed and partitioned tables all carry plain symbols, and reading any of them gives plain symbols. But a column that a program made with `l_enums` can be saved as its codes alone: [make it symbols first](SDK.md#domain-and-code-rules). `value` of a plain symbol list applies its first symbol, as a name, to the rest, so `value` of a symbol column read from a file does not answer its symbols: it raises (`'length`, `'type` or the name), or, where the first symbol is the name of a function, calls it: use the column as it is, or, in code that also meets enumerations, `` `$string c `` or `{$[20h=type x;value x;x]}`. `.Q.en` writes the `sym` file and leaves the column as symbols; a column that is already an enumeration is handed back as it is, still naming its own domain.

```q
l>-9!-8!3#e
`a`b`c
l>type -9!-8!e
11h
l>(-8!e)~-8!y
1b
l>t:.Q.en[`:/tmp/exdb] ([]s:4#y;v:til 4)
l>meta t
c| t f a
-| -----
s| s    
v| j    
l>get `:/tmp/exdb/sym
`a`b`c
```

## 11 The guid type

A guid is a 16-byte value: an atom is `-2h`, a vector `2h`, the type
character is `"g"` (`.Q.t 2` is `"g"`, `.Q.ty 0Ng` is `"G"`, `meta` shows
`g`). The null is `0Ng` (all sixteen bytes zero); there is no infinity. The
examples below use these two:

```q
l>g:"G"$"00010203-0405-0607-0809-0a0b0c0d0e0f"
l>h:"G"$"ffffffff-ffff-ffff-ffff-ffffffffffff"
l>p:`p#(g;g;h;h)
```

### Making one

| form | what it does | example | result |
|---|---|---|---|
| `0Ng` | the null literal; `0ng` lexes too. No other guid literal exists: `123g` raises `'123g` | `(type 0Ng;null 0Ng)` | `-2h / 1b` |
| `"G"$` | reads a text: 32 hex digits as 8-4-4-4-12, in upper or lower case. What stands between the groups isn't checked; braces and blanks around it are dropped. A text of another length is `0Ng`; a pair that isn't hex reads as `00`. A list of strings gives a list | `"G"$("{00010203-0405-0607-0809-0A0B0C0D0E0F}";"zz")` | `00010203-0405-0607-0809-0a0b0c0d0e0f 00000000-0000-0000-0000-000000000000` |
| `?` | roll and deal draw 128 random bits per guid, `0N?0Ng` is `'domain` | `count distinct -1000?0Ng` | `1000` |
| `0x0 sv` | sixteen bytes to a guid; `0x0 vs g` is the inverse | `0x0 sv 0x000102030405060708090a0b0c0d0e0f` | `00010203-0405-0607-0809-0a0b0c0d0e0f` |
| `` `guid$ `` / `"g"$` | the identity on a guid. It parses nothing: `` `guid$"text" ``, a symbol, a char or a number signal `'type` | ``` `guid$"00010203-0405-0607-0809-0a0b0c0d0e0f" ``` | `'type` |

### Display and order

`string`, `-3!`, `.Q.s` and the console print 8-4-4-4-12 lower-case hex; the
null prints as `00000000-0000-0000-0000-000000000000`. Order is
byte-lexicographic on the sixteen bytes read as unsigned, so `0Ng` is the
least guid and `ffffffff-ffff-ffff-ffff-ffffffffffff` the greatest.

| example | result |
|---|---|
| `(0Ng;g;h)<g` | `100b` |
| `("G"$"80000000-0000-0000-0000-000000000000")<"G"$"7fffffff-ffff-ffff-ffff-ffffffffffff"` | `0b` |
| `asc (h;g;0Ng)` | `` `s#00000000-0000-0000-0000-000000000000 00010203-0405-0607-0809-0a0b0c0d0e0f ffffffff-ffff-ffff-ffff-ffffffffffff `` |

### What works

| area | members | example | result |
|---|---|---|---|
| compare | `=` `<>` `<` `>` `<=` `>=` `~` `within`, `bin`/`binr` on a sorted vector | `(g;h)=(g;g)` | `10b` |
| hash | `?` (find) `in` `distinct` `group` `except`, `select ... by`, `fby` | `(h;g) in (g;0Ng)` | `01b` |
| sort | `asc` `desc` `iasc` `idesc` `rank` `xasc` `xdesc` | `iasc (h;g;0Ng)` | `2 1 0` |
| attributes | `` `s# `` `` `u# `` `` `p# `` `` `g# ``, kept through `-8!` and on disk | ``(attr p;p where p=h)`` | `` `p / ffffffff-ffff-ffff-ffff-ffffffffffff ffffffff-ffff-ffff-ffff-ffffffffffff `` |
| keys and joins | dict and keyed-table keys, `lj` `ij` `ej` `uj` `pj` `aj` `wj`, `upsert` `insert` `update` `delete` | `([id:(g;h)]px:10 20)[h]` | `px\| 20` |
| min and max | `min` `max` `mins` `maxs` `&` `\|` in byte-lex order; `0Ng` is a value, not skipped, so it is the min of any list holding it; the min or max of an empty vector is `0Ng` | `(min (h;g;0Ng);max (h;g;0Ng))` | `00000000-0000-0000-0000-000000000000 ffffffff-ffff-ffff-ffff-ffffffffffff` |
| shape | index, amend, `first` `last` `reverse` `rotate` `xprev` `next` `prev` `fills` `^` `#` `_` `,` `raze` `cut`; out of range gives `0Ng` | `fills (g;0Ng;0Ng)` | `00010203-0405-0607-0809-0a0b0c0d0e0f 00010203-0405-0607-0809-0a0b0c0d0e0f 00010203-0405-0607-0809-0a0b0c0d0e0f` |
| wire | `-8!` / `-9!` and IPC: the atom is type byte `fe` plus 16 raw bytes, a vector type `02` and 16 bytes an item | `-8!g` | `0x0100000019000000fe000102030405060708090a0b0c0d0e0f` |
| disk | `set`/`get`, append, splayed and partitioned tables, `.Q.en`, `.Q.dpft`. A column is a 32-byte header plus 16 bytes an item, never compressed | ``hcount `:db/v set (g;h;0Ng)`` | `80` |
| text | `.j.j`, `csv 0:`, and `"G"` in a `0:` load spec (an empty or bad field is `0Ng`). `csv 0:` writes `0Ng` as the zero text, not an empty field | `.j.j (g;h)` | `"[\"00010203-0405-0607-0809-0a0b0c0d0e0f\",\"ffffffff-ffff-ffff-ffff-ffffffffffff\"]"` |

### What raises `'type`

Where a symbol raises `'type`, so does a guid.

| area | examples |
|---|---|
| arithmetic | `+` `-` `*` `%` `neg` `abs` `signum` `floor` `exp` `mod` `xbar` `not` `deltas` `ratios` |
| aggregates | `sum` `prd` `avg` `med` `var` `dev` `cor` `wavg` `wsum` `sums` `prds`; `sum 0#0Ng` too |
| moving windows | `msum` `mavg`, and `mmax` `mmin` from window 2 (`2 mmax (g;h;0Ng)` is `'type`; window 0 returns y, and window 1 a guid list as it is) |
| casts | to any numeric or temporal type, and to a symbol (`"j"$g`, `` `int$g ``, `` `$g ``); use `` `$string g `` for a symbol |
| mixing | comparing with another type (`0Ng=0N`, `g=1`), `?` or `in` against a non-guid, a guid used as an index (`(g;h) g`) |

### Parquet

With the [Parquet](guides/Parquet.md) plugin, a guid column writes as a Parquet UUID column, sixteen bytes in the same
order, and a UUID column reads back as guid; `0Ng` is the Parquet null.

| example | result |
|---|---|
| ``.pq.write[([]id:(g;h;0Ng));`:db/x.parquet]`` | `` `:db/x.parquet `` |
| ``exec id from .Q.pqm .pq.read`:db/x.parquet`` | `00010203-0405-0607-0809-0a0b0c0d0e0f ffffffff-ffff-ffff-ffff-ffffffffffff 00000000-0000-0000-0000-000000000000` |
