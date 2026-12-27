/ test_ch_nomem.q: a packed file that unpacks to more than there is memory ends in
/ 'wsfull, and the process goes on. run.sh runs it twice with one $CH_NOMEM, a
/ directory: with "make" it writes the files, and then it reads them under ulimit -v.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T and .ch
N:getenv[`CH_NOMEM],"/";sm:hsym`$N,"b.native.lz4"                               / the shared directory; a small file
fs:hsym each`$N,/:("a.native.lz4";"a.native.zst")                               / the two large ones
mk:{.ch.write[([]z:150000000#0j);(x;(1#`codec)!1#y)]}                           / 1.2 GB of zeros, a few MB packed
if["make"~first .z.x;mk'[fs;`lz4`zstd];                                         / with room to do it
 .ch.write[([]z:til 1000);(sm;(1#`codec)!1#`lz4)];                              / 1000 rows
 T["the files are there";all fs in .Q.dd[hsym`$-1_N]each key hsym`$-1_N];       / both
 fin"CHNOMEM make"]                                                             / the first run ends here
r:{@[{.ch.read x;"no error"};x;{x}]}each fs                                     / unpacking is the first thing a read does
T["lz4 and zstd: ",-3!r;all r~\:"wsfull"]                                       / L's own error, not the end of the process
T["a small file is still read";499500=@[{exec sum z from .ch.read x};sm;0N]]    / so the memory came back
fin"CHNOMEM"                                                                    / both limits were met with an error
