/ A feedhandler in L with lPy: from source.py to tick.q.
/   L_PYTHON=/path/to/env/bin/python l feed.q -q [SOURCE [TICK [BATCH]]]
/   .. l feed.q -q 127.0.0.1:6000 127.0.0.1:5010 10000
/ Python, inside this process, reads the source and makes columns: bridge.py.
/ L sends them, asks what has arrived and decides what to do after a failure.
/ It goes on by itself when either side comes back.  SIGINT or SIGTERM ends
/ it: it then sends what it has, waits for the tickerplant's answer and exits
/ with status 0.  ../README.md has the format and the promises.

here:"/"sv -1_"/"vs string .z.f; if[not count here; here:enlist"."]             / This script's folder
p:here,"/../../../ffi/python/lpy/p.q"                                           / Where a checkout has lPy's q file
system"l ",$[count key hsym`$p;p;"p.q"]                                         / Start Python; an installed L finds its own by the name
.p.set[`here;here]                                                              / Python looks for modules
.p.e"import sys; sys.path[:0]=[here, here + '/../python']"                      / here, and beside it
py:.p.import`bridge                                                             / bridge.py as a module
stopped:.p.import[`bridge;`stopped]; rest:.p.import[`bridge;`rest]              / Its functions, as functions of L
dial:.p.import[`bridge;`dial]; hangup:.p.import[`bridge;`hangup]                / For the source's connection
read:.p.import[`bridge;`read]                                                   / One batch: last number, trades, quotes

opt:.z.x,(count .z.x)_("127.0.0.1:6000";"127.0.0.1:5010";"10000")               / Arguments, then the defaults of the others
from:opt 0; tick:(`$":",opt 1;2000); most:"J"$opt 2                             / hopen waits two seconds at most
h:0i                                                                            / The tickerplant
sent:acked:rows:base:0                                                          / Numbers of rows; rows of this run, now and at the last line
asked:shown:.z.p                                                                / The last question and the last line
pause:.1                                                                        / Seconds until the next attempt

say:{-1"feed: ",x;}                                                             / A line of output
nap:{[why]                                                                      / Between two attempts to connect
  if[stopped[]; :()];                                                           / No further attempt
  say why,"; again in ",(string pause)," s";                                    / One line for each
  rest pause; pause::5f&2*pause;}                                               / Twice as long next time, at most five seconds

ack:{[n]                                                                        / Ask what has arrived; 0 changes nothing
  got:h(`.u.ack;n);                                                             / It is behind every batch, so it answers for them
  if[n; rows+:got-acked];                                                       / At the start it only tells where to begin
  acked::got; asked::.z.p; pause::.1;}                                          / Nothing up to here is ever sent again
put:{[t;c]                                                                      / One table's part of a batch
  if[count c 0;                                                                 / An empty message helps nobody
    (neg h)(`.u.upd;t;@[c;1;"p"$]); (neg h)[]];}                                / No answer; the flush waits while the socket is full
report:{[]                                                                      / Once a second
  if[1>t:1e-9*"j"$.z.p-shown; :()];                                             / Not after every batch
  say(string rows)," rows, ",(string"j"$(rows-base)%t),                         / Acknowledged in this run, and the pace
    " rows/s, last acknowledged ",string acked;                                 / Where a restart would go on
  base::rows; shown::.z.p;}                                                     / For the next line

/ Python's errors arrive as text.  pump returns the source's, so that the
/ tickerplant stays connected; the tickerplant's own go up to run.
pump:{[]                                                                        / Move batches until something ends
  e:"";                                                                         / No trouble yet
  while[(not stopped[])and 0=count e;                                           / The normal end is a signal
    r:@[read;.01;{x}];                                                          / A batch, nothing, or the reason why the source has gone
    if[10h=type r; e:r; r:()];                                                  / What was sent stays sent
    if[count r; put'[`trade`quote;r 1 2]; sent::r 0];                           / Nothing is read while this waits
    if[(sent>acked)and .z.p>asked+0D00:00:00.25; ack sent];                     / At most this much is sent twice after a failure
    report[]];                                                                  / Also when nothing came
  e}                                                                            / Empty after a signal
session:{[]                                                                     / As long as this tickerplant connection works
  ack 0; sent::acked;                                                           / It knows best what it has
  say"the tickerplant has rows up to ",string acked;                            / After a restart too
  while[not stopped[];                                                          / One turn for each connection to the source
    e:@[{dial . x;""};(from;sent+1;most);{x}];                                  / Ask for the first row that the tickerplant lacks
    if[0=count e; e:pump[]; hangup[]];                                          / Most of the time is spent here
    if[e like"*Gap*"; 'e];                                                      / The source has lost rows: no use in asking again
    if[count e; nap"source: ",e]];                                              / This side stays connected
  ack sent;}                                                                    / Everything that was sent has arrived

done:0b                                                                         / Not yet ended with the tickerplant's answer
while[not done or stopped[];                                                    / One turn for each connection to the tickerplant
  h:@[hopen;tick;{x}];                                                          / A handle, or the reason why not
  e:$[10h=type h;h;@[{session[];""};::;{x}]];                                   / Empty after a signal
  if[10h<>type h; @[hclose;h;::]; @[hangup;::;::]];                             / Either may be closed already
  if[(e like"refused*")or e like"*Gap*"; say e; exit 1];                        / A person is needed: the next try would be the same
  $[count e;nap"tickerplant: ",e;done:1b]];                                     / Then ask it what it has
if[done;                                                                        / Nothing is left behind
  say"stopped; rows up to ",(string acked)," have arrived, ",                   / Where a restart goes on
    (string rows)," in this run";                                               / For the log
  exit 0];                                                                      / The usual end
say"stopped without an answer; rows after ",(string acked),                     / The tickerplant is away
  " are sent again at the next start";                                          / Its log decides
exit"i"$sent>acked                                                              / 1 if some rows are in doubt
