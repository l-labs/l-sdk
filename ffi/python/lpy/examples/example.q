/ Call Python from L: functions, a table, NumPy, a callback and packed
/ arguments. Needs NumPy in that Python. Run it in this folder:
/   l example.q -q
/ It shows 42, 200, the table with each price one higher, and 42.
\l ../p.q
inc:.p.eval "lambda x: x + 1";                                                  / Turn a Python increment into a callable
show inc 41                                                                     / shows 42: a Python function applied like one of L's
trades:([]qty:2 3 4;price:10 20 30);                                            / Pair quantities and prices
p)def total(t): return int(t['qty'] @ t['price'])                               # Compute the invoice by dot product
total:.p.get`total;                                                             / Look up the Python function
show total trades                                                               / Print the total for all trades
adjust:.p.eval "lambda t:dict(qty=t['qty'],price=t['price']+1)";                / Raise each price while preserving quantities
revised:flip adjust trades;                                                     / Turn the returned columns into a table
show revised                                                                    / shows prices 11 21 31 and the old quantities
add:.p.import[`numpy;`add];                                                     / Import the addition ufunc
direct:([]qty:trades`qty;price:.p.into[add;trades`price;1]);                    / Write new prices directly into L storage
if[not revised~direct;'"price mismatch"];                                       / the copying and the in-place way must agree
.p.set[`twice;{x+x}];                                                           / Expose an L callback to Python
show .p.qeval "twice(21)"                                                       / Call back into L from Python
p)def invoice(a,/,b,*xs,scale=1,**k):return (a+b+sum(xs))*scale+sum(k.values()) # the bill at a scale, plus any named fees
bill:.p.get`invoice;                                                            / Bind the flexible invoice function
extras:.p.pyarglist 2 3 4;                                                      / Pack the remaining positional values
opts:.p.pykwargs `scale`fee!3 12;                                               / Set the multiplier and fee
if[42<>bill[1;extras;opts];'"keyword call"];                                    / Verify argument expansion and arithmetic
exit 0                                                                          / end L here: without a script to follow it would wait for input
