/ check.q - a subscriber that proves that every row arrived once, in order.
/   l check.q -q TICK_PORT ROWS SECONDS < /dev/null
/ It reads the tickerplant's log, then the live rows, until it has ROWS rows
/ of source.py.  It then makes the same rows itself and compares all of them.
/ When the tickerplant comes back after an end, it reads the whole log again:
/ the rows that it had before must be the start of what the log now holds.
/ The exit status is 0 if all is well.  After SECONDS it judges what it has.

port:`$":127.0.0.1:",.z.x 0                                                     / Where the tickerplant listens
rows:"J"$.z.x 1                                                                 / What the source was told to send
end:.z.p+0D00:00:01*"J"$.z.x 2                                                  / Give up at this time
trade:quote:()                                                                  / Replaced by the tickerplant's schemas
h:0i                                                                            / No connection yet
bad:0                                                                           / Failed checks
full:0b                                                                         / Not all rows are here yet

upd:insert                                                                      / The log and the live calls give a table's name and columns
ack:{[s]}                                                                       / The log's other message has no rows
chk:{[ok;what] -1 $[ok;"  ok   ";"  FAIL "],what; bad+:not ok;}                 / One line a check
join:{[]                                                                        / Subscribe, now or after a restart
  h::@[hopen;(port;1000);0i];                                                   / 0 while nobody listens
  if[not h; :()];                                                               / The timer tries again
  old:(trade;quote);                                                            / What came before the connection was lost
  r:h(`.u.sub;`);                                                               / Schemas, the number of messages and the log
  (key r 0)set'value r 0;                                                       / Start again with empty tables
  -11!r 1 2;                                                                    / Read that many messages; live rows wait in the socket
  if[count old 0;                                                               / Nothing to compare at the first start
    chk[old~(count each old)#'(trade;quote);"the log kept every row seen"]]}    / So no row was published and then lost
.z.pc:{[x] if[x=h; h::0i]}                                                      / The tickerplant has gone

/ The rows of source.py, made from their numbers.
name:`AAPL`MSFT`IBM`NVDA`AMD`INTC`ORCL                                          / The seven symbols in turn
start:2026.01.02D14:30                                                          / Row 0's time; each row is a microsecond later
want:{[]                                                                        / Both tables as they should be
  s:1+til rows; t:s where 0=s mod 5; q:s where 0<s mod 5;                       / Every fifth row is a trade
  f:{(x;start+1000*x;name x mod 7;100+.25*x mod 64)};                           / The four columns that both have
  (flip cols[trade]!f[t],enlist 100*1+t mod 8;                                  / A trade's size
   flip cols[quote]!f[q],(100.25+.25*q mod 64;100*1+q mod 8;100*1+q mod 16))}   / A quote's other side
done:{[]                                                                        / Compare and end
  if[()~trade; -1"check: FAIL, no tickerplant"; exit 1];                        / It has never answered
  got:(trade;quote); w:want[];                                                  / Each a pair of tables
  n:sum count each got; chk[rows=n;(string n)," of ",(string rows)," rows"];    / Too many is as wrong as too few
  chk[all{x~asc distinct x}each got@\:`seq;"numbers rise, none twice"];         / Within each table
  chk[got~w;"every value is as sent"];                                          / All columns and types
  -1"check: ",$[bad;"FAIL";"PASS"]; exit bad>0}                                 / The status is the verdict
.z.ts:{[]                                                                       / Ten times a second
  if[.z.p>end; done[]];                                                         / Judge whatever is here by now
  if[not h; join[]];                                                            / First connection or a new one
  if[full<rows<=(count trade)+count quote;                                      / The last row has just come
    full::1b; end::.z.p+0D00:00:01];}                                           / Wait a second for a row too many
system"t 100";                                                                  / The timer does all the work
