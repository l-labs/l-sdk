# q in your editor and for agents

`lsp.q` is a language server: it tells an editor or an agent what is wrong in
a `.q` file while it is written, what a name means and which parameters a
function takes. L runs it, so its answers are those of the L that you have.
There is nothing else to install.

On this page `/path/to/l-sdk` is your checkout of LSDk or, if you ran its
installer, the folder `agent` in the place where that put L: `~/l/agent`, if you
named no other.

## Contents

- [What you get](#what-you-get)
- [VS Code](#vs-code)
- [Neovim](#neovim)
- [Claude Code](#claude-code)
- [Another editor](#another-editor)
- [Without an editor](#without-an-editor)
- [What it doesn't do](#what-it-doesnt-do)
- [C, Rust and Python](#c-rust-and-python)
- [When something is wrong](#when-something-is-wrong)

## What you get

| In the editor | From L |
| --- | --- |
| Errors as you type | Brackets, strings, numbers and dates, unfinished queries, a `}` in column 1, and what L's parser refuses |
| Warnings | More arguments than a function takes, an inner function that reads a local of the outer one, and a local that is read before it is set. None where the file may set the name in another way: by its symbol, in a string, in a file that it loads |
| Hover | L's own names, the plugins `.pq`, `.ch` and `.sql`, and `.p` of Python in L: the form, what it does, and an example where L's manual has one. For a function of the file: its source |
| Completion | The same names, and those that the file defines |
| Parameters | After `[` and `;`, with the one that is due |
| Go to definition | `NAME:` at the start of a line, in the files that are open |

## VS Code

The [extension for the debugger](https://github.com/l-labs/l-sdk/blob/main/dbg/vscode/README.md)
starts the server when you open a `.q` file. If `l` isn't on the PATH that VS Code sees, set `l.path` in
the settings to its full path.

## Neovim

Version 0.11 or later. In `init.lua`, with your path to LSDk:

```lua
vim.filetype.add({ extension = { q = 'q' } })
vim.lsp.config('l', {
  cmd = { 'l', '/path/to/l-sdk/dbg/lsp/lsp.q', '-q' },
  cmd_env = { QINIT = '/dev/null' },
  filetypes = { 'q' },
})
vim.lsp.enable('l')
```

The servers of the other languages are set up in the same way, if you don't have
them yet:

```lua
vim.lsp.config('clangd', {
  cmd = { 'clangd' },
  cmd_env = { C_INCLUDE_PATH = '/path/to/l-sdk/ffi/c',
              CPLUS_INCLUDE_PATH = '/path/to/l-sdk/ffi/c' },
  filetypes = { 'c', 'cpp' },
})
vim.lsp.config('rust_analyzer', {
  cmd = { 'rust-analyzer' }, filetypes = { 'rust' }, root_markers = { 'Cargo.toml' },
})
vim.lsp.config('pyright', {
  cmd = { 'pyright-langserver', '--stdio' }, filetypes = { 'python' },
})
vim.lsp.enable({ 'clangd', 'rust_analyzer', 'pyright' })
```

`K` shows the text of a name, `Ctrl-X Ctrl-O` completes it, and
`:lua vim.diagnostic.setloclist()` lists the errors.

## Claude Code

LSDk's folder is a plugin with four servers, for q, C and C++, Rust and Python,
and with the skill of each language and format. Claude Code then sees the
errors of a file after each edit, and can ask for texts and definitions. Switch
it on, and off again, in a shell:

```sh
claude plugin marketplace add /path/to/l-sdk                                    # Tells Claude Code where the plugin is; copies nothing
claude plugin enable l@l-labs                                                   # For the sessions that start from now on
claude plugin details l@l-labs                                                  # What is in it, and what it costs in tokens
claude plugin disable l@l-labs                                                  # Off
claude plugin marketplace remove l-labs                                         # And forgotten
```

- The servers are programs of yours, found by name on the PATH: `l`, `clangd`,
  `rust-analyzer` and `pyright-langserver`. When a session starts,
  [servers.sh](servers.sh) looks for them and names the missing ones in one line.
  It says nothing if all are there. rustup's stand-in counts as there:
  `rustup component add rust-analyzer` puts the server behind it.
- clangd finds `l.h` from any project: the plugin sets `C_INCLUDE_PATH` and
  `CPLUS_INCLUDE_PATH` for clangd alone. Your `CPATH` stays in effect; your own
  values of these two don't, inside that clangd.
- pyright knows the package `l` if it is installed in your project's Python.
- Another plugin may bring a server for the same files. Only one serves them:
  `/plugin`, tab Errors, says which one isn't used.
- For one session only: `claude --plugin-dir /path/to/l-sdk`.

## Another editor

Any editor that takes the command of a language server can use it:

```sh
QINIT=/dev/null l /path/to/l-sdk/dbg/lsp/lsp.q -q                               # Talks over standard input and output
```

`QINIT=/dev/null` keeps L from running a file `q.q` that lies in your folder.
`names.txt` has to stay beside `lsp.q`: link the folder, not `lsp.q` alone.

## Without an editor

Give it files, and it prints their faults as `FILE:LINE:COLUMN: text`. The exit
status is 1 if there are any, or if a file can't be opened. Warnings don't
count. That is handy in a script or a commit hook:

```sh
QINIT=/dev/null l dbg/lsp/lsp.q -q app.q lib.q < /dev/null                      # Nothing is printed if all is well
```

## What it doesn't do

- It never runs your code. L's parser reads each statement, and nothing
  evaluates it. So it doesn't find a wrong type.
- It doesn't report an unknown name: another file may define it.
- It opens no port and no other file than those that you give it.
- It checks q. It doesn't look at commands such as `\l`, at lines of Python
  that begin with `p)`, or at `.k` files.
- In a file of 5,000 lines the errors come about a tenth of a second after a
  change, and 0.15 seconds after you open it.

## C, Rust and Python

Their usual servers know the SDK. clangd finds `l.h` through
[compile_flags.txt](https://github.com/l-labs/l-sdk/blob/main/ffi/c/compile_flags.txt),
rust-analyzer the crate as
[SETUP.md](https://github.com/l-labs/l-sdk/blob/main/ffi/rust/SETUP.md#4-set-up-your-editor)
says, and pyright the package `l` where it is installed.

In a checkout of [LSDk](https://github.com/l-labs/l-sdk), `test.py` tries all
four servers and the plugin. The installer leaves it out:

```sh
python3 dbg/lsp/test.py                                                         # A server that isn't installed is skipped
```

## When something is wrong

| What you see | Cause and cure |
| --- | --- |
| No help and no error for a `.q` file | `l` isn't found. Give its full path instead of `l` |
| `names.txt: No such file or directory` | Copy it with `lsp.q` |
| Each line of a file is wrong | It is k. Name it `.k` |
| A name of a newer L has no text | `lsp.q` and `names.txt` belong to one release. Take both from the release of your L |
