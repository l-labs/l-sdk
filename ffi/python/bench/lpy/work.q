/ Timing: calls and vectors of several sizes. Needs NumPy.
\l ../../lpy/p.q
rounds:$[0=count s:getenv`LPY_ROUNDS;7;"J"$s];                                  / more rounds give a steadier median
measure:{[op;n]start:.z.p;do[n;op[]];"j"$(.z.p-start)};                         / Time repeated calls in nanoseconds
record:{[name;n;op]                                                             / Collect samples for one operation
 do[3;op[]];                                                                    / Warm up before measurement
 samples:{[f;k;i]measure[f;k]}[op;n] each til rounds;                           / Time an equal batch each round
 -1 "LPY ",name," ",string[n]," "," " sv string samples;                        / Print batch size and raw samples
 0N};                                                                           / Drop the sample vector after reporting
p)import numpy as np                                                            # imported before the first timing, so none includes it
n:$[0=count s:getenv`LPY_ROWS;1048576;"J"$s];                                   / a million unless the caller asks for another size
if[(n<1)|rounds<1;'"expected positive size and rounds"];                        / Reject empty workloads
reps:1|67108864 div n;                                                          / about 64 Mi rows in all, but one batch at least
-1 "LPY ROWS ",string n;                                                        / the timings below are for this many rows
.p.set[`rows;n];                                                                / Publish the length to Python
p)independent = np.arange(rows,dtype=np.int64)                                  # Allocate a Python-owned range
source:.p.pyget`independent;                                                    / Keep the object for repeated conversions
if[not (til n)~.p.py2q source;'"independent result"];                           / Verify every imported lane
record["owned";reps;{.p.py2q source}];                                          / NumPy owns the lanes, so L has to copy them
system "S 98131";                                                               / the same operands in every run
v:n?1000000000000000000j;                                                       / Build the first long vector
p)def plus1(x): return x+1                                                      # Define a simple elementwise operation
plus:.p.get[`plus1;<];                                                          / Bind the increment for L calls
if[not (1+v)~plus v;'"vector result"];                                          / Check the returned vector
record["add";reps;{plus v}];                                                    / NumPy makes a new array at each call
distance:.p.eval["lambda x,y:int(np.bitwise_xor.reduce(x^y))";<];               / Reduce elementwise XOR in Python
w:n?1000000000000000000j;                                                       / Generate the second input
expected:distance[v;w];                                                         / Save the pairwise checksum
p)xor = np.bitwise_xor.reduce                                                   # Select NumPy's XOR reduction
p)def checksum(x,y): return int(xor(x)^xor(y))                                  # Reduce inputs separately for comparison
checksum:.p.get[`checksum;<];                                                   / Bind the independent checksum
if[expected<>checksum[v;w];'"reduction"];                                       / Compare reduction orders
record["reduce";reps;{distance[v;w]}];                                          / two columns in, one number out
tab:([]left:v;right:w);                                                         / Pack both vectors as columns
fromtab:.p.eval["lambda t:int(np.bitwise_xor.reduce(t['left']^t['right']))"     / The same checksum, its operands read from a table
 ;<];                                                                           / Its result arrives as an L value
if[expected<>fromtab tab;'"table"];                                             / Verify the table checksum
record["table";reps;{fromtab tab}];                                             / as "reduce", with a table around the operands
echo:.p.eval["lambda t:t";<];                                                   / Return both columns unchanged
if[not tab~{$[98h=type x;x;flip x]}echo tab;'"table result"];                   / Check the table round trip
record["echo";4*reps;{flip echo tab}];                                          / so cheap a call needs more of them
updatecol:.p.eval["lambda t:dict(left=t['left'],right=t['right']+1)";<];        / Increment only the right column
changed:flip updatecol tab;                                                     / Reassemble the transformed columns
if[not ((changed`left)~v)&(changed`right)~w+1;'"changed column"];               / Check both retained and changed values
record["update";reps;{flip updatecol tab}];                                     / one column goes back as it came, the other is new
rss:.p.qeval "__import__('resource').getrusage(0).ru_maxrss";                   / the whole process, so it includes the inputs
-1 "LPY PEAK_BYTES ",string rss*$[.z.o~`m64;1j;1024j];                          / macOS counts bytes, Linux KiB
if[0<count getenv `LPY_INTO;                                                    / Optionally measure direct output buffers
 add:.p.import[`numpy;`add];                                                    / Import NumPy addition
 if[not (1+v)~.p.into[add;v;1];'"direct result"];                               / Check the direct output vector
 record["into";reps;{.p.into[add;v;1]}];                                        / L's memory is the output, so nothing is handed over
 direct:{[t]([]left:t`left;right:.p.into[add;t`right;1])};                      / Rebuild a table using direct output
 if[not changed~direct tab;'"direct column"];                                   / Compare both table construction paths
 record["direct";reps;{direct tab}]];                                           / as "update", but written into L's memory
-1 "LPY WORK OK";                                                               / all timings are printed: a reader can trust the set
exit 0                                                                          / end L here: without a script to follow it would wait for input
