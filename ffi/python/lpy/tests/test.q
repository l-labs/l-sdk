/ Test: calls, conversions, errors and lifetimes, without NumPy.
\l ../p.q
check:{if[not x;'"lpy check"];1b};                                              / Stop on the first failed bridge check
check 42~.p.qeval "6*7"                                                         / the shortest way: text in, L value out
check (til 100)~.p.eval "list(range(100))"                                      / Convert a homogeneous integer list
check ((til 100)*0.125)~.p.eval "tuple(i/8 for i in range(100))"                / Convert a tuple of eighths
check 10101010b~.p.eval "[True,False]*4"                                        / Pack alternating booleans
check 0h~type .p.eval "[1]*4+[0.0]+[1]*4"                                       / Keep mixed numbers in a general list
check 0h~type .p.eval "[True]*6+[1,False]"                                      / Distinguish bool from int in a mixed list
check (8#-1j)~.p.eval "[-1]*8"                                                  / Preserve negative integers
check (8#0Wj)~.p.eval "[2**63-1]*8"                                             / Map the largest signed long to infinity
check (8#0Nj)~.p.eval "[-2**63]*8"                                              / Preserve the long null sentinel
check (8#4000000000j)~.p.eval "[4000000000]*8"                                  / Require wider than 32-bit storage
check (@[.p.eval;"[-2**63-1]*8";{x}])like"*OverflowError*"                      / Reject values below signed long range
check (@[.p.eval;"[0]*8+[2**63]";{x}])like"*OverflowError*"                     / Check overflow even at the tail
sx:4096#`IBM`GOOG`AAPL;                                                         / Repeat a short symbol cycle
sy:`$.p.py2q .p.q2py sx;                                                        / Names come back as strings or as symbols
check sx~sy                                                                     / Compare names, whichever form it was
sy[0]:`ZBM;                                                                     / Edit one returned name
check `IBM~sy 3                                                                 / Leave the next occurrence unchanged
check `ZBM~first sy                                                             / Verify the edited name
manysyms:`$string til 8192;                                                     / Generate distinct symbol names
check manysyms~`$.p.py2q .p.q2py manysyms                                       / Round-trip the larger symbol set
check 42~(.p.eval "['ab']*64+[42,'ab']")64                                      / Keep an integer among strings
check 64~count .p.eval "['']*64"                                                / Preserve empty string entries
check 2~count first .p.eval "[chr(233)]*100"                                    / Count encoded UTF-8 bytes
check 3~count first .p.eval "['a'+chr(0)+'b']*64"                               / Keep an embedded zero byte
badstr:"['a']*64+[chr(0xd800)]";                                                / Place an unpaired surrogate at the tail
check (@[.p.eval;badstr;{x}])like"*UnicodeEncodeError*"                         / Propagate encoding failure
p)base = 40                                                                     # a Python name for the reads and writes that follow
check 40~.p.get`base                                                            / Read the global in L
.p.set[`base;41j];                                                              / Update it from L
check 42~.p.eval "base+1"                                                       / Evaluate with the new binding
inc:.p.eval["lambda x:x+1";<];                                                  / Request converted scalar results
check 42~inc 41j                                                                / Call the unary wrapper
add:.p.eval "lambda a,b:a+b";                                                   / Prepare binary addition
check 42~add[17;25]                                                             / Pass two positional arguments
zero:.p.eval "lambda:42";                                                       / Prepare a nullary function
check 42~zero[]                                                                 / Invoke with no arguments
argc:.p.eval "lambda *args:len(args)";                                          / Count variadic arguments
check 8~argc[1;2;3;4;5;6;7;8]                                                   / Check eight separate arguments
p)def invoice(a,/,b,*xs,scale=1,**k):return (a+b+sum(xs))*scale+sum(k.values()) # positional-only, by name, extra and keyword-only at once
bill:.p.get`invoice;                                                            / a wrapper that accepts each kind of argument below
check 42~bill[1;.p.pyarglist 2 3 4;.p.pykw[`scale;3];.p.pykwargs `d`e!5 7]      / Combine all three expansion helpers
check 42~bill[10;11;.p.pykw[`scale;2]]                                          / Pass a single named multiplier
opts:.p.pykwargs `scale`fee!3 12;                                               / Cache a keyword dictionary
check 42~bill[1;.p.pyarglist 2 3 4;opts]                                        / Combine cached keywords with positional expansion
check 42~bill[1;.p.pyarglist 2 3 4;opts]                                        / Reuse the same keywords without consuming them
check 40~argc .p.pyarglist til 40                                               / Expand a larger argument list
check 0~argc .p.pyarglist ()                                                    / Expand an empty list
check 40~.p.py2q .p.call[.p.q2py argc;til 40;()!()]                             / Call with forty explicit raw arguments
check (@[{bill[1;2;.p.pykw[`a;x];.p.pykw[`a;4]]};3;{x}])like"*duplicate*"       / Reject duplicate named arguments
check (@[{bill[.p.pykw[`a;x];2]};1;{x}])like"*last*"                            / Keep positional arguments before individual keywords
check (@[{bill[opts;x]};1;{x}])like"*last*"                                     / Keep positional arguments before keyword groups
check (@[{.p.pykwargs `a`a!x};1 2;{x}])like"*one key in Python*"                / Reject repeated names in a dictionary
check (@[{.p.pykwargs 1 2!x};1 2;{x}])like"*string*"                            / Require text keyword names
p)class Risk: pass                                                              # an empty class, so the method can be added from outside it
p)Risk.score=lambda self,x,*,size=2: x*size                                     # Install a method with keyword-only size
risk:.p.eval "Risk()";                                                          / Create the receiver
check 42~risk[`:score;14;.p.pykw[`size;3]]                                      / Pass a keyword to a bound method
math:.p.import`math;                                                            / an import that stays a Python object: its members are looked up later
check 5f~math[`sqrt]25f                                                         / Look up a function before calling
check 5f~math[`:sqrt;25f]                                                       / Call a member directly
root:math`:sqrt;                                                                / Save the callable member
check 5f~root 25f                                                               / Reuse the saved square root
check 5f~.p.import[`math;`sqrt]25f                                              / Import a single member
check 42~.p.py2q .p.pyeval "6*7"                                                / Convert a raw evaluation explicitly
check 42~.p.py2q .p.eval["lambda x: x+2";>]40                                   / Request a Python result then convert
check 42~.p.py2q .p.pycallable[.p.pyeval "lambda x: x+2"]40                     / Wrap a callable whose results stay in Python
check 42~.p.qcallable[.p.pyeval "lambda x: x+2"]40                              / Wrap one whose results convert to L
kw:(enlist `b)!enlist 2;                                                        / Build one keyword pair
check 42~.p.py2q .p.call[.p.pyeval "lambda a,b:a+b";enlist 40;kw]               / Combine a positional and named value
kwfn:.p.pyeval "lambda **kw:10*kw['x']+kw['y']";                                / Make name order observable in the result
check 42~.p.py2q .p.call[kwfn;();`x`y!4 2]                                      / Pass two keywords without positional values
check 24~.p.py2q .p.call[kwfn;();`x`y!2 4]                                      / Change both values while reusing names
check 42~.p.py2q .p.call[kwfn;();`y`x!2 4]                                      / Reverse key order while retaining bindings
badkw:{.p.call[kwfn;();`x`x!x]};                                                / Construct duplicate raw keywords
check (@[badkw;4 2;{x}])like"*duplicate*"                                       / Check raw call validation
.p.set[`otherkw;{.p.py2q .p.call[kwfn;();`y`x!2 4]}];                           / Publish an inner call with its own keywords
nestedkw:.p.pyeval "lambda **kw:otherkw(0)+kw['diff']";                         / Nest calls with different keyword sets
check 45~.p.py2q .p.call[nestedkw;();(enlist `diff)!enlist 3]                   / Keep the outer keyword across reentry
check 42~.p.py2q .p.call[.p.pyeval "lambda:42";();()!()]                        / Pass empty argument collections
check 5f~.p.py2q .p.getattr[.p.pyimport`math;`sqrt]25f                          / Read a callable attribute from a raw module
obj:.p.pyeval "__import__('types').SimpleNamespace()";                          / Create a mutable attribute holder
.p.setattr[obj;`n;42];                                                          / Set a numeric attribute
check 42~.p.py2q .p.getattr[obj;`n]                                             / Read and convert the attribute
check "42"~.p.repr .p.q2py 42                                                   / Check Python integer formatting
check (1 2 3)~.p.qeval "[1,2,3]"                                                / Convert an integer sequence
check 0x4142~.p.qeval "b'AB'"                                                   / Preserve bytes as a byte vector
check "L"~first .p.eval "'L'"                                                   / Read a single character
check 1b~.p.eval "2.0**-1050>0"                                                 / Keep subnormal results positive
check 1b~.p.eval "True"                                                         / a Python bool is a boolean atom, not an integer
check 3.25~.p.eval "3.25"                                                       / exactly representable, so the match must be exact
check 42~(.p.eval "{'a':42}")[`a]                                               / Index a converted mapping by symbol
.p.set[`answer;{[]42}];                                                         / Expose a nullary L function
check 42~.p.qeval "answer()"                                                    / Invoke it from Python
.p.set[`incq;{x+1}];                                                            / Expose an L increment
check 42~.p.qeval "incq(41)"                                                    / Pass an integer to L
.p.set[`incagain;{inc x}];                                                      / Expose an L call back into Python
check 42~.p.qeval "incagain(41)"                                                / Check the nested return value
check 42~.p.eval["lambda d:d['x']+d['y']";<]`x`y!20 22                          / Read a symbol-keyed dictionary in Python
raw:1048576?1000000000000000000j;                                               / Allocate a large long input
orig:first raw;                                                                 / Record the original first lane
.p.set[`v;raw];                                                                 / Export the vector
check raw~.p.get`v                                                              / Compare before mutation
raw[0]:42;                                                                      / Change the L binding's first element
check orig~.p.qeval "int(v[0])"                                                 / Keep Python's original view stable
raw:();                                                                         / Release the L binding
check orig~.p.qeval "int(v[0])"                                                 / Read the retained view again
check 1b~.p.qeval "memoryview(v).readonly"                                      / Require a read-only buffer
check 1b~.p.qeval "len(v)==1048576"                                             / Check the exported length
check 3 2 1~.p.eval["lambda x:x[::-1]";<]1 2 3                                  / Convert a reversed view
check 1 2 3i~.p.py2q .p.q2py 1 2 3i                                             / Preserve 32-bit integers
check 1 2 3h~.p.py2q .p.q2py 1 2 3h                                             / Preserve short integers
check 1001b~.p.py2q .p.q2py 1001b                                               / a boolean is a byte in both, so none is converted to a number
check 0x0123~.p.py2q .p.q2py 0x0123                                             / Preserve byte values
check 1 2 3e~.p.py2q .p.q2py 1 2 3e                                             / Preserve single precision
check 1 2 3f~.p.py2q .p.q2py 1 2 3f                                             / Preserve double precision
check 0=count .p.py2q .p.q2py 0#0j                                              / Handle an empty long vector
check 42~.p.eval["lambda t:int(t['a'][0]+t['b'][0])";<]([]a:12 4;b:30 5)        / a table arrives as a mapping of columns
check 42~.p.eval["lambda v:sum(v)";<]10 20 12                                   / sum is Python's own, which goes through the column by iteration
check 42~.p.qeval "sum([20,22])"                                                / Evaluate a built-in reduction
p)def write(x,out): out[0]=x[0]+1                                               # Write only the first output lane
fill:.p.get`write;                                                              / .p.into calls it with the input and an L-owned output
check 42 0 0~.p.into[fill;41 2 3]                                               / Leave unwritten lanes zero
p)def stash(x,out): global saved; saved=out[1:]                                 # Keep an output slice beyond the callback
leak:.p.get`stash;                                                              / Bind the escaping writer
check (@[{.p.into[leak;x]};1 2 3;{x}])like"*held by Python*"                    / Reject a retained output view
p)saved[0]=87                                                                   # Write through the surviving slice
check 87~.p.qeval "int(saved[0])"                                               / Verify the retained buffer remains valid
p)del saved                                                                     # Release the slice
wrong:.p.eval "lambda x,out:x";                                                 / Return the input instead of the output
check (@[{.p.into[wrong;x]};1 2 3;{x}])like"*out or None*"                      / Reject an unrelated return value
p)def raises(x,out): raise ArithmeticError('deliberate')                        # Raise during a direct fill
badout:.p.get`raises;                                                           / Bind the failing writer
check (@[{.p.into[badout;x]};1 2 3;{x}])like"*ArithmeticError*"                 / Propagate its exception type
tab:([]a:10 11;b:4 17);                                                         / Build two integer columns
identity:.p.eval "lambda t:t";                                                  / Return the argument unchanged
asked:{$[98h=type x;x;flip x]};                                                 / A table can come back as its columns
check tab~asked identity tab                                                    / Reassemble the returned table
mixed:([]a:til 1024;b:1024#1.25;c:1024#0101b);                                  / Combine integers, doubles and booleans
check mixed~asked identity mixed                                                / Preserve mixed column types
empty:([]a:0#0j;b:0#1.0);                                                       / Build typed zero-length columns
check empty~asked identity empty                                                / Retain the empty table schema
fail:{[code]@[.p.qeval;code;{x}]};                                              / Capture evaluation errors as text
check (fail "1/0")like"*ZeroDivisionError*"                                     / Report division by zero
check (fail "2**80")like"*OverflowError*"                                       / Reject oversized scalar integers
check (fail "absent_name")like"*NameError*"                                     / Report the missing Python name
.p.set[`bad;{'"bad"}];                                                          / Raise an L error inside Python
check (fail "bad(1)")~"python RuntimeError: bad"                                / Check the translated exception text
p)cycle=[];cycle.append(cycle)                                                  # Create a self-referential list
check (fail "cycle")like"*RecursionError*"                                      / Stop recursive conversion
check (fail "{None:2}")like"*TypeError*"                                        / Reject keys that no L list can hold
check (@[.p.q2py;((1;`a);(2;`b))!5 6;{x}])like"*TypeError*"                     / Reject keys that a Python dict can't hold
check 42~inc 41                                                                 / the errors above must not have broken the bridge
p)import threading                                                              # Enable a worker thread
.p.e "def work():\n global v,blocked\n try: incq(41)\n",                        / Try calling L outside the owner thread
 " except RuntimeError: blocked=True\n del v";                                  / Record rejection and release the shared vector
p)t=threading.Thread(target=work); t.start(); t.join()                          # Run the worker to completion
check 1b~.p.get`blocked                                                         / Require the cross-thread call to fail
.p.e "import weakref,gc\nclass A: pass\na=A()\nref=weakref.ref(a)";             / Track an object without retaining it through the probe
held:.p.pyget`a;                                                                / Keep a strong reference in L
.p.e "del a";                                                                   / Drop the Python name
check 1b~.p.qeval "ref() is not None"                                           / Require the L handle to keep it alive
held:();                                                                        / Release the final strong handle
check 1b~.p.qeval "ref() is None"                                               / Verify object destruction
many:1<system "s";                                                              / With two or more workers peach has parallel tasks
check $[many;"noupdate";2 3 4]~@[{inc peach x};1 2 3;{x}];                      / Python runs in none of them; with one worker peach is each
if[not many;-1 "left out, one worker here: peach refuses Python"];              / test.py shows this line
check 42~inc 41;                                                                / On the main thread it runs after such a refusal
check 2 3 4~inc each 1 2 3;                                                     / and each calls it there
do[10000;inc 41];                                                               / Exercise repeated wrapper calls
-1 "LPY OK";                                                                    / test.py looks for exactly this line
exit 0                                                                          / end L here: without a script to follow it would wait for input
