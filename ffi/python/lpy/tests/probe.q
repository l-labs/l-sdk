/ Test: each way that data crosses, once, for a tracer. Needs NumPy.
\l ../p.q
inc:.p.eval["lambda x:x+1";<];                                                  / Bind a scalar increment
do[1000;inc 41j];                                                               / Warm up repeated calls
.p.set[`total;{x+y}];                                                           / Publish an L addition callback
cb:.p.eval["lambda:total(20,22)";<];                                            / Invoke it from a Python closure
if[42<>cb[];'"callback"];                                                       / Check the nested result
invoice:.p.eval "lambda *xs,**k:sum(xs)+sum(k.values())";                       / Sum arguments of both kinds
if[42<>invoice[.p.pyarglist 12#1j;.p.pykwargs `a`b!10 20];'"arguments"];        / Exercise a dozen positional values plus keywords
v:1048576?1000000000000000000j;                                                 / Generate a large long vector
exported:.p.q2py v;                                                             / Keep its Python representation
if[not v~.p.py2q exported;'"shared"];                                           / Verify the shared vector round trip
p)import numpy as np                                                            # imported late, so that a tracer sees the start without it
owned:.p.pyeval "np.arange(1048576,dtype=np.int64)";                            / Allocate independent Python storage
if[not (til 1048576)~.p.py2q owned;'"copied"];                                  / Verify the imported copy
affine:3000000000j+8191j*til 1048576;                                           / Generate a regular long sequence
if[not affine~.p.py2q .p.q2py affine;'"realized"];                              / Check conversion of a realized range
if[not (til 1024)~.p.eval "list(range(1024))";'"list"];                         / Convert a Python list of integers
syms:4096#`IBM;                                                                 / Repeat a single symbol
if[not syms~`$.p.py2q .p.q2py syms;'"symbols"];                                 / Reintern the returned names for comparison
named:.p.pyeval "lambda x,*,units:x*units";                                     / Require a keyword-only multiplier
params:(enlist `units)!enlist 6;                                                / Prepare one named argument
do[3; if[42<>.p.py2q .p.call[named;enlist 7;params];'"keyword"]];               / Check repeated raw calls with the same dictionary
-1 "LPY PROBE OK";                                                              / for the reader: an error above would have printed instead
exit 0                                                                          / end L here: without a script to follow it would wait for input
