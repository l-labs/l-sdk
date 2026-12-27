/ charge.q: the L function that debug.q and debug.py stop in
charge:{[px;n]                                                                  / Take a price and a quantity
  gross:px*n;                                                                   / Set the breakpoint here, on line 3
  gross+2};                                                                     / Add a fixed fee
