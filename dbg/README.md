# Debug L code

L has a debugger built in. It stops where an error is raised or where you want
it to, shows who called whom, and lets you step, read and change variables and
run any L in a function that is stopped. You can use it from the terminal, from
VS Code or from Neovim. There is nothing to install but the editor's side. This
page fits the L of this release.

The [walkthrough](vscode/WALKTHROUGH.md) finds a fault in ten minutes. This page
is the whole debugger.

## Contents

- [Start](#start)
- [Three front ends](#three-front-ends)
  - [Terminal](#terminal)
  - [VS Code](#vs-code)
  - [Neovim](#neovim)
- [Breakpoints](#breakpoints)
  - [Condition, hit count, once](#condition-hit-count-once)
  - [Text without a stop](#text-without-a-stop)
  - [Switch off, delete](#switch-off-delete)
  - [A variable is set](#a-variable-is-set)
  - [Code that isn't there yet](#code-that-isnt-there-yet)
- [Step](#step)
- [Look around and change](#look-around-and-change)
  - [Frames](#frames)
  - [Variables](#variables)
  - [Show it at each stop](#show-it-at-each-stop)
  - [Change a value](#change-a-value)
- [At an error](#at-an-error)
- [Threads and `-s`](#threads-and--s)
- [Attach to a running L](#attach-to-a-running-l)
  - [On another machine](#on-another-machine)
- [Security](#security)
- [Every command](#every-command)
  - [The other commands](#the-other-commands)
- [The same from L](#the-same-from-l)
  - [Does memory grow?](#does-memory-grow)
  - [Note an error and go on](#note-an-error-and-go-on)
- [Known limits](#known-limits)
- [When something is wrong](#when-something-is-wrong)
- [Test this page](#test-this-page)

## Start

The examples use [`fills.q`](vscode/examples/fills.q), which adds up what the
fills of a day cost. Its last call gets a price that came in as text:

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

| Start | What it does |
| --- | --- |
| `l app.q -e 1` | Errors stop in the terminal, at the prompt `l>)`. For a program that runs already: `\e 1` |
| `l app.q -e 127.0.0.1:4711` | Opens a port for an editor and prints `L debugger: 127.0.0.1:4711`. With port `0` L takes a free one and prints it |
| `l app.q` | No stop at errors: L prints them, as always |
| `.dbg.wait[]` in the program | Holds it there until you go on. Without a terminal and without a port it does nothing |
| `.dbg.listen 4711` in the program | Opens the port later, for this machine only, and gives its number |

## Three front ends

### Terminal

```sh
cd dbg/vscode/examples                                                          # Paths in the output count from here
l fills.q -e 1                                                                  # The prompt l>) is the debugger's
```

A line that begins with a [command](#every-command) is that command. Any other
line is L, and runs in the function that is stopped. The arrow marks the line
that runs next, and `·` a variable that has no value yet:

```text
$ l fills.q -e 1
stopped: wait in script at fills.q:8
   7  day:{[t] sum cost'[t`s;t`px;t`n]}
 → 8  .dbg.wait[];
      ^^^^^^^^^^^^
   9  show day([]s:`A`B;px:10 20f;n:100 50)
l>)break cost
break: #1 at fills.q:5  gross:px*n
l>)continue
stopped: breakpoint 1 in cost at fills.q:5
   4  cost:{[s;px;n]
 → 5    gross:px*n;
        ^^^^^^^^^^
   6    gross+fee s}
   s=`A  px=10f  n=100  gross=·
l>)n*2
200
l>)continue
...
l>)exit 0
```

In the transcripts of this page, `...` stands for lines that are left out, and
so are the comments beside the code of `fills.q`. In a narrow terminal L cuts
long lines and puts `…` there.

### VS Code

Install the [extension](vscode/README.md#install) and put this in
`.vscode/launch.json`. The folder `dbg/vscode/examples` has it already:

```json
{
  "version": "0.2.0",
  "configurations": [
    { "type": "l", "request": "attach", "name": "Attach to L", "port": 4711, "stopOnEntry": false }
  ]
}
```

1. Open `fills.q` and click left of line 5, `gross:px*n;`.
2. In a terminal: `l fills.q -e 127.0.0.1:4711`.
3. Press F5. The program stops at line 5, with `s`, `px` and `n` under
   Variables. Type `fee s` in the Debug Console: `1.5`.

### Neovim

You need [nvim-dap](https://github.com/mfussenegger/nvim-dap). In `init.lua`:

```lua
vim.filetype.add({ extension = { q = 'q' } })
local dap = require('dap')
dap.adapters.l = { type = 'server', host = '127.0.0.1', port = 4711 }
dap.configurations.q = {
  { type = 'l', request = 'attach', name = 'Attach to L', stopOnEntry = false },
}
vim.keymap.set('n', '<F5>', dap.continue)
vim.keymap.set('n', '<F9>', dap.toggle_breakpoint)
vim.keymap.set('n', '<F10>', dap.step_over)
vim.keymap.set('n', '<F11>', dap.step_into)
vim.keymap.set('n', '<F12>', dap.step_out)
```

1. Open `fills.q`, go to line 5 and press F9.
2. In a terminal: `l fills.q -e 127.0.0.1:4711`.
3. Press F5. Neovim stops at line 5. `:lua require('dap').repl.open()` opens a
   prompt: type `fee s`, and it says `1.5`.

`:lua require('dap').set_breakpoint('n<60')` sets a condition, and
`:lua require('dap').disconnect()` leaves the program running.

## Breakpoints

A breakpoint stops before its statement runs.

| Kind | Terminal | VS Code | Neovim, after `require('dap').` |
| --- | --- | --- | --- |
| Line | `break fills.q:5` | Click left of the line | `toggle_breakpoint()` |
| Statement of a line | `break app.q:1:20`: the first that begins at column 20 or later | Inline Breakpoint | |
| Function | `break cost` | Breakpoints, `+`, `cost` | |
| Condition | `break cost if n<60` | Edit Breakpoint, Expression: `n<60` | `set_breakpoint('n<60')` |
| Hit count | `break cost hits>1`: from the second on | Hit Count: `2`, the second and each later one | `set_breakpoint(nil, '2')` |
| Text without a stop | `log cost "gross {px*n}"` | Add Logpoint: `gross {px*n}` | `set_breakpoint(nil, nil, 'gross {px*n}')` |
| Once | `tbreak cost` | | |
| A variable is set | `watch fee` | Right-click it under Variables, Break on Value Change | |
| Error that nobody catches | `-e 1` or `\e 1` | Uncaught errors, on by default | On by default |
| Each error | | All errors | `set_exception_breakpoints({ 'raised' })`, once attached |

### Condition, hit count, once

```text
$ l fills.q -e 1
...
l>)break cost if n<60
break: #1 at fills.q:5  gross:px*n
l>)break fills.q:6 hits>1
break: #2 at fills.q:6  gross+fee s
l>)tbreak day
break: #3 at fills.q:7  sum cost'[t`s;t`px;t`n]
l>)info break
#1  cost  fills.q:5  hits 0  if n<60
#2  cost  fills.q:6  hits 0  hits>1
#3  day  fills.q:7  hits 0  (once)
l>)continue
...
l>)continue
...
l>)info break
#1  cost  fills.q:5  hits 2  if n<60
#2  cost  fills.q:6  hits 1  hits>1
```

### Text without a stop

`log` prints the text each time, with each `{...}` replaced by its value:

```text
$ l fills.q -e 1
...
l>)log cost "gross {px*n} for {s}"
log: #1 at fills.q:5
l>)continue
gross 1000f for `A
gross 1000f for `B
2003.5
gross 'type for `A
stopped: 'type in cost at fills.q:5
   4  cost:{[s;px;n]
 → 5    gross:px*n;
        ^^^^^^^^^^
   6    gross+fee s}
   s=`A  px=char vector 2  n=100  gross=·
   "12" * 100
```

### Switch off, delete

A number means one breakpoint. Without a number, all of them:

```text
$ l fills.q -e 1
...
l>)break cost
break: #1 at fills.q:5  gross:px*n
l>)break day
break: #2 at fills.q:7  sum cost'[t`s;t`px;t`n]
l>)disable 1
l>)info break
#1  cost  fills.q:5  hits 0  (disabled)
#2  day  fills.q:7  hits 0
l>)enable 1
l>)delete 2
l>)info break
#1  cost  fills.q:5  hits 0
l>)delete
l>)info break
no breakpoints
```

### A variable is set

`watch` stops after a statement that stores into the variable, also if the value
stays the same. A global is watched until `unwatch`. A local belongs to one
call, and at most three of them can be watched:

```text
$ l fills.q -e 1
...
l>)break cost
break: #1 at fills.q:5  gross:px*n
l>)continue
...
l>)watch gross
watch: gross (this call's local, until it returns)
l>)delete
l>)continue
stopped: watch gross in cost at fills.q:6
   5    gross:px*n;
 → 6    gross+fee s}
        ^^^^^^^^^^^
   7  day:{[t] sum cost'[t`s;t`px;t`n]}
   gross=1000f  s=`A  px=10f  n=100
l>)watch fee
watch: fee
l>)info watch
watch fee
l>)unwatch
unwatch: every watch removed
```

### Code that isn't there yet

A breakpoint on a function or line that L hasn't loaded waits for it. In the
terminal it says `unverified: no L word there`, in an editor it is hollow. It
works as soon as the code is loaded, so you can set it at the first
`.dbg.wait[]`.

## Step

| Terminal | Keys | VS Code | What it does |
| --- | --- | --- | --- |
| `next` | F10, Shift-Right, Enter for once more | F10 | Runs this statement, with what it calls |
| `step` | F11, Shift-Down | F11 | Goes into the function that the statement calls |
| `finish` | Shift-F11, Shift-Up | Shift-F11 | Runs until this function returns, and shows what it gave |
| `until 6` | | Run to Cursor | Runs to line 6 |
| `continue` | F5, Alt-Right | F5 | Runs to the next stop |

`next 3` does it three times, and so do `step 3` and `finish 3`. If a statement
calls several functions, VS Code's Step Into Target lets you choose one.

```text
$ l fills.q -e 1
...
l>)break day
break: #1 at fills.q:7  sum cost'[t`s;t`px;t`n]
l>)continue
...
l>)step
stopped: step in cost at fills.q:5
   4  cost:{[s;px;n]
 → 5    gross:px*n;
        ^^^^^^^^^^
   6    gross+fee s}
   s=`A  px=10f  n=100  gross=·
l>)next
stopped: step in cost at fills.q:6
   5    gross:px*n;
 → 6    gross+fee s}
        ^^^^^^^^^^^
   7  day:{[t] sum cost'[t`s;t`px;t`n]}
   gross=1000f  s=`A  px=10f  n=100
l>)until 6
break: #2 at fills.q:6  gross+fee s
stopped: breakpoint 2 in cost at fills.q:6
   5    gross:px*n;
 → 6    gross+fee s}
        ^^^^^^^^^^^
   7  day:{[t] sum cost'[t`s;t`px;t`n]}
   s=`B  px=20f  n=50  gross=1000f
l>)finish
stopped: finish in day at fills.q:7
   returned cost = float vector 2
   6    gross+fee s}
 → 7  …ay:{[t] sum cost'[t`s;t`px;t`n]}
               ^^^^^^^^^^^^^^^^^^^^^^^
   8  .dbg.wait[];
   t=table 2x3
```

The second fill came in `next`, because `cost` runs for each of them. `finish`
shows what they gave together.

## Look around and change

### Frames

`bt` lists the calls, the innermost first. `up`, `down` and `frame N` choose
the one that the other commands and your L look at:

```text
$ l fills.q -e 1
...
l>)break cost if n<60
break: #1 at fills.q:5  gross:px*n
l>)continue
...
l>)bt
→ #0  cost  fills.q:5:3  gross:px*n;
  #1  day  fills.q:7:10  day:{[t] sum cost'[t`s;t`px;t`n]}
  #2  script  fills.q:9:1  show day([]s:`A`B;px:10 20f;n:100 50)
l>)up
...
l>)print t
table 2x3  refs 13
s px n
--------
A 10 100
B 20 50
l>)frame 0
#0  cost  fills.q:5:3  gross:px*n;
   4  cost:{[s;px;n]
 → 5    gross:px*n;
        ^^^^^^^^^^
   6    gross+fee s}
l>)list
   2  / Start it with a debug port, then attach VS Code:  l fills.q -e 127.0.…
   3  fee:`A`B!1.5 2
   4  cost:{[s;px;n]
 → 5    gross:px*n;
        ^^^^^^^^^^
   6    gross+fee s}
   7  day:{[t] sum cost'[t`s;t`px;t`n]}
   8  .dbg.wait[];
```

### Variables

```text
$ l fills.q -e 1
...
l>)break cost if n<60
break: #1 at fills.q:5  gross:px*n
l>)continue
...
l>)locals
s  sym  `B
px  float  20f
n  long  50
gross  (not yet assigned)
l>)args
s  `B
px  20f
n  50
l>)print px
float  20f
l>)print -h px
type=-9h  attr=`  count=1  rc=13  mem=`cell  flags=0  codec=-2  bytes=0  facts=`block`xl`xm!0 0 0
20f
l>)px*n
1000f
```

### Show it at each stop

```text
$ l fills.q -e 1
...
l>)break cost
break: #1 at fills.q:5  gross:px*n
l>)continue
...
l>)display px*n
1: px*n = 1000f
l>)info display
1: px*n  (in cost)
l>)next
stopped: step in cost at fills.q:6
   5    gross:px*n;
 → 6    gross+fee s}
        ^^^^^^^^^^^
   7  day:{[t] sum cost'[t`s;t`px;t`n]}
   gross=1000f  s=`A  px=10f  n=100
   1: px*n = 1000f
l>)undisplay 1
```

### Change a value

Assign to it. The function goes on with the new value, and `locals` shows it
from the next stop on:

```text
$ l fills.q -e 1
...
l>)break cost
break: #1 at fills.q:5  gross:px*n
l>)continue
...
l>)n:200
l>)next
stopped: step in cost at fills.q:6
   5    gross:px*n;
 → 6    gross+fee s}
        ^^^^^^^^^^^
   7  day:{[t] sum cost'[t`s;t`px;t`n]}
   n=200  gross=2000f  s=`A  px=10f
```

In VS Code double-click the value under Variables, or type the same line in the
Debug Console. In Neovim type it in the REPL.

## At an error

The stop shows the error and what it was given, here `"12" * 100`. Then:

| Type | What happens |
| --- | --- |
| `:VALUE` | The program goes on as if the failed operation had given VALUE. After `up`, as if that call had |
| `` '`text `` or `'"text"` | Raises this error instead |
| `\` | Leaves the program and goes back to the prompt `l>` |
| `continue` | The error goes on to the caller, as without a debugger |

```text
$ l fills.q -e 1
...
l>)continue
2003.5
stopped: 'type in cost at fills.q:5
   4  cost:{[s;px;n]
 → 5    gross:px*n;
        ^^^^^^^^^^
   6    gross+fee s}
   s=`A  px=char vector 2  n=100  gross=·
   "12" * 100
l>)"F"$px
12f
l>):100*"F"$px
1201.5
```

The value `1200f` took the place of `px*n`, `cost` added the fee, and the
program printed its result and went on.

```text
$ l fills.q -e 1
...
l>)continue
...
l>)'`price
stopped: 'price in script at fills.q:10
    9  show day([]s:`A`B;px:10 20f;n:100 50)
 → 10  show cost[`A;"12";100]
       ^^^^^^^^^^^^^^^^^^^^^^
   11  exit 0
   "q"["show cost[`A;\"12\";100]               ]
l>)\
l>cost[`A;12f;100]
1201.5
```

At the prompt `l>` these commands work as well: `break`, `tbreak`, `watch`,
`unwatch`, `info`, `delete`, `disable`, `enable`, `display` and `undisplay`:

```text
$ l fills.q -e 1
...
l>)continue
...
l>)\
l>break cost
break: #1 at fills.q:5  gross:px*n
l>cost[`A;12f;100]
stopped: breakpoint 1 in cost at fills.q:5
   4  cost:{[s;px;n]
 → 5    gross:px*n;
        ^^^^^^^^^^
   6    gross+fee s}
   px=12f  s=`A  n=100  gross=·
l>)continue
1201.5
```

## Threads and `-s`

The debugger works on L's main thread, which an editor shows as `main`. What
`peach` runs on other threads doesn't stop at a breakpoint and prints no
logpoint. An error there stops where `peach` was called:

```q
/ many.q: the cost of many fills, on several threads
cost:{[px;n]                                                                    / a price and a number
  px*n}                                                                         / a symbol as price is an error
.dbg.wait[];                                                                    / time to set breakpoints
show sum cost[2] peach til 100                                                  / 9900
show {cost[`a;x]} peach 1 2                                                     / type
exit 0                                                                          / the end
```

```text
$ l many.q -e 1 -s 4
...
l>)break cost if n>98
break: #1 at many.q:3  px*n
l>)continue
9900
stopped: 'type in script at many.q:6 (raised in .q.peach)
   5  show sum cost[2] peach til 100
 → 6  show {cost[`a;x]} peach 1 2
      ^^^^^^^^^^^^^^^^^^^^^^^^^^^
   7  exit 0
   {cost[`a;x]}':[1 2]
```

Start L with `-s 0`, and `peach` runs on the main thread, one after the other.
Then everything stops as usual:

```text
$ l many.q -e 1 -s 0
...
l>)break cost if n>98
break: #1 at many.q:3  px*n
l>)continue
stopped: breakpoint 1 in cost at many.q:3
   2  cost:{[px;n]
 → 3    px*n}
        ^^^^
   4  .dbg.wait[];
   px=2  n=99
l>)bt
→ #0  cost  many.q:3:3  px*n}
  #1  script  many.q:5:1  show sum cost[2] peach til 100
```

Without `-s` L uses several threads where the machine has them. With one or two
processors `peach` always runs on the main thread, whatever `-s` says.

## Attach to a running L

A program with a port needs no `.dbg.wait[]`. Start it, and attach when you want
to look:

```q
/ ticks.q: counts, twenty times a second
cnt:0                                                                           / how often it ran
tick:{[x] cnt::cnt+1;                                                           / one more
  y:cnt mod 10;                                                                 / its last digit
  y}                                                                            / the result
.z.ts:{tick x}                                                                  / the timer calls it
\t 50
```

```sh
l ticks.q -e 127.0.0.1:4711                                                     # Runs, and listens for a debugger
```

Attach and set a breakpoint in line 4, `y:cnt mod 10;`: the next call stops
there. Disconnect takes your breakpoints away and lets the program run on. You
can attach again as often as you like, one debugger at a time: a second one is
refused with `busy`.

While it is stopped, the whole program stands still, and its clients wait.

### On another machine

Keep the port on `127.0.0.1` there, and bring it here with ssh:

```sh
ssh -N -L 4711:127.0.0.1:4711 user@host                                         # Leave it running while you debug
```

Attach to `127.0.0.1:4711` as if L ran here. The sources must lie under the same
path on both machines, because L names a file by its path.

## Security

**Whoever reaches the port can run any code as the user who started L.** It has
no password, and `-u`, `-b` and `.z.pw` don't guard it.

- Always name `127.0.0.1`. Then only this machine can connect, but every user of
  this machine can. For another machine use the [tunnel](#on-another-machine).
- `0.0.0.0` opens it to the network. Don't.
- Leave `-e` with a port away in production.
- L refuses what would go below the language: reading and writing memory, machine
  code, breakpoints on machine instructions, and ending threads. It can't step
  back either.

## Every command

The name in brackets is short for the command. If your code has a variable of
that name, the short form means the variable, and L tells you so. `help` lists
them all.

| Command | What it does | Example |
| --- | --- | --- |
| `next [N]` (`n`) | Next statement, over calls | [Step](#step) |
| `step [N]` (`s`) | Next statement, into calls | [Step](#step) |
| `finish [N]` (`fin`) | Until this function returns | [Step](#step) |
| `until LINE` (`u`) | To a line | [Step](#step) |
| `continue` (`c`) | To the next stop | [Terminal](#terminal) |
| `jump LINE` (`j`) | Not available yet | [below](#the-other-commands) |
| `bt` (`w`) | The calls | [Frames](#frames) |
| `up [N]`, `down [N]` | The caller, and back | [Frames](#frames) |
| `frame [N]` (`f`) | Choose a call by its number | [Frames](#frames) |
| `list` (`l`) | More of the source | [Frames](#frames) |
| `print EXPR` (`p`) | A value and its type. `-h`: with its header | [Variables](#variables) |
| `locals` | All variables of the function | [Variables](#variables) |
| `args` | Its parameters | [Variables](#variables) |
| `display EXPR`, `undisplay [N]` | Show it at each stop, or no longer | [Show it at each stop](#show-it-at-each-stop) |
| `break PLACE [if C]` (`b`) | A breakpoint. `break .` sets or removes one at the current line, as F9 does | [Breakpoints](#breakpoints) |
| `tbreak PLACE` | A breakpoint for one stop | [Breakpoints](#condition-hit-count-once) |
| `log PLACE "TEXT"` | Print, don't stop | [Text](#text-without-a-stop) |
| `watch NAME`, `unwatch` | Stop when it is set, or no longer | [A variable is set](#a-variable-is-set) |
| `info break`, `info watch`, `info display` (`i`) | What is set | [Breakpoints](#breakpoints) |
| `delete [N]` (`d`), `disable [N]`, `enable [N]` | Remove, switch off and on | [Switch off](#switch-off-delete) |
| `core [FOLDER]` | Write the state of L into files for support | [below](#the-other-commands) |
| `help` (`h`) | All commands | [below](#the-other-commands) |
| `:VALUE`, `'ERROR`, `\` | Replace, raise, leave | [At an error](#at-an-error) |

More keys: F6 or Alt-Up is `up`, Shift-F6 or Alt-Down is `down`, F9 is
`break .`. On a Mac, let Option send Meta (Terminal) or Esc+ (iTerm2).

### The other commands

```text
$ l fills.q -e 1
...
l>)break cost
break: #1 at fills.q:5  gross:px*n
l>)continue
...
l>)break .
break: removed at fills.q:5
l>)info break
no breakpoints
l>)jump 6
jump: not available in this build (it needs the engine to move the next statement)
l>)help
...
l>)core .
...
l>)exit 0
```

`core` writes a snapshot, a file whose name ends in `.l`: L's version, its
threads, the last error with its values, and the names and sizes of the globals.
Beside it lies a memory image, if the system allows one. It holds your data, so
think before you send it.

## The same from L

A program can set its own breakpoints and look at itself:

| Call | What it does |
| --- | --- |
| `.dbg.break "fills.q:6"`, ``.dbg.break`cost`` | A breakpoint; gives its number |
| ``.dbg.break`at`if!(`cost;"n<60")`` | With a condition. `` `hit `` is a hit count, `` `log `` a text |
| ``.dbg.log[`cost;"n is {n}"]`` | A text without a stop |
| `.dbg.disable 1`, `.dbg.enable 1`, `.dbg.delete 1` | By number. `::` is all of them |
| ``.dbg.info`break``, ``.dbg.info`watch`` | What is set, as a table |
| ``.dbg.watch`fee``, `.dbg.display "fee"` | As the commands |
| `.dbg.next[]`, `.dbg.step[]`, `.dbg.finish[]`, `.dbg.continue[]` | As the commands, at a stop |
| `.dbg.stack[]` | The calls, as a table |
| `.dbg.locals 0`, `.dbg.eval[1;"count t"]` | The variables of a call, and L in it |
| `.dbg.save "stop"`, `.dbg.open "stop"` | Keep a stop in a file, and look at its calls and variables later. `.dbg.open[::]` goes back |
| `.dbg.status[]` | `\e`, how many stops are open, the chosen call, why L stopped, the script files, and the number of breakpoints |
| `.dbg.snap[]` | The state of L as a dictionary: version, memory, threads, the last error, and the globals with their sizes |
| `.dbg.core "."` | As the command [`core`](#the-other-commands): that state in a file, and a memory image beside it |
| `.dbg.leak[f;n]` | Runs `f[]` n times, and tells by how much the memory grew. See [below](#does-memory-grow) |
| `.Q.trp[f;x;h]`, `.Q.sbt` | Catch an error with its calls, and make text of them |

```text
$ l fills.q -e 1
...
l>).dbg.break`at`if!(`cost;"n<60")
1
l>).dbg.log[`cost;"n is {n}"]
2
l>).dbg.continue[]
...
l>)select name,line from .dbg.stack[]
name   line
-----------
cost   5
day    7
script 9
l>).dbg.eval[1;"count t"]
2
l>).dbg.locals 0
s    | `B
px   | 20f
n    | 50
gross| ()
```

Keep a stop, and look at it when the program has gone on:

```text
$ l fills.q -e 1
...
l>).dbg.break`at`if!(`cost;"n<60")
1
l>).dbg.continue[]
...
l>).dbg.status[]
e     | 1i
depth | 1
frame | 0
reason| `break
files | ,`fills.q
bps   | 1
l>).dbg.display "px*n"
1
l>).dbg.save "stop"
`:stop
l>).dbg.delete[::]
l>).dbg.continue[]
...
l>)\
l>count .dbg.open "stop"
3
l>.dbg.locals 0
s    | `B
px   | 20f
n    | 50
gross| ()
l>.dbg.open[::]
l>key .dbg.snap[]
`ver`date`os`exe`bid`w`threads`trace`globals
```

### Does memory grow?

`.dbg.leak[f;n]` runs `f[]` n times and compares the memory before and after. It
prints a summary and answers a dictionary. `globalBytes` lists the globals that
grew: that is data of yours, and the cure is in your code. `unreachedBytes` is
memory that nothing in L can reach any more. If it grows with n, a library that
L loaded doesn't give its memory back:

```q
/ leak.q: which global grows
seen:()                                                                         / every answer is kept here
note:{[] seen,:sum til 10;}                                                     / the fault: nothing leaves the list
note[]                                                                          / once before, so that the start doesn't count
r:.dbg.leak[note;50];                                                           / 50 more calls
show r`globalBytes                                                              / the global and its bytes
show r`unreachedBytes                                                           / 0: nothing is lost
exit 0                                                                          / the end
```

```text
$ l leak.q
leak: 50 runs, 0 B unreached
   globals: seen +400 B
...
seen| 400
0
```

### Note an error and go on

`.Q.trp` needs no debugger. It suits a program that should note where it failed
and go on:

```q
/ trap.q: note where it failed, and go on
f:{[x] x+`a}                                                                    / always an error
note:{[e;calls]                                                                 / the error and the calls
  -1 "failed: ",e;                                                              / one line for the error
  -1 .Q.sbt calls;                                                              / one for each call
  0N}                                                                           / the result instead
show .Q.trp[f;1;note]                                                           / 0N
exit 0                                                                          / the end
```

```text
$ l trap.q
failed: type
#0  f  trap.q:2:8  f:{[x] x+`a}
#1  script  trap.q:7:1  show .Q.trp[f;1;note]

0N
```

## Known limits

- A line of the script itself, outside a function, can't have a breakpoint: it
  stays hollow. Put `.dbg.wait[]` before it and step.
- A last line that is only a name, such as `y}`, can't have one either. Take the
  line before.
- While the program waits for input or a timer, Pause stops the next statement
  that it runs.
- `log` takes no condition.
- Under Variables you can change whole locals only. For a global or a part of a
  value use the Debug Console: ``fee[`A]:2f``.
- "Add to Watch" and "Copy as Expression" are missing under Variables. Type the
  name into Watch.
- In a stop that was saved, `.dbg.stack[]` shows the beginning of a function's text
  instead of its name, and `.dbg.eval` doesn't see its variables.
- The header of a table under Variables describes its columns: type `99h`, and
  the number of columns.
- Inside a trap such as `@[f;x;handler]`, `\` runs the handler with the text
  `abort`, and the program goes on.

## When something is wrong

| What you see | Cause and cure |
| --- | --- |
| `127.0.0.1:4711` as an error, and L ends | The port is taken, often by an L that still waits. Stop it, or give another port to `-e` and to `launch.json` |
| The error is printed, and nothing stops | Without `-e 1` or an editor L doesn't stop at errors. Start it with one of them |
| The program is through before you attach | Put `.dbg.wait[];` where it should wait |
| `Connection refused` | No L listens there. Compare the port with the one that L printed |
| `busy` | Another debugger is attached. Disconnect it |
| A breakpoint stays hollow | The code isn't loaded, or the editor's file has another path than L's. See also the [limits](#known-limits) |
| `(n is a variable here; ...)` | Type the whole word, `next` |

## Test this page

`test.py` runs every transcript above and asks L over the port what an editor
asks. With `nvim` on the PATH and nvim-dap's folder in `NVIM_DAP` it tries the
Neovim configuration too:

```sh
python3 dbg/test.py                                                             # L names another program than l
```

VS Code itself isn't part of this test: its requests are, but not its buttons,
menus and keys.
