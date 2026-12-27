/ debug.q: L runs Python. Start it with a debug port, then attach an editor:
/   l debug.q -e 127.0.0.1:4711
/ Load the Python bridge
\l ../p.q
/ Load the function to debug from its own file
\l charge.q
p)from lpy import l                                                             # Reach the live L session from Python
p)l["quote"]=lambda px: l.charge(px, 2)                                         # Register a Python callback that calls L
.dbg.wait[];                                                                    / Hold here until an editor attaches
show quote 20;                                                                  / Go through Python into charge, then show 42
show @[quote;"bad";{x}];                                                        / Fail in charge: the editor stops there, then show the trapped error
exit 0                                                                          / end L, which closes the debug port as well
