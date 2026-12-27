# Walkthrough: find a fault with VS Code

You start a small program, stop in it, look around, and catch an error where it
is raised. You need VS Code with the
[extension](https://github.com/l-labs/l-sdk/blob/main/dbg/vscode/README.md#install) and
the L executable. The files are in
[`examples`](https://github.com/l-labs/l-sdk/tree/main/dbg/vscode/examples).

The program adds up what the fills of a day cost,
[`fills.q`](https://github.com/l-labs/l-sdk/blob/main/dbg/vscode/examples/fills.q):

```q
fee:`A`B!1.5 2                                                                  / the fee per symbol
cost:{[s;px;n]                                                                  / one fill: symbol, price and number
  gross:px*n;                                                                   / what the shares cost
  gross+fee s}                                                                  / and the fee
day:{[t] sum cost'[t`s;t`px;t`n]}                                               / all fills of a table
.dbg.wait[];                                                                    / hold here until an editor attaches
show day([]s:`A`B;px:10 20f;n:100 50)                                           / 2003.5
show cost[`A;"12";100]                                                          / the price came in as text: type
```

## Contents

- [1. Open the folder and set a breakpoint](#1-open-the-folder-and-set-a-breakpoint)
- [2. Start the program](#2-start-the-program)
- [3. Attach](#3-attach)
- [4. Take one step](#4-take-one-step)
- [5. Ask L something](#5-ask-l-something)
- [6. Stop only where it matters](#6-stop-only-where-it-matters)
- [7. Catch the error](#7-catch-the-error)
- [8. Finish](#8-finish)

## 1. Open the folder and set a breakpoint

```sh
code dbg/vscode/examples                                                        # Its .vscode/launch.json is ready
```

Open `fills.q` and click in the margin left of line 5, `gross:px*n;`. A red dot
appears.

## 2. Start the program

In a terminal, in the same folder:

```sh
l fills.q -e 127.0.0.1:4711                                                     # It shows where it waits
```

L prints `L debugger: 127.0.0.1:4711` and holds at `.dbg.wait[]`, line 8. The
prompt `l>)` is L's own debugger in the terminal. You don't need it here.

## 3. Attach

Press F5. The program runs on to line 5 and stops there, before the line has
run. The Run and Debug view shows:

- **Call Stack**: `cost` line 5, called by `day` line 7, called by the script,
  line 9.
- **Variables**: `s` is `` `A ``, `px` is `10f`, `n` is `100`, and `gross` is
  not yet assigned.

## 4. Take one step

Press F10, Step Over. The arrow moves to line 6 and `gross` is `1000f`.

## 5. Ask L something

Type into the Debug Console. It runs in the function that is stopped, so it sees
the locals:

```text
fee s
1.5
gross+fee s
1001.5
```

## 6. Stop only where it matters

Right-click the red dot, choose "Edit Breakpoint" and enter `n<60`. Press F5: the
first fill has passed line 5, and the second has `n` 50, so the program stops
again. Without that condition it would stop at each fill.

## 7. Catch the error

Press F5 once more. The terminal prints `2003.5`, the right total. Then the
editor stops at line 5 with `type`: "Uncaught errors" is on in the Breakpoints
view, so nothing else had to be set.

Look at **Variables**: `px` is `"12"`, in quotes. The price came in as text, and
the call stack shows where from: line 10 of the script. Try the cure in the
Debug Console:

```text
"F"$px
12f
```

## 8. Finish

Press F5. Nobody catches the error, so L leaves the script there. The terminal
shows the error and L's prompt. Enter `exit 0` to end L, and VS Code ends the
session.

Change line 10 to pass `"F"$"12"` and start again: L prints `2003.5` and
`1201.5` and ends by itself, because it now reaches `exit 0` in line 11.
