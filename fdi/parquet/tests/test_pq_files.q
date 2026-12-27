/ test_pq_files.q: files that other programs wrote, in files/: pa_* with pyarrow
/ 24.0.0, pl_* with Polars 2.2.0. Each has 300 rows in one group, and each column
/ follows a rule, by its name. So L makes the same column itself, and the two
/ must be equal by their bytes: the types, the nulls and every bit.
R:{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"../../"                / the plugins' folder
system"l ",R,"clickhouse/tests/t.q"                                             / the counts, a directory of its own, the last line
system"l ",dir,"../pq.q"                                                        / the functions under test
i:til 300;w:(i*2654435761)mod 4294967296                                        / the row, and a number that looks random
fb:{-9!0x0100000011000000f7,reverse 0x0 vs x}                                   / a float from its bits
at:{[v;k;s]@[v;k;:;s]}                                                          / rows k of v are s: the ends of a type
G:(`$())!()                                                                     / the rule of each column
G[`b`bn]:2#enlist 1=w mod 2                                                     / booleans; bn has nulls, which read as 0b
G[`u8`i8]:"h"$(w mod 256;-127+w mod 255)                                        / bytes with and without a sign widen to short
G[`h]:"h"$-32767+w mod 65535                                                    / short
G[`u16]:"i"$w mod 65536                                                         / to int
G[`i32]:at["i"$-1073741823+w mod 2147483647;1 2;0W -0Wi]                        / int
G[`u32]:at[w;1;4294967295]                                                      / to long
G[`j]:at[(w-2147483648)*1000003;1 2;0W -0W]                                     / long
G[`u64]:at[w*1000003;1;0W]                                                      / to long, as long as it fits
G[`e]:at["e"$(-1000000+w mod 2000001)%64;1 2 4;(0we;-0we;"e"$fb 0N)]            / real, with -0.0 in row 4
G[`f]:at[(w-2147483648)%1024;1 2 4 5 6;(0w;-0w;fb 0N;1e308;fb 1)]               / float, down to the least one there is
G[`f16]:"e"$(-1000+w mod 2001)%8                                                / half a real
G[`s`hc]:(`$"k",/:string w mod 40;`$"v",/:string w)                             / few names, and all different
G[`p`pz`i96]:3#enlist"p"$(w-2147483648)*1000000007                              / nanoseconds; with a zone; the old 96 bits
G[`pu]:"p"$1000*(w-2147483648)*1000003                                          / microseconds
G[`pm]:"p"$1000000*(w-2147483648)*1003                                          / milliseconds
G[`d]:"d"$-20000+w mod 40000                                                    / days, also before 1970
G[`t`nu`nn]:("t"$w mod 86400000;"n"$1000*w;"n"$7*w)                             / times of day in ms, us and ns
G[`n`dz]:("n"$z;z:(w-2147483648)*1000003)                                       / a duration; a decimal without a scale
dt:{"F"$(("";"-")x<0),string[(abs x)div 100],".",-2#"0",string(abs x)mod 100}   / 100ths as text, and that as a float
G[`dc]:dt each -999999999+w mod 1999999999                                      / a decimal of two places: the nearest float
hx:{raze string raze -4#'0x0 vs'x mod 4294967296}                               / four numbers as 32 digits
G[`g]:{"G"$"-"sv 0 8 12 16 20 cut hx(y;x;3*y;1+5*y)}'[i;w]                      / UUIDs
nl:{$[x=`b;y;@[y;where 3=i mod 7;:;first 0#y]]}                                 / every seventh row is null, but not in b
B:{(-8!`#x)~-8!`#y}                                                             / equal by the bytes, whatever attribute a read sets
{[f]p:hsym`$dir,"files/",string[f],".parquet";n:cols r:.pq.read p;              / a file
 {[f;p;r;c]g:nl[c;G c];T[string[f],", column ",string c;                        / a column of it
  B[g;r c]&B[g;.pq.raw.read[(p;c)]c]]}[f;p;.Q.pqm r]each n;                     / in the whole table, and read alone
 T[string[f],": all is there";(300=count r)&n~(.pq.meta p)`cols]                / rows from the footer
 }each`pa_brotli_v2`pa_delta_v2`pa_bss_v1`pa_i96`pl_zstd;                       / a codec that .pq.write lacks, and four encodings
fin"test_pq_files"                                                              / the line that run.sh reads
