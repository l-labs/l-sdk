# 01_connect: open a connection, evaluate source, read the answer, close.
# Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
#   python3 01_connect.py [port [host]]
import os                                                                       # os.environ supplies L_PORT and L_HOST.
import sys                                                                      # sys supplies the arguments and the exit status.

import l                                                                        # The l-client wheel supplies L's Python API. SDK failures raise subclasses of l.Error.


def arg(i, var, default):                                                       # Return argument i, or else environment variable var, or else default.
    return sys.argv[i] if len(sys.argv) > i else os.environ.get(var, default)   # The port is argument 1 and the host is argument 2.


def main(host, port):                                                           # Let the caller report any L error that this example does not handle.
    with l.start() as ctx:                                                      # Start this thread's client context. Leaving with stops it.
        with ctx.open(l.TCP, host, port) as c:                                  # Connect and log in. Refusal raises l.IOFailure, rejected login l.RemoteError and expiry l.Timeout.
            v = c.eval("sum til 10")                                            # Ask the server to sum 0 through 9. The result belongs to ctx. Server errors raise l.RemoteError.
        m = ctx.info(v)                                                         # Read v's kind, type and length after closing c. The context still holds v.
        n = ctx.unbox(v, l.I64)                                                 # Copy one signed 64-bit integer into a Python int. A different type or collection raises l.TypeMismatch.
        print(f"sum til 10 = {n} (kind {m.kind}, type {m.type})")               # Expect 45. Kind 1 means one value and type 7 means a signed 64-bit integer.


if __name__ == "__main__":                                                      # Run only as a program, not when imported.
    try:                                                                        # Turn any L error into an exit status in one place.
        main(arg(2, "L_HOST", "127.0.0.1"), int(arg(1, "L_PORT", 5010)))        # Default to local port 5010. A nonnumeric port raises ValueError before L starts.
    except l.Error as e:                                                        # Catch every SDK error. Each status raises its own subclass of l.Error.
        sys.exit(str(e))                                                        # Print the status name and any diagnostic to stderr, then exit 1.
