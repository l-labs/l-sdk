/ 01_native.q: write a table as a Native file and read it back, whole or in part.
/ Run it from any folder: l examples/01_native.q -q
/ It loads ch.q from the folder above, and ch.q finds the plugin's library.
/ A line that begins with /> is what the statement above it prints.

f:string .z.f                                                                   / The path of this script, as it was given to L
system"l ",((neg(reverse f)?"/")_f),"../ch.q"                                   / Relative to the script, not to where L was started
d:first system"mktemp -d"                                                       / A new folder, so nothing is overwritten
f:hsym`$d,"/trades.native"                                                      / The functions of .ch take a path as a file symbol
t:([]sym:`IBM`MSFT`IBM`AAPL;qty:10 30 20 5;px:140 420 141 185f)                 / Four rows to write
show f~.ch.write[t;f]                                                           / It returns the path it was given
/> 1b

r:.ch.read f                                                                    / Reads the headers in the file; columns come later
show count r                                                                    / The headers hold the number of rows
/> 4
show select sym,px from r where qty>8                                           / Reads three columns, and shows two
/> sym  px
/> --------
/> IBM  140
/> MSFT 420
/> IBM  141
show t~.Q.pqm r                                                                 / All of it in memory: the same table
/> 1b

/ The options are the packing and how many rows a block holds.
n:100000                                                                        / Enough rows to fill several blocks
b:([]sym:n#`IBM`MSFT;qty:n#til 500;day:n#2026.01.05)                            / Values that repeat pack well
g:hsym`$d,"/plain.native"                                                       / To compare sizes with
.ch.write[b;g];                                                                 / Not packed, 65,536 rows a block
z:hsym`$d,"/small.native.zst"                                                   / The name is free: the content says how it is packed
.ch.write[b;(z;`codec`level`rg!(`zstd;3;40000))];                               / Packed with zstd at level 3
show(.ch.meta z)`rg                                                             / The rows of each block
/> 40000 40000 20000
show(hcount z)<hcount g                                                         / Smaller on disk
/> 1b
show b~.Q.pqm .ch.read z                                                        / Options change the file, not the table
/> 1b
show .[.ch.write;(1!t;f);{"refused: ",x}]                                       / A keyed table has no form in the file
/> "refused: ch_write: not a table: unkey it with 0!"
show t~.Q.pqm .ch.read f                                                        / A refused write leaves the old file
/> 1b
system"rm -r ",d;                                                               / Lazy tables need their files, so not before this
exit 0                                                                          / A script does not end L by itself
