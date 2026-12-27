/ test_ch_wfail.q: a .ch.write that runs out of room says so and leaves the old
/ file alone, down to the last byte. run.sh caps the size of a file (ulimit -f, with
/ the signal ignored), so a write past the cap fails as on a full disk. For each
/ codec the size goes up one byte at a time across the cap, so every byte of the
/ file's end is once the first that does not fit: the last block, the end mark of
/ an lz4 frame, the last block of a zstd frame.
system"l ",{$[any x="/";(1+last where x="/")#x;""]}[string .z.f],"ch.q"         / T, F and .ch
r:10000000?0x00                                                                 / bytes that no codec can shorten, more than the cap
P:F"t.native";old:([]a:til 9)                                                   / the file that must survive
wr:{[c;n]@[{.ch.write . x;`ok};(([]b:n#r);(P;(1#`codec)!1#c));{`$x}]}           / write n bytes: `ok, or the error
cap:{[c]{[c;l;h]$[2>h-l;l;`ok~wr[c;m:(l+h)div 2];.z.s[c;m;h];                   / halve between a size that fits...
 .z.s[c;l;m]]}[c;0;count r]}                                                    / ...and one that does not: the most bytes that fit
/ one: "" when n bytes are written and read back, or refused with the old file as
/ it was; and which of the two it was
one:{[c;n].ch.write[old;P];w:wr[c;n];.ch.clear[];                               / the old file, then the write
 t:@[{.Q.pqm .ch.read x};P;{`$"unreadable: ",x}];                               / what is there now
 e:$[not(enlist"t.native")~string key hsym`$-1_D;"files left behind";           / a refused write takes its own file away
  `ok~w;$[t~([]b:"h"$n#r);"";"said ok, but the file is wrong"];                 / ok means all of it is there
  not w like"ch_write: *";"error ",string w;t~old;"";                           / an error means nothing changed
  "refused, but the old file is gone"];(`ok~w;e)}                               / (written; what is wrong)
{[c]m:cap c;T[string[c],": the cap is a real one: ",string m;                   / or nothing was tested
  m within 1000 9999000];r:one[c]each n:m+til[90]-80;                           / 80 bytes below it to 9 above
 {[c;n;x]T[string[c],", ",string[n]," bytes: ",x 1;0=count x 1]}[c]'[n;r];      / each size
 T[string[c],": writes that fit";any r[;0]];                                    / one at least must succeed...
 T[string[c],": and writes that do not";not all r[;0]]}each`none`lz4`zstd;      / ...and one be refused, by each codec
fin"CHWFAIL"                                                                    / no half-written file was left
