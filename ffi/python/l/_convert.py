"""Layer 2 of the l package: L values to and from Python, NumPy, Arrow, pandas
and Polars, built on the mirror (Layer 1) and never replacing it. Each to_*
takes an l.Val (anything else is TypeError); each from_* takes the Ctx that
will own the new Val. NumPy, pyarrow, pandas and Polars load on first use.

Out (to_*): vector lanes are read where they lie when the provider lends them
(l_span): NumPy arrays and Arrow buffers wrap the lanes without a copy and
keep the value alive. A copy happens where the provider will not lend them
(a stored, compressed vector, which L decodes with l_read) and where the
target's form differs from L's: epoch shifts (timestamp, date, month),
widening (minute, second, time to timedelta64), booleans packed to Arrow
bits, symbols, NumPy's uuid.UUID GUIDs and null bitmaps.

In (from_*): L owns its values, so every vector is copied in (l_array); a
conversion that rewrites lanes (an epoch, a unit, nulls written as L's null
lanes, widening, layout or byte order) copies them first, perhaps more than
once.

The type table, both ways (the Arrow type is also the pandas ArrowDtype and
the Polars dtype that the frame functions use):

    L          NumPy                  Arrow
    boolean    bool                   bool
    guid       object (uuid.UUID)     l.guid (fixed_size_binary(16))
    byte       uint8                  uint8
    short      int16                  int16
    int        int32                  int32
    long       int64                  int64
    real       float32                float32
    float      float64                float64
    char       S1                     l.char (uint8)
    symbol     object (str/bytes)     large_string (large_binary if not UTF-8)
    timestamp  datetime64[ns]         timestamp[ns]
    month      datetime64[M]          l.month (int32)
    date       datetime64[D]          date32
    datetime   datetime64[ms] (out)   l.datetime (float64)
    timespan   timedelta64[ns]        duration[ns]
    minute     timedelta64[m]         l.minute (int32)
    second     timedelta64[s]         l.second (int32)
    time       timedelta64[ms]        l.time (int32)
    enum (out) object (str/bytes)     dictionary<int32, the symbol type>

The l.* names are Arrow extension types over L's own lanes: Arrow has no
exact form for them. pandas carries them through unchanged; so does Polars
from 2.0, the polars extra's floor (older Polars loads them as their
storage type or refuses them). Going out, L's nulls (null lanes, NaN, the
empty symbol, the zero GUID) become Arrow nulls. NumPy has no null: a
temporal null is NaT and every other null keeps its lane (the smallest
integer, NaN, "", the zero UUID). 0W and -0W keep their lanes as the
target's largest and smallest values, and going out a value past the target's
range saturates to them, so no conversion fails on a value; the exception is a
finite datetime past the int64 ms range in NumPy, which is NaT (null) above
it and stops near int64's smallest ms below it. Coming in, every type with
an L counterpart is taken (other integer widths widen, other units scale;
a string or binary column is a symbol column, a dictionary column what its
values are, a list column a general list) and Arrow nulls become L's null
lanes. An Arrow duration is a timespan whatever its unit, and so is a time of
day in time64; time32 is second or time. A date or time that L cannot hold
exactly is a ValueError that names the column and the value: one outside L's
range, or finer than L counts; NumPy's timedelta64[m], [s] and [ms] are L's
32-bit minute, second and time, so cast long ones to [ns]. Values inside of
others keep their types: a table in a list is a list of structs both ways, a
dictionary from symbols is a struct (all null for an empty one beside others),
a function among other values is null, numbers of several types in one list
column take the widest, and a keyed table, tables or dictionaries of different
columns, or a vector beside a single value or text is refused; a struct column
comes in as a dictionary for each row, as a table is no column in the 32 calls.
A boolean column holding a null and a timestamp column with a time zone are
refused (ValueError), since L can hold neither.
"(out)" marks a form used going out only: datetime64[ms] comes in as
timestamp, and an enum's dictionary column as symbols, which L keeps for the
life of the process: send text of which every row differs as a list of str,
which from_py makes char vectors. A char vector inside a list is a string in
Arrow, and so comes back as a symbol. An enum comes out as its
symbols only on an embedded context whose enum still has its symbol
domain: on a client context, or once the domain is deleted, l_parts finds
no domain and every to_* raises l.TypeMismatch.
"""
import datetime as _dt                                                          # Python's datetime, date, time and timedelta, for from_py
import json as _json                                                            # the names of key columns, in Arrow's metadata
import math as _math                                                            # gcd, which reduces _move's scale factors
import uuid as _uuid                                                            # uuid.UUID, the Python form of a GUID
from . import (_native, Kind as _K, MetaFlag as _MF, Type as _T, Val as _Val,   # the extension, the enum groups and Val
               CopyRequired as _CopyRequired)                                   # L_COPY: the l_span refusal after which _lanes copies
_NS = 946_684_800 * 10**9                                                       # 1970.01.01 to 2000.01.01 (L's epoch) in nanoseconds
_MS = 946_684_800_000                                                           # the same span in milliseconds
_DAYS = 10_957                                                                  # the same span in days
_MONTHS = 360                                                                   # the same span in months
_LANE = {_T.BOOL: "?", _T.GUID: "V16", _T.BYTE: "u1", _T.I16: "i2",             # each type's lanes as a NumPy dtype: boolean 0/1, GUID 16 bytes
         _T.I32: "i4", _T.I64: "i8", _T.F32: "f4", _T.F64: "f8",                # integers and floats at their own widths
         _T.CHAR: "S1", _T.TIMESTAMP: "i8", _T.MONTH: "i4", _T.DATE: "i4",      # timestamp: ns from 2000; month, date: counts from 2000
         _T.DATETIME: "f8", _T.TIMESPAN: "i8", _T.MINUTE: "i4",                 # datetime: float days from 2000; timespan: ns
         _T.SECOND: "i4", _T.TIME: "i4", _T.ENUM: "i4"}                         # time: ms; enum: int32 codes; symbols: no fixed-width lanes
_TIMES = {_T.TIMESTAMP: ("M8[ns]", _NS), _T.MONTH: ("M8[M]", _MONTHS),          # temporal type: (NumPy dtype out, 1970 to 2000 in its unit)
          _T.DATE: ("M8[D]", _DAYS), _T.DATETIME: ("M8[ms]", None),             # None: datetime's float days are converted by _days
          _T.TIMESPAN: ("m8[ns]", 0), _T.MINUTE: ("m8[m]", 0),                  # durations have no epoch: 0
          _T.SECOND: ("m8[s]", 0), _T.TIME: ("m8[ms]", 0)}                      # minute, second and time widen from int32 to int64
_I32_TIMES = {("M", "Y"): (_T.MONTH, -_MONTHS, 12),                             # (kind, unit) in: (int32 L type, epoch shift, scale); Y: 12 M
              ("M", "M"): (_T.MONTH, -_MONTHS, 1),                              # datetime64[M] is month
              ("M", "W"): (_T.DATE, -_DAYS, 7),                                 # datetime64[W] is date, 7 days a week
              ("M", "D"): (_T.DATE, -_DAYS, 1),                                 # datetime64[D] is date
              ("m", "m"): (_T.MINUTE, 0, 1), ("m", "s"): (_T.SECOND, 0, 1),     # timedelta64[m] is minute, [s] second
              ("m", "ms"): (_T.TIME, 0, 1),                                     # [ms] is time; other units: timestamp or timespan
              ("t", "s"): (_T.SECOND, 0, 1), ("t", "ms"): (_T.TIME, 0, 1)}      # Arrow's time32, the time of day in 32 bits
_RANGE = {_T.TIMESTAMP: "nanoseconds from 1707-09-22 to 2292-04-10",            # what each type holds, for the text of a refusal
          _T.TIMESPAN: "nanoseconds up to 292 years",                           # either side of zero
          _T.DATE: "32-bit days", _T.MONTH: "32-bit months",                    # both count from 2000
          _T.MINUTE: "32-bit minutes",                                          # a NumPy duration in minutes
          _T.SECOND: "32-bit seconds", _T.TIME: "whole milliseconds, 32-bit"}   # a finer time of day goes as a timespan
_NULL_BITS = {4: 0xFFC00000, 8: 0xFFF8000000000000}                             # L's float null (its NaN bit pattern) by lane width
_UNIT_NS = {"ns": 1, "us": 10**3, "ms": 10**6, "s": 10**9, "m": 6 * 10**10,     # nanoseconds per NumPy/Arrow unit, to scale a unit in
            "h": 36 * 10**11, "D": 864 * 10**11, "W": 6048 * 10**11}            # hours, days and weeks have a fixed span; Y and M do not
_FORMATS = ("numpy", "arrow", "pandas", "polars")                               # the format= names to_py and Conn.query take
class Sym(str):                                                                 # a str subclass: is a str everywhere but from_py
    """A str that from_py makes a symbol atom (a list of them, a symbol
    vector); a plain str is a char vector. to_py gives symbols as str
    (bytes where not UTF-8)."""
    __slots__ = ()                                                              # no instance dict, though a Sym is larger than a plain str
    def __repr__(self): return f"l.Sym({str.__repr__(self)})"                   # Show the symbol marker in repr
def _np():                                                                      # NumPy, imported on first use
    import numpy                                                                # ImportError if NumPy is not installed (the numpy extra)
    return numpy                                                                # the cached module after the first call
_ARROW = None                                                                   # the module _arrow, once its import has ended
def _types():                                                                   # pyarrow and L's Arrow types, imported on first use
    global _ARROW                                                               # looking an import up costs a microsecond each time
    if _ARROW is None:                                                          # also for a second thread that comes meanwhile
        from . import _arrow                                                    # it waits here until the types are complete
        _ARROW = _arrow                                                         # so nobody sees the module half done
    return _ARROW                                                               # pa and EXT
def _pa(): return _types().pa                                                   # pyarrow, with the l.* types registered
def _ext(name): return _types().EXT.get(name)                                   # guid, char, month, minute, second, time or datetime, else None
def _ctx(val):                                                                  # the Ctx that owns val; TypeError unless val is an l.Val
    if not isinstance(val, _Val):                                               # only an l.Val converts out
        raise TypeError(f"expected an l.Val, not {type(val).__name__}")         # plain TypeError, before any L call
    return val._ctx                                                             # a Ctx handle on val's context (the extension's Val._ctx)
def _text(raw): return raw.decode("utf-8", "surrogateescape")                   # Preserve invalid UTF-8 bytes as surrogates
def _name(raw):                                                                 # a symbol's bytes as str, or the bytes where they are not UTF-8
    try:                                                                        # most names are UTF-8
        return raw.decode("utf-8")                                              # decoded: the name as str
    except UnicodeDecodeError: return raw                                       # Keep non-UTF-8 names as bytes for the return trip
_UNBOX = {_T.GUID: lambda raw: _uuid.UUID(bytes=raw), _T.CHAR: _text,           # atom types l_unbox gives as bytes: their Python form
          _T.SYM: _name}                                                        # a symbol is str (bytes where not UTF-8)
def _move(x, dtype, off=0, mul=1, div=1):                                       # integer lanes rescaled and shifted, with L's specials kept
    """Integer lanes x as dtype, x // div * mul + off. Null, 0W and -0W map
    to dtype's own; a value past dtype's range stops within mul of 0W or
    -0W, never on null (what comes in goes through _exact first)."""
    np = _np()                                                                  # loaded already: x is an array
    s, d = np.iinfo(x.dtype), np.iinfo(dtype)                                   # source and target integer ranges
    lo = max(s.min, -((off - d.min - 1) // mul * div))                          # the smallest x whose result is above d.min (null)
    hi = min(s.max, (d.max - off) // mul * div)                                 # the largest x whose result fits d.max
    y = np.clip(x, lo, hi).astype(np.int64)                                     # a copy, saturated before scaling so nothing wraps
    if div != 1: y //= div                                                      # before the product, which may then use all 64 bits
    if mul != 1: y *= mul                                                       # Scale the clipped copy in place
    y = (y + off).astype(dtype)                                                 # shift the epoch and narrow to the target width
    for a, b in ((s.min, d.min), (s.min + 1, d.min + 1), (s.max, d.max)):       # null, -0W and 0W in the source
        np.copyto(y, b, where=x == a)                                           # become the target's null, -0W and 0W exactly
    return y                                                                    # the caller's array
def _unfit(value, typ, where=""):                                               # the refusal of one date or time, for arrays and scalars
    return ValueError(f"{value}{where} is no L {_T(typ).name.lower()}, which "  # the value as the caller wrote it, and its place
                      f"holds {_RANGE[typ]}: convert it or send null")          # the limit, and the two ways out
def _exact(x, typ, off, mul, div, unit):                                        # nothing, or a ValueError for the first lane that would change
    """Refuse integer lanes x that _move could not carry to typ unchanged:
    past its range, on one of its specials, or finer than its unit. unit is
    x's NumPy dtype, which spells the value in the error."""
    np = _np()                                                                  # for iinfo and the masks
    s, d = np.iinfo(x.dtype), np.iinfo(_LANE[typ])                              # the lanes' range, and L's
    lo = max(s.min, -((off - d.min - 2) // mul * div))                          # the lowest result may be the one above -0W
    hi = min(s.max, (d.max - 1 - off) // mul * div)                             # and the highest the one below 0W
    bad = (x < lo) | (x > hi)                                                   # past L's range, or on a lane that means infinity or null
    if div != 1: bad |= x % div != 0                                            # digits that L has no place for
    bad &= (x > s.min + 1) & (x != s.max)                                       # null and both ends pass in any unit: L's infinities go out as them
    if bad.any():                                                               # one is enough to refuse them all
        i = int(bad.argmax())                                                   # the first of them
        value = np.array(x[i], np.int64).view(unit)                             # the count as a date or a duration again
        raise _unfit(value, typ, f" at index {i}")                              # the table's converter adds the column's name
def _lanes(ctx, val, typ, n):                                                   # a vector's n lanes as a read-only NumPy array of _LANE[typ]
    """The vector's lanes as a read-only NumPy array: borrowed (Ctx.span,
    l_span: the array holds the Val alive) or, when the provider will not
    lend them, a copy (Ctx.read, l_read) that is the caller's."""
    try:                                                                        # borrow when the provider lends
        data = ctx.span(val, typ)                                               # l_span: a read-only view that holds val; TypeMismatch: wrong typ
    except _CopyRequired: data = ctx.read(val, 0, typ, n)                       # Decode stored lanes or copy lanes the provider cannot lend
    return _np().frombuffer(data, _LANE[typ])                                   # no further copy; read-only because both sources are
def _frozen(array):                                                             # marks an array read-only and returns it
    array.flags.writeable = False                                               # a borrowed span is L's memory: never writable through to_*
    return array                                                                # the same array, now read-only
def _days(x):                                                                   # datetime lanes (float days from 2000) to datetime64[ms]
    """datetime (float days from 2000) as datetime64[ms], rounded. A finite
    day past the int64 ms range is NaT (null) above it and stops near
    int64's smallest ms below it; NaN is NaT, 0w and -0w the limits."""
    np = _np()                                                                  # not a module-level import: import l works without NumPy
    lo, hi = np.iinfo(np.int64).min + 1, np.iinfo(np.int64).max                 # int64's smallest and largest non-NaT values
    with np.errstate(invalid="ignore"):                                         # NaN and inf compare and cast quietly here
        ms = np.nan_to_num(np.rint(x * 86_400_000.0), nan=0.0)                  # days to whole ms; NaN to 0 for now
        y = np.clip(ms, lo - _MS, hi - _MS).astype(np.int64) + _MS              # clip, 2000 to 1970; past int64's top a finite lane wraps to NaT
    y[np.isnan(x)], y[x == np.inf], y[x == -np.inf] = lo - 1, hi, lo            # null is NaT; 0w and -0w the int64 limits
    return y.view("M8[ms]")                                                     # a new array, the caller's
def _temporal(x, typ):                                                          # temporal lanes x of L type typ as NumPy datetime64/timedelta64
    dtype, off = _TIMES[typ]                                                    # the NumPy dtype and the epoch shift
    if off is None: return _days(x)                                             # Convert fractional days to milliseconds
    if off == 0 and x.dtype.itemsize == 8: return x.view(dtype)                 # Timespans already count nanoseconds
    return _move(x, _np().int64, off).view(dtype)                               # an int64 copy, shifted for month and date; specials kept
def _numpy(ctx, val, meta):                                                     # a vector as a read-only NumPy array; meta is Ctx.info(val)
    """A vector's NumPy array (to_numpy's rules)."""
    np, typ = _np(), meta.type                                                  # NumPy and the vector's type
    if typ == _T.SYM: return _frozen(np.array(_native._syms(val), dtype=object))# Keep each symbol as str or raw bytes
    if typ == _T.ENUM:                                                          # an enum: each int32 code looked up in its symbol domain
        domain, codes = ctx.parts(val)                                          # l_parts: (domain, int32 codes), owned; TypeMismatch: no domain
        names = np.array(_native._syms(domain) + [""], dtype=object)            # the domain's names, then "" for a null code
        codes = _lanes(ctx, codes, _T.I32, meta.len)                            # the codes, borrowed or read
        return _frozen(names[np.where(codes < 0, -1, codes)])                   # each code's name; a null (negative) code takes the final ""
    x = _lanes(ctx, val, typ, meta.len)                                         # the lanes, borrowed or read
    if typ == _T.GUID:                                                          # GUID: each 16-byte lane becomes a uuid.UUID
        x = np.array([_uuid.UUID(bytes=b.tobytes()) for b in x], dtype=object)  # one uuid.UUID per lane, a copy
    elif typ in _TIMES: x = _temporal(x, typ)                                   # Timespans share storage, other temporal types need a copy
    return _frozen(x)                                                           # read-only, borrowed or the caller's copy
def _datetime(x):                                                               # temporal NumPy array as a list of Python objects
    """datetime64/timedelta64 lanes as datetime, date and timedelta (NaT is
    None; values past their range stay integers, as NumPy gives them). ns
    lanes floor to us as integers: NumPy's own cast overflows on -0W."""
    np = _np()                                                                  # the NumPy module, for datetime_data and the views below
    if np.datetime_data(x.dtype)[0] == "ns":                                    # Python's types stop at microseconds
        y = x.view(np.int64)                                                    # the ns counts, no copy
        x = np.where(np.isnat(x), y, y // 1000).view(x.dtype.kind + "8[us]")    # floor to us, NaT kept; M8[us] or m8[us]
    return x.tolist()                                                           # NumPy's own conversion to datetime, date, timedelta or int
def _atom(ctx, val, typ, as_datetime):                                          # an atom of type typ as a Python scalar
    if typ == _T.ENUM: return val                                               # No atom reader resolves an enum code to its symbol
    if typ not in _LANE and typ != _T.SYM: return None                          # Map the generic null to None
    raw = ctx.unbox(val, typ)                                                   # l_unbox: bool, int, float or bytes, a copy
    if typ in _UNBOX: return _UNBOX[typ](raw)                                   # Decode GUID, char and symbol bytes
    if typ not in _TIMES: return raw                                            # Numeric and boolean scalars already have Python types
    x = _temporal(_np().array([raw], _LANE[typ]), typ)                          # a one-lane array through the vector path
    return _datetime(x)[0] if as_datetime else x[0]                             # datetime/date/timedelta, or a NumPy scalar
def _items(ctx, val, as_datetime):                                              # a sequence's items as a Python list (a dict's keys or values)
    meta = ctx.info(val)                                                        # l_info: kind, type and length
    if meta.kind == _K.TABLE:                                                   # a table is the sequence of its rows
        columns = _columns(ctx, val, lambda c, v: _items(c, v, as_datetime))    # {name: the column's items}
        return [dict(zip(columns, row)) for row in zip(*columns.values())]      # each row as {name: item}
    if meta.kind == _K.KEYED:                                                   # rows as well, in two halves
        halves = [_items(ctx, part, as_datetime) for part in ctx.parts(val)]    # the key's rows, then the others'
        return [{**key, **row} for key, row in zip(*halves)]                    # joined to one row each
    if meta.kind == _K.LIST and (read := _native._list(ctx, val)):              # l_read of the whole list: strings, names and numbers
        items, left = read                                                      # left: the places of the others, which hold None
        for i in left:                                                          # times, arrays, GUIDs and what nests
            items[i] = to_py(ctx.item(val, i), datetime=as_datetime)            # l_item: an owned Val, converted
        return items                                                            # every None that stood for an item is gone
    if meta.kind == _K.LIST or meta.kind == _K.VECTOR and meta.type == _T.CHAR: # a list on disk, or a char vector taken char by char
        return [to_py(ctx.item(val, i), datetime=as_datetime)                   # l_item: each element as an owned Val, converted
                for i in range(meta.len)]                                       # every element in order, one l_item call each
    if meta.kind != _K.VECTOR:                                                  # a dictionary as one side of another
        raise TypeError("a dictionary of a dictionary has no Python form")      # its keys would be lost without a word
    x = to_py(val, datetime=as_datetime)                                        # a vector in one piece
    if isinstance(x, list): return x                                            # Skip vector unpacking for results already in Python form
    return list(x) if x.dtype.kind in "Mm" else x.tolist()                      # temporals stay NumPy scalars; numbers become Python scalars
def _key(item):                                                                 # a dictionary's key as something Python can hash
    return tuple(item.values()) if isinstance(item, dict) else item             # a row of a key table: its values, in column order
def _converter(format):                                                         # the to_* function a format name picks
    if format is None: return to_py                                             # Default to Python objects
    if format not in _FORMATS:                                                  # anything but the four names
        raise ValueError("format must be None, numpy, arrow, pandas or polars") # ValueError, before any L call
    return globals()["to_" + format]                                            # to_numpy, to_arrow, to_pandas or to_polars
def _query(conn, ctx, src, args, format):                                       # the body of Conn.query, which the extension calls as l._query
    """Conn.query: the conversion is chosen before the query runs (a bad
    format is ValueError, sent nothing); with args or an l.Val src it is
    Conn.call, each arg through from_py, else Conn.eval."""
    convert = _converter(format)                                                # ValueError for an unknown format, first
    if args or isinstance(src, _Val):                                           # a call: args given, or src is a function Val
        reply = conn.call(src, *(from_py(ctx, arg) for arg in args))            # l_call; the args are owned Vals of ctx
    else:                                                                       # source text with no arguments
        reply = conn.eval(src)                                                  # l_eval: runs the source; a failed query raises its l.Error
    return convert(reply)                                                       # to_py or to_<format> of the reply
def to_py(val, format=None, *, datetime=False):                                 # public: an L value as Python objects
    """An L value as Python objects (format names a frame library instead).

    Atoms become Python scalars: booleans bool, integers int, floats float,
    a GUID uuid.UUID, a char str, a symbol str (bytes where not UTF-8), and
    temporals NumPy datetime64/timedelta64 with L's epoch moved to 1970 and
    the unit of the type (datetime=True: datetime, date and timedelta, also
    for temporal vectors). Vectors become read-only NumPy arrays (to_numpy),
    borrowing L's lanes where the provider lends them; a char vector is a
    str, a symbol vector a list of str (bytes where not UTF-8), an enum
    vector a list of its symbols ("" for a null code) and a GUID vector a
    list of uuid.UUID; an enum atom stays a Val, since no call reads its
    symbol. The enum vector's symbols need an embedded context whose enum
    still has its symbol domain: on a client context, or once the domain is
    deleted, l_parts finds none and to_py raises l.TypeMismatch (so does a
    list, dict or table holding such a vector). A general list is a list, a
    dictionary a dict (where a table is its values, each is a row as a dict;
    where a table is its key, each is the tuple of a row's values), a table a
    dict of columns (of columns that share a name, which only L code can make,
    the last) and a keyed table a (keys, values) pair of such dicts. The
    generic null (an atom of type ANY) and a value of kind OTHER (a function
    and the like) are None. format "numpy", "arrow", "pandas" or "polars"
    returns to_<format>(val); any other format is ValueError, and val that
    is not an l.Val is TypeError.
    """
    if format is not None: return _converter(format)(val)                       # Validate the format before dispatch
    ctx = _ctx(val)                                                             # the context that reads val; TypeError for anything but an l.Val
    meta = ctx.info(val)                                                        # l_info: kind, type, attr, flags, len
    kind, typ = meta.kind, meta.type                                            # the two that pick the conversion
    if kind == _K.ATOM: return _atom(ctx, val, typ, datetime)                   # Unbox one scalar or keep an enum handle
    if kind == _K.VECTOR:                                                       # a vector: its lanes converted in bulk
        if typ == _T.CHAR:                                                      # a char vector is one str, not one str per char
            return _text(_lanes(ctx, val, typ, meta.len).tobytes())             # a str, copied out of the lanes
        if typ == _T.SYM: return _native._syms(val)                             # every name at once: str, or raw bytes where not UTF-8
        x = _numpy(ctx, val, meta)                                              # the NumPy array to_numpy gives
        if typ in (_T.ENUM, _T.GUID): return x.tolist()                         # Return Python names or UUIDs
        return _datetime(x) if datetime and x.dtype.kind in "Mm" else x         # temporals as Python objects on request; else the array
    if kind == _K.LIST: return _items(ctx, val, datetime)                       # Convert each item with its own type
    if kind == _K.DICT:                                                         # a dictionary, keys!values
        keys, values = ctx.parts(val)                                           # l_parts: (keys, values), both owned
        return dict(zip(map(_key, _items(ctx, keys, datetime)),                 # keys as Python objects, rows as tuples
                        _items(ctx, values, datetime)))                         # paired with the values
    if kind == _K.TABLE:                                                        # a table: a dict of columns
        return _columns(ctx, val, lambda c, v: to_py(v, datetime=datetime))     # {name: column as to_py gives it}
    if kind == _K.KEYED:                                                        # a key table and a value table
        return tuple(to_py(part, datetime=datetime) for part in ctx.parts(val)) # l_parts: (keys, values), each a dict of columns
    return None                                                                 # kind OTHER (a function and the like): no Python form, so None
def _columns(ctx, val, convert):                                                # a table as {column name: convert(ctx, column)}
    names, columns = ctx.parts(val)                                             # l_parts: (names, columns), both owned
    return {name: convert(ctx, ctx.item(columns, i))                            # l_item: each column as an owned Val
            for i, name in enumerate(_native._syms(names))}                     # names from the symbol vector, in table order
def to_numpy(val):                                                              # public: an L value as NumPy arrays
    """A vector as a read-only NumPy array (the module's type table), with
    no copy where the lanes are borrowable and NumPy holds them as they are
    (bool, byte, the integers, floats, char, timespan), the array then
    keeping the value alive; a table as a dict of its columns' to_numpy (a
    general-list column as to_py gives it); a keyed table as a (keys,
    values) pair of dicts; anything else as to_py. An enum vector
    is an object array of its symbols on an embedded context whose enum has
    its symbol domain; on a client context, or once the domain is deleted,
    it raises l.TypeMismatch. TypeError if val is not an l.Val."""
    ctx = _ctx(val)                                                             # rejects a Python object before any L call
    meta = ctx.info(val)                                                        # l_info: the kind picks array, table or to_py
    if meta.kind == _K.VECTOR: return _numpy(ctx, val, meta)                    # Borrow contiguous lanes when available
    if meta.kind == _K.TABLE:                                                   # a dict of arrays
        return _columns(ctx, val, lambda c, v: to_numpy(v))                     # each column through to_numpy
    if meta.kind == _K.KEYED:                                                   # a keyed table: a (keys, values) pair of dicts of arrays
        return tuple(to_numpy(part) for part in ctx.parts(val))                 # l_parts: (key table, value table)
    return to_py(val)                                                           # atoms, lists, dicts and OTHER as to_py
def _arrow_vector(ctx, val):                                                    # one table column or vector as a pyarrow Array
    pa, np = _pa(), _np()                                                       # pyarrow (with the l.* types) and NumPy
    meta = ctx.info(val)                                                        # l_info: kind, type, flags (NO_NULLS) and length
    typ = meta.type                                                             # the lane type, a plain int: l.Type(typ) names it
    if meta.kind == _K.TABLE:                                                   # a table as a column, or as a list's cell
        columns = _columns(ctx, val, _arrow_vector)                             # its columns, nulls included
        return pa.StructArray.from_arrays(list(columns.values()), list(columns))# one struct for each row
    if meta.kind not in (_K.VECTOR, _K.LIST):                                   # a keyed table or a function, as a column or a cell
        raise TypeError("only vectors, lists, tables and dictionaries have an " # Arrow would lose which columns are keys
                        "Arrow form inside of a table: unkey a keyed table")    # 0! in L
    if meta.kind != _K.VECTOR:                                                  # a general list: a list column, or strings
        return _arrow_items(ctx, [ctx.item(val, i) for i in range(meta.len)])   # l_item: each item as an owned Val
    if typ == _T.SYM: return _native._sym_arrow(val)                            # Empty names become null, invalid UTF-8 selects large_binary
    if typ == _T.ENUM:                                                          # an enum: an Arrow dictionary of its domain's names
        domain, codes = ctx.parts(val)                                          # l_parts: (domain, codes), owned; TypeMismatch: no symbol domain
        return pa.DictionaryArray.from_arrays(_arrow_vector(ctx, codes),        # indices: the int32 codes, null where null
                                              _native._sym_arrow(domain))       # dictionary: the domain's names
    x = _lanes(ctx, val, typ, meta.len)                                         # the lanes, borrowed or read
    if typ in (_T.BOOL, _T.BYTE, _T.CHAR) or meta.flags & _MF.NO_NULLS:         # no null lane, or L knows there is no null: no scan
        nulls = None                                                            # no validity bitmap: every lane is valid
    elif typ == _T.GUID: nulls = ~x.view("u1").reshape(-1, 16).any(axis=1)      # Only an all-zero GUID is null
    elif typ in (_T.F32, _T.F64, _T.DATETIME): nulls = np.isnan(x)              # Every NaN counts as null
    else:                                                                       # integer lanes: the smallest value is null
        nulls = x == np.iinfo(x.dtype).min                                      # e.g. INT32_MIN
    if nulls is not None and not nulls.any(): nulls = None                      # Omit the validity bitmap when all lanes are valid
    if typ in (_T.TIMESTAMP, _T.DATE): x = _move(x, x.dtype, _TIMES[typ][1])    # Shift the epoch and preserve null and infinity codes
    if typ == _T.GUID:                                                          # fixed_size_binary(16) over the lanes
        bits = None if nulls is None else pa.py_buffer(                         # a validity bitmap only when there are nulls
            np.packbits(~nulls, bitorder="little"))                             # Arrow's LSB-first bit order, 1 for valid
        storage = pa.Array.from_buffers(pa.binary(16), len(x),                  # no copy of the lanes: Arrow's buffer is x
                                        [bits, pa.py_buffer(x)])                # which holds the Val alive when borrowed
    else:                                                                       # every other type
        storage = pa.array(x.view("u1") if typ == _T.CHAR else x, mask=nulls)   # char as uint8; numbers wrap x, no copy; booleans pack to bits
    view = {_T.TIMESTAMP: pa.timestamp("ns"), _T.DATE: pa.date32(),             # Arrow types with L's lanes after the shift
            _T.TIMESPAN: pa.duration("ns")}.get(typ)                            # timespan needs no shift
    if view is not None: return storage.view(view)                              # Retype the same Arrow buffers
    ext = _ext(_T(typ).name.lower())                                            # an l.* type: guid, char, month, datetime, minute, second, time
    return pa.ExtensionArray.from_storage(ext, storage) if ext else storage     # wrapped, or plain for bool, byte, integers, floats
def _differ(names, others):                                                     # the refusal of rows or tables that do not match
    return TypeError(f"{list(names)} and {list(others)} in one column have no " # both sides, as they are named
                     "Arrow form: give all its tables or dictionaries the same "# Arrow has one struct for a column
                     "columns")                                                 # a null of the caller's own keeps the row
def _fitted(a, typ):                                                            # an Arrow array as typ, which holds its type
    """a with the fields of typ, in their order, at any depth. Arrow's cast
    takes neither another order nor a struct without fields (an empty
    dictionary), and it fills a missing field with nulls: a TypeError here."""
    pa, kind = _pa(), a.type                                                    # its own type
    if kind == typ: return a                                                    # no copy
    if kind == pa.null(): return pa.nulls(len(a), typ)                          # an empty list has Arrow's null type
    if pa.types.is_struct(kind):                                                # rows of a table or dictionaries
        names = [f.name for f in kind]                                          # in an order of their own
        if names and set(names) != {f.name for f in typ}:                       # before nulls that nobody wrote fill the gaps
            raise _differ(names, [f.name for f in typ])                         # tables of different columns are no wider table
        inner = [_fitted(a.field(f.name), f.type) if names                      # by name, so the order is that of typ
                 else pa.nulls(len(a), f.type) for f in typ]                    # an empty dictionary has every field null
    elif pa.types.is_list(kind): inner = [_fitted(a.values, typ.value_type)]    # the items of all cells
    else: return a.cast(typ)                                                    # inexact is ArrowInvalid
    own = a.buffers()[:1 + pa.types.is_list(kind)]                              # which rows are null, and where each cell begins
    return pa.Array.from_buffers(typ, len(a), own, children=inner)              # no copy of them
def _arrow_join(arrays):                                                        # several Arrow arrays as one
    """The arrays one after the other, widened to one type: int32 and int64
    make int64, and null gives way to any. ArrowTypeError if none holds all."""
    pa, kinds = _pa(), []                                                       # the types, each once (an extension type has no hash)
    for a in arrays:                                                            # nearly always all of one type
        if a.type not in kinds: kinds.append(a.type)                            # in the order of the rows
    typ = pa.unify_schemas([pa.schema([("", kind)]) for kind in kinds],         # Arrow's own rule for the type that holds all
                           promote_options="permissive").field(0).type          # null included
    return pa.concat_arrays([_fitted(a, typ) for a in arrays])                  # the one type in every part
def _arrow_rows(ctx, rows):                                                     # dictionaries as one StructArray
    """A struct for each dictionary, its keys the names of the fields. Those
    of an empty dictionary are all null; other rows need the same keys."""
    pa, fields = _pa(), {}                                                      # name: one item for each row, or None
    for i, row in enumerate(rows):                                              # gather first: each field is built once
        keys, values = ctx.parts(row)                                           # l_parts: (keys, values), both owned
        meta = ctx.info(keys)                                                   # how many, and whether they are names
        if not meta.len: continue                                               # an empty list of keys has no type
        if meta.type != _T.SYM or ctx.info(values).kind == _K.TABLE:            # numbers or tables on one side
            raise TypeError("only a dictionary from symbols to a list has an "  # Arrow's fields have names
                            "Arrow form: send its keys and values as columns")  # which keeps both sides
        names = _native._syms(keys)                                             # in any order
        if not fields: fields = {n: [None] * len(rows) for n in names}          # the first row with keys names the fields
        if fields.keys() != set(names): raise _differ(names, fields)            # nulls that nobody wrote would fill the gaps
        for j, name in enumerate(names): fields[name][i] = ctx.item(values, j)  # l_item: the value, with its own type
    arrays = [_arrow_items(ctx, items) for items in fields.values()]            # each field as a column
    typ = pa.struct([(n, a.type) for n, a in zip(fields, arrays)])              # in the order in which the names came
    return pa.Array.from_buffers(typ, len(rows), [None], children=arrays)       # from_arrays has no row count if there is no field
def _arrow_lists(ctx, cells, lists):                                            # vectors, tables and lists as one ListArray
    """A list for each cell, the general lists behind the others: a ListArray
    over one array of all their items."""
    pa, arrays = _pa(), [_arrow_vector(ctx, cell) for cell in cells]            # converted as columns are, or refused
    items = [[ctx.item(val, i) for i in range(ctx.info(val).len)]               # l_item: the items of each general list
             for val in lists]                                                  # all of them, before one is converted
    ends = _np().cumsum([0, *map(len, arrays), *map(len, items)])               # where each cell begins, and the end
    if lists: arrays.append(_arrow_items(ctx, [i for x in items for i in x]))   # the lists' items as one column
    return pa.ListArray.from_arrays(pa.array(ends, pa.int32()),                 # ArrowInvalid past 2**31 - 1 items
                                    _arrow_join(arrays))                        # the one array that all cells share
def _form(ctx, val):                                                            # which items of a list _arrow_items builds together
    if val is None: return None                                                 # a key that this row lacks
    meta = ctx.info(val)                                                        # l_info: the facts that decide between the forms
    kind, typ = meta.kind, meta.type                                            # its shape, and the type of its lanes
    if kind == _K.ATOM and typ != _T.ENUM:                                      # a single value
        return typ if typ in _LANE or typ == _T.SYM else None                   # by its type, so that a time stays a time
    if kind == _K.VECTOR and typ == _T.CHAR: return "text"                      # a str
    return {_K.OTHER: None, _K.DICT: "row", _K.LIST: "list"}.get(kind, "cell")  # a function is None, as in to_py
def _arrow_items(ctx, vals):                                                    # the items of a general list as a pyarrow Array
    """One row for each of vals. Single values are a column of them,
    dictionaries one of structs, char vectors strings; vectors, tables and
    lists are a list column. The items of one form are built together."""
    pa, np, forms = _pa(), _np(), {}                                            # form: the places of its items
    for i, val in enumerate(vals):                                              # l_info for each, and nothing is converted
        forms.setdefault(_form(ctx, val), []).append(i)                         # nearly always all of one form
    if _T.CHAR in forms and ("text" in forms or _T.SYM in forms):               # a char beside text or names
        forms["text"] = forms.get("text", []) + forms.pop(_T.CHAR)              # is text of one letter
    cells, lists = forms.pop("cell", []), forms.pop("list", [])                 # the items with items of their own
    arrays = []                                                                 # one for each form
    for form, places in forms.items():                                          # the single values
        some = [vals[i] for i in places]                                        # of this form
        arrays.append(pa.nulls(len(some)) if form is None else                  # no value: Arrow's null
                      pa.array([to_py(v) for v in some]) if form == "text" else # Arrow's string
                      _arrow_rows(ctx, some) if form == "row" else              # a struct for each
                      _arrow_vector(ctx, ctx.array(form, [ctx.unbox(v, form)    # one vector, so that
                                                          for v in some])))     # one rule says what null is
    if cells or lists:                                                          # a list column
        if any(a.null_count < len(a) for a in arrays):                          # a number or a text next to a vector
            raise pa.ArrowInvalid("a list of vectors beside single values or "  # ValueError
                                  "text has no Arrow form: make all vectors")   # enlist does it
        arrays = [pa.nulls(len(a)) for a in arrays]                             # a null among vectors is a null cell of any type
        arrays.append(_arrow_lists(ctx, [vals[i] for i in cells],               # vectors and tables
                                   [vals[i] for i in lists]))                   # then the general lists
    order = [i for places in (*forms.values(), cells, lists) for i in places]   # the place of each row of arrays
    out = _arrow_join(arrays) if arrays else pa.nulls(0)                        # an empty list has no type
    return out if order == sorted(order) else out.take(np.argsort(order))       # each row back in its place
def _with_keys(table, count):                                                   # for from_arrow and to_pandas
    """table, whose schema metadata names its first count columns as keys."""
    names = _json.dumps(table.column_names[:count])                             # names, as a later select or drop keeps the metadata
    return table.replace_schema_metadata({b"l.keys": names.encode()})           # anything else there goes, pandas' own too
def _keys(schema):                                                              # how many of the first columns are keys
    """0 unless the key columns still come first, in their order."""
    keys = _json.loads((schema.metadata or {}).get(b"l.keys", b"0"))            # older files hold their count
    if isinstance(keys, int): return keys                                       # there nothing tells whether columns moved
    if not isinstance(keys, list): return 0                                     # not ours
    return len(keys) if schema.names[:len(keys)] == keys else 0                 # a key that is gone makes a plain table
def to_arrow(val):                                                              # public: an L value as pyarrow objects
    """A vector as a pyarrow Array, a table as a Table (a keyed table's key
    columns first, their names in the schema metadata as b"l.keys"), by the
    module's type table. The data buffer is L's lanes, with no copy, where
    they are borrowable and Arrow's layout is L's (byte, the integers,
    floats, GUID, char, timespan and the l.* types), and holds the value
    alive; a null bitmap is built where the column has nulls. Of
    columns that share a name, which only L code can make, the last stays;
    a value column that so hides a key column takes its place as a key.
    Anything else is to_py.
    TypeError if val is not an l.Val."""
    ctx = _ctx(val)                                                             # the owner of val, whose calls read it
    meta = ctx.info(val)                                                        # l_info: the kind picks array, table or to_py
    if meta.kind == _K.VECTOR: return _arrow_vector(ctx, val)                   # Use the lane type to select the Arrow representation
    if meta.kind not in (_K.TABLE, _K.KEYED): return to_py(val)                 # Leave other shapes in their Python form
    pa = _pa()                                                                  # not needed by the shapes returned above, so imported only here
    parts = ctx.parts(val) if meta.kind == _K.KEYED else (val,)                 # l_parts: a keyed table's key and value tables
    columns, keys = {}, 0                                                       # name: Arrow array, keys first
    for part in parts:                                                          # one table, or the key table then the value table
        columns.update(_columns(ctx, part, _arrow_vector))                      # each column as an Arrow array
        keys = keys or len(columns)                                             # the columns of the first part
    table = pa.table(columns)                                                   # one Table over those arrays, no copy
    return _with_keys(table, keys) if meta.kind == _K.KEYED else table          # the caller's Table
def to_pandas(val):                                                             # public: an L value as pandas objects
    """A vector as a pandas Series, a table as a DataFrame (a keyed table
    indexed by its key columns), over to_arrow's arrays as pd.ArrowDtype
    columns, which hold them without a copy. Anything else is to_py.
    TypeError if val is not an l.Val."""
    import pandas as pd                                                         # ImportError if pandas is not installed
    out = to_arrow(val)                                                         # an Array, a Table, or to_py's result
    if not hasattr(out, "to_pandas"): return out                                # Pass through results without an Arrow conversion
    frame = out.to_pandas(types_mapper=pd.ArrowDtype)                           # a Series or DataFrame over the Arrow arrays
    keys = _keys(out.schema) if hasattr(out, "schema") else 0                   # a Table's; an Array has none
    return frame.set_index(list(frame.columns[:keys])) if keys else frame       # keys become the index
def to_polars(val):                                                             # public: an L value as Polars objects
    """A vector as a Polars Series, a table as a DataFrame (a keyed table's
    key columns first), from to_arrow without rechunking: Polars shares the
    data buffers but builds its own views for strings. The l.* types need
    Polars 2.0 or later, the polars extra's floor. Anything else is to_py.
    TypeError if val is not an l.Val."""
    import polars as pl                                                         # ImportError if Polars is not installed
    out = to_arrow(val)                                                         # an Array, a Table, or to_py's result
    if not hasattr(out, "to_pandas"): return out                                # Pass through results without an Arrow conversion
    return pl.from_arrow(out, rechunk=False)                                    # a Series or DataFrame; strings get Polars' own views
def _vector(ctx, typ, x, nulls=None):                                           # NumPy lanes in: one new owned Val
    """One L vector of typ from NumPy lanes x (l_array copies them; nulls, a
    bool mask, are first written as typ's null lanes in a copy of x, and a
    non-contiguous x is first made contiguous)."""
    np = _np()                                                                  # needed even without nulls, for the contiguity check below
    if nulls is not None and nulls.any():                                       # some lanes are null
        x = np.array(x)                                                         # a copy: the caller's array is never written
        if typ in (_T.F32, _T.F64, _T.DATETIME):                                # float lanes: null is L's own NaN bit pattern
            x.view(f"u{x.dtype.itemsize}")[nulls] = _NULL_BITS[x.itemsize]      # L's exact NaN pattern, not any NaN
        elif x.dtype.kind == "i": x[nulls] = np.iinfo(x.dtype).min              # Use the minimum signed integer as the null lane
        else:                                                                   # char and GUID lanes
            x.view("u1").reshape(len(x), -1)[nulls] = (                         # each null lane's bytes:
                ord(" ") if typ == _T.CHAR else 0)                              # a space for char, zeros for GUID
    x = np.ascontiguousarray(x)                                                 # l_array takes C-contiguous lanes
    return ctx.array(typ, x.view(np.uint8) if x.dtype.kind in "SV" else x)      # l_array: one copy, an owned Val; V16 and S1 lanes go as bytes
def _scale(unit):                                                               # a time unit's ratio to nanoseconds
    """(mul, div) taking a NumPy or Arrow unit to nanoseconds, or TypeError."""
    div = {"ps": 10**3, "fs": 10**6, "as": 10**9}.get(unit)                     # finer than ns: how many of the unit make one ns; else None
    if div is None and unit not in _UNIT_NS:                                    # Y, M or no unit: no fixed span in ns
        raise TypeError(f"no L vector for NumPy unit {unit}")                   # TypeError: Y and M vary in length; generic has no unit
    return _UNIT_NS.get(unit, 1), div or 1                                      # (ns per unit, units per ns); one of the two is 1
def _times(ctx, x, nulls=None, unit=None, kind=None):                           # temporal lanes in: one new owned Val
    """datetime64/timedelta64 (or Arrow) integer lanes x, in unit, to the L
    temporal their kind and unit pick (Y is month, W date); kind is "M" (a
    point), "m" (a NumPy duration), "d" (an Arrow duration) or "t" (an
    Arrow time of day). Every value arrives exactly or is a ValueError."""
    np, count = _np(), 1                                                        # the caller's lanes are NumPy's already, so this import is cached
    if unit is None:                                                            # a NumPy array: its dtype names kind and unit
        unit, count = np.datetime_data(x.dtype)                                 # e.g. ("D", 1) for datetime64[D]
        kind, x = x.dtype.kind, x.view(np.int64)                                # "M" or "m"; the counts, no copy
    if nulls is not None and nulls.any():                                       # lanes under a null may hold anything
        x = np.where(nulls, np.iinfo(x.dtype).min, x)                           # NaT there, which _move makes L's null
    if (kind, unit) in _I32_TIMES:                                              # month, date, minute, second or time: an int32 L type
        typ, off, mul = _I32_TIMES[kind, unit]                                  # 1970 to 2000 where there is an epoch
        div = 1                                                                 # none of these units is finer than L's
    else:                                                                       # any other unit: the ns types
        typ, off = ((_T.TIMESTAMP, -_NS) if kind == "M"                         # a point in time, from 2000
                    else (_T.TIMESPAN, 0))                                      # a duration, or the time since midnight
        mul, div = _scale(unit)                                                 # to ns; TypeError for Y/M durations
    g = _math.gcd(mul * count, div)                                             # reduced, so that div says which lanes are too fine
    mul, div = mul * count // g, div // g                                       # count: NumPy's datetime64[7D] and the like
    spelt = "M" if kind == "M" else "m"                                         # NumPy has one dtype for every duration
    _exact(x, typ, off, mul, div, f"{spelt}8[{count}{unit}]")                   # ValueError before anything is made
    return _vector(ctx, typ, _move(x, _LANE[typ], off, mul, div))               # l_array: an owned Val, its nulls written by _move
def _table(ctx, columns, convert, keys=0):                                      # (name, column) pairs in: one new owned table
    """An L table of ctx from pairs of a name and a column, each through
    convert, the first keys of them its key. A refused column is named."""
    fields = []                                                                 # (name, Val), in table order
    for name, column in columns:                                                # l_array copies each in turn
        try: fields.append((name, convert(ctx, column)))                        # from_py, from_numpy or _arrow_in
        except (TypeError, ValueError) as error:                                # L's own errors and Arrow's are among them
            if type(error) not in (TypeError, ValueError): raise                # those carry a status, or say it their way
            raise type(error)(f"column {name!r}: {error}") from None            # the same class, now with the place
    return ctx.table(fields, keys)                                              # l_table: owned, holding its columns
def from_numpy(ctx, obj):                                                       # public: NumPy arrays as an L vector or table
    """A one-dimensional NumPy array (a masked array's mask as nulls) as an
    L vector of ctx by the module's type table (l_array copies the lanes,
    after a copy that rewrites them where needed); a dict of arrays as a
    table. Other integer widths widen (int8 to short, uint8 with a
    null to short, uint16 to int, uint32 and uint64 to long; a uint64 past
    2**63-1 raises ValueError), float16 is real, S1 is char, other bytes
    and str arrays and object arrays of str or bytes are symbols (which L
    keeps for the life of the process), an object array of uuid.UUID is GUIDs,
    any other object array a general list (its items through from_py),
    datetime64 is timestamp (units Y and M: month; W and D: date) and
    timedelta64 is timespan (m: minute, s: second, ms: time, all of 32 bits:
    cast long durations to timedelta64[ns]); a date or time outside the type's
    range or finer than a nanosecond is ValueError, a unit with no fixed span
    TypeError. A masked item of an object array is
    None: the empty symbol among names (or if all are None), else TypeError. A
    null boolean or an array that is not one-dimensional raises ValueError,
    another dtype TypeError."""
    np = _np()                                                                  # ImportError here, before obj is looked at
    if isinstance(obj, dict):                                                   # {name: array} is a table
        return _table(ctx, obj.items(), from_numpy)                             # one column for each array, in dict order
    nulls = None                                                                # no mask unless a masked array gives one
    if isinstance(obj, np.ma.MaskedArray):                                      # masked lanes are null
        nulls, obj = np.ma.getmaskarray(obj), obj.data                          # a full bool mask and the data under it
    x = np.asarray(obj)                                                         # any array-like, without a copy where possible
    if x.ndim != 1: raise ValueError("expected a one-dimensional array")        # Each input column must be flat
    kind, size = x.dtype.kind, x.dtype.itemsize                                 # the dtype's kind letter and byte width, e.g. ("i", 4)
    if x.dtype.byteorder not in "=|": x = x.astype(x.dtype.newbyteorder("="))   # L reads lanes in native byte order
    if kind == "b":                                                             # a bool array becomes an L boolean vector
        if nulls is not None and nulls.any():                                   # L booleans have no null
            raise ValueError("L boolean columns cannot hold null")              # ValueError: send int8 (a short vector) to keep the nulls
        return _vector(ctx, _T.BOOL, x.view(np.uint8) != 0)                     # canonical 0/1 lanes
    if kind == "u" and size == 1 and (nulls is None or not nulls.any()):        # uint8 with no nulls
        return _vector(ctx, _T.BYTE, x)                                         # byte (byte has no null lane)
    if kind in "iuf":                                                           # integers and floats
        if kind == "u" and size == 8 and (x > np.iinfo(np.int64).max).any():    # a uint64 L's long cannot hold
            raise ValueError("uint64 lane outside L range")                     # ValueError: above 2**63-1; L's widest integer is int64
        wide = min(8, max(2, size * (2 if kind == "u" else 1)))                 # integers: unsigned doubles, short to long; unused for a float
        typ = ((_T.F64 if size >= 8 else _T.F32) if kind == "f"                 # floats: float, or real below 8 bytes
               else {2: _T.I16, 4: _T.I32, 8: _T.I64}[wide])                    # integers: short, int or long
        return _vector(ctx, typ, x.astype(_LANE[typ], copy=False), nulls)       # a converted copy only when the dtype differs (uint64 too)
    if kind in "Mm": return _times(ctx, x, nulls)                               # Interpret datetime and duration units separately
    if kind == "S" and size == 1: return _vector(ctx, _T.CHAR, x, nulls)        # One byte per character, with space for null
    if kind in "SUO":                                                           # other bytes, str, and object arrays
        items = x.tolist()                                                      # the elements as Python objects (str, bytes, UUID, ...)
        if nulls is not None:                                                   # a masked array: its masked items
            items = [None if n else i for i, n in zip(items, nulls)]            # become None: the empty symbol among names, else TypeError
        if items and all(isinstance(i, _uuid.UUID) for i in items):             # a non-empty array of UUIDs
            return ctx.array(_T.GUID, items)                                    # l_array of GUIDs: an owned Val
        if all(i is None or isinstance(i, (str, bytes)) for i in items):        # names (or empty)
            return ctx.array(_T.SYM, [b"" if i is None else i for i in items])  # l_array of symbols; None is the empty symbol
        return ctx.list([from_py(ctx, i) for i in items])                       # l_list: a general list; TypeError if an item has no L value
    raise TypeError(f"no L vector for NumPy dtype {x.dtype}")                   # complex, void and the rest
def _binary(typ):                                                               # whether an Arrow type is bytes of any length
    from pyarrow import types as t                                              # loaded: typ is one of its types
    return t.is_binary(typ) or t.is_large_binary(typ) or t.is_binary_view(typ)  # the three layouts of it
def _fields(array):                                                             # a StructArray as (name, column) pairs
    if array.null_count:                                                        # a row that is null as a whole
        raise ValueError("a null struct has no L value: send a struct of nulls")# L has no null among its rows
    return zip(array.type.names, array.flatten())                               # the slice's part of each field
def _rows(ctx, fields, n):                                                      # n rows of (name, column) pairs, each a dictionary
    keys = ctx.array(_T.SYM, [name for name, _ in fields])                      # one vector of names for all rows
    columns = [_arrow_in(ctx, c) for _, c in fields]                            # each as a column, so that types and nulls are L's
    metas = {(m.kind, m.type) for m in map(ctx.info, columns)}                  # the columns' shapes and types
    kind, typ = metas.pop() if len(metas) == 1 else (None, None)                # one for all, or none
    def values(i):                                                              # the values of row i, one from each column
        items = [ctx.item(c, i) for c in columns]                               # l_item: one owned Val for each
        if kind != _K.VECTOR or typ == _T.ENUM: return ctx.list(items)          # different types: a general list
        return ctx.array(typ, [ctx.unbox(item, typ) for item in items])         # of one type: the vector that L itself makes
    return ctx.list([ctx.dict(keys, values(i)) for i in range(n)])              # in order; without a field each is empty
def _arrow_in(ctx, array):                                                      # one Arrow column in: one new owned Val
    """One L value from a pyarrow Array or ChunkedArray: a vector, or for
    a type with no case here whatever from_py makes of its items."""
    pa, np = _pa(), _np()                                                       # pyarrow (with the l.* types) and NumPy, both on first use
    if isinstance(array, pa.ChunkedArray):                                      # a column in pieces
        array = (array.chunk(0) if array.num_chunks == 1                        # one chunk: itself, no copy
                 else array.combine_chunks())                                   # else one array, a copy
    typ = array.type                                                            # the column's Arrow DataType, which picks the conversion below
    name = getattr(typ, "extension_name", None)                                 # "l.month", "arrow.uuid", ... or None
    if name is not None:                                                        # an extension type: read its storage
        array = array.storage                                                   # the plain array underneath
        own = _ext("guid" if name == "arrow.uuid" else name[2:]                 # Arrow's UUID and L's GUID are the same 16 bytes
                   if name.startswith("l.") else None)                          # None: another library's type, read as its storage
        if own and own.extension_name == "l.guid" and _binary(array.type):      # Polars has no fixed width: it stores binary
            array = array.cast(own.storage_type)                                # ArrowInvalid unless every item has 16 bytes
        if name == "pandas.period":                                             # its storage counts units of its frequency
            raise TypeError("no L value for a pandas period: send its "         # the bare numbers would say nothing
                            "to_timestamp()")                                   # the start of each period
        if own and array.type != own.storage_type:                              # a file may put any lanes under the name
            raise TypeError(f"an Arrow {name} column is {own.storage_type}, "   # what L's lanes of the type are
                            f"not {array.type}: write it again with that type") # read as they lie, they would be other values
        typ = array.type                                                        # the lanes' type, which picks the conversion from here on
    nulls = (array.is_null().to_numpy(zero_copy_only=False)                     # a bool mask of Arrow's nulls
             if array.null_count else None)                                     # only when there are any
    def lanes(dtype):                                                           # the array's data buffer as NumPy lanes, no copy
        dtype = np.dtype(dtype)                                                 # a dtype object, for itemsize
        return np.frombuffer(array.buffers()[1], dtype, len(array),             # the values buffer (buffer 0 is validity)
                             array.offset * dtype.itemsize)                     # from the slice's offset
    t = pa.types                                                                # pyarrow.types: the is_* predicates that test typ
    if name in ("l.char", "l.month", "l.minute", "l.second", "l.time",          # L's own lanes, stored as they are
                "l.datetime"):                                                  # including datetime's float days
        lt = _T[name[2:].upper()]                                               # "l.month" is Type.MONTH
        return _vector(ctx, lt, lanes(_LANE[lt]), nulls)                        # l_array: one copy; Arrow nulls as L's null lanes
    if t.is_boolean(typ):                                                       # bit-packed booleans
        if nulls is not None:                                                   # L booleans have no null
            raise ValueError("L boolean columns cannot hold null")              # ValueError: cast to int8 (a short vector) to keep the nulls
        return _vector(ctx, _T.BOOL, array.to_numpy(zero_copy_only=False))      # unpacked to bytes, then l_array
    if t.is_fixed_size_binary(typ) and typ.byte_width == 16:                    # 16-byte values
        return _vector(ctx, _T.GUID, lanes("V16"), nulls)                       # GUIDs; null is the zero GUID
    if t.is_dictionary(typ):                                                    # a dictionary (categorical) column
        return _arrow_in(ctx, array.dictionary_decode())                        # each row's value, in the values' own type
    if str(typ).startswith("run_end_encoded"):                                  # each value once, with how far it goes
        rows = np.arange(array.offset, array.offset + len(array))               # of the whole array, as a slice shares it
        runs = np.searchsorted(array.run_ends.to_numpy(), rows, side="right")   # the run that holds each row
        values = array.values                                                   # each value once
        if t.is_string_view(values.type) or t.is_binary_view(values.type):      # Arrow cannot pick rows of a view
            values = values.cast(pa.large_binary())                             # the same bytes by offsets
        return _arrow_in(ctx, values.take(pa.array(runs)))                      # Arrow's own decoder knows fewer types
    if str(typ).startswith(("list", "large_list", "fixed_size_list")):          # a list column, by any layout of its cells
        if nulls is not None:                                                   # a cell that is no list, not even an empty one
            raise ValueError(f"null at index {int(nulls.argmax())} of a list "  # the first such row
                             "column has no L value: send an empty list")       # L has no null among its vectors
        struct = t.is_struct(typ.value_type) and typ.value_type.num_fields      # cells that are tables: L has none without a column
        return ctx.list([_table(ctx, _fields(cell.values), _arrow_in) if struct # each with its columns' own types
                         else _arrow_in(ctx, cell.values) for cell in array])   # l_list: a general list, each cell a column's value
    if t.is_struct(typ):                                                        # rows: a table can't be a column of l_table
        return _rows(ctx, list(_fields(array)), len(array))                     # a dictionary for each
    if t.is_map(typ):                                                           # a map: keys and items of one type each
        if nulls is not None: raise ValueError("a null map has no L value")     # send an empty one
        return ctx.list([ctx.dict(*(_arrow_in(ctx, side)                        # a dictionary, its keys in the order of the file
                                    for side in cell.values.flatten()))         # the two sides of the entries
                         for cell in array])                                    # l_dict: keys!values
    if t.is_string_view(typ) or t.is_binary_view(typ):                          # string_view and binary_view columns
        array = array.cast(pa.large_binary())                                   # to the offset layout _strings reads
        typ = array.type                                                        # now large_binary, the layout _strings reads
    wide = t.is_large_string(typ) or t.is_large_binary(typ)                     # 64-bit offsets
    if wide or t.is_string(typ) or t.is_binary(typ):                            # any string or binary column
        return _native._strings(ctx, array, wide)                               # symbols straight from the buffers; null is the empty symbol
    if t.is_integer(typ) or t.is_floating(typ):                                 # integer and floating-point columns
        x = lanes(typ.to_pandas_dtype())                                        # the values buffer as NumPy, no copy
        return from_numpy(ctx, x if nulls is None else                          # by from_numpy's width rules
                          np.ma.MaskedArray(x, nulls))                          # with Arrow's nulls as the mask
    if t.is_timestamp(typ):                                                     # a point in time
        if typ.tz is not None:                                                  # L timestamps carry no zone
            raise ValueError("L timestamps cannot store an Arrow timezone")     # ValueError: cast to a zoneless timestamp first (UTC kept)
        return _times(ctx, lanes("i8"), nulls, typ.unit, "M")                   # timestamp, from 1970 to 2000
    if t.is_duration(typ): return _times(ctx, lanes("i8"), nulls, typ.unit, "d")# A timespan in every unit
    if t.is_date32(typ): return _times(ctx, lanes("i4"), nulls, "D", "M")       # Shift day counts to the 2000 epoch
    if t.is_date64(typ):                                                        # date64: milliseconds from 1970
        array.validate(full=True)                                               # ArrowInvalid for one with a time of day, which Arrow forbids
        return _times(ctx, lanes("i8") // 86_400_000, nulls, "D", "M")          # whole days, then date
    if t.is_time(typ):                                                          # time32 or time64: a time of day
        return _times(ctx, lanes("i4" if t.is_time32(typ) else "i8"), nulls,    # time32 or time64 lanes
                      typ.unit, "t")                                            # second for s, time for ms, timespan for us and ns
    if typ.num_fields and len(array):                                           # a union: each item has a type of its own
        raise TypeError(f"no L value for Arrow's {typ}")                        # Python's objects would lose the types inside
    return from_py(ctx, array.to_pylist())                                      # bytes of a fixed width, nulls; TypeError if none fits
def from_arrow(ctx, obj):                                                       # public: Arrow data as an L vector or table
    """A pyarrow Array or ChunkedArray as an L vector, a Table or RecordBatch
    as a table (keyed when its first columns are still those that its schema
    metadata names in b"l.keys"), by the
    module's type table. Another library's object is read through pyarrow:
    one with __arrow_c_stream__ as a Table (a stream of bare columns is
    ArrowInvalid), any other through pa.array as one column (a record
    batch's rows become a general list of dictionaries). A duration and a
    time64 are timespans, a dictionary column is read by its values, and a
    list column is a general list, of tables if its items are structs.
    ValueError for a timestamp outside L's range, a null boolean, a null in
    place of a list, struct or map and a time zone; TypeError for a union, a
    pandas period and an l.* type over other lanes than L's. Strings become
    symbols, which L keeps for the life of the process. l_array copies
    the lanes in; combining chunks or a rewrite (epoch, unit, nulls, width)
    copies them first."""
    pa = _pa()                                                                  # also registers the l.* types that obj may carry
    if isinstance(obj, (pa.Array, pa.ChunkedArray)): return _arrow_in(ctx, obj) # Convert one column, joining chunks as needed
    if isinstance(obj, pa.RecordBatch): obj = pa.Table.from_batches([obj])      # Wrap a single batch without copying its buffers
    elif not isinstance(obj, pa.Table):                                         # another library's object
        if not hasattr(obj, "__arrow_c_stream__"):                              # an array-like (or __arrow_c_array__)
            return _arrow_in(ctx, pa.array(obj))                                # through pa.array, then a vector
        obj = pa.table(obj)                                                     # a stream: read as a Table
    return _table(ctx, zip(obj.column_names, obj.columns), _arrow_in,           # in order
                  _keys(obj.schema))                                            # the first ones being key columns, if it is keyed
def from_pandas(ctx, obj):                                                      # public: pandas data as an L vector or table
    """A pandas Series, Index or extension array as an L vector, a DataFrame
    as a table, through from_arrow; TypeError for any other object; an index
    with any named level becomes key columns of a keyed table, every level of
    it, and one with no named level is dropped (a Series' index always is)."""
    import pandas as pd                                                         # ImportError if pandas is not installed
    pa = _pa()                                                                  # pandas' columns reach L as Arrow arrays
    if isinstance(obj, (pd.Series, pd.Index, pd.api.extensions.ExtensionArray)):# pandas' one-dimensional forms
        return _arrow_in(ctx, pa.array(obj))                                    # A Series contributes values only
    if not isinstance(obj, pd.DataFrame):                                       # pd.NA, a period, a group
        raise TypeError(f"no L value for pandas' {type(obj).__name__}")         # the class, as the caller knows it
    keys = 0                                                                    # a plain table unless the index is named
    if any(name is not None for name in obj.index.names):                       # any named level
        keys, obj = obj.index.nlevels, obj.reset_index()                        # every level becomes a leading column, then a key
    table = pa.Table.from_pandas(obj, preserve_index=False)                     # to Arrow, the index left out
    return from_arrow(ctx, _with_keys(table, keys))                             # through from_arrow, which reads the names
def from_polars(ctx, obj):                                                      # public: Polars data as an L vector or table
    """A Polars Series as an L vector, a DataFrame as a table, through
    from_arrow; TypeError for any other object (collect a LazyFrame)."""
    if not hasattr(obj, "to_arrow"):                                            # an expression, a lazy frame, a dtype
        raise TypeError(f"no L value for Polars' {type(obj).__name__}")         # before Python complains of a missing method
    return from_arrow(ctx, obj.to_arrow())                                      # Polars' Arrow export, which may copy (strings)
_KINDS = (((Sym, bytes), _T.SYM), (str, None), (bool, _T.BOOL),                 # Python type: the L atom it becomes, first match wins
          (int, _T.I64), (float, _T.F64), (_dt.datetime, _T.TIMESTAMP),         # Sym before str, bool before int, datetime before date
          (_dt.date, _T.DATE), (_dt.timedelta, _T.TIMESPAN),                    # a str is None: a char vector, not an atom
          (_dt.time, _T.TIME), (_uuid.UUID, _T.GUID))                           # a time of day is time (ms)
def _kind(obj):                                                                 # the atom type of a Python scalar
    """The L atom type a Python scalar becomes; a NumPy dtype for a NumPy
    scalar; None for anything else (a str is a char vector)."""
    for cls, typ in _KINDS:                                                     # in table order
        if isinstance(obj, cls): return typ                                     # First match wins, including bool before int
    return (getattr(obj, "dtype", None) if getattr(obj, "ndim", 1) == 0         # a NumPy scalar or 0-d array: its dtype
            else None)                                                          # anything else: not a scalar
def _naive(stamp):                                                              # a datetime without a zone, as UTC
    if stamp.tzinfo is not None:                                                # an aware datetime
        stamp = stamp.astimezone(_dt.timezone.utc).replace(tzinfo=None)         # moved to UTC, then the zone dropped
    return stamp                                                                # naive, in UTC when it had a zone
_2000 = _dt.datetime(2000, 1, 1)                                                # L's epoch, without a zone
def _count(obj, typ):                                                           # a Python date or time as L's count for typ
    """A datetime, date, timedelta or time as the integer that L stores;
    pandas' subclasses keep their nanoseconds, and their NaT is null."""
    if obj != obj: return -2**63                                                # only NaT differs from itself; it counts as a timestamp
    if typ == _T.DATE: return (obj - _2000.date()).days                         # Python's years all fit
    if typ == _T.TIME:                                                          # a time of day; its tzinfo is ignored
        if obj.microsecond % 1000: raise _unfit(obj, typ)                       # a timedelta since midnight holds them
        return (((obj.hour * 60 + obj.minute) * 60 + obj.second) * 1000         # whole seconds in ms
                + obj.microsecond // 1000)                                      # nothing is cut off here
    span = _naive(obj) - _2000 if typ == _T.TIMESTAMP else obj                  # a point as the time since 2000, in UTC
    n = (((span.days * 86400 + span.seconds) * 10**6 + span.microseconds) * 1000# Python's three fields in ns, as an int of any size
         + getattr(span, "nanoseconds", 0))                                     # pandas' Timedelta has a fourth
    if abs(n) >= 2**63 - 1: raise _unfit(obj, typ)                              # the two ends are 0W and -0W
    return n                                                                    # exactly the value that was given
def _scalars(ctx, typ, items):                                                  # Python scalars of one kind as one new owned Val
    """A typed vector from Python scalars of one L type or NumPy dtype."""
    if not isinstance(typ, _T): return from_numpy(ctx, _np().array(items))      # Let NumPy infer the scalar dtype
    if typ in _RANGE: items = [_count(i, typ) for i in items]                   # dates and times as L counts them
    return ctx.array(typ, items)                                                # l_array from the Python values: an owned Val
_FRAMES = {"pandas": from_pandas, "polars": from_polars, "pyarrow": from_arrow} # top-level package of an object: its from_*
def from_py(ctx, obj):                                                          # public: a Python object as an L value
    """A Python object as an L value of ctx (a new Val, the caller's, unless
    obj is already a Val).

    A Val is returned as it is. bool, int and float are boolean, long and
    float atoms (an int past int64 raises OverflowError); l.Sym and bytes
    are symbols; str is a char vector (UTF-8); datetime (UTC if aware),
    date, timedelta, time and uuid.UUID are timestamp, date, timespan, time
    and GUID atoms; a NumPy scalar is the atom of its dtype. A list or
    tuple of scalars of one type is a vector of it, anything else (an empty
    one included) a general list. A dict whose values are all arrays or
    frame-library columns is a table, any other dict a dictionary (str keys
    become symbols); a frame is no column. A date or time that L cannot hold
    exactly (a datetime outside 1707 to 2292, a time with microseconds) is
    ValueError; pandas' Timestamp and Timedelta keep their nanoseconds.
    bytearray, memoryview and NumPy arrays go through from_numpy; pandas,
    Polars and Arrow objects through their from_*. None raises TypeError: the
    32 calls cannot make the generic null. Any other object raises TypeError.
    NumPy scalars, bytearray and memoryview go through NumPy, so they need it
    installed (the numpy extra).
    """
    if isinstance(obj, _Val): return obj                                        # Keep the original handle and its context
    typ = _kind(obj)                                                            # an l.Type, a NumPy dtype, or None
    if typ is not None:                                                         # a Python or NumPy scalar becomes an atom
        if typ in (_T.BOOL, _T.I64, _T.F64, _T.SYM, _T.GUID):                   # types l_atom takes from the Python value directly
            return ctx.atom(typ, obj)                                           # l_atom: an owned atom
        return ctx.item(_scalars(ctx, typ, [obj]), 0)                           # temporals and NumPy scalars: l_item of a one-lane vector
    if isinstance(obj, str):                                                    # a str becomes a char vector, not a symbol
        return ctx.array(_T.CHAR, obj.encode("utf-8", "surrogateescape"))       # l_array: a char vector of its UTF-8
    if isinstance(obj, (list, tuple)):                                          # a list or tuple: a typed vector or a general list
        kinds = {_kind(item) for item in obj}                                   # the atom types present
        if len(kinds) == 1 and None not in kinds:                               # all scalars of one type
            return _scalars(ctx, kinds.pop(), list(obj))                        # a typed vector
        return ctx.list([from_py(ctx, item) for item in obj])                   # l_list: a general list of the converted items
    if isinstance(obj, dict):                                                   # a table or a dictionary
        if obj and all(_column(c) for c in obj.values()):                       # every value is a NumPy or frame-library object
            return _table(ctx, obj.items(), from_py)                            # each through its own library's converter
        keys = [Sym(k) if isinstance(k, str) else k for k in obj]               # str keys as symbols
        return ctx.dict(from_py(ctx, keys), from_py(ctx, list(obj.values())))   # l_dict: keys!values, an owned Val
    if isinstance(obj, (bytearray, memoryview)):                                # bytearray or memoryview: through NumPy
        return from_numpy(ctx, _np().asarray(obj))                              # by the buffer's format: uint8 is a byte vector
    package = type(obj).__module__.partition(".")[0]                            # the object's top-level package
    if package == "numpy": return from_numpy(ctx, obj)                          # Infer the L lane type from the array dtype
    if package in _FRAMES: return _FRAMES[package](ctx, obj)                    # Dispatch pandas, Polars or Arrow on demand
    if hasattr(obj, "__arrow_c_stream__") or hasattr(obj, "__arrow_c_array__"): # any Arrow-exporting object
        return from_arrow(ctx, obj)                                             # read through pyarrow
    if obj is None:                                                             # the generic null
        raise TypeError("None has no L value: the 32 calls cannot make the "    # TypeError: no call makes it
                        "generic null")                                         # the message names why
    raise TypeError(f"no L value for {type(obj).__name__}")                     # TypeError for every other type
def _column(obj):                                                               # whether a dict value makes the dict a table
    return (type(obj).__module__.partition(".")[0] in ("numpy", *_FRAMES)       # a NumPy, pandas, Polars or pyarrow object
            and _kind(obj) is None                                              # a scalar is a value, not a column
            and len(getattr(obj, "shape", " ")) == 1)                           # nor is a frame; an Arrow array has no shape
