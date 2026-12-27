# Set up the SQL plugin

## Contents

- [Install it](#install-it)
- [First call](#first-call)
- [When something is wrong](#when-something-is-wrong)
- [Build it yourself](#build-it-yourself)

## Install it

Use Bash in a fresh directory. Download the L executable and the plugin's
archive from the same [release](https://github.com/l-labs/l-sdk/releases), and
save the executable as `l`.

| Platform | L executable ends in | Plugin |
|---|---|---|
| Linux x86-64, glibc 2.28 or newer | `-eval-lin-avx2`, or [the one for your processor](https://github.com/l-labs/l-sdk/blob/main/README.md#choose-your-setup) | `l-sql-VERSION-lin-x86_64.tar.gz` |
| Apple silicon, macOS 13 or newer | `-eval-mac-arm64` | `l-sql-VERSION-mac-arm64.tar.gz` |

Unpack the archive and go into its folder. `sql.q` and `libl_sql.so` lie
there side by side, with `README.md`, `SETUP.md` (this page), `LICENSE`, `NOTICE`,
`THIRD_PARTY.txt`, `probes.bt`, `probes.d` and `examples/`.
Keep them together: `sql.q` looks for the library in its own folder.

```sh
chmod u+x ./l                                                                   # Make L executable
tar -xzf l-sql-*.tar.gz                                                         # One folder, nothing to build
cd l-sql-*/                                                                     # sql.q and libl_sql.so are here
```

If `tar` reports an error, delete the folder and unpack again: a library that is
cut short can stop L without a text.

## First call

Still in that folder, query a table and leave:

```sh
cat > first.q <<'Q'
\l sql.q
t:([]sym:`A`B`A;qty:1 2 3)
show .sql.q[`pg;"SELECT sym, sum(qty) AS qty FROM t GROUP BY sym ORDER BY sym"]
exit 0
Q
../l first.q -q                                                                 # A has 4, B has 2
```

The [SQL guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/SQL.md) goes on from here.

## When something is wrong

| What you see | Why, and what to do |
| --- | --- |
| `../l: Permission denied` | `chmod u+x ../l` |
| macOS refuses to start `l` | The browser marked it as a download: `xattr -d com.apple.quarantine ../l` |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | A release starts for 30 days: take a newer one |
| Exit status 4 and what the processor lacks | Take [the L executable for your processor](https://github.com/l-labs/l-sdk/blob/main/README.md#choose-your-setup) |
| An error that names `libl_sql.so` | The library isn't beside `sql.q`, is cut short, or is for another platform or release. The reason behind the name can be about another file. Unpack the archive again, keep its files together, or set `L_SQL_LIB` to the library's full path before you start L |

## Build it yourself

The download holds the built library already: this is for work on the plugin
itself, in a checkout of the repository. Build with Cargo in `ffi/sql`, where
`rust-toolchain.toml` chooses the compiler, and copy the library beside
`sql.q`, where it is looked for. The first build needs the internet, prints
warnings and takes its time: 15 to 20 minutes with 8 threads. On Linux:

```sh
cd ffi/sql
cargo build --release --locked
cp target/release/libl_sql.so libl_sql.so
```

On macOS:

```sh
cd ffi/sql
cargo build --release --locked
cp target/release/libl_sql.dylib libl_sql.so
```

clang is needed; if yours has another name, set `CC` to it, for example `CC=clang-21`. `rust-toolchain.toml` names the version of Rust, and `rustup` fetches it.

After a change of a function, run the check of the [reference](README.md#reference-every-function):

```sh
python3 tests/functions.py --l /path/to/l --lib libl_sql.so
```
