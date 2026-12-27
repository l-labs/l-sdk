"""Run in a fresh process with the lPy wheel. NumPy is optional."""
import lpy                                                                      # Use module-level shutdown
from lpy import Symbols, Table, l                                               # Start on first access to the live namespace


def main():                                                                     # Demonstrate an L call inside a Python transform
    trades = Table(ticker=Symbols(["IBM", "AMD", "IBM"]), px=[10, 20, 30])      # Keep repeated tickers as symbols
    l["trades"] = trades                                                        # Publish the source table to L
    l("shift:{x+y};42")                                                         # Define addition in the live session
    shift = l.shift                                                             # Capture the L function for the callback

    def reprice(table, /, ticks=1):                                             # Allow a caller-selected price increment
        return table.replace(px=lambda prices: shift(prices, ticks))            # Replace prices via L while retaining tickers

    l["reprice"] = reprice                                                      # Make the callback callable from L
    revised = l("reprice[trades;2]")                                            # Run a two-tick adjustment
    assert list(revised["px"]) == [12, 22, 32]                                  # Check every updated price
    assert list(trades["px"]) == [10, 20, 30]                                   # Check that the input is unchanged
    assert revised["ticker"].count("IBM") == 2                                  # Preserve repeated symbol values
    print(l.sum(revised["px"]))                                                 # Display the new price total


if __name__ == "__main__":                                                      # Run only as a script
    try:                                                                        # Ensure shutdown even on assertion failure
        main()                                                                  # Run the round trip
    finally:                                                                    # Release the session on every path
        lpy.stop()                                                              # Stop the embedded interpreter
