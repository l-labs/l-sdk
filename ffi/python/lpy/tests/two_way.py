"""Test each way to start lPy, every one in a process of its own.

    python two_way.py                   the lPy that this Python has installed;
                                        --wheel alone does the same
    python two_way.py --wheel FOLDER    the only l_native wheel in FOLDER
    python two_way.py MODE              one way: lazy, explicit or attached
    python two_way.py PLUGIN LIB FOLDER a build: lpy.so's folder, L's libraries
                                        and the folder of the SDK's wheel

Each way that worked prints one line. Exit status: 0 if all did.
"""
import os                                                                       # Prepare isolated process environments
from pathlib import Path                                                        # Resolve plugin and wheel paths
import subprocess                                                               # L starts once in a process, so each way to start needs its own
import sys                                                                      # Access interpreter options and arguments
import tempfile                                                                 # Isolate the extracted wheel
import threading                                                                # Exercise release and calls off the owner thread
import weakref                                                                  # Observe object lifetime without retaining objects
from zipfile import ZipFile                                                     # Read wheel contents directly

MODES = ("lazy", "explicit", "attached")                                        # By first use, with options, on a context


def exercise(mode):                                                             # Run the suite under one startup mode
    import lpy                                                                  # Load the bridge in the child process

    if mode == "attached":                                                      # Test attachment to a caller-owned runtime
        import l as sdk                                                         # Use the SDK to create the context
        session = sdk.start(sdk.EMBED, 1)                                       # Start one embedded worker
        with session.open(sdk.HOST) as conn:                                    # Access the session before attaching lPy
            conn.query("initial:40;42")                                         # Seed a binding through the SDK
        l = lpy.attach(session)                                                 # Attach to the live context
        assert lpy.attach(session) is l                                         # Keep repeated attachment idempotent
        assert l.initial == 40                                                  # Read the existing SDK binding
    elif mode == "lazy":                                                        # Test startup on first access
        from lpy import l                                                       # Resolve the namespace lazily
    else:                                                                       # Exercise explicit ownership
        l = lpy.start(workers=1)                                                # Start the bridge with one worker

    assert lpy.l is l                                                           # Check the shared namespace identity
    a = lpy.array([40, 2])                                                      # Create a numeric array from a list
    assert memoryview(a).readonly and l.sum(a) == 42                            # Verify immutable storage and an L reduction
    assert list(lpy.array(lambda: [40, 2])) == [40, 2]                          # Check the callable factory form
    assert l("40+2") == l.eval("41+1") == 42                                    # Compare direct and explicit evaluation
    assert l("f:{x+y};42") == 42                                                # Install an addition function
    bound = l.f                                                                 # Capture its current definition
    assert bound(37, 5) == l.call("f", 19, 23) == 42                            # Compare captured and named calls
    assert l("{x+y}", 4, 38) == 42                                              # Supply arguments to anonymous source
    l("f:{x*y};42")                                                             # Rebind the function to multiplication
    assert bound(40, 2) == l.f(6, 7) == 42                                      # Check the captured definition survives rebinding
    assert l("zero:{[]42};42") == l.call("zero") == 42                          # Exercise a function with no parameters

    def price(x, /, *args, fee=0):                                              # Accept extra positional values and a named fee
        return l.f(x, 6) + sum(args) + fee                                      # Call L before applying Python adjustments

    l["price"] = price                                                          # Publish the callback
    assert l("price 7") == l.call("price", 6, 1, 5) == 42                       # Compare expression and named invocation
    assert l["price"] is price                                                  # Preserve callback identity on lookup
    l('.p.set[`cost;price];42')                                                 # Create an alias in the embedded Python namespace
    assert l('.p.eval "cost(6,1,fee=5)"') == 42                                 # Pass a fee through the alias
    l["price"] = 42                                                             # Replace the callback with a scalar
    assert l["price"] == 42                                                     # Read the replacement through the namespace
    if mode == "attached":                                                      # Check visibility from the original owner
        with session.open(sdk.HOST) as conn:                                    # Reopen the SDK connection
            assert conn.query("price") == 42                                    # Observe the same scalar through the SDK

    def raises(error, op):                                                      # Require a particular exception from an operation
        try:                                                                    # Let unrelated exceptions propagate
            op()                                                                # what it returns does not matter
        except error:                                                           # Recognize the expected exception
            return                                                              # any other exception goes on to the caller
        raise AssertionError(f"expected {error.__name__}")                      # Report unexpected success

    raises(TypeError, lambda: lpy.array())                                      # Require an array input
    raises(TypeError, lambda: lpy.array(1))                                     # Reject a scalar column
    raises(TypeError, lambda: lpy.array(lambda: "text"))                        # Reject a text result from a factory
    raises(TypeError, lambda: lpy.array([1], bad=True))                         # Disallow factory keywords for existing values
    raises(ZeroDivisionError, lambda: lpy.array(lambda: 1 / 0))                 # Propagate an exception raised by the factory

    l["savedFn"] = bound                                                        # Publish the captured L function again
    assert l("100h~type savedFn") and l("savedFn[40;2]") == 42                  # Check its function tag and original behavior
    assert l("{x[y;z]}", bound, 40, 2) == 42                                    # Pass a bound function as an L argument
    raises(TypeError, lambda: bound(x=40, y=2))                                 # Require positional arguments for bound calls
    raises(AttributeError, lambda: l.missing)                                   # Report a missing attribute
    raises(KeyError, lambda: l["missing"])                                      # Report a missing mapping key
    raises(ValueError, lambda: l["price:0"])                                    # Reject source text in a name lookup
    for word in ("select", "save", "til", "do", "keys", "sum", "while"):        # Cover reserved forms and built-in verbs
        raises(ValueError, lambda: l.__setitem__(word, 42))                     # Protect reserved names against assignment
    assert l.sum([1, 41]) == 42                                                 # Keep the built-in reduction callable
    l[".desk.save"] = 42                                                        # Use a qualified binding with a reserved suffix
    assert l[".desk.save"] == 42                                                # Read the qualified name intact
    raises(ValueError, lambda: l("1" + chr(0)))                                 # Reject embedded zeros in source
    raises(TypeError, lambda: l.call("f", *range(9)))                           # Enforce the argument limit
    raises(RuntimeError, lambda: l("doesNotExist"))                             # Translate an undefined L name
    assert l.price == 42                                                        # Keep the namespace usable after errors

    flags = []                                                                  # Record worker completion
    def worker():                                                               # Probe thread ownership
        raises(RuntimeError, lambda: bound(40, 2))                              # Block bound calls off the owner thread
        raises(RuntimeError, lambda: l("40+2"))                                 # Block evaluation on the worker too
        flags.append(True)                                                      # Mark completion only after both checks

    t = threading.Thread(target=worker)                                         # any thread but this one is a stranger to L
    t.start()                                                                   # L is idle meanwhile, so only the thread can be the reason
    t.join()                                                                    # an assertion that fails there does not end this thread
    assert flags == [True]                                                      # Detect any early worker exit

    quotes = lpy.Table(sym=lpy.Symbols(["IBM", "AMD"]), px=[40, 2])             # Create a typed two-row quote table
    l["quotes"] = quotes                                                        # Publish it for round-trip checks
    q = l["quotes"]                                                             # Retrieve the L-backed wrapper
    assert type(q) is lpy.Table and type(q["sym"]) is lpy.Symbols               # Preserve table and symbol wrappers
    assert lpy.Table(q) is q                                                    # Reuse an unchanged table
    assert list(lpy.Table(q, px=[1, 2])["px"]) == [1, 2]                        # Override just the supplied column
    l("addOne:{x+1};42")                                                        # Define the first transform
    increment = l.addOne                                                        # Retain its current definition
    l("addOne:{x+2};42")                                                        # Replace it with a two-unit transform
    assert list(q.replace(px=increment)["px"]) == [41, 3]                       # Use the captured increment
    assert list(q.replace(px=l.addOne)["px"]) == [42, 4]                        # Resolve the new transform dynamically
    assert list(q["px"]) == [40, 2]                                             # Leave the input column intact
    raises(ValueError, lambda: q.replace(px=l.first))                           # Reject a transform that returns only a scalar
    assert q["sym"] == quotes["sym"]                                            # Compare symbols after the round trip
    px = q["px"]                                                                # Hold a column across later updates
    assert memoryview(px).readonly                                              # Require read-only exported prices
    assert len(q) == 2 and q.keys() == ["sym", "px"]                            # Check row count and column order
    assert list(dict(q)["px"]) == [40, 2]                                       # Exercise mapping conversion
    assert q["px", 0] == 40 and q["px", -1] == 2                                # Read numeric cells from either end
    assert q["sym", 1] == "AMD" and q["sym", -2] == "IBM"                       # Read symbols with signed indices
    assert type(q["px", 0]) is int                                              # Return a Python integer for a cell
    raises(IndexError, lambda: q["px", 2])                                      # Reject the upper boundary
    raises(IndexError, lambda: q["px", -3])                                     # Reject an index before the first row
    raises(IndexError, lambda: q["px", 2 ** 100])                               # Handle indices wider than a machine word
    raises(TypeError, lambda: q["px", 1.2])                                     # Require an integer index
    raises(KeyError, lambda: q["bad", 0])                                       # Reject a missing column in cell lookup
    packed = l("([]ticks:til 1000000;ticker:1000000#`IBM`AMD)")                 # Build large regular numeric and symbol columns
    assert packed["ticks", -1] == 999999                                        # Read the final numeric cell
    assert packed["ticker", 53] == "AMD"                                        # Check an odd ticker position
    raises(KeyError, lambda: q["bad"])                                          # Reject an unknown column key
    l["copyq"] = q                                                              # Save the original table for comparison
    assert l("quotes~copyq") and l.sum(q["px"]) == 42                           # Check table identity by value and sum its prices
    assert l("sum exec px from quotes") == 42                                   # Run the equivalent aggregate as a query
    l["preserve"] = lambda t: t                                                 # Register an identity callback
    assert l("quotes~preserve quotes")                                          # Preserve the entire table across a callback
    l["aum"] = lambda t: l.sum(t["px"])                                         # Reduce prices inside a callback
    assert l("aum quotes") == 42                                                # Verify the nested L reduction
    l("update px:px+1 from `quotes")                                            # Update the live prices in L
    assert list(l.quotes["px"]) == [41, 3]                                      # Read the revised prices
    assert list(px) == [40, 2]                                                  # Keep the previously borrowed column stable
    l["quotes"] = q                                                             # Restore the original table
    raises(ValueError, lambda: l.__setitem__("quotes",                          # Attempt an invalid replacement
           lpy.Table(sym=["a"], px=[1, 2])))                                    # Use columns of unequal lengths
    raises(TypeError, lambda: l.__setitem__("q", lpy.Symbols([None])))          # Reject a missing symbol value
    assert l("quotes~copyq")                                                    # Ensure failed conversions leave the table intact

    nested = l("`book`other!(quotes;(`IBM`AMD;42))")                            # Nest a table and symbols inside a dictionary
    assert type(nested["book"]) is lpy.Table                                    # Recognize a nested table
    assert type(nested["other"][0]) is lpy.Symbols                              # Recognize symbols inside a heterogeneous list
    l["envelope"] = nested                                                      # Return the entire structure to L
    assert l("quotes~envelope`book")                                            # Check the nested table survived
    assert l("`IBM`AMD~first envelope`other")                                   # Check the nested symbol sequence
    l["unpack"] = lambda data: data["book"]                                     # Select the table in a Python callback
    assert l("quotes~unpack envelope")                                          # Compare the extracted table in L

    # Updates are immutable and keep both order and unmodified columns.
    assert q.replace() is q                                                     # Reuse the wrapper when no columns change
    edit = q.replace(px=[39, 3])                                                # Create a new price column
    assert list(edit["px"]) == [39, 3] and list(q["px"]) == [40, 2]             # Check both the update and original values
    assert edit.keys() == q.keys() and edit["sym"] == q["sym"]                  # Preserve schema order and untouched symbols
    shifted = q.replace(px=lambda col: [int(v) + 1 for v in col])               # Compute replacement prices from existing values
    l["edited"] = shifted                                                       # Publish the transformed table
    assert l("sum exec px from edited") == 44                                   # Check the aggregate after both increments
    raises(KeyError, lambda: q.replace(price=[40, 2]))                          # Reject an unknown replacement name
    raises(ValueError, lambda: q.replace(px=[42]))                              # Require the original row count
    raises(ValueError, lambda: q.replace(px=42))                                # Disallow a scalar replacement
    raises(TypeError, lambda: q.replace([40, 2]))                               # Require named column updates
    raises(ZeroDivisionError, lambda: q.replace(px=lambda _: 1 / 0))            # Propagate transform errors
    assert l("quotes~copyq")                                                    # Verify failures preserved the original

    # A Python list is an explicit conversion. Native symbols can be
    # queried, sliced and passed back to the same engine without boxing.
    names = ["AAPL", "IBM", "", "AAPL", "Å", "東京", "longer-than-eight"]         # Cover duplicate, empty, Unicode and long names
    raises(TypeError, lambda: lpy.Symbols(["ok", "x" + chr(0)]))                # Reject embedded zeros in symbol text
    raises(TypeError, lambda: lpy.Symbols(("ok", None)))                        # Reject non-string entries
    for values in ([], names, names * 2048):                                    # Exercise empty, short and large inputs
        sym = lpy.Symbols(values)                                               # Build an immutable symbol column
        assert list(sym) == sym.tolist() == values                              # Compare iteration and explicit materialization
        assert lpy.Symbols(iter(values)) == sym                                 # Accept a one-pass iterator
        assert lpy.Symbols(tuple(values)) == sym                                # Accept an immutable sequence
        assert lpy.Symbols(sym) is sym and sym == lpy.Symbols(values)           # Reuse an existing wrapper and compare by value
        assert sym == values and values == sym                                  # Check equality in both operand orders
        assert sym[::-2] == values[::-2] and sym[:] == values                   # Compare reverse strides and complete slices
        if values:                                                              # Skip endpoint reads on empty vectors
            assert sym[0] == values[0] and sym[-1] == values[-1]                # Read first and last symbols
        raises(IndexError, lambda: sym[len(values)])                            # Reject one past the end
        raises(IndexError, lambda: sym[-1-len(values)])                         # Reject one before the start
        for key in names + ["not present", chr(0), None]:                       # Include absent and invalid search values
            assert (key in sym) == (key in values)                              # Match Python membership behavior
            assert sym.count(key) == values.count(key)                          # Match Python frequency counts

    tickers = ["AAPL", "MSFT", "IBM", "AMD", "ORCL"]                            # Define the comparison keys
    l("codes:262144#`AAPL`MSFT`IBM`AMD`ORCL;42")                                # Build a large repeating symbol vector
    codes = l.codes                                                             # Keep a wrapper across an L update
    expected = codes.tolist()                                                   # Materialize a reference list
    assert codes[1000:1024] == expected[1000:1024]                              # Compare a middle slice
    assert codes.count("AAPL") == expected.count("AAPL")                        # Check frequency across repeated blocks
    l["backup"] = codes                                                         # Retain a second L binding
    l("codes[where codes=`IBM]:`MSFT;42")                                       # Change one ticker in the live vector
    assert l("backup~262144#`AAPL`MSFT`IBM`AMD`ORCL")                           # Preserve the saved value
    assert l.codes.count("IBM") == 0 and "IBM" in codes                         # Distinguish current and retained symbol views
    for key in tickers + ["", "absent", "Ä"]:                                   # Probe present, empty and absent names
        assert l.codes.count(key) == l.codes.tolist().count(key)                # Compare native counts with list scans
    l("fixed:262144#`single;42")                                                # Create a constant symbol column
    assert l.fixed.count("single") == 262144 and l.fixed.count("bad") == 0      # Check hits and misses on one repeated name
    assert l("262144#`").count("") == 262144                                    # Count the empty symbol in every row

    # Importing NumPy after L startup also checks the CPU's float mode.
    if not sys.float_info.min * 0.5:                                            # Probe subnormal arithmetic after startup
        raise AssertionError("L changed Python's subnormal handling")           # Report unexpected flushing to zero
    if isinstance(q["px"], memoryview):                                         # Handle the buffer-only path
        assert list(q["px"]) == [40, 2]                                         # Read prices without NumPy
    else:                                                                       # Exercise NumPy-backed storage
        import numpy as np                                                      # Import after the floating-point probe
        assert np.shares_memory(q["px"], l.copyq["px"])                         # Require the two wrappers to share prices

        l("book:([]id:262144?10000000000000j;px:262144?1.;flag:262144#1b);42")  # Generate a larger mixed table
        book = l.book                                                           # Hold its array-backed wrapper
        assert np.shares_memory(book["px"][:], l("{x}", book["px"][:]))         # Keep a full slice shared across an identity call
        for dtype in (np.bool_, np.uint8, np.int16, np.int32, np.int64,         # Cover boolean and integer lane types
                      np.float32, np.float64):                                  # Include both floating-point widths
            owned = lpy.array(np.ones, len(book), dtype=dtype)                  # Allocate through the factory at this width
            assert owned.dtype == dtype and owned.all()                         # Preserve dtype and all filled values
            assert not owned.flags.writeable                                    # Require immutable factory output
            assert np.shares_memory(owned, l("{x}", owned))                     # Preserve storage across an L call
            raises(ValueError, lambda: owned.setflags(write=True))              # Prevent re-enabling writes
        kept = []                                                               # Retain mutable factory storage for an alias test

        def retain(n):                                                          # Define a factory that keeps its allocation
            kept.append(np.arange(n))                                           # Retain the writable base array
            return kept[0][:]                                                   # Return a complete view of that base

        frozen = lpy.array(retain, len(book))                                   # Capture the factory result
        kept[0][:] = -1                                                         # Mutate the retained base
        assert np.array_equal(frozen, np.arange(len(book)))                     # Preserve the original snapshot
        assert not np.shares_memory(frozen, kept[0])                            # Require separate storage from the writable base
        kept.clear()                                                            # Drop the retained reference
        frozen = lpy.array(lambda: lpy.array(np.arange, len(book)))             # Nest one factory inside another
        assert np.array_equal(frozen, np.arange(len(book)))                     # Check the nested allocation
        l["maskPx"] = lambda t: t["px"] > 0.5                                   # Return a boolean comparison from Python
        assert np.array_equal(l("maskPx book"), book["px"] > 0.5)               # Compare the full mask with NumPy
        mv = memoryview(book["px"])                                             # Wrap prices in a buffer
        same = l("{x}", mv)                                                     # Pass the buffer through L
        assert np.shares_memory(same, book["px"])                               # Reuse the original price storage
        assert np.shares_memory(book["px"], l("{x}", mv[:]))                    # Share a complete buffer slice too
        for part in (mv[1:], mv[::-1], mv[::2]):                                # Exercise offset, reversed and strided buffers
            actual = l("{x}", part)                                             # Round-trip each partial view
            assert np.array_equal(part, actual)                                 # Preserve the logical values
            assert not np.shares_memory(book["px"], actual)                     # Copy each partial view
        other = np.arange(len(book))                                            # Create a separate mutable array
        snap = l("{x}", memoryview(other).toreadonly())                         # Pass a read-only view over its writable storage
        other[:] = 0                                                            # Overwrite the original allocation
        assert np.array_equal(snap, np.arange(len(book)))                       # Keep the returned range independent
        saved = []                                                              # Hold callback outputs for later mutation

        def hold(price):                                                        # Produce a view with an escaped base
            src = price + 1                                                     # Create the shifted allocation
            saved.append(src)                                                   # Keep a writable Python reference
            return src[:]                                                       # Return a view of the saved data

        rev = book.replace(px=hold)                                             # Use the retaining transform in a table update
        saved[0][:] = 0                                                         # would show in the table if it still used this memory
        assert np.array_equal(rev["px"], book["px"] + 1)                        # Check that updated prices were isolated
        assert np.shares_memory(rev["id"], book["id"])                          # Share the unmodified identifiers
        l["reprice"] = lambda t: t.replace(px=lambda col: col + 2)              # Register a two-unit table update
        moved = l("reprice book")                                               # Run the transform through L
        assert np.shares_memory(book["id"], moved["id"])                        # Keep unchanged storage across the callback
        assert np.array_equal(moved["px"], book["px"] + 2)                      # Check the transformed prices
        l["fromBook"] = lambda t: (t["px"] + 1).reshape(-1)                     # Return just a reshaped temporary column
        assert np.array_equal(l("fromBook book"), book["px"] + 1)               # Check the full column after return
        l["heldPrice"] = lambda t: hold(t["px"])                                # Register the escaping single-column case
        single = l("heldPrice book")                                            # Keep its result in the caller
        saved[-1][:] = 0                                                        # Overwrite the most recent retained base
        assert np.array_equal(single, book["px"] + 1)                           # Protect the returned column from later mutation

        def levels(t):                                                          # Build a dictionary of related prices
            price = t["px"] + 1                                                 # Compute the bid once
            return dict(bid=price, ask=price + 2, copy=price[:])                # Include a distinct ask and an alias of the bid

        l["levels"] = levels                                                    # Expose the multi-output callback
        result = l("levels book")                                               # Collect its three arrays
        assert np.array_equal(result["bid"], book["px"] + 1)                    # Check the bid increment
        assert np.array_equal(result["ask"], book["px"] + 3)                    # Check the full ask adjustment
        assert np.array_equal(result["bid"], result["copy"])                    # Compare the alias with the original bid

        def extra(t):                                                           # Exercise a nested column replacement
            price = t["px"] + 2                                                 # Allocate an outer intermediate
            return t.replace(px=lambda col: col + price)                        # Use the captured intermediate in the transform

        l["extra"] = extra                                                      # Publish the nested transform
        nested = l("extra book")                                                # Run both allocation steps through L
        assert np.array_equal(nested["px"], book["px"] + (book["px"] + 2))      # Verify the combined price calculation

        def broken(t):                                                          # Test cleanup after a callback failure
            hold(t["px"])                                                       # Allocate and retain data first
            raise ValueError("after allocating a column")                       # Fail after allocation

        l["broken"] = broken                                                    # Expose the failing operation
        raises(RuntimeError, lambda: l("broken book"))                          # Translate its exception across L
        saved.clear()                                                           # Release all retained bases
        assert np.array_equal(l("fromBook book"), book["px"] + 1)               # Verify that subsequent allocation works

        direct = np.arange(len(book))                                           # Prepare a mutable replacement array
        alt = book.replace(px=direct, id=lambda col: col - 2)                   # Mix a direct replacement with a transform
        direct[:] = 0                                                           # Mutate the supplied array
        assert np.array_equal(alt["px"], np.arange(len(book)))                  # Require a stable price snapshot
        assert np.array_equal(alt["id"], book["id"] - 2)                        # Check the simultaneous ID change

    # A destructor must see the new value. It may call back into L.
    changes = []                                                                # Collect observations made during destruction

    class Payload:                                                              # Create an object usable as a callback
        def __call__(self, x):                                                  # Accept one callback argument
            return x                                                            # Return it unchanged

    class Finalizer(Payload):                                                   # Observe replacement while releasing an old value
        def __del__(self):                                                      # Run the probe on final release
            changes.append(l["prop"])                                           # Read the binding during reentry

    l["prop"] = Finalizer()                                                     # Give the namespace the finalizer
    l["prop"] = 42                                                              # Trigger its destruction by rebinding
    assert changes == [42]                                                      # Require the new value to be visible

    def drop_on_worker():                                                       # Test final release away from the owner
        item = Payload()                                                        # Create a callback payload
        ref = weakref.ref(item)                                                 # Watch its lifetime without owning it
        held = [lpy.Table(data=[item, 1])]                                      # Keep it in a mixed table column
        thread = threading.Thread(target=held.clear)                            # Arrange to release the table on another thread
        thread.start()                                                          # clear drops the last reference over there
        thread.join()                                                           # by now the release waits for L's thread
        return ref                                                              # Leave only the lifetime probe

    ref = drop_on_worker()                                                      # Queue the release on the owner
    assert l("40+2") == 42                                                      # Let the next call drain pending work
    assert ref() is None                                                        # Verify destruction after draining

    close = session.stop if mode == "attached" else lpy.stop                    # Choose the shutdown function for the actual owner

    class Mapping:                                                              # Provide a mapping that reenters during construction
        def keys(self):                                                         # Intercept column enumeration
            close()                                                             # Attempt shutdown while converting a table
            return ["a"]                                                        # Supply one column name if execution continues

        def __getitem__(self, key):                                             # Implement mapping lookup
            return [42]                                                         # Return a valid one-row column

    raises(RuntimeError, lambda: lpy.array(lambda: close()))                    # Reject shutdown during factory execution
    class StopOnIndex:                                                          # Provide an index with a side effect
        def __index__(self):                                                    # Intercept integer coercion
            close()                                                             # Attempt shutdown during cell lookup
            return 0                                                            # Supply a valid index if execution continues

    raises(RuntimeError, lambda: q["px", StopOnIndex()])                        # Guard index conversion against shutdown
    raises(RuntimeError, lambda: lpy.Table(Mapping()))                          # Guard mapping conversion against shutdown
    raises(RuntimeError, lambda: q.replace(px=lambda col: close()))             # Guard column callbacks against shutdown
    l["attempt"] = lambda x: close()                                            # Register an attempted stop inside a callback
    raises(RuntimeError, lambda: l("attempt 1"))                                # Prevent shutdown during an L call
    assert l("40+2") == 42                                                      # Verify the runtime is still available
    target = Payload()                                                          # Create a callback for the shutdown check
    held = weakref.ref(target)                                                  # Observe its lifetime
    l["held"] = target                                                          # Give the namespace ownership
    del target                                                                  # Remove the local strong reference
    waiting = drop_on_worker()                                                  # Leave another release pending
    assert held() is not None                                                   # Keep the registered callback alive until shutdown
    after = [lpy.array([1, 2, 3]), lpy.Table(x=[40, 2])]                        # Retain exported objects beyond shutdown
    if mode == "attached":                                                      # Check caller ownership on attachment
        raises(RuntimeError, lpy.stop)                                          # Prevent lPy from stopping a borrowed session
        session.stop()                                                          # Stop through the original context
    else:                                                                       # Handle both lPy-owned modes
        lpy.stop()                                                              # Stop through the bridge
    assert held() is waiting() is None                                          # Release both registered and pending payloads
    assert list(after[0]) == [1, 2, 3]                                          # Keep exported array contents readable
    thread = threading.Thread(target=after.clear)                               # Release surviving objects from another thread
    thread.start()                                                              # L has stopped, so nothing can be queued for it
    thread.join()                                                               # a crash over there would end this process
    assert not after                                                            # Check that the worker cleared the list
    raises(RuntimeError, lambda: l("41+1"))                                     # Reject evaluation after shutdown
    raises(RuntimeError, lambda: bound(40, 2))                                  # Invalidate captured calls too
    assert list(px) == list(a) == [40, 2]                                       # Keep previously exported buffers readable
    raises(RuntimeError, lambda: lpy.array([1, 2]))                             # Prevent new allocations
    raises(RuntimeError, lambda: q["px"])                                       # Reject fresh table reads
    raises(RuntimeError, lambda: codes.count("IBM"))                            # Reject symbol frequency queries
    raises(RuntimeError, lambda: len(codes))                                    # Reject symbol length access
    print(f"lPy {mode} passed")                                                 # Identify the successful startup mode


def every_way(env, cwd):                                                        # The example, then each way to start
    script = Path(__file__).resolve().parents[1] / "examples/example.py"        # Locate the standalone example
    output = subprocess.check_output([sys.executable, str(script)],             # Capture its standard output
                                     env=env, cwd=cwd, timeout=40)              # Use the same isolated setup with a timeout
    assert output.strip() == b"66"                                              # Check the revised price total
    for mode in MODES:                                                          # Test every supported startup route
        subprocess.run([sys.executable, "-X", "faulthandler",                   # Enable crash diagnostics in each subprocess
                        str(Path(__file__).resolve()), mode],                   # Reenter this script with one mode
                       env=env, cwd=cwd, check=True, timeout=40)                # Fail on a child error or timeout


def run(plugin, provider, wheels, bundled=False):                               # Run the suite against an extracted wheel
    with tempfile.TemporaryDirectory() as tmp:                                  # Create a clean installation directory
        root = Path(tmp)                                                        # Use path operations for extraction
        wheel, = Path(wheels).glob("l_native-*.whl")                            # Require exactly one native wheel
        with ZipFile(wheel) as archive:                                         # Inspect wheel entries before launching Python
            if bundled:                                                         # Check metadata included by the bundled build
                assert archive.read("lpy/py.typed") == b""                      # Require the empty typing marker
                assert b"def array" in archive.read("lpy/__init__.pyi")         # Verify the array API ships with type hints
            archive.extractall(root)                                            # Install into the isolated directory
        var = ("DYLD_LIBRARY_PATH" if sys.platform == "darwin"                  # The loader variable on macOS
               else "LD_LIBRARY_PATH")                                          # And on Linux
        env = dict(os.environ, LHOME=tmp, OPENBLAS_NUM_THREADS="1",             # Isolate the L home and restrict BLAS threads
                   PYTHONPATH=os.pathsep.join([plugin, tmp]))                   # Expose the plugin and extracted package
        if bundled:                                                             # Force discovery of the bundled provider
            env.pop(var, None)                                                  # Remove inherited loader overrides
            env.pop("L_LIB_DIR", None)                                          # Clear the direct library path
            env.pop("L_SDK", None)                                              # Clear the SDK search root
            env["PYTHONPATH"] = tmp                                             # Use only the extracted wheel
        else:                                                                   # Configure an external provider
            env[var] = env["L_LIB_DIR"] = provider                              # Point the loader and SDK at the same build
        env.pop("L_PY_DIR", None)                                               # Avoid a stale plugin directory
        env.pop("QINIT", None)                                                  # Exclude user startup code
        every_way(env, tmp)                                                     # With this wheel and nothing else


def installed():                                                                # Test the lPy that this Python has
    drop = {"L_PY_DIR", "QINIT", "L_LIB_DIR", "L_SDK",                          # Settings that would name another L or a start-up file
            "LD_LIBRARY_PATH", "DYLD_LIBRARY_PATH"}                             # And the loader's own
    with tempfile.TemporaryDirectory() as tmp:                                  # L's home for the test, empty
        env = {k: v for k, v in os.environ.items() if k not in drop}            # All other settings stay
        env.update(LHOME=tmp, OPENBLAS_NUM_THREADS="1")                         # As in run
        every_way(env, tmp)                                                     # The wheel's package is on the path already


if __name__ == "__main__":                                                      # Select parent or child behavior
    if sys.argv[1:] in ([], ["--wheel"]):                                       # No folder: the wheel is installed
        installed()                                                             # All three ways
    elif len(sys.argv) == 2 and sys.argv[1] in MODES:                           # Recognize a single startup mode
        exercise(sys.argv[1])                                                   # Run one isolated suite
    elif len(sys.argv) == 3 and sys.argv[1] == "--wheel":                       # Recognize a self-contained wheel
        run("", "", sys.argv[2], bundled=True)                                  # Test without external plugin paths
    elif len(sys.argv) == 4:                                                    # Use separately supplied build paths
        run(*map(os.path.abspath, sys.argv[1:]))                                # Whole paths, as the tests run in another folder
    else:                                                                       # A mode or an option that isn't there
        sys.exit(__doc__)                                                       # must not pass as a test
