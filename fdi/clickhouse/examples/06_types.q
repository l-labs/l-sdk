/ 06_types.q: what comes back in another type, and numbers too large for a long.
/ Run it from any folder: l examples/06_types.q -q
/ It loads ch.q from the folder above, and ch.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

f:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse f)?"/")_f),"../ch.q"                                   / Relative to the script, not to where L was started
f:hsym`$first system"mktemp"                                                    / One file, written several times
t:([]x:0x01ff;m:2026.01 2026.02m;u:09:30 0Nu;n:0D01 0Nn;h:1 0Nh)                / Types without a match of their own in the file
.ch.write[t;f];                                                                 / x as UInt8, m u as Int32, n as Int64, h as Int16
r:.Q.pqm .ch.read f                                                             / The file does not say what they were in L
show([]c:cols t;wrote:exec t from meta t;read:exec t from meta r)               / Only h comes back as it was
/> c wrote read
/> ------------
/> x x     h
/> m m     i
/> u u     i
/> n n     j
/> h h     h
show t~update"x"$x,"m"$m,"u"$u,"n"$n from r                                     / A cast brings the others back, nulls too
/> 1b

/ A UInt64 can be larger than any long. These bytes are a Native file: the
/ number of columns and rows, the name, the type, and two values of 8 bytes.
b:0x0102,0x026964,0x0655496e743634                                              / One column, two rows, id, UInt64
f 1:b,(8#0xff),0x0700000000000000;                                              / The largest number, then 7
show @[{exec id from .ch.read x};f;{"refused: ",x}]                             / Not cut off, and not negative
/> "refused: ch_read: UInt64 18446744073709551615 overflows i64"
show .ch.raw.read(f;();enlist[`wide]!enlist 1b)                                 / The option wide gives the digits as symbols
/> id
/> --------------------
/> 18446744073709551615
/> 7

/ Text that seldom repeats can stay text, so that L keeps no symbol for it.
.ch.write[([]id:1 2;note:`$("first note";"second note"));f];                    / Symbols are written as String
r:.ch.read(f;enlist[`strings]!enlist`note)                                      / Name the columns, or 1b for all
show exec note from r where id=2                                                / A list of characters, not a symbol
/> "second note"
show .[.ch.write;(([]day:2026.01.05 0Wd);f);{x like"*column day: 0Wd is*"}]     / A date that the file cannot hold is refused by name
/> 1b
hdel f;                                                                         / No folder to remove, just the file
exit 0                                                                          / The last line of the last example
