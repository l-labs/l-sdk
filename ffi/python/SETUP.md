# Set up the SDK for Python

Get a wheel, install it and run a first program. You need CPython 3.10 or later
with `venv` and `pip`. [README.md](README.md) then shows queries and conversions.

The quick way: [one line](../../README.md#quick-start) installs L and makes
`~/l/python/bin/python`, a Python that has `l` and [lPy](lpy/SETUP.md) and needs no
settings. `~/l/wheels` has all three wheels for other environments. The rest of
this page does it by hand.

## Contents

- [1. Get the wheels](#1-get-the-wheels)
- [2. Install it](#2-install-it)
- [3. Run a first program](#3-run-a-first-program)

## 1. Get the wheels

Every wheel carries the version of its L release: release 20261223-1 is
`2026.12.23.1`, and `l.__version__` returns it. `pip install` of a newer
release's wheel replaces the older one. A wheel you build from this source is
`0.0.0.dev0`.

Do [Set up](../../README.md#set-up) in the main README, on Linux or macOS,
and stay in its shell: the wheels load their library from its `L_LIB_DIR`.
Save the wheels you need in `assets/` too.

See [Install](../../docs/SDK.md#install) for the supported platforms, and
the [Python guide](../../docs/guides/Python.md) for a walk through one
release. It also builds both wheels from this source, with Rust 1.89 and
maturin: `l-native` from this directory with `L_PROVIDER=embedl`, `l-client`
from [`client/`](client) with `L_PROVIDER=l`. The two share one source, `l/`,
which `client/l` links to.

## 2. Install it

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.
For embedding and IPC, with that licence:

```sh
python3 -m venv "$work/native"                                                  # An environment for this wheel
. "$work/native/bin/activate"                                                   # Use it in this shell
python -m pip install "$assets"/l_native-*-cp310-abi3-*.whl                     # Install the embedded distribution
```

Or for IPC only, in an environment of its own:

```sh
python3 -m venv "$work/client"                                                  # Never both wheels in one
. "$work/client/bin/activate"                                                   # Use it in this shell
python -m pip install "$assets"/l_client-*-cp310-abi3-*.whl                     # Install the IPC client distribution
```

If `pip` reports an error, delete the environment and install again: a library
that is cut short can end Python without a text.

Atoms, text and raw memory need nothing else. Vectors as arrays need NumPy, and
data frames need the library of their name:

```sh
python -m pip install 'numpy>=1.26' 'pyarrow>=16' 'pandas>=2'                   # For NumPy arrays, Arrow tables and pandas
```

For calls in both directions between L and Python there is a third wheel,
[lPy](lpy/SETUP.md): compiled, with L inside, and one for
each CPython version from 3.10 to 3.14.

An `abi3` wheel loads the provider from the SDK installation. It does not
carry the provider itself.

| Distribution | Linux | macOS |
| --- | --- | --- |
| `l-native` | `libembedl.so.5` | `libembedl.5.dylib` |
| `l-client` | `libl.so.5` | `libl.5.dylib` |

The loader checks `L_LIB_DIR`, then `L_SDK/lib`, then the system's
dynamic library search path.

The first of the two directories that has the file is taken, even if the file
then can't be loaded. If the library is missing or can't be loaded, `import l`
raises `ImportError`. Its text names the file, both variables, what the
system's loader said and the paths that were tried.

On Linux the libraries of a release unpack themselves as they load. Without
`/proc`, or where executable memory files aren't allowed, there is no
`ImportError`: the library prints why and ends Python with exit status 4.

## 3. Run a first program

Save this as `example.py` in a folder of your own, not in `ffi/python/`: there
the source folder `l/` hides the installed wheel, and `import l` fails. It works
with either distribution and needs no server.

```python
import l                                         # the L SDK

with l.start() as ctx:                           # a client context, stopped at the block's end
    w = ctx.build(l.Spec(l.I64, mode=l.STREAM))  # a stream writer of longs: appends
    w.write(0, [10, 20])                         # append two longs; a stream's offset is 0
    w.write(0, [12])                             # append one more
    v = w.seal()                                 # publish the vector; the writer is consumed
    assert ctx.info(v).len == 3                  # three longs, in write order
```

```sh
python example.py                                                               # Run the example with the selected provider
```

Success exits with status zero.

To see later how long the calls of a running program take, or what it never
frees, use the [tracing guide](../../docs/guides/Tracing.md). It needs Linux
x86-64 and root, and nothing to install in Python.
