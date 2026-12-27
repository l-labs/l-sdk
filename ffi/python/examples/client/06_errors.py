# 06_errors: trigger common failures and check their statuses and messages.
# Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
#   python3 06_errors.py [port [host]]
import os                                                                       # os.environ supplies L_PORT and L_HOST.
import sys                                                                      # sys supplies the arguments and the exit status.

import l                                                                        # The l-client wheel supplies L's Python API. SDK failures raise subclasses of l.Error.

bad = 0                                                                         # Counts the cases whose status differed from the expected one.


def arg(i, var, default):                                                       # Return argument i, or else environment variable var, or else default.
    return sys.argv[i] if len(sys.argv) > i else os.environ.get(var, default)   # The port is argument 1 and the host is argument 2.


def expect(what, want, call, *args):                                            # Run call(*args), print its status and count it if the status is not the expected one.
    global bad                                                                  # Update the same failure count across all calls to expect.
    try:                                                                        # Isolate this case so an expected L error cannot end the test run.
        call(*args)                                                             # Discard any returned value. Its handle is released when Python collects the object.
        got, msg = l.OK, ""                                                     # Success has no message.
    except l.Error as e:                                                        # Catch the SDK error so the remaining cases can run.
        got, msg = e.status, e.message                                          # Take the status and the decoded message. e.message_bytes holds the raw bytes.
    print(f"{what:<26} {l.status_name(got):<10} {msg}")                         # Print the case, the status's C name and the message.
    bad += got != want                                                          # Count any unexpected status, including unexpected success.


def main(host, port):                                                           # Setup failures raise out of main. The cases themselves are only counted.
    with l.start() as ctx, ctx.open(l.TCP, host, port) as c:                    # Start a client and connect over TCP. Leaving with closes c before stopping ctx.
        expect("refused connect", l.IO, ctx.open, l.TCP, "127.0.0.1", 1)        # Expect l.IOFailure if local port 1 refuses the connection.
        expect("remote error", l.REMOTE, c.eval, "1+`a")                        # Adding an integer to a symbol makes the server return a type error, raising l.RemoteError.
        expect("same conn after it", l.OK, c.eval, "1+1")                       # Verify that the same connection still works after l.RemoteError from eval.
        expect("recv deadline", l.TIMEOUT, c.recv, 50)                          # Expect l.Timeout after 50 ms without a complete message. Keep c and any partial data.
        expect("bad call name", l.ARG, c.call, "9lives")                        # A leading digit makes this name invalid. l.ArgError is raised before sending.
        v = c.eval("1 2 3")                                                     # Get three signed 64-bit integers for the type and index checks.
        a = ctx.item(v, 0)                                                      # Get the first integer as a separate L value. Indexes start at zero.
        expect("unbox a long as F64", l.TYPE, ctx.unbox, a, l.F64)              # Reading an integer as a float is refused with l.TypeMismatch. Nothing is converted.
        expect("item 5 of 1 2 3", l.RANGE, ctx.item, v, 5)                      # Valid indexes run from 0 to the length minus 1, so index 5 raises l.RangeError.
        t = c.eval("([]a:1 2)")                                                 # Create a two-row table whose only column is a, for the missing-column test.
        expect("field `b of ([]a)", l.MISSING, ctx.field, t, "b")               # The table has no column b, so l.Missing. Names are matched byte for byte.
        with ctx.open(l.TCP, host, port, io_ms=200) as d:                       # Use a separate connection whose reply and write-stall deadlines are 200 ms.
            expect("reply past io_ms", l.TIMEOUT, d.eval,                       # Run a deliberately slow query on the second connection.
                   "{t:.z.p+0D00:00:01;while[.z.p<t];1}[]")                     # Loop on the server clock for one second. The 200 ms reply timeout closes d's socket.
            expect("eval after that", l.CLOSED, d.eval, "1")                    # The socket is already closed. eval raises l.Closed, and leaving with releases the handle.
    print(f"{bad} unexpected")                                                  # Zero means every actual status matched its expected status.


if __name__ == "__main__":                                                      # Run only as a program, not when imported.
    try:                                                                        # Only a failed setup step raises an L error this far.
        main(arg(2, "L_HOST", "127.0.0.1"), int(arg(1, "L_PORT", 5010)))        # Default to local port 5010. A nonnumeric port raises ValueError before L starts.
    except l.Error as e:                                                        # Report a failed setup step. Cases before it may already have printed.
        sys.exit(f"setup: {e}")                                                 # Print the status name and message to stderr, then exit 1.
    sys.exit(bad != 0)                                                          # Exit 0 only if every case matched.
