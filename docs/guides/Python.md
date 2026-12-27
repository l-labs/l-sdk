# Run L from Python

Do [Set up](../../README.md#set-up) first and stay in its shell, at the LSDk
root. For lPy alone, only its first block is needed: skip the archive.

## Contents

- [Choose a wheel](#choose-a-wheel)
  - [Optional Linux build from the checkout](#optional-linux-build-from-the-checkout)
- [Query a server over IPC](#query-a-server-over-ipc)
- [Run L in this process](#run-l-in-this-process)
- [Call Python from L with lPy](#call-python-from-l-with-lpy)
  - [Debugging](#debugging)

## Choose a wheel

Download the wheels you want into `assets/`. Use one release and platform.
The name ends in `manylinux_2_28_x86_64.whl` on Linux and in
`macosx_13_0_arm64.whl` on macOS.

| Use | Wheel filename pattern | Provider |
|---|---|---|
| IPC | `l_client-*-cp310-abi3-*.whl` | SDK libl |
| Embedded | `l_native-*-cp310-abi3-*.whl` | SDK libembedl |
| lPy | `l_native-*-1lpy-cp312-cp312-*.whl` | Bundled libembedl |

The two abi3 wheels support CPython 3.10 and later. The lPy wheel must match
your CPython minor version: for another one, replace `cp312` and `python3.12`
in its commands. All three install the package `l`, so give each its own
virtual environment. They need no compiler. A vector converts to a NumPy array,
so install NumPy beside them. A pandas DataFrame needs pandas and pyarrow too.

### Optional Linux build from the checkout

You can build the two abi3 wheels yourself on Linux. Skip this section if
you have the release wheels. Use Rust and Cargo 1.89 or newer, a C linker,
Python development files and access to the Python and Cargo package
registries. Build each wheel in its own project directory. These commands
leave them in `assets/` for the install steps below. The lPy wheel comes
from a release only.

```sh
python3 -m venv "$work/build"                                                   # Use a separate Python environment for wheel builds
"$work/build/bin/python" -m pip install 'maturin>=1,<2'                         # Install the supported maturin backend
(                                                                               # Scope the client build to a subshell
  cd ffi/python/client || exit 1                                                # Use the IPC-only package manifest
  # Select libl and isolate build artifacts
  # Build a release wheel with locked dependencies
  L_PROVIDER=l CARGO_TARGET_DIR="$work/target-client" \
    "$work/build/bin/maturin" build --release --locked --compatibility linux \
    --interpreter "$work/build/bin/python" --out "$assets"                      # Use the build interpreter and save the wheel with the assets
)                                                                               # Return to the checkout root
(                                                                               # Scope the embedded build to a subshell
  cd ffi/python || exit 1                                                       # Use the native package manifest
  # Select libembedl and isolate build artifacts
  # Build the release wheel with locked dependencies
  L_PROVIDER=embedl CARGO_TARGET_DIR="$work/target-embed" \
    "$work/build/bin/maturin" build --release --locked --compatibility linux \
    --interpreter "$work/build/bin/python" --out "$assets"                      # Save the native wheel alongside the client wheel
)                                                                               # Restore the original working directory
```

## Query a server over IPC

[Python](../../README.md#python) in the README installs the client wheel in
`$work/ipc` and runs the first client. Both abi3 wheels look for their
library in `L_LIB_DIR`, then in `L_SDK/lib`, then on the loader's search
path. Start Python from the checkout root, so that the source package does
not hide the installed wheel.

For a pandas DataFrame or a NumPy array, install the libraries and name the
format. The server is the one from Set up, on port 5010.

```sh
# Fetch the libraries from the package index
"$work/ipc/bin/python" -m pip install \
  'numpy>=1.26' 'pyarrow>=16' 'pandas>=2'                                       # pandas reads L's columns through pyarrow
"$work/ipc/bin/python" - <<'PY'                                                 # Pass the following program to the client wheel's Python
import l                                                         # Load the IPC client
with l.start() as ct, ct.open(l.LOCAL, port=5010) as cn:         # Connect to the server
    cn.query("trades:([]sym:`IBM`AMD`IBM;px:10 20 12f)")         # Make a table there
    df = cn.query("select from trades", format="pandas")         # A DataFrame
    print(len(df), float(df["px"].sum()))                        # Expect 3 42.0
    px = cn.query("exec px from trades", format="numpy")         # A NumPy array
    print(px.tolist())                                           # Expect [10.0, 20.0, 12.0]
PY
```

The columns of the frame have Arrow's types (`pandas.ArrowDtype`).
[Optional conversions](../SDK.md#optional-conversions) lists the types and what
is copied.

## Run L in this process

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

The embedded wheel runs queries without a server. Keep `L_LIB_DIR`
set as above. The context managers close the connection and stop L.

```sh
python3 -m venv "$work/emb"                                                     # Create a separate environment for embedding
# Install from local assets only
"$work/emb/bin/python" -m pip install --no-index --no-deps \
  "$assets"/l_native-*-cp310-abi3-*.whl                                         # Select the embedded distribution
"$work/emb/bin/python" - <<'PY'                                                 # Pass the following program to the embedded wheel's Python
import l                                             # Load the embedded binding
with l.start(l.EMBED) as ct, ct.open(l.HOST) as cn:  # Open the in-process interpreter
    n = ct.unbox(cn.eval("sum til 10"), l.I64)       # Copy the long atom
    print(n)                                         # Expect 45
    assert n == 45                                   # Check the result
PY
```

Expect `45`. Start another process to start a new embedded interpreter.
End or join a thread that uses `l` before the program ends. A daemon thread
that is still inside a call is stopped there, and its work isn't finished.
Before Python 3.14 that can, in rare cases, abort the process.

A thread that calls pyarrow in a loop without a pause can keep the program's
other threads waiting for seconds, with or without `l`: pyarrow (measured with
27.0.0) lets Python's lock go too briefly for them. A `time.sleep(.0001)` in
the loop cures it: the longest wait fell from 13 seconds and more to 5 ms.

On Linux x86-64, ltrace shows how long each call of `l` takes, what your program
never frees and which errors nobody reports, while the program runs: see
[the tracing guide](Tracing.md#a-c-rust-or-python-client), for a client and for
L in the process.

The [C example](../../ffi/c/examples/02_embed.c) shows how the same
shared `libembedl` runs queries and accepts a table built by the host.

## Call Python from L with lPy

lPy is for everyone. Its wheel carries `libembedl` for lPy's own use only.

This wheel holds lPy, compiled, and L itself. It needs no SDK archive.
There is one for each of CPython 3.10 to 3.14, but none for free-threaded
Python. Take the one whose `cp` number is yours, such as `cp312` for 3.12, and
write your version in the commands below. The single Linux wheel runs on
every processor with AVX2: [the lPy guide](../../ffi/python/lpy/SETUP.md#choose-the-wheel)
says how to check that. Clear the SDK's settings, so that it
loads the L in the wheel.

```sh
pyenv=$(mktemp -d)                                                              # Reserve a clean path for the lPy environment
python3.12 -m venv "$pyenv"                                                     # Use the wheel's CPython minor version
# Install without fetching optional packages
"$pyenv/bin/python" -m pip install --no-index --no-deps \
  "$assets"/l_native-*-1lpy-cp312-cp312-*.whl                                   # Select the wheel with the bundled provider
# Remove inherited SDK and loader paths
# Clear module and startup overrides
env -u L_LIB_DIR -u L_SDK -u LD_LIBRARY_PATH -u DYLD_LIBRARY_PATH \
  -u PYTHONPATH -u L_PY_DIR -u QINIT \
  "$pyenv/bin/python" ffi/python/lpy/examples/example.py                        # Run the bundled bridge example
```

Expect `66`. The example registers a Python callback, calls it from L
to add two to each price, checks the original table and stops lPy.
If pip rejects the wheel, match both CPython tags and the platform
to the interpreter you used to create the environment.

A table comes back as an `lpy.Table`. With NumPy and pandas installed in
`$pyenv`, this program makes a DataFrame of it:

<!-- sdk-doc skip: needs the lPy wheel, NumPy and pandas -->
```python
import numpy as np                                            # Arrays over L's columns
import pandas as pd                                           # The frame
import lpy                                                    # The bridge
from lpy import l                                             # Starts L in this process

l("trades:([]sym:`IBM`AMD`IBM;px:10 20 12f)")                 # A table in L
t = l("select from trades where px>10")                       # An lpy.Table
df = pd.DataFrame({name: np.asarray(t[name]) for name in t})  # One array for each column
print(len(df), float(df["px"].sum()))                         # Expect 2 32.0
lpy.stop()                                                    # End L
```

### Debugging

Install the [L extension](../../dbg/vscode/README.md) in VS Code and put
this in `.vscode/launch.json`:

```json
{
  "version": "0.2.0",
  "configurations": [
    { "type": "l", "request": "attach", "name": "Attach to L", "port": 4711, "stopOnEntry": false }
  ]
}
```

Start the debugging example in the same environment. It opens the debug
port and waits for the editor.

```sh
"$pyenv/bin/python" ffi/python/lpy/examples/debug.py                            # Prints L debugger: 127.0.0.1:4711
```

Open `ffi/python/lpy/examples/charge.q`, set a breakpoint on line 3 and run
"Attach to L". The editor stops in the L function that Python called.
[Debugging](../../ffi/python/lpy/README.md#debugging) in the lPy guide has
the steps, the example where L runs Python, and `pdb` for the Python side.
