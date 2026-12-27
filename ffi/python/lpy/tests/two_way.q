/ Test: L and Python call each other and share names and tables.
\l ../p.q
check:{if[not x;'"lPy two-way"];1b};                                            / Raise a recognizable failure on a false result
charge:{x+y};                                                                   / replaced below, to tell a captured function from the current one
points:40;                                                                      / read, then changed, from Python
p)import lpy                                                                    # the module itself, for its types and for lpy.l
p)from lpy import l                                                             # the same session under the short name a user would import
p)assert lpy.l is l and l("points+2")==42                                       # Check session identity and source evaluation
p)assert l.eval("points")==40 and l["points"]==40                               # Compare evaluation with key access
p)add=l.charge                                                                  # Capture addition before rebinding
p)assert l.call("charge", 40, 2)==add(40, 2)==42                                # Compare named and bound calls
p)assert l("{x*y}",6,7)==42                                                     # Call an anonymous L function
p)l["points"]=42                                                                # Update the scalar from Python
check 42~points                                                                 / Read the new value from L
charge:{x*y};                                                                   / Replace addition with multiplication
p)assert add(40,2)==l.charge(6,7)==42                                           # Distinguish captured and current functions
p)l["cost"]=lambda x:l.charge(x,6)                                              # Register a Python callback that calls L
check 42~cost 7                                                                 / Invoke the callback from L
check 42~.p.eval "l('cost 7')"                                                  / Run a nested evaluation through Python
p)l["quotes"]=lpy.Table(sym=lpy.Symbols(['IBM','AMD']),px=[40,2])               # Build typed quotes in Python
check 98h~type quotes                                                           / Require an L table
check `IBM`AMD~quotes`sym                                                       / Preserve symbol values and order
check 42~sum quotes`px                                                          / Check numeric conversion
p)t=l.quotes                                                                    # Read the table back in Python
p)assert type(t) is lpy.Table and type(t['sym']) is lpy.Symbols                 # Check both wrapper types
p)l["copyq"]=t                                                                  # Publish the wrapped table again
check quotes~copyq                                                              / Compare the original and copy
p)assert l.sum(t['px'])==42                                                     # Pass a column to an L reduction
check 42~.p.eval "l('sum exec px from quotes')"                                 / Run a query through the Python session
check (@[.p.eval;"l('badUnknown')";{x}])like"*badUnknown*"                      / Keep the missing name in the error
check 42~.p.eval "l('41+1')"                                                    / Verify recovery after the lookup failure
-1 "LPY TWO WAY OK";                                                            / test.py looks for exactly this line
exit 0                                                                          / end L here: without a script to follow it would wait for input
