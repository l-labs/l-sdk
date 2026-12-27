# See what your program and L do

L and the SDK libraries carry probes: points in their code that a tracer can
watch while they run. Nothing has to be rebuilt or restarted, and a probe that
nobody watches costs next to nothing. [ltrace](https://github.com/l-labs/ltrace)
attaches to them by process id and prints tables.

This guide has one section for each interface. Each gives a program with a
fault or a cost in it, the command that shows it, what the command printed,
and what to do about it. The output is from one run and trimmed: `...` stands
for lines left out, `$work` for that folder, and your numbers will differ.

| You use | Trace this process | Start with |
|---|---|---|
| A server that clients connect to | The server | `conns`, `clients`, `errors` |
| `libl` from C, Rust or Python | Your program | [`calls.bt`](../../ffi/c/examples/calls.bt), `leak` |
| `libembedl` from C, Rust or Python | Your program | `calls.bt`, `calls`, `errors` |
| A C or Rust plugin | The L that loaded it | `calls.bt`, `errors` |
| The Parquet or ClickHouse plugin | The L that loaded it | `calls.bt`, `calls`, then [its own probe](#which-column-costs-the-time) |
| The SQL plugin | The L that loaded it | [`probes.bt`](../../ffi/sql/probes.bt) |
| lPy | The L or Python process | `calls`, then [its own probes](#what-does-a-call-into-python-cost) |

## Contents

- [Prepare](#prepare)
- [A server and its clients](#a-server-and-its-clients)
  - [Who is connected?](#who-is-connected)
  - [Who keeps the server busy?](#who-keeps-the-server-busy)
  - [Which errors does nobody report?](#which-errors-does-nobody-report)
- [A C, Rust or Python client](#a-c-rust-or-python-client)
  - [Where does the time go?](#where-does-the-time-go)
  - [What does the program keep?](#what-does-the-program-keep)
- [L inside your program](#l-inside-your-program)
- [A C or Rust plugin](#a-c-or-rust-plugin)
- [Parquet](#parquet)
  - [Which column costs the time?](#which-column-costs-the-time)
- [ClickHouse](#clickhouse)
- [SQL](#sql)
- [lPy](#lpy)
  - [L calls Python](#l-calls-python)
  - [What does a call into Python cost?](#what-does-a-call-into-python-cost)
  - [Python calls L](#python-calls-l)
- [Write your own](#write-your-own)

## Prepare

You need Linux x86-64, root and ltrace 0.4.1 or newer. 0.4.0 can't find L
inside the packed libraries of a release. ltrace's
[install steps](https://github.com/l-labs/ltrace#install) end with
`sudo ./ltrace setup`, which also installs the tracer that it drives. Save it
as `ltrace` in the `assets/` directory of [Set up](../../README.md#set-up), beside
the L executable `l`.

Do Set up and stay in that shell, at the LSDk root. The
commands below use these names:

| Name | What it is | Needed for |
|---|---|---|
| `$assets` | The folder of the downloads, with `l` and `ltrace` | All sections |
| `$work` | A temporary folder: the scripts and the unpacked SDK | All sections |
| `$L_LIB_DIR` | The SDK's libraries | Clients and embedded L |
| `$work/ipc` | An environment with the client wheel, from the [Python quick start](../../README.md#python) | A server and its clients |
| `$work/emb` | An environment with the embedded wheel, from the [Python guide](Python.md#run-l-in-this-process) | L inside your program |
| `$pyenv` | An environment with lPy, from the [Python guide](Python.md#call-python-from-l-with-lpy) | lPy |

The plugin sections also need the archives `l-parquet-*.tar.gz`,
`l-clickhouse-*.tar.gz` and `l-sql-*.tar.gz` in `assets/`.

```sh
tar -xzf "$assets"/l-parquet-*.tar.gz -C "$assets"                              # Unpack the Parquet plugin; leave out without it
tar -xzf "$assets"/l-clickhouse-*.tar.gz -C "$assets"                           # Unpack the ClickHouse plugin; leave out without it
tar -xzf "$assets"/l-sql-*.tar.gz -C "$assets"                                  # Unpack the SQL plugin; leave out without it
export work                                                                     # The scripts below read it
```

The number after a recipe is how many seconds to trace. It includes the second
or two that attaching takes. Use a process id: the SDK libraries and the L
executable unpack themselves in memory, so their files show no probes.

## A server and its clients

This server has one table. Two threads ask it for data over separate
connections. `report` has room for shared memory, and `audit` has two faults:
it names a column that isn't there, and it keeps every answer.

```sh
cat > "$work/trades.q" <<'Q'                                                    # The server's script
trades:([]sym:2000000?`AAPL`IBM`MSFT;px:2000000?100f;qty:2000000?1000)          / Two million trades
Q
cat > "$work/client.py" <<'PY'                                                  # The client, with the l-client wheel
import sys, threading, time                                                     # Port and seconds come from the command line
import l                                                                        # The IPC package
port, end = int(sys.argv[1]), time.time() + float(sys.argv[2])                  # When to stop
def report():                                                                   # Same machine: L_LOCAL can use shared memory
    with l.start() as ctx, ctx.open(l.LOCAL, port=port) as c:                   # A context belongs to its thread
        while time.time() < end:                                                # Two questions, five times a second
            c.eval("select vol:sum qty,px:avg px by sym from trades")           # Small answer, some work
            c.eval("exec px from trades")                                       # Large answer, no work
            time.sleep(.2)                                                      # Pause
def audit():                                                                    # The same data over TCP
    kept = []                                                                   # The second fault: nothing leaves this list
    with l.start() as ctx, ctx.open(l.TCP, "127.0.0.1", port) as c:             # Its own context and connection
        while time.time() < end:                                                # Twice a second
            kept.append(c.eval("500000#exec px from trades"))                   # Four megabytes each
            try: c.eval("select price from trades")                             # The first fault: the column is px
            except l.RemoteError: pass                                          # Nobody hears of it
            time.sleep(.5)                                                      # Pause
for f in (report, audit): threading.Thread(target=f).start()                    # Run both
PY
"$assets/l" "$work/trades.q" -q -p 127.0.0.1:5010 < /dev/null & server=$!       # Start the server
```

### Who is connected?

`conns` prints a line when a connection opens and when it ends. Start it first,
then the client.

```sh
sudo "$assets/ltrace" $server conns 10 & trace=$!                               # Watch the server for connections
sleep 5                                                                         # Let the tracer attach
"$work/ipc/bin/python" "$work/client.py" 5010 60 & client=$!                    # Run the client for a minute
wait $trace                                                                     # Until the tracer has printed its tables
```

```text
19:19:34  OPEN   127.0.0.1:50794        tcp  in           h6
19:19:34  OPEN   unix:2562117           shm  in           h5
19:19:35  opens 2  closes 0  live 2  churn 0/s

== Links, by peer, transport and side (in accepted, out dialled, ? opened before attach)
  PEER                   TR   SIDE  OPENS CLOSES   OPEN  HCLOSE ONE-SHOT   DIED  SHORTEST US
  127.0.0.1              tcp  in        1      0      1       0        0      0            -
  unix:2562117           shm  in        1      0      1       0        0      0            -
...
```

`TR` is the transport. `report` asked for `L_LOCAL` and got shared memory
(`shm`), `audit` came over TCP. Many short lives from one peer mean that the
client connects for each question: open once and keep the connection. A link
that ends as `died` was closed by the client's side, which is also how a
normal exit looks from here.

### Who keeps the server busy?

```sh
sudo "$assets/ltrace" $server clients 10                                        # Work by connection
```

```text
...
== Session, by source
  SOURCE          PEER                   TR   EVALS  BUSY MS  SHARE   MAX MS  SLOWEST
  sync     h5     ?                                86       99    94%        6  select vol:sum qty,px:avg px by sym from trades
  sync     h6     ?                                36        6     5%        0  500000#exec px from trades
```

`h5` is `report`, as `conns` showed: a link that opened before this run has a
`?` for its peer. It takes 94% of the server's busy time, and `SLOWEST` names
the query. Start with the row that has the largest `BUSY MS`.

### Which errors does nobody report?

```sh
sudo "$assets/ltrace" $server errors 10                                         # Every error, also the ones that are caught
```

```text
19:19:51  ERR  'price  in (top level)  eval: select price from trades
19:19:56  errors 10 (2/s)  latest 'price
...
== Errors, by text and eval
@errors_by_eval[price, select price from trades]: 19
```

The client swallows this one. The server's side shows the text of the error and
the query that raised it. To find the client, match the query with a row of
`clients`.

## A C, Rust or Python client

All three languages call the same `libl`, so one script covers them.
`calls.bt` counts the SDK calls of a process and times them.

### Where does the time go?

```sh
sudo "$assets/ltrace" $client ffi/c/examples/calls.bt 10                        # The client this time
```

```text
  CALL         COUNT  NOT OK          MS  MEAN US   MAX US
  l_eval         124      18         597     4821    14809

  REPLIES      COUNT          KB
  mapped          43      759941
  decoded         62          44
  in place        62      757812

@not_ok[l_eval, L_REMOTE]: 18
```

Compare the time in `l_eval` with `BUSY MS` above, for a run of the same length.
The client waited about 600 ms for about 105 ms of work. The rest is mostly the
way back of 760 MB of answers. A faster query won't help here: ask for less
data, such as the sum instead of the column. If the two times are close, the
query is what costs.

`NOT OK` is the swallowed error from the other side: `L_REMOTE` means that the
server raised it.

`REPLIES` shows how the answers came, and an answer can be in two rows. `mapped`
is a column that arrived as the server's own shared file. `in place` is one that
the client reads where it arrived, in that file or in the receive buffer. Only
`decoded` was unpacked into new memory, like the small answers here. If a large
column from the same machine isn't `mapped`, open the
connection with `L_LOCAL` or `L_SHM`. Run on the server, the same script counts
`offered` for each answer that it shared as a file, and `refused` for each that
it tried to share and sent as a copy.

### What does the program keep?

`leak` pairs every large block that the library takes with its return.

```sh
sudo "$assets/ltrace" $client leak 10                                           # Blocks taken and not given back
kill $client $server                                                            # Done with both
```

```text
== Held at stop: L's large mappings taken during the trace and not returned
OUT      4096 KB  age   8778 ms  tid 2562127  +0x0  in client;;
OUT      4096 KB  age   2693 ms  tid 2562127  +0x0  in client;;
OUT      4096 KB  age   6244 ms  tid 2562127  +0x0  in client;;
...
held 19 blocks, 77824 KB
```

Each line is an answer that `audit` still holds. Their number grows with the
length of the run, which is what tells a leak from a cache. Drop a value when
you are done with it: `l_drop` in C, the end of its scope in Rust, `del` or
`ctx.drop(v)` in Python. A lease lives until its `release`.

## L inside your program

A program with `libembedl` runs L itself, so ltrace sees both sides in one
process: the SDK calls and the functions of L that they start.

```sh
cat > "$work/host.py" <<'PY'                                                    # With the l-native wheel
import sys, time                                                                # Seconds come from the command line
import l                                                                        # The embedded package
end = time.time() + float(sys.argv[1])                                          # When to stop
with l.start(l.EMBED) as ctx, ctx.open(l.HOST) as c:                            # L in this process
    c.eval("px:1000000?100f; risk:{dev x#px}")                                  # A function on a whole vector
    c.eval("smooth:{{(.2*y)+.8*x}\\[x]}")                                       # A function on each price
    while time.time() < end:                                                    # Twenty rounds a second
        c.eval("smooth 50000#px")                                               # Fifty thousand small calls
        c.call("risk", ctx.atom(l.I64, 500000))                                 # One call
        try: c.eval("risk `a")                                                  # A fault: a symbol is no count
        except l.EngineError: pass                                              # Swallowed again
        time.sleep(.05)                                                         # Pause
PY
"$work/emb/bin/python" "$work/host.py" 60 & host=$!                             # Run it for a minute
sleep 1                                                                         # Let it load L
sudo "$assets/ltrace" $host ffi/c/examples/calls.bt 10                          # The SDK calls
```

```text
  CALL         COUNT  NOT OK          MS  MEAN US   MAX US
  l_eval         296     148        1643     5551    28528
  l_call         148       0         318     2154     9445
...
@not_ok[l_eval, L_ENGINE]: 148
```

`l_eval` is the expensive call. Now ask which function of L it spends the time
in:

```sh
sudo "$assets/ltrace" $host calls 10                                            # The functions of L, by time
```

```text
== Your q functions, by self (exclusive) us
@self_us[risk]: 91655
@self_us[smooth]: 99558
@self_us[{(.2*y)+.8*x}]: 1189924
...
== Your q functions, by calls
@calls[smooth]: 150
@calls[{(.2*y)+.8*x}]: 150
@calls[risk]: 300
...
```

The function inside `smooth` is the one to change: it runs once for each price.
`self` leaves out the functions that a function calls, and the `inclusive`
table, not shown, counts them. Then the errors:

```sh
sudo "$assets/ltrace" $host errors 10                                           # The errors, with the function
kill $host                                                                      # Done
```

```text
19:20:45  ERR  'type  in risk  eval: (no eval seen)
19:20:50  errors 84 (16/s)  latest 'type

== Errors, by text and q stack
@errors[type, risk]: 159
...
```

`evals` and `clients` stay empty here. They count messages, script lines and
timer ticks, and a call through `L_HOST` is none of these: use `calls.bt`.

## A C or Rust plugin

L runs your verb, so trace the L that loaded it. This uses the
[C example](../../ffi/c/examples/03_plugin.c) and calls it twice a tick, once
with a vector that it doesn't take.

```sh
cc -O3 -fPIC -shared -fvisibility=hidden -Iffi/c \
  ffi/c/examples/03_plugin.c -o "$work/03_plugin.so"                            # Build the plugin
cat > "$work/verb.q" <<'Q'                                                      # A script with a timer
cema:(`$":",getenv[`work],"/03_plugin")2:(`ema;2)                               / Bind the verb
px:1000000?100f                                                                 / A million prices
.z.ts:{cema[.25;px];@[cema[.25;];til 10;`skip]}                                 / Long integers are a type error
\t 100
Q
"$assets/l" "$work/verb.q" -q < /dev/null & verb=$!                             # Run it
sudo "$assets/ltrace" $verb ffi/c/examples/calls.bt 10                          # The verb's calls
kill $verb                                                                      # Done
```

```text
  CALL         COUNT  NOT OK          MS  MEAN US   MAX US
  plugin         192      96         257     1343     6489
  l_read          96       0          18      189     1535
...
@not_ok[plugin, L_TYPE]: 96
```

`plugin` is a call of your verb, with everything that it does. The calls it
makes to L are in the rows beside it, here `l_read`, which copies the input.
What is left, 239 of 257 ms, is your own code. Half of the calls returned
`L_TYPE`: the caller passes the wrong type, or the verb should take it.

## Parquet

The plugin is a Rust plugin like any other, so `calls.bt` times it. This script
reads a new file on each tick, because L keeps the columns that it has read.

```sh
cat > "$work/days.q" <<'Q'                                                      # Write 120 files, then read them
system"l ",getenv[`work],"/pq.q"                                                / The functions .pq.*
f:{hsym`$getenv[`work],"/day",string[x],".parquet"}                             / The name of a day's file
new:{([]sym:x?`AAPL`IBM`MSFT;px:x?100f;qty:x?1000)}                             / A day's trades
{.pq.write[new 100000;f x]}each til 120;                                        / Write them
day:0                                                                           / The next to read
vol:{[t]select vol:sum qty by sym from t where qty>500}                         / Uses two of the three columns
.z.ts:{if[day<120;vol .pq.read f day;day+:1]}                                   / One file a tick
\t 250
Q
cp "$assets"/l-parquet-*/{pq.q,plan.q,libl_parquet.so} "$work"                  # The plugin's files, beside the script
"$assets/l" "$work/days.q" -q < /dev/null & days=$!                             # Run it
until [ -f "$work/day119.parquet" ]; do sleep .2; done                          # Until the files are there
sudo "$assets/ltrace" $days ffi/c/examples/calls.bt 6                           # The plugin's calls
```

```text
  CALL         COUNT  NOT OK          MS  MEAN US   MAX US
  l_call          22       0           4      196      444
  plugin          44       0          22      516     1312
...
  l_pfor          88       0          10      120      351
...
```

`plugin` is the reading and decoding: two calls and one millisecond for each
file here. If it dominates, name fewer columns in the query. `calls` shows
the same work from the side of L:

```sh
sudo "$assets/ltrace" $days calls 6                                             # The functions, L's own apart
```

```text
...
== Your q functions, by self (exclusive) us
...
@self_us[.pq.sel]: 2693
@self_us[k){xp[x]y}]: 9952
...
== Your q functions, by inclusive us
...
@incl_us[vol]: 16545
@incl_us[.z.ts]: 23670
...
```

`vol` holds the whole query. The plugin's q functions stand among yours,
because the script loads `pq.q`: `.pq.sel` runs a query on a Parquet table, and
`k){xp[x]y}` calls the library. The `files` recipe stays empty: it counts the
files that L reads itself, and the plugin reads its own.

To see which files a query opens, let the tracer watch the system call. This
shows whether a condition on the day really leaves the other days alone:

```sh
cat > "$work/opens.bt" <<'BT'                                                   # A script of two lines
tracepoint:syscalls:sys_enter_openat /pid == L_PID/                             // Any file that this L opens
{ @opens[str(args.filename)] = count(); }                                       // Count by name
BT
sudo "$assets/ltrace" $days "$work/opens.bt" 6                                  # The files
kill $days                                                                      # Done
```

```text
@opens[$work/day54.parquet]: 3
@opens[$work/day70.parquet]: 3
@opens[$work/day67.parquet]: 3
...
```

### Which column costs the time?

The Parquet and the ClickHouse plugin have a probe of their own,
`lfdi:decode__done`. It fires for each piece of a column that was read from a
file, with its codec, time, rows and bytes: see the README of
[Parquet](../../fdi/parquet/README.md#probe-for-a-tracer) and
[ClickHouse](../../fdi/clickhouse/README.md#probe-for-a-tracer). `ltrace list`
doesn't show it, but a script can name it. Here it watches `days.q` from above:

```sh
cat > "$work/cols.bt" <<BT                                                      # The library that the script loads
usdt:$work/libl_parquet.so:lfdi:decode__done {
  @us[str(arg4), str(arg0)] = stats((uint64)arg1 / 1000);
  @bytes[str(arg4)] = sum(arg3); }
BT
rm "$work"/day*.parquet                                                         # The script writes them again
"$assets/l" "$work/days.q" -q < /dev/null & days=$!                             # Run it
until [ -f "$work/day119.parquet" ]; do sleep .2; done                          # Until the files are there
sudo "$assets/ltrace" $days "$work/cols.bt" 6                                   # The columns
kill $days                                                                      # Done
```

```text
@bytes[sym]: 502120
@bytes[qty]: 2661720
@us[sym, none]: { .count = 20, .average = 79, .total = 1580 }
@us[qty, none]: { .count = 20, .average = 140, .total = 2814 }
```

The query uses two of the three columns, and `px` was never read. Each file
costs 140 microseconds and 133 KB for `qty`. If a column with a dear codec
stands out, write it with another one, or name it in fewer queries.

## ClickHouse

The ClickHouse plugin is traced in the same way. This script reads one of
ClickHouse's Native files on each tick. They are packed with zstd:

```sh
cat > "$work/native.q" <<'Q'                                                    # Write 60 files, then read them
system"l ",getenv[`work],"/ch.q"                                                / The functions .ch.*
f:{hsym`$getenv[`work],"/day",string[x],".native"}                              / The name of a day's file
new:{([]sym:x?`AAPL`IBM`MSFT;px:x?100f;qty:x?1000)}                             / A day's trades
{.ch.write[new 100000;(f x;(1#`codec)!1#`zstd)]}each til 60;                    / Write them
day:0                                                                           / The next to read
vol:{[t]select vol:sum qty by sym from t where qty>500}                         / Uses two of the three columns
.z.ts:{if[day<60;vol .ch.read f day;day+:1]}                                    / One file a tick
\t 250
Q
cp "$assets"/l-clickhouse-*/{ch.q,plan.q,libl_clickhouse.so} "$work"            # The plugin's files, beside the script
"$assets/l" "$work/native.q" -q < /dev/null & native=$!                         # Run it
until [ -f "$work/day59.native" ]; do sleep .2; done                            # Until the files are there
sudo "$assets/ltrace" $native ffi/c/examples/calls.bt 6                         # The plugin's calls
kill $native                                                                    # Done
```

```text
  CALL         COUNT  NOT OK          MS  MEAN US   MAX US
  plugin          42       0         131     3133     3745
...
  l_pfor         126       0          29      237     1538
...
```

As with Parquet, `plugin` is the reading and decoding: two calls and six
milliseconds for each file here. `l_pfor` is the part of it that the plugin
gives to L's threads. If `plugin` dominates, name fewer columns in the query.

## SQL

The SQL plugin has probes of its own: one pair for each phase of a statement.
For this section alone you need the shell variables `assets`, the folder with
`l`, `ltrace` and the unpacked plugin, and `work`, an empty folder.
`probes.bt` lies beside `sql.q`. It takes the plugin's library and L, and `sed`
fills in both.

```sh
cat > "$work/sql.q" <<'Q'                                                       # Three statements a second
\l sql.q
trades:([]sym:1000000?`AAPL`IBM`MSFT;px:1000000?100f;qty:1000000?1000)          / A million trades
a:"SELECT sym, avg(px) AS px FROM trades WHERE qty > 900 GROUP BY sym"          / A group
b:"SELECT sym, sum(px) OVER (PARTITION BY sym ORDER BY qty) AS s FROM trades "  / A running sum
b,:"ORDER BY s DESC LIMIT 5"                                                    / Its five largest
.z.ts:{.sql.q[`pg;a];.sql.q[`pg;b];@[.sql.q`pg;"SELECT price FROM trades";::]}  / The third has a wrong name
\t 1000
Q
cd "$assets"/l-sql-*/                                                           # sql.q and libl_sql.so are here
sed "s|usdt:\$1|usdt:$PWD/libl_sql.so|; s|usdt:\$2|usdt:L_BIN|" \
  probes.bt > "$work/sql.bt"                                                    # Fill in the paths
"$assets/l" "$work/sql.q" -q < /dev/null & sql=$!                               # Run it
sudo "$assets/ltrace" $sql "$work/sql.bt" 10                                    # The statements
kill $sql                                                                       # Done
cd - > /dev/null                                                                # Back to the LSDk root
```

```text
STORED_DECODE qid=2 col=trades.sym type=11 rows=1000000
STORED_DECODE qid=2 col=trades.qty type=7 rows=1000000
SLOW_SQL 312 ms qid=2 rows=5 cols=2 sql=SELECT sym, sum(px) OVER (PARTITION BY sym ORDER BY qty) AS s FROM trades ORDER BY s DESC LIMIT 5
SortPreservingMergeExec: [s@1 DESC], fetch=5
  SortExec: TopK(fetch=5), expr=[s@1 DESC], preserve_partitioning=[true]
...
            LScanExec: table=trades, cols=[sym,px,qty]

SQL_ERROR qid=3 phase=4 0:0 Schema error: No field named price.
Valid fields are trades.sym, trades.px, trades.qty.
...
@bridge_mode[dict_or_string]: 10
@bridge_mode[stored_decode]: 20
@bridge_mode[zero_copy]: 20
...
@rows_in[trades]: 21000000
@rows_out_pd[trades]: 10000033
...
```

`SLOW_SQL` prints the text and the plan of each statement over 25 ms.
`STORED_DECODE` names a compressed column that had to be unpacked for the SQL
engine. The first statement has none: L runs its condition and its group.
`SQL_ERROR` is the third statement, with the phase in which it failed: 1 its
text can't be read, 2 a table isn't there or can't be used, 3 L failed on a
table, 4 planning, 5 running, or storing what was written, 6 the answer can't be
made a table of L. Histograms at the end, not shown, give the time of each phase
in microseconds.

These probes fire whenever a tracer is attached: `.sql.trace` isn't needed. The
plugin's [README](../../ffi/sql/README.md#probes-for-a-tracer) lists all 14 with
their arguments, and `.sql.last[]` has the times of the last statement without a
tracer.

## lPy

A call into Python is part of the function of L that makes it, so give each
callback a small function of L and `calls` shows its time. This works in both
directions. lPy's own probes then tell what crossed between the two.

### L calls Python

```sh
cat > "$work/score.q" <<'Q'                                                     # L starts, Python helps
\l p.q
p)import math, time
p)def score(x): return math.log(x)
p)def lookup(x): time.sleep(.02); return x
p)def every(x): return x[::2]
py:`score`lookup`every!.p.get[;<]each`score`lookup`every                        / Three Python functions
score:{py[`score]x}                                                             / A function of L for each
lookup:{py[`lookup]x}                                                           / This one waits
px:100000?100f                                                                  / A hundred thousand prices
every:{py[`every]x}                                                             / Python picks every second one
.z.ts:{score 7f;lookup 7;every px}                                              / Ten times a second
\t 100
Q
cp "$("$pyenv/bin/python" -m lpy --q-path)" "$work"                             # The L side of lPy, beside the script
cd "$work"                                                                      # L finds both here
L_PYTHON="$pyenv/bin/python" "$assets/l" score.q -q \
  < /dev/null & lpy=$!                                                          # Run it with that Python
cd - > /dev/null                                                                # Back to the LSDk root
sleep 2                                                                         # Let Python start
sudo "$assets/ltrace" $lpy calls 10                                             # The functions, by time
```

```text
== Your q functions, by self (exclusive) us
@self_us[score]: 2735
@self_us[.z.ts]: 3656
@self_us[every]: 17683
@self_us[lookup]: 1929333

== Your q functions, by calls
@calls[lookup]: 96
@calls[every]: 96
...
== Spikiest: slowest single call (us)
@max_us[score]: 51
@max_us[every]: 309
@max_us[lookup]: 20141
...
```

Nearly all the time is in `lookup`: about 20 ms a call, spent in Python while
L waits. Move such a wait out of the callback, or ask for many values in one
call.

### What does a call into Python cost?

On Linux x86-64 lPy has probes of its own, under the name `lpy`, in the
`lpy.so` beside `p.q`. This script times Python and counts the items that
crossed as they were and those that had to be copied. `call__done` has 1 as its
third argument when Python returned and 0 when it raised. `lanes` fires for each
vector: how it crossed, its type and its length.

```sh
cat > "$work/lpy.bt" <<'BT'                                                     # sed puts the library's path for LPY
usdt:LPY:lpy:call__start { @t[tid] = (int64)nsecs; }                            // L calls a Python function
usdt:LPY:lpy:call__done /@t[tid]/ {                                             // It returned, or it raised
  $us = (uint64)((int64)nsecs - @t[tid]) / 1000;                                // How long Python took
  @python_us[arg2 ? "returned" : "raised"] = stats($us);                        // Calls, mean and total
  $x = delete(@t, tid);                                                         // Ready for the next call
}                                                                               // The time is Python's own
usdt:LPY:lpy:lanes {                                                            // A vector crossed, in either direction
  $how = arg0 == 1 ? "unpacked" : arg0 == 3 ? "copied" : "in place";             // The other numbers are ways without a copy
  @items[$how] = sum(arg2);                                                     // Its length
}                                                                               // Every vector is in one of the three
END { clear(@t); }                                                              // A call may still be running
BT
so=$("$pyenv/bin/python" -m lpy --q-path)                                       # The folder of p.q holds lpy.so
sed "s|LPY|${so%p.q}lpy.so|" "$work/lpy.bt" > "$work/lpy1.bt"                   # Fill in the path
sudo "$assets/ltrace" $lpy "$work/lpy1.bt" 10                                   # The crossings
kill $lpy                                                                       # Done
```

```text
@items[copied]: 4850000
@items[in place]: 9700000
@python_us[returned]: { .count = 294, .average = 6702, .total = 1970551 }
```

`every` gets a hundred thousand prices, and Python reads them in L's own
memory. It answers with every second one, and L has to copy those fifty
thousand: a slice with a step isn't a whole vector. The vector itself, or a
new NumPy array, would cross in place. `unpacked` would be a compressed column that Python needed
in full. A count under `raised` is an exception in Python, also when L catches
it.

These are all of lPy's probes. Each has three numbers. *Raw* is 1 if the answer
stays a Python object. *Type* is the number of an
[L type](../SDK.md#element-types-l_type). *Done* is 1 for success and 0 for an
error.

| Probe | Fires when | Its numbers |
|---|---|---|
| `host__enter`, `host__leave` | Python enters and leaves a call into L | Kind of call, arguments, then the bytes of the text or done |
| `host__start`, `host__done` | L starts and ends the work of that call | The same |
| `callback` | Python calls a function of L that it holds | Arguments, 0, 0 |
| `bridge__start`, `bridge__done` | L calls a Python object, or `.p.into`, and has its answer | Arguments, raw, then 1 for `.p.into` or done |
| `signature` | L read the parameters of a Python function | Arguments, 0, 0 |
| `arguments` | The arguments of a Python function are ready | By position, by name, raw |
| `call__start`, `call__done` | The Python function starts and ends | Arguments, raw, then 1 for arguments by name or done |
| `lanes` | A vector crossed | How, type, length. How: 0 and 2 shared, 1 unpacked, 3 copied, 4 and 5 written in L's memory, 6 the same array again, 7 a Python list |
| `strings` | Texts crossed | 0 to Python, 1 to an L list, 2 to L symbols; their number; how many were repeats |
| `symbols` | An `lpy.Symbols` was made, or `count` ran on it | 0 made, else 1 or 2; its length; 1 if compressed, or the count |
| `columns` | A table or a dict of columns crossed | 0 to Python, 1 to L; columns; rows |
| `column`, `cell` | Python read a column, or one cell | Type, position of the column, its length or the row |
| `replace` | `Table.replace` ran | Columns, replaced ones, rows |
| `output` | NumPy got memory of L for an array | Its place in the pool, type, bytes |
| `reclaimed` | A value that another thread dropped was freed | Type, 1 after a stop, 0 |
| `late` | After a stop, such a value waits for Python's main thread | 0 if Python took it on, 0, 0 |

### Python calls L

```sh
cat > "$work/desk.py" <<'PY'                                                    # Python starts, L runs inside
import sys, time                                                                # Seconds come from the command line
import lpy                                                                      # The bridge
from lpy import l                                                               # Starts L
end = time.time() + float(sys.argv[1])                                          # When to stop
l("px:1000000?100f; vwap:{avg px*x}; bill:{fee x}")                             # Three names in L
def fee(x):                                                                     # A Python function that L calls
    time.sleep(.01)                                                             # It waits
    return x * .01                                                              # One percent
l["fee"] = fee                                                                  # Known to L as fee
while time.time() < end:                                                        # Twenty rounds a second
    l.vwap(2.0); l.bill(100.0)                                                  # One stays in L, one comes back to Python
    time.sleep(.05)                                                             # Pause
lpy.stop()                                                                      # Stop L
PY
"$pyenv/bin/python" "$work/desk.py" 60 & desk=$!                                # Run it for a minute
sleep 2                                                                         # Let it start
sudo "$assets/ltrace" $desk calls 10                                            # The functions, by time
kill $desk                                                                      # Done
```

```text
== Your q functions, by self (exclusive) us
@self_us[vwap]: 85722
@self_us[bill]: 1586746

== Your q functions, by calls
@calls[bill]: 157
@calls[vwap]: 157
...
```

`bill` is the one to look at: its time is the callback's. Use `calls` for lPy,
not `calls.bt`: its calls between L and Python aren't SDK calls and leave that
table empty.

## Write your own

[USDT probes](../SDK.md#usdt-probes) lists the SDK's probes and their numbers.
L has more: `sudo "$assets/ltrace" PID list all` prints the probes of the process
`PID`, and [ltrace](https://github.com/l-labs/ltrace) has scripts that use them.
A script names the traced process as
`L_BIN`, as in this one, which counts the replies of a client by size:

```c
usdt:L_BIN:l:sdk__reply { @kb = hist(arg1 / 1024); }
```

Run it like `calls.bt`, with its file name. On macOS ltrace doesn't run; the
same probes are there for `dtrace`, which needs root too.
