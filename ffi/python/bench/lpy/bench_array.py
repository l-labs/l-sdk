"""Compare a retained array with a factory, including creation and L sum.

Run each arm in a fresh Python process. Use the same input and verify
every stored value. Capture peak RSS through the L reduction.
"""
import argparse                                                                 # Parse the ownership mode and row count
import resource                                                                 # Read peak resident memory
import sys                                                                      # Select platform memory units
from time import perf_counter_ns                                                # Measure elapsed time in nanoseconds

import numpy as np                                                              # Build and verify native arrays
import lpy                                                                      # Run the embedded L session


def main(mode, rows):                                                           # Compare one ownership path per process
    l = lpy.start(workers=1)                                                    # Fix the worker count for both modes
    l("volume:{sum x`qty};42")                                                  # Define the quantity reduction in L
    volume = l.volume                                                           # Resolve it before starting the timer
    pointers = []                                                               # Remember allocation addresses without retaining arrays

    def produce(n):                                                             # Generate identical inputs for both modes
        qty = np.arange(n, dtype=np.int64)                                      # Allocate signed long quantities
        qty %= 10007                                                            # Repeat a fixed cycle in place
        qty += 1                                                                # Shift the cycle to start at one
        pointers.append(qty.ctypes.data)                                        # Record storage before the handoff
        return qty                                                              # Deliver the populated array

    start = perf_counter_ns()                                                   # Start timing input construction
    if mode == "retain":                                                        # Keep a mutable Python owner
        qty = produce(rows)                                                     # Create the array directly
    else:                                                                       # Use the factory ownership path
        qty = lpy.array(produce, rows)                                          # Let lPy manage production and transfer
    created = perf_counter_ns()                                                 # Mark the end of construction
    l["orders"] = lpy.Table(qty=qty)                                            # Assign the quantity column in L
    active = l.orders                                                           # Read back the live table
    stored = perf_counter_ns()                                                  # Finish timing storage and lookup
    total = volume(active)                                                      # Sum the published column in L
    end = perf_counter_ns()                                                     # Exclude validation from elapsed time
    peak = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss                   # Include the reduction in peak usage
    if sys.platform == "darwin":                                                # Detect byte-based RSS reporting
        peak /= 1024                                                            # Normalize macOS bytes to KiB
    col = active["qty"]                                                         # Inspect the stored column
    shared = (pointers[0] == qty.ctypes.data == col.ctypes.data)                # Compare original, returned and stored addresses
    assert col.dtype == np.int64 and not col.flags.writeable                    # Require immutable signed longs
    assert shared == (mode == "factory")                                        # Expect shared storage only from the factory
    if mode == "retain":                                                        # Probe isolation of retained storage
        qty[:1] = 0                                                             # Modify the source after publication
    assert len(col) == rows                                                     # Check the full row count
    for i in range(0, rows, 65536):                                             # Validate in bounded chunks
        j = min(i + 65536, rows)                                                # Clip the final chunk
        assert np.array_equal(col[i:j], np.arange(i, j) % 10007 + 1)            # Reconstruct the expected cycle by index
    q, r = divmod(rows, 10007)                                                  # Split into complete cycles and a remainder
    assert total == q * 10007 * 5004 + r * (r + 1) // 2                         # Check cycle sums plus the triangular tail
    print(mode, rows, (created - start) / 1e6, (stored - created) / 1e6,        # Report construction and publication in milliseconds
          (end - stored) / 1e6, (end - start) / 1e6, peak, shared, total,       # Include reduction, total time, memory and checks
          sep=",")                                                              # Emit a comma-separated record
    lpy.stop()                                                                  # Stop the owned session


if __name__ == "__main__":                                                      # Parse options only when run directly
    parser = argparse.ArgumentParser(description=__doc__)                       # Use the benchmark description for help
    parser.add_argument("mode", choices=("retain", "factory"))                  # Run a single ownership mode
    parser.add_argument("--rows", type=int, default=1_048_576)                  # Set the input size
    args = parser.parse_args()                                                  # Read command-line options
    if args.rows < 8192:                                                        # Require enough rows for the transfer path
        parser.error("use at least 8192 rows to exercise ownership transfer")   # Explain the minimum useful size
    main(args.mode, args.rows)                                                  # Measure the selected case
