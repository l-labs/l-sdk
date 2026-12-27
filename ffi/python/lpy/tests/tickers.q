/ Test: a table with symbols changes a column in Python. Needs NumPy.
\l ../p.q
system "S 318921";                                                              / the same trades in every run
n:$[0=count s:getenv`LPY_ROWS;1048576;"J"$s];                                   / a million unless the caller asks for another size
tickers:`AMD`META`AAPL`NVDA`IBM`GOOG`TSLA`NFLX`MSFT`ORCL`INTC`QCOM;             / twelve names, so each repeats many times
trades:([]id:n?1000000000000000000j;ticker:n?tickers;px:n?1.;flag:n#1b);        / Build a table with four lane types
hits:sum `AAPL=trades`ticker;                                                   / Compute the reference frequency
p)import numpy as np                                                            # for shares_memory, which tells a view from a copy
p)book=l.trades                                                                 # Read the live trade table
p)symbols=book['ticker']                                                        # Borrow the symbol column
p)assert len(symbols)==len(book)                                                # Check one ticker per row
p)assert symbols.count('AAPL')==l.hits and 'bad' not in symbols                 # Verify frequency and absent-name lookup
p)l["storedSym"]=symbols                                                        # Send the column back to L
if[not storedSym~trades`ticker;'"symbols"];                                     / Preserve the exact symbol sequence
p)l["change"]=lambda t:t.replace(px=lambda v:(v+1.).reshape(-1))                # Register a price-only transform
updated:change trades;                                                          / Run the Python update
if[not (updated`px)~1.+trades`px;'"price"];                                     / Check every price increment
if[not (updated`flag)~trades`flag;'"flag"];                                     / Keep boolean values intact
if[not (updated`ticker)~trades`ticker;'"ticker"];                               / Preserve ticker order
p)assert np.shares_memory(book['id'], l.updated['id'])                          # Require untouched identifiers to share storage
p)l["full"]=memoryview(book["id"].reshape(-1))                                  # Publish a reshaped buffer of identifiers
p)same=book.replace(ticker=l("{x}"))                                            # Use an L identity callback on the symbols
p)assert same["ticker"]==symbols                                                # Check that identity preserves the names
if[not full~trades`id;'"slice"];                                                / Verify the complete buffer in L
both:([]id:trades`id;px:trades`px);                                             / Keep just the numeric columns
tick:.p.eval "lambda t:(t['px']+1.).reshape(-1)";                               / Return a flat view of adjusted prices
if[not (tick both)~updated`px;'"type"];                                         / Compare the numeric-only transform
p)l["nextPx"]=lambda t:(t['px']+1.).reshape(-1)                                 # Register the same operation through the namespace
if[not (nextPx trades)~updated`px;'"column"];                                   / Check results on the mixed table
p)def pairPx(t): a=t['px']+1.; return dict(a=a,b=t['px']-1.,c=a[:])             # Return two increments sharing storage and one decrement
p)l["pairPx"]=pairPx                                                            # Publish the three-column function
pair:pairPx trades;                                                             / Collect all three results
if[not (pair`a)~updated`px;'"pair"];                                            / Verify the first increment
if[not (pair`c)~updated`px;'"repeat"];                                          / Verify its aliased view
if[not (pair`b)~(trades`px)-1.;'"pair"];                                        / Verify the independent decrement
-1 "LPY TICKERS OK";                                                            / test.py looks for exactly this line
exit 0                                                                          / end L here: without a script to follow it would wait for input
