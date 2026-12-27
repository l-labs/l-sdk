"""Run the scripts here, each in an L of its own, and two of the examples.

    python test.py L [FOLDER]

L is the L executable. This Python has the lPy wheel, or FOLDER holds a build
(lpy.so and the package lpy). What needs NumPy is left out if it isn't there.
"""
from importlib.util import find_spec                                            # Is NumPy there, without loading it
import os                                                                       # The environment that the scripts get
from pathlib import Path                                                        # This folder, wherever the test is started
import subprocess                                                               # One process for each script
import sys                                                                      # This interpreter, the arguments and the exit status

HERE = Path(__file__).resolve().parent                                          # tests, with examples beside it
SUITES = {"test.q": "LPY OK", "two_way.q": "LPY TWO WAY OK",                    # Each script and the line that says it came through
          "live.q": "LPY LIVE OK"}                                              # These need Python alone
NUMPY = {"tickers.q": "LPY TICKERS OK", "numpy.q": "LPY NUMPY OK",              # These need NumPy
         "arrays.q": "LPY ARRAYS OK", "probe.q": "LPY PROBE OK",                # and these
         "../examples/example.q": "200",                                        # The total that the example shows
         "../examples/fit.q": "IBM 2     10"}                                   # The line through IBM's prices


def main(host, folder=None):                                                    # The L executable, and a build if there is one
    env = dict(os.environ, L_PYTHON=sys.executable,                             # L opens this very Python
               OPENBLAS_NUM_THREADS="1")                                        # and NumPy starts no threads of its own
    if folder:                                                                  # A build: the wheel says itself where it is
        env["L_PY_DIR"] = str(Path(folder).resolve())                           # Whole, as each script runs in its own folder
    # L hosts Python and never finalizes it, so LeakSanitizer would report all
    # that CPython still holds at the exit
    env.setdefault("ASAN_OPTIONS", "detect_leaks=0")                            # The user's own setting stands
    host = str(Path(host).resolve())                                            # A path from here must hold in another folder
    todo = SUITES | NUMPY if find_spec("numpy") else SUITES                     # What this Python can run
    for name, marker in todo.items():                                           # One after the other
        script = (HERE / name).resolve()                                        # The scripts load ../p.q
        run = subprocess.run([host, script.name, "-q", "-s", "2"],              # Quiet, with two workers if there are processors for them: test.q uses peach
                             cwd=script.parent, env=env, timeout=60,            # In the script's folder, and not for ever
                             stdin=subprocess.DEVNULL, text=True,               # Nobody types
                             capture_output=True)                               # Both streams
        said = [line.rstrip() for line in run.stdout.splitlines()]              # L pads the columns of a table
        if run.returncode or marker.rstrip() not in said or run.stderr:         # Status, line and no complaint
            sys.exit(f"{name} exited {run.returncode}\n"                        # The status alone rarely tells why
                     f"{run.stdout}\n{run.stderr}")                             # So show all that the script said
        left = [line for line in said if line.startswith("left out")]           # What the script had to skip
        print(", ".join([f"{script.name}: ok", *left]))                         # One line for each
    if todo is SUITES:                                                          # Say it, or three lines look like all
        print("left out, no NumPy here:", *(Path(n).name for n in NUMPY))       # by name


if __name__ == "__main__":                                                      # Run only as a script
    if len(sys.argv) not in (2, 3):                                             # The executable is needed
        sys.exit(__doc__)                                                       # How to call it
    main(*sys.argv[1:])                                                         # The first script that fails ends it
