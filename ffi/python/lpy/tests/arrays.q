/ Test: an array made by lpy.array keeps its address in L. Needs NumPy.
\l ../p.q
n:$[0=count s:getenv`LPY_ROWS;1048576;"J"$s];                                   / Choose the vector length from the environment
p)from lpy import array, Table, l                                               # what the script calls inside Python: the factory, tables, and L itself
p)import numpy as np                                                            # Use NumPy to allocate the input
p)addresses=[]                                                                  # Track the original allocation
p)def make(n): a=np.arange(n);addresses.append(a.ctypes.data);return a          # Save the address before returning the range
p)v=array(make,l.n)                                                             # Create the array through the factory
p)l['batch']=Table(seq=v)                                                       # Publish it as a table column
p)assert not v.flags.writeable                                                  # a writable view would let Python change L's column behind its back
p)assert addresses[0]==v.ctypes.data==l.batch["seq"].ctypes.data                # Verify that all three views share one address
p)l["rawSeq"]=memoryview(v)                                                     # Export a buffer over the same data
if[not rawSeq~batch`seq;'"buffer"];                                             / Compare the buffer and table values
p)def feat(a): return dict(pos=a>0,w=a.astype('float32'),h=a[::2].copy())       # Produce a mask, float weights and alternate rows
p)l["features"]=lambda t:feat(t["seq"])                                         # Expose the transform to L
r:features batch;                                                               / Apply it to the full batch
if[not r[`pos]~rawSeq>0;'"bits"];                                               / Check the boolean mask
if[not r[`w]~"e"$rawSeq;'"weight"];                                             / Check single precision conversion
if[not r[`h]~2*til (1+n) div 2;'"half"];                                        / Include the final even index for odd lengths
-1 "LPY ARRAYS OK";                                                             / for the reader: an error above would have printed instead
exit 0                                                                          / end L here: without a script to follow it would wait for input
