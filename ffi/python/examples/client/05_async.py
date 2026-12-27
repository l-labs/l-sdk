# 05_async: send three requests, receive their echoes and poll between reads.
# Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
#   python3 05_async.py [port [host]]
import os                                                                       # os.environ supplies L_PORT and L_HOST.
import select                                                                   # select uses c.fileno() to watch the borrowed socket. Leave reading and closing to L.
import sys                                                                      # sys supplies the arguments and the exit status.

import l                                                                        # The l-client wheel supplies L's Python API. SDK failures raise subclasses of l.Error.


def arg(i, var, default):                                                       # Return argument i, or else environment variable var, or else default.
    return sys.argv[i] if len(sys.argv) > i else os.environ.get(var, default)   # The port is argument 1 and the host is argument 2.


def main(host, port):                                                           # Let the caller report any L error that this example does not handle.
    with l.start() as ctx, ctx.open(l.TCP, host, port, io_ms=5000) as c:        # Close c before stopping ctx. A 5 s reply wait or write stall times out and closes c.
        c.eval("echo:{(neg .z.w) x;}")                                          # Define echo on the server. .z.w identifies the caller and neg sends x back as a separate message.
        try:                                                                    # No message was requested yet, so the receive below should time out.
            c.recv(100)                                                         # Wait up to 100 ms for one message. Expect l.Timeout if none arrives.
            raise l.ArgError(l.ARG, "unsent message")                           # A message that did arrive is unexpected. Raise our own l.ArgError, this example's choice.
        except l.Timeout as e:                                                  # A receive timeout preserves both the connection and any partial message.
            print(f"recv 100 ms: {e}")                                          # Print the timeout: L_TIMEOUT and its message.
        x = ctx.atom(l.I64, 42)                                                 # Make one L integer to lend to all three sends.
        for _ in range(3):                                                      # Send three times without waiting for a reply in between.
            c.send("echo", x)                                                   # Lend x until the write finishes. The server sends the echo separately.
        got, n = 0, 0                                                           # got sums the echoes and n counts them.
        while n < 3:                                                            # Count complete echoes only. Retries leave n unchanged.
            try:                                                                # Try recv before select because L may already have buffered a complete message.
                got, n = got + ctx.unbox(c.recv(l.NO_WAIT), l.I64), n + 1       # Poll for one whole message and add its integer. l.Again means none is complete yet.
            except l.Again:                                                     # No whole message yet. Wait for the socket to become readable.
                if not select.select([c], [], [], 5)[0]:                        # Wait up to 5 s for readability. An empty result means timeout. Otherwise retry recv.
                    raise l.Timeout(l.TIMEOUT, "no message in 5 s")             # Report our own timeout if the socket stays unreadable for 5 s.
        print(f"{n} messages, sum {got}")                                       # Expect 3 messages, sum 126.
        if got != 126:                                                          # Check the sum as well as the number of messages.
            raise l.RangeError(l.RANGE, "lost an echo")                         # Raise our own l.RangeError for an incorrect echo sum.


if __name__ == "__main__":                                                      # Run only as a program, not when imported.
    try:                                                                        # Turn any L error into an exit status in one place.
        main(arg(2, "L_HOST", "127.0.0.1"), int(arg(1, "L_PORT", 5010)))        # Default to local port 5010. A nonnumeric port raises ValueError before L starts.
    except l.Error as e:                                                        # Catch every SDK error. Each status raises its own subclass of l.Error.
        sys.exit(str(e))                                                        # Print the status name and any diagnostic to stderr, then exit 1.
