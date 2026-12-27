"""debug.py: Python runs L. It opens the debug port and waits for an editor.

    python debug.py [PORT]
"""
import os                                                                       # Start L's file lookups beside this example
from pathlib import Path                                                        # Locate this example's folder
import sys                                                                      # Read the optional port

import lpy                                                                      # Use module-level shutdown
from lpy import l                                                               # Start L in this process


def quote(px):                                                                  # Price two units: a Python function that calls L
    return l.charge(px, 2)                                                      # pdb stops here, the editor inside charge


def main(port):                                                                 # Open the port, wait, then make the calls to debug
    os.chdir(Path(__file__).resolve().parent)                                   # L cannot load a path that holds a blank
    l(f'.dbg.listen "127.0.0.1:{port}"')                                        # Prints the address; this machine only
    l('system "l charge.q";0')                                                  # Load from a file, so the editor can show it
    l["quote"] = quote                                                          # Register the callback in L
    l('while[not system"e";system"sleep 0.1"];.dbg.wait[]')                     # Attaching sets \e 1; then hold for the breakpoints
    print(l("quote 20"), flush=True)                                            # Go from L through Python into charge: 42
    try:                                                                        # The editor stops at the error before Python sees it
        l.charge("bad", 2)                                                      # Text has no product
    except RuntimeError as error:                                               # L's error arrives once the editor continues
        print(error, flush=True)                                                # Show its text: type


if __name__ == "__main__":                                                      # Run only as a script
    try:                                                                        # Stop L on every path
        main(sys.argv[1] if len(sys.argv) > 1 else "4711")                      # The port launch.json names
    finally:                                                                    # Runs after success and failure
        lpy.stop()                                                              # Stop L, which closes the port
