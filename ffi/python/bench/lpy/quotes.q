/ Timing: a function of a table of eight million quotes. Needs NumPy.
\l ../../lpy/p.q
n:$[0=count s:getenv`LPY_ROWS;8388608;"J"$s];                                   / eight million unless the caller asks for another size
rounds:$[0=count s:getenv`LPY_ROUNDS;5;"J"$s];                                  / more rounds give a steadier median
system "S 318921";                                                              / the same quotes in every run
p)import numpy as np                                                            # Load NumPy before measuring memory
p)import resource                                                               # for the peak memory of this process
p)def high(): return resource.getrusage(0).ru_maxrss                            # Expose the resident high-water mark
unit:$[.z.o~`m64;1j;1024j];                                                     / macOS counts bytes, Linux KiB
-1 "LPY ROWS ",string n;                                                        / the timings below are for this many quotes
peak:.p.get[`high;<];                                                           / Bind the memory sampler
-1 "LPY READY_BYTES ",string peak[]*unit;                                       / what L, Python and NumPy take before any data
make:{x?1000000000000000000j};                                                  / all six columns are longs of equal cost
quotes:([]seq:make n;ts:make n;inst:make n;bid:make n;ask:make n;size:make n);  / Build six independent quote columns
-1 "LPY INPUT_BYTES ",string peak[]*unit;                                       / peak with the quotes, before the first update
p)def reprice(q,/,ticks=1): return dict(q,bid=q['bid']+ticks)                   # Shift bids and retain other columns
p)def widen(q,/,n):return dict(q,bid=q['bid']+n,ask=q['ask']-n)                 # Move bids up and asks down
wide:0<count getenv`LPY_WIDE;                                                   / Select the two-column variant when requested
reprice:.p.get[$[wide;`widen;`reprice];<];                                      / Bind the selected update
adjust:{flip reprice[x;2]};                                                     / Apply two ticks and rebuild the table
begin:.z.p;                                                                     / Start the first-call timer
result:adjust quotes;                                                           / Retain the first result for validation
-1 "LPY first 1 ",string "j"$.z.p-begin;                                        / Report first-call latency
-1 "LPY LIVE_BYTES ",string peak[]*unit;                                        / Measure peak usage with the result live
if[not (cols quotes)~cols result;'"columns"];                                   / Preserve column order and names
verify:{[src;dst;off]                                                           / Check one block of adjusted prices
 i:off+til 65536&n-off;                                                         / Bound scratch space and clip the final block
 if[not (dst i)~2+src i;'"price"];                                              / Require a two-tick increase
 1b};                                                                           / Return success for the block
verify[quotes`bid;result`bid;] each 65536*til 1+(n-1) div 65536;                / Check the bid side in blocks
if[wide;verify[result`ask;quotes`ask;] each 65536*til 1+(n-1) div 65536];       / Reverse the comparison for falling asks
unchanged:$[wide;`seq`ts`inst`size;`seq`ts`inst`ask`size];                      / Select columns that should pass through
if[not all {result[x]~quotes[x]} each unchanged;'"column"];                     / Compare all untouched values
result:();                                                                      / its memory must not count in the timed rounds
measure:{[i]start:.z.p;v:adjust quotes;("j"$.z.p-start)};                       / Time a single warm update
samples:measure each til rounds;                                                / Repeat for the requested rounds
-1 "LPY reprice 1 "," " sv string samples;                                      / ns per update, in the order they ran
-1 "LPY PEAK_BYTES ",string peak[]*unit;                                        / the high-water mark over all rounds
-1 "LPY WORK OK";                                                               / all timings are printed: a reader can trust the set
exit 0                                                                          / end L here: without a script to follow it would wait for input
