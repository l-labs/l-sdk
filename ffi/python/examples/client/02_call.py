# 02_call: call a named function with arguments and read the table it returns.
# Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
#   python3 02_call.py [port [host]]
import os                                                                       # os.environ supplies L_PORT and L_HOST.
import sys                                                                      # sys supplies the arguments and the exit status.

import l                                                                        # The l-client wheel supplies L's Python API. SDK failures raise subclasses of l.Error.

SETUP = ("trades:([]sym:`IBM`MSFT`IBM`AAPL`IBM;px:101.5 250.25 102 190.75 99.5;"# L source for five trades. ([] starts a table and backticks introduce symbol names.
         "qty:100 200 300 400 500);"                                            # Add one signed 64-bit quantity per trade and finish the table.
         "pick:{[s;lo] select from trades where sym=s, qty>=lo}")               # Define pick to keep trades with symbol s and quantity at least lo.


def arg(i, var, default):                                                       # Return argument i, or else environment variable var, or else default.
    return sys.argv[i] if len(sys.argv) > i else os.environ.get(var, default)   # The port is argument 1 and the host is argument 2.


def main(host, port):                                                           # Let the caller report any L error that this example does not handle.
    with l.start() as ctx, ctx.open(l.TCP, host, port) as c:                    # Start a client and connect over TCP. Leaving with closes c before stopping ctx.
        c.eval(SETUP)                                                           # Define trades and pick on the server and discard the reply.
        t = c.call("pick", ctx.atom(l.SYM, "IBM"), ctx.atom(l.I64, 200))        # Lend a symbol and an integer to pick. Wait for a new value containing the matching trades.
        m = ctx.info(t)                                                         # Read t's metadata. m.len is the row count.
        if m.kind != l.TABLE:                                                   # Require a plain table so parts returns names and columns.
            raise l.TypeMismatch(l.TYPE, "pick did not return a table")         # Raise our own l.TypeMismatch because pick returned something other than a plain table.
        names, _ = ctx.parts(t)                                                 # Get separate values for the names and columns. Only the names are used below.
        hdr = ctx.read(names, 0, l.SYM, ctx.info(names).len)                    # Copy all column names into a Python list of independent bytes objects.
        print("".join(f"{n.decode():<8}" for n in hdr))                         # Decode these UTF-8 names and align them above the columns.
        sym, px, qty = (ctx.field(t, n) for n in ("sym", "px", "qty"))          # Get three independently held column values. An absent name raises l.Missing.
        for i in range(m.len):                                                  # Print one line per row.
            s = ctx.read(sym, i, l.SYM, 1)[0].decode()                          # Copy one symbol name and decode it as UTF-8. A wrong column type raises l.TypeMismatch.
            p = ctx.unbox(ctx.item(px, i), l.F64)                               # Get row i as a separate L value and copy its 64-bit price into a Python float.
            q = ctx.unbox(ctx.item(qty, i), l.I64)                              # Copy the quantity into a Python int. A different L type raises l.TypeMismatch.
            print(f"{s:<8}{p:<8.2f}{q}")                                        # Expect IBM 102.00 300 and then IBM 99.50 500.
        print(f"{m.len} rows")                                                  # Expect two rows after filtering for IBM and quantities of at least 200.


if __name__ == "__main__":                                                      # Run only as a program, not when imported.
    try:                                                                        # Turn any L error into an exit status in one place.
        main(arg(2, "L_HOST", "127.0.0.1"), int(arg(1, "L_PORT", 5010)))        # Default to local port 5010. A nonnumeric port raises ValueError before L starts.
    except l.Error as e:                                                        # Catch every SDK error. Each status raises its own subclass of l.Error.
        sys.exit(str(e))                                                        # Print the status name and any diagnostic to stderr, then exit 1.
