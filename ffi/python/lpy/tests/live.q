/ Test: Python reads L's tables and calls its functions, a million rows.
\l ../p.q
system "S 2046";                                                                / the same prices in every run
n:1048576;                                                                      / 1048576 rows, so eight MiB of prices
trades:([]px:n?1000000000000000000j;qty:n#1b);                                  / Pair long prices with boolean quantities
charge:{x+y};                                                                   / Define a function for Python to call
p)import lpy                                                                    # for lpy.Table, the type that l.trades must have
p)book=l.trades                                                                 # Read the live table
p)assert isinstance(book,lpy.Table) and len(book)==1048576                      # Check its wrapper and row count
p)px=book["px"]                                                                 # Borrow the price column
p)assert len(px)==len(book) and book["px",0]==px[0]                             # Compare column and cell reads
p)assert book["qty",-1] is True                                                 # Check negative indexing and boolean conversion
p)l["saved"]=book                                                               # Publish the table under a second name
p)assert l("saved~trades")                                                      # Require equal L tables
p)f=l.charge                                                                    # Keep a bound L function
p)assert all(f(i,42-i)==42 for i in range(100))                                 # Repeat calls with varying inputs
p)assert l.call("charge",40,2)==42                                              # the same function by its name, looked up at each call
p)assert l("{x+y}",40,2)==42                                                    # Evaluate and call a lambda
p)l["price"]=lambda x:f(x,2)                                                    # Register a callback using the bound function
p)assert l("price 40")==42                                                      # Exercise nested evaluation
if[not (@[.p.eval;"l('missingValue')";{x}])like"*missingValue*";'"error"];      / Keep the missing name in the propagated error
-1 "LPY LIVE OK";                                                               / for the reader: an error above would have printed instead
exit 0                                                                          / end L here: without a script to follow it would wait for input
