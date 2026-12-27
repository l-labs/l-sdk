"""Measure Python-first reads and transforms. Keep checks outside timing."""
import argparse                                                                 # Read workload settings
import resource                                                                 # Read process memory statistics
import statistics                                                               # the median, which one slow round cannot move
import sys                                                                      # only for its platform name
from time import perf_counter_ns                                                # monotonic, and fine enough for a call of a few hundred ns

import numpy as np                                                              # Compare arrays and shared storage

import lpy                                                                      # Use the embedded bridge


def peak(label):                                                                # Label a memory high-water mark
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss                    # the peak since the start: it never falls
    unit = 1 if sys.platform == "darwin" else 1024                              # Convert native units to bytes
    print("PEAK", label, rss * unit, flush=True)                                # Emit memory data before the next case


def main(rows, rounds):                                                         # Compare transforms on one shared input
    def test(label, run, check, loops=1):                                       # Time one operation with a separate validator
        samples = []                                                            # without the first run, which is printed apart
        for i in range(rounds + 1):                                             # Reserve an extra iteration for first use
            begin = perf_counter_ns()                                           # the clock is on for the first run too
            if loops == 1:                                                      # Keep a single result for validation
                result = run()                                                  # Run the table or column transform
            else:                                                               # Batch short scalar operations
                result = sum(run() for _ in range(loops))                       # Accumulate all frequency counts
            elapsed = (perf_counter_ns() - begin) / loops                       # Normalize duration by operation count
            if loops > 1:                                                       # Check a batch of scalar reads
                assert result == expected * loops                               # Verify the aggregate frequency
            else:                                                               # Validate individual results outside timing
                check(result)                                                   # Apply the case-specific check
            del result                                                          # Drop the result before the next sample
            if not i:                                                           # Separate initial latency
                print("FIRST", label, round(elapsed), flush=True)               # Report the first call immediately
            else:                                                               # Keep only subsequent measurements
                samples.append(round(elapsed))                                  # Store rounded nanosecond samples
        print("MEDIAN", label, statistics.median(samples), *samples,            # The median, then every sample in ns
              flush=True)                                                       # A later crash keeps this line

    l = lpy.start(workers=1)                                                    # Start one embedded worker
    l("system \"S 318921\";42")                                                 # Seed the input generator
    l("tickers:`AMD`META`AAPL`NVDA`IBM`GOOG`TSLA`NFLX`MSFT`ORCL`INTC`QCOM;42")  # Install the ticker population
    peak("ready")                                                               # what L, Python and NumPy take before any data
    l(f"n:{rows};42")                                                           # L makes the columns itself, so nothing is converted
    l("trades:([]id:n?1000000000000000000j;ticker:n?tickers;"                   # Generate identifiers and symbol names
      "px:n?1.;flag:n#1b);42")                                                  # Add double prices and boolean flags
    book = l.trades                                                             # Hold the table for repeated access
    expected = l("sum `AAPL=trades`ticker")                                     # Compute a reference frequency in L
    peak("input")                                                               # Include input creation in the memory report

    def check_count(n):                                                         # Check a scalar frequency result
        assert n == expected                                                    # Match the L count

    assert len(book) == rows                                                    # Validate the number of rows
    assert book["ticker"].count("AAPL") == expected                             # Check symbol counting before timing
    print("INPUT", rows, "HITS", expected)                                      # Describe the workload in the output

    def hits():                                                                 # Define the repeated symbol lookup
        return book["ticker"].count("AAPL")                                     # Count the selected ticker directly

    test("frequency", hits, check_count, 10000)                                 # Batch frequent symbol lookups
    l["reprice"] = lambda t: t.replace(px=lambda a: a + 1.)                     # Expose a price-only transform
    l("adjust:{reprice x};42")                                                  # Wrap the transform in an L call
    adjust = l.adjust                                                           # Resolve the wrapper outside timing
    source = book["px"]                                                         # Keep original prices for comparison

    def validate(data):                                                         # Verify an incremented price column
        # Compare every row using bounded scratch space.
        assert len(data) == len(source)                                         # Require one price per input row
        for i in range(0, len(data), 65536):                                    # Bound comparison memory by block size
            s = slice(i, i + 65536)                                             # Select up to 65536 rows
            assert np.array_equal(data[s], source[s] + 1.)                      # Compare each price with its original plus one

    def check_table(dest):                                                      # Check both retained and changed columns
        assert dest.keys() == book.keys()                                       # Preserve column order
        assert np.shares_memory(dest["id"], book["id"])                         # Share unmodified numeric storage
        assert dest["ticker"] == book["ticker"]                                 # Preserve all ticker values
        assert dest["ticker"].count("AAPL") == expected                         # Recheck symbol frequency after replacement
        validate(dest["px"])                                                    # Validate every updated price

    l["addTick"] = lambda t: t["px"] + 1.                                       # Expose a callback returning a single array
    l("bump:{addTick x};42")                                                    # Route the column transform through L
    bump = l.bump                                                               # Capture the column function
    test("column", lambda: bump(book), validate)                                # Measure just the returned array
    peak("column")                                                              # from here on a line that does not grow means: no more was needed
    test("nested", lambda: adjust(book), check_table)                           # Measure the complete callback route
    peak("nested")                                                              # the same work as the replace below, but called from L
    test("transform", lambda: book.replace(px=lambda a: a + 1.), check_table)   # Time a Python column transform
    peak("transform")                                                           # what the replace adds to the peak of the cases above
    test("numpy", lambda: source + 1., validate)                                # Measure raw NumPy addition
    peak("numpy")                                                               # one plain result array, the least that the job needs
    test("array", lambda: book.replace(px=source + 1.), check_table)            # Replace prices with a computed array
    peak("array")                                                               # the column is ready before replace is called here
    test("list", lambda: book["ticker"].tolist().count("AAPL"), check_count)    # Include conversion to a list before counting
    peak("list")                                                                # one Python object for each row can show here
    lpy.stop()                                                                  # all figures are printed: stopping is not measured


if __name__ == "__main__":                                                      # Run only as a script
    parser = argparse.ArgumentParser(description=__doc__)                       # its first line says what is compared
    parser.add_argument("--rows", type=int, default=1048576)                    # the default is 8 MiB for each column of numbers
    parser.add_argument("--rounds", type=int, default=7)                        # an odd number makes the median one of the samples
    args = parser.parse_args()                                                  # a wrong option ends the run with status 2
    if min(vars(args).values()) < 1:                                            # Reject empty tables or sample sets
        parser.error("use positive rows and rounds")                            # Explain the positive size requirement
    main(**vars(args))                                                          # the names of the options are those of the arguments
