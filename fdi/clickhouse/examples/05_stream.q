/ 05_stream.q: convert a file to a splayed table of L.
/ Run it from any folder: l examples/05_stream.q -q
/ It loads ch.q from the folder above, and ch.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

f:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse f)?"/")_f),"../ch.q"                                   / Relative to the script, not to where L was started
d:first system"mktemp -d"                                                       / The file and the table go here
f:hsym`$d,"/trades.native.lz4"                                                  / The source
t:([]sym:`IBM`MSFT`IBM;qty:10 30 20)                                            / Three rows
.ch.write[t;(f;enlist[`codec]!enlist`lz4)];                                     / Packed files can be converted too
s:hsym`$d,"/trades"                                                             / The folder of the splayed table
show .ch.stream[f;s]                                                            / Writes a window of rows at a time, returns the number
/> 3
show t~select from get s                                                        / An ordinary table now, without the plugin
/> 1b

.ch.write[([]day:1#2026.01.05;n:1#7);f];                                        / Another table in the same file
show .ch.stream[f;s]                                                            / Replaces the splayed table as a whole
/> 1
show get s                                                                      / No column of the old table is left
/> day        n
/> ------------
/> 2026.01.05 7

/ Only a splayed table is ever replaced.
hsym[`$d,"/trades/notes.txt"]0:enlist"keep me";                                 / A file that L did not write
e:.[.ch.stream;(f;s);{x}]                                                       / So the folder is more than a table
show e like"*\"notes.txt\" in it is not a column of the table*"                 / The error names the file
/> 1b
show e like"*so nothing was replaced"                                           / And says what became of the folder
/> 1b
show key s                                                                      / Everything is still there
/> `s#`.d`day`n`notes.txt
system"rm -r ",d;                                                               / Example files need not stay
exit 0                                                                          / Back to the shell
