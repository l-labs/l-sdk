# Set up the SDK for Rust

Get the library, add the crate and run a first program. You need Rust 1.89 or
later and a C linker. [README.md](README.md) then lists the examples.

## Contents

- [1. Get the providers](#1-get-the-providers)
- [2. Add the dependency](#2-add-the-dependency)
- [3. Run a first program](#3-run-a-first-program)
  - [Run L inside the program](#run-l-inside-the-program)
  - [Use Cargo](#use-cargo)
- [4. Set up your editor](#4-set-up-your-editor)

## 1. Get the providers

Do [Set up](../../README.md#set-up) in the main README, on Linux or macOS,
and stay in its shell: the commands below use its `L_LIB_DIR`. See
[Install](../../docs/SDK.md#install) for the supported platforms, and
the [Rust guide](../../docs/guides/Rust.md) for a walk through one release.

## 2. Add the dependency

Point Cargo at `ffi/rust` in this repository, or at `rust/` in the unpacked SDK
archive, which is `$L_SDK/rust` after Set up. Write the full path: Cargo doesn't
expand variables.

```toml
[dependencies]                                                                  # List the application dependencies
l = { package = "l-native", path = "/path/to/l-sdk/ffi/rust" }                  # Import the local SDK crate as l
```

| Build setting | Effect |
| --- | --- |
| `L_PROVIDER=l` | Link the IPC client, the default |
| `L_PROVIDER=embedl` | Link the embedding provider, with IPC available |
| `L_LIB_DIR` | Add a native library search directory at link time |
| `default-features = false` | Disable provider linkage for a plugin whose host supplies the SDK symbols |

At run time the loader must find the library too. The crate's own examples
and tests are built to look in `L_LIB_DIR`. For your program, give the
linker a run path as step 3 does, or install the library where the system
looks.

## 3. Run a first program

Save this as `example.rs` at the root of this repository. It creates a vector,
borrows its elements and checks their sum. No server is needed. It prints
nothing: an exit status of 0 means that the sum was right.

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                                                     // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Client)?;                                 // a client context, owned by this thread
    let v = ctx.array(&[10i64, 20, 12], l::Attr::None)?;                        // copy three i64 into an L vector
    assert_eq!(v.span::<i64>()?.iter().sum::<i64>(), 42);                       // span borrows the lanes as &[i64], zero copy
    Ok(())                                                                      // v drops, then ctx stops
}                                                                               // the sum was right
```

Compile directly against this repository's crate:

```sh
rustc -C opt-level=3 --edition=2021 --crate-name l --crate-type rlib \
  ffi/rust/l.rs -o libl.rlib                                                    # The SDK's crate, as a library
{ cat example.rs; printf '\nfn main() -> l::Result<()> { run() }\n'; } \
  > main.rs                                                                     # The example with a main function, which prints an error
rustc -C opt-level=3 --edition=2021 main.rs --extern l=libl.rlib \
  -L "native=$L_LIB_DIR" -l l -C "link-arg=-Wl,-rpath,$L_LIB_DIR" \
  -o example-rust                                                               # The program: it links libl and finds it again when it runs
./example-rust                                                                  # Run the example
```

### Run L inside the program

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

`Start::Embed` starts the interpreter in your process, and `Open::Host` connects
to it. No server is needed, but the library must be `libembedl`.

<!-- sdk-doc main: run().unwrap(); -->
```rust
fn run() -> l::Result<()> {                                                     // each call is l::Result; ? passes l::Error up
    let ctx = l::Ctx::start(l::Start::Embed(l::Embed::default()))?;             // L in this process, once
    let mut host = ctx.open(l::Open::Host)?;                                    // a connection to it
    let sum = host.eval("sum til 10")?;                                         // run L source
    println!("{}", sum.unbox::<i64>()?);                                        // prints 45
    Ok(())                                                                      // sum, host and ctx end, and L with them
}                                                                               // a second start in this process fails
```

Save it as `example.rs` and use the commands above, with `-l embedl` in place of
`-l l`. `Embed::default()` starts as many workers as the environment variable
`L_NW` says, else one for each physical core, at most 48. L's home folder is
`LHOME`, else `$HOME/l/`, else the working folder.

### Use Cargo

In a Cargo application, put the `run` function and the same `main`
entry point in `src/main.rs`. Run it with the desired provider.

```sh
export RUSTFLAGS="-C link-arg=-Wl,-rpath,$L_LIB_DIR"                            # Let the program find the library when it starts
L_PROVIDER=l cargo run --release                                                # The first program: libl is enough
L_PROVIDER=embedl cargo run --release                                           # The second one needs libembedl
```

## 4. Set up your editor

rust-analyzer shows the crate's documentation, completes names and reports
errors. It needs neither `L_PROVIDER` nor the library. It works when you open
the folder `ffi/rust`. If you open the whole repository, it doesn't find the
crate until you name it in the settings. For VS Code, put this into
`.vscode/settings.json` of the folder that you open:

```json
{ "rust-analyzer.linkedProjects": ["ffi/rust/Cargo.toml"] }
```

In other editors the setting is `linkedProjects`, in what the editor sends to
rust-analyzer when it starts it.
