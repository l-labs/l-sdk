# Run L from Rust

Do [Set up](../../README.md#set-up) first and stay in its shell, at the LSDk
root. You need Rust 1.89 or newer with Cargo, and a C linker. The crate is
`l-native` in `ffi/rust`, and its library name is `l`. Its default `link`
feature reads `L_LIB_DIR` and `L_PROVIDER` at build time.
Without `L_LIB_DIR` it takes the folder `lib` beside the crate's own, if there is
one. If you unpack that folder only after a first build, run
`cargo clean -p l-native` once, or Cargo doesn't look again.

[Query a server](../../README.md#rust) runs the first client. To run the
others, change `client_01_connect` to a name in
[the Rust README](../../ffi/rust/README.md#examples), which also shows how
to write a plugin.

## Contents

- [Run L in this process](#run-l-in-this-process)
- [Trace the program](#trace-the-program)

## Run L in this process

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

This example needs only the SDK. Create a small Cargo project in the
temporary directory. Point its dependency at the checkout's Rust crate.
Your own program needs a run path: the last block sets it with `RUSTFLAGS`.

```sh
mkdir -p "$work/host/src"                                                       # Create the standalone project's source directory
cat > "$work/host/Cargo.toml" <<EOF                                             # Write the manifest with the checkout path expanded
[package]                                                                       # Describe the example application
name = "embed-demo"                                                             # Name the standalone executable
version = "0.1.0"                                                               # Set its local package version
edition = "2021"                                                                # Use Rust 2021 language rules

[dependencies]                                                                  # List the host's dependencies
l = { package = "l-native", path = "$PWD/ffi/rust" }                            # Import the checked-out SDK as l
EOF
cat > "$work/host/src/main.rs" <<'EOF'                                          # Write the program without shell expansion
fn main() -> l::Result<()> {                                                    // Propagate errors from the provider
    let ct = l::Ctx::start(l::Start::Embed(Default::default()))?;               // Start once on this thread
    let mut cn = ct.open(l::Open::Host)?;                                       // Evaluate in this process
    let v = cn.eval("sum til 10")?;                                             // Sum zero through nine
    let n = v.unbox::<i64>()?;                                                  // Read the long atom
    println!("{n}");                                                            // Print 45
    assert_eq!(n, 45);                                                          // Check the answer
    Ok(())                                                                      // Drop the value, connection and context in order
}                                                                               // Shutdown ends this interpreter
EOF
export RUSTFLAGS="-C link-arg=-Wl,-rpath,$L_LIB_DIR"                            # Record the runtime search directory
# Select libembedl and isolate the embedded build
L_PROVIDER=embedl CARGO_TARGET_DIR="$work/embedded" \
  cargo run --release --manifest-path "$work/host/Cargo.toml"                   # Compile and run the standalone host
```

Expect `45` and exit status zero. If the host connection is unsupported,
check that Cargo received `L_PROVIDER=embedl` and the default features
are enabled. Run a new process for a second embedded session.
The [C example](../../ffi/c/examples/02_embed.c) shows how the same
shared `libembedl` runs queries and accepts a table built by the host.

## Trace the program

L and its libraries have probes, so a tracer can show where a running program
spends its time, without a rebuild. The
[tracing guide](Tracing.md#l-inside-your-program) does it with a program like
this one, and [with a client](Tracing.md#a-c-rust-or-python-client).
