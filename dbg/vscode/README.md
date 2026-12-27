# L in VS Code

Set breakpoints in a `.q` file, step through it, read and change its local
variables, and stop where an error is raised. The debugger is a part of L. This
extension connects VS Code to the port that L opens for it. It also shows errors
and texts while you write q.

**[Watch the film](https://github.com/l-labs/l-sdk/blob/main/dbg/vscode/film.mp4)**:
four minutes, with subtitles and no sound. It finds a fault in a report, step by
step, and shows the help while you write.

**[Walk through a session](https://github.com/l-labs/l-sdk/blob/main/dbg/vscode/WALKTHROUGH.md)**:
ten minutes, with an example that has a fault in it. The
[debugger's guide](https://github.com/l-labs/l-sdk/blob/main/dbg/README.md) has every
kind of breakpoint, every command and the known limits.

## Contents

- [Install](#install)
- [Help while you write](#help-while-you-write)
- [Connect](#connect)
- [What you can do](#what-you-can-do)
- [Another machine](#another-machine)
- [Python and L together](#python-and-l-together)
- [When something is wrong](#when-something-is-wrong)

## Install

Take `l-debug-*.vsix` from the [release](https://github.com/l-labs/l-sdk/releases)
of your L:

```sh
code --install-extension l-debug-*.vsix                                         # Then reload the window
```

Without a release file, copy this folder to `~/.vscode/extensions/l-debug` (on
Windows `%USERPROFILE%\.vscode\extensions\l-debug`), put `lsp.q` and `names.txt`
of [`dbg/lsp`](https://github.com/l-labs/l-sdk/blob/main/dbg/lsp/README.md) into the
copy, and restart VS Code. There is nothing to build.

`code: command not found`: in VS Code, run "Shell Command: Install 'code' command
in PATH" from the command palette, or choose "Install from VSIX" in the menu of
the Extensions view.

## Help while you write

Open a `.q` file. Errors get a red line as you type and warnings a yellow one, a
name shows its text under the mouse, and names are completed. F12 goes to a
definition. The extension starts the L of your machine for this, which reads the
file but never runs it.

| Setting | Default | Meaning |
| --- | --- | --- |
| `l.path` | `l` | The L that helps: a name on the PATH, or a full path. Empty: no help, only the debugger |

If that L isn't there or is too old, one message says so, and the debugger works
as before.

## Connect

1. Put this in `.vscode/launch.json` of the folder with your `.q` files:

   ```json
   {
     "version": "0.2.0",
     "configurations": [
       { "type": "l", "request": "attach", "name": "Attach to L", "port": 4711, "stopOnEntry": false }
     ]
   }
   ```

2. Write `.dbg.wait[];` into the program, at the place where it should wait for
   you. A program that runs on its own, such as a server, doesn't need it.
3. Start the program with a debug port:

   ```sh
   l app.q -e 127.0.0.1:4711                                                    # Only this machine can connect
   ```

4. Choose "Attach to L" in the Run and Debug view and press F5.

| Setting | Default | Meaning |
| --- | --- | --- |
| `port` | 4711 | The port after `-e`. With `-e 127.0.0.1:0` L takes a free one and prints it |
| `host` | `127.0.0.1` | The machine that runs L |
| `stopOnEntry` | `true` | Stop at the first `.dbg.wait[]`. `false` runs on to your first breakpoint; later waits always stop |

## What you can do

| In VS Code | In L |
| --- | --- |
| Breakpoint | Stops before the statement of that line runs |
| Edit Breakpoint, Expression | Stops only if it is true, as `n<60` |
| Add Logpoint | Prints without a stop, as `gross is {gross}` |
| Step Over, Into, Out | One statement, into the function that it calls, or back to the caller |
| Variables | Locals and globals. Double-click a local to change it |
| Debug Console | Runs any L in the function that is stopped, also a column of a table or a query |
| Breakpoints, Uncaught errors | Stops where an error is raised that nobody catches. On by default |
| Breakpoints, All errors | Also those that the program catches |

## Another machine

The port has no password, and whoever reaches it can run code. Keep it on
`127.0.0.1` and make a tunnel:

```sh
ssh -N -L 4711:127.0.0.1:4711 user@host                                         # Port 4711 here is now that of the host
```

Attach as before. VS Code opens files by the path that L gives, so the sources
have to lie under the same path on both machines.

## Python and L together

A breakpoint in a `.q` file also stops when Python made the call, and in L that
runs Python: see [Debugging](https://github.com/l-labs/l-sdk/blob/main/ffi/python/lpy/README.md#debugging)
in the lPy guide.

## When something is wrong

| What you see | Cause and cure |
| --- | --- |
| `connect ECONNREFUSED 127.0.0.1:4711` | No L listens there. Start it with `-e 127.0.0.1:4711`, and compare the port in `launch.json` |
| The program is through before you attach | Put `.dbg.wait[];` where it should wait |
| No breakpoint can be set in the margin | The file isn't open as language `q`. Its name must end in `.q` |
| `No help for q files: "l" isn't there or is too old` | Set `l.path` to the full path of your L, and reload the window |
| A second editor can't attach | One at a time: disconnect the first |
