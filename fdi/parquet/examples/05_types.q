/ 05_types.q: unsigned columns, and text columns as numbers into a dictionary.
/ Run it from any folder: l examples/05_types.q -q
/ It loads pq.q from the folder above, and pq.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

p:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse p)?"/")_p),"../pq.q"                                   / Relative to the script, not to where L was started
f:hsym`$first system"mktemp"                                                    / One file is enough here
u:`18446744073709551615`7                                                       / The largest 64-bit number: as digits, for no long holds it
t:([]id:u;port:80 65535;sym:`A`B)                                               / port fits 16 bits
o:(enlist`uint)!enlist`id`port!64 16                                            / The unsigned columns and their width in bits
.pq.write[t;(f;o)];                                                             / Other programs see UInt64 and UInt16

/ .pq.read has no type of L for the largest numbers; ask for them as digits.
show @[{exec id from .pq.read x};f;{"refused: ",x}]                             / Not cut off, and not negative
/> "refused: type: column id: UInt64 -> L type 7: Cast error: Can't cast value 18446744073709551615 to type Int64"
r:.pq.raw.read(f;();(enlist`wide)!enlist 1b)                                    / The file, all columns, the option
show r                                                                          / UInt64 as symbols, UInt16 as int
/> id                   port  sym
/> ------------------------------
/> 18446744073709551615 80    A
/> 7                    65535 B
.pq.write[r;(f;o)];                                                             / And back again, with the same widths
show r~.pq.raw.read(f;();(enlist`wide)!enlist 1b)                               / The digits came through as they were
/> 1b

/ A text column can stay as Parquet has it: its names, and a number for each row.
c:.pq.raw.read(f;enlist`sym;(enlist`codes)!enlist 1b)                           / A dictionary, not a table
show c`sym                                                                      / The names, then the numbers
/> A  B
/> 00 01
hdel f;                                                                         / No folder to remove, just the file
exit 0                                                                          / Nothing is left to do
