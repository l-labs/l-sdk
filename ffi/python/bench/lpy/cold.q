/ Timing: the first call into Python, then NumPy's import. Needs NumPy.
start:.z.p;                                                                     / loading p.q finds Python and opens it, so the clock starts before that
\l ../../lpy/p.q
if[42<>.p.qeval "6*7";'"first call"];                                           / a wrong answer would make the time worthless
firstcall:.z.p;                                                                 / Separate startup from array setup
p)import numpy as np                                                            # Include NumPy import in the second interval
if[42<>.p.qeval "int(np.array([40,2]).sum())";'"first array"];                  / Validate the first reduction
end:.z.p;                                                                       / taken before any printing, which would add to the second interval
-1 "LPY first 1 ",string "j"$firstcall-start;                                   / loading and starting Python, in ns
-1 "LPY numpy 1 ",string "j"$end-firstcall;                                     / import and first array call, in ns
-1 "LPY WORK OK";                                                               / all timings are printed: a reader can trust the set
exit 0                                                                          / end L here: without a script to follow it would wait for input
