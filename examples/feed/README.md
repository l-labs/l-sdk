# Feedhandlers from end to end

A feedhandler reads market data from its source and gives it to a
tickerplant, the process that logs every row and passes it on. This folder has
one in C, Rust, Python and L with lPy, and all that you need to try them on one
machine. Kill any of the programs while rows flow: no row is lost and none
comes twice. [What is promised](#what-is-promised) says under which conditions.

```text
source.py ──TCP, 48 bytes a row──> feedhandler ──.u.upd, batches──> tick.q ──> subscribers
          <──first row wanted─────             ──.u.ack, 4 a second─>   └──> tick.log
```

## Contents

- [In this folder](#in-this-folder)
- [Start it](#start-it)
  - [C](#c)
  - [Rust](#rust)
  - [Python](#python)
  - [L with lPy](#l-with-lpy)
- [What a handler prints](#what-a-handler-prints)
- [The source's format](#the-sources-format)
- [The tickerplant](#the-tickerplant)
- [What is promised](#what-is-promised)
  - [When a side is slow](#when-a-side-is-slow)
  - [Exit status](#exit-status)
- [Speed](#speed)
- [Test](#test)
- [Use it for your own source](#use-it-for-your-own-source)

## In this folder

| File | What it is |
| --- | --- |
| [`source.py`](source.py) | The source: numbered trades and quotes over TCP. Needs only Python |
| [`tick.q`](tick.q) | A small tickerplant with a log |
| [`check.q`](check.q) | A subscriber that compares every row with what the source sent |
| [`c/feed.c`](c/feed.c) | The feedhandler in C, on `libl` |
| [`rust/`](rust/src/main.rs) | The same in Rust, a crate that needs only `l-native` |
| [`python/feed.py`](python/feed.py) | The same in Python, with the `l_client` wheel and NumPy |
| [`lpy/feed.q`](lpy/feed.q) | The same in L, where [Python inside L](lpy/bridge.py) reads the source |
| [`python/source_reader.py`](python/source_reader.py) | Reads the format into NumPy arrays, for both Python handlers |
| [`test.py`](test.py) | Runs one of them, kills every program once and compares all rows |

The smaller examples [`06_feed.c`](https://github.com/l-labs/l-sdk/blob/main/ffi/c/examples/06_feed.c),
[`feed.rs`](https://github.com/l-labs/l-sdk/blob/main/ffi/rust/examples/feed.rs) and
[`feed.py`](https://github.com/l-labs/l-sdk/blob/main/ffi/python/examples/feed.py) show another thing: how L's own
event loop watches a socket inside your process.

## Start it

Do [Set up](https://github.com/l-labs/l-sdk/blob/main/README.md#set-up) first, and stay in its shell: `$assets` is
the folder of the downloads, with the L executable as `l`, and `$L_LIB_DIR`
holds `libl`. Then start the tickerplant and the source, each in a terminal of
its own, in this folder.
A new terminal doesn't have the two names: set them there too.
[`install.sh`](https://github.com/l-labs/l-sdk/blob/main/README.md#install-everything)
puts a copy of it into `~/l`. If you used that, no set-up is needed: begin in each
terminal with these lines, and L is in `$assets` and `libl` in `$L_LIB_DIR` too.

```sh
export assets=~/l/bin L_LIB_DIR=~/l/lib                                         # The installed L, and its libraries
cd ~/l/examples/feed                                                            # The installed copy of this folder
```

The tickerplant:

```sh
"$assets/l" tick.q -q -p 127.0.0.1:5010                                         # Writes tick.log here; go on with it by the same command
```

The source:

```sh
python3 source.py --port 6000 --rate 100000                                     # 100000 rows a second; --help shows the options
```

Each handler takes the source, the tickerplant and the number of rows in a
batch: `[HOST:PORT [HOST:PORT [BATCH]]]`. Without them it takes
`127.0.0.1:6000 127.0.0.1:5010 10000`. An IPv6 address goes without brackets:
`::1:6000`. End it with Ctrl-C.

Now stop the tickerplant or the source, wait and start it again: the handler
goes on. To begin anew, stop all of them and delete `tick.log`.

### C

```sh
cd c                                                                            # The program is one file
cc -O3 -std=c99 -I ../../../ffi/c -I ../../../include feed.c \
  -L"$L_LIB_DIR" -ll -pthread \
  -Wl,-rpath,"$L_LIB_DIR" -o feed                                               # Link libl and record where it is
./feed 127.0.0.1:6000 127.0.0.1:5010                                            # Until Ctrl-C
```

### Rust

```sh
cd rust                                                                         # A crate of its own
cargo run --release -- 127.0.0.1:6000 127.0.0.1:5010                            # Builds with L_LIB_DIR, then runs until Ctrl-C
```

### Python

It needs NumPy and [the wheel `l_client`](https://github.com/l-labs/l-sdk/blob/main/ffi/python/SETUP.md) in one
environment. The Python of an installed L, `~/l/python/bin/python`, has what is
needed if NumPy was added to it.

```sh
python python/feed.py 127.0.0.1:6000 127.0.0.1:5010                             # The environment's Python; L_LIB_DIR names libl
```

### L with lPy

It needs NumPy and [the lPy wheel](https://github.com/l-labs/l-sdk/blob/main/ffi/python/lpy/SETUP.md) of the same
release as the L executable. It loads `p.q` from this repository, or that of the
installed L, which knows its Python without the first line.

```sh
export L_PYTHON=/path/to/lpy-env/bin/python                                     # The Python that L opens
"$assets/l" lpy/feed.q -q 127.0.0.1:6000 127.0.0.1:5010                         # Until Ctrl-C
```

## What a handler prints

This one lost its tickerplant for about a second:

```text
feed: the tickerplant has rows up to 0
feed: 76537 rows, 75912 rows/s, last acknowledged 76537
feed: 179184 rows, 102018 rows/s, last acknowledged 179184
feed: tickerplant: L_CLOSED: IPC connection closed; again in 0.1 s
feed: tickerplant: L_IO: IPC socket or framing failure; again in 0.2 s
feed: tickerplant: L_IO: IPC socket or framing failure; again in 0.4 s
feed: tickerplant: L_IO: IPC socket or framing failure; again in 0.8 s
feed: the tickerplant has rows up to 179184
```

Only acknowledged rows are counted, those that stand in the tickerplant's log.

## The source's format

After it has connected, a client sends 8 bytes: the number of the first row it
wants. It then gets that row and all after it, in order and without a gap, as
records of 48 bytes. All numbers are little-endian. Row numbers start at 1 and
count trades and quotes together.

| Offset | Bytes | Type | Trade | Quote |
| ---: | ---: | --- | --- | --- |
| 0 | 1 | character | `T` | `Q` |
| 1 | 7 | text, filled up with zero bytes | symbol | symbol |
| 8 | 8 | signed integer | row number | row number |
| 16 | 8 | signed integer | time, nanoseconds since 2000-01-01 | the same |
| 24 | 8 | double | price | bid |
| 32 | 8 | double | 0 | ask |
| 40 | 4 | signed integer | size | size at the bid |
| 44 | 4 | signed integer | 0 | size at the ask |

After a second without a row comes a heartbeat: kind `H`, the number of the row
before it on this connection, and zeros. A handler that hears nothing for five
seconds connects again. It also does so if the numbers don't fit, or if a record
is of a kind other than `T`, `Q` and `H`: it names the row and the kind, sends the
good rows before it and asks for that row again.

| Option | Default | Meaning |
| --- | ---: | --- |
| `--port` | 6000 | The port on 127.0.0.1; 0 takes a free one and prints it |
| `--rate` | 100000 | Rows a second for each client; 0: as fast as it reads |
| `--count` | 0 | The last row; 0: no end |
| `--first` | 1 | The oldest row that it still has |

Row N is the same whenever and however often you ask for it. So the source
needs no memory, and `check.q` knows what must arrive.

## The tickerplant

| Call | From | What it does |
| --- | --- | --- |
| `.u.upd[table;columns]` | A handler, asynchronous | Logs the batch and sends it to the subscribers. Rows whose number the table already has are left out |
| `.u.ack[n]` | A handler, synchronous | "I have sent all rows up to `n`." Answers with the last number up to which every row is logged. 0 only asks |
| `.u.sub[table]` | A subscriber, synchronous | Answers with the empty tables, the number of messages in the log and its name. From then on the subscriber gets `upd[table;columns]`. The name `` ` `` stands for both tables |

The tables are `trade`, with `seq time sym price size`, and `quote`, with
`seq time sym bid ask bsize asize`. The tickerplant keeps no rows in memory:
they are in the log. A subscriber reads the log up to the number it got and
then the live rows, as `check.q` does. For that it must run on the same machine
or see the same file.

A batch with wrong types, columns of different lengths or numbers that don't
rise is refused, and so is all that follows on that connection. The next
`.u.ack` says why: an asynchronous call can't. If the log can't be written,
because the disk is full for example, the tickerplant ends with status 1. If it
was killed in the middle of a write, it cuts the unfinished message off when it
starts again.

It is small on purpose. It has no end of day: stop it and start it with
another log, such as `tick.q -q -p 127.0.0.1:5010 2026.01.02.log`, and with
a source that counts from 1 again. It serves one source, as there is one count
of numbers. What a slow subscriber hasn't read yet waits in the tickerplant's
memory without a limit.

## What is promised

**Every row of the source is logged once, and in order within its table**, also
if the tickerplant, the source or the handler ends at any moment, in any way,
and is started again. Three rules make this true:

1. The handler keeps no state on disk. When it connects, it asks the
   tickerplant which row it has, and asks the source for the next one.
2. The tickerplant logs a batch before anyone sees it, and leaves out the rows
   that it has.
3. An asynchronous call has no answer, so rows under way when the tickerplant
   ends may be lost. The handler counts them as sent, not as arrived. Four
   times a second it asks with `.u.ack`, which comes after every batch before
   it. Rows without this answer are asked for again.

The conditions:

- **The source must still have the rows.** After a failure a handler goes back
  by a quarter of a second of rows, or by as long as it was away. If the source
  begins later than asked, the handler says which row is missing and exits
  with status 1: it doesn't go on over a gap.
- **The log must survive.** It is written to the operating system, not forced to
  the disk. The end of a process does no harm. After a power failure the end of
  the log can be missing. A handler then sends those rows again, but a
  subscriber may have seen them already.
- **The last rows before the source goes away** are in the log at once. The
  handlers in Python and lPy ask for their acknowledgement only when the source
  is back, so until then their last line of output can be behind the log.
- **Order holds within a table**, not between trades and quotes: a batch goes as
  one message for each. `seq` gives the common order.
- **A subscriber looks after itself.** After a restart of the tickerplant it has
  to subscribe again and read the log, as `check.q` does.

Two handlers for one source may run at the same time, also in two languages.
The tickerplant takes each row from the one that brings it first, so one can
stand by for the other.

### When a side is slow

A handler holds one batch and a small read buffer, and nothing else. If the
tickerplant doesn't read, `.u.upd` waits in the send, and the handler stops
reading the source. The source then waits too, or a real one sees that its
client is slow. Memory doesn't grow. In C, Rust and Python a tickerplant that
takes or answers nothing for five seconds counts as lost, and the handler
connects again. L's own connections have no such limit, so `feed.q` waits until
the tickerplant goes on, and notices a signal only then.

A row waits about 10 ms at most for its batch to fill. A pause between two
attempts to connect is 0.1 s at first and doubles up to 5 s. It is short again
once the tickerplant has acknowledged something.

### Exit status

SIGINT and SIGTERM end a handler cleanly: it stops reading, sends what it has
and waits for the tickerplant's answer.

| Status | Meaning |
| ---: | --- |
| 0 | All rows that were sent have arrived |
| 1 | The tickerplant was away at the end, and rows that were sent may not have arrived: the next start asks for them again. Or the source no longer has a row, or a batch was refused: the last line says so |
| 2 | Wrong arguments (C and Rust) |

## Speed

Rows a second from the source into the log, trades and quotes together, with
batches of 10000 rows. The machine is a Zen 5 server, 192 threads, which was
busy with other work. Each figure is the median of five runs: the handler's own
line after about two seconds.

| Handler | Rows a second | Its processor time for a million rows |
| --- | ---: | ---: |
| C | 12.7 million | 0.03 s |
| Rust | 11.9 million | 0.03 s |
| Python | 12.2 million | 0.07 s |
| L with lPy | 8.8 million | 0.31 s |

`source.py` makes no more than about 12 million rows a second, so C, Rust and
Python wait for it. The last column tells them apart: the median of three runs
of 20 million rows, with `OPENBLAS_NUM_THREADS=1` in the environment so that
the start of NumPy's threads isn't counted. To measure yourself, with a new log:

```sh
python3 source.py --port 6000 --rate 0                                          # As fast as the handler reads; the log grows by 0.6 GB a second
```

and start a handler as [above](#start-it). On Linux the
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md) shows where the time goes: the
handlers in C, Rust and Python are clients, and the tickerplant is a server.

## Test

```sh
# L_BIN names the L executable; the other settings are as above
L_BIN="$assets/l" python3 test.py python                                        # Or c, rust, lpy; takes about 30 seconds
```

It feeds a million rows through the handler. On the way it kills the
tickerplant, the source and the handler with SIGKILL and starts each again,
and ends the handler with SIGTERM once and with SIGINT at last. `check.q`
compares every value of every row, as they came and again from the log. Three
short runs follow: with a source that breaks off in every batch, with one that
answers only at the last address of `localhost`, and with one that sends a record
of an unknown kind. Eight more have a source that begins or goes on with a wrong
number.

The last line is `test python: PASS`, and the exit status 0. For `python` run it
with the Python of the environment. It uses free ports and a temporary folder,
and ends after a minute in any case.

## Use it for your own source

Two places know the format: the function that connects and asks for a row
(`dial` in C, the start of `pump` in Rust, `Source.__init__` in Python), and
the one that cuts the bytes into columns (`frame` in C and Rust, `Source.cut` in
Python). The columns must match the tickerplant's tables.

The promise needs numbers that rise without a gap, and a source that can send
old rows again. If yours has no way to ask for old rows, a failure leaves a
gap. Take the numbers from the source, not from a counter of your own: only
then can you see it.
