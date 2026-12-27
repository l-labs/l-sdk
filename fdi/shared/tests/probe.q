/ probe.q pq|ch: writes a file of three columns and reads two of them. It says what
/ a tracer has to see of that: column, codec, rows, and the most bytes there can be.
R:{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"../../"                / the plugins' folder
d:getenv`PROBE_DIR;w:first .z.x                                                 / where to write, and which plugin
system"l ",R,$[w~"pq";"parquet/pq.q";"clickhouse/ch.q"]                         / it ends in an error without its library
N:$[w~"pq";.pq;.ch];n:100000;k:$[w~"pq";`zstd;`none]                            / a Native file with a codec is packed as a whole
W:{[c;k;n;b]{-1" "sv("want";string x),y}[;string(k;n;b)]each c;}                / a line for each column
t:([]a:n?1000000;b:n?100f;c:til n)                                              / c is a range, which Parquet's reader proves and never decodes
f:hsym`$d,"/t.",w;N.write[t;(f;(1#`codec)!1#k)];W[`a`c;k;n;hcount f]            / b is not read, so it must not be seen
r:N.read f;v:(r`a;r`c)                                                          / two of three
if[not v~t`a`c;-1"wrong rows";exit 1]                                           / a probe changes nothing
if[w~"pq";-1"end";exit 0]                                                       / the tracer ends with L
g:hsym`$R,"clickhouse/examples/server/data/d/t"                                 / a server's table, compressed, in the repository
W[`a`s;`lz4;22;sum hcount each{.Q.dd[x]each key x}.Q.dd[g;`all_1_1_0]]          / a number and a text
s:select a,s from N.read g                                                      / every other column is left alone
system"l ",R,"clickhouse/tests/part.q"                                          / writes such a table without a server
m:200000;u:([]z:til m;p:m?100f;r:m?1000;s:m?`$"s",/:string til 90000)           / 25 granules, and too many texts for a dictionary
.mtw.tab[d,"/m/";`t;1#`z;8192;0b;enlist u];                                     / one part, no codec
g:hsym`$d,"/m/ch_db/data/default/t";k:.Q.dd[g;`all_1_1_0]                       / where it is
B:{[k;x]sum hcount each .Q.dd[k]each`$string[x],/:$[x=`s;(".bin";".size.bin");  / the bytes of a column's own files
  enlist".bin"]}[k]                                                             / a text has its lengths in a second one
{W[1#x;`none;m;B x]}each cols u;                                                / each row once, each byte once
x:N.read g;if[not(value flip x)~value flip u;-1"wrong rows";exit 1]             / in several tasks, and one try with a dictionary that is given up
-1"end";exit 0                                                                  / the test wants this line: an error above would end L without it
