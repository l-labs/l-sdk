# L SDK for Rust

A result can outlive the connection that returned it. The Rust types
express that directly. `Val` borrows the context, so closing a `Conn`
leaves its results available.

The Cargo package is `l-native`. Its library name is `l`. It requires
Rust 1.89 or later and implements the 32-call L SDK, ABI 5.

| Interface | Contents |
| --- | --- |
| `l` | Typed contexts, connections, values, writers, spans and errors |
| `l::sys` | Raw declarations corresponding to [`l.h`](../c/l.h) |
| `l::abi!()`, `l::plugin!` | Native plugin exports |

[`abi.lock`](abi.lock) locks the declarations against
[`ffi/c/l.h`](../c/l.h): 32 calls, 6 callbacks, 76 constants and 11
layouts. Each release's SDK archive carries this crate under `rust/`.

**[Set it up](SETUP.md)**: get the library, add the crate, run a first program.

## Contents

- [Examples](#examples)
  - [Write a plugin](#write-a-plugin)
- [Handles and storage](#handles-and-storage)
- [Nulls](#nulls)
- [Watch a descriptor](#watch-a-descriptor)
- [Trace a program](#trace-a-program)
- [Tests](#tests)
- [Reference](#reference)

## Examples

Run these in `ffi/rust`, in the shell of [the set-up](SETUP.md). For a server, start L in a
second terminal. `$assets` isn't set there: write the folder of the downloads in its place.

```sh
"$assets/l" -q -p 127.0.0.1:5010                                                # Listen on this machine only; leave it running
```

| Example | Shows | Needs |
| --- | --- | --- |
| [`client_01_connect`](examples/client/01_connect.rs) to [`client_07_threads`](examples/client/07_threads.rs) | Connect, call, build, read, async messages, errors, threads: see [the table](../README.md#examples) | The server above |
| [`feed`](examples/feed.rs) | A feed handler: L's event loop watches a socket and calls a closure | `L_PROVIDER=embedl` |
| [`plugin`](examples/plugin.rs) | A new function for L, written in Rust | The L executable |

```sh
cargo run --release --example client_01_connect -- 5010 127.0.0.1               # Prints: sum til 10 = 45 (kind 1, type 7)
L_PROVIDER=embedl cargo run --release --example feed                            # Prints: 100000, the rows that arrived
```

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

The client examples take the port and the host as arguments, or from the
environment variables `L_PORT` and `L_HOST`.

### Write a plugin

A plugin links no provider: the L that loads it supplies the calls. In the L
executable a plugin can open `Open::Host` and a watch, but no connection to
another process. The example is the Rust twin of the C plugin, so
[`03_plugin.q`](../c/examples/03_plugin.q) loads it and checks it. On Linux:

```sh
cargo build --release --no-default-features --example plugin                    # Without a library to link
cp target/release/examples/libplugin.so 03_plugin.so                            # Name it as the script loads it
"$assets/l" -q < ../c/examples/03_plugin.q                                      # Ends with: 03_plugin: PASS
```

On macOS the linker must be told that the host supplies the missing symbols.
The flags hold for this one command:

```sh
RUSTFLAGS="-C link-arg=-undefined -C link-arg=dynamic_lookup" \
  cargo build --release --no-default-features --example plugin                  # The SDK's calls come from the L that loads the plugin
cp target/release/examples/libplugin.dylib 03_plugin.so                         # The script loads this name on macOS too
"$assets/l" -q < ../c/examples/03_plugin.q                                      # Ends with: 03_plugin: PASS
```

A plugin of your own is a crate with this `Cargo.toml`:

```toml
[package]                                                                       # The plugin's crate
name = "my_plugin"                                                              # Gives libmy_plugin.so, or .dylib on macOS
version = "0.1.0"                                                               # Its own version
edition = "2021"                                                                # The language edition

[lib]                                                                           # What Cargo builds
crate-type = ["cdylib"]                                                         # A C library, which L can load

[dependencies.l]                                                                # The SDK, as the crate l
package = "l-native"                                                            # Its package name
path = "/path/to/l-sdk/ffi/rust"                                                # The checkout, or rust/ in the SDK archive
default-features = false                                                        # L supplies the calls: link no library
```

and this `src/lib.rs`:

```rust
use l::{Ctx, Val, ValRef};                                                      // the call's context, a result, an argument
l::abi!();                                                                      // once in a plugin
l::plugin!(twice, double);                                                      // L finds double under the name twice
fn double<'c>(ctx: &'c Ctx, args: &[ValRef<'c>]) -> l::Result<Val<'c>> {        // every handler has this form
    ctx.atom(2 * args[0].unbox::<i64>()?)                                       // an i64 in, an i64 out
}                                                                               // an Err becomes an error in L
```

Build it, copy the library to `my_plugin.so` and bind the function in L with
`` twice:`:./my_plugin 2:(`twice;1) ``, where 1 is its number of arguments.
If L answers `'ffi:abi-version`, the plugin was built with an SDK for an earlier
ABI: build it again with the SDK of your L. With `'upgrade` it is the L that is
too old for the plugin.

## Handles and storage

- `Ctx` and `Conn` stay on their owner thread.
- `Val::as_ref()` lends a `ValRef`. `Ctx::keep` acquires another owner.
- `Val::span::<T>()` borrows a slice. Use `Val::read` on `Status::COPY`.
- `Val::items()` walks a general list without a `Val` for each item. An
  `Item` borrows the list: `unbox` an atom, `span` a vector. On
  `Status::COPY`, use `Ctx::item`.
- `Val::into_span::<T>()` transfers eligible storage into `OwnedSpan<T>`.
  Failure returns the original `Val` and the `Error`.
- `OwnedSpan::into_raw()` transfers the lease to the caller. Call its
  `release` exactly once after the last reader finishes.
- `Ctx::fill::<T, _>()` drops the failed vector and returns the error.
- Dropping a writer aborts an unfinished build. Dropping an owned value,
  connection or context releases it.

The element wrappers are `Bool`, `Guid`, `Char`, `Timestamp`, `Month`,
`Date`, `Datetime`, `Timespan`, `Minute`, `Second`, `Time` and `Sym`.
`EnumCode` reads enum codes. Construct enumerated vectors with
`Ctx::enums`.

## Nulls

A lane has no flag for a missing value: L keeps one value of each type for it.
The crate has no names for them, because Rust has them already:

| Rust type | L's null |
| --- | --- |
| `i16`, `i32`, `i64` | `i16::MIN`, `i32::MIN`, `i64::MIN` |
| `f32`, `f64`, `Datetime` | NaN: write `f64::NAN`, test with `is_nan()` |
| `Timestamp`, `Timespan` | `Timestamp(i64::MIN)`, `Timespan(i64::MIN)` |
| `Month`, `Date`, `Minute`, `Second`, `Time`, `EnumCode` | `Date(i32::MIN)` and so on |
| `Char` | `Char(b' ')`, a space |
| `Sym` | `Sym::new(b"")`, the empty name |
| `Guid` | `Guid([0; 16])` |
| `Bool`, `u8` | None: a missing one becomes `false` or 0, ordinary values |

`Writer::nulls` writes the null of its type. [`client.rs`](tests/client.rs)
sends each of these to L and asks it.

## Watch a descriptor

`ctx.open(Open::watch(fd, closure))` hands an `OwnedFd` to L's event loop
and returns a `Watch`, a `Conn` whose `recv(ms)` pumps that loop in an
embedded process. The closure returns `Ok(Flow::Keep)` or
`Ok(Flow::Close)`; `WatchOpts::keep_fd` leaves the descriptor yours, and
`detach()` hands a plugin's watch to L. [`examples/feed.rs`](examples/feed.rs)
frames a feed this way; see
[Feed handlers](../../docs/SDK.md#feed-handlers-watching-a-file-descriptor).
A whole one, [`main.rs`](../../examples/feed/rust/src/main.rs), stands between a
source and a tickerplant and goes on after either has failed: see
[Feedhandlers from end to end](../../examples/feed/README.md).

`recv(ms)` answers `false` once `ms` is over. A signal doesn't end the wait
earlier and doesn't make it longer. To stop on a signal, set a flag in its
handler and call `recv` with a limit in a loop that looks at the flag.

## Trace a program

`libl`, `libembedl` and L have probes: a tracer can time each SDK call of a
running program, and nothing has to be built again. That works on Linux x86-64
with [ltrace](https://github.com/l-labs/ltrace) 0.4.1 or newer. See
[A C, Rust or Python client](../../docs/guides/Tracing.md#a-c-rust-or-python-client),
[L inside your program](../../docs/guides/Tracing.md#l-inside-your-program) and
[A C or Rust plugin](../../docs/guides/Tracing.md#a-c-or-rust-plugin).

## Tests

The crate's tests run under Cargo, in `ffi/rust` in the shell of
[the set-up](SETUP.md). With `libembedl` they run L in the test itself:

| Test | Checks |
| --- | --- |
| [`watch.rs`](tests/watch.rs) | Every way in which a watch ends, and that a wait lasts as long as it was asked to while signals come |
| [`embed.rs`](tests/embed.rs) | Every option of an embedded start |
| [`client.rs`](tests/client.rs) | Every type and its null there and back, time limits, and a new connection after a lost one |

With `libl` they check that it refuses to run L, and `client.rs` checks the types
without a server.

```sh
L_PROVIDER=embedl cargo test --release                                          # Prints client: ok, embed: ok and watch: ok; watch provokes two errors on purpose
L_PROVIDER=l cargo test --release                                               # Prints that libl refuses them, and client: types only
```

## Reference

The comments of [`l.rs`](l.rs) are the reference. Each function says what it
does, who owns the result, which errors it returns, which thread may call it
and since which version, and has an example. A type, field or constant has one
too, or names the item whose example uses it. Read them as pages:

```sh
cargo doc --no-deps --open                                                      # Builds the pages of the crate l and opens them
```

`cargo test --doc` compiles the examples. They need a server or an embedded L
to run.
`l::sys` holds the raw calls and records of `l.h`, which the
[SDK guide](../../docs/SDK.md#api-every-call-and-every-name) explains.

See the [SDK guide](../../docs/SDK.md),
[Names](../../docs/SDK.md#names-what-each-call-is-and-why-it-is-called-that),
[plugins](../../docs/SDK.md#export-a-plugin), the
[client examples](../README.md#examples) and the
[IPC measurements](../../docs/SDK_IPC.md).
