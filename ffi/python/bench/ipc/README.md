# L SDK IPC benchmarks

Build the L executable, `libl`, and the PyO3 extension. The runner starts
a local L server, verifies the negotiated transport on that server, and
checks that the C, Rust and Python clients loaded the same library.
Compare the C and Rust results with Python's to see its overhead on the
same transport. The runner needs Python 3.10 or newer with NumPy, `clang` and
`rustc`; `--cc` and `--rustc` name others.

```sh
# Run the cross-language comparison
# Point at the SDK, server and shared library
# Select the client wheel
# Compare list and typed transfers and capture peak memory
python3 ffi/python/bench/ipc/run.py \
  --sdk-root "$PWD" --exe "$L_BIN" --lib "$L_LIB" \
  --python-wheel "$SDK_WHEEL" \
  --python-lists --python-typed-io --peak-rss \
  --runs 7 --iterations 3000 --bulk-iterations 37 --json ipc.json               # Set batch counts and save the measurements
```

Set `L_BIN` to the L executable, `L_LIB` to `libl` in the SDK's `lib/` and
`SDK_WHEEL` to the `l-client` wheel. `--python-module` takes a directory
holding the unpacked `l` package in place of a wheel. The benchmark records
the executable and library hashes, CPU affinity, all latency samples,
and the verified transport.

The bulk reply contains 262,144 irregular 64-bit integers. Every client
checks all returned lanes. Python's default arm returns typed
memoryviews. `--python-lists` adds an `l.to_py` arm with Python list input, and
`--python-typed-io` sends a contiguous typed memoryview. This reply arrives
stored (compressed), so all three clients decode its lanes with `read`;
`span` would refuse it with `L_COPY`.

For receive-only memory, add `--receive-only` and omit `--python-typed-io`.
The runner omits the bulk upload and never
builds its input vector. Peak RSS covers the entire client process,
including its interpreter and the validated result. On Linux, the runner
reads `VmHWM` from the client after exec because `getrusage` can retain
the benchmark runner's pre-exec peak. Startup, warm request latency, and
throughput are measured separately.

## Contents

- [First read and repeated scans](#first-read-and-repeated-scans)
- [Verify a 100-million-row table](#verify-a-100-million-row-table)
- [Matched results](#matched-results)
  - [Raw replies](#raw-replies)
- [Flat raw tables](#flat-raw-tables)
- [100 million rows](#100-million-rows)

## First read and repeated scans

Each trial starts a fresh server so every language pays the first export
cost. L announces readiness after building and checking the raw columns.
The JSON records this time separately. The SDK selects the local transport.

```sh
# Measure a server-generated table
# Use the same SDK and server binaries
# Load the wheel and generate shared-memory data on the server
python3 ffi/python/bench/ipc/run.py \
  --sdk-root "$PWD" --exe "$L_BIN" --lib "$L_LIB" \
  --python-wheel "$SDK_WHEEL" --transports shm --server-data \
  --table-mib 64 --runs 7 --bulk-iterations 21 --json table.json                # Record repeated reads of the 64 MiB table
```

Omit `--table-mib` to measure a vector. Use `--mapped` to require support
for mapped replies. Ineligible values can still use the ordinary ring.
The runner checks the sum of every lane against the expected integer sum.
Add the paired acquisition and scan times before computing the median.
Acquisition excludes connection setup.

For a client upload followed by reads, replace `--server-data` with
`--scan`. That workflow reports TCP seed time separately and reuses the
server across clients. It measures the first read on each connection,
including the first export only on the first client.

To exercise raw contiguous lanes, pass `--raw-fixture` to seed the
server with an uncompressed numeric vector through the C SDK, and
`--native-access span` to borrow the lanes in all three clients. For a 64 MiB test,
combine `--receive-only --raw-fixture --lanes 8388608` and pin the client
and server to the same NUMA node. On Linux, `--server-cpu` and
`--client-cpu` pin the two processes to the selected cores within the
runner's current affinity mask. Choose `--backend native` to run only
the C and Rust clients.

## Verify a 100-million-row table

Run this on a Linux host with enough free memory for 6.4 GB of payload,
temporary vectors and the server. Large frames need at least twice the
payload in physical RAM. Choose two available cores on the same NUMA node.

```sh
# Measure the larger table workload
# Identify the server and client library
# Use shared memory and generate the fixture in L
# Set the row count and pin each process to a core
python3 ffi/python/bench/ipc/run.py \
  --sdk-root "$PWD" --exe "$L_BIN" --lib "$L_LIB" \
  --python-wheel "$SDK_WHEEL" --transports shm --server-data \
  --table-rows 100000000 --server-cpu 8 --client-cpu 10 \
  --runs 2 --bulk-iterations 4 --bulk-warmup 1 --json table-100m.json           # Bound the large scans and save the report
```

The clients use automatic local selection. On a reply-time server each
mapped column span lies in its own Linux `l-reply` mapping created when
the reply is sent. Add `--require-mapped` to have the C scanner check, in
every client and after each scan, that each column lies in a separate one.
`--mapped` independently selects the strict shared-memory endpoint.

## Matched results

The figures in this section and the next ones are from Linux x86-64 and a `libl`
older than release 20261220-1. Neither the processor nor that version was
written down. So compare the languages in a row with each other, and measure
the times on your own machine with the commands above.

Seven interleaved runs with one `libl` (glibc 2.28) for all three clients
measured the medians below, with the server on CPU 8 and each client on CPU 10.
Each triple reports C, Rust, and Python in microseconds. The upload
column uses a typed Python input. The raw reply column lets the native
clients borrow their decoded lanes and measures receive only.

| Transport | Scalar eval | 2 MiB stored reply | 2 MiB raw reply | 2 MiB upload |
| --- | ---: | ---: | ---: | ---: |
| TCP | 37.18 / 37.17 / 38.15 | 415.20 / 420.06 / 443.22 | 769.82 / 771.43 / 820.62 | 854.79 / 858.99 / 885.07 |
| Unix socket | 13.20 / 13.15 / 14.44 | 224.89 / 233.48 / 235.68 | 401.33 / 404.45 / 452.26 | 469.30 / 476.29 / 500.44 |
| Shared memory | 7.85 / 7.83 / 8.41 | 135.34 / 135.11 / 137.07 | 143.31 / 143.43 / 189.43 | 270.73 / 270.55 / 299.21 |

For that raw shared-memory receive, peak RSS was 5.86 MiB in C,
6.24 MiB in Rust, and 18.36 MiB in Python including its interpreter.
Python owns its typed result independently of the connection.

### Raw replies

Seven Linux runs used the same installed `libl` in all three clients, with
the server on CPU 8 and each client on CPU 10. C and Rust borrowed spans
and Python returned read-only buffers.

| Raw reply | C p50 | Rust p50 | Python p50 | Python peak RSS |
| --- | ---: | ---: | ---: | ---: |
| 2 MiB over TCP | 771.53 µs | 772.11 µs | 775.06 µs | 18.02 MiB |
| 2 MiB over Unix socket | 404.75 µs | 426.01 µs | 401.42 µs | 17.91 MiB |
| 2 MiB over shared memory | 97.59 µs | 97.78 µs | 99.01 µs | 16.50 MiB |
| 64 MiB over shared memory | 6.711 ms | 6.697 ms | 6.701 ms | 78.50 MiB |

## Flat raw tables

Run the 8 MiB or 64 MiB receive-only workload with `--table-mib`.

```sh
for size in 8 64; do                                                            # Compare both table sizes
  # Run one measurement series per size
  # Use the selected SDK binaries
  # Select the wheel and shared-memory transport
  python3 ffi/python/bench/ipc/run.py \
    --sdk-root "$PWD" --exe "$L_BIN" --lib "$L_LIB" \
    --python-wheel "$SDK_WHEEL" --transports shm \
    --table-mib "$size" --runs 7 --bulk-iterations 31 --json "ipc-table-$size.json"  # Save separate results for each size
done                                                                            # Finish the comparison
```

The server stores eight distinct high-entropy int64 columns seeded over
TCP before timing. The smaller fixture has 131,075 rows and the larger
has 1,048,576 rows. C and Rust verify each lane and Python verifies the
SHA-256 of each column before timing. All three clients check the first
and last lane of each column during timed requests. Table mode records
peak RSS automatically and verifies the actual library and transport.
The clients borrow column lanes by default. Use
`--native-access read` to include copying them into each client's buffers or
`--backend native` to omit Python.

The shared-memory server can send a flat raw table in bounded windows
when each of its columns has an ordinary owned lane buffer. The receiver
can retain individual large aligned columns. The same C and Rust SDK
offers `field` to keep one column after releasing the table. The Python
benchmarks used the default typed result mapping and verified every lane.

## 100 million rows

Three interleaved repetitions over shared memory returned one 6.40 GB
table of eight `int64` columns. All clients checked every column against
its complete SHA-256. Timing excludes this verification.

| Client | Median receive time | Peak RSS |
| --- | ---: | ---: |
| C | 0.639 s | 6,112.35 MiB |
| Rust | 0.630 s | 6,112.39 MiB |
| Python | 0.634 s | 6,123.74 MiB |
