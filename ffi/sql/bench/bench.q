/ bench.q: five statements over a million rows, and where the time of each goes.
/ Run it anywhere: l bench.q -q
/ One run of each: enough to see the phases, not to compare two builds.

system"l ",{$[count w:where"/"=x;(1+last w)#x;""]}[string .z.f],"../sql.q"      / sql.q lies one folder up
N:1000000                                                                       / Rows
syms:`AAPL`MSFT`NVDA`GOOG`AMZN`META`TSLA`AMD                                    / Eight symbols, drawn at random
sides:`B`S                                                                      / Bought or sold
venues:`XNAS`XNYS`ARCX`BATS                                                     / Four venues
mkTbl:{([]                                                                      / A table of trades
  ts:2026.06.01D09:30:00.000000000+1000000*til N;                               / One a millisecond
  sym:N?syms;side:N?sides;venue:N?venues;                                       / Text columns
  px:100f+(N?10000)%100f;sz:10+N?1000;                                          / Numbers
  extra1:til N;extra2:N?1000f;extra3:N?100i;extra4:N?10000)}                    / Columns that no statement names
rset[`rawtrades;mkTbl[]];                                                       / Kept as it is, not compressed
comptrades:mkTbl[];                                                             / Compressed, as L stores a global table

run:{[label;d;s]                                                                / One measured statement: its name, the dialect, the text
  t0:.z.p;r:.sql.q[d;s];ms:("j"$.z.p-t0)%1e6;l:.sql.last[];                     / The answer, its time, the report
  p:`parse`pushdown`bridge`plan`exec`materialize;                               / The phases in their order
  t:" "sv{string[x],"=",string[floor y],"us"}'[p;l`$string[p],\:"_us"];         / Each with its microseconds
  m:"," sv string l`bridge_modes;                                               / How each column crossed
  -1" | "sv(label;string[count r]," rows";string[ms]," ms";t;m);}               / One line

q:"SELECT sym, count(*) AS n, sum(px * sz) AS notional, avg(px) AS avg_px "     / Sums over all rows
q,:"FROM rawtrades GROUP BY sym ORDER BY sym"                                   / By symbol
.sql.q[`pg;q];                                                                  / Once unmeasured: the first call loads the plugin
.sql.reset[];                                                                   / And isn't counted below
run["pg group    ";`pg;q];                                                      / PostgreSQL's dialect
w:" WHERE sym IN ('AAPL', 'NVDA') AND px > 150.0 GROUP BY sym ORDER BY sym"     / A filter that L does itself
q:"SELECT sym, count(*) AS n, sum(sz) AS vol FROM "                             / The part that both kinds of column share
run["pg filter   ";`pg;q,"rawtrades",w];                                        / On plain columns
run["pg filter, c";`pg;q,"comptrades",w];                                       / On compressed columns
q:"SELECT sym, countIf(px > 150.0) AS hi, sumIf(sz, side = 'B') AS buy_vol, "   / ClickHouse's aggregates
q,:"argMax(px, ts) AS last_px, uniqExact(venue) AS n_venues FROM rawtrades "    / The latest price, how many venues
q,:"PREWHERE sym IN ('AAPL', 'MSFT', 'NVDA') GROUP BY sym ORDER BY sym"         / Its own form of a filter
run["ch group    ";`ch;q];                                                      / ClickHouse's dialect
q:"SELECT sym, px, sz FROM (SELECT sym, px, sz, row_number() OVER "             / A window function:
q,:"(PARTITION BY sym ORDER BY px DESC) AS rn FROM rawtrades "                  / the rows cross to the SQL engine
q,:"WHERE sym = 'AAPL') sub WHERE rn <= 5"                                      / The five highest prices
run["pg window   ";`pg;q];                                                      / Its time is in exec

s:.sql.stat[]                                                                   / Added up over the five
k:`zero_copy_cols`dict_cols`decoded_cols`pushed_filters`pushed_aggs             / How columns crossed, what L did itself
-1"all | "," "sv{string[x],"=",string y}'[k;s k];                               / One line
exit 0                                                                          / Without this the prompt would wait
