"""lPy's benchmark set, one arm per process: lpy, lpy0 or sdk.

    python bench_set.py lpy|lpy0|sdk [--rounds K]

lpy is lPy with NumPy imported; lpy0 runs lPy's call and callback cells
in a process that never imports NumPy; sdk is the l package (import l).

Prints one line per operation, `RESULT arm op median_ns per-round...`, the
time of one operation in ns. Every result is checked outside the timing.
Operations (the sdk arm has no L -> Python callback; it prints n/a):
  call      Python -> L call round trip, f[40;2] by a bound function
  callback  L -> Python call, cb 41 from an L loop (per call)
  view6     a NumPy view of a 1e6 float column, by name
  view8     the same for a 1e8 float column
  topandas  a 1e6-row table (long, symbol, float) to a pandas DataFrame
  frompd    that DataFrame back to an L table, assigned in L
  keep      a fresh 1e6 float result kept in L storage, assigned in L
  syms<n>   a list of n strs into L (the reuse table sized to n)
  slot<n>   a callback's fresh n-float result adopted from a pool slot
  heap<n>   the same after 9 temporaries filled the slots: heap, copy
  adoptbool, adoptf64  a factory's fresh 1e8-row bool or float array kept
            as the L column (np.ones and the adoption)
  free<n>   one NumPy free outside a call with n arrays kept from calls
Run it through bench_set.sh for the interleaved A/B record.
"""
import argparse                                                                 # one process runs one arm
import statistics                                                               # Calculate median timings
from time import perf_counter_ns                                                # no change of the system's clock can disturb it

ROWS = 1_000_000                                                                # Use one million rows for table cases


def timed(rounds, loops, run):                                                  # Measure batches of a single operation
    samples = []                                                                # the shell script needs them all, not only the median
    for _ in range(rounds):                                                     # Repeat with the same batch size
        begin = perf_counter_ns()                                               # one reading for the whole batch
        for _ in range(loops):                                                  # Amortize clock overhead across calls
            run()                                                               # the result is dropped inside the timed part
        samples.append((perf_counter_ns() - begin) / loops)                     # Convert batch time to per-call nanoseconds
    return samples                                                              # report() takes the median


def report(arm, op, samples):                                                   # Emit a result for the shell driver
    print("RESULT", arm, op, round(statistics.median(samples)),                 # Put the rounded median before the samples
          *(round(s) for s in samples), flush=True)                             # the driver reads through a pipe, which would hold lines back


def setup(run):                                                                 # Install common inputs through either interface
    run("f:{x+y};v6:1000000?100f;v8:100000000?100f;n:1000000;"                  # Define addition and two float vectors
        "trades:([]id:n?1000000000j;ticker:n?`AMD`IBM`MSFT`NVDA;px:n?1.);42")   # Build the mixed trade table


def calls(arm, l):                                                              # Exercise the two bridge variants identically
    f = l.f                                                                     # Resolve addition once before timing
    assert f(40, 2) == 42                                                       # Check the bound call
    report(arm, "call", timed(rounds_of[0], 100_000, lambda: f(40, 2)))         # Time repeated Python-to-L calls
    l["cb"] = lambda x: x + 1                                                   # Expose a scalar Python increment
    assert l("{do[x;cb 41];cb 41}", 10) == 42                                   # Check a callback loop and its final result
    report(arm, "callback", [s / 100_000 for s in timed(                        # Normalize batch time to one callback
        rounds_of[0], 1, lambda: l("{do[x;cb 41];0}", 100_000))])               # Run the callback loop inside L
    for n in (1, 4, 64, 4096):                                                  # lPy keeps the names it has converted: that table is sized to the list
        l(f"s{n}:{n}?`AMD`IBM`MSFT`NVDA;42")                                    # Generate a symbol vector for this size
        v = l[f"s{n}"]                                                          # Fetch the source names once
        report(arm, f"syms{n}", timed(rounds_of[0], 10_000 // n + 10,           # Reduce batch size as lists grow
                                      lambda: l("{x}", list(v))))               # Convert to strings and pass back through identity


rounds_of = [5]                                                                 # Share the round count with the call benchmarks


def lpy0_arm(rounds):                                                           # Exercise calls without NumPy
    import sys                                                                  # to ask at the end whether NumPy was loaded after all
    import lpy                                                                  # Load the bridge in this process
    rounds_of[0] = rounds                                                       # Apply the requested sample count
    l = lpy.start(workers=1)                                                    # Start with one worker
    l("f:{x+y};42")                                                             # Install just the scalar function
    calls("lpy0", l)                                                            # Time calls and symbol conversions
    assert "numpy" not in sys.modules                                           # Detect an accidental NumPy import
    lpy.stop()                                                                  # the arm's process ends next: another arm starts its own L


def lpy_arm(rounds):                                                            # Exercise array and table cases with NumPy
    import numpy as np                                                          # Provide array allocation and sharing checks
    import pandas as pd                                                         # Build DataFrames for conversion timings
    import lpy                                                                  # Load the bridge with array support
    rounds_of[0] = rounds                                                       # Configure shared call benchmarks
    l = lpy.start(workers=1)                                                    # Start the same worker configuration
    setup(l)                                                                    # Build both vector sizes and the trade table
    calls("lpy", l)                                                             # Include the common call cases
    a, b = np.asarray(l.v6), np.asarray(l.v6)                                   # Read the smaller vector twice
    assert np.shares_memory(a, b) and len(a) == 1_000_000                       # Require two views over a million shared values
    report("lpy", "view6", timed(rounds, 1000, lambda: np.asarray(l.v6)))       # Time repeated small-vector lookups
    a = np.asarray(l.v8)                                                        # Read the larger vector
    assert len(a) == 100_000_000 and np.shares_memory(a, np.asarray(l.v8))      # Check sharing at a hundred million rows
    del a, b                                                                    # Drop validation views before timing
    report("lpy", "view8", timed(rounds, 1000, lambda: np.asarray(l.v8)))       # Measure large-vector view creation
    t = l.trades                                                                # Hold one table across conversions

    def to_pandas():                                                            # Build a DataFrame from the held columns
        return pd.DataFrame({"id": np.asarray(t["id"]),                         # Expose the identifier array
                             "ticker": list(t["ticker"]),                       # Expand ticker names into strings
                             "px": np.asarray(t["px"])}, copy=False)            # Allow pandas to share the numeric data

    df = to_pandas()                                                            # Build one reference frame
    assert len(df) == ROWS and df["ticker"][0] == l("first trades`ticker")      # Compare size and first symbol with L
    report("lpy", "topandas", timed(rounds, 1, to_pandas))                      # Measure frame construction

    def from_pandas():                                                          # Recreate the L table from the frame
        l["t2"] = lpy.Table(id=df["id"].to_numpy(),                             # Use the numeric identifier array
                            ticker=lpy.Symbols(df["ticker"].tolist()),          # Restore the symbol type explicitly
                            px=df["px"].to_numpy())                             # Include the price array

    from_pandas()                                                               # Publish a trial conversion
    assert l("trades~t2") is True                                               # Compare every column in L
    report("lpy", "frompd", timed(rounds, 1, from_pandas))                      # Measure conversion and assignment
    # the slot policy, priced by size: a fresh result adopted from a slot
    # (pool) against the same result after nine small temporaries took
    # the eight slots (NumPy's heap, then a copy into L)
    l["fresh"] = lambda n: np.arange(n, dtype=np.float64)                       # Register a result that can use a free slot

    def held(n):                                                                # Create a competing allocation path
        hold = [np.zeros(4) for _ in range(9)]                                  # Keep enough temporaries to occupy all slots
        r = np.arange(n, dtype=np.float64)                                      # Allocate the result while slots are busy
        del hold                                                                # Release temporaries before returning
        return r                                                                # Deliver the heap-backed result

    l["held"] = held                                                            # Expose the busy-slot case to L
    for n in (8, 1024, 131072, 16777216):                                       # Span tiny to large arrays
        loops = max(3, 2_000_000 // n)                                          # Limit the total lanes per batch
        assert l("{count fresh x}", n) == n == l("{count held x}", n)           # Validate both result lengths
        report("lpy", f"slot{n}", timed(rounds, loops,                          # Measure the free-slot case
                                        lambda: l("{count fresh x}", n)))       # Consume only the result length in L
        report("lpy", f"heap{n}", timed(rounds, loops,                          # Measure the occupied-slot case
                                        lambda: l("{count held x}", n)))        # Consume the same scalar result
    # A factory's fresh 1e8-row array becomes the L column in place. The bytes
    # of a bool array are read once, to refuse any but 0 and 1; floats are not.
    for dt, name in ((np.bool_, "adoptbool"), (np.float64, "adoptf64")):        # Compare boolean and double factories
        report("lpy", name, timed(rounds, 1, lambda dt=dt: lpy.array(           # Include creation and ownership transfer
            np.ones, 100_000_000, dtype=dt)))                                   # Fill a hundred million values of the chosen type
    # a NumPy free outside any call, with 0, 8 and 10,000 arrays a host kept
    # from earlier calls (the kept table: one probe per free)
    stash = []                                                                  # Keep selected arrays alive across calls
    l["stash"] = lambda: stash.append(np.empty(512)) or 0                       # 512 doubles, a page: large enough for a slot

    def frees():                                                                # Measure short-lived allocations outside callbacks
        for _ in range(1000):                                                   # Amortize timing over a thousand releases
            np.empty(16)                                                        # Drop the temporary immediately

    for n in (0, 8, 10_000):                                                    # Vary the number of retained arrays
        while len(stash) < n:                                                   # Grow the retained set to the target
            l("stash[]")                                                        # Allocate through the registered callback
        report("lpy", f"free{n}", [s / 1000 for s in timed(rounds, 1, frees)])  # Report nanoseconds per temporary
    del stash[:]                                                                # Release all retained allocations
    l["mk"] = lambda n: np.arange(n, dtype=np.float64) * 2                      # Produce a fresh scaled double array
    assert l("{r::mk x;last r}", ROWS) == 2.0 * (ROWS - 1)                      # Check the last value after assignment
    report("lpy", "keep", timed(rounds, 10,                                     # Measure repeated retention in L
                                lambda: l("{r::mk x;0}", ROWS)))                # Assign the array and return a scalar
    lpy.stop()                                                                  # with it goes v8, 800 MB


def sdk_arm(rounds):                                                            # Run the native SDK comparison
    import numpy as np                                                          # Provide matching array operations
    import l as sdk                                                             # Use the SDK directly
    ctx = sdk.start(sdk.EMBED, 1)                                               # Start one embedded worker
    conn = ctx.open(sdk.HOST)                                                   # Open a connection within this process
    setup(conn.query)                                                           # Install identical benchmark inputs
    assert conn.query("f", 40, 2) == 42                                         # Validate the named function
    report("sdk", "call", timed(rounds, 100_000,                                # Measure SDK call latency
                                lambda: conn.query("f", 40, 2)))                # Include argument and result conversion
    print("RESULT sdk callback n/a", flush=True)                                # Mark the missing callback case explicitly
    a, b = sdk.to_numpy(conn.eval("v6")), sdk.to_numpy(conn.eval("v6"))         # Read two arrays from separate evaluations
    assert len(a) == 1_000_000                                                  # Check the smaller vector length
    print("NOTE sdk view6 shares:", np.shares_memory(a, b), flush=True)         # Report whether those results share storage
    del a, b                                                                    # Release both validation arrays
    report("sdk", "view6", timed(rounds, 1000,                                  # Time repeated small-vector conversions
                                 lambda: sdk.to_numpy(conn.eval("v6"))))        # Include lookup and conversion to NumPy
    assert len(sdk.to_numpy(conn.eval("v8"))) == 100_000_000                    # Verify the larger input length
    report("sdk", "view8", timed(rounds, 5,                                     # Limit the number of large conversions
                                 lambda: sdk.to_numpy(conn.eval("v8"))))        # Measure the same operation at larger size
    df = sdk.to_pandas(conn.eval("trades"))                                     # Convert the trade table into a DataFrame
    assert len(df) == ROWS                                                      # Validate its row count
    report("sdk", "topandas", timed(                                            # Measure SDK export to pandas
        rounds, 1, lambda: sdk.to_pandas(conn.eval("trades"))))                 # Include the table lookup in each sample
    keep = conn.eval("{t2::x;0}")                                               # Bind a function that retains a table

    def from_pandas():                                                          # Import the DataFrame into this context
        conn.call(keep, sdk.from_pandas(ctx, df))                               # Convert then publish the table

    from_pandas()                                                               # Prepare a reference import
    assert conn.query("count t2") == ROWS                                       # Check the assigned row count
    report("sdk", "frompd", timed(rounds, 1, from_pandas))                      # Measure conversion back to L
    keep = conn.eval("{r::x;0}")                                                # Switch the destination to the vector binding

    def kept():                                                                 # Build and retain a fresh numeric result
        conn.call(keep, sdk.from_numpy(ctx, np.arange(ROWS,                     # Generate the same number of elements
                                                      dtype=np.float64) * 2))   # Double each value before conversion

    kept()                                                                      # Run once for validation
    assert conn.query("last r") == 2.0 * (ROWS - 1)                             # Verify the final element stored in L
    report("sdk", "keep", timed(rounds, 10, kept))                              # Measure repeated vector retention
    conn.close()                                                                # before the context, which would close it as well
    ctx.stop()                                                                  # whoever started a context has to stop it


if __name__ == "__main__":                                                      # Dispatch only when invoked directly
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])           # Use the first description line for help
    ap.add_argument("arm", choices=("lpy", "lpy0", "sdk"))                      # L starts only once in a process, so there is no "all"
    ap.add_argument("--rounds", type=int, default=5)                            # bench_set.sh asks for 3 and starts the process more often
    args = ap.parse_args()                                                      # an unknown arm ends here with status 2
    {"lpy": lpy_arm, "lpy0": lpy0_arm, "sdk": sdk_arm}[args.arm](args.rounds)   # Run only the requested implementation
