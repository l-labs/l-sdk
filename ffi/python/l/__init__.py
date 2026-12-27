"""L's native SDK for Python: the base mirror of l.h, and conversions over it.

The names are C's without the ``l_``/``L_`` prefix, with C's argument order,
statuses and ownership (C : Rust : Python, one mirror):

* constants: ``l.OK``, ``l.I64``, ``l.TCP``, ... and the IntEnum/IntFlag
  groups ``l.Status``, ``l.Type``, ``l.Kind``, ``l.Attr``, ``l.Endpoint``,
  ``l.Wire``, ``l.Mode``, ``l.Wait``, ``l.BuildMode``, ``l.StartFlag``,
  ``l.ConnFlag``, ``l.MetaFlag``, whose members equal the ints;
  ``l.ABI_VERSION`` and ``l.ERR_CAP`` are plain ints; ``l.PROVIDER`` names
  the library this build loads ("client": libl, "embed": libembedl);
* errors: ``l.Error(status, message)``, one subclass per failing status;
  most also inherit the Python built-in for the same failure, so ``except
  TimeoutError`` catches ``l.Timeout``;
* calls: ``l.start`` and the ``Ctx``, ``Conn``, ``Val``, ``Writer``, ``Meta``
  and ``Lease`` objects; ``l.Spec`` is l_spec, ``Ctx.build``'s argument;
* conversions (Layer 2, ``l/_convert.py``): ``l.to_py``/``l.from_py`` and
  the NumPy, Arrow, pandas and Polars pairs, ``l.Sym`` for a symbol, and
  ``Conn.query``, which runs a query and converts its reply.

Python callbacks (``Ctx.fill``, ``Ctx.pfor``) hold the GIL: pfor's Python
code never runs two ranges at once (their calls may interleave), and a
callback that releases the GIL (a NumPy kernel) can run in parallel.
``l_plugin_fn`` has no Python form: a plugin is a shared object that the
interpreter loads.

Lifetimes. A ``Val`` keeps its context alive; after ``Ctx.stop()`` every use
raises ``l.Closed``. A ``Val`` collected on another thread is queued and freed
by the owner's next call (close and stop drain the queue). A borrowed span (a
read-only memoryview) holds its value; ``stop()`` closes the context at once
and frees it when the last such view ends (when that view ends on another
thread, at the owner's next call on the context). A fill view ends when its
callback returns, as l.h's lanes do: read the result through ``Ctx.span``. A
buffer made from the view (a slice, a NumPy array) that outlives the callback
fails the fill with ``l.CallbackError``, whatever the attribute, and keeps
lanes no value uses. An attributed fill applies the attribute to the lanes
the callback wrote (sorted, unique and grouped in place; parted rebuilds
them); one that does not hold raises and releases them.
One embedded context lives per process: ``start(EMBED)`` while it is live is
``l.Busy``, as in C; garbage collection never stops it; ``stop()`` is final.
Calls that can block or run a query release the GIL. ``Ctx.open``'s flags
are C's (``l.ConnFlag``); the default, None, is 0. With ``l.INTERRUPT`` any
signal Python handles (Ctrl-C, a timer, SIGWINCH) while an IPC eval or call
waits for its reply closes that connection (one landing between two polls
is missed), and Ctrl-C then raises ``KeyboardInterrupt``.
"""
import collections as _collections                                              # namedtuple, for l.Spec
import enum as _enum                                                            # IntEnum, IntFlag for the constant groups (tests read l._enum)
import glob as _glob                                                            # finds the extension file _load inspects
import os as _os                                                                # paths and the L_LIB_DIR / L_SDK environment variables
import sys as _sys                                                              # the platform, which names the library file
def _load():                                                                    # at import, once: _l, or ImportError
    """Import and return the extension, l._l. l-native and l-client are
    one package for two providers: both installed is an ImportError. The
    wheel never carries L's library: it loads the SDK's, from L_LIB_DIR,
    else L_SDK/lib, else wherever the dynamic loader searches. A library
    that is missing or does not load is an ImportError with the loader's
    text, the file's name and the paths tried."""
    from importlib import metadata                                              # installed-distribution lookup, needed only here
    both = ("l-native", "l-client")                                             # the two distributions that each install this package
    try:                                                                        # distribution() raises PackageNotFoundError for an absent one
        for dist in both:                                                       # getting past this loop means both are installed
            metadata.distribution(dist)                                         # PackageNotFoundError when dist is not installed
        raise ImportError(f"{' and '.join(both)} are both installed; they "     # both present: refuse to import
                          "are one l package for two providers: keep one")      # the message names the fix
    except metadata.PackageNotFoundError: pass                                  # A missing distribution rules out a duplicate installation
    here = _os.path.dirname(__file__)                                           # this package's directory, where the extension lives
    extension = _glob.glob(_os.path.join(here, "_l*.so"))                       # the extension module's file: _l.<tag>.so (Linux, macOS)
    if not extension:                                                           # the source folder l/ hides the installed package
        raise ImportError(f"no _l*.so in {here}: install the wheel, and "       # say which folder Python took
                          "run Python outside the folder ffi/python")           # what to do about it
    with open(extension[0], "rb") as binary:                                    # scan the extension for the library it was linked to
        name = "embedl" if b"libembedl" in binary.read() else "l"               # libembedl: the embedding provider; else libl, the client
    file = (f"lib{name}.5.dylib" if _sys.platform == "darwin"                   # macOS names ABI 5's library lib<name>.5.dylib
            else f"lib{name}.so.5")                                             # Linux names it lib<name>.so.5
    sdk, tried = _os.environ.get("L_SDK"), []                                   # the SDK's root directory, or None
    try:                                                                        # the library first, then the extension that needs it
        for root in (_os.environ.get("L_LIB_DIR"),                              # look first in L_LIB_DIR,
                     sdk and _os.path.join(sdk, "lib")):                        # then in L_SDK/lib; an unset variable is skipped
            if not root: continue                                               # not set, or empty
            path = _os.path.join(root, file); tried.append(path)                # for the message, should none load
            if _os.path.exists(path):                                           # the first directory holding the file wins
                import ctypes                                                   # needed only to preload
                ctypes.CDLL(path, mode=ctypes.RTLD_GLOBAL)                      # load it globally: the extension's dependency binds to it
                break                                                           # Stop at the first matching library
        from . import _l                                                        # the PyO3 module: PROVIDER, mirror and Layer 2 helpers
    except (ImportError, OSError) as error:                                     # not found, not to be read, or for another machine
        seen = f"; tried {', '.join(tried)}" if tried else ""                   # a variable may name the wrong folder
        raise ImportError(f"L's library {file} did not load: set L_LIB_DIR "    # names the file and the two variables that locate it
                          f"to its directory or L_SDK to the SDK ({error}"      # with the loader's own message
                          f"{seen})") from error                                # chained, so the loader's traceback is kept
    return _l                                                                   # kept as l._native
_native = _load()                                                               # the extension; Layer 2 calls _syms, _sym_arrow and _strings
PROVIDER = _native.PROVIDER                                                     # "client": libl, IPC only; "embed": libembedl, interpreter too
_mirror = _native.mirror                                                        # Layer 1: start, Ctx, Conn, Val, Writer, Meta and Lease
_groups = {}                                                                    # group name: {name without L_: value}, in l.h's order
for _group, _name, _value in _mirror._constants():                              # every l.h constant as (group, C name, value)
    _groups.setdefault(_group, {})[_name[2:]] = _value                          # L_I64 is filed as I64 under Type
_FLAGS = ("StartFlag", "ConnFlag", "MetaFlag")                                  # the groups whose members combine with |, made IntFlag
for _group, _members in _groups.items():                                        # one enum class per group; ABI's two numbers stay plain ints
    if _group != "ABI":                                                         # ABI_VERSION and ERR_CAP are two numbers, not a set of choices
        _kind = _enum.IntFlag if _group in _FLAGS else _enum.IntEnum            # flags combine with |; every other group is one value of a set
        globals()[_group] = _type = _kind(_group, _members, module=__name__)    # the class, e.g. l.Type, members in l.h's order
        _members = {name: _type[name] for name in _members}                     # each name now bound to its member: Type.I64 for I64
    globals().update(_members)                                                  # l.I64 is l.Type.I64; l.ABI_VERSION is an int
status_name = _mirror.status_name                                               # l_status_name: the C spelling ("L_TIMEOUT"); else "L_UNKNOWN"
Spec = _collections.namedtuple("Spec", "type attr mode len",                    # l_spec's four fields in C's order
                               defaults=(NONE, FIXED, 0), module=__name__)      # attr NONE, mode FIXED and len 0 unless given
Spec.__doc__ = "l_spec, Ctx.build's argument: (type, attr, mode, len)."         # help(l.Spec) names the C struct it stands for
class Error(Exception):                                                         # the base of every failed L status; bad arguments stay built-in
    """An L status (``.status``, an ``l.Status``) and the provider's message.

    A failed call raises the subclass naming its status (``l.Timeout`` for
    L_TIMEOUT); ``Error(status, message)`` builds that subclass too.
    ``.message`` is the text (undecodable bytes as surrogates),
    ``.message_bytes`` the bytes; a status past l.h's table stays an int.
    """
    def __new__(cls, status, message=b""):                                      # picks the subclass before the instance exists
        if cls is Error: cls = _BY_STATUS.get(int(status), Error)               # Only Error itself dispatches on status
        return super().__new__(cls)                                             # no args: OSError.__new__ would file them as errno and strerror
    def __init__(self, status, message=b""):                                    # message is str or bytes; the extension passes bytes
        if isinstance(message, str):                                            # a str message is taken as the text
            text, raw = message, message.encode("utf-8", "surrogateescape")     # and its bytes are its UTF-8, surrogates restored
        else:                                                                   # bytes, or anything bytes() takes
            raw = bytes(message)                                                # the provider's message exactly
            text = raw.decode("utf-8", "surrogateescape")                       # never fails: bad bytes become surrogates
        try:                                                                    # name the status when l.h defines it
            status = Status(status)                                             # an l.Status member, e.g. Status.TIMEOUT
        except ValueError: status = int(status)                                 # Preserve unknown codes from newer providers
        self.args = (status, text)                                              # (status, text) for every subclass, OSError's four included
        self.status, self.message, self.message_bytes = status, text, raw       # the three public attributes
    def __str__(self):                                                          # "L_TIMEOUT: <message>", or the name alone
        name = status_name(int(self.status))                                    # l_status_name, so the C spelling
        return f"{name}: {self.message}" if self.message else name              # an empty message adds nothing
    def __reduce__(self): return Error, (int(self.status), self.message_bytes)  # Rebuild the subclass from the status and original bytes
_ERRORS = (                                                                     # (class, status, extra bases, doc): one row per failing status
    ("ArgError", "ARG", (ValueError,), "an invalid argument"),                  # L_ARG, also a ValueError: a bad handle, size or flag
    ("TypeMismatch", "TYPE", (TypeError,), "the wrong type or kind"),           # L_TYPE, also a TypeError: e.g. span or unbox with another type
    ("RangeError", "RANGE", (IndexError,), "outside the value"),                # L_RANGE, also an IndexError: an index or read past the end
    ("Missing", "MISSING", (KeyError,), "no such field"),                       # L_MISSING, also a KeyError: Ctx.field found no such column
    ("Unsupported", "UNSUPPORTED", (NotImplementedError,),                      # L_UNSUPPORTED, also a NotImplementedError:
     "not on this provider, endpoint or platform"),                             # e.g. HOST or WATCH on a client context, a function as an IPC reply
    ("CopyRequired", "COPY", (), "the lanes need a copying read"),              # L_COPY: l_span will not lend these lanes; Ctx.read copies them
    ("Again", "AGAIN", (BlockingIOError,), "nothing is ready yet"),             # L_AGAIN, also a BlockingIOError: a NO_WAIT recv found nothing
    ("Timeout", "TIMEOUT", (TimeoutError,), "a deadline passed"),               # L_TIMEOUT, also a TimeoutError: connect_ms, io_ms or recv's ms
    ("Closed", "CLOSED", (ConnectionError,),                                    # L_CLOSED, also a ConnectionError:
     "the connection or context is closed"),                                    # a closed connection, or any use after Ctx.stop()
    ("WrongThread", "THREAD", (), "only the owner thread may do this"),         # L_THREAD: an owner-only call from another thread
    ("Busy", "BUSY", (), "in use"),                                             # L_BUSY: e.g. a second start(EMBED), or stop inside a callback
    ("IOFailure", "IO", (OSError,), "an I/O failure"),                          # L_IO, also an OSError: the socket or file failed, or an IPC reply is damaged
    ("RemoteError", "REMOTE", (), "the peer's error"),                          # L_REMOTE: the server's query failed; .message is its error
    ("EngineError", "ENGINE", (), "the interpreter's error"),                   # L_ENGINE: an in-process query failed; .message is its error
    ("LimitError", "LIMIT", (), "a size or resource limit"),                    # L_LIMIT: too large for the provider, or a 'limit error
    ("CallbackError", "CALLBACK", (), "a callback failed"),                     # L_CALLBACK: fn raised (not an l.Error) or kept the fill view
    ("Overlap", "OVERLAP", (), "writes overlap"),                               # L_OVERLAP: a write over grains already written; it commits none
    ("Incomplete", "INCOMPLETE", (), "a fixed writer has unwritten grains"),    # L_INCOMPLETE: FIXED seal with grains unwritten; writer consumed
)                                                                               # the 18 rows: the loop below builds one l.<name> class from each
_BY_STATUS = {}                                                                 # l.Status member: its subclass; Error.__new__ looks here
for _name, _status, _builtins, _doc in _ERRORS:                                 # build each class from its row
    _type = type(_name, (Error, *_builtins), {                                  # l.Error first, so .status and str() are L's
        "__doc__": f"L_{_status}: {_doc}.", "__module__": __name__})            # e.g. "L_TIMEOUT: a deadline passed."; shows as l.Timeout
    _BY_STATUS[Status[_status]] = globals()[_name] = _type                      # filed by status and published as l.<name>
_mirror._bind(Error)                                                            # the extension raises each failure as l.Error(status, bytes)
start = _mirror.start                                                           # l_start(mode=CLIENT, workers=0, flags=0, home=None) -> Ctx
Ctx, Conn, Val = _mirror.Ctx, _mirror.Conn, _mirror.Val                         # a context, a connection, and an owned value handle
Writer, Meta, Lease = _mirror.Writer, _mirror.Meta, _mirror.Lease               # l_build's writer, l_info's fields, l_span's owned lanes
del _group, _name, _value, _members, _kind, _type, _status, _builtins, _doc     # drop the loop variables from the namespace
from ._convert import (Sym, to_py, from_py, to_numpy, from_numpy,               # noqa: E402 (late: Layer 2 imports the names above)
                       to_arrow, from_arrow, to_pandas, from_pandas,            # Arrow and pandas, both ways
                       to_polars, from_polars, _query)                          # Polars; _query is Conn.query's body, which the extension calls
def __getattr__(name):                                                          # l.__version__ only: every other name is already defined
    if name != "__version__":                                                   # a missing name fails as in any module
        raise AttributeError(f"module {__name__!r} has no attribute {name!r}")  # the usual message
    from importlib import metadata                                              # looked up on first use, so import l does not pay for it
    try:                                                                        # the installed wheel states its release, e.g. 2026.12.23.1
        return metadata.version(                                                # this provider's wheel
            "l-client" if PROVIDER == "client" else "l-native")                 # the two install the same package
    except metadata.PackageNotFoundError: return "0.0.0.dev0"                   # run from a source tree: the development version
