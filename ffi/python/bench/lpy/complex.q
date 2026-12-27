/ Timing: calls with packed, keyword and nested arguments.
\l ../../lpy/p.q
rounds:$[0=count s:getenv`LPY_ROUNDS;7;"J"$s];                                  / more rounds give a steadier median
measure:{[op;k]start:.z.p;do[k;op[]];"j"$(.z.p-start)};                         / Time a batch in nanoseconds
record:{[name;n;op]                                                             / Collect one series per argument style
 if[not 42~op[];'"bad result"];                                                 / Validate the call before timing
 samples:{[f;k;i]measure[f;k]}[op;n] each til rounds;                           / Repeat the same batch each round
 -1 "LPY ",name," ",string[n]," "," " sv string samples;                        / Print the operation count and raw timings
 0N};                                                                           / Finish without returning a sample array
.p.set[`fee;{x+y}];                                                             / Expose addition for a nested callback
p)def price(a,/,b,*xs,scale=1,**k):return (a+b+sum(xs))*scale+sum(k.values())   # Combine positional values, scale and named charges
p)def settle(*xs,**kw): return fee(price(*xs,**kw),1)                           # Call L to add the final fee
price:.p.get[`price;<];                                                         / Bind the pricing function with converted results
settle:.p.get[`settle;<];                                                       / Bind the nested callback path
kwargs:`scale`fee`tax!3 5 7;                                                    / Prepare named charges
record["named";10000;                                                           / Time a wrapper made for each keyword at every call
 {price[1;2;3;4;.p.pykw[`scale;3];.p.pykw[`fee;5];.p.pykw[`tax;7]]}];           / 10 scaled by 3, and two charges: 42
record["expanded";10000;{price[1;.p.pyarglist 2 3 4;.p.pykwargs kwargs]}];      / Expand both positional and keyword collections
extra:.p.pyarglist 2 3 4;                                                       / Cache positional expansion
opts:.p.pykwargs kwargs;                                                        / Cache keyword expansion
record["reuse";10000;{price[1;extra;opts]}];                                    / Measure reuse of both wrappers
adj:.p.pykwargs `scale`fee`tax!3 5 6;                                           / Reduce tax to offset the callback fee
record["callback";10000;{settle[1;extra;adj]}];                                 / Include the return trip through L
raw:.p.pyget`price;                                                             / Keep the Python callable unconverted
record["raw";10000;{.p.py2q .p.call[raw;1 2 3 4;kwargs]}];                      / Time explicit invocation and conversion
many:.p.pyarglist 12#1j;                                                        / Prepare twelve positional arguments
record["many";10000;{price[many;.p.pykw[`scale;3];.p.pykw[`fee;6]]}];           / Exercise the larger argument list
rss:.p.qeval "__import__('resource').getrusage(0).ru_maxrss";                   / the whole process, so it includes the interpreter
-1 "LPY PEAK_BYTES ",string rss*$[.z.o~`m64;1j;1024j];                          / macOS counts bytes, Linux KiB
-1 "LPY WORK OK";                                                               / all timings are printed: a reader can trust the set
exit 0                                                                          / end L here: without a script to follow it would wait for input
