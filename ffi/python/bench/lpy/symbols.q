/ Timing: Python counts and returns a symbol column.
\l ../../lpy/p.q
n:$[0=count s:getenv`LPY_COUNT;1048576;"J"$s];                                  / a million unless the caller asks for another size
rounds:$[0=count s:getenv`LPY_ROUNDS;7;"J"$s];                                  / more rounds give a steadier median
-1 "LPY ROWS ",string n;                                                        / the timings below are for this many trades
system "S 600";                                                                 / the same tickers in every run
p)def summarize(t):return t['ticker'].count('AAPL')+int(t['qty'][-1])           # Combine symbol frequency with the last quantity
p)def select_symbols(t):return t['ticker']                                      # Return the symbol column directly
tickers:`AMD`META`AAPL`NVDA`IBM`GOOG`TSLA`NFLX`MSFT`ORCL`INTC`QCOM;             / Set the ticker universe
trades:([]ticker:n?tickers;qty:1+til n);                                        / Pair sampled symbols with increasing quantities
report:.p.get[`summarize;<];                                                    / Bind the summary reduction
keep:.p.get[`select_symbols;<];                                                 / Bind the column selector
expected:n+sum `AAPL=trades`ticker;                                             / Compute the reference in L
if[expected<>report trades;'"count"];                                           / Verify frequency and last quantity
if[not trades[`ticker]~`$keep trades;'"symbols"];                               / Check exported names after interning
record:{[name;fn]                                                               / both functions get the same table and the same number of rounds
 samples:{[f;i]start:.z.p;f trades;"j"$.z.p-start}[fn;] each til rounds;        / Time one call per round
 -1 "LPY ",name," 1 "," " sv string samples;                                    / ns per call, in the order they ran
 0N};                                                                           / Discard samples after printing
record["count";report];                                                         / the names are counted in Python and stay there
record["export";keep];                                                          / every name comes back to L as a string
rss:.p.qeval "__import__('resource').getrusage(0).ru_maxrss";                   / the whole process, so it includes the exported names
-1 "LPY PEAK_BYTES ",string rss*$[.z.o~`m64;1j;1024j];                          / macOS counts bytes, Linux KiB
-1 "LPY WORK OK";                                                               / all timings are printed: a reader can trust the set
exit 0                                                                          / end L here: without a script to follow it would wait for input
