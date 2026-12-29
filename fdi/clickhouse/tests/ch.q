/ ch.q: t.q, and the plugin loaded from the folder above. The load binds the
/ library ($L_CH_LIB, or the one cargo built) or ends in 'ch-lib.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"t.q"          / beside the script, wherever L was started
e:@[{system"l ",x;`ok};dir,"../ch.q";{x}]                                       / a failed load is said and counted, not skipped
if[not`ok~e;-1"ch.q does not load: ",e;exit 1]                                  / without the library nothing after this means anything
fresh:{.ch.clear[];.ch.st0[];}                                                  / no column from an earlier read, every counter 0
na:{`#$[(type x)within 20 76h;value x;x]}                                       / a column without its attribute and its enumeration
nt:{$[98h=type x;flip na each flip x;x]}                                        / a table without them
ua:{t:type x;$[98h=t;flip ua each flip x;99h=t;(ua key x)!ua value x;           / an answer without attributes, the types as they are:
 0h=t;ua each x;0h>t;x;`#x]}                                                    / a table, a dictionary, a list of lists, an atom, a list
eq:{(-8!x)~-8!y}                                                                / equal to the last bit, types and attributes too
bud:{[b;f;x]o:.ch.budget;.ch.budget:b;r:f x;.ch.budget:o;r}                     / f x under a budget of b bytes
