# 03_build: build a vector, a dict and a table here; store them on the server.
# Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
#   python3 03_build.py [port [host]]
import os                                                                       # os.environ supplies L_PORT and L_HOST.
import sys                                                                      # sys supplies the arguments and the exit status.

import l                                                                        # The l-client wheel supplies L's Python API. SDK failures raise subclasses of l.Error.


def arg(i, var, default):                                                       # Return argument i, or else environment variable var, or else default.
    return sys.argv[i] if len(sys.argv) > i else os.environ.get(var, default)   # The port is argument 1 and the host is argument 2.


def main(host, port):                                                           # Let the caller report any L error that this example does not handle.
    with l.start() as ctx, ctx.open(l.TCP, host, port) as c:                    # Start a client and connect over TCP. Leaving with closes c before stopping ctx.
        sym = ctx.array(l.SYM, ["NVDA", "AMD", "INTC"])                         # Copy stock symbols into an L vector. Names may be str or bytes.
        px = ctx.array(l.F64, [131.25, 160.5, 21.75])                           # Copy the prices into an L vector of 64-bit floating-point numbers.
        qty = ctx.array(l.I64, [300, 200, 100])                                 # Copy three signed 64-bit integers. A compatible contiguous buffer also works.
        price = ctx.dict(sym, px)                                               # Map symbols to prices. The dictionary retains both vectors. Unequal lengths raise l.RangeError.
        orders = ctx.table({"sym": sym, "px": px, "qty": qty})                  # Build a plain table in dictionary order. It retains the columns. Unequal lengths raise l.ArgError.
        c.send("set", ctx.atom(l.SYM, "price"), price)                          # Send the name and dictionary to set. Wait for the write only. Success does not confirm storage.
        c.call("set", ctx.atom(l.SYM, "orders"), orders)                        # Ask set to store the table. Wait for the returned symbol orders and discard it.
        rows = ctx.unbox(c.eval("count orders"), l.I64)                         # Ask for the row count and copy it into a Python int. A different reply type raises l.TypeMismatch.
        amd = ctx.unbox(c.eval("price`AMD"), l.F64)                             # Look up AMD in price after the earlier set request and copy its price into a Python float.
        print(f"orders has {rows} rows; price`AMD is {amd:.2f}")                # Expect 3 rows and 160.50.
        if rows != 3:                                                           # Check that all three orders reached the server.
            raise l.RangeError(l.RANGE, "lost rows")                            # Raise our own l.RangeError for the wrong row count.


if __name__ == "__main__":                                                      # Run only as a program, not when imported.
    try:                                                                        # Turn any L error into an exit status in one place.
        main(arg(2, "L_HOST", "127.0.0.1"), int(arg(1, "L_PORT", 5010)))        # Default to local port 5010. A nonnumeric port raises ValueError before L starts.
    except l.Error as e:                                                        # Catch every SDK error. Each status raises its own subclass of l.Error.
        sys.exit(str(e))                                                        # Print the status name and any diagnostic to stderr, then exit 1.
