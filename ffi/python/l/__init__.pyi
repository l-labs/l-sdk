"""L's native SDK for Python: the base mirror of l.h, and conversions.

Layer 1 mirrors l.h one for one: the names are C's without the ``l_``/``L_``
prefix, with C's argument order, statuses and ownership. ``start`` makes a
``Ctx``; a ``Ctx`` opens ``Conn`` objects, makes ``Val`` objects and builds
``Writer`` objects. Every failed status raises an ``Error`` subclass named
for it, which also inherits the Python built-in for the same failure where
one exists (``except TimeoutError`` catches ``l.Timeout``); an argument
Python cannot convert raises the built-in itself (TypeError, OverflowError,
BufferError).

Layer 2 (``to_py``, ``from_py`` and the NumPy, Arrow, pandas and Polars
pairs) converts values over Layer 1. NumPy, pyarrow, pandas and Polars are
optional: their types below resolve only where they are installed.

The words of the reference:

- Lane: one element of a vector. The lane type is its type, such as I64.
- Attribute: a promise about a vector that L uses to search faster: SORTED,
  UNIQUE, PARTED or GROUPED.
- Stored: compressed. Stored lanes can be read but not lent.
- Grain: the unit in which a FIXED writer takes its lanes.
- Seal: finish a writer. The vector is a value from then on.
- Enum: a vector of codes into a list of symbols, which is its domain.
- Take: move the lanes of a vector out of its context, into a ``Lease``.
- Owner thread: the one that called ``start``. "Thread: owner" means that
  another thread gets ``WrongThread``.
- Lent: valid while its owner lives. Yours: it lives until you drop it.

End or join a thread that uses this module before the program ends. A daemon
thread that is still inside a call is stopped there, and its work isn't
finished. Before Python 3.14 that can, in rare cases, abort the process.

MemoryError, which is no ``Error``, means that the system refused memory to
this package. When L itself gets none, it can print ``wsfull`` and end the
process.

The examples below share two objects, and need the l-native wheel::

    ctx = l.start(l.EMBED)    # L in this process
    host = ctx.open(l.HOST)   # a connection to it

Those that open port 5010 need an L server, started with
``l echo.q -q -p 127.0.0.1:5010``, where the file echo.q holds
``sdk_echo:{[x](neg .z.w)x;::}``: it sends its argument back.

``ABI_VERSION`` is the version of l.h, ``ERR_CAP`` the most bytes of an
error's message, ``PROVIDER`` "embed" or "client" by the wheel, and
``__version__`` the version of the L release. Everything here is in ABI 5,
the first release's, unless its text names a later version.

Since: ABI 5.

>>> l.ABI_VERSION, l.ERR_CAP, l.PROVIDER, l.__version__.count(".") > 1
(5, 256, 'embed', True)
"""
import os                                                                       # os.PathLike: a path given as a name
import uuid                                                                     # uuid.UUID: a GUID atom's Python form
from collections.abc import Callable, Iterable, Sequence                        # callback, data shapes
from enum import IntEnum, IntFlag                                               # the bases of the constant groups
from types import TracebackType                                                 # __exit__'s third argument
from typing import (                                                            # the typing forms below
    Any, Final, Literal, NamedTuple, Protocol, TypeAlias, TypeVar, final,       # the typing forms the signatures use; final: not subclassable
    overload, SupportsBytes, SupportsIndex,                                     # overload: a return type that follows format, owned or type
)                                                                               # stub-only imports: type checkers read them, nothing runs
from typing_extensions import Buffer, Never, Self                               # PEP 688 buffers; Never: no call returns; Self
import numpy.typing as npt                                                      # optional: numpy, for to_numpy and from_numpy
import pandas as pd                                                             # optional: pandas, for to_pandas and from_pandas
import polars as pl                                                             # optional: polars, for to_polars and from_polars
import pyarrow as pa                                                            # optional: pyarrow, for to_arrow and from_arrow
__version__: str                                                                # the installed wheel's release, e.g. 2026.12.23.1; 0.0.0.dev0 from source
# ---- the ABI group: module-level ints
ABI_VERSION: Final = 5                                                          # L_ABI_VERSION: the l.h ABI this package is built on
ERR_CAP: Final = 256                                                            # L_ERR_CAP: most message bytes a provider's l_err carries
PROVIDER: Final[Literal["client", "embed"]]                                     # the library loaded: libl (client), libembedl (embed)
# ---- the constant groups: one IntEnum or IntFlag per l.h enum
class Status(IntEnum):                                                          # l_status: every C call's result; Error.status
    """What a call answered: OK, or the kind of failure.

    ``Error.status`` holds one. OK, ARG, TYPE, RANGE, MISSING, UNSUPPORTED,
    COPY, AGAIN, TIMEOUT, CLOSED, THREAD, BUSY, IO, REMOTE, ENGINE, LIMIT,
    CALLBACK, OVERLAP and INCOMPLETE are explained at the Error subclass of
    the same meaning: ARG at ArgError, TYPE at TypeMismatch and so on. Each
    is also a name of the module: ``l.ARG`` is ``l.Status.ARG``.

    Since: ABI 5.

    >>> [l.OK, l.ARG, l.TYPE, l.RANGE, l.MISSING] == list(range(5))
    True
    >>> [l.UNSUPPORTED, l.COPY, l.AGAIN] == list(range(5, 8))
    True
    >>> [l.TIMEOUT, l.CLOSED, l.THREAD, l.BUSY, l.IO] == list(range(8, 13))
    True
    >>> [l.REMOTE, l.ENGINE, l.LIMIT, l.CALLBACK] == list(range(13, 17))
    True
    >>> l.Status.OVERLAP, l.Status.INCOMPLETE == l.INCOMPLETE
    (<Status.OVERLAP: 17>, True)
    """
    OK = 0                                                                      # L_OK: success; never raised
    ARG = 1                                                                     # L_ARG: an invalid argument; raised as ArgError
    TYPE = 2                                                                    # L_TYPE: the wrong type or kind; raised as TypeMismatch
    RANGE = 3                                                                   # L_RANGE: outside the value; raised as RangeError
    MISSING = 4                                                                 # L_MISSING: no such field; raised as Missing
    UNSUPPORTED = 5                                                             # L_UNSUPPORTED: not on this provider or endpoint; Unsupported
    COPY = 6                                                                    # L_COPY: lanes need l_read's copy; raised as CopyRequired
    AGAIN = 7                                                                   # L_AGAIN: nothing is ready yet; raised as Again
    TIMEOUT = 8                                                                 # L_TIMEOUT: a deadline passed; raised as Timeout
    CLOSED = 9                                                                  # L_CLOSED: connection or context closed; raised as Closed
    THREAD = 10                                                                 # L_THREAD: owner thread only; raised as WrongThread
    BUSY = 11                                                                   # L_BUSY: in use; raised as Busy
    IO = 12                                                                     # L_IO: an I/O failure; raised as IOFailure
    REMOTE = 13                                                                 # L_REMOTE: the peer's error over IPC; RemoteError
    ENGINE = 14                                                                 # L_ENGINE: the in-process interpreter's error; EngineError
    LIMIT = 15                                                                  # L_LIMIT: a size or resource limit; raised as LimitError
    CALLBACK = 16                                                               # L_CALLBACK: a Python callback failed; CallbackError
    OVERLAP = 17                                                                # L_OVERLAP: fixed-writer writes overlap; raised as Overlap
    INCOMPLETE = 18                                                             # L_INCOMPLETE: unwritten grains at seal; Incomplete
class Mode(IntEnum):                                                            # l_mode: start's mode
    """What ``start`` makes.

    CLIENT talks to L processes over IPC. EMBED also runs L in this process.

    Since: ABI 5.

    >>> l.Mode.CLIENT == l.CLIENT, l.Mode.EMBED == l.EMBED
    (True, True)
    """
    CLIENT = 0                                                                  # L_CLIENT: queries go to an L process over IPC
    EMBED = 1                                                                   # L_EMBED: the interpreter in this process; one per process
class StartFlag(IntFlag):                                                       # l_opts.flags: embedded only (a client's: ArgError)
    """Flags of an embedded ``start``.

    READ_ONLY refuses writes from IPC clients. SIGNALS gives SIGINT and
    SIGALRM to L: Ctrl-C then ends a running query with the EngineError
    ``stop``, and ``\\T``, the time limit for a client's query, can be set.
    A Ctrl-C while L runs nothing, also in the wait of a connection, is kept,
    and the next query fails with ``stop``. Without the flag ``\\T`` is an
    error, and Ctrl-C is a KeyboardInterrupt once the query is over. CONSOLE
    sizes L's output for the terminal and edits lines.

    Since: ABI 5.

    >>> l.StartFlag.READ_ONLY | l.SIGNALS | l.CONSOLE == 7
    True
    """
    READ_ONLY = 1                                                               # L_READ_ONLY: refuse writes from remote IPC clients (-b)
    SIGNALS = 2                                                                 # L_SIGNALS: L's SIGINT and SIGALRM handlers replace yours
    CONSOLE = 4                                                                 # L_CONSOLE: probe stdin; a terminal gets L's line editing
class Endpoint(IntEnum):                                                        # l_endpoint: Ctx.open's endpoint
    """Where ``Ctx.open`` connects.

    HOST is L in this process. TCP takes a host and a port. LOCAL takes a
    port of this machine: a Unix socket, else TCP. UDS_PORT is the Unix
    socket of a port, UDS_PATH one at a path, SHM shared memory on Linux.
    WATCH lends a descriptor to L's event loop.

    Since: ABI 5.

    >>> for endpoint in l.LOCAL, l.UDS_PORT, l.SHM:
    ...     with ctx.open(endpoint, port=5010) as conn:
    ...         print(conn.query("1+1"))
    2
    2
    2
    >>> [e.name for e in (l.Endpoint.HOST, l.TCP, l.UDS_PATH, l.WATCH)]
    ['HOST', 'TCP', 'UDS_PATH', 'WATCH']
    """
    HOST = 0                                                                    # L_HOST: this process's interpreter (embedded contexts)
    TCP = 1                                                                     # L_TCP: address and port
    LOCAL = 2                                                                   # L_LOCAL: a same-user Unix socket on port, else loopback TCP
    UDS_PORT = 3                                                                # L_UDS_PORT: a Unix socket named by port
    UDS_PATH = 4                                                                # L_UDS_PATH: a Unix socket at the path in address
    SHM = 5                                                                     # L_SHM: shared memory with a Linux same-user peer on port
    WATCH = 6                                                                   # L_WATCH: L's loop calls watch when fd is readable
class Wire(IntEnum):                                                            # l_wire: the IPC frame format
    """The format of an IPC frame.

    AUTO lets the two sides choose, and is CLASSIC for ``Ctx.dumps``. V4 can
    carry compressed columns as they are.

    Since: ABI 5.

    >>> v = ctx.array(l.I64, [1, 2])
    >>> [list(ctx.span(ctx.loads(ctx.span(ctx.dumps(v, wire), l.BYTE)), l.I64))
    ...     for wire in (l.Wire.AUTO, l.CLASSIC, l.V4)]
    [[1, 2], [1, 2], [1, 2]]
    """
    AUTO = 0                                                                    # L_AUTO: agreed with an IPC peer; classic in dumps
    CLASSIC = 1                                                                 # L_CLASSIC: the classic frame
    V4 = 2                                                                      # L_V4: the v4 frame
class Wait(IntEnum):                                                            # the special millisecond waits (0: provider default)
    """Waits that aren't a number of milliseconds.

    WAIT_FOREVER has no limit; ``None`` means the same. NO_WAIT only looks,
    and is for ``Conn.recv``.

    Since: ABI 5.

    >>> forever = l.Wait.WAIT_FOREVER
    >>> with ctx.open(l.LOCAL, port=5010, connect_ms=forever) as conn:
    ...     try: conn.recv(l.NO_WAIT)
    ...     except l.Again: print("nothing yet")
    nothing yet
    """
    WAIT_FOREVER = -1                                                           # L_WAIT_FOREVER: no bound
    NO_WAIT = -2                                                                # L_NO_WAIT: poll; recv only, elsewhere ArgError
class ConnFlag(IntFlag):                                                        # l_conn_opts.flags: Ctx.open's flags
    """Flags of ``Ctx.open``.

    INTERRUPT: a signal during the wait for a reply closes the connection, and
    Ctrl-C then raises KeyboardInterrupt. Without it the wait goes on, and
    Ctrl-C takes effect when the reply is there. KEEP_FD: the end of a watch
    leaves the descriptor open.

    Since: ABI 5.

    >>> with ctx.open(l.LOCAL, port=5010, flags=l.ConnFlag.INTERRUPT) as conn:
    ...     conn.query("1+1")
    2
    >>> l.KEEP_FD
    <ConnFlag.KEEP_FD: 2>
    """
    INTERRUPT = 1                                                               # L_INTERRUPT: a signal in a reply wait closes the conn
    KEEP_FD = 2                                                                 # L_KEEP_FD: a watch's end leaves fd open (open's keep_fd)
class Type(IntEnum):                                                            # l_type: a value's type and a lane's
    """The type of an atom or of a vector's lanes.

    BOOL, GUID (16 bytes), BYTE, I16, I32, I64, F32, F64, CHAR (one byte)
    and SYM. Counted from 2000-01-01: TIMESTAMP (ns), MONTH, DATE (days) and
    DATETIME (days as a float). TIMESPAN (ns), and from midnight MINUTE,
    SECOND and TIME (ms). ENUM holds I32 codes. ANY means that there is no
    lane type, as for a list.

    Since: ABI 5.

    >>> kinds = (l.BOOL, l.BYTE, l.I16, l.I32, l.I64, l.F32, l.F64,
    ...     l.TIMESTAMP, l.MONTH, l.DATE, l.DATETIME, l.TIMESPAN, l.MINUTE,
    ...     l.SECOND, l.TIME)
    >>> all(ctx.info(ctx.array(k, [0, 1])).type == k for k in kinds)
    True
    >>> ctx.unbox(ctx.atom(l.GUID, bytes(16)), l.Type.GUID) == bytes(16)
    True
    >>> [ctx.unbox(ctx.atom(k, "x"), k) for k in (l.CHAR, l.SYM)]
    [b'x', b'x']
    >>> ctx.info(host.eval("(1;`a)")).type == l.ANY, int(l.ENUM)
    (True, 20)
    """
    ANY = 0                                                                     # L_ANY: a general list; the generic null atom
    BOOL = 1                                                                    # L_BOOL: uint8 0/1 lanes; Python bool
    GUID = 2                                                                    # L_GUID: 16-byte lanes; bytes, or uuid.UUID going in
    BYTE = 4                                                                    # L_BYTE: uint8 lanes
    I16 = 5                                                                     # L_I16: int16 lanes
    I32 = 6                                                                     # L_I32: int32 lanes
    I64 = 7                                                                     # L_I64: int64 lanes
    F32 = 8                                                                     # L_F32: float32 lanes
    F64 = 9                                                                     # L_F64: float64 lanes
    CHAR = 10                                                                   # L_CHAR: 1-byte lanes; a char vector is a string
    SYM = 11                                                                    # L_SYM: interned names; no fixed lanes, read gives bytes
    TIMESTAMP = 12                                                              # L_TIMESTAMP: int64 nanoseconds from 2000.01.01
    MONTH = 13                                                                  # L_MONTH: int32 months from 2000.01
    DATE = 14                                                                   # L_DATE: int32 days from 2000.01.01
    DATETIME = 15                                                               # L_DATETIME: float64 days from 2000.01.01
    TIMESPAN = 16                                                               # L_TIMESPAN: int64 nanoseconds
    MINUTE = 17                                                                 # L_MINUTE: int32 minutes
    SECOND = 18                                                                 # L_SECOND: int32 seconds
    TIME = 19                                                                   # L_TIME: int32 milliseconds
    ENUM = 20                                                                   # L_ENUM: int32 codes into a named symbol domain
class Kind(IntEnum):                                                            # l_kind: Meta.kind, a value's shape
    """The shape of a value, in ``Meta.kind``.

    ATOM is one lane, VECTOR many of one type, LIST items of any kind. DICT,
    TABLE and KEYED (a table with a key) hold others. OTHER is a function.

    Since: ABI 5.

    >>> def kind(source): return ctx.info(host.eval(source)).kind
    >>> kind("1") == l.ATOM, kind("1 2") == l.VECTOR, kind("(1;`a)") == l.LIST
    (True, True, True)
    >>> kind("`a`b!1 2") == l.DICT, kind("([]a:1 2)") == l.TABLE
    (True, True)
    >>> kind("([k:1 2]a:3 4)") == l.KEYED, kind("{x}") == l.Kind.OTHER
    (True, True)
    """
    ATOM = 1                                                                    # L_ATOM: one value (the generic null is an ANY atom)
    VECTOR = 2                                                                  # L_VECTOR: typed lanes
    LIST = 3                                                                    # L_LIST: a general list
    DICT = 4                                                                    # L_DICT: a dictionary, keys!values
    TABLE = 5                                                                   # L_TABLE: a table of named columns
    KEYED = 6                                                                   # L_KEYED: a keyed table
    OTHER = 7                                                                   # L_OTHER: a function and every other value
class Attr(IntEnum):                                                            # l_attr: a vector's attribute
    """What a vector promises about its items.

    NONE promises nothing. SORTED: ascending. UNIQUE: no repeats. PARTED:
    equal items are next to each other. GROUPED: L keeps an index.

    Since: ABI 5.

    >>> all(ctx.info(ctx.array(l.I64, [1, 2], a)).attr == a
    ...     for a in (l.NONE, l.SORTED, l.UNIQUE, l.PARTED, l.Attr.GROUPED))
    True
    """
    NONE = 0                                                                    # L_NONE: no attribute
    SORTED = 1                                                                  # L_SORTED: sorted, s#
    UNIQUE = 2                                                                  # L_UNIQUE: unique, u#
    PARTED = 3                                                                  # L_PARTED: parted, p#
    GROUPED = 4                                                                 # L_GROUPED: grouped, g#
class MetaFlag(IntFlag):                                                        # l_meta.flags: known facts; a clear flag says nothing
    """Facts in ``Meta.flags``. A clear flag says nothing.

    STORED: the vector is compressed, so ``Ctx.span`` can't lend it. NO_NULLS:
    it is known to hold no null.

    Since: ABI 5.

    >>> flags = ctx.info(host.eval("0#0")).flags
    >>> bool(flags & l.NO_NULLS), bool(flags & l.MetaFlag.STORED)
    (True, False)
    """
    STORED = 1                                                                  # L_STORED: stored (compressed); span is CopyRequired
    NO_NULLS = 2                                                                # L_NO_NULLS: known to hold no nulls
class BuildMode(IntEnum):                                                       # l_build_mode: Spec.mode
    """How a ``Writer`` fills: FIXED at offsets, STREAM by appending.

    Since: ABI 5.

    >>> fixed = ctx.build(l.Spec(l.I64, mode=l.BuildMode.FIXED, len=10))
    >>> stream = ctx.build(l.Spec(l.I64, mode=l.STREAM))
    >>> fixed.grain > 0, stream.grain
    (True, 0)
    >>> fixed.abort(); stream.abort()
    """
    FIXED = 0                                                                   # L_FIXED: len lanes, whole grains (tail short), any thread
    STREAM = 1                                                                  # L_STREAM: appends at off 0 on the owner thread
# ---- every member, also at module level: l.I64 is l.Type.I64
OK: Final = Status.OK; ARG: Final = Status.ARG                                  # Success and malformed arguments
TYPE: Final = Status.TYPE; RANGE: Final = Status.RANGE                          # Wrong type or index outside the value
MISSING: Final = Status.MISSING; UNSUPPORTED: Final = Status.UNSUPPORTED        # Missing field or unavailable operation
COPY: Final = Status.COPY; AGAIN: Final = Status.AGAIN                          # Read a copy or retry a poll
TIMEOUT: Final = Status.TIMEOUT; CLOSED: Final = Status.CLOSED                  # Deadline expired or connection closed
THREAD: Final = Status.THREAD; BUSY: Final = Status.BUSY                        # Wrong thread or resource in use
IO: Final = Status.IO; REMOTE: Final = Status.REMOTE                            # Transport failure or peer error
ENGINE: Final = Status.ENGINE; LIMIT: Final = Status.LIMIT                      # Local interpreter error or resource limit
CALLBACK: Final = Status.CALLBACK                                               # Failure in a Python callback
OVERLAP: Final = Status.OVERLAP; INCOMPLETE: Final = Status.INCOMPLETE          # Duplicate or missing writer grains
CLIENT: Final = Mode.CLIENT; EMBED: Final = Mode.EMBED                          # Run queries over IPC or in this process
READ_ONLY: Final = StartFlag.READ_ONLY; SIGNALS: Final = StartFlag.SIGNALS      # Restrict remote writes or install signal handlers
CONSOLE: Final = StartFlag.CONSOLE                                              # Enable terminal input
HOST: Final = Endpoint.HOST; TCP: Final = Endpoint.TCP                          # In-process queries or a TCP peer
LOCAL: Final = Endpoint.LOCAL; UDS_PORT: Final = Endpoint.UDS_PORT              # Prefer a local socket or require one by port
UDS_PATH: Final = Endpoint.UDS_PATH; SHM: Final = Endpoint.SHM                  # Socket by path or Linux shared memory
WATCH: Final = Endpoint.WATCH                                                   # Dispatch a callback when a descriptor is readable
AUTO: Final = Wire.AUTO; CLASSIC: Final = Wire.CLASSIC; V4: Final = Wire.V4     # Negotiate or choose a wire format
WAIT_FOREVER: Final = Wait.WAIT_FOREVER; NO_WAIT: Final = Wait.NO_WAIT          # Wait indefinitely or poll recv
INTERRUPT: Final = ConnFlag.INTERRUPT; KEEP_FD: Final = ConnFlag.KEEP_FD        # Interrupt a reply wait or leave a watched fd open
ANY: Final = Type.ANY; BOOL: Final = Type.BOOL; GUID: Final = Type.GUID         # Untyped values, booleans and 16-byte identifiers
BYTE: Final = Type.BYTE                                                         # Unsigned 8-bit lanes
I16: Final = Type.I16; I32: Final = Type.I32; I64: Final = Type.I64             # Signed integer widths
F32: Final = Type.F32; F64: Final = Type.F64                                    # Single and double precision
CHAR: Final = Type.CHAR; SYM: Final = Type.SYM                                  # Character bytes and interned names
TIMESTAMP: Final = Type.TIMESTAMP; MONTH: Final = Type.MONTH                    # Nanoseconds and months since 2000
DATE: Final = Type.DATE; DATETIME: Final = Type.DATETIME                        # Whole and fractional days since 2000
TIMESPAN: Final = Type.TIMESPAN; MINUTE: Final = Type.MINUTE                    # Nanosecond durations and minutes from midnight
SECOND: Final = Type.SECOND; TIME: Final = Type.TIME                            # Seconds and milliseconds from midnight
ENUM: Final = Type.ENUM                                                         # Codes into a symbol domain
ATOM: Final = Kind.ATOM; VECTOR: Final = Kind.VECTOR                            # One scalar or a typed sequence
LIST: Final = Kind.LIST; DICT: Final = Kind.DICT                                # General lists and dictionaries
TABLE: Final = Kind.TABLE; KEYED: Final = Kind.KEYED                            # Plain and keyed tables
OTHER: Final = Kind.OTHER                                                       # Functions and other shapes
NONE: Final = Attr.NONE; SORTED: Final = Attr.SORTED                            # No attribute or ascending order
UNIQUE: Final = Attr.UNIQUE; PARTED: Final = Attr.PARTED                        # Distinct items or adjacent equal items
GROUPED: Final = Attr.GROUPED                                                   # Grouped vector
STORED: Final = MetaFlag.STORED; NO_NULLS: Final = MetaFlag.NO_NULLS            # Stored lanes and known absence of nulls
FIXED: Final = BuildMode.FIXED; STREAM: Final = BuildMode.STREAM                # Fixed ranges or sequential appends
# ---- argument shapes: aliases for this stub only, not in the module
_Name: TypeAlias = str | bytes                                                  # a name: str as UTF-8, bytes as they are
_Path: TypeAlias = str | bytes | os.PathLike[str] | os.PathLike[bytes]          # a path: str, bytes or an os.PathLike, fsencoded for C
_Lanes: TypeAlias = Buffer | Iterable[Any]                                      # a C-contiguous buffer of the lanes (lent, not kept), or values
_B = TypeVar("_B", bound=Buffer)                                                # read's out: the buffer handed back
_Names: TypeAlias = list[bytes]                                                 # read's symbols: one bytes per lane
_Message: TypeAlias = (                                                         # Error's message: str, or what bytes() takes
    str | Buffer | SupportsBytes | Iterable[SupportsIndex]                      # a str is the text; the rest is its bytes, as bytes() reads it
)                                                                               # an int is no message: bytes(n) would be n zero bytes
_Fields: TypeAlias = (                                                          # Ctx.table's fields, in column order:
    dict[str, Val] | dict[bytes, Val] | dict[str | bytes, Val]                  # a dict of name: column Val, names of either type
    | Iterable[tuple[_Name, Val]]                                               # or (name, column Val) pairs
)                                                                               # names: str (as UTF-8) or bytes; a dict's order is column order
_BoolType: TypeAlias = Literal[Type.BOOL]                                       # lanes Python holds as bool
_IntType: TypeAlias = Literal[                                                  # lanes Python holds as int:
    Type.BYTE, Type.I16, Type.I32, Type.I64, Type.TIMESTAMP, Type.MONTH,        # byte to long, then timestamp, month and date (counts from 2000),
    Type.DATE, Type.TIMESPAN, Type.MINUTE, Type.SECOND, Type.TIME,              # timespan, minute, second and time: L's units, no epoch shift
]                                                                               # a plain int falls to the last overload: Val, or a union
_FloatType: TypeAlias = Literal[Type.F32, Type.F64, Type.DATETIME]              # float lanes: real, float, and datetime as float days from 2000
_BytesType: TypeAlias = Literal[Type.CHAR, Type.GUID, Type.SYM]                 # bytes: char one byte, GUID 16, a symbol its name
_FixedType: TypeAlias = Literal[                                                # the types with fixed-width lanes: all but ANY and SYM
    Type.BOOL, Type.GUID, Type.BYTE, Type.I16, Type.I32, Type.I64,              # each reads as bytes of its fixed-width lanes;
    Type.F32, Type.F64, Type.CHAR, Type.TIMESTAMP, Type.MONTH, Type.DATE,       # ENUM is fixed width too: read gives its
    Type.DATETIME, Type.TIMESPAN, Type.MINUTE, Type.SECOND, Type.TIME,          # int32 codes, never their symbols
    Type.ENUM,                                                                  # ANY has its own overload: no vector has it
]                                                                               # SYM's read gives a list of names instead
_Numpy: TypeAlias = npt.NDArray[Any] | Any                                      # an array; else dict, tuple or to_py's
_Arrow: TypeAlias = pa.Array | pa.Table | Any                                   # an Array or Table; else to_py's
_Pandas: TypeAlias = pd.Series | pd.DataFrame | Any                             # Series or DataFrame; else to_py's
_Polars: TypeAlias = pl.Series | pl.DataFrame | Any                             # Series or DataFrame; else to_py's
class _ArrowStream(Protocol):                                                   # any Arrow PyCapsule stream exporter
    def __arrow_c_stream__(self, requested_schema: Any = ..., /) -> object: ... # the PyCapsule export from_arrow reads through pyarrow
class _ArrowArray(Protocol):                                                    # any Arrow PyCapsule array exporter
    def __arrow_c_array__(self, requested_schema: Any = ..., /) -> object: ...  # the PyCapsule export from_arrow reads through pyarrow
# ---- errors
def status_name(status: int) -> str:                                            # l_status_name: "L_OK" on; "L_UNKNOWN" for a code not in it
    """The C name of a status.

    Owner: a new str.
    Errors: none. A code that this version doesn't know is "L_UNKNOWN".
    Thread: any.
    Since: ABI 5.

    >>> l.status_name(l.COPY), l.status_name(99)
    ('L_COPY', 'L_UNKNOWN')
    """
class Error(Exception):                                                         # l_status + l_err: the base of every L failure
    """An L status and the provider's message.

    ``Error(status, message)`` builds the status's subclass (OK or an
    unknown status builds ``Error`` itself). ``str(error)`` is
    ``"L_NAME: message"`` or, with no message, ``"L_NAME"``.

    Since: ABI 5.

    >>> error = l.Error(l.MISSING, "no such file")
    >>> type(error).__name__, str(error), error.status == l.MISSING
    ('Missing', 'L_MISSING: no such file', True)
    >>> error.message, error.message_bytes
    ('no such file', b'no such file')
    """
    status: Status | int                                                        # the status; a plain int past the Status table
    message: str                                                                # the l_err text, undecodable bytes as surrogates
    message_bytes: bytes                                                        # the l_err bytes, at most ERR_CAP from the provider
    def __new__(cls, status: int, message: _Message = b"") -> Self: ...         # the status's subclass; Error itself for OK or an unknown one
    def __init__(self, status: int, message: _Message = b"") -> None: ...       # sets status, message and message_bytes
class ArgError(Error, ValueError):                                              # L_ARG: an invalid argument
    """ARG: the call is malformed, or uses a value of another context.

    Since: ABI 5.

    >>> v = host.eval("1"); ctx.drop(v)
    >>> try: ctx.info(v)
    ... except ValueError as error: print(isinstance(error, l.ArgError))
    True
    """
class TypeMismatch(Error, TypeError):                                           # L_TYPE: the wrong type or kind
    """TYPE: the wrong type or kind of value. Nothing is converted.

    Since: ABI 5.

    >>> try: ctx.unbox(host.eval("1.5"), l.I64)
    ... except TypeError as error: print(isinstance(error, l.TypeMismatch))
    True
    """
class RangeError(Error, IndexError):                                            # L_RANGE: outside the value
    """RANGE: an index or a number outside the valid range.

    Since: ABI 5.

    >>> try: ctx.item(host.eval("1 2 3"), 3)
    ... except IndexError as error: print(isinstance(error, l.RangeError))
    True
    """
class Missing(Error, KeyError):                                                 # L_MISSING: no such field
    """MISSING: a table has no such column.

    Since: ABI 5.

    >>> try: ctx.field(host.eval("([]a:1 2)"), "b")
    ... except KeyError as error: print(isinstance(error, l.Missing))
    True
    """
class Unsupported(Error, NotImplementedError):                                  # L_UNSUPPORTED: not on this provider or endpoint, or a function as an IPC reply
    """UNSUPPORTED: not with this library, endpoint or platform.

    Since: ABI 5.

    >>> with l.start() as client:
    ...     try: client.open(l.HOST)
    ...     except NotImplementedError as e: print(isinstance(e, l.Unsupported))
    True
    """
class CopyRequired(Error):                                                      # L_COPY: lanes need a copying read (Ctx.read)
    """COPY: the lanes can't be lent or taken. ``Ctx.read`` copies them.

    Since: ABI 5.

    >>> v = host.eval("`a`b")
    >>> try: ctx.span(v, l.SYM)
    ... except l.CopyRequired: print(ctx.read(v, 0, l.SYM, 2))
    [b'a', b'b']
    """
class Again(Error, BlockingIOError):                                            # L_AGAIN: nothing is ready yet
    """AGAIN: nothing is ready. The connection stays open: ask again.

    Since: ABI 5.

    >>> with ctx.open(l.LOCAL, port=5010) as conn:
    ...     try: conn.recv(l.NO_WAIT)
    ...     except BlockingIOError as error: print(isinstance(error, l.Again))
    True
    """
class Timeout(Error, TimeoutError):                                             # L_TIMEOUT: a deadline passed
    """TIMEOUT: a wait has ended. ``Conn.recv`` keeps the connection. A late
    reply or a send that got stuck closes it.

    Since: ABI 5.

    >>> with ctx.open(l.LOCAL, port=5010) as conn:
    ...     try: conn.recv(10)
    ...     except TimeoutError as error: print(isinstance(error, l.Timeout))
    True
    """
class Closed(Error, ConnectionError):                                           # L_CLOSED: connection or context closed
    """CLOSED: the connection or the context has ended.

    Since: ABI 5.

    >>> client = l.start(); client.stop()
    >>> try: client.atom(l.I64, 1)
    ... except ConnectionError as error: print(isinstance(error, l.Closed))
    True
    """
class WrongThread(Error):                                                       # L_THREAD: only the owner thread may do this
    """THREAD: only the thread that started the context may do this.

    Since: ABI 5.

    >>> import threading
    >>> def work():
    ...     try: ctx.atom(l.I64, 1)
    ...     except l.WrongThread: print("not my context")
    >>> thread = threading.Thread(target=work); thread.start(); thread.join()
    not my context
    """
class Busy(Error):                                                              # L_BUSY: in use, as by a running call of the object
    """BUSY: something else is active, such as the one embedded L of a process.

    Since: ABI 5.

    >>> try: l.start(l.EMBED)
    ... except l.Busy: print("L already runs here")
    L already runs here
    """
class IOFailure(Error, OSError):                                                # L_IO: an I/O failure or a damaged IPC reply
    """IO: the operating system refused, for example because nobody listens.

    Since: ABI 5.

    >>> try: ctx.open(l.UDS_PATH, "/tmp/no-such.sock")
    ... except OSError as error: print(isinstance(error, l.IOFailure))
    True
    """
class RemoteError(Error):                                                       # L_REMOTE: the peer's error, over IPC
    """REMOTE: the other L process answered with an error, or refused the login.

    Since: ABI 5.

    >>> with ctx.open(l.LOCAL, port=5010) as conn:
    ...     try: conn.eval("'oops")
    ...     except l.RemoteError as error: print(error.message)
    oops
    """
class EngineError(Error):                                                       # L_ENGINE: the in-process interpreter's error
    """ENGINE: L in this process raised an error.

    Since: ABI 5.

    >>> try: host.eval("1+`a")
    ... except l.EngineError as error: print(error.message)
    type
    """
class LimitError(Error):                                                        # L_LIMIT: a size or resource limit
    """LIMIT: a value, a message or the memory for it is too large.

    Since: ABI 5.

    >>> str(l.LimitError(l.LIMIT, "too large"))
    'L_LIMIT: too large'
    """
class CallbackError(Error):                                                     # L_CALLBACK: a callback failed; __cause__ its exception, if any
    """CALLBACK: your function raised something other than an ``l.Error``. That
    exception is the ``__cause__``.

    Since: ABI 5.

    >>> def work(begin, end): raise ZeroDivisionError("no")
    >>> try: ctx.pfor(1, 1, work)
    ... except l.CallbackError as error: print(repr(error.__cause__))
    ZeroDivisionError('no')
    """
class Overlap(Error):                                                           # L_OVERLAP: fixed-writer writes overlap
    """OVERLAP: these lanes of a fixed writer are written already.

    Since: ABI 5.

    >>> w = ctx.build(l.Spec(l.I64, len=2)); w.write(0, [1, 2])
    >>> try: w.write(0, [1, 2])
    ... except l.Overlap: print("once is enough")
    once is enough
    >>> w.abort()
    """
class Incomplete(Error):                                                        # L_INCOMPLETE: unwritten grains at seal; the writer is consumed
    """INCOMPLETE: a fixed writer was sealed before every lane was written.

    Since: ABI 5.

    >>> w = ctx.build(l.Spec(l.I64, len=2))
    >>> try: w.seal()
    ... except l.Incomplete: print("a hole")
    a hole
    """
# ---- records
class Spec(NamedTuple):                                                         # l_spec: Ctx.build's argument, a plain tuple
    """l_spec, Ctx.build's argument: (type, attr, mode, len).

    ``type`` is the lane type, ``attr`` an ``Attr``, ``mode`` a ``BuildMode``.
    ``len`` is the length of a fixed vector and 0 for a stream.

    Since: ABI 5.

    >>> spec = l.Spec(l.I64, len=3); spec.attr == l.NONE, spec.mode == l.FIXED
    (True, True)
    >>> spec.type == l.I64, spec.len
    (True, 3)
    """
    type: int                                                                   # l_type: the lanes' Type
    attr: int = Attr.NONE                                                       # l_attr: the Attr seal applies; NONE
    mode: int = BuildMode.FIXED                                                 # l_build_mode: a BuildMode; FIXED
    len: int = 0                                                                # FIXED: the vector's length; STREAM: 0
@final                                                                          # not subclassable or constructible; Ctx.info makes them
class Meta:                                                                     # l_meta: Ctx.info's answer, a frozen copy that owns nothing
    """l_meta, Ctx.info's answer: kind, type, attr, flags and len.

    ``kind`` is a ``Kind``, ``type`` a ``Type`` and ``attr`` an ``Attr``.
    ``flags`` holds ``MetaFlag`` bits. ``len`` counts items, or rows of a
    table.

    Since: ABI 5.

    >>> m = ctx.info(host.eval("([]a:1 2 3)"))
    >>> m.kind == l.TABLE, m.type == l.ANY, m.attr == l.NONE, m.flags, m.len
    (True, True, True, 0, 3)
    >>> isinstance(m, l.Meta)
    True
    """
    def __new__(cls, _token: Never, /) -> Self: ...                             # l.Meta() is a TypeError: facts come from Ctx.info only
    @property                                                                   # the value's shape: a plain int equal to an l.Kind member
    def kind(self) -> int: ...                                                  # l_meta.kind: test == l.ATOM ...; l.Kind(kind) names it
    @property                                                                   # the lane type: a plain int equal to an l.Type member
    def type(self) -> int: ...                                                  # l_meta.type: test == l.I64 ...; l.Type(type) names it
    @property                                                                   # the attribute: a plain int equal to an l.Attr member
    def attr(self) -> int: ...                                                  # l_meta.attr: SORTED ... on a vector; NONE on any other kind
    @property                                                                   # MetaFlag bits: a set flag is a fact, a clear one says nothing
    def flags(self) -> int: ...                                                 # l_meta.flags: MetaFlag bits, STORED, NO_NULLS
    @property                                                                   # the length: lanes, items, keys or table rows
    def len(self) -> int: ...                                                   # l_meta.len: lanes, items or keys; a table's rows
    def __repr__(self) -> str: ...                                              # "l.Meta(kind=, type=, attr=, flags=, len=)"
# ---- values, leases, writers
@final                                                                          # not subclassable or constructible; Ctx and Conn make them
class Val:                                                                      # l_val: an owned value; keeps its Ctx alive
    """An owned L value (l_val) of one context.

    A ``Val`` keeps its context alive. ``Ctx.drop`` ends the handle now (a
    borrowed span keeps the lanes until it ends) and garbage collection
    later; collected on another thread it is queued and freed by the
    owner's next call. After ``Ctx.stop()`` every use raises
    ``Closed``; a dropped one raises ``ArgError``.

    Since: ABI 5.

    >>> v = host.eval("1 2 3")
    >>> type(v) is l.Val, ctx.info(v).len, l.to_py(v)
    (True, 3, array([1, 2, 3]))
    """
    def __new__(cls, _token: Never, /) -> Self: ...                             # l.Val() is a TypeError: Ctx.atom, array and from_py make values
    def __repr__(self) -> str: ...                                              # "l.Val(kind=, type=, len=)"; "l.Val(released)"
@final                                                                          # not subclassable or constructible; Ctx.span makes them
class Lease:                                                                    # l_lease: lanes the caller owns; outlives its Val, Conn, Ctx
    """Lanes the caller owns (l_lease), as a read-only buffer.

    ``Ctx.span(vec, type, owned=True)`` makes one and retires ``vec``. The
    lease survives connection close and context stop; ``release()`` or
    garbage collection frees the lanes once the last view of them ends.

    Since: ABI 5.

    >>> v = ctx.fill(l.F64, 1 << 20, l.NONE, lambda view: None)
    >>> lease = ctx.span(v, l.F64, owned=True)  # v has ended
    >>> with memoryview(lease) as view: view[0], type(lease) is l.Lease
    (0.0, True)
    >>> lease.release()
    """
    def __new__(cls, _token: Never, /) -> Self: ...                             # l.Lease() is a TypeError: only span(owned=True) hands lanes over
    def release(self) -> None:                                                  # l_release_fn, once: lanes go when no view uses them
        """Free the lanes, at once or when the last view of them ends.

        Owner: ends the lease. Calling it again does nothing.
        Errors: none.
        Thread: any.
        Since: ABI 5.

        >>> v = ctx.fill(l.I64, 1 << 20, l.NONE, lambda view: None)
        >>> lease = ctx.span(v, l.I64, owned=True)
        >>> with memoryview(lease) as view: view[5], len(view)
        (0, 1048576)
        >>> lease.release()
        """
    def __buffer__(self, flags: int, /) -> memoryview: ...                      # read-only: BufferError if asked writable, or once released
    def __release_buffer__(self, buffer: memoryview, /) -> None: ...            # ends one view; after release() the last one frees the lanes
@final                                                                          # not subclassable or constructible; Ctx.build makes them
class Writer:                                                                   # l_writer: owned until seal or abort; keeps its Ctx alive
    """A vector under construction (l_writer), from ``Ctx.build``.

    A FIXED writer takes whole grains at element offsets (the tail may be
    short), from any thread; ``write`` holds the GIL, so Python threads
    take turns. A STREAM writer appends at offset 0 on the owner. ``seal``
    returns the vector and ``abort`` discards it; either consumes the
    writer. Garbage collection or ``Ctx.stop()`` discards an unsealed
    writer.

    Since: ABI 5.

    >>> n = 100_000
    >>> w = ctx.build(l.Spec(l.I64, len=n))
    >>> type(w) is l.Writer, w.type == l.I64
    (True, True)
    >>> for at in range(0, n, w.grain):
    ...     w.write(at, range(at, min(at + w.grain, n)))
    >>> l.to_py(host.call("last", w.seal()))
    99999
    """
    def __new__(cls, _token: Never, /) -> Self: ...                             # l.Writer() is a TypeError: a writer starts from a Spec
    @property                                                                   # the write unit: a write covers whole grains (or the tail)
    def grain(self) -> int:                                                     # l_build_out.grain: lanes per grain; 0: stream or consumed
        """Lanes in a grain. Writes to a fixed writer cover whole grains, except
        the one that reaches the end. 0 for a stream. The class shows it.
        """
    @property                                                                   # the lanes' l.Type, from the Spec
    def type(self) -> int:                                                      # l_spec.type: the lanes' Type
        """The lane type, as in the ``Spec``. The class shows it."""
    def write(self, off: int, data: _Lanes) -> None:                            # l_write: lanes at off; Overlap; RangeError: not whole grains
        """Write lanes at ``off``. A stream appends them, and takes 0 there.

        Owner: data is copied.
        Errors: TypeMismatch, RangeError for a part of a grain or lanes past the
            end, Overlap, ArgError for a stream with an offset, WrongThread for
            a stream.
        Thread: any for a fixed writer, owner for a stream.
        Since: ABI 5.

        >>> w = ctx.build(l.Spec(l.F64, mode=l.STREAM))
        >>> isinstance(w, l.Writer)
        True
        >>> w.write(0, [1.5, 2.5]); w.write(0, [3.5])
        >>> w.type == l.F64, w.grain, list(ctx.span(w.seal(), l.F64))
        (True, 0, [1.5, 2.5, 3.5])
        """
    def nulls(self, off: int, len: int) -> None:                                # l_nulls: len nulls at off; Overlap and RangeError as write
        """Write ``len`` nulls, by the rules of ``write``.

        Owner: nothing to release.
        Errors: those of ``write``.
        Thread: as ``write``.
        Since: ABI 5.

        >>> w = ctx.build(l.Spec(l.I64, mode=l.STREAM))
        >>> w.write(0, [5]); w.nulls(0, 1)
        >>> host.query(".Q.s1", w.seal())
        '5 0N'
        """
    def seal(self) -> Val:                                                      # l_seal: the vector, owned; Incomplete, WrongThread, Busy
        """Finish the vector and publish it.

        Owner: the vector is yours; the writer has ended, also after an error.
        Errors: Incomplete if a grain isn't written, EngineError or LimitError
            if the attribute doesn't hold, ArgError for a writer that has ended,
            Busy while a write runs, WrongThread.
        Thread: owner, after every write has returned.
        Since: ABI 5.

        >>> w = ctx.build(l.Spec(l.I64, len=3)); w.write(0, [1, 2, 3])
        >>> ctx.info(w.seal()).len
        3
        """
    def abort(self) -> None:                                                    # l_abort: discard; WrongThread keeps it; Busy mid-write
        """Discard the writer and what was written.

        Owner: ends the writer. One that has ended already stays as it is.
        Errors: Busy while a write runs, WrongThread.
        Thread: owner.
        Since: ABI 5.

        >>> w = ctx.build(l.Spec(l.I64, len=1000)); w.abort()
        """
# ---- connections
@final                                                                          # not subclassable or constructible; Ctx.open makes them
class Conn:                                                                     # l_conn: owned; close(), with or GC frees it; keeps Ctx alive
    """A connection (l_conn) of a context, from ``Ctx.open``; owner only.

    Queries go to this process's interpreter (HOST) or to an L process.
    Values it returns belong to the context and outlive the connection.
    ``close()``, ``with`` or garbage collection close it, and ``Ctx.stop()``
    closes every one. A call on it releases the GIL while it waits.

    Since: ABI 5.

    >>> with ctx.open(l.HOST) as conn: type(conn) is l.Conn, conn.query("6*7")
    (True, 42)
    """
    def __new__(cls, _token: Never, /) -> Self: ...                             # l.Conn() is a TypeError: connections belong to a context
    def eval(self, source: _Name) -> Val:                                       # l_eval: owned; EngineError, RemoteError, LimitError, Timeout
        """Run L source and wait for its value.

        In an embedded L, messages that the source sends with ``neg[h]`` don't
        make the call wait: what the other side can't take yet leaves with
        later calls and in ``pump``.

        Owner: the value is yours.
        Errors: EngineError on HOST and RemoteError over IPC, with L's text.
            Timeout after io_ms, Closed or IOFailure for a lost connection.
            ArgError for a NUL in the source.
        Thread: owner.
        Since: ABI 5.

        >>> ctx.unbox(host.eval("sum til 5"), l.I64)
        10
        """
    def call(self, target: _Name | Val, *args: Val) -> Val:                     # l_call: name, or HOST fn Val
        """Apply a function to values and wait for the result.

        The target is a global's name, or on HOST and WATCH a function value.

        Owner: the result is yours, the arguments stay yours.
        Errors: those of ``eval``, ArgError for a name such as "+", RangeError
            for more than 8 arguments, Unsupported for a function value over
            IPC.
        Thread: owner.
        Since: ABI 5.

        >>> v = ctx.array(l.I64, [1, 2, 3]); square = host.eval("{x*x}")
        >>> ctx.unbox(host.call("sum", v), l.I64)
        6
        >>> list(ctx.span(host.call(square, v), l.I64))
        [1, 4, 9]
        """
    def send(self, name: _Name, *args: Val) -> None:                            # l_send: async; once written; IPC only
        """Send an asynchronous call. There is no reply.

        It returns once the message is written, not once L has read it. What L
        hasn't read when it ends is lost, and for a while later sends may
        still raise nothing. Only the reply to a ``call`` or ``eval`` on the
        same connection shows that all before it has arrived.

        Owner: the arguments stay yours.
        Errors: Unsupported on HOST and WATCH, ArgError and RangeError as
            ``call``. Timeout, IOFailure or Closed for a failed write, which
            closes the connection.
        Thread: owner.
        Since: ABI 5.

        >>> with ctx.open(l.LOCAL, port=5010) as conn:
        ...     conn.send("set", ctx.atom(l.SYM, "sent"), ctx.atom(l.I64, 42))
        ...     conn.query("sent")
        42
        """
    def recv(self, ms: int | None = None) -> Val | bool:                        # An IPC message or WATCH readiness, with an optional timeout
        """Receive one asynchronous message.

        ``None`` and 0 wait without a limit, NO_WAIT only looks. On a WATCH
        connection it runs L's event loop, as ``pump``, and answers a bool.

        A signal doesn't end the wait. Python's handler for it runs, and the
        wait goes on for what is left of ms, unless the handler raises: Ctrl-C
        is a KeyboardInterrupt, and the connection stays open. In an L started
        with SIGNALS, Ctrl-C ends a watch's wait with the EngineError ``stop``
        instead, and the watch can be used again. A connection waits on there,
        and the next query fails with ``stop``.

        Owner: the message is yours.
        Errors: Again and Timeout, which keep the connection. Unsupported on
            HOST, LimitError for a message that is too large, Closed or
            IOFailure for a lost connection, Busy in a watch callback.
        Thread: owner.
        Since: ABI 5.

        >>> with ctx.open(l.LOCAL, port=5010) as conn:
        ...     conn.send("sdk_echo", ctx.atom(l.I64, 7))  # comes back
        ...     ctx.unbox(conn.recv(5000), l.I64)
        7
        """
    def pump(self, ms: int = -1) -> bool:                                       # recv on a WATCH (ms WAIT_FOREVER); else Unsupported
        """Run one pass of L's event loop: every descriptor that L reads.

        False means that ms is over and nothing was ready. Signals are as in
        ``recv``.

        Owner: a bool: whether any was ready.
        Errors: Unsupported on a connection that isn't a WATCH, Busy in a watch
            callback, Closed once the watch has ended.
        Thread: owner.
        Since: ABI 5.

        >>> import os
        >>> reader, writer = os.pipe()
        >>> def read(ctx, host, fd): print(os.read(fd, 64))
        >>> with ctx.open(l.WATCH, fd=reader, watch=read) as feed:
        ...     _ = os.write(writer, b"tick")
        ...     feed.pump(1000)
        b'tick'
        True
        >>> os.close(writer)  # the watch has closed the reader
        """
    @overload                                                                   # format=None picks this overload
    def query(self, src: _Name | Val, *args: object,                            # eval src; call it if src is a Val or args are given
        format: None = None) -> Any:                                            # to_py(reply): scalars, arrays, str, list, dict or None
        """``eval`` or ``call``, and the result as Python objects.

        Arguments go through ``from_py``. ``format`` is None for plain objects,
        or "numpy", "arrow", "pandas" or "polars".

        Owner: a new Python object.
        Errors: those of ``call`` and ``to_py``. A wrong format is a ValueError,
            and nothing is sent.
        Thread: owner.
        Since: ABI 5.

        >>> host.query("select from ([]sym:`a`b;qty:4 2) where qty>1")
        {'sym': ['a', 'b'], 'qty': array([4, 2])}
        >>> host.query("mod", 17, 5)
        2
        >>> frame = host.query("([]sym:`a`b;qty:4 2)", format="pandas")
        >>> type(frame).__name__, frame.shape, int(frame["qty"].sum())
        ('DataFrame', (2, 2), 6)
        """
    @overload                                                                   # format="numpy" picks this overload
    def query(self, src: _Name | Val, *args: object,                            # owner only; the GIL is released while the query runs
        format: Literal["numpy"]) -> _Numpy: ...                                # an array; a table: a dict of arrays; else as to_py
    @overload                                                                   # format="arrow" picks this overload
    def query(self, src: _Name | Val, *args: object,                            # eval's and call's errors: EngineError, RemoteError, Closed
        format: Literal["arrow"]) -> _Arrow: ...                                # an Array; a table: a Table, its keys named in b"l.keys"
    @overload                                                                   # format="pandas" picks this overload
    def query(self, src: _Name | Val, *args: object,                            # the reply converts through to_arrow
        format: Literal["pandas"]) -> _Pandas: ...                              # a Series; a table: a DataFrame, a keyed one indexed by keys
    @overload                                                                   # format="polars" picks this overload
    def query(self, src: _Name | Val, *args: object,                            # through to_arrow; Polars builds its own string views
        format: Literal["polars"]) -> _Polars: ...                              # a Series; a table: a DataFrame, key columns first
    @overload                                                                   # format unknown until run time
    def query(self, src: _Name | Val, *args: object,                            # format is checked before the query runs: ValueError
        format: str | None = None) -> Any: ...                                  # the converter's result; eval and call's errors
    def sock(self) -> int:                                                      # l_sock: the fd, lent for readiness only; IPC or WATCH
        """The descriptor, to wait until it is readable.

        Owner: lent: don't read, write or close it.
        Errors: Unsupported on HOST, Closed once the connection has ended.
        Thread: owner.
        Since: ABI 5.

        >>> with ctx.open(l.LOCAL, port=5010) as conn: conn.sock() > 2
        True
        """
    def fileno(self) -> int:                                                    # sock, under the name select and selectors use
        """``sock`` under the name that ``select`` and ``selectors`` look for.

        Owner: lent, as ``sock``.
        Errors: those of ``sock``.
        Thread: owner.
        Since: ABI 5.

        >>> import select
        >>> with ctx.open(l.LOCAL, port=5010) as conn:
        ...     conn.send("sdk_echo", ctx.atom(l.I64, 8))
        ...     ready, _, _ = select.select([conn], [], [], 5)
        ...     ready == [conn], conn.fileno() == conn.sock()
        (True, True)
        """
    def close(self) -> None:                                                    # l_close: values stay valid; again no-op; WrongThread, Busy
        """Close the connection. Values that it returned stay valid.

        Owner: ends the connection. Closing it again does nothing.
        Errors: Busy while a call on it runs, WrongThread.
        Thread: owner.
        Since: ABI 5.

        >>> conn = ctx.open(l.HOST); v = conn.eval("42"); conn.close()
        >>> ctx.unbox(v, l.I64)
        42
        """
    def __enter__(self) -> Self: ...                                            # with: the connection itself
    def __exit__(self, _kind: type[BaseException] | None,                       # Close the connection on exit
        _error: BaseException | None, _trace: TracebackType | None,             # Keep the exception and traceback available to the caller
    ) -> None: ...                                                              # None: an exception propagates
# ---- contexts
@final                                                                          # not subclassable or constructible; start makes them
class Ctx:                                                                      # l_ctx: a context, owned by the thread that called start
    """A value context (l_ctx), from ``start``, owned by its thread.

    Owner-only calls raise ``WrongThread`` on other threads; ``info``,
    ``unbox``, a borrowing ``span`` and ``read`` run on any thread. A
    ``Val``, ``Conn`` or ``Writer`` keeps its context alive. ``stop()`` or
    leaving a ``with`` block stops any context; garbage collection on the
    owner stops only a client one. An embedded context is one per process
    and its stop is final: no later ``start(EMBED)`` succeeds. After stop
    every use raises ``Closed``. Calls that block or run a query release
    the GIL.

    Since: ABI 5.

    >>> with l.start() as client:
    ...     v = client.array(l.I64, [1, 2])
    ...     type(client) is l.Ctx, client.info(v).len
    (True, 2)
    """
    def __new__(cls, _token: Never, /) -> Self: ...                             # l.Ctx() is a TypeError: start picks the mode and provider
    def stop(self) -> None:                                                     # l_stop: frees all, or at the last span's end; WrongThread, Busy
        """End the context and all that belongs to it.

        It doesn't wait for other processes. What ``neg[h]`` in an embedded L
        still has to send goes out as far as the other side takes it at once.
        The rest is lost, and L prints how many bytes. To be sure that all has
        arrived, ask each ``h`` first: ``host.eval('h"1"')`` comes back once
        the other side has handled the messages before it. ``neg[h][]`` waits
        only until all is sent: what the other side hasn't read when it ends is
        lost.

        Owner: ends the context. A Lease stays, and so do the lanes of a view
            that ``span`` lent. Stopping it again does nothing.
        Errors: Busy while a call of the context runs: in ``fill``, ``pfor``, a
            watch callback, or a destructor that runs during a call.
            WrongThread.
        Thread: owner.
        Since: ABI 5.

        >>> client = l.start(); v = client.atom(l.I64, 1); client.stop()
        >>> v
        l.Val(released)
        """
    def __enter__(self) -> Self: ...                                            # with: the context itself
    def __exit__(self, _kind: type[BaseException] | None,                       # Stop the context on exit
        _error: BaseException | None, _trace: TracebackType | None,             # Keep the exception and traceback available to the caller
    ) -> None: ...                                                              # None: an exception propagates
    def open(self, endpoint: int,                                               # Open on the owner thread with a member of Endpoint
        address: _Path | None = None, port: int = 0,                            # TCP host and port, or a socket path with port zero
        user: _Name | None = None, password: _Name | None = None,               # Optional login credentials
        connect_ms: int | None = 0,                                             # connect, login: 0 is 10 s; None, WAIT_FOREVER: no bound
        io_ms: int | None = 0,                                                  # 0: no reply deadline, 30 s sends; None, WAIT_FOREVER: none
        wire: int = 0, flags: int | None = None,                                # IPC format and connection flags
        fd: int = -1,                                                           # WATCH: the readable fd, handed to L (yours still if open fails)
        watch: Callable[[Ctx, Conn, int], int | None] | None = None,            # WATCH: fn(ctx, host, fd)
        keep_fd: bool = False) -> Conn:                                         # A watch with keep_fd borrows the descriptor
        """Open a connection: ``l.Endpoint`` lists the ways.

        Waits are in milliseconds: connect_ms 0 is ten seconds, io_ms 0 waits
        for a reply without a limit and 30 seconds for a stuck send, None has no
        limit. A WATCH takes ``fd`` and ``watch(ctx, host, fd)``, which L calls
        when fd is readable. Return None or AGAIN to go on, CLOSED to end. Any
        other result but 0 is an error, True too, since it counts as 1: L
        prints it and ends the watch, as it does if watch raises. The
        ctx and host that watch gets, and every value it makes, end when it
        returns; ``ctx.span`` raises CopyRequired there, so use ``ctx.read``.

        Owner: the connection is yours; close it or use ``with``. A watch closes
            fd when it ends, unless keep_fd is true or fd is a standard stream,
            0 to 2. If ``open`` fails, fd stays open and is still yours.
        Errors: IOFailure if nobody listens, Timeout, RemoteError for a refused
            login, ArgError for options that don't fit, Unsupported for HOST and
            WATCH on a client. For a descriptor: ArgError below 3, RangeError
            from 1010 on, Busy if L reads it already.
        Thread: owner.
        Since: ABI 5.

        >>> with ctx.open(l.TCP, "127.0.0.1", 5010, connect_ms=9000) as conn:
        ...     conn.query("1+2")
        3
        """
    def keep(self, val: Val) -> Val:                                            # l_keep: another owned handle on the same value; owner only
        """A second handle to the same value. The data isn't copied.

        Owner: the new handle is yours, apart from val.
        Errors: ArgError for a dropped value or one of another context.
        Thread: owner.
        Since: ABI 5.

        >>> v = ctx.array(l.I64, [1, 2]); twin = ctx.keep(v); ctx.drop(v)
        >>> list(ctx.span(twin, l.I64))
        [1, 2]
        """
    def drop(self, val: Val) -> None:                                           # l_drop: the handle ends now, a span keeps the lanes; WrongThread
        """Release a value now, not when Python collects it.

        Owner: ends the handle. A span of it keeps the lanes until it ends.
        Errors: ArgError for a value of another context, WrongThread.
        Thread: owner.
        Since: ABI 5.

        >>> v = ctx.array(l.I64, [1, 2]); ctx.drop(v)
        >>> try: ctx.info(v)
        ... except l.ArgError: print("gone")
        gone
        """
    def info(self, val: Val) -> Meta:                                           # l_info: kind, type, attr, flags, len; any thread
        """The kind, type, attribute, flags and length of a value.

        Owner: a copy.
        Errors: ArgError for a dropped value.
        Thread: any.
        Since: ABI 5.

        >>> m = ctx.info(host.eval("`s#1 2 3f"))
        >>> (m.kind, m.type, m.attr, m.len) == (l.VECTOR, l.F64, l.SORTED, 3)
        True
        """
    def item(self, seq: Val, index: int) -> Val:                                # l_item: an owned element; RangeError
        """One item of a vector or list, as a value.

        Owner: the item is yours.
        Errors: RangeError past the end, TypeMismatch for an atom, a dictionary
            or a table.
        Thread: owner.
        Since: ABI 5.

        >>> host.query(".Q.s1", ctx.item(host.eval("(1 2 3;`a)"), 0))
        '1 2 3'
        """
    @overload                                                                   # type BOOL: 0 or 1; ArgError, or OverflowError outside 0..255
    def atom(self, type: _BoolType, value: int) -> Val:                         # l_atom: a new owned atom
        """Make an atom of a type from a Python value.

        Dates and times are numbers: days, months or nanoseconds, as ``Type``
        says.

        Owner: the atom is yours.
        Errors: TypeMismatch for ANY and ENUM, ArgError for a NUL in a symbol,
            TypeError or OverflowError for a value that doesn't fit.
        Thread: owner.
        Since: ABI 5.

        >>> day = ctx.atom(l.DATE, 9497); name = ctx.atom(l.SYM, "IBM")
        >>> l.to_py(day, datetime=True), l.to_py(name)
        (datetime.date(2026, 1, 1), 'IBM')
        """
    @overload                                                                   # an integer or integer temporal type
    def atom(self, type: _IntType, value: int) -> Val: ...                      # l_atom: L's epoch and units
    @overload                                                                   # a float type: F32, F64 or DATETIME
    def atom(self, type: _FloatType, value: float) -> Val: ...                  # l_atom: DATETIME in days
    @overload                                                                   # type CHAR: value is exactly one byte
    def atom(self, type: Literal[Type.CHAR], value: _Name) -> Val: ...          # l_atom: one byte
    @overload                                                                   # type GUID: a uuid.UUID or 16 bytes
    def atom(self, type: Literal[Type.GUID],                                    # Accept a UUID or exactly 16 bytes
        value: uuid.UUID | bytes) -> Val: ...                                   # a new owned atom
    @overload                                                                   # type SYM: a name, str or bytes
    def atom(self, type: Literal[Type.SYM], value: _Name) -> Val: ...           # l_atom: a symbol
    @overload                                                                   # a type known at run time
    def atom(self, type: int, value: object) -> Val: ...                        # TypeMismatch; owner only
    @overload                                                                   # type BOOL: unbox gives a Python bool
    def unbox(self, atom: Val, type: _BoolType) -> bool:                        # l_unbox: a copy
        """The Python value of an atom, whose type must be exactly ``type``.

        Owner: a new object. A GUID, CHAR or SYM comes as bytes.
        Errors: TypeMismatch for another type, a non-atom or an enum atom.
        Thread: any.
        Since: ABI 5.

        >>> ctx.unbox(host.eval("6*7"), l.I64)
        42
        """
    @overload                                                                   # an integer or integer temporal type
    def unbox(self, atom: Val, type: _IntType) -> int: ...                      # l_unbox: L's epoch and units
    @overload                                                                   # a float type: F32, F64 or DATETIME
    def unbox(self, atom: Val, type: _FloatType) -> float: ...                  # l_unbox: DATETIME in days
    @overload                                                                   # CHAR, GUID or SYM
    def unbox(self, atom: Val, type: _BytesType) -> bytes: ...                  # 1 byte, 16 bytes, a name
    @overload                                                                   # a type known at run time
    def unbox(self, atom: Val, type: int) -> bool | int | float | bytes: ...    # Require the atom's own type on any thread
    def array(self, type: int, data: _Lanes, attr: int = 0) -> Val:             # Copy the lanes into a new vector and apply attr
        """Make a vector from a buffer or any iterable. The lanes are copied.

        Owner: the vector is yours.
        Errors: EngineError if the attribute doesn't hold, TypeMismatch for ANY
            and ENUM, BufferError for a buffer with gaps, TypeError or
            OverflowError for a value that doesn't fit.
        Thread: owner.
        Since: ABI 5.

        >>> v = ctx.array(l.F64, [1.5, 2.5], l.SORTED)
        >>> l.to_py(host.call("max", v))
        2.5
        """
    @overload                                                                   # owned False: borrow
    def span(self, vec: Val, type: int, owned: Literal[False] = False           # type: vec's own, else TypeMismatch
    ) -> memoryview:                                                            # read-only, holds vec; CopyRequired: use read
        """Lend the lanes of a vector as a read-only memoryview, without a copy.

        With ``owned=True`` take them out of the context: the value ends, and
        the Lease holds the lanes.

        Owner: a view keeps the lanes, also after ``drop`` and ``stop``: their
            memory goes back when the last view ends. A Lease is yours.
        Errors: TypeMismatch for another type or a non-vector. CopyRequired for
            symbols and compressed vectors, and to take a vector that is shared
            or under 1 MiB: use ``read``.
        Thread: any to lend, owner to take.
        Since: ABI 5.

        >>> view = ctx.span(host.eval("3 4 5"), l.I64)
        >>> view[2], view.readonly
        (5, True)
        """
    @overload                                                                   # owned True: transfer
    def span(self, vec: Val, type: int, owned: Literal[True]) -> Lease: ...     # Transfer the vector on its owner thread
    @overload                                                                   # owned known at run time
    def span(self, vec: Val, type: int,                                         # False borrows a view, True transfers the lanes
        owned: bool = False) -> memoryview | Lease: ...                         # a view or a Lease
    @overload                                                                   # type SYM: names, not lanes
    def read(self, vec: Val, off: int, type: Literal[Type.SYM], len: int,       # type: SYM, which must be vec's type
        out: None = None) -> _Names:                                            # each name copied to bytes
        """Copy ``len`` lanes from ``off`` on. It works for every vector.

        Without ``out`` it returns bytes, or a list of bytes for symbols. With a
        writable buffer it fills and returns that.

        Owner: the copy is yours.
        Errors: RangeError past the end, TypeMismatch for another type or a
            non-vector.
        Thread: any.
        Since: ABI 5.

        >>> v = host.eval("10 20 30")
        >>> memoryview(ctx.read(v, 1, l.I64, 2)).cast("q").tolist()
        [20, 30]
        >>> ctx.read(host.eval("`IBM`MSFT"), 0, l.SYM, 2)
        [b'IBM', b'MSFT']
        """
    @overload                                                                   # type SYM with out: symbols have no lanes to write
    def read(self, vec: Val, off: int, type: Literal[Type.SYM], len: int,       # ArgError before any l_read; nothing comes back
        out: Buffer) -> Never: ...                                              # always raises
    @overload                                                                   # type ANY: no vector has it
    def read(self, vec: Val, off: int, type: Literal[Type.ANY], len: int,       # l_read: TypeMismatch; nothing comes back
        out: Buffer | None = None) -> Never: ...                                # always raises
    @overload                                                                   # a fixed-width type
    def read(self, vec: Val, off: int, type: _FixedType, len: int,              # type: vec's own, else TypeMismatch
        out: None = None) -> bytes: ...                                         # RangeError past the end; any thread
    @overload                                                                   # out given: fixed lanes copied into it
    def read(self, vec: Val, off: int, type: int, len: int, out: _B) -> _B: ... # Copy fixed-width lanes into the writable buffer
    @overload                                                                   # type known at run time
    def read(self, vec: Val, off: int, type: int, len: int,                     # Read bytes or individual symbol names
        out: None = None) -> bytes | _Names: ...                                # TypeMismatch unless type is vec's
    def list(self, items: Iterable[Val]) -> Val:                                # l_list: owned; items stay yours
        """Make a list of values of any kinds.

        The items are read to their end first, so an iterator that never ends
        fills the memory.

        Owner: the list is yours, the items stay yours.
        Errors: ArgError for a dropped item or one of another context, TypeError
            for an item that is no ``Val``.
        Thread: owner.
        Since: ABI 5.

        >>> host.query(".Q.s1", ctx.list([host.eval("1 2"), host.eval("`a")]))
        '(1 2;`a)'
        """
    def dict(self, keys: Val, vals: Val) -> Val:                                # l_dict: keys!vals, owned
        """Make a dictionary of two sequences, or a keyed table of two tables.

        Owner: the result is yours, the inputs stay yours.
        Errors: RangeError for different lengths, TypeMismatch for other kinds.
        Thread: owner.
        Since: ABI 5.

        >>> l.to_py(ctx.dict(host.eval("`a`b"), host.eval("10 20")))
        {'a': 10, 'b': 20}
        """
    def parts(self, value: Val) -> tuple[Val, Val]:                             # l_parts: two owned halves
        """Split a value in two: keys and values, key and value table, names and
        columns, or the symbols and I32 codes of an enum.

        Owner: both parts are yours.
        Errors: TypeMismatch for a value without parts.
        Thread: owner.
        Since: ABI 5.

        >>> names, columns = ctx.parts(host.eval("([]a:1 2;b:3 4)"))
        >>> l.to_py(names), host.query(".Q.s1", columns)
        (['a', 'b'], '(1 2;3 4)')
        """
    def table(self, fields: _Fields, keys: int = 0) -> Val:                     # l_table: first keys key it
        """Make a table from pairs of a name and a column, or from a dict.

        The first ``keys`` columns become the key. A name that repeats gets a
        number: a, a1, a2.

        Owner: the table is yours, the columns stay yours.
        Errors: ArgError for columns of different lengths, an empty name, or no
            column besides the key. TypeMismatch for a column that isn't a
            sequence.
        Thread: owner.
        Since: ABI 5.

        >>> v = ctx.array(l.I64, [1, 2])
        >>> host.query(".Q.s1", ctx.table([("a", v), ("a", v)]))
        '+`a`a1!(1 2;1 2)'
        """
    def field(self, table: Val, name: _Name) -> Val:                            # l_field: an owned column; Missing
        """One column of a table, by its name.

        Owner: the column is yours.
        Errors: Missing, TypeMismatch for a value that isn't a table, ArgError
            for an empty name.
        Thread: owner.
        Since: ABI 5.

        >>> qty = ctx.field(host.eval("([]sym:`a`b;qty:10 20)"), "qty")
        >>> list(ctx.span(qty, l.I64))
        [10, 20]
        """
    def enums(self, name: _Name, codes: _Lanes, attr: int = 0) -> Val:          # Index a global symbol list with int32 codes, INT32_MIN for null
        """Make an enum vector: codes from 0 into a global list of symbols.

        The smallest I32 is the null.

        Owner: the vector is yours; the symbols stay L's global.
        Errors: ArgError if the global doesn't exist or the attribute doesn't
            hold, RangeError for a code past its end, Unsupported on a client.
        Thread: owner.
        Since: ABI 5.

        >>> _ = host.eval("side:`buy`sell")
        >>> l.to_py(ctx.enums("side", [1, 0, 1]))
        ['sell', 'buy', 'sell']
        """
    def dumps(self, val: Val, wire: int = 0) -> Val:                            # l_dumps: an IPC frame, a byte vector
        """Encode a value as one IPC frame.

        Owner: the frame, a byte vector, is yours.
        Errors: TypeMismatch for a value that is or holds a function, LimitError
            for a frame that is too large.
        Thread: owner.
        Since: ABI 5.

        >>> frame = ctx.dumps(ctx.atom(l.I64, 1), l.CLASSIC)
        >>> bytes(ctx.span(frame, l.BYTE)).hex()
        '0100000011000000f90100000000000000'
        """
    def loads(self, data: _Lanes) -> Val:                                       # l_loads: a value from frame bytes, owned
        """Decode one IPC frame, of either format.

        Owner: the value is yours and keeps nothing of data.
        Errors: ArgError for anything but one whole frame, RemoteError for a
            frame that carries an error, LimitError for one that is too large.
        Thread: owner.
        Since: ABI 5.

        >>> frame = bytes.fromhex("0100000011000000f90100000000000000")
        >>> ctx.unbox(ctx.loads(frame), l.I64)
        1
        """
    def build(self, spec: Spec | tuple[int, int, int, int]) -> Writer:          # l_build: a new owned Writer for spec
        """Start a writer, which makes one vector in parts.

        Owner: the writer is yours until ``seal`` or ``abort``.
        Errors: ArgError for a stream with a length or an unknown mode,
            TypeMismatch for ANY and ENUM, LimitError for too many lanes.
        Thread: owner.
        Since: ABI 5.

        >>> w = ctx.build(l.Spec(l.I64, l.SORTED, l.STREAM))
        >>> w.write(0, [1, 2]); w.write(0, [3])
        >>> ctx.info(w.seal()).attr == l.SORTED
        True
        """
    def fill(self, type: int, len: int, attr: int,                              # Fill zeroed lanes once on the owner, then apply attr
        fn: Callable[[memoryview], object],                                     # a writable view, ended when fn returns
    ) -> Val:                                                                   # owned; CallbackError or fn's own l.Error, __cause__ fn's error
        """Make a vector whose lanes ``fn`` writes, in place.

        ``fn(view)`` gets a writable memoryview of zeroed lanes, once. The view
        ends when fn returns. Inside a watch callback the view is Python's own
        memory, and L copies it when fn returns.

        Owner: the vector is yours.
        Errors: what fn raises as an ``l.Error``, CallbackError for any other
            exception and for a buffer made from the view, such as an ndarray,
            that lives on after fn. EngineError if the attribute doesn't hold,
            TypeMismatch for SYM, ANY and ENUM.
        Thread: owner. fn runs on it.
        Since: ABI 5.

        >>> def squares(view):
        ...     for i in range(len(view)): view[i] = i * i
        >>> host.query(".Q.s1", ctx.fill(l.I64, 5, l.NONE, squares))
        '0 1 4 9 16'
        """
    def pfor(self, len: int, grain: int,                                        # Split [0, len) into ranges of up to grain items
        fn: Callable[[int, int], object],                                       # holds the GIL; the first failure stops
    ) -> None:                                                                  # CallbackError or fn's own l.Error, __cause__ fn's error
        """Run ``fn(begin, end)`` over the range up to ``len``, in pieces.

        Pieces of at most ``grain`` run in parallel only on L's interpreter
        thread, in a client context there too. Elsewhere, and always with
        l-client, they run one after another. Python code takes turns, because
        it holds the GIL: this pays off for functions that release it.

        Owner: nothing to release.
        Errors: the first that fn raises, CallbackError if that isn't an
            ``l.Error``, ArgError for a grain of 0.
        Thread: owner. fn may run on several, as above, and must make no owner
            call.
        Since: ABI 5.

        >>> done = []
        >>> ctx.pfor(10, 4, lambda begin, end: done.append((begin, end)))
        >>> sorted(done)
        [(0, 4), (4, 8), (8, 10)]
        """
    def __repr__(self) -> str: ...                                              # "l.Ctx(CLIENT|EMBED, live|stopped)"
def start(mode: int = 0, workers: int = 0, flags: int = 0,                      # Default to CLIENT, only EMBED accepts workers and flags
    home: _Path | None = None) -> Ctx:                                          # Set the embedded home directory at startup
    """Start a context. This thread becomes its owner.

    ``l.start()`` makes a client. ``l.start(l.EMBED)`` runs L in this process,
    once, and takes ``workers``, ``flags`` and ``home``. 0 workers takes the
    number in the environment variable L_NW, or else one for each physical core,
    at most 48. home is L's home directory: without it LHOME, or else $HOME/l/,
    or else the working folder.

    Owner: the context is yours; stop it or use ``with``.
    Errors: Busy for a second embedded context, Closed for one after a stop,
        Unsupported for EMBED with the l-client wheel, ArgError for a client
        with options, RangeError for more than 32767 workers.
    Thread: any.
    Since: ABI 5.

    >>> with l.start() as client:
    ...     client.info(client.array(l.I64, [1, 2, 3])).len
    3
    """
# ---- Layer 2: conversions over the mirror
class Sym(str):                                                                 # a str from_py makes a symbol; a plain str is a char vector
    """A str that ``from_py`` makes a symbol; a plain str is a char vector.

    Since: ABI 5.

    >>> l.to_py(l.from_py(ctx, l.Sym("IBM"))), type(l.Sym("IBM")).__name__
    ('IBM', 'Sym')
    """
@overload                                                                       # format=None picks this overload
def to_py(val: Val, format: None = None,                                        # an L value as Python objects
    *, datetime: bool = False) -> Any:                                          # scalars, arrays, str, list, dict; TypeError for no Val
    """Convert a value to Python objects.

    - Atom: a bool, int or float, a str for a char, a uuid.UUID for a GUID. A
      symbol is a str, or bytes if it isn't UTF-8. An enum atom stays a ``Val``.
    - Date or time: a NumPy datetime64 or timedelta64, or with ``datetime=True``
      Python's date, datetime or timedelta.
    - Char vector: a str. Symbol, enum and GUID vectors: a list of the atoms'
      objects. Any other vector: a read-only NumPy array.
    - List: a list. Dictionary: a dict. Table: a dict of columns. Keyed table: a
      pair of those, for the key and the rest.
    - Dictionary with a table for its values: each value is one row, as a dict.
      With a table for its key: each key is the tuple of one row's values.
    - The generic null ``::`` and a function: None.

    A null integer stays the smallest integer. ``format`` "numpy", "arrow",
    "pandas" or "polars" calls the function of that name instead. lPy converts
    differently: see its README.

    Owner: a new object. An array may share the lanes of the vector and then
        keeps them alive.
    Errors: ImportError without NumPy where an array is needed, ValueError
        for an unknown format, TypeMismatch for an enum vector of a client,
        TypeError for anything but a ``Val``.
    Thread: owner.
    Since: ABI 5.

    >>> l.to_py(host.eval("([]sym:`a`b;qty:10 20)"))
    {'sym': ['a', 'b'], 'qty': array([10, 20])}
    >>> l.to_py(host.eval("([]sym:`a`b;day:1 2)!10 20"))
    {('a', 1): 10, ('b', 2): 20}
    >>> l.to_py(host.eval("2026.01.02"), datetime=True)
    datetime.date(2026, 1, 2)
    """
@overload                                                                       # format="numpy" picks this overload
def to_py(val: Val, format: Literal["numpy"],                                   # to_numpy(val): borrows L's lanes where it can
    *, datetime: bool = False) -> _Numpy: ...                                   # an array; a table: a dict of arrays; else as to_py
@overload                                                                       # format="arrow" picks this overload
def to_py(val: Val, format: Literal["arrow"],                                   # to_arrow(val): Arrow buffers over L's lanes where it can
    *, datetime: bool = False) -> _Arrow: ...                                   # an Array; a table: a Table, its keys named in b"l.keys"
@overload                                                                       # format="pandas" picks this overload
def to_py(val: Val, format: Literal["pandas"],                                  # to_pandas(val): pd.ArrowDtype columns over to_arrow
    *, datetime: bool = False) -> _Pandas: ...                                  # a Series; a table: a DataFrame, a keyed one indexed by keys
@overload                                                                       # format="polars" picks this overload
def to_py(val: Val, format: Literal["polars"],                                  # to_polars(val): over to_arrow; Polars' own string views
    *, datetime: bool = False) -> _Polars: ...                                  # a Series; a table: a DataFrame, key columns first
@overload                                                                       # format known at run time
def to_py(val: Val, format: str | None = None,                                  # any other format: ValueError
    *, datetime: bool = False) -> Any: ...                                      # the converter's result
def from_py(ctx: Ctx, obj: object) -> Val:                                      # obj itself if a Val, else a new owned Val; TypeError: no L form
    """Convert a Python object to a value.

    - bool, int, float: an atom of BOOL, I64 or F64.
    - str: a char vector in UTF-8. ``l.Sym`` and bytes: a symbol.
    - datetime (in UTC), date, timedelta, time: TIMESTAMP, DATE, TIMESPAN, TIME.
      pandas' Timestamp and Timedelta keep their nanoseconds, and NaT is a null
      TIMESTAMP. uuid.UUID: a GUID.
    - List or tuple of one of these types: a vector. Any other: a list.
    - Dict of arrays or frame columns: a table. Any other dict, such as one of
      NumPy scalars or of whole frames: a dictionary, whose str keys become
      symbols.
    - NumPy, Arrow, pandas and Polars objects: as ``from_numpy`` and the others.
      bytearray and memoryview: as a NumPy array.
    - A ``Val``: itself.

    None has no counterpart. lPy converts differently: see its README.

    Owner: the value is yours.
    Errors: TypeError for None and other objects without a counterpart in L,
        OverflowError for an int beyond 64 bits, ValueError for a datetime
        outside 1707-09-22 to 2292-04-10 and for a time with a part of a
        millisecond (send a timedelta), and those of ``from_numpy``.
    Thread: owner.
    Since: ABI 5.

    >>> v = l.from_py(ctx, [l.Sym("a"), l.Sym("b")])
    >>> host.query(".Q.s1", v), host.query(".Q.s1", "text")
    ('`a`b', '"text"')
    """
def to_numpy(val: Val) -> _Numpy:                                               # read-only; borrows l_span lanes, else l_read
    """Convert a vector to a read-only ndarray, or a table to a dict of them.

    Numbers, bytes, chars and timespans aren't copied where L can lend them.
    Other dates and times, symbols, GUIDs, enums and stored vectors are. A keyed
    table is a pair of dicts. Other values convert as with ``to_py``.

    Owner: a new object. An array may share the lanes of the vector and then
        keeps them alive.
    Errors: ImportError without NumPy, TypeMismatch for an enum vector of a
        client, TypeError for anything but a ``Val``.
    Thread: owner.
    Since: ABI 5.

    >>> l.to_numpy(host.eval("1.5 2.5"))
    array([1.5, 2.5])
    """
def from_numpy(ctx: Ctx,                                                        # l_array's copy, after any rewrite; a masked array's mask: nulls
    obj: npt.ArrayLike | dict[str, Any] | dict[bytes, Any]                      # a dict of name: array is a table
    | dict[str | bytes, Any]) -> Val:                                           # Use the mapping's insertion order for table columns
    """Convert an ndarray to a vector, or a dict of them to a table.

    Strings become symbols, which L keeps for the life of the process. For text
    that seldom repeats pass a list of str to ``from_py``, which makes char
    vectors.
    A timedelta64 in minutes, seconds or milliseconds becomes a MINUTE, SECOND
    or TIME of 32 bits, and a longer one an infinite one: cast long durations to
    ``timedelta64[ns]``, which becomes a TIMESPAN.

    Owner: the value is yours. The lanes are copied.
    Errors: ImportError without NumPy, TypeError for a dtype without a
        counterpart in L, ValueError for an array that isn't one-dimensional, a
        masked boolean, an unsigned integer above the largest I64, and any other
        date or time that L can't hold exactly. It names the column and the
        value.
    Thread: owner.
    Since: ABI 5.

    >>> import numpy as np
    >>> l.to_py(host.call("sum", l.from_numpy(ctx, np.arange(5))))
    10
    """
def to_arrow(val: Val) -> _Arrow:                                               # Array over l_span lanes where it can, or a Table
    """Convert a vector to a pyarrow Array, or a table to a Table.

    Nulls of L become nulls, also those inside a list column. A table in a
    list is a list of structs, a dictionary with symbols as keys a struct, each
    value with its own type. Numbers, bytes,
    chars and timespans share L's lanes where L can lend them; booleans, dates,
    timestamps and symbols are copied. A keyed table keeps the names of its key
    columns in the schema.

    Owner: a new object, which may share the lanes.
    Errors: ImportError without pyarrow, TypeMismatch for an enum vector of
        a client, TypeError for anything but a ``Val``.
    Thread: owner.
    Since: ABI 5.

    >>> l.to_arrow(host.eval("([]a:1 2;b:`x`y)")).column_names
    ['a', 'b']
    """
def from_arrow(ctx: Ctx, obj: (                                                 # Copy lanes into the context after any chunk or type conversion
        pa.Array | pa.ChunkedArray | pa.Table | pa.RecordBatch                  # a pyarrow Array, ChunkedArray, Table or RecordBatch
        | _ArrowStream | _ArrowArray                                            # or any Arrow PyCapsule exporter
    )) -> Val:                                                                  # Null booleans and timezone-aware timestamps raise ValueError
    """Convert an Arrow array or table to a value.

    obj is a pyarrow Array, ChunkedArray, RecordBatch or Table, or any object
    that exports the Arrow C interface.

    A duration of any unit is a TIMESPAN, and so is a time64; a time32 is a
    SECOND or TIME. A dictionary column comes in as its values, a list column as
    a list of vectors, or of tables if its items are structs. A struct or a map
    is a dictionary for each row. Strings become symbols, which L keeps for the
    life of the process: pass text that seldom repeats to ``from_py`` as a list
    of str.
    A table from ``to_arrow`` is keyed again while its key columns are still the
    first ones, in their order. Else it is a plain table.

    Owner: the value is yours. The lanes are copied.
    Errors: ArgError for key columns alone, ImportError without pyarrow,
        TypeError for a type without a counterpart in L or an ``l.*`` column
        with other lanes than L's,
        ValueError for a timestamp with a time zone or outside 1707-09-22 to
        2292-04-10, for a null boolean and for a null in place of a list. It
        names the column and the value.
    Thread: owner.
    Since: ABI 5.

    >>> import pyarrow as pa
    >>> host.query(".Q.s1", l.from_arrow(ctx, pa.table({"a": [1, None]})))
    '+(,`a)!,1 0N'
    """
def to_pandas(val: Val) -> _Pandas:                                             # to_arrow as pd.ArrowDtype columns, no copy
    """Convert a vector to a Series, or a table to a DataFrame.

    The columns are Arrow-backed (``pandas.ArrowDtype``) and copy only what
    ``to_arrow`` copies. The key of a keyed table becomes the index.

    Owner: a new object.
    Errors: ImportError without pandas or pyarrow, else as ``to_arrow``.
    Thread: owner.
    Since: ABI 5.

    >>> l.to_pandas(host.eval("([]a:1 2)"))["a"].sum() == 3
    True
    """
def from_pandas(ctx: Ctx, obj: pd.Series | pd.Index | pd.DataFrame) -> Val:     # via from_arrow; any named index level makes every level a key
    """Convert a Series or an Index to a vector, or a DataFrame to a table.

    An index with a name becomes the key of the table. Any other is left out.

    Owner: the value is yours. The data is copied.
    Errors: ImportError without pandas or pyarrow, else as ``from_arrow``.
    Thread: owner.
    Since: ABI 5.

    >>> import pandas as pd
    >>> host.query(".Q.s1", l.from_pandas(ctx, pd.DataFrame({"a": [1, 2]})))
    '+(,`a)!,1 2'
    """
def to_polars(val: Val) -> _Polars:                                             # to_arrow as Polars: buffers shared, strings get Polars' views
    """Convert a vector to a Polars Series, or a table to a DataFrame.

    It copies what ``to_arrow`` copies, and Polars its own form of strings. A
    keyed table becomes a frame with the key columns first.

    Owner: a new object.
    Errors: ImportError without Polars or pyarrow, else as ``to_arrow``.
    Thread: owner.
    Since: ABI 5.

    >>> l.to_polars(host.eval("([]a:1 2)")).shape
    (2, 1)
    """
def from_polars(ctx: Ctx, obj: pl.Series | pl.DataFrame) -> Val:                # through from_arrow; Polars' Arrow export may copy (strings)
    """Convert a Polars Series to a vector, or a DataFrame to a table.

    Owner: the value is yours. The data is copied.
    Errors: ImportError without Polars or pyarrow, else as ``from_arrow``.
    Thread: owner.
    Since: ABI 5.

    >>> import polars as pl
    >>> host.query(".Q.s1", l.from_polars(ctx, pl.DataFrame({"a": [1, 2]})))
    '+(,`a)!,1 2'
    """
