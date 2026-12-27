/ lsp.q: a language server for q, which L runs itself.
/   QINIT=/dev/null l lsp.q -q
/ It talks to the editor over standard input and output. It opens no port and
/ doesn't run your code: L's parser reads it, and nothing evaluates it. QINIT
/ keeps L from running a file q.q in the folder that you work in.
/ names.txt, beside this file, holds the texts. See README.md.

/ ---- Names ----
dir:(1+last -1,where"/"=f)#f:string .z.f                                        / this file's folder, where names.txt is
tab:"\t"vs/:read0 `$":",dir,"names.txt"                                         / name, form, text and example in each line
doc:(`$tab[;0])!1_/:tab                                                         / name -> the other three
all0:{`$(string[x],"."),/:string(key x)except`}                                 / the full names in a namespace of this L
live:(raze key[`.q],all0 each`.Q`.h`.j`.dbg)except`                             / what this L has where the table could be ahead
own0:{$["."=first x;any x like/:(".Q.*";".h.*";".j.*";".dbg.*");1b]}            / must this L have it?
nms:{asc x where(x in live,.Q.res)|not own0 each string x}key doc               / the names to offer
prm:{$[not x in live;();100=type v:value string x;string(value v)1;()]}         / parameters of one of L's functions, not of one here

/ ---- Text: states, statements and places ----
cls:@[256#0;"i"$"\"\\/\n \t";:;1 2 3 4 5 5]                                     / a byte's class: quote, backslash, slash, line, blank
stp:(0 1 0 0 4 4;1 0 2 1 1 1;1 1 1 1 1 1;3 3 3 3 4 3;0 1 0 3 4 4)               / next state by state and class
stt:{4{stp[x;y]}\cls"i"$x}                                                      / state after each byte: 0 4 code, 1 2 string, 3 comment
cod:{(-1_4,stt x)in 0 4}                                                        / 1b where a byte begins in code
blk:{[l]i:where(first each l)in"/\\";m:(count l)#0;                             / lines that aren't q. 1: a lone "/", 2: a lone "\"
 m[i]:{$[all(1_x)in" \t\r";1+"/\\"?x 0;0]}each l i;                             / blanks may follow them, and a CR
 k:0<{(0 1 2;1 1 0;2 2 2)[x;y]}\[0;m];k|0b,-1_k}                                / a comment from 1 to 2; without 1 the 2 ends the file
sts:{[t]                                                                        / statements of a text, as (offset;text)
 l:"\n"vs t;o:0,-1_sums 1+count each l;k:blk l;                                 / lines, their offsets, block comments
 k[0]|:"#!"~2#t;                                                                / a first line for the shell
 l:{$[x;(count y)#" ";y]}'[k;l];                                                / blank those: the offsets stay
 i:where(0<count each l)&not(first each l)in" \t/";                             / L begins a statement in column 1 only
 $[count i;{(x[z]0;"\n"sv y z)}[o;l]each i cut til count l;()]}                 / the lines up to the next one
u16:{(((i<128)|i>191)+(i:"i"$x)>239)}                                           / UTF-16 units that a byte adds: editors count these
pos:{[t;i]l:(0^1+last where"\n"=i#t);                                           / offset -> line and character; l: start of the line
 `line`character!(sum"\n"=i#t;sum u16 l _i#t)}                                  / both from 0
off:{[t;p]s:$[n:"j"$p`line;count[t]^1+(where"\n"=t)n-1;0];                      / line and character -> offset; s: the line's start
 w:(s _t)til(s _t)?"\n";                                                        / the line; past its end is its end
 s+count[w]&(sums 0,u16 w)binr"j"$p`character}                                  / the byte that so many units reach
rng:{[t;a;b]`start`end!(pos[t;a];pos[t;b])}                                     / a range from two offsets
nam:.Q.an,"."                                                                   / what a name is made of
bgn:{[t;i]i-((reverse i#t)in nam)?0b}                                           / where the name begins that ends at i
wrd:{[t;i]b:bgn[t;i];`$(b;(i-b)+((i _t)in nam)?0b)sublist t}                    / the name around i
def:{[t]s:sts t;n:{(x[1]in nam)?0b}each s;                                      / what a text defines, name -> (offset;text)
 j:where(n>0)&":"=s[;1]@'n;(`$n[j]#'s[j;1])!s j}                                / NAME: at the start of a statement

/ ---- Faults ----
bra:{[x]p:where cod[x]&x in"([{)]}";                                            / brackets and quotes: (offset;message) or ()
 r:{[x;a;i]if[0<=a 1;:a];$[x[i]in"([{";(a[0],i;-1);                             / open: remember where
  (count a 0)&(")]}"?x i)="([{"?x last a 0;(-1_a 0;-1);                         / closes the last one
  (a 0;i)]}[x]/[(0#0;-1);p];                                                    / anything else is the fault
 $[0<=r 1;(r 1;"unexpected ",x r 1);                                            / a closing one too many, or the wrong one
  count r 0;(last r 0;"no closing bracket for ",x last r 0);                    / the innermost that stays open
  (last stt x)in 1 2;(last where cod[x]&x="\"";"string without an end");        / at its first quote
  ()]}                                                                          / nothing wrong
lim:"more than 8 parameters, or too many names or constants"                    / L says limit
say:{[x;e]$[e~"limit";(0;lim);                                                  / L's word -> place, text
 e~enlist",";(0|last where cod[x]&x in",";"this query's list isn't finished");  / a column list
 first[e]in .Q.n;(0;e," is neither a number nor a date or time");               / a literal
 (0;"L can't read this: ",e)]}                                                  / the rest in L's own word
chk:{[x]if[(x[0]="\\")|x like"[a-jl-pr-z])*";:()];                              / one statement; commands and p) lines are not q
 if[x like"q)*";x:"  ",2_x];                                                    / what follows is q
 if[count r:bra$[x like"k)*";"  ",2_x;x];:r];                                   / brackets first: L gives no place for a fault
 v:0^first where cod[x]&x=":";if[("::"~x v+0 1)&all(v#x)in nam;                 / NAME:: at the start is a view:
  x:((v+2)#" "),(v+2)_x];                                                       / check its right side
 e:@[{-5!x;::};x;{x}];if[e~(::);:()];                                           / L's parser: it evaluates nothing
 r:say[x;e];i:$[count e;x ss e;0#0];i:i where cod[x]i;                          / where its word stands in the code
 w:x ss"where";w:w where cod[x]w;                                               / a query that ends in where: point there
 $[(e~enlist",")&count w;(last w;"nothing follows where");                      / the usual cause
  (e~enlist",")|0=count i;r;(first i;r 1)]}                                     / else at L's word, or at the start

/ ---- Warnings: what the parse tree shows, though L accepts the line ----
sem:{c:x where cod x;sum(";"=c)&(0=d)&mins 0<=d:sums(c in"([{")-c in")]}"}      / the ; between a call's arguments
bdy:{$[x like"k)*";2_x;x]}                                                      / a function's source from its {
hed:{x:ltrim 1_-1_bdy x;$["["=first x;(0,1+x?"]")cut x;("";x)]}                 / its [a;b], and the rest
par:{x:trim x;if[not"{"~first bdy x;:()];h:hed x;                               / the parameters in a function's source:
 $[count h 0;trim each";"vs 1_-1_h 0;                                           / named ones
  x like"* from *";@[{string value[-5!x]1};x;()];                               / one that only a query uses isn't counted: ask L
  enlist each(1+max 0,"xyz"?xyz h 1)#"xyz"]}                                    / or x, y and z
xyz:{x:?[cod x;x;" "];x:?[0<sums[x="{"]-0^prev sums x="}";" ";x];               / those that its code uses, but for functions in it,
 j:where x in"xyz";b:(" ",x)[j]in nam,"`";                                      / as whole names
 x j where not b|(x," ")[1+j]in nam}                                            / nothing before them, and nothing after
npr:{count value[x]1}                                                           / how many L counts: right, but slow for a whole file
own:(string v i)!key[.q]i:where 100=type each v:value .q                        / L's own functions: source -> name

/ What a tree does, in the order of the run, as (what;name;count;source)
evs:{[s;l]raze ev[s]each l where not l~\:(::)}                                  / of a list; a hole, as in g[;1], does nothing
src:{(count par x;x)}                                                           / a function's source, after how many arguments it takes
ev:{[s;t]y:type t;if[y=-11;:enlist(`read;t;0;s)];                               / s: the source that t is from
 if[y=100;:$[(z:string t)in key own;();enlist(`func;`;0;z)]];                   / a function in it: later, by itself
 if[(not y in 0 11h)|2>count t;:()];h:t 0;a:1_t;                                / a constant; else h is applied to a
 if[any[h~/:(:;::)]&(2=count a)&-11=type a 0;:evs[s;1#1_a],enlist               / NAME:value and NAME::value,
  ($[h~(:);`set;`glob];a 0),$[100=type a 1;src string a 1;(0;"")]];             / how many a function takes, and its source
 if[any[h~/:(?;!)]&3<count a;:evs[s;1#a]];                                      / a query: names in it can be columns
 if[any[h~/:(";";`if)]|(h~($))&2<count a;:evs[s;a]];                            / statements run from left to right
 if[any h~/:`while`do;e:evs[s;a];                                               / a loop comes back,
  :e iasc not`set~/:first each e];                                              / so what it sets counts first
 e:evs[s;reverse a];if[-11=type h;:e,enlist(`call;h;count a;s)];                / arguments run from the right
 e,:evs[s;enlist h];if[(100<>type h)|2>count a;:e];z:string h;                  / h is a function, perhaps one of L's
 if[count[a]<=count par z;:e];if[count[a]<=k:npr h;:e];                         / enough parameters
 e,enlist(`many;own z;(count a;k);$[z in key own;s;z])}                         / too few; own z is empty for the user's

/ The facts of a function, and of those in it. o: names of the functions around
fnc:{[o;z]h:hed z;q:`$par z;                                                    / its body and its parameters
 t:@[{-5!x};$[z like"k)*";"k)";""],h 1;0];                                      / the body alone, as L parses it
 e:enlist[(`;`;0;"")],ev[z;t];g:e where`func=e[;0];                             / never empty
 k:e[;0];n:e[;1];                                                               / what, and which name
 l:(distinct n where(k=`set)&not n like"*.*")except q;                          / its locals
 i:where k in`read`call`set;b:l where`set<>k i n[i]?l;                          / b: read first, set later
 u:(distinct n where k in`read`call)inter o except q,l;                         / u: not its own, but of one around it
 e:e where((k in`call`many)&not n in q,l)|(k=`glob)&not n in l;                 / calls, and globals that it sets
 e:e,((`early;;0;z)each b),(`outer;;0;z)each u;                                 / what may be a mistake
 e,raze fnc[distinct o,q,l]each g[;3]}                                          / and those inside it
fct:{[x]if[(x[0]="\\")|x like"[a-jl-pr-z])*";:()];                              / the facts of a statement
 e:ev[x;@[{-5!x};$[x like"q)*";"  ",2_x;x];0]];                                 / nothing if it has a fault
 if[not count e;:()];k:e[;0];g:where k=`set;                                    / out here each name is global
 if[count g;e:.[e;(g;0);:;`glob]];                                              / also with one colon
 (e where not k in`read`func),raze fnc[0#`]each e[;3]where k=`func}             / and its functions

/ Where a fact is in its statement x: the function's source, and the name there
fnd:{[x;f]z:bdy f 3;b:where x="{";m:string f 1;                                 / a function begins at one of b
 i:$[z~x;0;0^first b where z~/:(count z)sublist/:b _\:x];                       / the first with this source
 j:$[count m;z ss m;0#0];j:j where cod[z]j;                                     / the name, in the code
 j:j where not((" ",z)[j]in nam,"`")|(z,"  ")[count[m]+j]in nam;                / as a whole word
 c:j where"["=(z,"  ")[count[m]+j];                                             / or as a call with so many arguments
 c:c where{[z;k;i]k=1+sem i _z}[z;first f 2]each 1+count[m]+c;                  / which is what runs wrong
 i+0^first c,j}                                                                 / the start if it isn't found
txw:{[f]n:string f 1;k:string f 2;                                              / the text says what will happen
 $[f[0]=`early;n," is read before it is set: '",n," when it runs";              / an unset local
  f[0]=`outer;n," is local to the outer function: here L reads a global";       / L has no closures
  k[0]," arguments for ",$[count n;n;"this function"],                          / more than it takes
   ", which takes ",k[1],": 'rank when it is called"]}                          / L doesn't drop the rest

/ Can the file set the global n by name? t: its text, m: the code in it
has:{[t;s]any not((t,"  ")count[s]+t ss s)in nam}                               / is s in t, as a whole name?
byn:{[t;m;n]q:"."sv -1_p:"."vs n;b:last p;j:t ss b,":";                         / q: its namespace, b: the name in there
 z:(" ",t)j;w:not[z in nam]|z=".";k:(z=".")|not m j;                            / an assignment to b, there or in a string
 k&:not" "=(t,"  ")[1+j+count b];                                               / "b: " in a comment is none
 any(has[t;"`",n];has[t;"`",b];has[t;"\"",b];                                   / as a symbol, or first in a string
  $[count q;(1<sum w)|has[t;"`",q]|0<count t ss q,":";any w&k])}                / or the whole namespace
lod:{[c;x](x like"\\",c," *")|x like"*\"",c," *"}                               / \l and \d, also as system"l ..."

/ The warnings of a file. s: its statements, f: the facts of each
wrn:{[s;f]f:raze(til count f){x,/:y}'f;if[not count f;:()];                     / each fact begins with its statement now
 k:f[;1];n:f[;2];g:`,n where k=`glob;                                           / g: the globals that the file sets
 d:f where(k=`glob)&(1=sum each n=\:g)&0<count each f[;4];                      / functions that it defines once
 p:d[;2]!d[;3];w:d[;2]!d[;0];r:d[;2]!d[;4];                                     / how many each takes, where it is, its source
 c:where(k=`call)&n in key p;c:c where(f[c;3]>p n c)&f[c;0]>w n c;              / called later, with more
 p:npr each -5!'r n c;c@:i:where f[c;3]>p;                                      / L's own count decides
 f:f,{@[x;1 3;:;(`many;x[3],y)]}'[f c;p i];                                     / those are facts too
 f:f where(f[;1]in`many`early)|(f[;1]=`outer)&not f[;2]in g,key .q;             / a global of that name may be meant
 if[not count f;:()];t:"\n"sv x:s[;1];l:where lod["l"]x;                        / a loaded file can set anything
 d:where lod["d"]x;u:distinct f[;2];                                            / so be silent where a global may be another
 b:u!byn[t;cod t]each string u;                                                 / each name is looked for once
 f:f where{[b;l;d;w;e]n:e 2;                                                    / e: one fact
  $[(e[1]=`many)&n in key w;not b[n]|any(l>w n),d within w[n],e 0;              / one function, defined before the call
   e[1]=`outer;not b[n]|0<count l;1b]}[b;l;d;w]each f;                          / the global that the inner function reads
 {[s;f](s[f 0;0]+fnd[s[f 0]1;1_f];txw 1_f;2)}[s]each f}                         / 2: a warning

memo:()!()                                                                      / statement -> its fault and its facts, so an edit checks one
flt:{[t]s:sts t;if[not count s;:()];x:s[;1];                                    / a text's faults and warnings: (offset;message;severity)
 if[20000<count memo;memo::()!()];                                              / enough for the largest files
 n:(distinct x)except key memo;                                                 / only what is new
 if[count n;memo,:n!{(c;$[count c:chk x;();fct x])}each n];                     / c first: facts only without a fault
 r:memo[x][;0];w:memo[x][;1];c:(first each x)in")]}";                           / c: begins with a closing bracket
 r:{$[x&0~first y;(0;"column 1 begins a statement: indent ",z 0);y]}'[c;r;x];   / the usual cause
 r:{$[x&$[count y;y[1]like"no clos*";0b];();y]}'[1_c,0b;r];                     / then the open one above is the same fault
 j:where 0<count each r;r:{(x+y 0;y 1;1)}'[s[j;0];r j];                         / offsets in the whole text; 1: an error
 r,distinct wrn[s;w]}                                                           / then the warnings

/ ---- Answers ----
txt:(0#`)!()                                                                    / the open files: uri -> text
at:{[p]t:txt u:`$p[`textDocument]`uri;(t;off[t;p`position];u)}                  / a question's text, offset and uri
fen:{"```q\n",x,"\n```"}                                                        / code, as Markdown
sig:{[n]$[count p:prm n;string[n],"[",(";"sv p),"]";string n]}                  / a function of L with its parameters
hov:{[t;n]o:def t;if[n in key o;:fen"\n"sv 12 sublist"\n"vs o[n]1];             / the file's own: its source
 if[not n in nms;:$[n in live;fen sig n;""]];                                   / a word without a text
 d:doc n;fen[$[d[0]~string n;sig n;d 0]],"\n",d[1],                             / form and text
  $[count d 2;"\n\n",fen d 2;""]}                                               / and an example
ans:()!()                                                                       / method -> its answer from the parameters
typ:{(1#`triggerCharacters)!enlist enlist each x}                               / typed characters that make an editor ask
can:`textDocumentSync`hoverProvider`definitionProvider!(1;1b;1b)                / 1: each change sends the whole text
can,:`completionProvider`signatureHelpProvider!typ each(1#".";"[;")             / what the server can do
ans[`initialize]:{[p]stg::1;`capabilities`serverInfo!                           / from now on it answers
 (can;`name`version!("L";string .z.k))}                                         / the version is L's build date
ans[`shutdown]:{[p]stg::2;::}                                                   / only exit may follow
ans[`$"textDocument/hover"]:{[p]a:at p;h:hov[a 0;wrd . 2#a];                    / the name under the cursor
 $[count h;(1#`contents)!enlist`kind`value!("markdown";h);::]}                  / null: nothing known
ans[`$"textDocument/completion"]:{[p]a:at p;i:a 1;t:a 0;b:bgn[t;i];             / what is typed begins at b
 l:(0^1+last where"\n"=i#t)_i#t;if[not(last 4,stt l)in 0 4;:()];                / not in a string or comment
 o:key def t;n:distinct(o,nms)where(string o,nms)like(b _i#t),"*";              / the file's names first
 `isIncomplete`items!(300<count n;itm[rng[t;b;i];o]each 300 sublist n)}         / 1b: ask again when more is typed
itm:{[r;o;x]`label`kind`detail`textEdit!(string x;$[x in o;6;3];                / 6 a variable, 3 a function
 $[x in o;"in this file";doc[x]1];`range`newText!(r;string x))}                 / the range takes in the dots
ans[`$"textDocument/signatureHelp"]:{[p]a:at p;s:sts t:a 0;                     / which call the cursor is in
 if[null j:last where s[;0]<=a 1;:(::)];                                        / before the first statement
 x:(a[1]-s[j]0)sublist s[j]1;                                                   / its statement, up to the cursor
 q:reverse where cod[x]&x in"([{)]}";                                           / the brackets, from the right
 k:(sums(-1 1)x[q]in"([{")?1;if[k=count q;:(::)];                               / the first that is still open
 if["["<>x i:q k;:(::)];n:`$bgn[x;i]_i#x;                                       / it must be [ with a name before it
 g:sem(i+1)_x;                                                                  / g: the arguments before this one
 f:$[n in key o:def t;par(1+f?":")_f:o[n]1;count l:prm n;l;                     / parameters: the file's, L's,
  n in key doc;$["["in f:doc[n]0;";"vs -1_(1+f?"[")_f;()];()];                  / or the table's
 if[not count f;:(::)];                                                         / no parameters known
 h:(string[n],"[",(";"sv f),"]";{(1#`label)!enlist x}each f);                   / the form, and each parameter
 `signatures`activeSignature`activeParameter!                                   / one form, its place g
  (enlist`label`parameters!h;0;g)}                                              / editors mark that parameter
ans[`$"textDocument/definition"]:{[p]a:at p;n:wrd . 2#a;                        / where a name is defined
 u:distinct(a 2),key txt;u:u where{y in key def txt x}[;n]each u;               / this file first, then the other open ones
 if[not count u;:(::)];i:def[t:txt u 0][n]0;                                    / nowhere
 `uri`range!(u 0;rng[t;i;i+count string n])}                                    / the name itself

/ ---- The protocol ----
stg:0                                                                           / 0: not yet initialized, 1: at work, 2: shut down
out:{b:.j.j x;1 "Content-Length: ",string[count b],"\r\n\r\n",b;}               / send one message
one:{[t;x]`range`severity`source`message!(rng[t;x 0;1+x 0];x 2;"L";x 1)}        / a fault for the editor; 1: an error, 2: a warning
tell:{[u;t]out`jsonrpc`method`params!("2.0";                                    / a file's faults: an empty list clears them
 "textDocument/publishDiagnostics";`uri`diagnostics!(u;one[t]each flt t));}     / nobody asks, we tell
note:()!()                                                                      / method -> what a notification does
put:{[u;t]if[10<>abs type t;'"text"];txt[`$u]:t:(),t;tell[`$u;t]}               / a file's text now, and what is wrong with it
note[`$"textDocument/didOpen"]:{[p]put . p[`textDocument]`uri`text}             / a file came up
note[`$"textDocument/didChange"]:{[p]                                           / an edit: we asked for the whole text
 put[p[`textDocument]`uri;last[p`contentChanges]`text]}                         / the last one is what the user sees
note[`$"textDocument/didClose"]:{[p]u:`$p[`textDocument]`uri;                   / a closed file
 txt::(enlist u)_txt;tell[u;""]}                                                / forget it, clear its faults
note[`exit]:{[p]exit`int$2<>stg}                                                / 0 only after shutdown
rep:{[i;r]out(`jsonrpc`id,r 0)!("2.0";$[-9h=type i;`long$i;i];r 1)}             / answer; a long, as floats print rounded
bad:{[n;x]-2"lsp.q: ",x;(`error;`code`message!(n;x))}                           / a fault of ours, or a question we don't know
run:{[m]if[not`method in key m;:()];                                            / an answer to us: we ask nothing
 k:`$m`method;p:$[`params in key m;m`params;()!()];                             / one message
 if[not`id in key m;if[k in key note;@[note k;p;bad 0]];:()];                   / a notification has no answer
 rep[m`id]$[(stg=0)&k<>`initialize;bad[-32002;"not initialized"];               / the standard's numbers for these
  stg=2;bad[-32600;"shut down"];                                                / after shutdown
  k in key ans;.[{(`result;x y)};(ans k;p);bad -32603];                         / an answer, or what went wrong
  bad[-32601;"not supported: ",string k]]}                                      / not one of ours
hlf:"\\u[dD][89a-fA-F]??"                                                       / half an emoji, which L refuses in JSON:
jsn:{@[.j.k;x;{[x;e].j.k ssr[x;hlf;"\\ufffd"]}[x]]}                             / put U+FFFD in its place, which is as long
get1:"n=;while IFS= read -r l;do case $l in "                                   / a message from standard input, by the shell:
get1,:"*[Ll][Ee][Nn][Gg][Tt][Hh]:*)n=${l##*[: ]};n=${n%?};;"                    / its length, in the headers, in any case
get1,:"?)break;;esac;done;case $n in "                                          / a line with only a CR ends them
get1,:"''|*[!0-9]*)[ -z \"$l\" ]||echo lsp.q: no Content-Length>&2;;"           / l is empty at the end of the input
get1,:"*)/bin/dd ibs=1 obs=65536 count=$n 2>/dev/null;;esac"                    / and so many bytes, none more
fil:{[f]t:@[{"c"$read1`$":",x};f;0];                                            / check a file without an editor
 if[not 10=type t;-1 f,": L can't open this file";:1];d:flt t;                  / one that isn't there counts too, and the next one follows
 {[f;t;x]p:string value 1+pos[t;x 0];w:(" ";" warning: ")x[2]-1;                / where, and what it is
  -1":"sv(f;p 0;p 1;w,x 1);}                                                    / FILE:LINE:COLUMN: fault
  [f;t]each d;                                                                  / or warning
 count where 1=last each d}                                                     / how many faults
if[count .z.x;exit`int$0<sum fil each .z.x]                                     / l lsp.q -q FILE ...: status 1 for faults
while[count r:raze @[system;get1;""];                                           / until the input ends
 $[99=type m:@[jsn;r;0];run m;rep[::]bad[-32700;"not JSON"]]]                   / no id: which message it was can't be read
exit 0                                                                          / the editor is gone
