"""Run L in this process, call it from Python and call Python from L.

``lpy.l`` is L: ``l("1+2")`` runs a line of its language, ``l.name`` reads one
of its variables or functions, ``l["name"] = value`` sets one. The first use of
``lpy.l`` starts L; ``lpy.start`` does so with options. L runs once in a
process.

Every name here belongs to the thread that started L, except where its text says
otherwise: another thread, or a forked child, gets RuntimeError. After
``lpy.stop()`` each of them raises RuntimeError, "L session is closed". An error
in L is a RuntimeError with L's text. ``lpy.__version__`` is the release of the
wheel.

Since: the first release of lPy.

>>> from lpy import l
>>> l("1+2"), lpy.__version__.count(".") > 1
(3, True)
"""

from collections.abc import Callable, Iterable, Iterator, Mapping               # the shapes that lpy accepts, not the types it returns
from typing import Any, Protocol, SupportsIndex, final, overload                # Protocol: a column needs only a length and an index

from l import Ctx                                                               # attach takes the context of the l package

class _Runtime:                                                                 # Model the live L namespace
    """L itself, as ``lpy.l``: call it with source, or look up a name in it.

    ``l(source)`` runs source, ``l(source, *args)`` applies the function that
    source is. ``l.name`` and ``l["name"]`` read a variable or function; only
    the second takes names such as ".desk.save". ``l["name"] = value`` sets one;
    a Python function becomes one that L can call.

    Owner: a converted result is yours; a function follows its name in L.
    Errors: RuntimeError with L's text. For a name that L doesn't have, KeyError
        for ``l["name"]`` and AttributeError for ``l.name``. TypeError for more
        than 8 arguments and for ``del l["name"]``, ValueError for a name that
        L can't have or that it reserves.
    Thread: the one that started L.
    Since: the first release of lPy.

    >>> from lpy import l
    >>> l("{x+y}", 40, 2)
    42
    >>> l["twice"] = lambda x: 2 * x
    >>> l("twice 21"), l.twice(4)
    (42, 8)
    """

    def __call__(self, source: str, /, *args: object) -> Any: ...               # l("source", 40, 2): with arguments, source is a function
    def eval(self, source: str, /) -> Any:                                      # the same without arguments, under a name
        """Run L source and convert its result. ``l(source)`` is the same.

        Owner: the result is yours.
        Errors: RuntimeError with L's text, TypeError for anything but a str,
            ValueError for a NUL in it.
        Thread: the one that started L.
        Since: the first release of lPy.

        >>> from lpy import l
        >>> l.eval("sum til 5")
        10
        """
    def call(self, name: str, /, *args: object) -> Any:                         # Invoke a named function
        """Apply the L function that has this name now.

        Owner: the result is yours, the arguments stay yours.
        Errors: RuntimeError with L's text, also for a name that L doesn't have.
            TypeError for more than 8 arguments, ValueError for a name that L
            can't have.
        Thread: the one that started L.
        Since: the first release of lPy.

        >>> from lpy import l
        >>> _ = l("shift:{x+y}")
        >>> l.call("shift", 40, 2)
        42
        """
    def __getattr__(self, name: str, /) -> Any: ...                             # l.name reads a variable or function of L
    def __getitem__(self, name: str, /) -> Any: ...                             # l["name"], for names such as .desk.save that are no Python name
    def __setitem__(self, name: str, value: object, /) -> None: ...             # Publish a value or Python callback

l: _Runtime                                                                     # Expose the session singleton
__version__: str                                                                # Report the installed wheel's release

def start(                                                                      # Create an owned embedded session
    *, workers: int = 0, read_only: bool = False, home: str | None = None       # Configure workers, access and home by keyword
) -> _Runtime:                                                                  # Return its live namespace
    """Start L in this process with options, and return ``lpy.l``.

    0 workers takes the number in the environment variable L_NW, or else one
    for each physical core, at most 48. ``read_only`` refuses writes that come
    from other processes.
    ``home`` is L's home directory: without it LHOME, or else $HOME/l/, or else
    the working directory.

    Owner: the session is lPy's; end it with ``lpy.stop``.
    Errors: RuntimeError if lPy has a session or had one, ``l.Error`` if L can't
        start.
    Thread: any, which becomes L's.
    Since: the first release of lPy.

    >>> l = lpy.start(workers=2)
    >>> l is lpy.l, l("40+2")
    (True, 42)
    """
def attach(ctx: Ctx) -> _Runtime:                                               # Use a caller-owned session
    """Use an embedded context of the ``l`` package, and return ``lpy.l``.

    Doing it twice with the same context is allowed.

    Owner: ctx stays yours: end it with ``ctx.stop()``, not ``lpy.stop()``.
    Errors: RuntimeError if lPy has or had another session, ImportError for
        another version of CPython than the wheel's.
    Thread: the one that started ctx.
    Since: the first release of lPy.

    >>> import l as sdk
    >>> ctx = sdk.start(sdk.EMBED)
    >>> l = lpy.attach(ctx)
    >>> l("6*7")
    42
    >>> ctx.stop()
    """
def stop() -> None:                                                             # Shut down an owned session
    """End the session that lPy started. L can't start again in this process.

    Owner: ends L and everything in it. An array that you hold keeps its data.
    Errors: RuntimeError for a session that lPy doesn't own, and "L session is
        in use" while a call into Python runs.
    Thread: the one that started L.
    Since: the first release of lPy.

    >>> from lpy import l
    >>> lpy.stop()
    >>> try: l("1+1")
    ... except RuntimeError as error: print(error)
    L session is closed
    """
@overload                                                                       # Describe the factory form
def array(factory: Callable[..., Any], /, *args: Any, **kw: Any) -> Any:        # Forward arguments to an array producer
    """Make a read-only array whose lanes are an L vector.

    ``lpy.array(factory, *args, **kw)`` calls the factory, such as np.arange,
    and lets a new NumPy array live in L's memory where it can.
    ``lpy.array(values)`` copies values. With NumPy the result is an ndarray,
    without it a memoryview.

    Owner: yours. The data lives as long as the array, also after ``lpy.stop``.
    Errors: what the factory raises, TypeError or ValueError for data that L has
        no vector for.
    Thread: the one that started L.
    Since: the first release of lPy.

    >>> qty = lpy.array([5, 7, 9])
    >>> lpy.l.sum(qty), memoryview(qty).readonly
    (21, True)
    """
@overload                                                                       # Describe the existing-column form
def array(values: _Column, /) -> Any: ...                                       # Wrap supplied column values

@final                                                                          # the C type refuses subclasses
class Symbols:                                                                  # Represent one immutable symbol vector
    """A symbol column of L, which can't change. Build one from any strs.

    ``len``, ``in``, iteration and an index work as for a list; a slice is a
    list. ``lpy.Table`` and L functions take it as it is.

    Owner: yours; it keeps the L vector alive.
    Errors: TypeError for an item that isn't a str, IndexError past the end.
    Thread: the one that started L.
    Since: the first release of lPy.

    >>> side = lpy.Symbols(["buy", "sell", "buy"])
    >>> len(side), side[1], side[1:], "hold" in side
    (3, 'sell', ['sell', 'buy'], False)
    """

    def __new__(cls, values: Iterable[str], /) -> Symbols: ...                  # Build from an iterable of names
    def __len__(self) -> int: ...                                               # Count symbol entries
    def __iter__(self) -> Iterator[str]: ...                                    # Yield names in row order
    @overload                                                                   # an index gives one name
    def __getitem__(self, index: SupportsIndex, /) -> str: ...                  # Return a single name
    @overload                                                                   # a slice gives several
    def __getitem__(self, index: slice, /) -> list[str]: ...                    # Materialize a slice as strings
    def __contains__(self, value: object, /) -> bool: ...                       # Test for a matching symbol
    def count(self, value: object, /) -> int:                                   # Count matching entries
        """How often a name occurs: 0 for anything that isn't there.

        Owner: a number.
        Errors: RuntimeError on another thread and after ``lpy.stop``.
        Thread: the one that started L.
        Since: the first release of lPy.

        >>> lpy.Symbols(["buy", "sell", "buy"]).count("buy")
        2
        """
    def tolist(self) -> list[str]:                                              # for a method that only a list has
        """All the names, as a new list.

        Owner: the list is yours.
        Errors: RuntimeError on another thread and after ``lpy.stop``.
        Thread: the one that started L.
        Since: the first release of lPy.

        >>> lpy.Symbols(["buy", "sell"]).tolist()
        ['buy', 'sell']
        """

class _Column(Protocol):                                                        # Require sized, indexable column values
    def __len__(self) -> int: ...                                               # every column of a table must give the same one
    def __getitem__(self, index: int, /) -> Any: ...                            # Read one row by position

_Columns = Mapping[str, _Column] | Iterable[tuple[str, _Column]]                # what Table takes: a dict, or pairs in column order

@final                                                                          # here too the C type refuses subclasses
class Table:                                                                    # Describe immutable named columns
    """A table of L, which can't change. Its columns have names and one length.

    Build it from another table, a dict, or pairs of a name and a column, and
    from named columns, which come last or take the place of one. ``len`` counts
    rows, iteration gives the names, ``t["qty"]`` is a column and
    ``t["qty", 0]`` one cell.

    Owner: yours; it keeps the L table alive.
    Errors: ValueError for columns of different lengths, KeyError for a name
        that isn't there, IndexError for a row that isn't.
    Thread: the one that started L.
    Since: the first release of lPy.

    >>> fills = lpy.Table({"side": lpy.Symbols(["buy", "sell"])}, qty=[5, 7])
    >>> len(fills), list(fills), fills["qty", 1]
    (2, ['side', 'qty'], 7)
    """

    def __new__(                                                                # Construct a table from an optional source
        cls, source: Table | _Columns = ..., /, **columns: _Column              # named columns come after, or in place of, those of source
    ) -> Table: ...                                                             # Return the resulting table
    def __len__(self) -> int: ...                                               # Count rows across columns
    def __iter__(self) -> Iterator[str]: ...                                    # in column order, as a dict gives its keys
    def __getitem__(self, key: str | tuple[str, SupportsIndex], /) -> Any: ...  # Read a column or a single indexed cell
    def keys(self) -> list[str]:                                                # List names in column order
        """The names of the columns, in order, as a new list.

        Owner: the list is yours.
        Errors: RuntimeError on another thread and after ``lpy.stop``.
        Thread: the one that started L.
        Since: the first release of lPy.

        >>> lpy.Table(a=[1, 2], b=[3, 4]).keys()
        ['a', 'b']
        """
    def replace(                                                                # Describe an immutable update
        self, /, **columns: _Column | Callable[[Any], _Column]                  # a callable gets the old column and returns the new one
    ) -> Table:                                                                 # Return the table after replacement
        """A new table with other columns in place of the named ones.

        A callable gets the old column and returns the new one.

        Owner: the new table is yours; the old one doesn't change.
        Errors: KeyError for a name that isn't there, ValueError for a column of
            another length, and what a callable raises.
        Thread: the one that started L.
        Since: the first release of lPy.

        >>> old = lpy.Table(a=[1, 2], b=[3, 4])
        >>> new = old.replace(b=[5, 6])
        >>> new["b", 0], old["b", 0]
        (5, 3)
        """
