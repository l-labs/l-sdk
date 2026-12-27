/ Timing: NumPy on large vectors, for a tracer. Needs NumPy.
\l ../../lpy/p.q
p)import numpy as np                                                            # Load NumPy for the profiled kernels
system "S 98131";                                                               / the same operands in every run, so traces compare
n:$[0=count s:getenv`LPY_ROWS;1048576;"J"$s];                                   / a million unless the caller asks for another size
reps:$[n>1048576;2;128];                                                        / past a million rows two passes give the tracer enough samples
v:n?1000000000000000000j;                                                       / Generate the left operand
w:n?1000000000000000000j;                                                       / Generate an independent right operand
plus:.p.eval["lambda x:x+1";<];                                                 / Bind elementwise addition
distance:.p.eval["lambda x,y:int(np.bitwise_xor.reduce(x^y))";<];               / Reduce pairwise XOR to a scalar
if[not (1+v)~plus v;'"bad vector"];                                             / Check every increment
if[0=distance[v;w];'"same input"];                                              / Require a nonzero checksum
tab:([]left:v;right:w);                                                         / Group the operands as columns
fromtab:.p.eval "lambda t:int(np.bitwise_xor.reduce(t['left']^t['right']))";    / Apply the same reduction through column lookup
echo:.p.eval "lambda t:t";                                                      / Return the table unchanged
updatecol:.p.eval "lambda t:dict(left=t['left'],right=t['right']+1)";           / Replace only the right column
add:.p.import[`numpy;`add];                                                     / Get the ufunc for direct output
do[reps;plus v;distance[v;w];.p.into[add;v;1]];                                 / Profile arithmetic, reduction and output allocation
do[reps;fromtab tab;flip echo tab;flip updatecol tab];                          / Profile table reads and transformations
p)def shifted(n,x): a=x+n;return dict(bid=a,ask=a)                              # Return the same temporary twice
shift:.p.get`shifted;                                                           / Bind the duplicate-output function
dup:shift[3;v];                                                                 / Shift both prices by three
if[not dup[`bid]~dup`ask;'"duplicate"];                                         / Check that aliases agree
mkt:([]flag:n#1b;px:v);                                                         / Mix booleans and longs
move:.p.eval "lambda t:t['px']+1";                                              / Select and increment prices
if[not (first move mkt)~1+first v;'"mixed"];                                    / Check the first mixed-table result
-1 "LPY PROFILE OK";                                                            / for the reader: an error above would have printed instead
exit 0                                                                          / end L here: without a script to follow it would wait for input
