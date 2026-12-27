"""A pandas DataFrame into L, a query over it, and the answer as a DataFrame.

    python frame.py          (the Python that has lPy, NumPy and pandas)
"""
import numpy as np                                                              # Arrays over L's columns
import pandas as pd                                                             # The frames on both ends
import lpy                                                                      # The bridge
from lpy import Symbols, Table, l                                               # Starts L in this process


def to_l(df):                                                                   # A frame as a table of L
    return Table({c: Symbols(df[c]) if df[c].dtype.kind in "OTU" else           # Text as symbols, so that L can group by it
                  df[c].to_numpy() for c in df})                                # Numbers as they are


def to_pandas(t):                                                               # A table of L as a frame
    return pd.DataFrame({c: t[c].tolist() if isinstance(t[c], Symbols)          # Symbols as Python's str
                         else np.asarray(t[c]) for c in t})                     # Numbers without a copy, where NumPy allows


if __name__ == "__main__":                                                      # Run only as a script
    l["trades"] = to_l(pd.DataFrame({"sym": ["IBM", "AMD", "IBM"],              # Three trades
                                     "px": [140.0, 20.0, 150.0],                # Their prices
                                     "qty": [10, 50, 30]}))                     # Their sizes
    vwap = to_pandas(l("0!select vwap:qty wavg px by sym from trades"))         # 0! makes the key an ordinary column
    print(vwap.to_string(index=False))                                          # AMD 20.0 and IBM 147.5
    assert vwap["vwap"].tolist() == [20.0, 147.5]                               # The same as numbers
    lpy.stop()                                                                  # Release the session
