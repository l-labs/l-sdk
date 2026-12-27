/ t.q: what every test here starts with: where it is, a directory of its own, a
/ count of what is right and wrong, and one last line that run.sh reads.
dir:{$[any x="/";(1+last where x="/")#x;""]}string .z.f                         / the directory of the script L was given
if[not"/"=first dir;dir:(first system"pwd"),"/",dir]                            / whole, for a child process and after a cd
D:(first system"mktemp -d \"${CH_TMP:-${TMPDIR:-/tmp}}/ch.XXXXXX\""),"/"        / new and empty: two runs at once share nothing
F:{hsym`$D,x}                                                                   / a path in it
pass:0;fail:0                                                                   / the two counts
T:{[nm;ok]$[ok~1b;pass+:1;[fail+:1;-1"  FAIL ",nm]];}                           / quiet when right; only 1b is right
fin:{[nm]if[not"m"=first string .z.o;system"rm -rf '",(-1_D),"'"];              / on a Mac the directory stays: files of a dead child can be open
 -1 nm,": ",string[pass]," passed, ",string[fail]," failed";                    / the line run.sh reads
 exit"i"$(0<fail)|0=pass}                                                       / a test that tested nothing failed
has:{[r;w]$[10h=type r;all 0<count each ss[r]each$[10h=type w;enlist w;w];0b]}  / is r an error text that says every word of w?
