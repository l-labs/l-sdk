# The conversions of l/_convert.py and the buffers of the mirror: a value
# arrives exactly or there is an error that names it. Run it with an
# installed wheel, not from ffi/python:
#   python ffi/python/tests/test_convert.py
# Most tests need no server and no interpreter: a client context makes values.
# A test that needs a library which isn't installed is skipped and names it. For
# all of them: pip install numpy pandas polars pyarrow
import datetime as dt                                                           # Python's own dates, times and durations
import importlib.util                                                           # for the libraries that may be missing
import os                                                                       # descriptors and pipes for the watch
import pickle                                                                   # a frame on its way to another process
import subprocess                                                               # a process that has converted nothing yet
import sys                                                                      # this Python
import threading                                                                # the first use in several
import time                                                                     # which have to meet
import unittest                                                                 # no other test package is needed
from concurrent.futures import ThreadPoolExecutor                               # a call from a thread that is not the owner
import uuid                                                                     # a GUID whose last byte is zero

import l                                                                        # l-client or l-native, whichever is installed

def library(name):                                                              # one of the extras of the wheel, or None
    there = importlib.util.find_spec(name)                                      # a broken one is still an error below
    return importlib.import_module(name) if there else None                     # the tests that need it are skipped
np, pd = library("numpy"), library("pandas")                                    # NumPy: nearly every conversion here goes through it
pl, pa = library("polars"), library("pyarrow")                                  # the polars extra and the arrow extra
if pa: importlib.import_module("pyarrow.compute")                               # run_end_encode
def needs(*names):                                                              # for a test: the libraries that it uses
    gone = [n for n in names if not importlib.util.find_spec(n)]                # of these
    return unittest.skipIf(gone, f"needs {', '.join(gone)}")                    # not run, and why
ARROW = needs("numpy", "pyarrow")                                               # to_arrow and from_arrow
PANDAS = needs("numpy", "pyarrow", "pandas")                                    # and pandas on top of them
EVERY = needs("numpy", "pyarrow", "pandas", "polars")                           # and Polars

DAY = 86_400_000                                                                # milliseconds, to make spans longer than 24.8 days
FINE = 1_772_600_767_123_456_789                                                # 2026-03-04 05:06:07.123456789 in ns from 1970


def first():                                                                    # the first conversions of a process, in four threads
    register, kinds = pa.register_extension_type, []                            # pyarrow's own, and what each thread got
    def slow(kind): time.sleep(.02); register(kind)                             # lets the other threads in between two types
    pa.register_extension_type = slow                                           # l finds this one
    def work(wait):                                                             # each thread has a context of its own
        time.sleep(wait); ctx = l.start()                                       # one after the other, all within the first
        kinds.append(str(l.to_arrow(ctx.array(l.TIME, [1])).type))              # by name, as a type compares by its class
    tasks = [threading.Thread(target=work, args=(n * .03,)) for n in range(4)]  # seven types take 0.14 s
    for task in tasks: task.start()                                             # the first of them registers
    for task in tasks: task.join()                                              # an error in one leaves its place empty
    assert len(kinds) == 4 and all("l.time" in k for k in kinds), kinds         # none is int32


class ConvertTest(unittest.TestCase):                                           # Layer 2, both ways
    def setUp(self):                                                            # each test has values of its own
        self.ctx = l.start()                                                    # a client: L itself is not started
        self.addCleanup(self.ctx.stop)                                          # after a failure as well

    def back(self, val):                                                        # what an L value is, for one comparison
        return l.Type(self.ctx.info(val).type).name, l.to_py(val)               # its lane type and its Python form

    def same(self, val, typ, lanes, dtype):                                     # the type and every lane, to the last digit
        name, got = self.back(val)                                              # a wrong type would still compare equal in value
        self.assertEqual((name, got.dtype, got.tolist()),                       # NumPy's == would convert units first
                         (typ, dtype, np.array(lanes, dtype).tolist()))         # dtype spells the unit

    def refused(self, text, convert, *args):                                    # text: what the message must name
        with self.assertRaisesRegex((ValueError, TypeError), text):             # a value or a type that has no place
            convert(self.ctx, *args)                                            # no value may come back

    @EVERY                                                                      # all four
    def test_arrow_durations(self):                                             # 26 days in ms were an infinite time
        days = [26 * DAY, 2000, None]                                           # the first passes the 32 bits of time
        want = [26 * DAY * 10**6, 2 * 10**9, "NaT"]                             # the same in nanoseconds
        for unit, div in (("ms", 1), ("s", 1000)):                              # the two units that L has 32-bit types for
            lanes = [n and n // div for n in days]                              # None stays None
            arrow = pa.array(lanes, pa.duration(unit))                          # pandas and Polars reach L as this, too
            self.same(l.from_arrow(self.ctx, arrow), "TIMESPAN", want, "m8[ns]")# one L type for every unit
        frame = pd.Series(np.array([26 * DAY], "m8[ms]"))                       # the difference of two dates, say
        self.same(l.from_pandas(self.ctx, frame), "TIMESPAN", want[:1],         # NumPy lanes, but by way of Arrow
                  "m8[ns]")                                                     # 26 days, not 0W
        series = pl.Series([dt.timedelta(26)], dtype=pl.Duration("ms"))         # Polars' usual unit is us, this one is asked for
        self.same(l.from_polars(self.ctx, series), "TIMESPAN", want[:1],        # by its Arrow export
                  "m8[ns]")                                                     # as from pandas

    @needs("numpy")                                                             # NumPy's arrays alone
    def test_numpy_durations(self):                                             # NumPy's dtypes keep the types of the table
        for unit, typ in (("m", "MINUTE"), ("s", "SECOND"), ("ms", "TIME")):    # each has its own type in L
            val = l.from_numpy(self.ctx, np.array([5, "NaT"], f"m8[{unit}]"))   # a value and a null
            self.same(val, typ, [5, "NaT"], f"m8[{unit}]")                      # and the way back
        for unit, count in (("m", 2**31), ("s", 2**31), ("ms", 26 * DAY)):      # all past 32 bits
            self.refused("no L", l.from_numpy, np.array([count], f"m8[{unit}]"))# 26 days were 0W, an infinite time
        self.refused("no L timespan", l.from_numpy,                             # hours become nanoseconds
                     np.array([3_000_000], "m8[h]"))                            # 342 years of them do not fit

    @ARROW                                                                      # Arrow's arrays
    def test_timestamp_range(self):                                             # the year 9999 was 2292
        far = dt.datetime(9999, 12, 31)                                         # a usual mark for "no end"
        near = dt.datetime(2026, 1, 1)                                          # a good value before the bad one
        for unit in ("s", "ms", "us"):                                          # ns cannot hold such a year at all
            self.refused("9999-12-31.* at index 1 ", l.from_arrow,              # the value and its place
                         pa.array([near, far], pa.timestamp(unit)))             # only the second is out of range
            self.refused("1600-01-01.*no L timestamp", l.from_numpy,            # the other end of the range
                         np.array(["1600-01-01"], f"M8[{unit}]"))               # L begins in 1707
        self.refused("9999-12-31", l.from_py, far)                              # a query's argument takes this way
        self.refused("column 'end': 9999", l.from_arrow,                        # in a table the column is named
                     pa.table({"end": pa.array([far], pa.timestamp("us"))}))    # one bad column refuses the table
        self.refused("no L date", l.from_numpy, np.array([2**40], "M8[D]"))     # dates are 32 bits wide
        self.refused("no L timestamp", l.from_numpy, np.array([1], "M8[ps]"))   # a digit finer than a nanosecond
        edge = np.array([FINE, 2**63 - 1, -2**63 + 1, "NaT"], "M8[ns]")         # NumPy's largest and smallest are L's 0W and -0W
        self.same(l.from_numpy(self.ctx, edge), "TIMESTAMP", edge, "M8[ns]")    # infinities and null are no loss
        lanes = pa.array([2**62, 0], pa.int64()).view(pa.timestamp("s"))        # 2**62 seconds, which no year reaches
        valid = pa.py_buffer(b"\2")                                             # bit 1 is set: the second lane is valid
        hidden = pa.Array.from_buffers(lanes.type, 2,                           # the same lanes with a null over the first
                                       [valid, lanes.buffers()[1]])             # two buffers: which are valid, and the lanes
        self.same(l.from_arrow(self.ctx, hidden), "TIMESTAMP", ["NaT", 0],      # what lies under a null does not matter
                  "M8[ns]")                                                     # 0 is 1970

    @EVERY                                                                      # all four
    def test_time_of_day(self):                                                 # digits below a millisecond were cut off
        clock = 34_200_123_987_654                                              # 09:30:00.123987654
        for unit, div in (("ns", 1), ("us", 1000)):                             # both are Arrow's time64
            lane = clock // div                                                 # us has three digits fewer
            arrow = pa.array([lane, None], pa.time64(unit))                     # a null time as well
            self.same(l.from_arrow(self.ctx, arrow), "TIMESPAN",                # L's time counts milliseconds only
                      [lane * div, "NaT"], "m8[ns]")                            # all digits are there
        for unit, typ in (("s", "SECOND"), ("ms", "TIME")):                     # time32 fits as it is
            self.same(l.from_arrow(self.ctx, pa.array([7], pa.time32(unit))),   # 7 seconds, or milliseconds, past midnight
                      typ, [7], f"m8[{unit}]")                                  # the unit is kept
        series = pl.Series([dt.time(9, 30, 0, 123987)])                         # Polars has one type for it, in ns
        self.same(l.from_polars(self.ctx, series), "TIMESPAN",                  # time64 in Arrow
                  [34_200_123_987_000], "m8[ns]")                               # the microseconds that Python gave
        whole = l.from_py(self.ctx, dt.time(9, 30, 0, 5000))                    # whole milliseconds stay a time
        self.assertEqual(self.back(whole),                                      # an atom of the type that the docs name
                         ("TIME", np.timedelta64(34_200_005, "ms")))            # 5000 us are 5 ms
        self.refused("09:30:00.000001", l.from_py, dt.time(9, 30, 0, 1))        # a time atom has no room for them

    @needs("numpy", "pandas")                                                   # pandas' scalars, without Arrow
    def test_pandas_nanoseconds(self):                                          # the three last digits became zero
        stamp, span = pd.Timestamp(FINE), pd.Timedelta(987_654_321)             # both subclass Python's types
        point, length = np.datetime64(FINE, "ns"), span.to_timedelta64()        # the same values as NumPy has them
        self.assertEqual(self.back(l.from_py(self.ctx, stamp)),                 # an atom
                         ("TIMESTAMP", point))                                  # with 789 at the end
        self.assertEqual(self.back(l.from_py(self.ctx, span)),                  # a duration, too
                         ("TIMESPAN", length))                                  # 321 are nanoseconds
        east = dt.timezone(dt.timedelta(hours=-5))                              # a small machine has no list of time zones
        zoned = stamp.tz_localize("UTC").tz_convert(east)                       # the same moment on another clock
        items = [stamp, zoned, pd.NaT, dt.datetime(2000, 1, 1)]                 # pandas' and Python's in one list
        self.same(l.from_py(self.ctx, items), "TIMESTAMP",                      # one vector, not a general list
                  [FINE, FINE, "NaT", 946_684_800 * 10**9], "M8[ns]")           # the zone is taken out, NaT is null
        self.same(l.from_py(self.ctx, [span, dt.timedelta(-1)]), "TIMESPAN",    # a negative one
                  [987_654_321, -DAY * 10**6], "m8[ns]")                        # Python stores it as -1 day and 0 seconds
        self.refused("no L timespan", l.from_py, dt.timedelta(200_000))         # 547 years

    @EVERY                                                                      # all four
    def test_null_in_list_column(self):                                         # it left as the smallest integer
        ints = self.ctx.array(l.I32, [1, -2**31])                               # a value and a null
        longs = self.ctx.array(l.I64, [3])                                      # a wider type
        days = l.from_numpy(self.ctx, np.array(["2026-01-02", "NaT"], "M8[D]")) # pyarrow could not take these cells before
        names = self.ctx.array(l.SYM, ["a", ""])                                # the empty symbol is null in Arrow
        months = l.from_numpy(self.ctx, np.array(["2026-01", "NaT"], "M8[M]"))  # cells of an l.* type
        empty, text = self.ctx.list([]), self.ctx.array(l.CHAR, b"ab")          # an empty cell has no type of its own
        day = dt.date(2026, 1, 2)                                               # Arrow's date32 as Python shows it
        for cells, typ, want in (                                               # each a column of two rows
                ([ints, empty], pa.int32(), [[1, None], []]),                   # 32 bits stay 32 bits
                ([ints, longs], pa.int64(), [[1, None], [3]]),                  # mixed widths take the wider
                ([days, days], pa.date32(), [[day, None]] * 2),                 # dates by the table's rule
                ([names, names], pa.large_string(), [["a", None]] * 2),         # as in a plain symbol column
                ([months, empty], l.to_arrow(months).type, [[312, None], []])): # 312 months from 2000
            table = self.ctx.table({"c": self.ctx.list(cells)})                 # a general list as a column
            column = l.to_arrow(table)["c"]                                     # pandas and Polars start from this
            self.assertEqual((column.type.value_type, column.to_pylist()),      # the type inside the list, and the nulls
                             (typ, want))                                       # None, not -2147483648
            again = l.from_arrow(self.ctx, l.to_arrow(table))                   # the way back
            self.assertEqual(l.to_arrow(again)["c"].to_pylist(), want)          # gives the same cells
        table = self.ctx.table({"c": self.ctx.list([ints, ints])})              # for the two libraries over Arrow
        self.assertEqual(l.to_polars(table)["c"].to_list(), [[1, None]] * 2)    # Polars sees the null
        self.assertTrue(pd.isna(l.to_pandas(table)["c"][0][1]))                 # so does pandas
        words = self.ctx.table({"c": self.ctx.list([text, text])})              # a column of char vectors
        self.assertEqual(l.to_arrow(words)["c"].to_pylist(), ["ab", "ab"])      # is still a string column
        self.refused("null at index 1", l.from_arrow, pa.array([[1], None]))    # a cell that is no list at all

    def every(self):                                                            # three values of each L type: one, the null and an end
        ctx, i4 = self.ctx, [7, -2**31, 2**31 - 1]                              # in 32 bits
        i8, fl = [7, -2**63, 2**63 - 1], [1.5, float("nan"), float("inf")]      # in 64 bits, and as floats
        guids = [uuid.UUID(int=n) for n in (256, 0, 1)]                         # the zero GUID is null
        columns = {l.BOOL: [1, 0, 1], l.GUID: guids, l.BYTE: [0, 255, 7],       # the first and third have no null
                   l.I16: [7, -2**15, 2**15 - 1], l.I32: i4, l.I64: i8,         # integers became longs, and a null an error
                   l.F32: fl, l.F64: fl, l.CHAR: b"ab ",                        # text became the numbers 97 98 32
                   l.SYM: ["a", "", "b c"], l.TIMESTAMP: i8, l.TIMESPAN: i8,    # the empty symbol raised an error
                   l.DATETIME: fl, l.MONTH: i4, l.DATE: i4, l.MINUTE: i4,       # days as a float, and counts from 2000
                   l.SECOND: i4, l.TIME: i4}                                    # 10:00t became 36000000
        return {l.Type(t).name: (t, x) for t, x in columns.items()}             # by the type's name

    def plain(self, val):                                                       # an L value as its kinds, types and lanes, to the last bit
        ctx, meta = self.ctx, self.ctx.info(val)                                # its shape
        if meta.kind == l.Kind.ATOM:                                            # one value: not the same as a vector of it
            return "atom", self.plain(ctx.array(meta.type,                      # which shows its lane
                                                [ctx.unbox(val, meta.type)]))   # the atom's value
        if meta.kind == l.Kind.VECTOR:                                          # the lanes, as bytes
            lanes = ctx.read(val, 0, meta.type, meta.len)                       # a copy, or the names
            if meta.type in (l.F32, l.F64, l.DATETIME):                         # a float has many NaNs, and L one null
                x = np.frombuffer(lanes, "f4" if meta.type == l.F32 else "f8")  # the lanes as numbers
                lanes = np.where(np.isnan(x), x.dtype.type("nan"), x)           # every NaN is the same one
            return l.Type(meta.type).name, (list(lanes) if meta.type == l.SYM   # names compare as bytes
                                            else bytes(lanes))                  # with the type
        if meta.kind == l.Kind.LIST:                                            # item by item
            return [self.plain(ctx.item(val, i)) for i in range(meta.len)]      # in order
        return (l.Kind(meta.kind).name,                                         # a table or a dictionary
                [self.plain(part) for part in ctx.parts(val)])                  # its two sides

    @PANDAS                                                                     # a frame, too
    def test_nested_values(self):                                               # tables, rows and vectors keep every type and byte
        ctx, every = self.ctx, self.every()                                     # one column of each type
        def table(n):                                                           # the first n rows; 0 rows keep their types
            return ctx.table([(c, ctx.array(t, x[:n]))                          # one column of each type
                              for c, (t, x) in every.items()])                  # under the type's name
        def row(i):                                                             # row i as a dictionary
            atoms = [ctx.item(ctx.array(t, x), i) for t, x in every.values()]   # a general list
            return ctx.dict(ctx.array(l.SYM, list(every)), ctx.list(atoms))     # the names are its keys
        inner = ctx.list([table(3), table(0)])                                  # a list of tables, to nest it once more
        times = ctx.array(l.TIME, [1, 2])                                       # two rows
        cells = {"tables": [table(3), table(0), table(1)],                      # the second has no rows
                 "empty": [table(0), table(0)],                                 # no rows at all
                 "rows": [row(0), row(1), row(2)],                              # a value, the nulls and the ends
                 "null row": [row(1)],                                          # nothing but nulls: they have types too
                 "nested": [ctx.table([("k", times), ("t", inner)])],           # a list of tables inside of a table
                 "deep": [inner, inner],                                        # lists of lists of tables
                 "vectors": [times, ctx.array(l.TIME, [])],                     # and what was right before
                 "same type": [ctx.dict(ctx.array(l.SYM, ["a", "b"]), times)]}  # a dictionary whose values are one vector
        ways = {"arrow": (l.to_arrow, l.from_arrow),                            # the two directions of each library
                "pandas": (l.to_pandas, l.from_pandas)}                         # by way of ArrowDtype
        for name, items in cells.items():                                       # each is a column of a table
            val = ctx.table([("c", ctx.list(items))])                           # as only general lists can be
            for way, (out, back) in ways.items():                               # there and back
                with self.subTest(name, way=way):                               # one failure doesn't hide the others
                    self.assertEqual(self.plain(back(ctx, out(val))),           # types and values
                                     self.plain(val))                           # of all levels

    @PANDAS                                                                     # a frame, too
    def test_empty_dictionaries(self):                                          # a row without fields vanished
        ctx = self.ctx                                                          # the shared one
        def names(x): return ctx.array(l.SYM, list(x))                          # a symbol vector from a list of names
        none = ctx.dict(names([]), ctx.list([]))                                # no key, no value
        def row(*items): return ctx.dict(names("ab"[:len(items)]),              # a dictionary from `a and `b
                                         ctx.list(list(items)))                 # its values
        one = row(ctx.atom(l.I64, 1), ctx.atom(l.I64, 2))                       # with values
        full, gap = {"a": 1, "b": 2}, {"a": None, "b": None}                    # as Python sees both beside each other
        cells = [([one, none], [full, gap]), ([none, one], [gap, full]),        # directly in a column
                 ([none, none], [{}, {}]),                                      # no row has a field
                 ([row(none), row(none)], [{"a": {}}, {"a": {}}]),              # a field of its own
                 ([ctx.list([one, none]), ctx.list([one])],                     # in a list
                  [[full, gap], [full]]),                                       # two rows in the first cell
                 ([ctx.list([none]), ctx.list([]), ctx.list([none, none])],     # none at all
                  [[{}], [], [{}, {}]]),                                        # each cell keeps its count
                 ([ctx.list([ctx.list([none, one])]), ctx.list([])],            # one level more
                  [[[gap, full]], []])]                                         # the empty one first
        for items, want in cells:                                               # each as a column of a table
            val = ctx.table([("c", ctx.list(items))])                           # as only general lists can be
            with self.subTest(want):                                            # one failure doesn't hide the others
                out = l.to_arrow(val)                                           # as many rows as items
                self.assertEqual(out.column(0).to_pylist(), want)               # at every depth
                again = l.to_arrow(l.from_arrow(ctx, out))                      # in, and out once more
                self.assertEqual(again.column(0).to_pylist(), want)             # nothing is lost on the way in
        frame = pd.DataFrame({"v": [{}, {}]})                                   # a struct without fields
        back = ctx.item(ctx.parts(l.from_pandas(ctx, frame))[1], 0)             # its column
        self.assertEqual(self.plain(back),                                      # two rows
                         [self.plain(none)] * 2)                                # each an empty dictionary

    @ARROW                                                                      # Arrow's arrays
    def test_mixed_items(self):                                                 # one form after another, by place
        ctx = self.ctx                                                          # every item belongs to it
        num, real = ctx.atom(l.I64, 1), ctx.atom(l.F64, 2.5)                    # two types that Arrow joins
        char, name = ctx.atom(l.CHAR, b"a"), ctx.atom(l.SYM, "b")               # a char beside a name is text
        text, null = ctx.array(l.CHAR, b"cd"), ctx.atom(l.I64, -2**63)          # a char vector, and 0N
        vec, lst = ctx.array(l.I64, [1, 2]), ctx.list([num, real])              # a vector, and a general list
        for items, want in (([real, num, real, num], [2.5, 1., 2.5, 1.]),       # built by type, but in order
                            ([char, name, text, char], ["a", "b", "cd", "a"]),  # all of it text
                            ([lst, null, vec], [[1., 2.5], None, [1., 2.]])):   # the null is a null cell
            out = l.to_arrow(ctx.table([("c", ctx.list(items))]))               # by the way that tables go
            self.assertEqual(out.column(0).to_pylist(), want)                   # each item in its place
        for typ in (pa.string_view(), pa.dictionary(pa.int32(), pa.string())):  # Arrow's decoder refuses both
            runs = pa.RunEndEncodedArray.from_arrays([2, 3],                    # two of the first, one of the second
                                                     pa.array(["a", "b"], typ)) # each stored once
            self.assertEqual(self.back(l.from_arrow(ctx, runs[1:])),            # a slice begins inside of a run
                             ("SYM", ["a", "b"]))                               # a value for each row
    @ARROW                                                                      # Arrow's arrays
    def test_different_columns(self):                                           # they were merged, with nulls nobody wrote
        ctx, one = self.ctx, self.ctx.array(l.I64, [1])                         # one row in every column
        def table(*names): return ctx.table([(n, one) for n in names])          # the same values under each name
        def row(*names): return ctx.dict(ctx.array(l.SYM, list(names)),         # a dictionary with these keys
                                         ctx.array(l.I64, [1] * len(names)))    # a value for each
        deep = [ctx.table([("t", ctx.list([ctx.list([table(n)])]))])            # a table in a list in a table
                for n in "ab"]                                                  # only the innermost columns differ
        for items in ([table("a"), table("b")], [row("a"), row("b")],           # no name in common
                      [table("a"), table("a", "b")],                            # or one too many
                      [row("a", "b"), row("a")], deep):                         # in rows, and further down
            self.refused("'a'.*in one column", lambda _, v: l.to_arrow(v),      # the names are in the message
                         ctx.table([("c", ctx.list(items))]))                   # one column holds them all
    @ARROW                                                                      # Arrow's arrays
    def test_order_of_columns(self):                                            # the same columns in another order are the same
        ctx = self.ctx                                                          # a client context
        def table(**cols): return ctx.table([(n, ctx.array(l.I64, [x]))         # one row
                                             for n, x in cols.items()])         # in the order given
        def row(**cols): return ctx.dict(ctx.array(l.SYM, list(cols)),          # the names
                                         ctx.array(l.I64, list(cols.values()))) # and a value for each
        def out(*items): return l.to_arrow(ctx.table([("c",                     # one column
            ctx.list(list(items)))])).column(0).to_pylist()                     # as Python's own objects
        one, two = {"a": 1, "b": 2}, {"a": 3, "b": 4}                           # what each row has to be
        for make in (table, row):                                               # tables are cells, dictionaries are rows
            x, y = make(a=1, b=2), make(b=4, a=3)                               # the second names b first
            some = [[one], [two]] if make is table else [one, two]              # a table is a list of its rows
            self.assertEqual(out(x, y), some)                                   # every value under its own name
            self.assertEqual(out(ctx.list([x]), ctx.list([y])),                 # one level down
                             [[some[0]], [some[1]]])                            # the same
        none = ctx.dict(ctx.array(l.SYM, []), ctx.array(l.I64, []))             # no key at all
        self.assertEqual(out(ctx.list([row(a=1, b=2), none]),                   # beside an empty one
                             ctx.list([row(b=4, a=3)])),                        # in a list of its own
                         [[one, dict.fromkeys("ab")], [two]])                   # whose fields are null
        deep = [ctx.list([ctx.table([("t", ctx.list([t]))])])                   # a table in a table in a list
                for t in (table(a=1, b=2), table(b=4, a=3))]                    # the innermost differ
        self.assertEqual(out(*deep), [[[{"t": [one]}]], [[{"t": [two]}]]])      # found at any depth
    @ARROW                                                                      # Arrow's arrays
    def test_far_ends(self):                                                    # L's infinities are the ends of a unit's count
        ends = [2**63 - 1, -2**63 + 1, -2**63]                                  # infinity, its negative and null
        for code in ("M8[ms]", "M8[ns]", "m8[ms]", "M8[D]"):                    # a datetime, a timestamp, a time and a date go out so
            val = l.from_numpy(self.ctx, np.array(ends, "i8").view(code))       # not refused as a far day is
            back = l.to_numpy(val).view("i8").tolist()                          # and out again
            self.assertEqual(back, ends, code)                                  # still the same three
        for unit in ("s", "ms", "us"):                                          # any other day that L cannot hold
            self.refused("no L timestamp", l.from_arrow,                        # 2**62 is centuries past the last one
                         pa.array([2**62], pa.timestamp(unit)))                 # is an error, not infinity
    @PANDAS                                                                     # a frame, too
    def test_nested_refusals(self):                                             # what Arrow or L can't hold is an error
        ctx = self.ctx                                                          # a client context
        one, two = ctx.array(l.I64, [1]), ctx.atom(l.I64, 2)                    # a vector and an atom
        key = ctx.table([("a", one), ("b", one)], 1)                            # a keyed table
        for cells, text in (([key], "unkey"), ([one, two], "single values"),    # Arrow has neither
                            ([ctx.dict(one, one)], "from symbols")):            # the field names would be numbers
            self.refused(text, lambda _, v: l.to_arrow(v),                      # before anything is lost
                         ctx.table([("c", ctx.list(cells))]))                   # as a column
        rows = pa.array([{"t": 1}, None], pa.struct([("t", pa.int64())]))       # a row that is null as a whole
        self.refused("null struct", l.from_arrow, rows)                         # not the same as a row of nulls
        ns = pa.struct([("t", pa.time64("ns"))])                                # Python's time has microseconds
        fine = l.from_arrow(ctx, pa.array([[{"t": 1}]], pa.list_(ns)))          # one nanosecond, in a table in a list
        one_ns = (1).to_bytes(8, "little")                                      # the lane of it
        self.assertEqual(self.plain(ctx.item(fine, 0))[1][1],                   # the table's columns
                         [("TIMESPAN", one_ns)])                                # it was cut to zero
        pairs = pa.array([[("a", 1)]], pa.map_(pa.string(), pa.duration("ns"))) # a map from names to durations
        self.assertEqual(self.plain(l.from_arrow(ctx, pairs))[0][1],            # a dictionary: its two sides
                         [("SYM", [b"a"]), ("TIMESPAN", one_ns)])               # each with its type
        spans = pa.array([1, 1], pa.duration("ns"))                             # the same nanosecond twice
        runs = pa.compute.run_end_encode(spans)                                 # stored once
        self.assertEqual(self.plain(l.from_arrow(ctx, runs)),                   # but two rows
                         ("TIMESPAN", one_ns * 2))                              # of the right type
        views = pa.ListViewArray.from_arrays([0], [1], spans)                   # a list by offset and size
        self.assertEqual(self.plain(l.from_arrow(ctx, views)),                  # one cell
                         [("TIMESPAN", one_ns)])                                # of one lane
        months = pd.Series(pd.PeriodIndex(["2020-01"], freq="M"))               # it became the number 600
        self.refused("period", l.from_pandas, months)                           # with what to send in its place
    @ARROW                                                                      # Arrow's arrays
    def test_keys_by_name(self):                                                # a table came back keyed by another column
        two = {name: self.ctx.array(l.I64, [1, 2]) for name in "abcd"}          # the first two will be the keys
        table = l.to_arrow(self.ctx.table(two, 2))                              # the names of the keys go along
        kind = lambda t: self.ctx.info(l.from_arrow(self.ctx, t)).kind          # how it comes back
        for same in (table, table.select(["a", "b", "d"]), table.slice(1),      # the keys are still the first columns
                     table.append_column("e", table["c"])):                     # whatever comes after them
            self.assertEqual(kind(same), l.KEYED)                               # so it is keyed
            back = l.to_py(l.from_arrow(self.ctx, same))                        # keys and values, each by name
            self.assertEqual(list(back[0]), ["a", "b"])                         # by the right columns
        for other in (table.select(["c", "d"]), table.drop_columns(["a"]),      # a key is gone
                      table.select(["b", "a", "c"]),                            # or in another place
                      table.add_column(0, "e", table["c"])):                    # or no longer the first
            self.assertEqual(kind(other), l.TABLE)                              # nobody said what its key is
        old = table.replace_schema_metadata({b"l.keys": b"1"})                  # as earlier versions wrote it into files
        self.assertEqual(list(l.to_py(l.from_arrow(self.ctx, old))[0]), ["a"])  # a number of columns
    @PANDAS                                                                     # a frame, too
    def test_dictionary_column(self):                                           # numbers came as the symbols `10`20
        ints = pd.Series(pd.Categorical([10, 20, 10]))                          # a category of numbers
        self.same(l.from_pandas(self.ctx, ints), "I64", [10, 20, 10], "i8")     # L can add them up
        names = pa.array(["a", None, "a"]).dictionary_encode()                  # the usual case
        self.assertEqual(self.back(l.from_arrow(self.ctx, names)),              # is as it was
                         ("SYM", ["a", "", "a"]))                               # null is the empty symbol

    @ARROW                                                                      # Arrow's arrays
    def test_first_use_in_two_threads(self):                                    # a TIME column could leave as plain int32
        subprocess.run([sys.executable, __file__, "first"], check=True)         # a process that has converted nothing yet

    @PANDAS                                                                     # a frame, too
    def test_pickle_of_a_time_column(self):                                     # as multiprocessing and joblib send it
        val = self.ctx.table([("t", self.ctx.array(l.TIME, [7]))])              # one of the types that Arrow lacks
        load = "pickle.load(sys.stdin.buffer)"                                  # finds the type by the name of its module
        code = f"import pickle, sys; print({load}.dtypes.t)"                    # a program that has not imported l
        run = subprocess.run([sys.executable, "-c", code], capture_output=True, # loading finds the type by its module
                             input=pickle.dumps(l.to_pandas(val)))              # the class was inside a function: no name to find
        self.assertIn(b"l.time", run.stdout)                                    # still milliseconds of a day, and no plain int32

    @EVERY                                                                      # all four
    def test_extension_storage(self):                                           # int64 lanes were read as pairs of int32
        month = l.to_arrow(l.from_numpy(self.ctx, np.array([0], "M8[M]"))).type # the type that L's months leave with
        for storage in (pa.int64(), pa.int16(), pa.float64()):                  # wider, narrower, and no integer
            lanes = pa.array([1, 2], storage)                                   # a file may say anything
            column = pa.ExtensionArray.from_storage(type(month)("month",        # the name of L's type
                                                                storage), lanes)# over lanes that are not
            with self.assertRaisesRegex(TypeError, "l.month column is int32"):  # the message says what they should be
                l.from_arrow(self.ctx, column)                                  # even where every value would fit
        for typ, lanes in ((l.GUID, [uuid.UUID(int=256)]), (l.MONTH, [7])):     # Polars stores the first as plain binary
            val = self.ctx.array(typ, lanes)                                    # through every library and back
            again = l.from_polars(self.ctx, l.to_polars(val))                   # its Arrow export has another storage type
            self.assertEqual(self.back(again), self.back(val))                  # the same type and lanes

    @PANDAS                                                                     # a frame, too
    def test_dict_of_scalars(self):                                             # L refused a table without columns
        for one in (np.float64(1.5), pd.Timestamp(FINE)):                       # from both libraries
            val = l.from_py(self.ctx, {"m": one, "s": one})                     # what a mean and a deviation give
            self.assertEqual(self.ctx.info(val).kind, l.DICT)                   # keys and values
            self.assertEqual(list(l.to_py(val)), ["m", "s"])                    # two of each
        lanes = np.arange(2.0)                                                  # one dimension is a column
        self.assertEqual(self.ctx.info(l.from_py(self.ctx, {"m": lanes})).kind, # the other side of the rule
                         l.TABLE)                                               # as documented
        frames = {"t": pd.DataFrame({"a": [1]})}                                # two dimensions are not
        self.assertEqual(self.ctx.info(l.from_py(self.ctx, frames)).kind,       # a frame is a value of its own
                         l.DICT)                                                # from a name to a table

    @EVERY                                                                      # all four
    def test_pandas_objects(self):                                              # an AttributeError about 'index'
        for obj in (pd.Index([1, 2]), pd.array([1, 2])):                        # one-dimensional, but no Series
            self.same(l.from_py(self.ctx, obj), "I64", [1, 2], "i8")            # their values
        for obj in (pd.NA, pd.Period("2026-01"), pl.col("a")):                  # what L has no value for
            with self.assertRaisesRegex(TypeError, "no L value for"):           # the class is named after it
                l.from_py(self.ctx, obj)                                        # as for any other object
        null = l.to_py(l.from_py(self.ctx, pd.NaT))                             # the one null that has a type
        self.assertTrue(np.isnat(null))                                         # a null timestamp


@unittest.skipUnless(l.PROVIDER == "embed", "needs the interpreter")            # l-client has no L in the process
class InterpreterTest(unittest.TestCase):                                       # what only L code or L's loop can make
    @classmethod                                                                # L starts once in a process
    def setUpClass(cls):                                                        # so the tests share it
        cls.ctx = l.start(l.EMBED, workers=1)                                   # one worker is enough
        cls.host = cls.ctx.open(l.HOST)                                         # runs the sources below

    @classmethod                                                                # the counterpart
    def tearDownClass(cls):                                                     # after the last test
        cls.ctx.stop()                                                          # for good: it cannot start again

    @needs("numpy")                                                             # NumPy's arrays alone
    def test_rows_of_a_dictionary(self):                                        # the names of the columns were taken for rows
        keyed = self.host.query("([]g:`u`v`w;k:7 8 9)!3 4 8")                   # the shape of exec sum w by g,k
        self.assertEqual(keyed, {("u", 7): 3, ("v", 8): 4, ("w", 9): 8})        # three groups, not two names
        rows = self.host.query("`r`s!([]a:1 2;b:`x`y)")                         # a table as the values
        self.assertEqual(rows, {"r": {"a": 1, "b": "x"},                        # each row by its columns' names
                                "s": {"a": 2, "b": "y"}})                       # under its own key
        self.assertEqual(self.host.query("([]d:2026.01.01 2026.01.02)!1 2",     # one key column
                                         format="arrow"),                       # no frame can hold it: as to_py
                         {(np.datetime64("2026-01-01"),): 1,                    # still a tuple
                          (np.datetime64("2026-01-02"),): 2})                   # so that all keys have one form

    @needs("numpy")                                                             # NumPy's arrays alone
    def test_fill_in_a_callback(self):                                          # an array kept from it wrote into other values
        n, kept, said, ones = 1000, [], [], np.ones(1000, "i8")                 # what the callback leaves behind
        reader, writer = os.pipe()                                              # the watch owns the first
        self.addCleanup(os.close, writer)                                       # the test the second

        def write(view): np.asarray(view)[:] = range(n)                         # the usual way: nothing is kept
        def keep(view): kept.append(np.asarray(view))                           # an array that lives on
        def fire(ctx, *_):                                                      # L frees all that ctx made when this returns
            os.read(reader, 1)                                                  # one byte for one call
            good = ctx.fill(l.I64, n, l.SORTED, write)                          # the attribute is checked on what write wrote
            said.append((ctx.info(good).attr, ctx.read(good, 0, l.I64, n)))     # L's copy of it
            try: ctx.fill(l.I64, n, l.NONE, keep)                               # refused, as outside of a callback
            except l.CallbackError: said.append("refused")                      # and no value is made
        with self.ctx.open(l.WATCH, fd=reader, watch=fire) as feed:             # L calls it when there is a byte
            os.write(writer, b"x"); feed.recv(1000)                             # so once
        self.assertEqual(said, [(l.SORTED, np.arange(n).tobytes()), "refused"]) # both fills did as they should
        later = [self.ctx.array(l.I64, ones) for _ in range(8)]                 # L uses freed lanes again
        self.assertEqual(kept[0].tolist(), [0] * n)                             # still the zeros that it was lent
        kept[0][:] = 7                                                          # and a write to it
        for val in later:                                                       # each of them could have had its lanes
            self.assertEqual(l.to_numpy(val).tolist(), ones.tolist())           # changes nothing in L
    def test_standard_streams_stay_open(self):                                  # a refused watch closed the descriptor
        with self.assertRaises(l.ArgError):                                     # L never watches 0, 1 and 2
            self.ctx.open(l.WATCH, fd=0, watch=print)                           # without keep_fd
        os.fstat(0)                                                             # OSError if it had been closed
    def test_refused_watch_leaves_the_descriptor(self):                         # it was closed, under a watch that reads it
        reader, writer = os.pipe(); self.addCleanup(os.close, writer)           # the watch gets the first
        said = []; fire = lambda *_: said.append(os.read(reader, 1)) or None    # what the watch reads
        feed = self.ctx.open(l.WATCH, fd=reader, watch=fire)                    # the one that goes on
        def other():                                                            # a context of another thread has no say here
            with self.assertRaises(l.WrongThread):                              # the owner alone opens a watch
                self.ctx.open(l.WATCH, fd=reader, watch=fire)                   # the same descriptor
        with ThreadPoolExecutor(1) as pool: pool.submit(other).result()         # raises what other raised
        client = l.start(); self.addCleanup(client.stop)                        # which has no watches at all
        for ctx, error, port in ((self.ctx, l.ArgError, 1),                     # a port has no place in a watch
                                 (self.ctx, l.Busy, 0),                         # L reads it already
                                 (client, l.Unsupported, 0)):                   # each refusal is a different one
            with self.assertRaises(error):                                      # and none of them may close it
                ctx.open(l.WATCH, fd=reader, watch=fire, port=port)             # a second watch of it
        os.write(writer, b"x"); feed.recv(1000); feed.close()                   # the first one still works
        self.assertEqual(said, [b"x"])                                          # it got its byte
        with self.assertRaises(OSError): os.fstat(reader)                       # and its own end closes the descriptor
    def test_stop_in_a_destructor(self):                                        # it runs inside the stop of the same context
        client = l.start(); reader, writer = os.pipe()                          # a second context of this thread, and what to watch
        self.addCleanup(os.close, writer); said = []                            # what the destructor saw
        class Fire:                                                             # a function with an end of its own
            def __call__(self, *_): return None                                 # nothing is ever written
            def __del__(self): said.append(client.stop())                       # an ordinary second stop
        last = [self.ctx.open(l.WATCH, fd=reader, watch=Fire())]                # the only reference to the watch
        with ThreadPoolExecutor(1) as pool:                                     # which goes on another thread
            pool.submit(last.clear).result()                                    # so the watch waits for this one
        self.assertEqual(said, []); client.stop()                               # ends the watch first, and so stops itself in there
        self.assertEqual(said, [None])                                          # once, with no error in either
        with self.assertRaises(l.Closed): client.atom(l.I64, 1)                 # and it is stopped
        self.assertEqual(self.ctx.info(self.ctx.atom(l.I64, 3)).len, 1)         # the other context goes on


class MirrorTest(unittest.TestCase):                                            # Layer 1's buffers
    def setUp(self):                                                            # as above, without the interpreter
        self.ctx = l.start()                                                    # owned by this thread
        self.addCleanup(self.ctx.stop)                                          # the views below end first

    @needs("numpy")                                                             # NumPy's arrays alone
    def test_guid_lanes(self):                                                  # NumPy cut trailing zero bytes off each item
        guids = [uuid.UUID(int=1 << 120), uuid.UUID(int=0)]                     # 15 zero bytes at the end, and 16
        val = self.ctx.array(l.GUID, guids)                                     # from Python objects
        lanes = np.asarray(self.ctx.span(val, l.GUID))                          # the usual way to look at a span
        self.assertEqual([bytes(row) for row in lanes],                         # one row of 16 numbers for each
                         [guid.bytes for guid in guids])                        # nothing is missing
        for data in (lanes, np.array([g.bytes for g in guids], "S16")):         # the new form, and NumPy's fixed bytes
            again = self.ctx.array(l.GUID, data)                                # both are taken back
            self.assertEqual(l.to_py(again), guids)                             # as the same GUIDs

    @needs("numpy")                                                             # NumPy's arrays alone
    def test_read_past_the_end(self):                                           # Python's allocator failed first
        val = self.ctx.array(l.I64, [1, 2, 3])                                  # three lanes
        for n in (4, 2**40, 2**60):                                             # one too many, no room, no such size
            with self.assertRaises(l.RangeError):                               # not MemoryError, not SystemError
                self.ctx.read(val, 0, l.I64, n)                                 # C knows the length
        self.assertEqual(self.ctx.read(val, 1, l.I64, 2),                       # a good read is as before
                         np.array([2, 3]).tobytes())                            # two lanes


if __name__ == "__main__":                                                      # without pytest
    first() if sys.argv[1:] == ["first"] else unittest.main()                   # a child, or all tests: exits with 1 if one failed
