/ 03_plugin.q — load the C verb from 03_plugin.so and prove it.
/
/   make 03_plugin.so
/   l -q < 03_plugin.q
/
/ Exits 0 only if every assertion below held.

left:12                                                                         / The checks still to pass: one that an error skips stays in the count
chk:{[ok;what] $[ok; [left-:1; -1"  ok   ",what]; -1"  FAIL ",what];}           / Print each verdict and take off a passed check

-1"03_plugin — a C verb L loads (positive arity)";                              / Identify the positive-arity example

/ ── THE BIND ──────────────────────────────────────────────────────────────
/ `:PATH 2:(`symbol;arity)  — PATH carries NO extension: the loader appends
/ .so itself, so the file must be 03_plugin.so and the path `:./03_plugin.
/ The arity is POSITIVE: a compressed column is decompressed when the plugin
/ first asks for its lanes, and one too large for that is refused before the
/ call (see 04_fuse.q for the negative half of that door).
/
/ The L NAME on the left is yours to choose and it is NOT the C symbol name.
/ Pick one that does not shadow something L already defines — `ema` is
/ already an L-level function here, and assigning over it would fail, leaving
/ you quietly calling the built-in instead of your C.
cema:`:./03_plugin 2:(`ema;2)                                                   / Load the two-argument EMA verb
chk[112h=type cema; "2: bound the C symbol (type 112h = dynamic load)"];        / Check the dynamic function tag

/ ── THE SAME VERB IN L ────────────────────────────────────────────────────
/ The same recurrence in L, to check the C against.  It is the
/ definition of the verb, not an approximation:
/   s[i] = alpha*x[i] + (1-alpha)*s[i-1], seeded on the first non-null,
/   and a null input passes THROUGH to the output without moving the state.
emastep:{[a;s;v] $[null v; s; $[null s; v; (a*v)+(1-a)*s]]}                     / Seed from the first valid price and skip gaps
emaq:{[a;x] r:emastep[a]\[0n;x]; @[r;where null x;:;0n]}                        / Scan the recurrence and restore null positions

/ ── DATA, INCLUDING NULLS ─────────────────────────────────────────────────
/ A float null is a NaN — `x=0n` is false for it and `null x` is the only test.
/ Index 0 is null on purpose: it exercises the "no observation yet" seed.
n:1000                                                                          / Set the series length
xs:100+0.5*"f"$til n                                                            / Generate a rising float series
xs[0 3 17 400]:0n                                                               / Exercise leading and interior gaps

/ ── THE ASSERTIONS ────────────────────────────────────────────────────────
/ `~` is match, not approximate equality: the C verb and the L definition
/ agree BIT for bit, because both do the two multiplies before the add in
/ the same order.
chk[(cema[0.25;xs])~emaq[0.25;xs]; "cema[0.25;xs] ~ L definition"];             / Compare quarter weighting
chk[(cema[0.10;xs])~emaq[0.10;xs]; "cema[0.10;xs] ~ L definition"];             / Check slower decay
chk[(cema[1.00;xs])~emaq[1.00;xs]; "cema[1.00;xs] ~ L definition (alpha=1)"];   / Give the current observation full weight
chk[(cema[0.25;xs])~cema[0.25e;xs]; "a real alpha reads as float"];             / Accept single precision weights
chk[(cema[1;xs])~cema[1.0;xs];      "an integer alpha reads as float"];         / Accept integer weights

chk[all null cema[0.5;xs] where null xs; "nulls pass through to the output"];   / Keep gaps in their original positions
chk[0=count where null cema[0.5;1 2 3 4 5f]; "null-free in, null-free out"];    / Check that valid prices stay valid

/ ── AND THE ERROR SURFACE ─────────────────────────────────────────────────
/ L_TYPE with err text "type" in C arrives as an L signal, catchable with
/ protected apply.
chk["type"~.[cema;(`a;1 2 3f);{x}];  "a non-numeric alpha signals 'type"];      / Reject symbolic weights
chk["type"~.[cema;(0.25;1 2 3);{x}]; "a long vector: 'type (floats only)"];     / Require float lanes
chk["type"~.[cema;(0.25;1.0);{x}];   "an atom where a vector goes: 'type"];     / Reject a scalar price
chk["domain"~.[cema;(2.0;1 2 3f);{x}]; "alpha outside (0;1] signals 'domain"];  / Trap weights greater than one

/ ── SHOW IT WORKING ───────────────────────────────────────────────────────
-1"  first 6 of cema[0.25;xs]:";                                                / Label the sample output
show 6#cema[0.25;xs];                                                           / Show the first gap and recovery

if[left; -1"03_plugin: ",(string left)," CHECK(S) NOT PASSED"; exit 1];         / Tell the shell unless every check passed
-1"03_plugin: PASS";                                                            / Emit the runner's success marker
exit 0                                                                          / Return success to the shell
