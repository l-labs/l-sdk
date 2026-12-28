# Set up lPy

On Linux x86-64 or a Mac with Apple silicon, copy these three lines:

```sh
git clone https://github.com/l-labs/l-sdk.git && l-sdk/install.sh --lpy --yes
~/l/python/bin/python -c 'from lpy import l; print(l("1+1"))'
printf '%s\n' '\l p.q' 'show .p.eval "1+1"' '\\' | ~/l/bin/l -q
```

The first puts the newest release of L into `~/l`, with a Python that has lPy. It
picks the files for your processor and your Python, and ends in `L is ready`. In
the second Python calls L, in the third L calls Python. Each prints `2`.

- While this repository is private, sign in once before it, with
  [gh](https://cli.github.com): `gh auth login`.
- If no Python from 3.10 to 3.14 here will do, the installer brings one, inside
  `~/l`. It uses no `sudo` and changes nothing else but your shell file.
- Later: `l-sdk/install.sh --update --yes` for a newer release,
  `l-sdk/install.sh --uninstall --yes` to take all of it away.
- The plugins and all else as well: `l-sdk/install.sh --yes --without none`.
- NumPy, pandas, Polars and PyArrow come with
  `l-sdk/install.sh --update --yes --python-packages`.

For an environment of your own add `--venv FOLDER`, or go on below by hand.
[README.md](README.md) says what the two sides can do.

## Contents

- [Choose the wheel](#choose-the-wheel)
- [Install the wheel](#install-the-wheel)
- [First call from Python](#first-call-from-python)
- [Start in L](#start-in-l)
  - [Choose the Python](#choose-the-python)
- [When something is wrong](#when-something-is-wrong)
- [Coming from embedPy](#coming-from-embedpy)
- [See what it does](#see-what-it-does)

## Choose the wheel

lPy comes compiled, in a wheel of the [newest release](https://github.com/l-labs/l-sdk/releases/latest).
There is nothing to build. On 28 December 2026 that was
[lv4-beta-20261228-1](https://github.com/l-labs/l-sdk/releases/tag/lv4-beta-20261228-1):

| Python | Linux x86-64, glibc 2.28 or newer | Apple silicon, macOS 13 or newer |
| --- | --- | --- |
| 3.10 | [cp310](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp310-cp310-manylinux_2_28_x86_64.whl) | [cp310](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp310-cp310-macosx_13_0_arm64.whl) |
| 3.11 | [cp311](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp311-cp311-manylinux_2_28_x86_64.whl) | [cp311](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp311-cp311-macosx_13_0_arm64.whl) |
| 3.12 | [cp312](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp312-cp312-manylinux_2_28_x86_64.whl) | [cp312](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp312-cp312-macosx_13_0_arm64.whl) |
| 3.13 | [cp313](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp313-cp313-manylinux_2_28_x86_64.whl) | [cp313](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp313-cp313-macosx_13_0_arm64.whl) |
| 3.14 | [cp314](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp314-cp314-manylinux_2_28_x86_64.whl) | [cp314](https://github.com/l-labs/l-sdk/releases/download/lv4-beta-20261228-1/l_native-2026.12.28.1-1lpy-cp314-cp314-macosx_13_0_arm64.whl) |

Python calls L with the wheel alone. For calls from L to Python take the L
executable of the same release too, [the one for your
processor](../../../README.md#choose-your-setup). Save it as `l` in the folder of the
wheel, and type `chmod u+x ./l`. A browser on a Mac marks its downloads, and macOS
doesn't start them: `xattr -d com.apple.quarantine ./l` takes the mark off.
All commands below run in that folder. In zsh, the shell of a Mac, type
`setopt interactive_comments` first, for the comments in them.

There is no wheel for free-threaded Python (`python3.14t`), for PyPy or for
musl Linux such as Alpine. With a free-threaded Python the load ends in
`python: .. lPy needs 3.10 to 3.14, not free-threaded: set L_PYTHON`, or, if
an lPy was put beside it by hand, in `python: lPy does not support
free-threaded Python`.

The wheel and L have to come from one release. If they don't, the load ends
in `python: lPy .. is from another release than L ..: install the lPy wheel
of the release this L is from`.

There is one Linux file, for every processor with AVX2 (x86-64-v3). You need
not choose between AVX2 and AVX-512, as you do for the SDK archive. This
prints `1` if your processor will do:

```sh
grep -c -m1 -w avx2 /proc/cpuinfo                                               # 1: yes. 0: no
```

The release also has `l_native-VERSION-cp310-abi3-PLATFORM.whl`. That is the
SDK for Python without lPy, and it needs the SDK archive's libraries.

## Install the wheel

This installs lPy for CPython 3.12 on Linux, in a virtual environment of its
own. For another version or macOS, change the tags in the name:

```sh
python3.12 -m venv lpy-env                                                      # Match the wheel's CPython version
# Install the local wheel without extra packages
lpy-env/bin/python -m pip install --force-reinstall --no-deps \
  ./l_native-*-1lpy-cp312-cp312-manylinux_2_28_x86_64.whl                       # Select the Linux x86-64 build with lPy
lpy-env/bin/python -c 'from lpy import l; print(l("1+1"))'                      # Start the bridge and print two
```

Expect `2`. The wheel holds all that lPy needs: the packages `lpy` and `l`, and
L itself as `libembedl`. It needs no SDK archive and no `L_LIB_DIR`.

lPy is for everyone. Its wheel carries `libembedl` for lPy's own use only.
There is no licence key and no licence file to install. The L in the wheel, and
the L executable, start for 30 days after their release was made; then a new
process says that the term has expired: take a newer release.
L is proprietary, as [LICENSE](../../LICENSE) says.

Install one of the two wheels in an environment, never both: they share a name,
so without `--force-reinstall` pip leaves an installed l-native of the same
version in place, and `lpy` is missing.

| Optional | What it adds |
| --- | --- |
| `numpy` | Vectors cross as NumPy arrays, from NumPy 2 on without a copy. Without it they cross as memoryviews |
| `pandas`, `pyarrow` | Only for your own code: lPy needs neither. [`frame.py`](examples/frame.py) goes to a DataFrame and back |

```sh
lpy-env/bin/python -m pip install numpy pandas                                  # For the examples
```

## First call from Python

Save this as `first.py`:

```python
import lpy                                                                      # The bridge
from lpy import l                                                               # Starts L in this process

l["px"] = [40, 2]                                                               # Python to L: a vector
print(l("sum px"))                                                              # L to Python: 42
l["twice"] = lambda x: 2 * x                                                    # Give L a Python function
print(l("twice 21"))                                                            # L calls it: 42
lpy.stop()                                                                      # End L
```

```sh
lpy-env/bin/python first.py                                                     # Prints 42 twice
```

## Start in L

The wheel holds the L side too, `p.q`. Ask its Python where:

```sh
lpy-env/bin/python -m lpy --q-path                                              # Print the full path of p.q
```

Start `./l` and load that path. Python starts there and then, with the packages
of the environment that holds the wheel:

```q
\l /home/me/lpy-env/lib/python3.12/site-packages/lpy/_lib/p.q                   / The path printed above
.p.eval "6*7"                                                                   / 42, computed by Python
.p.set[`twice;{x+x}];                                                           / Give Python a function of L
.p.eval "twice(21)"                                                             / Python calls it: 42
```

You can also copy `p.q` beside your scripts and write `\l p.q`.

### Choose the Python

`p.q` looks for the interpreter in this order:

1. `L_PYTHON`, the path of a Python interpreter.
2. The Python that `p.q` is installed in. A copy elsewhere has none.
3. The active virtual environment, `VIRTUAL_ENV`.
4. `python3` on `PATH`.

That interpreter must have lPy installed and a shared `libpython`. Python from
uv, conda, Homebrew and python.org has one; on Debian and Ubuntu install
`libpython3.12` for `python3.12`. `.p.exe` is the interpreter that was taken.

`\l` ends a file name at the first blank. If the path of `p.q` has one, copy
`p.q` beside your scripts and set `L_PYTHON` to the interpreter.

## When something is wrong

| What you see | Why, and what to do |
| --- | --- |
| `./l: Permission denied` | `chmod u+x ./l` |
| macOS refuses to start `l` | The browser's mark is still on it: `xattr -d com.apple.quarantine ./l` |
| macOS: an app of your own that is signed with the hardened runtime can't load L | It needs an entitlement: see [The release binary](../../../docs/LREF.md#the-release-binary) |
| `No module named 'lpy'` | The plain `l-native` wheel is installed, or another Python runs. Install the `1lpy` wheel with `--force-reinstall`, and run the environment's own `python` |
| pip: `looks like a filename, but the file does not exist` | The name in the command isn't that of your file: change `cp312` and the platform, and run it in the folder of the wheel |
| pip: `is not a supported wheel on this platform` | The `cp` number or the platform of the file isn't this Python's. [Choose the wheel](#choose-the-wheel) again |
| `python: no lPy: run ..` | L found a Python without lPy, often the system's. Set `L_PYTHON` to the Python that has it. The command that L prints is for a Python of your own: run it in the folder of the wheel. A system Python on Debian or Ubuntu refuses it (`externally-managed-environment`): [make an environment](#install-the-wheel) |
| `python: .. has no shared library: install libpython..` | That Python can't be loaded into L. Install the package it names, or set `L_PYTHON` to another Python |
| `python: cannot run ..: set L_PYTHON to your python3` | No interpreter by that name. Set `L_PYTHON` to its full path |
| `python: .. lPy needs 3.10 to 3.14, not free-threaded` | No wheel exists for that Python. Set `L_PYTHON` to another one |
| `python: lPy .. is from another release than L ..` | Take the wheel and the L executable from one release |
| `python: this L already opened ..: restart L to use ..` | One L process hosts one Python |
| Another `L_PYTHON` changes nothing | L has a Python already and keeps it: `.p.exe` names it. Restart L |
| `nyi` from `\l` | The path of `p.q` has a blank: see [Choose the Python](#choose-the-python) |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | The release is more than 30 days old: take a newer one |

## Coming from embedPy

Many names are the ones you know: `p)`, `.p.e`, `.p.eval`, `.p.qeval`, `.p.get`,
`.p.set`, `.p.import`, `.p.pykw`, `.p.pyarglist`, `.p.pykwargs`, and
`` module`:name `` for an attribute. A script still needs changes:

| You wrote | Write |
| --- | --- |
| `` .p.eval["1+1"]` ``, `` f[x]` `` | `.p.eval "1+1"`, `f x`: the answer is an L value already, and a trailing `` ` `` is a `type` error |
| `` np[`:arange;3]` `` | `` np[`:arange;3] ``, for the same reason |
| `` f[1;`z pykw 10] `` | `` f[1;.p.pykw[`z;10]] `` |

And check these:

- `.p.eval` and `.p.get` answer with the L value, or with a function if the
  object is callable. For the Python object use `.p.pyeval` and `.p.pyget`.
- A function's result is converted to L. `>` keeps it in Python.
- A Python function has a rank in L, the number of its arguments without a
  default: see [Rank](README.md#rank). So `f/` and `f'` work, and a call with too
  few arguments is a projection.
- Dates, times and guids aren't converted: see [Limits](README.md#limits).
- Python can start L too, with `from lpy import l`.

## See what it does

On Linux x86-64 a tracer shows the time in each function while your program
runs, and which vectors were copied: see [Probes](README.md#probes).
