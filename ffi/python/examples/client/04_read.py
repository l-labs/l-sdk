# 04_read: read a large vector in place (span), or copy it out (read) when the
# status says the storage cannot be lent; then keep one past the context.
# Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
#   python3 04_read.py [port [host]]
import os                                                                       # os.environ supplies L_PORT and L_HOST.
import sys                                                                      # sys supplies the arguments and the exit status.

import l                                                                        # The l-client wheel supplies L's Python API. SDK failures raise subclasses of l.Error.


def arg(i, var, default):                                                       # Return argument i, or else environment variable var, or else default.
    return sys.argv[i] if len(sys.argv) > i else os.environ.get(var, default)   # The port is argument 1 and the host is argument 2.


def total(ctx, v, q):                                                           # Sum a vector of signed 64-bit integers from ctx and label it with its query.
    n = ctx.info(v).len                                                         # Get the number of elements for the block-reading loop.
    try:                                                                        # span raises l.CopyRequired when it cannot lend the storage.
        with ctx.span(v, l.I64) as xs:                                          # Borrow a read-only memoryview that keeps v alive until the view is released.
            t, how = sum(xs), "span"                                            # Sum the elements in place. The view is released when the with block ends.
    except l.CopyRequired:                                                      # Compressed or misaligned integers need a copying read.
        buf = memoryview(bytearray(8 * 8192)).cast("q")                         # Use one 8192-element (64 KB) buffer instead of copying the whole vector.
        t, how = 0, "read"                                                      # Start a new running total and label the fallback for display.
        for o in range(0, n, len(buf)):                                         # Advance by the buffer capacity so consecutive reads do not overlap.
            k = min(len(buf), n - o)                                            # The final block may be shorter than the buffer.
            ctx.read(v, o, l.I64, k, out=buf[:k])                               # Copy or decode k integers into the reusable buffer. An invalid range raises l.RangeError.
            t += sum(buf[:k])                                                   # Add only the k newly read integers, especially in the final block.
    print(f"{q:<14} {n} lanes by {how}, sum {t}")                               # Print the query, the element count (the SDK calls an element a lane), the read method and the sum.
    return t                                                                    # Return the sum. The caller still holds v.


def main(host, port):                                                           # Let the caller report any L error that this example does not handle.
    with l.start() as ctx:                                                      # Start this thread's client context. Leaving with stops it.
        with ctx.open(l.TCP, host, port) as c:                                  # Connect and log in. Refusal raises l.IOFailure. Leaving with closes c.
            rnd = c.eval("1000000?1000")                                        # Ask for one million random integers from 0 through 999, eight bytes each.
            seq = c.eval("til 1000000")                                         # Ask for 0 through 999999. This sequence may arrive compressed.
            sym = c.eval("`IBM`MSFT`AAPL")                                      # Each backtick begins a symbol name. The reply contains three names.
        total(ctx, rnd, "1000000?1000")                                         # Print the random sum and keep rnd for the later transfer attempt.
        if total(ctx, seq, "til 1000000") != 499999500000:                      # Check the sum of 0 through 999999, whichever read method succeeded.
            raise l.RangeError(l.RANGE, "wrong sum")                            # Raise our own l.RangeError for an incorrect sum.
        names = ctx.read(sym, 0, l.SYM, 3)                                      # Copy three names into Python bytes objects. A symbol span raises l.CopyRequired.
        print("symbols       ", b" ".join(names).decode())                      # Expect IBM MSFT AAPL.
        try:                                                                    # Request ownership only after the borrowed view has been released.
            lease = ctx.span(rnd, l.I64, owned=True)                            # On success the lease owns the storage, rnd becomes invalid and the lease survives ctx.
        except l.CopyRequired:                                                  # A live view, shared storage or unsuitable layout can prevent transfer. rnd remains valid.
            lease = None                                                        # Record that the optional transfer failed so we skip the later read.
    if lease is None:                                                           # The context has stopped. Check whether we obtained independent storage.
        print("lease          not transferable here")                           # Explain why there is no post-shutdown read.
    else:                                                                       # A successful lease keeps the data alive after the context stops.
        xs = memoryview(lease)                                                  # View the leased elements as a buffer of signed 64-bit integers (format q).
        print(f"lease          {len(xs)} lanes after stop, first {xs[0]}")      # Any thread may read the leased elements.
        xs.release()                                                            # Release the view so it no longer keeps the lease's storage alive.
        lease.release()                                                         # Release the lease now. Any remaining views would defer freeing its storage.


if __name__ == "__main__":                                                      # Run only as a program, not when imported.
    try:                                                                        # Turn any L error into an exit status in one place.
        main(arg(2, "L_HOST", "127.0.0.1"), int(arg(1, "L_PORT", 5010)))        # Default to local port 5010. A nonnumeric port raises ValueError before L starts.
    except l.Error as e:                                                        # Catch every SDK error. Each status raises its own subclass of l.Error.
        sys.exit(str(e))                                                        # Print the status name and any diagnostic to stderr, then exit 1.
