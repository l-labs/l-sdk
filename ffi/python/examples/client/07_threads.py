# 07_threads: one context and one connection per thread, all at once.
# A context and its connections belong to the thread that started it, so each
# worker starts its own; nothing L made is shared or locked.
# Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
#   python3 07_threads.py [port [host]]
import os                                                                       # os.environ supplies L_PORT and L_HOST.
import sys                                                                      # sys supplies the arguments, stderr and the exit status.
import threading                                                                # Run independent L clients concurrently in one Python process.

import l                                                                        # The l-client wheel supplies L's Python API. SDK failures raise subclasses of l.Error.


def arg(i, var, default):                                                       # Return argument i, or else environment variable var, or else default.
    return sys.argv[i] if len(sys.argv) > i else os.environ.get(var, default)   # The port is argument 1 and the host is argument 2.


def work(host, port, i, bad):                                                   # A worker starts a context, opens a connection, runs one query and stops.
    k = 100000 * (i + 1)                                                        # Choose a different k per worker. L's til k produces the integers 0 through k-1.
    try:                                                                        # An L error ends this worker only.
        with l.start() as ctx, ctx.open(l.TCP, host, port) as c:                # Create both handles on this worker. Close c before stopping ctx, even if the query raises.
            n = ctx.unbox(c.eval(f"sum til {k}"), l.I64)                        # eval releases Python's interpreter lock while it waits, so other workers can run. Copy the integer reply.
        print(f"thread {i}: sum til {k} = {n}")                                 # Print the result. Lines from different workers may appear in any order.
        if n != k * (k - 1) // 2:                                               # Check the reply against the arithmetic sum of 0 through k-1.
            raise l.RangeError(l.RANGE, "bad sum")                              # Report this worker's incorrect sum as l.RangeError.
    except l.Error as e:                                                        # Catch every SDK error. Each status raises its own subclass of l.Error.
        print(f"thread {i}: {e}", file=sys.stderr)                              # Report this worker's failure on stderr with its status name.
        bad.append(i)                                                           # Record this worker's number in the shared failure list for main to count after joining.


def main(host, port):                                                           # Start every worker, then join them all.
    bad = []                                                                    # Collect the numbers of workers that catch an L error.
    ts = [threading.Thread(target=work, args=(host, port, i, bad))              # Make four workers. No L object is passed between threads.
          for i in range(4)]                                                    # i numbers the worker and sets the size of its query.
    for t in ts:                                                                # Start every worker before joining any.
        t.start()                                                               # The worker calls l.start() on its own thread, which then owns that context.
    for t in ts:                                                                # Join every worker before examining the shared failure list.
        t.join()                                                                # Wait for this worker to finish. Its with block has stopped its context by then.
    print(f"{4 - len(bad)} of 4 threads ok")                                    # Subtract workers that reported L errors from the four started.
    return len(bad)                                                             # Return the number of workers that reported an L error.


if __name__ == "__main__":                                                      # Run only as a program, not when imported.
    host, port = arg(2, "L_HOST", "127.0.0.1"), int(arg(1, "L_PORT", 5010))     # Default to local port 5010. A nonnumeric port raises ValueError.
    sys.exit(main(host, port) != 0)                                             # Exit 1 if any worker reported an L error.
