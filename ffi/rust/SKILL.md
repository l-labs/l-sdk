---
name: l-rust
description: Write Rust programs against L, the in-memory column database, with the l-native crate (library name l). Use it to connect to an L server from Rust, send queries, call functions with arguments, read and build tables, borrow columns as slices, send and receive async messages, use several threads, run L inside a Rust program (libembedl), or write a plugin in Rust that L loads with 2:. Load it for "l::Ctx", "l::Conn", "Val", "ValRef", "Status::COPY", "l::plugin!", "L_PROVIDER". Not for C (l-c), Python (l-python, l-lpy), SQL on L tables (l-sql), or Parquet and ClickHouse files (l-parquet, l-clickhouse).
---

# L from Rust

The crate `l-native`, imported as `l`, wraps the 32 calls of L's SDK and has no
dependencies. A program links one library: `libl`, a client of an L server, or
`libembedl`, which also runs L inside your program. A plugin links neither.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

## Set up

You need Rust 1.89 or later and a C linker. Put two files of one
[release](https://github.com/l-labs/l-sdk/releases) into an empty folder: the L
executable, saved as `l`, and the archive `l-sdk-*.tar.gz` for your processor.
```sh setup
chmod u+x ./l                                                                   # The L executable of the release
mkdir sdk && tar -xzf l-sdk-*.tar.gz -C sdk --strip-components=1                # Gives sdk/lib and the crate, sdk/rust
export L_LIB_DIR="$PWD/sdk/lib"                                                 # The crate's build script links from here
export RUSTFLAGS="-C link-arg=-Wl,-rpath,$L_LIB_DIR"                            # And your program finds the library here
./l -q -p 127.0.0.1:5010 < /dev/null > l.log 2>&1 &                             # A server for this machine only; stop it with kill $!
```
```toml Cargo.toml
[package]                                                                       # A program of yours
name = "demo"                                                                   # Any name
version = "0.1.0"                                                               # Any version
edition = "2021"                                                                # Or a later one
[dependencies]                                                                  # Nothing else is needed
l = { package = "l-native", path = "sdk/rust" }                                 # The crate is not on crates.io
```

Each task is a complete `src/bin/task.rs`. Run it with
`cargo run -q --release --bin task`. To check the set-up run task 1.

## Tasks

**1. Run a query, call a function with arguments.** Never paste values into source text:
`call` takes up to eight and borrows them. Nothing converts: `unbox::<T>` needs the value's
own type (`i64` long, `f64` float, `l::Bool`, `l::Date` and so on).
```rust example
use l::{Char, Ctx, Open, Start, Sym};                                           // Char is one byte of a text, Sym a symbol
fn main() -> l::Result<()> {                                                    // An Err prints as L_IO: text
    let ctx = Ctx::start(Start::Client)?;                                       // Owns every value; stays on this thread
    let mut c = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;                       // Closed when c is dropped
    let n: i64 = c.eval("sum til 10")?.unbox()?;                                // L source in, a value out
    let v = c.eval("\"L is \",string 6*7")?;                                    // A text is a vector of Char
    let mut text = vec![Char(0); v.info()?.len as usize];                       // info: kind, type and length
    v.read(0, &mut text)?;                                                      // Copies from item 0 on
    let text: Vec<u8> = text.iter().map(|x| x.0).collect();                     // Bytes, mostly UTF-8
    c.eval("trades:([]sym:`IBM`AMD`IBM;px:10 20 30f;qty:5 50 40)")?;            // A table on the server
    c.eval("best:{[s;q]exec max px from trades where sym=s,qty>=q}")?;          // And a function of two arguments
    let sym = ctx.atom(Sym::new(b"IBM"))?;                                      // For a String s: Sym::new(s.as_bytes())
    let least = ctx.atom(20i64)?;                                               // The suffix chooses the type
    let px: f64 = c.call("best", &[sym.as_ref(), least.as_ref()])?.unbox()?;    // best[`IBM;20]
    println!("{n} {} {px}", String::from_utf8_lossy(&text));                    // All of it is Rust's now
    Ok(()) }                                                                    // Values, c and ctx are freed here, in this order
```
```text
45 L is 42 30
```

**2. Read a table, columns without a copy.** `span` lends L's own memory as a slice.
It answers `Status::COPY` for a column that is stored compressed, and always for
symbols: then `read` copies. Write both ways, as `col` does.
```rust example
use l::{Ctx, Open, Pod, ReadLane, Start, Status, Sym, Val};                     // Pod: numbers, dates and times
use std::borrow::Cow;                                                           // A slice or a Vec
fn col<'a, T>(v: &'a Val, zero: T) -> l::Result<Cow<'a, [T]>>                   // zero only fills the buffer
where T: Pod + ReadLane<'a> {                                                   // Any type but a symbol
    match v.span() {                                                            // TYPE if the column isn't of type T
        Err(e) if e.status == Status::COPY => {                                 // Not lendable
            let mut own = vec![zero; v.info()?.len as usize];                   // Room for a copy
            v.read(0, &mut own)?;                                               // Unpacks what is compressed
            Ok(Cow::Owned(own))                                                 // Freed by Rust
        }                                                                       // The other case costs nothing
        lent => lent.map(Cow::Borrowed),                                        // L's memory, while v lives
    } }                                                                         // The same slice type for both
fn main() -> l::Result<()> {                                                    // One client
    let ctx = Ctx::start(Start::Client)?;                                       // Owns the table
    let mut c = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;                       // The server above
    let t = c.eval("([]sym:`IBM`AMD`IBM;px:10 20 30f)")?;                       // 0! first if it could be keyed
    let px = ctx.field(t.as_ref(), "px")?;                                      // MISSING for a wrong name
    let sum: f64 = col(&px, 0f64)?.iter().sum();                                // A null is NaN
    let sym = ctx.field(t.as_ref(), "sym")?;                                    // ctx.parts gives all names and columns
    let mut names = vec![Sym::new(b""); sym.info()?.len as usize];              // They borrow sym
    sym.read(0, &mut names)?;                                                   // Symbols are always read
    println!("{} {sum}", String::from_utf8_lossy(names[1].as_bytes()?));        // to_string() to keep one
    Ok(()) }                                                                    // v.into_span() takes a column out of L, to keep after ctx
```
```text
AMD 60
```

**3. Send a table.** Build vectors, name them, and insert. `ctx.table`'s last number is
how many leading columns are keys. `set` in place of `insert` makes a new table.
```rust example
use l::{Attr, Ctx, Date, Open, Start, Sym};                                     // Attr::Sorted claims an order
fn main() -> l::Result<()> {                                                    // One client
    let ctx = Ctx::start(Start::Client)?;                                       // Builds values without the server
    let mut c = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;                       // The server above
    c.eval("deals:([]day:0#0Nd;sym:0#`;px:0#0n)")?;                             // Empty, with types
    let day = ctx.array(&[Date(9497), Date(i32::MIN)], Attr::None)?;            // Days since 2000.01.01, and a null
    let sym = ctx.array(&[Sym::new(b"IBM"), Sym::new(b"AMD")], Attr::None)?;    // Symbols
    let px = ctx.array(&[10.5, 20.25], Attr::None)?;                            // Floats; L copies each slice
    let t = ctx.table(&[(b"day", day.as_ref()), (b"sym", sym.as_ref()),         // Name and column
        (b"px", px.as_ref())], 0)?;                                             // No key
    let name = ctx.atom(Sym::new(b"deals"))?;                                   // The table to add to
    c.call("insert", &[name.as_ref(), t.as_ref()])?;                            // insert[`deals;t]
    let n = c.eval("count select from deals where day=2026.01.01")?;            // Ask for it
    println!("{}", n.unbox::<i64>()?);                                          // One row has that day
    Ok(()) }                                                                    // Names of different lengths need &b"day"[..]
```
```text
1
```

**4. Handle errors, set deadlines.** An error of L is `Status::REMOTE` with L's text,
and the connection goes on. A missed `io_ms` is `TIMEOUT` and **closes** it; without
`io_ms` a reply may take for ever. After `TIMEOUT`, `CLOSED` or `IO` open a new connection,
and repeat only what may run twice: the server may have done it. While the server
works on a query, even one that you gave up, a login waits: at most `connect_ms`, 10 s if you
don't set it, then it is `TIMEOUT` too.
```rust example
use l::{Ctx, Endpoint, Ipc, Open, Start, Status};                               // Ipc has the options
fn main() -> l::Result<()> {                                                    // One client, two connections
    let ctx = Ctx::start(Start::Client)?;                                       // A context can have many
    let to = Endpoint::Tcp { host: b"127.0.0.1", port: 5010 };                  // Endpoint::Local(5010) is faster here
    let mut c = ctx.open(Open::Ipc(Ipc { connect_ms: 2000, io_ms: 300,          // For the login, and for each reply
        ..Ipc::new(to) }))?;                                                    // credentials: Some((user, password))
    match c.eval("1+`a") {                                                      // A wrong type in L
        Err(e) if e.status == Status::REMOTE => println!("{e}"),                // e.message has the text alone, in bytes
        other => drop(other?),                                                  // Any other failure ends main
    }                                                                           // An Error owns its text and is Send
    println!("{}", c.eval("1+1")?.unbox::<i64>()?);                             // c still works
    let slow = c.eval("{t:.z.p+0D00:00:01;while[.z.p<t]}[]");                   // Takes a second
    println!("{}", slow.err().map_or("", |e| e.status.name()));                 // The reply came too late
    println!("{}", c.eval("1").err().map_or("", |e| e.status.name()));          // Closed: open a new one
    Ok(()) }                                                                    // The slow query goes on in the server and blocks all others
```
```text
L_REMOTE: type
2
L_TIMEOUT
L_CLOSED
```

**5. Async messages.** `send` doesn't wait for the server. `recv` takes what the server
sends to this connection; its timeout (`TIMEOUT`) does not close anything. A reply to
`eval` on the same connection means that the server has done all sent before it.
```rust example
use l::{Ctx, Open, Start, Status};                                              // AGAIN and TIMEOUT are statuses
fn main() -> l::Result<()> {                                                    // One client
    let ctx = Ctx::start(Start::Client)?;                                       // Owns the messages too
    let mut c = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;                       // The server above
    c.eval("twice:{(neg .z.w)2*x;}")?;                                          // Answers with a message of its own
    for i in 1..=3i64 { c.send("twice", &[ctx.atom(i)?.as_ref()])? }            // An error in twice shows on the server only
    let mut sum = 0;                                                            // Of three answers
    for _ in 0..3 { sum += c.recv(5000)?.unbox::<i64>()? }                      // Up to 5 s each; l::WAIT_FOREVER for no limit
    let none = c.recv(l::NO_WAIT).err().map(|e| e.status);                      // Look, don't wait
    println!("{sum} {}", none == Some(Status::AGAIN));                          // AGAIN: nothing there
    Ok(()) }                                                                    // To wait in poll(), use c.sock()'s descriptor after such a look
```
```text
12 true
```

**6. Several threads.** `Ctx`, `Conn` and `Val` aren't `Send`: start a context and open a
connection in each thread, and hand over Rust values.
```rust example
use l::{Ctx, Open, Start};                                                      // No lock, no Arc
fn work(k: i64) -> l::Result<i64> {                                             // A whole client
    let ctx = Ctx::start(Start::Client)?;                                       // This thread is its owner
    let mut c = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;                       // Keep both as long as the thread
    let n = c.eval(format!("sum til {k}"))?.unbox();                            // Leaves L as an i64
    n }                                                                         // A let, because the value must go before c
fn main() -> l::Result<()> {                                                    // Four clients
    let all: Vec<_> = (1..=4)                                                   // Start all before the first join
        .map(|i| std::thread::spawn(move || work(1000 * i))).collect();         // An l::Error can cross threads
    let mut sum = 0;                                                            // Of their answers
    for t in all { sum += t.join().expect("a panic")? }                         // Wait for each
    println!("{sum}");                                                          // 499500+1999000+4498500+7998000
    Ok(()) }                                                                    // Each thread has closed its own
```
```text
14995000
```

**7. Run L in your program.** Link `libembedl`:
`L_PROVIDER=embedl cargo run -q --release --bin task`. L starts **once** in a process: a
second start is `BUSY`, one after a stop `CLOSED`.
```rust example embedl
use l::{Attr, Ctx, Embed, Open, Start, Target};                                 // No server is needed
fn main() -> l::Result<()> {                                                    // Stay on this thread from here on
    let ctx = Ctx::start(Start::Embed(Embed { workers: 2,                       // 0 would take one worker for each core, at most 48
        ..Embed::default() }))?;                                                // home, read_only, signals, console
    let mut host = ctx.open(Open::Host)?;                                       // Eval and call work as with a server
    let f = host.eval("{avg x*x}")?;                                            // A function is a value
    let x = ctx.array(&[1i64, 2, 3, 4], Attr::None)?;                           // Data of this program
    let r = host.call(Target::Handle(f.as_ref()), &[x.as_ref()])?;              // A handle works here, not over a network
    println!("{}", r.unbox::<f64>()?);                                          // An error of L is Status::ENGINE here
    Ok(()) }                                                                    // L ends; a host has no send and recv
```
```text
7.5
```

**8. Write a plugin**, a function for L in Rust: a crate of its own, without the link
feature. Arguments are lent. An `Err` becomes L's error, and so does a panic. If L has
a function of that name already, such as `ema`, bind yours as `.my.ema:`.
```toml clip/Cargo.toml
[package]                                                                       # The plugin's crate
name = "clip"                                                                   # Gives libclip.so, .dylib on macOS
version = "0.1.0"                                                               # Any version
edition = "2021"                                                                # Or a later one
[lib]                                                                           # What Cargo builds
crate-type = ["cdylib"]                                                         # A library that L can load
[dependencies]                                                                  # The SDK
l = { package = "l-native", path = "../sdk/rust", default-features = false }    # No library to link: L supplies the calls
```
```rust clip/src/lib.rs
use l::{Attr, Ctx, Error, Status, Val, ValRef};                                 // Error::new for texts of your own
l::abi!();                                                                      // Once in each plugin
l::plugin!(clip, run);                                                          // L finds run under the name clip
fn run<'c>(ctx: &'c Ctx, args: &[ValRef<'c>]) -> l::Result<Val<'c>> {           // This signature
    let [top, x] = args else {                                                  // clip[top;x]
        return Err(Error::new(Status::ARG, "rank")) };                          // 'rank in L
    let top: f64 = top.unbox()?;                                                // TYPE unless it is a float
    if x.info()?.r#type != l::sys::L_F64 {                                      // The SDK's own text would be "vector type mismatch"
        return Err(Error::new(Status::TYPE, "clip: x must be floats")) };       // 'clip: x must be floats in L
    ctx.fill(x.info()?.len as usize, Attr::None, |out: &mut [f64]| {            // A new vector, zeroed; write into it
        x.read(0, out)?;                                                        // Copies, and unpacks if need be
        for v in out.iter_mut() { *v = v.min(top) }                             // The work; f64::min turns a null into top
        Ok(()) }) }                                                             // With peach, several threads run this at once
```
```sh example
cargo build -q --release --manifest-path clip/Cargo.toml                        # macOS: see below
cp clip/target/release/libclip.so clip.so                                       # The name ends in .so on macOS too
cat > clip.q <<'Q'                                                              # Load it
clip:`:./clip 2:(`clip;2)                                                       / The path has no .so; 2 is the number of arguments
show clip[2.5;1 2 3 4f]                                                         / Call it like any function
show .[clip;(2.5;`a`b);{"error ",x}]                                            / The text of the Err
Q
./l clip.q -q < /dev/null                                                       # L runs the script and ends
```
```text
1 2 2.5 2.5
"error clip: x must be floats"
```

On macOS build with
`RUSTFLAGS="-C link-arg=-undefined -C link-arg=dynamic_lookup"` and copy `libclip.dylib`.

**9. Watch a socket or pipe of your own** from L's loop (`Open::watch`, a feed handler):
start from [feed.rs](https://github.com/l-labs/l-sdk/blob/main/ffi/rust/examples/feed.rs).
For work on L's threads use `ctx.pfor`, for a vector filled in parts `ctx.build`.

## Rules that people break

- `Val` owns, `ValRef` lends: calls take `v.as_ref()`. A value lives as long as the
  context at most; `into_span` gives an `OwnedSpan` that outlives it and is `Send`.
- A connection borrows its context, so one struct can't own both: write
  `struct Client<'c> { ctx: &'c Ctx, conn: Conn<'c> }` and make the `Ctx` in `main`.
- In a long loop values are dropped as in any Rust. A `Vec<Val>` keeps L's memory.
- Host names and names of columns are bytes (`b"px"`), sources and functions `&str`.
- After `fork` start a new client context in the child. If the parent had an embedded L,
  a new embedded one gives `L_CLOSED` there.
- Dates count days, timestamps nanoseconds, from 2000.01.01: Unix time is 10957 days, or
  946684800 seconds, more. A null is the lowest integer of its type (`i64::MIN`), a float's is NaN.

## Types

`v.info()?` has the fields `kind`, `r#type` and `len`. Constants are in `l::sys`. An atom
(`kind == L_ATOM`; its `len` is 1) is read by `unbox`, a vector (`L_VECTOR`) by `span` or `read`,
a general list (`L_LIST`) by `v.items()?`: each `Item` borrows the list and has `unbox` and `span`.

| L | `r#type` | Rust |
|---|---|---|
| boolean, char | `L_BOOL`, `L_CHAR` | `l::Bool`, `l::Char` |
| short, int, long | `L_I16`, `L_I32`, `L_I64` | `i16`, `i32`, `i64` |
| real, float | `L_F32`, `L_F64` | `f32`, `f64` |
| symbol | `L_SYM` | `l::Sym` |
| timestamp, timespan | `L_TIMESTAMP`, `L_TIMESPAN` | `l::Timestamp(i64)`, `l::Timespan(i64)` |
| date, month, time and so on | `L_DATE`, `L_MONTH`, `L_TIME` | `l::Date(i32)`, `l::Month(i32)`, `l::Time(i32)` |

## Errors

| You see | Cure |
|---|---|
| `L_IO: IPC socket or framing failure` at the start | No server on that port, or no such host: start L with `-p`. `l.log` tells whether the port was taken |
| `L_TYPE` from `unbox`, `span`, `read` | `v.info()?` has the kind and type (`l::sys::L_F64`); cast in L (`"f"$x`) |
| `L_COPY` | Not lendable: `read`; from `items` or an `Item`: `ctx.item(v.as_ref(), i)` |
| `L_REMOTE: NAME` | L doesn't know that name, or you assign to one of L's own, such as `ema` |
| `'ffi:abi-version` from `2:` in L | The plugin was built for an earlier ABI: build it with the SDK of your L |
| `'upgrade` from `2:` in L | The plugin was built for a later ABI: take a newer L |
| `L_REMOTE: assign` | You assign to one of L's own names, such as `fills`: take another or `.my.fills` |
| `L_UNSUPPORTED: the value is or holds a function: IPC carries data only` | The answer is a function, or the source isn't complete (`1+`). End the source with `;` if you need no answer |
| `L_CLOSED` | A deadline or the server closed the connection: open a new one |
| `L_UNSUPPORTED` at `Start::Embed` | Build with `L_PROVIDER=embedl` |
| `undefined symbol: l_start`, `unable to find library` | `L_LIB_DIR` wasn't set when Cargo built |
| `error while loading shared libraries: libl.so.5` | `RUSTFLAGS` wasn't set when Cargo built |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | Take a newer release |

## Limits

Eight arguments a call. An error's text is cut at 256 bytes. Functions don't cross a
network. A plugin in the L executable can't open a connection to another process.

## Probes

`libl`, `libembedl` and L have probes that a tracer can watch in a running program.
On Linux x86-64, with root and [ltrace](https://github.com/l-labs/ltrace) 0.4.1 or newer,
`sudo ./ltrace PID calls.bt 10` times each SDK call and `sudo ./ltrace PID leak 10`
finds large values that are never dropped. `calls.bt` and how to read the tables:
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md).

## More

`cargo doc --no-deps -p l-native --open` shows every item with an example.
[Crate](https://github.com/l-labs/l-sdk/tree/main/ffi/rust) ·
[SDK guide](https://github.com/l-labs/l-sdk/blob/main/docs/SDK.md)
