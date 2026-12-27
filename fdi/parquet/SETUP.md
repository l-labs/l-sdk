# Set up the Parquet plugin

## Contents

- [Install it](#install-it)
- [First call](#first-call)
- [When something is wrong](#when-something-is-wrong)
- [Build it yourself](#build-it-yourself)

## Install it

Use Bash in a fresh directory. Download the L executable and the plugin's
archive from the same release, and save the executable as `l`. You can skip
the SDK archive.

| Platform | L executable ends in | Plugin |
|---|---|---|
| Linux x86-64, glibc 2.28 or newer | `-eval-lin-avx2`, or [the one for your processor](https://github.com/l-labs/l-sdk/blob/main/README.md#choose-your-setup) | `l-parquet-VERSION-lin-x86_64.tar.gz` |
| Apple silicon, macOS 13 or newer | `-eval-mac-arm64` | `l-parquet-VERSION-mac-arm64.tar.gz` |

Unpack the archive and go into its folder. It holds the library
`libl_parquet.so`, the files `pq.q` and `plan.q`, which define the functions
`.pq`, and `README.md`, `SETUP.md` (this page), `LICENSE`, `NOTICE` and
`examples/`. Keep the library
and the two `.q` files together: `pq.q` looks for the others in its own folder.

```sh
chmod u+x ./l                                                                   # Make L executable
tar -xzf l-parquet-*.tar.gz                                                     # One folder, nothing to build
cd l-parquet-*/                                                                 # pq.q and libl_parquet.so are here
```

If `tar` reports an error, delete the folder and unpack again: a library that is
cut short can stop L without a text.

## First call

Still in that folder, write a table, query the file and leave:

```sh
cat > first.q <<'Q'
\l pq.q
.pq.write[([]sym:`A`B`A;qty:1 2 3);`:demo.parquet];
show select sum qty by sym from .pq.read`:demo.parquet
exit 0
Q
../l first.q -q                                                                 # A has 4, B has 2
```

The [Parquet guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Parquet.md) goes on from here.

## When something is wrong

| What you see | Why, and what to do |
| --- | --- |
| `../l: Permission denied` | `chmod u+x ../l` |
| macOS refuses to start `l` | The browser marked it as a download: `xattr -d com.apple.quarantine ../l` |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | A release starts for 30 days: take a newer one |
| Exit status 4 and what the processor lacks | Take [the L executable for your processor](https://github.com/l-labs/l-sdk/blob/main/README.md#choose-your-setup) |
| An error that names `libl_parquet.so` | The library isn't beside `pq.q`, is cut short, or is for another platform or release. The reason behind the name can be about another file. Unpack the archive again, keep its files together, or set `L_PQ_LIB` to the library's full path before you start L |

## Build it yourself

Build it standalone with Cargo from the root of the
[LSDk repository](https://github.com/l-labs/l-sdk); it needs no L library at
build time. The [codecs](https://github.com/l-labs/l-sdk/blob/main/fdi/parquet/README.md#compression)
are built into it, so nothing has to be installed for them:

```sh
cargo build --release --locked --manifest-path fdi/parquet/Cargo.toml           # Build the plugin using the locked dependency versions
```

On macOS only, `2:` appends `.so`, so copy the dylib alongside the build:

```sh
# Use the macOS dynamic library as the source
cp fdi/parquet/target/release/libl_parquet.dylib \
   fdi/parquet/target/release/libl_parquet.so                                   # Give L the expected plugin suffix
```

To use this build, load `pq.q` from this folder with
`\l fdi/parquet/pq.q`: it finds the library in `target/release`. Each release
also ships the archive `l-parquet-VERSION-PLATFORM.tar.gz`, one folder with the
built library, `pq.q` and `plan.q`. Set `L_PQ_LIB=/path/to/libl_parquet.so` to
point L at a specific build.
