/ fit.q: a query of L that calls NumPy once a symbol. Needs NumPy in that Python.
/ Run it in this folder:
/   l fit.q -q
/ It shows the slope and the start of a straight line through each one's prices.
\l ../p.q
trades:([]sym:`IBM`AMD`IBM`AMD`IBM;t:0 0 1 1 2;px:10 7 12 6.5 14);              / IBM gains 2 a step, AMD loses a half
fit:.p.import[`numpy;`polyfit];                                                 / A function of NumPy, bound once
line:{[t;px]fit[t;px;1]};                                                       / Slope and start of the line that fits best
r:select l:line[t;px] by sym from trades;                                       / One call to Python for each symbol
r:select sym,slope:l[;0],start:l[;1] from 0!r;                                  / Its two numbers, a column each
show update slope:.01*"j"$100*slope,start:.01*"j"$100*start from r;             / AMD -0.5 and 7, IBM 2 and 10, rounded to cents
if[any 1e-9<abs raze(r`slope`start)-(-.5 2;7 10);'"fit"];                       / The same, checked
exit 0                                                                          / End L here: without a script to follow it would wait for input
