/ 04_fuse.q — bind 04_fuse.so BOTH ways, make it a fusion rule, and
/ prove it fires inside qSQL on columns that are still compressed.
/
/   make 04_fuse.so
/   l -q < 04_fuse.q
/
/ The ms/call lines say what each way costs on your machine. L's own sum x*y
/ can be the fastest: the file shows how a rule is made, not that this one pays.
/
/ Exits 0 only if every assertion below held.  Writes a small splayed table
/ under /tmp and removes it before exiting.

left:24                                                                         / The checks still to pass: one that an error skips stays in the count
chk:{[ok;what] $[ok; [left-:1; -1"  ok   ",what]; -1"  FAIL ",what];}           / Print each verdict and take off a passed check
ms:{[w;s] -1"  ",w,": ",(string (value"\\t do[20;",s,"]")%20)," ms/call";}      / Average twenty evaluations per timing

-1"04_fuse (fusion kernel, negative arity)";                                    / Identify the negative-arity example

/ ── THE TWO BINDS OF ONE C SYMBOL ─────────────────────────────────────────
/ The sign of the arity is the whole difference:
/   -2  KERNEL ABI  — the arguments arrive AS STORED.  A compressed column
/                     keeps its compressed body and the kernel reads it a
/                     tile at a time with l_read inside l_pfor.
/    2  CLASSIC ABI — every column looks plain.  L decompresses one when
/                     the plugin borrows it or has read much of it.
/ Bind them BEFORE `\l` on a database directory: `\l` makes that directory
/ the process cwd, and `:./04_fuse` is relative to it.
wdot :`:./04_fuse 2:(`wdot;-2)                                                  / Bind the kernel for stored columns
wdotn:`:./04_fuse 2:(`wdot; 2)                                                  / Bind the same symbol for ordinary values
chk[(112h=type wdot)&112h=type wdotn; "2: bound the same C symbol both ways"];  / Verify both dynamic bindings

HERE:first system"pwd"                                                          / to come back to before cleanup

/ ── THE UNFUSED SUM, DEFINED BEFORE THE RULE EXISTS ───────────────────────
/ A rule only rewrites code PARSED AFTER it is registered.  plaindot is
/ parsed here, before the registration, so its body stays the ordinary
/ `sum x*y` for ever — which is exactly what makes it a usable control.
/ (Without this, every later `sum a*b` in this very file — including the ones
/ inside the assertions — would silently become a wdot call, and the
/ assertions would be comparing the kernel against itself.)
plaindot:{sum x*y}                                                              / Keep a reference function defined before registration

/ ── REGISTER THE RULE ─────────────────────────────────────────────────────
/ A rule is a PATTERN LAMBDA and a REPLACEMENT.  From here on, any expression
/ PARSED after this line whose shape is `sum a*b` becomes `wdot[a;b]`.
/ Re-registering the same pattern and replacement answers the same id instead
/ of burning one of the 256 slots, so re-running this file is free.
rid:.z.fuse[{sum x*y};wdot]                                                     / Register the dot product pattern
chk[0<=rid; "the rule registered (id ",(string rid),")"];                       / Check for a valid rule ID
nhit:{exec first hits from (-69!(::)) where id=rid}                             / Read this rule's hit count

/ ── A TABLE BIG ENOUGH TO COMPRESS ────────────────────────────────────────
/ `set` compresses a column from 4KB up, so a splayed 1e5-row table is enough
/ to make the point without asking an 8GB laptop for 10M rows.
/ px is a multiple of 0.25 and qty an integer, so every product and every
/ partial sum is EXACT in a double — which is what lets the assertions below
/ use `~` (match) instead of a tolerance.
/ Use a per-process directory so concurrent runs cannot collide.
DIR:"/tmp/l_c_examples_04_",string .z.i                                         / Isolate the table by process ID
system"rm -rf ",DIR                                                             / Discard any previous fixture at this path
n:100000                                                                        / Set the trade count
t:([]px:0.25*"f"$n?2000; qty:n?500)                                             / Pair quarter-unit prices with integer quantities
(hsym `$DIR,"/t/") set t                                                        / Write the splayed table
system"l ",DIR                                                                  / NOTE: this makes DIR the cwd

/ .Q.comp col -> (compressed?; bytes on disk; raw bytes)
-1"  on-disk state of t (compressed?; disk bytes; raw bytes):";                 / Label compression statistics
show .Q.comp`t;                                                                 / Show stored and raw sizes
chk[all first each value .Q.comp`t; "both columns really are compressed"];      / Require compressed inputs

/ ── KERNEL == CLASSIC == PLAIN ────────────────────────────────────────────
/ The kernel computes in double for any numeric input, so it answers a float
/ where `sum px*qty` on a float and a long column also answers a float.
/ A rule fires on the SHAPE; the replacement owns the VALUES.
k:wdot [t`px;t`qty]                                                             / Reduce stored columns through the kernel
c:wdotn[t`px;t`qty]                                                             / Call the ordinary binding
p:plaindot[t`px;t`qty]                                                          / Compute the reference sum
chk[k~c; "kernel bind ~ classic bind (same C, different ABI)"];                 / Compare the two calling conventions
chk[k~p; "kernel bind ~ the unfused sum"];                                      / Check against the original expression

/ Determinism: the 1024-lane partials are merged in a FIXED order, so the
/ answer cannot depend on how the pool split the work.  Two calls, one after
/ a full pass over the columns, must match bit for bit.
chk[(-8!k)~-8!wdot[t`px;t`qty]; "the reduction is bit-for-bit repeatable"];     / Compare serialized reductions for exact agreement

/ And plaindot really is untouched: calling it does not move the hit count.
h:nhit[]; p:plaindot[t`px;t`qty];                                               / Snapshot hits before calling the old verb
chk[h=nhit[]; "a function defined before the rule is never rewritten"];         / Ensure the original verb bypasses fusion

/ ── NULLS, ATOMS AND THE ERROR SURFACE ────────────────────────────────────
/ L's `sum` ignores nulls, so a legal replacement for {sum x*y} must too.
/ Compare integers with their own type's null before widening to double.
/ Float nulls are NaNs. A float equal to a widened integer null is data.
/ Compare the kernel with the unfused function on small exact products.
chk[(wdot[1 0n 3f;1 1 1f])~plaindot[1 0n 3f;1 1 1f];  "float nulls skipped"];   / Skip missing float products
chk[(wdot[1 0N 3;1 1 1])~"f"$plaindot[1 0N 3;1 1 1];  "long nulls skipped"];    / Skip missing long products
chk[(wdot[1 0Ni 3i;1 1 1i])~"f"$plaindot[1 0Ni 3i;1 1 1i]; "int nulls go"];     / Skip missing int products
chk[(wdot[1 0Nh 3h;1 1 1h])~"f"$plaindot[1 0Nh 3h;1 1 1h]; "short nulls go"];   / Skip missing short products
chk[(wdot[0Ni 0Ni;1 1i])~"f"$plaindot[0Ni 0Ni;1 1i];  "all-null int sums 0"];   / Check the additive identity for an all-null vector
/ The mirror image: a LEGITIMATE float lane whose value happens to equal the
/ widened long null must NOT be skipped, because a float column's only null
/ is a NaN.  Skipping it would answer 1f here.
NJF:-9.223372036854776e18                                                       / -2^63 is data here
chk[(wdot[NJF,1f;1 1f])~plaindot[NJF,1f;1 1f];     "float==long null: DATA"];   / Keep the float value at the long null boundary
chk[(wdot[2.0;1 2 3 4f])~plaindot[2.0;1 2 3 4f];        "an atom broadcasts"];  / Extend a scalar across a vector
chk[(wdot[-5i;1 2 3i])~"f"$plaindot[-5i;1 2 3i];     "neg int keeps sign"];     / Preserve sign when widening an int
chk[(wdot[-5h;1 2 3h])~"f"$plaindot[-5h;1 2 3h];     "and so does a short"];    / Preserve sign when widening a short
/ A NULL atom operand.  Against a vector every lane is null, and `sum` of an
/ all-null vector is 0.  Against another ATOM there is no vector at all —
/ `sum` of an atom is that atom — so the answer is the null itself.
chk[(wdot[0N;1 2 3])~"f"$plaindot[0N;1 2 3];       "null atom + vector: 0f"];   / Reduce a vector of null products to zero
chk[(wdot[0N;3])~"f"$plaindot[0N;3];                  "null atom + atom: 0n"];  / Keep a null scalar product null
chk[(wdot[0Nh;3h])~"f"$plaindot[0Nh;3h];           "a null short does too"];    / Check scalar null propagation for shorts
chk["type"~.[wdot;(`a;1 2 3f);{x}];     "a non-numeric input signals 'type"];   / Reject a symbol operand
chk["length"~.[wdot;(1 2f;1 2 3f);{x}]; "mismatched lengths signal 'length"];   / Reject unequal vector lengths

/ ── THE RULE FIRING INSIDE qSQL ───────────────────────────────────────────
/ One deliberate subtlety: the aggregate at the TOP of a select column
/ (`select v:sum px*qty from t`) is left as written so the query planner can
/ see it — the rule does NOT fire there.  Nested anywhere else in the column
/ expression, or in a where-constraint, it does.  vwap is the natural shape.
before:nhit[]                                                                   / Capture hits before compiling the query
r:select vwap:(sum px*qty)%sum qty from t                                       / Use the registered expression in a weighted average
after:nhit[]                                                                    / Read hits after the query
msg:"the rule fired inside the select (hits ",(string before),"->",string after / Include the counter transition in the verdict
chk[after>before; msg,")"];                                                     / Require at least one new hit
chk[(first r`vwap)~k%sum t`qty; "the fused select still answers right"];        / Compare the selected average with the explicit kernel
-1"  -69!(::) — one row per registered rule:";                                  / Label the rule registry
show -69!(::);                                                                  / Print all registered rules

/ Nothing was materialized to do any of it.
chk[all first each value .Q.comp`t; "the columns are STILL compressed"];        / Ensure reads left both columns compressed

/ ── TIMING ────────────────────────────────────────────────────────────────
/ \t is MILLISECONDS, and each figure below is 20 calls averaged.
/ The classic bind decompresses a column once much of it was read; the
/ kernel bind decodes one 1024-lane tile at a time, in cache, on the pool.
ms["kernel  -2 (columns as stored)"; "wdot[t`px;t`qty]"];                       / Time direct access to stored columns
ms["classic  2 (columns as plain) "; "wdotn[t`px;t`qty]"];                      / Include decompression in the ordinary call
ms["unfused  {sum x*y}           "; "plaindot[t`px;t`qty]"];                    / Time the reference reduction

/ ── CLEAN UP ──────────────────────────────────────────────────────────────
/ `\l` left us inside DIR; step out before removing it.
system"cd ",HERE                                                                / Leave the fixture directory
system"rm -rf ",DIR                                                             / Remove this process's table

if[left; -1"04_fuse: ",(string left)," CHECK(S) NOT PASSED"; exit 1];           / Tell the shell unless every check passed
-1"04_fuse: PASS";                                                              / Signal completion to the runner
exit 0                                                                          / Return success to the shell
