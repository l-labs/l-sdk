# LSDk changelog

## Unreleased

- The items of a general list, such as a column of strings, can be read without a
  handle for each: [`l_read`](docs/SDK.md#l_read) with `L_ANY` fills one `l_elem` for
  each item, with an atom's value or a pointer into the list. Rust has `Val::items`,
  and Python's `l.to_py` and `query` convert strings, symbols and numbers in lists
  this way. [`08_items.c`](ffi/c/examples/08_items.c) shows it. ABI 5 stays, and no
  call is new. This needs the L library of this release: an older one gives `L_TYPE`
  for a list, as before.
- One line [installs everything](README.md#quick-start) in one folder, `~/l`, and one
  [only L and Python](ffi/python/lpy/SETUP.md): `install.sh --yes`, also `--lpy`. If
  no Python there will do, a fixed version of uv brings one. `install.sh` also
  updates it, tests it and removes it. `--check` also runs the
  feedhandlers, the debugger's sessions, the language servers that are here and
  each way to start lPy. If the Python that it chose can't run in L,
  `install.sh` shows L's message, which names the missing library. It puts the
  release's `kdbcapi.so`, through which L loads plugins written for `k.h`, beside L
  and renews it at each update. One that you had copied there is kept as
  `kdbcapi.so.yours`.
- [`examples/feed`](examples/feed/README.md) has a complete feedhandler in C, Rust,
  Python and L with lPy, a source and a small tickerplant to run them against, and
  a test that kills each of these programs and compares every row. `install.sh`
  copies them to `~/l/examples/feed`.
- A [film of four minutes](dbg/vscode/film.mp4) shows the debugger in VS Code.
- A signal ends [`l_recv`](docs/SDK.md#l_recv) on a watch with `L_AGAIN`, as it does
  on a connection. This needs the L library of this release.
  Python's `recv` runs its handler and Rust's `Watch::recv` goes on by itself; both
  return when `ms` is over, however often signals come.
- The SDK guide has a chapter on [fork](docs/SDK.md#fork): what becomes of
  contexts, connections and values in the child. With Python's
  `multiprocessing`, use `spawn`.
- The SDK guide says what L does with signals, timers, threads, locales and
  floating-point modes, and when a start can be tried again. `l.h` says the same
  in short. Both were wrong on three points: a start that failed can be tried
  again, `l_stop` is `L_BUSY` during any running call of its context, and a
  callback of `l_pfor` may call `l_pfor` with the same context.
- The SDK guide lists [every USDT probe](docs/SDK.md#usdt-probes) with its
  arguments and has five recipes for a tracer.
- The SDK guide and `l.h` say how to save an `l_enums` column: its file holds the
  codes alone, not the names.
- The Linux libraries need `/proc` and executable memory files. The
  [SDK guide](docs/SDK.md#1-check-the-requirements) says what happens without them.
- Two more C examples: [`05_build.c`](ffi/c/examples/05_build.c) makes vectors in
  parts and an enum column, and [`07_local.c`](ffi/c/examples/07_local.c) reaches a
  server on the same machine over a Unix socket and shared memory.
- The [set-up page for C](ffi/c/SETUP.md) has a part "When something is wrong".
- A plugin made for an earlier ABI is refused with `'ffi:abi-version`, one made
  for a later ABI with `'upgrade`. The pages named only the first.
- Without `LHOME` and `HOME`, L's home folder is the working folder. The pages
  named `/tmp/l/`.
- The Rust crate finds the libraries in a folder `lib` beside it, as in the SDK
  archive. `L_LIB_DIR` still goes first.
- Cargo links a Rust program again after a newer library was put in the same
  folder.
- The Rust crate has a test of what a client relies on,
  [`ffi/rust/tests/client.rs`](ffi/rust/tests/client.rs): every type and its null, time
  limits, and a new connection after a lost one.
  [`ffi/rust/tests/watch.rs`](ffi/rust/tests/watch.rs) also checks that a wait lasts as
  long as it was asked to while signals come.
- The Rust README says [what L's null is in each type](ffi/rust/README.md#nulls)
  and [how to trace a program](ffi/rust/README.md#trace-a-program).
- q and each language, format and plugin has a skill for coding assistants, a
  `SKILL.md` beside its README: see
  [Help for editors and assistants](README.md#help-for-editors-and-assistants).
- Editors and agents get help with q from L itself: errors while you type, the
  text of each name, completion, parameters and definitions. Three warnings show
  lines that L accepts and that go wrong when they run. See
  [`dbg/lsp`](dbg/lsp/README.md) for VS Code, Neovim and others.
  `l.h` has a line above each function that clangd shows, and
  `ffi/c/compile_flags.txt` lets it find the header.
- The [L language reference](docs/LREF.md) is here: every keyword, operator,
  namespace, variable, flag and system command.
- The [debugger's guide](dbg/README.md) has every command, breakpoint and limit,
  for the terminal, VS Code and Neovim. It also shows
  [how a program looks at itself](dbg/README.md#the-same-from-l): `.dbg.status`,
  `.dbg.snap`, `.dbg.core`, a stop that is saved and opened later, and
  [`.dbg.leak`](dbg/README.md#does-memory-grow), which tells whether memory grows
  and where. The guide needs the L of this release.
- The skill for q shows how to print values from a running function with
  `.dbg.log`, without a terminal, and leads to the debugger and to L's probes.
- The VS Code extension is in [`dbg/vscode`](dbg/vscode/README.md). It was in
  `ffi/`, which holds the languages. It carries its licence, and the links in
  its pages work after it is installed.
- A plugin's function that writes files is bound with the word `writes`,
  [`` 2:(`NAME;n;`writes) ``](docs/SDK.md#l_abi-and-l_plugin_name), as `pq.q` and
  `ch.q` do. These two need the L of this release; an older one that loads them
  but doesn't know the word refuses to write.
- The Parquet and the ClickHouse plugin have a probe for tracers on Linux,
  `lfdi:decode__done`: codec, time, rows, bytes in the file and column of each
  task of a read. See [Parquet](fdi/parquet/README.md#probe-for-a-tracer) and
  [ClickHouse](fdi/clickhouse/README.md#probe-for-a-tracer).
- Every README, set-up page and longer guide begins with a list of its contents.
- Every folder of a language or format has the same parts: the library file at
  the top, `README.md`, `SETUP.md` and `examples/`. All but C have `tests/`; for C
  [`run_all.sh`](ffi/c/examples/run_all.sh) runs the examples. The set-up of
  [lPy](ffi/python/lpy/SETUP.md), [Python](ffi/python/SETUP.md),
  [C](ffi/c/SETUP.md), [Rust](ffi/rust/SETUP.md), [SQL](ffi/sql/SETUP.md),
  [Parquet](fdi/parquet/SETUP.md) and [ClickHouse](fdi/clickhouse/SETUP.md) has
  a page of its own, most with the usual errors and their cure. The programs that
  time lPy are in [`ffi/python/bench/lpy`](ffi/python/bench/lpy/README.md).
  Parquet has tests of its own, with files that other programs wrote and with
  damaged ones.
- Every public name of C, Rust, Python, lPy and the plugins has a reference
  entry and an example: C in the [SDK guide](docs/SDK.md#api-every-call-and-every-name),
  [Rust](ffi/rust/README.md#reference), [Python](ffi/python/README.md#reference),
  [lPy](ffi/python/lpy/README.md#reference), and the plugins in their guides. Every example is run before a release.
- Each plugin is an archive with its library, its q file and examples. The
  functions `.pq` ship in the
  [Parquet archive](docs/guides/Parquet.md#install-the-plugin), as
  [`pq.q`](fdi/parquet/pq.q) and [`plan.q`](fdi/shared/plan.q), and are no
  longer part of L. L loads them on first use when they lie beside the
  library that `L_PQ_LIB` names, or in `$LHOME/l64`. When the
  library is missing, the error starts with `'pq-lib` as before and now names
  the folders that were tried. The single file `libl_parquet-*.so` is gone from
  the release.
- The [ClickHouse plugin](docs/guides/ClickHouse.md) reads ClickHouse's Native
  files and MergeTree tables as L tables, and writes Native files.
- The [SQL plugin](docs/guides/SQL.md) queries L tables in PostgreSQL's or
  ClickHouse's SQL and writes to them.
- Example scripts for the [SQL](ffi/sql/examples) and the
  [Parquet](fdi/parquet/examples) plugin, each with the output it prints,
  and a [Rust plugin](ffi/rust/README.md#write-a-plugin).
- The [Parquet examples](fdi/parquet/examples) load `pq.q` from the folder above
  them and run from any folder.
- The [Parquet guide](docs/guides/Parquet.md#the-librarys-own-functions) lists the
  options of the library's functions and what each key of `.pq.meta` holds.
- The [README](README.md#choose-your-setup) leads from what you want to do
  to the files it needs and the steps.
- A [tracing guide](docs/guides/Tracing.md) shows what ltrace 0.4.1 or newer
  tells about each interface, and [`calls.bt`](ffi/c/examples/calls.bt) counts
  and times a program's SDK calls.
- VS Code debugs L [together with Python](ffi/python/lpy/README.md#debugging),
  whichever of the two started the other.
- [`run_all.sh`](ffi/c/examples/run_all.sh) builds and runs every C
  example. It takes the L executable in `L_BIN`.
- The client examples connect to port 5010 when none is given, as the README
  starts the server. It was 5000.
- Building the SQL plugin needs clang, and says so when it is missing.
- The crate's own examples and tests need no `RUSTFLAGS`, and an error that
  `main` returns prints its text. `Ctx::array_pod_from_bytes`, which was not
  documented, is gone.
- Ctrl-C ends every wait in Python's `recv` within a second.
- The type stub of the Python package says what signals do in `recv` and `pump`,
  that `send` returns once the message is written and not when it is read, that a
  watch function which returns `True` ends its watch, and what `SIGNALS` changes
  for Ctrl-C and `\T`.
- The stub also says that `neg[h]` in an embedded L doesn't make a call wait, and
  how to be sure before `stop` that all is sent. This needs the L library of
  this release.
- The Python tests skip what needs NumPy, pandas, Polars or pyarrow where that
  isn't installed, and say so. They ended with an error. A new test checks what a
  signal does to `recv` and to a wait for a reply.
- The Python README and set-up page and the Python guide lead to the tracing
  guide.
- The [IPC benchmark](ffi/python/bench/ipc/README.md) runs again, also with
  `--require-mapped`. The arms for the old client and for ctypes are gone.
- `.p.kw` is gone from lPy: use `.p.pykw`.
- The lPy pages name the error of a Python function under `peach`, `noupdate`,
  and a test checks it.
- [`two_way.py`](ffi/python/lpy/tests/two_way.py) of lPy, called without a folder,
  tests the installed wheel with all three ways to start. `--wheel` without a
  folder tested one of them and reported success. An unknown word is now an
  error.
- `lpy.start` raises `Error` of the package `l` if L can't start, and can be
  called again. The pages didn't say so.
- lPy's README and set-up page name the probes, the browser's download mark on
  macOS and the entitlement of signed apps.
- The page on [lPy's timings](ffi/python/bench/lpy/README.md) says how to run one,
  what the lines mean, and which packages and settings each program needs.
- [`06_feed.c`](ffi/c/examples/06_feed.c) ends with `L_LIMIT` at a line
  longer than its buffer; it stopped as if the sender had finished.
- `import l` from the folder `ffi/python` raises ImportError and says why.
- `.pq.write` takes `` `uint `` as its only option. It raised an error.
- [`fdi/parquet/NOTICE`](fdi/parquet/NOTICE) lists the third-party crates in
  the Parquet plugin with their licences.
- `l.h` and the [SDK guide](docs/SDK.md) say that a repeated column name
  becomes `a1`, `a2`.
- `.pq.stream` replaces a splayed table and nothing else. Before, it
  deleted whatever directory it was given, with everything in it. A target
  that holds any other file, a subdirectory or no `.d`, or that is a link,
  is now refused and left as it was.
- `.pq.stream` refuses a column whose name is not a plain file name, such
  as `../x`, which it used to write outside the table.
- If the last step of `.pq.stream` or `.pq.write` fails, the old table or
  file is put back.
- `.pq` remembers the footers of all files of a large table, within a limit on
  memory. It kept 32, so a table of more files read every footer again on
  each call.
- `.pq.write` refuses a symbol that is not UTF-8 and names its column.
  Parquet text cannot hold it; it was written as a null.
- `.pq.write` stores a datetime as the timestamp that L's own cast gives. It
  was up to 64 ns away.
- `.pq.stream` refuses a text with a zero byte. It was written as two
  symbols, so every later row of the column was off by one.
- `.pq.stream` reads one version of its source. A file replaced while it
  ran could give a table with rows of both.
- `.pq.write` and `.pq.stream` keep the permissions of the file or table that
  they replace, and write through a symbolic link instead of replacing it.
- A path with a star, such as `` `$":st*r.parquet" ``, names the file of exactly
  that name if there is one. `.pq` read every file that fits.
- An error that the system reports only when a file is closed, such as a full
  network disk, ends `.pq.write` and `.pq.stream`. It was not looked at.
- `.pq` reads 256-bit decimals and decimals with more than 22 places as
  floats. They gave other numbers, or ended the call.
- `.pq` reads INT96 dates outside L's range as null. `9999-12-31` came back
  as a day in 1816. Timestamps from 2262 to 2292 are read; they were null.
- `.pq` reads text columns that another writer stored with 8-bit or 16-bit
  dictionary keys, dictionaries of numbers, and files whose stored Arrow
  schema names decimal32 or decimal64.
- `.pq` refuses a damaged dictionary page. One could end L.
- A quoted letter as a column, as in `select qty,c:"x" from t`, works on a
  lazy table over the budget.
- Queries on `.pq` and `.ch` tables that use `each` with `count`, `first`, `last`,
  `max`, `min` or `sum`, such as `count each url`, run in parts when they are over
  the budget. They raised `'pq-toolarge` or `'ch-toolarge`.
- `select[n;>col]` and `select[n;<col]` on such a table first find the rows by
  that one column, and read the other columns for those rows only.
- A Parquet file with thousands of columns is read much faster.
- `.ch` reads long texts on every thread of L, and groups by a text column
  through the file's own dictionary.
- The ClickHouse plugin's library drops rows that fail a condition before it reads
  their other columns: the option `where` of
  [`ch_read` and `ch_rg`](docs/guides/ClickHouse.md#the-librarys-own-functions).
- The options `sym` (use `codes`) and, for ClickHouse, `str` (use `strings`) of the
  libraries' own functions are gone. They were second names.
- `'pq-nofile` and `'ch-nofile` say which path or pattern was not found.
- Python converts each cell of a list by itself, a text cell to a symbol. A
  null in a list of numbers, a date outside L's range and a unit that doesn't
  divide evenly raise ValueError, and a `date64` with a time of day raises
  ArrowInvalid. `datetime.timedelta` becomes a timespan. A `time` with a part
  of a millisecond raises ValueError, and so does a NumPy duration in minutes,
  seconds or milliseconds that is past 32 bits.
- Tables and dictionaries inside of a list keep the types of their columns
  on the way to Arrow and pandas and back. A time came back as a number.
- A pandas period raises TypeError. It became the number of its months or days.
- A file that is replaced during a query of `.pq` raises `'pq-changed`. A
  query over `.pq.budget` could mix rows of the old and the new file.
  `.pq.raw`, `.pq.stream` and `.ch` refuse such a file too.
- `.pq` and `.ch` open regular files only. A pipe without a writer made L wait
  for ever.
- A write that would pass the process's limit for a file (`ulimit -f`) is an
  error that names the file. It ended L by a signal.
- `.ch.read` leaves out a copy that lies beside a table's parts, and notices a
  part that was put back in place.
- `to_arrow` stores the names of the key columns, not their number.
  `from_arrow` makes a keyed table while those columns are still the first.
  Files with a number still work.
- Python raises `MemoryError` when the system refuses memory to the package
  itself. The process ended.
- A daemon thread inside a call when the program ends, or a destructor that
  stops L during a call, no longer crashes the program.
- `Ctx.list` takes any iterable of values.
- When several threads made the first conversions to Arrow at the same moment, a
  time, month, minute, second, datetime, char or guid column could arrive as
  plain numbers. Each thread now waits for the types.
- `import l` raises `ImportError` with the files it tried, also for a library
  that can't be read or is for another machine. That was a bare `OSError`.
- A refused `ctx.open(l.WATCH, ...)` in Python leaves the descriptor open, as in
  C. It was closed, also under another watch that was reading it. A program that
  gave the descriptor away, as with `sock.detach()`, now closes it itself after
  an error.
- `l.Closed` and `l.Again`, raised inside a watch's function, end the watch and
  L prints their text, as with any exception. The first ended it in silence, the
  second was ignored.
- An array that a worker thread returned after its context had ended is freed at
  that thread's next `l.start` or call of any context. It stayed until the
  process ended.
- A plugin library that L can't use is an error when `pq.q`, `ch.q` or the first
  SQL query binds it, with the file's path and what to do. `pq.q` could load
  and `.pq.has[]` then answer `00000b`.
- Both Python wheels hold the licences, ours and those of the crates inside.
- Build C plugins with `-fvisibility=hidden`, so that a function of your own
  with the name of one of L's stays yours.
- `.z.p` and the other names of `.z` have one value in a query over the
  budget. Every part of the query asked again.
- In the SQL plugin a quoted text ends at its own quote, in both dialects.
  Escapes, dollar quotes and letters in front, such as `N'a'`, follow the
  rule of the dialect, or the statement is an error.
- In the SQL plugin `covar_pop`, `covar_samp` and the `regr_` functions of
  integers are floats, also in arithmetic and casts.
- In the SQL plugin a point in a pattern matches a line break, and a dollar in
  the new text of a replacement is a letter. In ClickHouse's dialect a
  backslash in `LIKE` is a letter unless `%`, `_` or a second one follows.
- ClickHouse's `SETTINGS` that could change an answer are errors in the SQL
  plugin.
- A view that fails in a SQL statement gives its own error.
- In the SQL plugin Ctrl-C, `\T` and `-w` end a sort, also while it merges its
  sorted parts and below a window function.
- In the SQL plugin a sort of a table with symbols, or with lists, structs or
  maps of them, takes the memory of its rows: `ORDER BY`, also with `LIMIT`, a
  window function, and the sort after a join, a `GROUP BY` or a `UNION ALL`.
  `ORDER BY` over a million rows with a million different symbols takes
  0.13 GB. Rows with equal sort keys come in no fixed order; add a column to
  `ORDER BY` if you need one.
- In the SQL plugin `array_agg` of a symbol column shares the symbols of the
  table. With an `ORDER BY` a symbol inside it is slow with many groups.
- In the SQL plugin a table column with more than 2 GB of different symbols is
  an error that says so.
- `.pq.write` refuses more than 32,767 row groups before it writes, and
  `.pq` a file with a column that is an empty group: later columns were read
  as their neighbours.

## Initial release

- [C](docs/guides/C.md), [Rust](docs/guides/Rust.md) and
  [Python](docs/guides/Python.md) share the 32-call L interface (ABI 5).
  Applications can query an L server over IPC or run L in the same process.
- [Tagged releases](https://github.com/l-labs/l-sdk/releases) provide
  packed `libl` and `libembedl` libraries for Linux and macOS. Each release
  names the L engine tag used to build them.
- Python wheels include `l-client` for IPC, `l-native` for embedding and
  the [lPy](ffi/python/lpy/README.md) build of `l-native` for calls in
  both directions between L and Python.
- The [Parquet plugin](docs/guides/Parquet.md) reads metadata, loads
  columns on demand, reads row groups, streams files to splayed L tables
  and writes tables to Parquet.
- Seven [client examples](ffi/README.md#examples) in each language cover
  connections, function calls, table construction, reads, asynchronous
  messages, errors and threads. The [VS Code extension](dbg/vscode/README.md)
  attaches to a running L process for debugging.
