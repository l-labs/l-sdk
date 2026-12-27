/ test_ch_lazy.q: a lazy table opens from the header alone, reads only the
/ columns a query names, sees a replaced file, cannot be written, and answers
/ over its budget in parts.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, bud and .ch
n:200000                                                                        / four blocks of 50000
src:([]sym:n?`AAPL`GOOG`MSFT`META;price:n?100.0;size:n?1000j;v:n?1000i)         / a symbol, a float, two integers
wr:{[t;x].ch.write[t;x];system"sleep 0.03";}                                    / a file younger than 20 ms is looked at again by every query
{wr[src;x]}each(                                                                / one table by each codec
 (F"a.native";`codec`rg!(`none;50000));F"a.native.lz4";F"a.native.zst");        / one table, three files
dec:{.ch.st`cols_dec}                                                           / columns decoded so far

/ ── 1. opening, counting and describing decode nothing ────────────────────────
fresh[];L:.ch.read F"a.native"                                                  / the header is read here
T["a table over a :ch: source";(98h=type L)&":ch:"~4#string .ch.src L]          / the handle L's hooks know
T["count";n=count L]                                                            / from the header
T["columns and types";(cols[src];"sfji")~(0!meta L)`c`t]                        / so is meta
T["meta of the name";meta[L]~meta`L]                                            / a table is often given by name
g:get hsym`$"ch:",D,"a.native"                                                  / the handle as a path
z:.ch.read each F each("a.native.lz4";"a.native.zst")                           / packed files unpack, but no column is decoded
T["get and packed files are lazy too";all .ch.isq each(enlist g),z]             / none is a table in memory
T["nothing was decoded";0=dec[]]                                                / by any line above
T["lz4 and zstd hold the same table";all eq[src]each .Q.pqm each z]             / now everything is read

/ ── 2. a query decodes the columns it names, once ─────────────────────────────
fresh[];T["one column";eq[src`price;L`price]]                                   / L`price is a read of one column
T["...is one decode";1=dec[]];L`price;                                          / asked again
T["...and the second time none";1=dec[]]                                        / the cache had it
fresh[];T["two columns";eq[select sym,price from src;select sym,price from L]]  / a select list
T["...are two decodes";2=dec[]]                                                 / size and v were left alone
T["a column of few symbols stays coded";                                        / in the plugin's cache
 (-55!.ch.C .ch.ck[.ch.src L;`sym])in 120 121 122i]                             / codes, not pointers, in the cache

/ ── 3. a replaced file ────────────────────────────────────────────────────────
rp:{([]sym:x?`NVDA`AMD;size:x?10j)}                                             / x rows
wr[a:rp 100;F"r.native"];R:.ch.read F"r.native"                                 / held while the file changes
T["the first file";(100=count R)&(sum a`size)=exec sum size from R]             / its rows
wr[a:rp 250;F"r.native"]                                                        / the same path, another table
T["the table already held reads the second";(sum a`size)=exec sum size from R]  / not the first one's cache
T["and a new read counts it";250=count .ch.read F"r.native"]                    / nothing was cleared by hand
T["a lazy table cannot be written through";                                     / an amend of its handle
 "fdi-write"~@[{.[.ch.src L;();:;1]};();{x}]]                                   / L refuses it for the handle

/ ── 4. over the budget: 1.2 MB, and the columns are 6.4 MB ────────────────────
ov:{fresh[];bud[1200000j;{@[value;x;{x}]};x]}                                   / a query in parts, or its error
T["groups";eq[select sum size,c:count i by sym from src where v>250i;           / aggregates that join
  ov"select sum size,c:count i by sym from L where v>250i"]]                    / bit for bit
T["...read each block once";4=.ch.st`rg_read]                                   / no bounds on v, so all four
T["rows";eq[select sym,size from src where v=500i;                              / about 200 of them
 ov"select sym,size from L where v=500i"]]                                      / a filter, then other columns
T["a median cannot be joined";"ch-toolarge"~ov"select med price from L"]        / refused, never read past the budget
fin"CHLAZY"                                                                     / a lazy table is its table
