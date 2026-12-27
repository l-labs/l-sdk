/ 06_feed.q — a feed handler on L's own event loop.
/   make 06_feed.so
/   l 06_feed.q -q < /dev/null
/ (No line is a lone "/": in a script FILE that opens a block comment.)
/ The script sets up and returns; L's loop then reads the feed.  fin, which
/ the plugin calls at end of stream, checks the table and prints the verdict.
/ The process exits once the watch has ended: L has nothing left to read.

fails:0                                                                         / Count failures across callbacks
chk:{[ok;what] $[ok; -1"  ok   ",what; [fails+:1; -1"  FAIL ",what]];}          / Record each verdict for the final status

-1"06_feed (L_WATCH: a descriptor on L's event loop)";                          / Identify the event loop example

trade:([]sym:`symbol$();price:`float$();size:`long$())                          / Start with typed empty trade columns
batches:0                                                                       / Count deliveries separately from rows
/ upd gets one batch per call: three columns, as a tickerplant's upd does.
upd:{[s;p;z] `trade insert (s;p;z); batches+:1;}                                / Append a batch and count the callback

n:5000                                                                          / Request five thousand records
fin:{                                                                           / Validate the stream at EOF
  chk[n=count trade;                         "every line arrived as a row"];    / Require every record
  chk[(1+til n)~trade`size;                  "in order, none split or lost"];   / Use the sequence field to detect loss or reordering
  chk[(n#`AAPL`MSFT`IBM)~trade`sym;          "symbols framed across reads"];    / Check ticker boundaries across reads
  chk[(100+0.25*(til n) mod 7)~trade`price;  "prices parsed whole"];            / Reconstruct the writer's price cycle
  chk[batches<n;                             "rows came in batches"];           / Require at least one multirow delivery
  if[fails; -1"06_feed: ",(string fails)," FAILURE(S)"; exit 1];                / Report failed checks to the runner
  -1"06_feed: PASS";}                                                           / Mark a complete valid stream

feed:`:./06_feed 2:(`feed;1)                                                    / Load the one-argument producer
fd:feed n                                                                       / Register the socket and retain its descriptor
chk[-7h=type fd;                             "feed answered the watched fd"];   / Require a long atom for the descriptor
/ no exit here: the loop runs the feed, and ends when the watch does
