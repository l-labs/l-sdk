"""python3 -m lpy --q-path prints where p.q is, for \\l in L."""
import sys                                                                      # Arguments, streams and the exit status
from pathlib import Path                                                        # Locate p.q relative to this module


def main(args):                                                                 # Print the path, or say what went wrong
    if args != ["--q-path"]:                                                    # One question is answered here
        print("usage: python3 -m lpy --q-path", file=sys.stderr)                # Name it
        return 2                                                                # The usual status for a usage error
    path = Path(__file__).resolve().parent / "_lib" / "p.q"                     # The wheel keeps it beside lpy.so
    if not path.is_file():                                                      # A damaged install, or a build tree
        print(f"lpy: {path} is missing: reinstall the lPy wheel",               # Say which file, and what to do
              file=sys.stderr)                                                  # A caller reads the path from standard output
        return 1                                                                # Nothing on standard output
    if " " in str(path) or "\t" in str(path):                                   # L ends the name of a file to load at a blank
        print(f"lpy: {path} has a blank, and L cannot load a path with one: "   # Name the path and the reason
              "copy p.q beside your scripts and set L_PYTHON to "               # A copy cannot tell which Python it came from
              f"{sys.executable}", file=sys.stderr)                             # The remedy, and nothing on standard output
        return 1                                                                # A path that cannot be used is not printed
    print(path)                                                                 # The path and nothing else
    return 0                                                                    # a script can take the output as it is


if __name__ == "__main__":                                                      # Run by python3 -m lpy
    sys.exit(main(sys.argv[1:]))                                                # L is never started
