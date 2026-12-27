"""Measure Python-first calls inside one process and validate every result."""
import argparse                                                                 # Read workload parameters
from statistics import median                                                   # Summarize repeated samples
from time import perf_counter_ns                                                # Measure high-resolution elapsed time

import l as sdk                                                                 # Use the native SDK for the baseline
import lpy                                                                      # Test the live Python bridge


def run(name, op, n, rounds, expected=42):                                      # Measure a callable with a known result
    assert op() == expected                                                     # Validate and warm up before timing
    samples = []                                                                # Collect per-operation latencies
    for _ in range(rounds):                                                     # Repeat batches independently
        before = perf_counter_ns()                                              # one clock reading before the batch and one after it
        total = 0                                                               # a wrong result anywhere changes the sum
        for i in range(n):                                                      # enough calls to hide the cost of the clock
            total += op()                                                       # Include every result in the check
        samples.append((perf_counter_ns() - before) / n)                        # Normalize elapsed time by call count
        assert total == n * expected, name                                      # Validate the batch outside the timer
    print(f"{name:20} {median(samples):9.1f} ns",                               # Compare the medians
          *(round(v) for v in samples))                                         # The single rounds show the spread


def measure(rows, loops, rounds):                                               # Compare call paths in one interpreter
    # Own the embedded context for the full benchmark
    with sdk.start(sdk.EMBED, 1) as session, \
            session.open(sdk.HOST) as conn:                                     # Open the baseline connection to the same host
        l = lpy.attach(session)                                                 # Attach the bridge to that context
        l("price:{x+y};42")                                                     # Define the common arithmetic operation
        price = l.price                                                         # Resolve a bound function outside the timer

        def quote(x, y):                                                        # Provide a Python callback with two inputs
            return price(x, y)                                                  # Reenter L through the captured function

        l["quote"] = quote                                                      # Make the callback visible to L
        l("nested:{quote[x;y]};42")                                             # Wrap the callback in an L function
        nested = l.nested                                                       # Capture the full nested path
        for name, op in (                                                       # Pair each scalar route with its measurement label
            ("SDK.eval", lambda: conn.query("40+2")),                           # Evaluate source through the SDK
            ("l.eval", lambda: l("40+2")),                                      # Evaluate source through the live namespace
            ("SDK.call", lambda: conn.query("price", 40, 2)),                   # Call by name with SDK conversion
            ("l.call", lambda: l.call("price", 40, 2)),                         # Call by name through the bridge
            ("l.price", lambda: l.price(40, 2)),                                # Resolve the attribute on each invocation
            ("bound", lambda: price(40, 2)),                                    # Reuse the captured function
            ("Python-L-Python-L", lambda: nested(40, 2)),                       # Include the nested callback and return trip
        ):                                                                      # Use the same loop counts across scalar routes
            run(name, op, loops, rounds)                                        # Collect and validate scalar timings
        # Keep the same table in the host for all three access patterns.
        l(f"trades:([]px:{rows}?1000000000000000000j;qty:{rows}?10000j);42")    # Generate one long-valued table in L
        trades = l.trades                                                       # a table that both sides hold: only the way to read it is timed
        assert len(trades["px"]) == rows                                        # Check the requested column length
        assert memoryview(trades["px"]).readonly                                # Require read-only exported storage
        first = int(trades["px"][0])                                            # Save a reference for normalized results
        l("price0:{first x`px};42")                                             # Select the first price in L
        price0 = l.price0                                                       # Bind the selector once
        l["normalize"] = lambda t: int(t["px"][0]) - first + 42                 # Read the column in a Python callback
        l("through:{normalize x};42")                                           # Forward a table through L to Python
        through = l.through                                                     # Bind the full-column callback route
        l["readpx"] = lambda t: t["px", 0] - first + 42                         # Use direct cell access in Python
        l("cellFn:{readpx x};42")                                               # Wrap the cell callback in L
        read = l.cellFn                                                         # Bind the cell route
        for name, op in (                                                       # Compare equivalent first-price reads
            ("table read", lambda: int(l.trades["px"][0]) - first + 42),        # Look up the table on every read
            ("table argument", lambda: price0(trades) - first + 42),            # Pass the retained wrapper to L
            ("table round trip", lambda: through(trades)),                      # Include the Python column callback
            ("cell", lambda: trades["px", 0] - first + 42),                     # Index one cell directly
            ("cell round trip", lambda: read(trades)),                          # Include the Python cell callback
        ):                                                                      # Use a smaller batch for table operations
            run(name, op, max(1, loops // 100), rounds)                         # Keep at least one operation per batch
        assert l("sum 10 20 12") == 42                                          # Verify the session still evaluates source

        if not isinstance(trades["px"], memoryview):                            # Only time NumPy kernels on array-backed columns
            import numpy as np                                                  # Load NumPy outside the timers

            px = trades["px"]                                                   # one lookup: the loop below times NumPy alone
            checksum = np.bitwise_xor.reduce                                    # Use bitwise XOR across every row
            expected = int(checksum(px))                                        # Compute the reference checksum
            l["checkpx"] = lambda t: int(checksum(t["px"]))                     # Expose the same reduction to L
            l("compute:{checkpx x};42")                                         # Route an L table to the Python kernel
            compute = l.compute                                                 # Resolve the callback wrapper once
            m = max(1, 16_777_216 // rows)                                      # Scale repetitions to the column length
            run("NumPy full column", lambda: int(checksum(px)),                 # Measure the direct array reduction
                m, rounds, expected)                                            # Validate against the reference checksum
            run("via L full column", lambda: compute(trades),                   # Measure the same work through L
                m, rounds, expected)                                            # Use identical repetitions and checksum
            assert np.shares_memory(trades["px"], l.trades["px"])               # Check repeated reads share the column


if __name__ == "__main__":                                                      # another script can import run without starting L
    parser = argparse.ArgumentParser(description=__doc__)                       # Use the module summary in help
    parser.add_argument("--rows", type=int, default=1048576)                    # the default is 8 MiB a column
    parser.add_argument("--loops", type=int, default=100000)                    # the table cases make a hundredth of these calls
    parser.add_argument("--rounds", type=int, default=7)                        # an odd number, so that the median is one of the samples
    args = parser.parse_args()                                                  # a wrong option ends here with status 2
    if min(vars(args).values()) < 1:                                            # a batch of no calls would divide by zero
        parser.error("use positive rows, loops and rounds")                     # before L has started
    measure(**vars(args))                                                       # Run all routes with the chosen settings
