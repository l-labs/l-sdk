/ faults.q: for test.py. A line with "/ !" has one fault, and no other line has.
a:1 2 3                                                                         / fine
f1:{[x;y] x+(y*2}                                                               / ! the ( is still open
f2:{x+1)}                                                                       / ! no ( before it
f3:g[1;(2 3]                                                                    / ! the ( is still open
f4:"no end                                                                      / ! a string without an end
f5:1.2.3+4                                                                      / ! not a number
f6:a>2020.13.01                                                                 / ! there is no month 13
f7:{[a;b;c;d;e;f;g;h;i] a}                                                      / ! 8 parameters at most
f8:select from t where                                                          / ! no condition
f9:select from t where a=1,                                                     / ! nothing follows the comma
f10:99999999999999999999                                                        / ! larger than a long
/ )( a comment with ") brackets
/
a block comment ( " with anything
\
ok:{[price;size]                                                                / a function over some lines
  / inner ] comment
  s:"a ) string \" with ] both";                                                / brackets in a string are text
  price wavg size                                                               / the result
 }                                                                              / indented, so it belongs to ok
f11:{[x]                                                                        / a function whose end is in column 1
  x+1                                                                           / the result
}                                                                               / ! begins a new statement
\l other.q
v::select from t where a>1                                                      / a view
k)b:+/a                                                                         / a line of k
p)print("a )(")                                                                 # a line of Python
w:.pq.rg[f;`a;0;1]                                                              / the plugin's name
r:ok[1 2;                                                                       / ! as while you type a call
