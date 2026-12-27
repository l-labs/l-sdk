/ Test: every NumPy type and layout, into L and back. Needs NumPy.
\l ../p.q
check:{if[not x;'"lpy numpy check"];1b};                                        / Signal the first failed array check
p)import numpy as np                                                            # p.q itself works without it
p)import sys                                                                    # for sys.modules, which shows what NumPy's import pulled in
check 1b~.p.qeval "'pyarrow' not in sys.modules"                                / Keep Arrow optional for NumPy users
check 42~.p.eval["lambda x:int((x+1).sum())";<]10 20 9                          / Convert a Python integer reduction
check 42~.p.eval["lambda x:x.sum()";<]10 20 12                                  / Convert a NumPy scalar sum
check 42~.p.eval["lambda t:(t['a']+t['b']).sum()";<]([]a:10 11;b:4 17)          / Add columns before reducing
check 1 2 3i~.p.eval "np.arange(1,4,dtype='int32')"                             / Preserve 32-bit integer width
check 0 2 4 6~.p.eval "np.arange(8)[::2]"                                       / Gather every other lane
check 4 3 2 1 0~.p.eval "np.arange(5)[::-1]"                                    / Honor a negative stride
check 3.5~.p.eval "np.float64(3.5)"                                             / Read a double scalar
check 42i~.p.eval "np.int32(42)"                                                / Read a signed 32-bit scalar
check (0 3;1 4;2 5)~.p.eval "np.arange(6).reshape((2,3)).T"                     / Follow transposed matrix strides
check (2 1 0;5 4 3)~.p.eval "np.arange(6).reshape((2,3))[:,::-1]"               / Reverse columns within each row
x:262144?1000000000000000000j;                                                  / Build a large long vector
.p.set[`a;x];                                                                   / Publish it as a Python array
check 1b~.p.eval "a.flags.c_contiguous and not a.flags.writeable"               / Require contiguous read-only storage
check 1b~.p.eval "not a.flags.owndata"                                          / Keep ownership with L
check 1b~.p.eval "isinstance(a,np.ndarray)"                                     / Check the NumPy wrapper
check 1b~.p.eval["lambda y:y.ctypes.data==a.ctypes.data";<]x                    / Compare addresses on repeated export
check 1b~.p.eval["lambda y:y.ctypes.data==a.ctypes.data";<].p.get`a             / Check sharing after a round trip
check x~.p.eval "a.view()"                                                      / Read a full array view
check (3#x)~.p.eval "a[:3]"                                                     / Honor a short slice
check 1b~.p.eval["lambda y:y.ctypes.data!=a.ctypes.data";<].p.eval "a.copy()"   / Distinguish independent storage by address
check (x+1)~.p.eval "a+1"                                                       / an array that NumPy has just made, not one lent by L
add:.p.import[`numpy;`add];                                                     / a ufunc can write to a given place, which .p.into needs
check (x+1)~.p.into[add;x;1]                                                    / Write the sum directly into L storage
check 0=count .p.into[add;0#0j;1]                                               / Accept a zero-length output
tab:([]a:x;b:x+1);                                                              / Pair original and shifted columns
.p.set[`tab;tab];                                                               / Expose both columns together
check 1b~.p.eval "tab['a'].ctypes.data==a.ctypes.data"                          / Share the original left column
check 1b~.p.eval "all(not c.flags.writeable for c in tab.values())"             / Protect all borrowed columns
change:.p.eval "lambda t:dict(a=t['a'],b=t['b']+1)";                            / Replace just the second column
updated:flip change tab;                                                        / Rebuild the table in L
check x~updated`a                                                               / Verify the retained data
check (x+2)~updated`b                                                           / Include both increments
check 1b~.p.eval["lambda v:v.ctypes.data==a.ctypes.data";<]updated`a            / Keep the untouched column at its original address
tab:();                                                                         / Drop the original L table
updated:();                                                                     / Release the updated table too
check 1b~.p.eval "np.array_equal(tab['b'],tab['a']+1)"                          / Keep Python columns valid after both drops
p)def keep(x,out): global outview; outview=memoryview(out)                      # Deliberately retain a view of the output
retains:.p.get`keep;                                                            / Look up the retaining callback
check (@[{.p.into[retains;x]};1 2 3;{x}])like"*held by Python*"                 / Reject a buffer that escaped the fill
p)del outview                                                                   # Release the leaked view
check (@[.p.qeval;"a.setflags(write=True)";{x}])like"*ValueError*"              / Prevent writes through a borrowed array
p)b = np.arange(5)                                                              # Create a mutable Python range
copy:.p.get`b;                                                                  / Import its current values
p)b[:] = -1                                                                     # Overwrite the Python source
check copy~til 5                                                                / Keep the L snapshot independent
check 1b~.p.eval "b.flags.writeable"                                            / Leave the source writable
check (@[.p.qeval;"np.arange(4,dtype='>i8')";{x}])like"*TypeError*"             / Reject nonnative byte order
dt:"np.timedelta64(1,'Y')";                                                     / A span of a year, which no L type counts
check (@[.p.qeval;dt;{x}])like"*TypeError*"                                     / Check the temporal conversion error
check (@[.p.qeval;"np.zeros((2,2,2))";{x}])like"*TypeError*"                    / Reject rank three
check 42~.p.qeval "6*7"                                                         / Verify recovery after type errors
p)def keepresult(x): global keep; keep=x+1; return keep                         # Keep the whole result in Python
held:.p.get`keepresult;                                                         / Bind the retaining producer
frozen:held x;                                                                  / Take an L snapshot
p)keep[:]=0                                                                     # Overwrite the retained array
check frozen~x+1                                                                / Protect the snapshot from later writes
p)def holdslice(x): global part; a=x+1; part=a[::2]; return a                   # Retain only alternate elements
slice:.p.get`holdslice;                                                         / Bind the slice producer
frozen:slice x;                                                                 / Import its full result
p)part[:]=-1                                                                    # Mutate the strided alias
check frozen~x+1                                                                / Keep all original increments
p)def holdmap(x): global m; m={'p':x+1}; return m                               # Retain a mapping containing the result
holdmap:.p.get`holdmap;                                                         / Bind the mapping producer
frozen:holdmap x;                                                               / Snapshot the returned dictionary
p)m['p'][:]=0                                                                   # Overwrite its Python column
check (frozen`p)~x+1                                                            / Keep the L column independent
p)def resize(x): a=x+1;a.resize(3,refcheck=False);return a                      # Shrink the allocation before returning it
shorten:.p.get`resize;                                                          / Bind the resizing function
check ((3#x)+1)~shorten x                                                       / Honor the final array length
p)def reverse(x): return (x+1)[::-1]                                            # Reverse a newly allocated result
back:.p.get`reverse;                                                            / Bind the negative-stride case
check (reverse x+1)~back x                                                      / Preserve logical element order
p)def failout(x): a=x+1; raise ValueError('output failed')                      # Raise after allocating an output
failout:.p.get`failout;                                                         / Bind the failing operation
check (@[failout;x;{x}])like"*output failed*"                                   / Keep the exception text across the boundary
p)core=np._core if int(np.__version__.split(".")[0])>=2 else np.core            # Locate the core module across NumPy versions
p)handler=getattr(core.multiarray,"get_handler_name",lambda:"default_allocator")# an old NumPy cannot name its allocator
/ the policy stays installed between calls: lPy's, unarmed (NumPy's heap)
check 1b~.p.eval "handler() in ('lPy','default_allocator')"                     / Check the active allocation policy
check 1b~.p.eval "np.arange(3).sum()==3"                                        / Confirm ordinary allocation still works
p)import threading                                                              # Enable cross-thread release
p)def dropall(): global m,part,keep;del m,part,keep                             # Drop the retained Python aliases together
p)t=threading.Thread(target=dropall);t.start();t.join()                         # Run cleanup on another thread and wait
check 42~.p.eval "6*7"                                                          / the arrays freed on the other thread did not harm the session
zeros:.p.eval "lambda v:np.zeros_like(v)";                                      / Allocate matching zero-filled storage
check ((count x)#0j)~zeros x                                                    / Require a zero in every lane
pos:.p.eval "lambda v:v+1";                                                     / Prepare the inner increment
.p.set[`again;{pos x}];                                                         / Expose it through an L callback
recur:.p.eval "lambda x:again(x)";                                              / Reenter Python through the callback
check (x+1)~recur x                                                             / Check the nested allocation result
twice:.p.eval "lambda v:(v+1)*2";                                               / Chain two allocating operations
check (2*x+1)~twice x                                                           / the array between the two steps is gone when L reads this one
p)def both(v): global mid; mid=v+1; return dict(a=mid,b=v-1,c=mid)              # Return a retained array twice plus a separate result
two:.p.get`both;                                                                / Bind the multi-output case
bundle:two x;                                                                   / Import all three columns
p)mid[:]=99                                                                     # Mutate the shared Python object
check (bundle`a)~x+1                                                            / Verify the first snapshot
check (bundle`b)~x-1                                                            / Check the independent decrement
check (bundle`c)~x+1                                                            / Verify the repeated snapshot
p)del mid                                                                       # Release the retained intermediate
p)def shifted(n,x): a=x+n;return dict(bid=a,ask=a)                              # Give bid and ask one common array
shift:.p.get`shifted;                                                           / Bind the shared-column producer
dup:shift[3;x];                                                                 / Apply a three-unit shift
check (dup`bid)~x+3                                                             / Check the bid values
check dup[`ask]~dup`bid                                                         / Require equal initial quotes
dup[`bid;1]:0;                                                                  / Change one returned bid
check dup[`ask]~x+3                                                             / Protect asks from the bid write
mkt:([]flag:(count x)#1b;px:x);                                                 / Combine boolean and long columns
move:.p.eval "lambda q:q['px']+5";                                              / Select prices from the mixed table
check (x+5)~move mkt                                                            / Verify numeric column selection
p)def spill(x):return {str(i):x+i for i in range(12)}                           # Produce twelve separate arrays
spread:.p.get`spill;                                                            / Bind the larger output case
many:spread x;                                                                  / Collect the result dictionary
check 12=count many                                                             / Require every output
check all {[i]((value many)i)~x+i} each til 12                                  / Check each column against its offset
p)def scratch(x):a=np.empty(len(x),object);a[:]=None;return x+2                 # Allocate temporary object storage beside numeric data
scratch:.p.get`scratch;                                                         / Bind the mixed allocation path
check (x+2)~scratch x                                                           / Check the numeric result survives cleanup
same:.p.eval "lambda y:y.ctypes.data==a.ctypes.data";                           / Compare data pointers with the original export
check same .p.eval "a[:]"                                                       / Share a complete slice
check same .p.eval "a.view().reshape(-1)"                                       / Share a full reshaped view
check not same .p.eval "a[1:]"                                                  / Separate a slice with a shifted start
check not same .p.eval "a[::-1]"                                                / Separate reversed storage
p)def retainview(x): global stored; stored=x+5;return stored.reshape(-1)        # Keep the base of a returned view
holdview:.p.get`retainview;                                                     / Bind the retained-base case
snapshot:holdview x;                                                            / Snapshot the reshaped result
p)stored[:]=0                                                                   # Mutate its retained base
check (x+5)~snapshot                                                            / Protect the imported view from later writes
p)def resultview(x): return (x+3).view().reshape(-1)                            # Return a view of a temporary
viewfn:.p.get`resultview;                                                       / Bind the temporary-view case
check (x+3)~viewfn x                                                            / Keep data valid after the temporary expires
mixed:([]id:x;px:count[x]?1.0);                                                 / Mix long IDs and double prices
reprice:.p.eval "lambda t:(t['px']+2.).reshape(-1)";                            / Return flat adjusted prices
changed:reprice mixed;                                                          / Collect only the transformed column
check 9h~type changed                                                           / Require a double vector
check changed~2.+mixed`px                                                       / Check the two-unit increase
p)def alias(x): z=x+1;return dict(one=z,two=z.view('float64'))                  # Interpret the same bits at two types
alias:.p.get`alias;                                                             / Bind the reinterpreting producer
aliases:alias x;                                                                / Import both aliases
check 7h~type aliases`one                                                       / Keep the original long type
check 9h~type aliases`two                                                       / Respect the double view type
check (x+1)~aliases`one                                                         / Preserve the long values
.p.set[`other;aliases`two];                                                     / Send the double view back to Python
check 1b~.p.eval "np.array_equal(other.view('int64'),a+1)"                      / Check its bits by viewing them as longs
p)def keepfloat(q):global f;f=q['px']+1.;return dict(one=f,two=f[:])            # Retain a double array and return its full slice too
keepfloat:.p.get`keepfloat;                                                     / Bind the aliased price producer
snap:keepfloat mixed;                                                           / Snapshot both returned prices
p)f[:]=0                                                                        # Overwrite the shared source
check snap[`one]~snap`two                                                       / Compare both snapshots
check (snap`two)~1.+mixed`px                                                    / Check the original increment survived
p)def fillstart(v,out):out[:2]=1                                                # Write just the first two output elements
zfill:.p.get`fillstart;                                                         / Bind the partial writer
check (1 1,((count x)-2)#0j)~.p.into[zfill;x]                                   / Require zero initialization beyond the written prefix
-1 "LPY NUMPY OK";                                                              / test.py looks for exactly this line
exit 0                                                                          / end L here: without a script to follow it would wait for input
