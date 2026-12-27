/ tick.q - a small tickerplant with a log that survives a restart.
/   l tick.q -q -p 127.0.0.1:5010 [LOG]        (LOG is tick.log if not given)
/ A feedhandler calls .u.upd[table;columns] without waiting and, now and then,
/ .u.ack[number], which answers when all rows up to that number are logged.
/ A subscriber calls .u.sub[table], or .u.sub[`] for both, and gets upd calls.
/ Both tables share one count of numbers, seq, which the source gives out.

trade:([]seq:0#0;time:0#0Np;sym:0#`;price:0#0n;size:0#0)                        / Schemas only: the rows go to the log and the subscribers
quote:([]seq:0#0;time:0#0Np;sym:0#`;bid:0#0n;ask:0#0n;bsize:0#0;asize:0#0)      / Trades and quotes both start with their number
.u.t:`trade`quote                                                               / The tables that a feedhandler may write
.u.y:.u.t!{type each value flip value x}each .u.t                               / The column types a batch must have
.u.n:.u.t!0 0                                                                   / The last number that each table has
.u.a:0                                                                          / Every row up to this number has arrived, in either table
.u.i:0                                                                          / How many messages the log holds
.u.w:.u.t!(0#0i;0#0i)                                                           / The subscribers of each table, by handle
.u.e:(0#0i)!()                                                                  / Feedhandlers whose batch was refused, and why

/ The log: one message per batch or acknowledgement, replayed at the start.
upd:{[t;x] .u.n[t]:last x 0; .u.i+:1;}                                          / A batch moves its table's last number
ack:{[s] .u.a:s; .u.i+:1;}                                                      / An acknowledgement moves the common one
.u.f:$[count .z.x;first .z.x;"tick.log"]                                        / The log's name, from the command line
if[not"/"=first .u.f; .u.f:(system"cd"),"/",.u.f]                               / In full, as a subscriber may run in another folder
.u.f:hsym`$.u.f                                                                 / L names a file by a symbol
if[8>@[hcount;.u.f;0]; .u.f set ()]                                             / A new log is an empty list; fewer than 8 bytes hold no message
.u.g:-11!(-2;.u.f)                                                              / Count the whole messages; a cut one gives their bytes too
.u.s:{"'",ssr[1_string x;"'";"'\\''"],"'"}                                      / A name for the shell, also if a quote is in it
if[1<count .u.g;                                                                / The last run was killed while it wrote
  .u.c:`$string[.u.f],".cut";                                                   / Write beside the log, then rename: a kill here loses nothing
  .u.c 1:read1(.u.f;0;.u.g 1);                                                  / Keep the whole messages
  system"mv ",.u.s[.u.c]," ",.u.s .u.f]                                         / The log ends with a whole message again
-11!.u.f;                                                                       / Run upd and ack for each message
.u.l:hopen .u.f                                                                 / From here on every message is added at the end

/ A log that can't be written must not be passed over: stop, and be restarted.
.u.log:{[m] @[.u.l;enlist m;{-2"tick: log: ",x;exit 1}]; value m;}              / First the log, then the numbers
.u.pub:{[t;m] {[m;h]@[neg h;m;::]}[m]each .u.w t;}                              / A subscriber that has just gone must not stop the others

/ Rows whose number the table already has are left out, so it is safe to send
/ a row twice.  Numbers in a batch must rise.
.u.put:{[t;x]                                                                   / One batch, already known to come from a good connection
  if[not(.u.y t)~type each x;'"type"];                                          / Also refuses a wrong number of columns and an unknown table
  if[1<count distinct count each x;'"length"];                                  / Columns of one length
  if[not all 0<1_deltas x 0;'"order"];                                          / Strictly rising numbers
  if[count[x 0]=k:(x 0)binr 1+.u.n t; :()];                                     / k rows are here already; perhaps all of them
  m:(`upd;t;$[k;k _/:x;x]);                                                     / What is new, as the log and the subscribers get it
  .u.log m; .u.pub[t;m];}                                                       / Subscribers never see a row that the log lacks

/ An asynchronous call has no answer.  So a refused batch marks its connection:
/ nothing more is taken from it, and its next .u.ack says why.
.u.upd:{[t;x]                                                                   / The feedhandler's call
  if[.z.w in key .u.e; :()];                                                    / A later batch must not hide the missing one
  .[.u.put;(t;x);{.u.e[.z.w]:x}];}                                              / Keep the reason until the feedhandler asks
.u.ack:{[s]                                                                     / s: I have sent every row up to s; 0 only asks
  if[.z.w in key .u.e; '"refused: ",.u.e .z.w];                                 / Messages arrive in order, so this one covers all before it
  if[s>.u.a; .u.log(`ack;s)];                                                   / Logged too: a restart answers the same
  .u.a}                                                                         / Go on from the row after this one

.u.sub:{[t]                                                                     / A subscriber's call
  t:$[t~`;.u.t;(),t];                                                           / The empty name means both tables
  if[not all t in .u.t;'"table"];                                               / Only what is there
  .u.w[t]:distinct each .u.w[t],\:.z.w;                                         / Asking twice gives one copy
  (t!value each t;.u.i;.u.f)}                                                   / Schemas, and the log with the messages up to now
.z.pc:{[h]                                                                      / A connection has ended
  .u.w:.u.w except\:h;                                                          / It gets no more rows
  .u.e:(key[.u.e]except h)#.u.e;}                                               / A new one may get the same handle
-1"tick: ",(string .u.a)," rows acknowledged in ",1_string .u.f;                / Ready: the port is open as soon as the script ends
