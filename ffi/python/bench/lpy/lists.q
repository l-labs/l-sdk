/ Timing: a Python list or tuple of a million items becomes an L vector.
\l ../../lpy/p.q
n:$[0=count s:getenv`LPY_COUNT;1048576;"J"$s];                                  / a million unless the caller asks for another size
rounds:$[0=count s:getenv`LPY_ROUNDS;7;"J"$s];                                  / more rounds give a steadier median
-1 "LPY ROWS ",string n;                                                        / the timings below are for this many items
.p.set[`rows;n];                                                                / Make the length visible to Python
p)def integers(n):return list(range(4000000000,4000000000+n))                   # Generate integers wider than 32 bits
p)def prices(n):return [i*0.125 for i in range(n)]                              # Build a list of exact eighths
p)def flags(n):return tuple(i%2==0 for i in range(n))                           # Build an alternating boolean tuple
record:{[name;fn;expected]                                                      / Benchmark one sequence conversion
 raw:.p.pyeval fn;                                                              / Construct the object outside the timer
 if[not expected~.p.py2q raw;'"list result"];                                   / Check every converted element
 samples:{[arg;i]start:.z.p;.p.py2q arg;"j"$.z.p-start}[raw;] each til rounds;  / Time only conversion into L
 -1 "LPY ",name," 1 "," " sv string samples;                                    / Print one conversion time per round
 0N};                                                                           / Discard the timing vector after reporting
record["float";"prices(rows)";0.125*til n];                                     / Check float conversion
record["int";"integers(rows)";4000000000+til n];                                / Check long conversion
record["bool";"flags(rows)";0=(til n)mod 2];                                    / Check boolean conversion
rss:.p.qeval "__import__('resource').getrusage(0).ru_maxrss";                   / the whole process, so it includes the Python lists
-1 "LPY PEAK_BYTES ",string rss*$[.z.o~`m64;1j;1024j];                          / macOS counts bytes, Linux KiB
-1 "LPY WORK OK";                                                               / all timings are printed: a reader can trust the set
exit 0                                                                          / end L here: without a script to follow it would wait for input
