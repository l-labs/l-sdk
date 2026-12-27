/ fills.q: what the fills of a day cost, with a fault in the last one.
/ Start it with a debug port, then attach VS Code:  l fills.q -e 127.0.0.1:4711
fee:`A`B!1.5 2                                                                  / the fee per symbol
cost:{[s;px;n]                                                                  / one fill: symbol, price and number
  gross:px*n;                                                                   / what the shares cost
  gross+fee s}                                                                  / and the fee
day:{[t] sum cost'[t`s;t`px;t`n]}                                               / all fills of a table
.dbg.wait[];                                                                    / hold here until an editor attaches
show day([]s:`A`B;px:10 20f;n:100 50)                                           / 2003.5
show cost[`A;"12";100]                                                          / the price came in as text: type
exit 0                                                                          / ends L, and the session with it
