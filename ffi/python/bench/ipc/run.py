#!/usr/bin/env python3
"""Benchmark equivalent C, Rust, and Python calls using a single libl.

Use --transports shm --scan for a raw vector or add --table-mib 64 for
eight columns. The local endpoint can negotiate mapped replies automatically.
Use --mapped to require that capability. With --server-data, L builds and
checks raw int64 columns before announcing readiness. No upload is made.
Otherwise each server is seeded over TCP. The seed time sums array
construction, synchronous uploads, count checks, handle releases and table
assembly. Connection setup, fixture generation and checksumming are excluded
from that seed time. The first payload follows the
scalar startup and transport checks. Warm pairs use fresh replies after the
requested bulk warmups. Acquisition ends when every span or memoryview is
available, before lane access or release. A single C kernel times the first
full read of each reply, including page faults. Its unsigned sum is checked
against an independent formula or the TCP seed. Imports and pointer setup
are outside both timers.
The ordinary latency and throughput passes still run separately.

For a 6.4 GB automatic shared-memory test, use --table-rows 100000000
--server-data --transports shm --require-mapped. Each trial starts a new
server. The mapping check runs after each scan with all spans still live.
"""
import argparse                                                                 # benchmark options
from array import array                                                         # typed contiguous inputs
import hashlib                                                                  # names the exact binaries, and proves a column's content
import json                                                                     # exchange structured results
import math                                                                     # rounds the rank of a percentile up
import os                                                                       # server and clients are told by their environment what to do
from pathlib import Path                                                        # resolve fixture paths
import selectors                                                                # a read from a pipe that can time out
import shutil                                                                   # finds taskset
import socket                                                                   # finds a free port, and asks whether the server listens
import statistics                                                               # aggregate repeated measurements
import subprocess                                                               # the server and every client are processes of their own
import sys                                                                      # interpreter settings and arguments
import tempfile                                                                 # what is built or unpacked is gone after the run
import time                                                                     # deadlines, and the clock of a client's launch
from zipfile import ZipFile                                                     # a wheel is unpacked by hand: nothing gets installed
HERE = Path(__file__).resolve().parent                                          # directory containing this driver
NUMERIC_TRANS = {0: "tcp", 1: "uds", 2: "shm"}                                  # map the server tag to a transport label
OPERATIONS = {                                                                  # require all requested client operations
    "eval-scalar", "call-scalar", "eval-vector", "call-vector", "eval-bulk",    # scalar, small vector and bulk receive cases
    "call-bulk-in" }                                                            # bulk upload finishes the set
BOOT = b"BOOT\n"                                                                # launch clock stops at this exact marker
TABLE_FIELDS = "abcdefgh"                                                       # fixture order across all three clients
TABLE_ROWS = {8: 131075, 64: 1048576}                                           # row counts for the two table sizes
# sdk_ipc_vector — Generate deterministic long values from row positions.
# sdk_ipc_small — Keep a small reply for latency measurements.
# sdk_ipc_bulk — Size the bulk reply to the requested lane count.
# sdk_ipc_inc — Increment a scalar for named calls.
# sdk_ipc_return — Return the same small vector for each request.
# sdk_ipc_seed — Replace the bulk vector and acknowledge its length.
# sdk_ipc_tag — Return the negotiated transport index.
SERVER = """\
sdk_ipc_vector:{[n]i:til n;3000000000+(8191*((i*i) mod 65521))+(i mod 29)}
sdk_ipc_small:sdk_ipc_vector 128
sdk_ipc_bulk:sdk_ipc_vector LANES
sdk_ipc_inc:{x+1}
sdk_ipc_return:{[n]sdk_ipc_small}
sdk_ipc_seed:{[v]`sdk_ipc_bulk set v; count v}
sdk_ipc_tag:{"j"$`tcp`uds`shm?(.Q.hinfo .z.w)`t}
"""                                                                             # LANES is filled in by start_server
# sdk_ipc_columns — Collect uploaded columns in arrival order.
# sdk_ipc_add_column — Append one vector and acknowledge its length.
# sdk_ipc_finish_table — Assemble the table, clear staging and count rows.
SERVER_TABLE = """sdk_ipc_columns:()
sdk_ipc_add_column:{[v]sdk_ipc_columns::sdk_ipc_columns,enlist v;count v}
sdk_ipc_finish_table:{sdk_ipc_table::flip `a`b`c`d`e`f`g`h!sdk_ipc_columns;\
sdk_ipc_columns::();count sdk_ipc_table}
"""                                                                             # appended to SERVER for a table that is uploaded
def server_script(rows, table):                                                 # build the raw fixture inside the server
    # The odd multiplier and j*(2*j+1) permute 64-bit words. Each column
    # gets a disjoint range of j, even at the largest supported row count.
    # sdk_words — Generate long words from the column seed and row index.
    # sdk_ipc_small — Prepare a small reply for warmup calls.
    # sdk_ipc_tag — Identify the negotiated transport by its index.
    script = """\
sdk_words:{[n;c]j:(1+c*STRIDE)+til n;6364136223846793005*j*1+2*j}
sdk_ipc_small:sdk_words[128;0]
sdk_ipc_tag:{"j"$`tcp`uds`shm?(.Q.hinfo .z.w)`t}
"""                                                                             # STRIDE is filled in below, by server_stride
    if table:                                                                   # create one vector per field
        # Build eight columns from distinct seed ranges.
        # Require the requested rows and long lanes in every column.
        # Reject any compressed column before timing.
        script += f"""\
sdk_ipc_table:flip `a`b`c`d`e`f`g`h!sdk_words[{rows};]each til 8
if[not ({rows}=count sdk_ipc_table)&all \
7h=type each value flip sdk_ipc_table;'`sdk_type]
if[any first each value -17!`sdk_ipc_table;'`sdk_compressed]
"""                                                                             # a script that fails prints no port, so the start fails
    else:                                                                       # build a single raw vector
        # Build one raw column from the first seed range.
        # Check the requested length and long lane type.
        # Reject a compressed vector before timing.
        script += f"""sdk_ipc_bulk:sdk_words[{rows};0]
if[({rows}<>count sdk_ipc_bulk)|7h<>type sdk_ipc_bulk;'`sdk_type]
if[first -17!`sdk_ipc_bulk;'`sdk_compressed]
"""                                                                             # both checks run before the port is announced
    return (script.replace("STRIDE", str(server_stride(rows)))                  # use disjoint ranges for the columns
        + '-1"SDK_RAW_I64 ",string system"p"\n')                                # announce the chosen port after verification
def server_stride(rows):                                                        # choose the spacing between column seeds
    return 1 << (24 if rows <= 1 << 24 else 27)                                 # allow a wider range for large tables
def server_word(row, column, rows):                                             # reproduce a server lane independently
    j = row + 1 + column * server_stride(rows)                                  # shift each column into its own range
    return (6364136223846793005 * (2 * j * j + j)) & ((1 << 64) - 1)            # keep exactly the low 64 bits
def server_sums(rows, columns):                                                 # derive expected sums without materializing the table
    # Sum 2*j^2 + j in closed form, independently of the lane generators.
    def prefix(n):                                                              # sum the polynomial through row n
        return n * (n + 1) * (4 * n + 5) // 6                                   # closed form for the prefix
    offsets = (c * server_stride(rows) for c in range(columns))                 # compute the start of each column
    return ([((prefix(j + rows) - prefix(j)) * 6364136223846793005) & ((        # subtract the two prefix sums
        1 << 64) - 1) for j in offsets])                                        # reduce each sum modulo the word size
def table_word(row, column):                                                    # derive the TCP seed for a table lane
    mask = (1 << 64) - 1                                                        # unsigned word mask
    word = (row + (column + 1) * 0x9e3779b97f4a7c15) & mask                     # separate equal rows in different columns
    word = ((word ^ (word >> 30)) * 0xbf58476d1ce4e5b9) & mask                  # mix the high bits into the product
    word = ((word ^ (word >> 27)) * 0x94d049bb133111eb) & mask                  # mix the intermediate word again
    return word ^ (word >> 31)                                                  # finish with a logical shift
def table_fixture(rows, server_data):                                           # derive expected hashes and endpoint values
    def i64(word):                                                              # interpret an unsigned word as a signed long
        return word - (1 << 64) if word >= (1 << 63) else word                  # restore negative two's complement values
    result = {}                                                                 # collect verification data by column
    for column, name in enumerate(TABLE_FIELDS):                                # keep the fixture field order
        if server_data:                                                         # avoid rebuilding the server generated data
            # The common native scanner checks every column against server_sums.
            # Avoid generating a second copy of a multi-GB table in Python.
            result[name] = [None, i64(server_word(0, column, rows)),            # omit the hash and keep the first word
                            i64(server_word(rows - 1, column, rows))]           # also check the last row
            continue                                                            # skip the TCP fixture hash
        sha = hashlib.sha256()                                                  # hash the seeded column incrementally
        for start in range(0, rows, 16384):                                     # bound memory to a block of words
            stop = min(start + 16384, rows)                                     # clip the last block
            sha.update(array("Q", (table_word(row, column) for row in range(    # hash native unsigned words
                start, stop))))                                                 # cover this block only
        result[name] = ([sha.hexdigest(), i64(table_word(0, column)),           # retain the digest and signed endpoints
            i64(table_word(rows - 1, column))])                                 # include the last word
    return result                                                               # return checks in field order
def load_average():                                                             # sample host load when available
    try:                                                                        # support systems without load averages
        return os.getloadavg()                                                  # collect all three load intervals
    except OSError:                                                             # allow an unavailable reading
        return None                                                             # mark the sample absent
def environment():                                                              # isolate child loader and transport settings
    env = dict(os.environ)                                                      # avoid modifying the parent process
    for key in ("LD_PRELOAD", "DYLD_INSERT_LIBRARIES", "DYLD_LIBRARY_PATH",     # clear injected libraries
        "LD_LIBRARY_PATH", "PYTHONHOME", "PYTHONPATH",                          # reset library and Python search paths
        "L_IPC_BENCH_SCANNER", "L_IPC_BENCH_MAPPED", "L_IPC_BENCH_SERVER_DATA", # remove inherited benchmark options
    ):                                                                          # what is left of the caller's settings reaches server and clients
        env.pop(key, None)                                                      # ignore absent settings
    env.update(L_UDS="1", L_RING="0", L_RDMA="0")                               # enable local sockets and reset other transports
    return env                                                                  # return the clean child environment
def checked(command, base, env):                                                # fail immediately on a compiler error
    p = (subprocess.run(command, cwd=base, env=env, timeout=180,                # run from the selected build directory
        capture_output=True, text=True))                                        # capture diagnostics as text
    if p.returncode: raise RuntimeError(f"{command}\n{p.stdout}\n{p.stderr}")   # nonzero means no usable client
def compile_clients(a, temp, env):                                              # build both clients with matching options
    c_client = temp / "bench-c"                                                 # put binaries in the trial directory
    ld = [f"-Wl,-rpath,{a.lib.parent}"]                                         # find the specified provider at run time
    c_flags = ["-DL_BENCH_MAPPED"] if a.mapped else []                          # configure C mapping requests
    rust_flags = ["--cfg", "bench_mapped"] if a.mapped else []                  # select the same Rust endpoint
    if a.mapped:                                                                # explicit mapping requested
        env["L_IPC_BENCH_MAPPED"] = "1"                                         # tell Python to request mappings too
    if a.server_data:                                                           # use server generated raw data
        env["L_IPC_BENCH_SERVER_DATA"] = "1"                                    # select the matching Python generator
        c_flags.append(f"-DL_BENCH_SERVER_DATA={server_stride(a.lanes)}")       # pass the exact column stride to C
        rust_flags.extend(["--cfg", "bench_server_data"])                       # switch Rust to the server generator
        if server_stride(a.lanes) == 1 << 27:                                   # distinguish very wide inputs
            rust_flags.extend(["--cfg", "bench_wide_table"])                    # use the same wider stride in Rust
    if a.require_mapped:                                                        # require evidence of shared storage
        c_flags.append("-DL_BENCH_REQUIRE_MAPPED")                              # enable the C mapping checks
    if a.scan:                                                                  # all arms share one scan kernel
        mac = sys.platform == "darwin"                                          # select the platform linker convention
        scanner = str(temp / ("scan.dylib" if mac else "scan.so"))              # give the scanner its native suffix
        checked([a.cc, "-std=c99", "-O3", "-fPIC", "-dynamiclib" if mac else    # build position independent optimized C
            "-shared",                                                          # ELF shared object flag
                 "-DL_BENCH_SCANNER", *c_flags, str(HERE / "bench.c"), "-o",    # select only the scanning code
                 scanner], temp, env)                                           # write the shared kernel into scratch
        env["L_IPC_BENCH_SCANNER"] = scanner                                    # give Python its absolute path
        c_flags.append("-DL_BENCH_SCAN")                                        # enable the C scan path
        ld.append(scanner)                                                      # link the identical scanner
        rust_flags.extend(["--cfg", "bench_scan", "-C", f"link-arg={scanner}"]) # pass the scan flag and library to Rust
    if sys.platform.startswith("linux"):                                        # Linux needs the loader API
        ld.append("-ldl")                                                       # resolve dynamic loader calls
    checked([a.cc, "-std=c99", "-O3", "-Wall", "-Wextra", "-Werror", *c_flags,  # compile with strict C diagnostics
         "-I", str(a.include), str(HERE / "bench.c"), str(a.lib), *ld, "-o",    # use the supplied headers and library
         str(c_client)], temp, env,)                                            # name the C executable
    rlib = temp / "libl_sdk.rlib"                                               # keep the Rust binding local to this trial
    checked(                                                                    # compile the binding separately
        [a.rustc, "--edition=2021", "--crate-name", "l", "--crate-type=rlib",   # expose it under its SDK crate name
         "-Copt-level=3", str(a.rust_sdk), "-o", str(rlib)], temp, env,)        # optimize the requested SDK source
    rust = temp / "bench-rust"                                                  # reserve the Rust executable path
    checked(                                                                    # link the client after the SDK
        [a.rustc, "--edition=2021", "-Copt-level=3", "--extern", f"l={rlib}",   # use this trial's binding
        *rust_flags, "-C", f"link-arg={a.lib}", "-C", f"link-arg={ld[0]}",      # apply the selected transport and scan flags
         str(HERE / "bench.rs"), "-o", str(rust)], temp, env,)                  # emit the Rust benchmark
    return {"C": [str(c_client)], "Rust": [str(rust)]}                          # return both command vectors
def pin(cpu, command):                                                          # apply affinity only when requested
    return command if cpu is None else ["taskset", "-c", str(cpu), *command]    # taskset runs before the client or server
def start_server(a, temp, parent_env, lane):                                    # create a fresh interpreter for this trial
    script = temp / "server.q"                                                  # per trial L setup script
    if a.server_data:                                                           # server constructs its own data
        port = "0W"                                                             # let L allocate a port
        script.write_text(server_script(a.lanes, a.table_rows))                 # prepare the table or vector before readiness
    else:                                                                       # TCP seed or ordinary case
        with socket.socket() as reservation:                                    # reserve a local service number briefly
            reservation.bind(("127.0.0.1", 0))                                  # ask the OS for an unused port
            port = reservation.getsockname()[1]                                 # read the assigned number
        lanes = 128 if a.raw_fixture or a.table_mib else a.lanes                # keep the bootstrap vector small before upload
        script.write_text(SERVER.replace("LANES", str(lanes)) + (SERVER_TABLE   # substitute the generator length
            if a.table_mib else ""))                                            # include table assembly only when needed
    env = {**parent_env, "L_RING": "20" if lane == "shm" else "0"}              # enable the ring only for shared memory
    log = temp / "server.log"                                                   # capture startup and runtime diagnostics
    start = time.perf_counter_ns()                                              # start the readiness clock
    with log.open("wb") as output:                                              # send server output to a fresh log
        server = subprocess.Popen(                                              # launch the requested interpreter
            pin(a.server_cpu, [str(a.exe), str(script), "-q", "-p",             # apply optional server affinity
            f"127.0.0.1:{port}", "-s", str(a.server_workers)]),                 # listen on loopback
            cwd=temp, env=env, stdin=subprocess.PIPE, stdout=output,            # keep stdin open for the session
            stderr=output, start_new_session=True,)                             # merge errors into the trial log
    deadline = time.monotonic() + (120 if a.server_data else 15)                # allow more startup time for in process generation
    while time.monotonic() < deadline and server.poll() is None:                # wait only while the child is running
        if a.server_data:                                                       # require the server verification marker
            # A listening port alone does not guarantee the script has finished.
            for line in log.read_bytes().splitlines(keepends=True):             # read only complete lines as markers
                if line.startswith(b"SDK_RAW_I64 ") and line.endswith(b"\n"):   # ignore a partial or unrelated record
                    return (server, int(line.split()[1]),                       # take the service number from L
                        time.perf_counter_ns() - start)                         # include data generation in readiness time
            time.sleep(0.001)                                                   # allow time for the next log write
            continue                                                            # check the deadline again
        try:                                                                    # probe an externally seeded server
            with socket.create_connection(("127.0.0.1", port), timeout=0.2):    # wait for the socket to accept a connection
                return server, port, time.perf_counter_ns() - start             # return the live process and startup duration
        except OSError:                                                         # listener still starting
            time.sleep(0.01)                                                    # pause before retrying
    stop_server(server)                                                         # reap an unsuccessful server
    raise RuntimeError(                                                         # report why startup failed
        f"test server did not start\n{log.read_text(errors='replace')}")        # include its log even with malformed text
def stop_server(server):                                                        # stop the child and close its pipes
    if server.poll() is None:                                                   # avoid signaling an exited process
        server.terminate()                                                      # request orderly termination
    try:                                                                        # allow a bounded shutdown
        server.communicate(timeout=5)                                           # drain remaining output
    except subprocess.TimeoutExpired:                                           # escalate only after the grace period
        server.kill()                                                           # stop an unresponsive server
        server.communicate(timeout=5)                                           # reap it and close its pipes
def run_client(command, temp, env):                                             # measure client launch separately
    begin = time.perf_counter_ns()                                              # start before creating the process
    with subprocess.Popen(command, cwd=temp, env=env, stdout=subprocess.PIPE,   # isolate this run in the trial directory
        stderr=subprocess.PIPE, bufsize=0,) as proc:                            # read unbuffered output for the launch marker
        with selectors.DefaultSelector() as selector:                           # watch for the initial client message
            selector.register(proc.stdout, selectors.EVENT_READ)                # wake on stdout readiness
            marker = b""                                                        # accumulate a split marker
            deadline = time.monotonic() + 30                                    # limit the handshake to thirty seconds
            while len(marker) < len(BOOT):                                      # read exactly the startup prefix
                if not selector.select(max(0, deadline - time.monotonic())):    # wait only for the remaining budget
                    break                                                       # handle timeout below
                data = os.read(proc.stdout.fileno(), len(BOOT) - len(marker))   # leave timing records in the pipe
                if not data: break                                              # EOF before a complete marker
                marker += data                                                  # append the new bytes
        launch = time.perf_counter_ns() - begin                                 # exclude subsequent measurements from launch time
        try:                                                                    # bound the rest of the client run
            if marker != BOOT:                                                  # refuse a missing or corrupt marker
                proc.kill()                                                     # terminate the invalid client
                output, errors = proc.communicate(timeout=5)                    # collect startup diagnostics
                raise RuntimeError(f"client did not send startup marker: "      # identify the protocol violation
                    f"{marker + output!r}\n{errors!r}")                         # include the marker and both output streams
            output, errors = proc.communicate(timeout=240)                      # allow time for the measured passes
        except subprocess.TimeoutExpired:                                       # bound a stalled workload
            proc.kill()                                                         # stop the timed out client
            output, errors = proc.communicate()                                 # drain its pipes after termination
            raise RuntimeError(                                                 # surface the most recent output
                f"client timed out\n{output[-3000:]!r}\n{errors!r}") from None  # retain a bounded diagnostic tail
        return proc.returncode, output.decode(), errors.decode(), launch        # return status, decoded logs and launch time
def parse_client(stdout, expected, lib, allow_absent,                           # validate the client protocol and provider
    operations=OPERATIONS, checksum=None, sums=None, mapped_columns=0, scans=0):# restrict results to the requested workloads
    pairs = []                                                                  # acquisition and scan times
    mappings = []                                                               # per sample reply inodes
    checks = 0                                                                  # number of verified column sets
    opened = None                                                               # loaded shared library
    startup = None                                                              # durations through the first request
    teardown = None                                                             # connection close time
    peak_rss = None                                                             # optional resident high water mark
    observed = None                                                             # actual negotiated transport
    rows = {}                                                                   # accepted operations by name
    last = None                                                                 # operation awaiting latency data
    for line in stdout.splitlines():                                            # process each protocol record
        key, _, rest = line.partition(" ")                                      # separate the label from its payload
        if key == "LIB":                                                        # native client provenance
            opened = Path(rest).resolve()                                       # normalize the library path
        elif key == "TRANSPORT":                                                # server reported transport
            observed = NUMERIC_TRANS.get(int(rest), f"unknown({rest})")         # preserve unknown numeric tags
        elif key == "START":                                                    # startup phase measurements
            startup = list(map(int, rest.split()))                              # retain integer nanoseconds
        elif key == "CLOSE":                                                    # teardown record
            teardown = int(rest)                                                # capture the close duration
        elif key == "PEAK_RSS":                                                 # optional process high water
            peak_rss = int(rest)                                                # keep bytes until display
        elif key == "MAPPED":                                                   # mapping identity record
            inodes = list(map(int, rest.split()))                               # one inode per column
            if (len(inodes) != mapped_columns or len(set(inodes)) !=            # require the expected number of distinct files
                mapped_columns or 0 in inodes):                                 # zero cannot identify a reply mapping
                raise RuntimeError(                                             # refuse incomplete evidence
                    f"expected {mapped_columns} distinct reply mappings, got "  # state the number of expected mappings
                    f"{inodes}")                                                # include the observed inode list
            mappings.append(inodes)                                             # save the verified mapping set
        elif key == "COLUMNS":                                                  # server generator checksums
            if list(map(int, rest.split())) != sums:                            # compare each sum in column order
                raise RuntimeError(f"column sums {rest} differ from {sums}")    # print both sides of the mismatch
            checks += 1                                                         # count this verified scan
        elif key == "PAYLOAD":                                                  # paired timing and checksum
            acquire, scan, actual = map(int, rest.split())                      # separate acquisition from first touch
            if actual != checksum:                                              # validate before retaining timings
                raise RuntimeError(                                             # reject a corrupted reply
                    f"payload checksum {actual} differs from expected "         # show the unsigned sum received
                    f"{checksum}")                                              # include its expected value
            pairs.append((acquire, scan))                                       # retain the two clocks separately
        elif key == "CASE":                                                     # operation throughput record
            last, count, total = rest.split()                                   # extract label, sample count and total time
            if last not in operations or last in rows:                          # require a requested and unique name
                raise RuntimeError(f"unexpected operation {last}")              # reject extra or duplicated workloads
            rows[last] = {"count": int(count), "throughput_ns": int(total)}     # start the record for this operation
        elif key == "LATENCY":                                                  # per request samples follow CASE
            if last is None:                                                    # require a preceding case
                raise RuntimeError("returned latency without an operation")     # reject an orphan sample list
            values = list(map(int, rest.split()))                               # parse all elapsed nanoseconds
            if len(values) != rows[last]["count"]:                              # match latency and throughput counts
                raise RuntimeError(                                             # reject a partial list
                    f"incomplete latency measurements for {last}")              # identify the incomplete case
            rows[last]["latency_ns"] = values                                   # attach observations to their case
            last = None                                                         # consume each latency record once
        else:                                                                   # unknown protocol record
            raise RuntimeError(f"unexpected client output {line!r}")            # report the unrecognized line
    if opened != lib:                                                           # every client must load the exact shared library
        raise RuntimeError(f"client loaded {opened}, expected {lib}")           # identify the unexpected provider
    if observed != expected:                                                    # detect transport fallback
        if not allow_absent or observed is None:                                # allow only an explicitly optional alternative
            raise RuntimeError(f"requested {expected}, negotiated {observed}")  # explain the negotiation mismatch
        return {"observed": observed, "supported": False}                       # exclude unsupported runs from timing
    if (startup is None or len(startup) != 4 or teardown is None or set(        # require all startup and teardown fields
        rows) != operations or last is not None):                               # all operations must have matching samples
        raise RuntimeError(f"incomplete client output\n{stdout[-6000:]}")       # include the final protocol records
    if checksum is not None:                                                    # scan runs carry a checksum
        operation, = rows.values()                                              # require exactly one measured workload
        if len(pairs) != operation["count"] + 1:                                # one extra pair covers the initial read
            raise RuntimeError("incomplete acquisition and scan samples")       # refuse missing first touch timings
        operation["first_acquire_ns"], operation["first_scan_ns"] = pairs[0]    # keep first use separate
        operation["acquire_ns"], operation["scan_ns"] = (map(list,              # split the warm samples by phase
            zip(*pairs[1:])))                                                   # transpose all subsequent pairs
        operation["checksum_u64"] = str(checksum)                               # retain every bit in JSON
        if sums is not None:                                                    # some fixtures also provide column sums
            if checks != scans:                                                 # require a record for every scan
                raise RuntimeError("incomplete per-column checksums")           # reject partial verification
            operation["column_sums_u64"] = list(map(str, sums))                 # preserve unsigned sums as decimal strings
        if mapped_columns:                                                      # enforce mapped reply checks
            if len(mappings) != scans:                                          # require one mapping record per scan
                raise RuntimeError("incomplete mapping checks")                 # reject missing mapping evidence
            operation["mapped_inodes"] = mappings                               # include the inode observations
    return { "observed": observed, "supported": True, "startup_ns": startup,    # record the transport and setup times
        "library": str(opened),                                                 # keep provider provenance
        "peak_rss_bytes": peak_rss,                                             # optional peak memory in bytes
        "teardown_ns": teardown, "operations": rows, }                          # include close and operation timings
def quantile(values, p):                                                        # select a nearest rank percentile
    return sorted(values)[math.ceil(len(values) * p) - 1]                       # translate the one based rank to an index
def report_scans(results):                                                      # report first and repeated payload costs
    print(                                                                      # start the scan table
        "| Transport | Client | Phase | First µs | Warm p50 µs | Warm p95 µs |")# show both phases in microseconds
    print("| --- | --- | --- | ---: | ---: | ---: |")                           # right align timings
    for key, trials in results.items():                                         # compare each transport and client
        if not trials[0]["supported"]: continue                                 # unsupported runs have no scan samples
        transport, client = key.split("/", 1)                                   # recover the two labels
        runs = [next(iter(trial["operations"].values())) for trial in trials]   # one operation per scan trial
        for phase in ("acquire", "scan"):                                       # report acquisition and scanning separately
            first = statistics.median(run[f"first_{phase}_ns"] for run in runs) # median first use across launches
            samples = [ns for run in runs for ns in run[f"{phase}_ns"]]         # pool the subsequent samples
            print(f"| {transport} | {client} | {phase} | {first / 1000:.3f} | " # convert the initial median to microseconds
                  f"{statistics.median(samples) / 1000:.3f} | "                 # warm median
                  f"{quantile(samples, .95) / 1000:.3f} |")                     # warm upper tail
    print()                                                                     # Markdown ends a table at a blank line
def report(results, bulk_bytes):                                                # summarize throughput and latency
    print("| Transport | Client | Operation | p50 µs | p95 µs | req/s | MiB/s |"# start the operation table
        )                                                                       # MiB/s is for bulk rows and tables; the others show a dash
    print("| --- | --- | --- | ---: | ---: | ---: | ---: |")                    # align numeric columns
    for key, trials in results.items():                                         # one group per client and transport
        transport, client = key.split("/", 1)                                   # the key is made as transport/client in main
        if not trials[0]["supported"]:                                          # show unavailable cases explicitly
            print(f"| {transport} | {client} | negotiated "                     # the server saw another transport
                f"{trials[0]['observed']} | — | — | — | — |")                   # so there are no timings
            continue                                                            # skip missing results
        for op in sorted(trials[0]["operations"]):                              # keep output order stable
            runs = [trial["operations"][op] for trial in trials]                # group repeated trials by operation
            samples = [ns for run in runs for ns in run["latency_ns"]]          # pool individual request latencies
            rate = (statistics.median(run["count"] * 1e9 / run["throughput_ns"] # compute requests per second for each batch
                for run in runs))                                               # take the median of batch rates
            bulk = (f"{rate * bulk_bytes / (1 << 20):.1f}" if "bulk" in op      # convert bulk rates to MiB per second
                or op == "eval-table" else "—")                                 # a table is bulk too, though its name does not say so
            print(f"| {transport} | {client} | {op} | "                         # label the operation
                f"{statistics.median(samples)/1000:.3f} | "                     # median request time in microseconds
                f"{quantile(samples,.95)/1000:.3f} | {rate:.0f} | {bulk} |")    # show tail latency and throughput
    print()                                                                     # the blank line that Markdown wants before the next table
    print("| Transport | Client | Launch µs | Import µs | Context µs |"         # launch through context creation
        " Ready µs | First eval µs | Close µs |")                               # connection through close
    print("| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |")            # align the phase columns
    for key, trials in results.items():                                         # one row per supported client
        if not trials[0]["supported"]: continue                                 # omit unsupported transports
        transport, client = key.split("/", 1)                                   # both names are printed as columns
        cols = ([statistics.median(ns) for ns in zip(*(r["startup_ns"] for r in # zip turns the trials' phases into one row for each phase
            trials))])                                                          # combine all trials of this client
        cols.insert(0, statistics.median(r["launch_ns"] for r in trials))       # prepend process launch
        cols.append(statistics.median(r["teardown_ns"] for r in trials))        # last, as the header has it
        display = " | ".join(f"{ns / 1000:.3f}" for ns in cols)                 # nanoseconds as microseconds
        print(f"| {transport} | {client} | {display} |")                        # print a complete startup row
    rss = [(key, statistics.median(r["peak_rss_bytes"] for r in trials))        # take the median peak across runs
        for key, trials in results.items()                                      # retain the client and transport key
        if trials[0].get("peak_rss_bytes") is not None]                         # exclude clients without RSS data
    if rss:                                                                     # omit the table when no measurements exist
        print()                                                                 # the third table is one that only some runs have
        print("| Transport | Client | Median process peak RSS (MiB) |")         # label the high water metric
        print("| --- | --- | ---: |")                                           # align the memory column
        for key, peak in rss:                                                   # one row for each kind of client and transport
            transport, client = key.split("/", 1)                               # restore transport and client labels
            print(f"| {transport} | {client} | {peak / (1 << 20):.2f} |")       # convert peak bytes to MiB
def digest(path):                                                               # fingerprint a benchmark artifact
    result = hashlib.sha256()                                                   # fixed, so that hashes from two runs can be compared
    with path.open("rb") as src:                                                # read the original bytes
        for block in iter(lambda: src.read(1 << 20), b""):                      # limit memory to MiB blocks
            result.update(block)                                                # extend the digest in order
    return result.hexdigest()                                                   # report a stable printable identifier
def module_directory(directory, wheel, temporary):                              # choose an import root for Python
    if wheel is None: return directory.resolve(strict=True)                     # use an existing module tree when supplied
    with ZipFile(wheel.resolve(strict=True)) as archive:                        # otherwise open the selected wheel
        archive.extractall(temporary)                                           # stage its contents under scratch
    return temporary                                                            # return the isolated import path
def main():                                                                     # configure the comparison driver
    parser = argparse.ArgumentParser(description=__doc__)                       # the text at the top of this file is the help
    parser.add_argument("--sdk-root", type=Path, required=True)                 # the unpacked release, or this repository
    parser.add_argument("--exe", type=Path, required=True)                      # the server under test
    parser.add_argument("--lib", type=Path, required=True)                      # the provider that all clients load
    pyg = parser.add_mutually_exclusive_group()                                 # the two ways to name the extension exclude each other
    pyg.add_argument("--python-module", type=Path)                              # a folder that holds the l package
    pyg.add_argument("--python-wheel", type=Path)                               # unpacked into the scratch folder for the run
    parser.add_argument("--python", type=Path, default=Path(sys.executable))    # 3.10 or later: the wheel fits all of them
    parser.add_argument("--backend", choices=("native", "public"),              # public adds the Python clients to C and Rust
        default="public")                                                       # native needs no wheel
    parser.add_argument("--native-access", choices=("span", "read"),            # the C and Rust clients' way to read lanes
        help="default is span for tables, read for vectors")                    # Python follows it too
    parser.add_argument("--raw-fixture", action="store_true",                   # for replies that carry no compressed lanes
        help="seed the server with a raw long vector over TCP before timing",)  # the upload counts as the seed's time, not the client's
    table_size = parser.add_mutually_exclusive_group()                          # presets, or any size with server data
    table_size.add_argument("--table-mib", choices=TABLE_ROWS, type=int,        # the presets are the keys of TABLE_ROWS
        help="receive an 8 or 64 MiB table of eight distinct raw int64 columns" # distinct, so that a mixed-up column is noticed
        " instead of vectors",)                                                 # the scalar and vector cells are left out
    table_size.add_argument("--table-rows", type=int,                           # between 128 and 2^27, checked below
                            help="number of rows in eight --server-data int64"  # too much for an upload
                            " columns")                                         # so L makes the data itself
    parser.add_argument("--python-lists", action="store_true",                  # what a program without numpy would do
        help="add an SDK arm that converts results with l.to_py and sends"      # a third Python arm, beside the typed one
        " Python lists",)                                                       # shows what the conversion costs
    parser.add_argument("--python-typed-io", action="store_true",               # the fastest upload that Python has
        help="add a Python SDK arm with a typed upload argument and typed"      # the source is a memoryview of longs
        " numeric results",)                                                    # and the replies come as in the buffer arm
    parser.add_argument("--cc", default=os.environ.get("CC", "clang"))          # CC as for make
    parser.add_argument("--rustc", default=os.environ.get("RUSTC", "rustc"))    # RUSTC as for cargo
    parser.add_argument("--transports", choices=("tcp", "uds", "shm"),          # each gets a server of its own
        nargs="+", default=("tcp", "uds", "shm"))                               # all three, one after the other
    parser.add_argument("--allow-missing-shm", action="store_true")             # a machine without it then gives a row, not a failure
    parser.add_argument("--mapped", action="store_true",                        # without it L chooses, and may fall back
                        help="select the explicit Linux mapped endpoint for"    # L_SHM, which fails where mapping cannot be had
                        " the shm arm")                                         # the other transports stay as they are
    parser.add_argument("--require-mapped", action="store_true",                # Linux only: it reads /proc/self/maps
                        help="verify every scanned span uses a distinct Linux"  # one file for each column
                        " reply memfd")                                         # a copy through the ring has none, and fails
    parser.add_argument("--scan", action="store_true",                          # the lanes are read by the same C code in each client
                        help="time TCP seeding, acquisition and full scans of"  # the two times are printed side by side
                        " fresh raw replies")                                   # a lane read twice would come from the cache
    parser.add_argument("--server-data", action="store_true",                   # for tables that no upload could carry
                        help="build raw int64 data in L at startup, skip"       # every trial gets a server that has just made it
                        " upload and enable --scan")                            # no seeder runs, and the sums come from a formula
    parser.add_argument("--peak-rss", action="store_true",                      # a table turns it on by itself
        help="record client process peak RSS")                                  # a reply that is copied shows here
    parser.add_argument("--receive-only", action="store_true",                  # the client then stays small, for memory figures
        help="measure only the bulk vector result without allocating a"         # the one cell that remains is eval-bulk
        " client-side input vector",)                                           # a copy of the vector would hide in the peak
    parser.add_argument("--runs", type=int, default=5)                          # rounds over all clients, each with a new process
    parser.add_argument("--iterations", type=int, default=2000)                 # calls in each of the four small cells
    parser.add_argument("--warmup", type=int, default=200)                      # untimed calls before them
    parser.add_argument("--bulk-iterations", type=int, default=21)              # for the large replies and the upload
    parser.add_argument("--bulk-warmup", type=int, default=3)                   # enough to bring the buffers to their full size
    parser.add_argument("--lanes", type=int,                                    # the same count goes to the server and the clients
        help="vector lanes, default 262144")                                    # 2 MiB of longs; None shows that no size was asked for
    parser.add_argument("--server-workers", type=int, default=1)                # the -s of L, the same in every trial
    parser.add_argument("--server-cpu", type=int,                               # for figures that can be compared between runs
        help="pin the Linux server to one CPU")                                 # on macOS there is no such call
    parser.add_argument("--client-cpu", type=int,                               # better another core than the server's
        help="pin each Linux client to one CPU")                                # the seeder is pinned as well
    parser.add_argument("--json", type=Path)                                    # all samples, for a comparison made later
    a = parser.parse_args()                                                     # what one option forbids another is checked below
    if a.table_rows is not None:                                                # custom table length requested
        if not a.server_data or not 128 <= a.table_rows <= 1 << 27:             # enforce the server generator's disjoint ranges
            parser.error(                                                       # reject unsupported table sizes
                "--table-rows requires --server-data and 128 to 134217728 rows")# state the legal interval
    elif a.table_mib:                                                           # use a preset table size
        a.table_rows = TABLE_ROWS[a.table_mib]                                  # look up its exact lane count
    if a.require_mapped:                                                        # verify physical reply mappings
        if (not sys.platform.startswith("linux") or set(a.transports) != {      # require a Linux shared memory run
            "shm"} or a.allow_missing_shm):                                     # disallow fallback for this check
            parser.error("--require-mapped needs Linux and --transports shm"    # require the mapped transport
                " without --allow-missing-shm")                                 # refuse optional negotiation
    if a.server_data or a.require_mapped:                                       # mapping and server generation need the scan kernel
        a.scan = True                                                           # turn on payload timings
    selected_cpus = ({cpu for cpu in (a.server_cpu, a.client_cpu) if cpu is not # collect explicit affinity requests
        None})                                                                  # ignore unspecified CPUs
    if (selected_cpus and (not hasattr(os, "sched_getaffinity") or not          # require a way to inspect affinity
        shutil.which("taskset"))):                                              # and a way to apply it
        parser.error("CPU pinning requires Linux taskset")                      # explain the platform requirement
    if selected_cpus and not selected_cpus.issubset(os.sched_getaffinity(0)):   # stay inside the current process mask
        parser.error(                                                           # reject an unavailable CPU
            "each pinned CPU must be in the benchmark process's affinity mask") # name the placement constraint
    if (min(a.runs, a.iterations, a.bulk_iterations, a.server_workers) < 1      # require measurements and a server worker
        or min(a.warmup, a.bulk_warmup) < 0):                                   # warmup can be zero
        parser.error("positive iteration/worker counts and non-negative warm-up"# report the count constraints
            " counts required")                                                 # apply them to both workload sizes
    if a.mapped and "shm" not in a.transports:                                  # mapping needs a shared memory case
        parser.error("--mapped requires the shm transport")                     # reject an unused endpoint option
    if a.table_rows or a.scan:                                                  # tables and scans share a buffer contract
        if a.python_lists or a.python_typed_io:                                 # exclude list results and upload comparisons
            parser.error("--table-mib and --scan support native and public"     # report the supported clients
                " typed-buffer clients")                                        # require direct access to payloads
    if a.scan:                                                                  # measure acquisition before touching data
        if a.native_access == "read":                                           # copying would read the data too early
            parser.error("--scan requires native spans")                        # require a loan from the provider
        a.receive_only, a.native_access = True, "span"                          # select download only and borrow spans
        if not a.table_rows and not a.server_data:                              # prepare uncoded vector data for scanning
            a.raw_fixture = True                                                # request an explicit TCP upload
    if a.table_rows:                                                            # derive a table workload
        if a.lanes is not None or a.raw_fixture:                                # reject overlapping size or seed settings
            parser.error("table mode sets its own raw fixture and row count")   # table shape determines the seed
        a.lanes = a.table_rows                                                  # one lane per row per column
        a.receive_only = a.peak_rss = True                                      # include peak memory for the table path
    elif a.lanes is None:                                                       # default vector size
        a.lanes = 262144                                                        # two MiB of signed longs
    a.native_access = a.native_access or ("span" if a.table_rows else "read")   # borrow table columns by default
    max_lanes = ((16 if a.backend == "native" or a.receive_only else 4) * 1024  # allow larger native or download only vectors
        * 1024)                                                                 # convert the limit to lanes
    if not a.table_rows and not 128 <= a.lanes <= max_lanes:                    # keep the small vector within the full payload
        parser.error(f"lanes must be between 128 and {max_lanes}")              # report the permitted vector sizes
    if (a.backend == "public" and not (a.python_module                          # the public client needs an import root
        or a.python_wheel)):                                                    # a wheel can provide it
        parser.error("provide a built public Python extension through"          # identify the missing binding
            " --python-module or --python-wheel")                               # name the two input choices
    if (a.python_lists or a.python_typed_io) and a.backend == "native":         # list and typed uploads need Layer 2
        parser.error(                                                           # reject incompatible backends
            "Python list and typed I/O arms require the public Python extension"# explain the package dependency
            )                                                                   # exits with status 2, as argparse does for any wrong option
    if a.receive_only and a.python_typed_io:                                    # typed upload needs an input argument
        parser.error("typed upload requires the bulk upload workload")          # refuse a download only typed run
    operations = ({"eval-table"} if a.table_rows else {"eval-bulk"}             # restrict the accepted operation labels
        if a.receive_only else OPERATIONS)                                      # require the full case set otherwise
    columns = len(TABLE_FIELDS) if a.table_rows else 1                          # count all transferred columns
    bulk_bytes = a.lanes * 8 * columns                                          # compute the payload size in bytes
    a.exe, a.lib, a.sdk_root = ((p.resolve(strict=True) for p in (a.exe,        # resolve inputs before changing directories
        a.lib, a.sdk_root)))                                                    # require the provider and SDK tree
    a.include = a.sdk_root / "ffi/c"                                            # C header directory
    a.rust_sdk = a.sdk_root / "ffi/rust/l.rs"                                   # single file Rust binding
    python = str(a.python.absolute())                                           # a virtual environment's python is a link: followed, it has no packages
    library_hash, server_hash = digest(a.lib), digest(a.exe)                    # fingerprint both artifacts before use
    print(f"SDK library SHA-256 {library_hash}", flush=True)                    # record shared library identity
    print(f"Server SHA-256 {server_hash}", flush=True)                          # record server identity
    print(f"{a.runs} interleaved rounds, {bulk_bytes /(1<<20):.2f} MiB bulk"    # show the run count and payload size
        f" payload, " f"{a.server_workers} server worker(s)", flush=True)       # report the server pool width
    if a.mapped:                                                                # explicit endpoint requested
        print("Shared memory uses the explicit mapped endpoint.", flush=True)   # identify the mapped mode
    if a.server_data:                                                           # the interpreter constructs the fixture
        print("L builds raw int64 data and checks type and compression"         # describe the raw lane checks
            " during startup.", flush=True)                                     # include generation in server readiness
    if a.scan:                                                                  # first touch timing enabled
        print("Fresh replies, first payload per client and warm acquisition"    # announce separate acquisition and scan clocks
            " + native int64 scan.", flush=True)                                # identify the common native scan
    if a.table_rows:                                                            # table workload
        print(                                                                  # report its dimensions
            f"Raw table with {len(TABLE_FIELDS)} int64 columns and {a.lanes:,}" # describe the eight signed columns
            f" rows.", flush=True)                                              # show the exact row count
    elif a.receive_only:                                                        # vector download only
        print("Receive-only workload omits all bulk upload input allocation.",  # record the omitted input allocation
            flush=True)                                                         # emit configuration before running
    affinity = (sorted(os.sched_getaffinity(0)) if hasattr(os,                  # capture process placement when supported
        "sched_getaffinity") else None)                                         # other platforms omit the mask
    if affinity is not None:                                                    # affinity information available
        print(f"CPU affinity {affinity}", flush=True)                           # show the inherited mask
    if selected_cpus:                                                           # explicit CPU selection
        print(f"Pinned server CPU {a.server_cpu}, client CPU {a.client_cpu}",   # record each side's CPU
            flush=True)                                                         # finish configuration output
    env = environment()                                                         # create a clean environment for children
    env["L_IPC_BENCH_PEAK_RSS"] = "1" if a.peak_rss else "0"                    # enable optional memory records
    env["L_IPC_BENCH_RECEIVE_ONLY"] = "1" if a.receive_only else "0"            # suppress input allocation for downloads
    env["L_IPC_BENCH_ACCESS"] = a.native_access                                 # select native loan or copy
    env["L_IPC_BENCH_TABLE"] = "1" if a.table_rows else "0"                     # choose the fixture shape
    if a.table_rows and a.backend == "public":                                  # the Python table client needs expected values
        env["L_IPC_BENCH_TABLE_DATA"] = (json.dumps(table_fixture(a.lanes,      # encode hashes and endpoint checks
            a.server_data)))                                                    # match the selected generator
    if sys.platform == "darwin":                                                # Darwin loader search path
        env["DYLD_LIBRARY_PATH"] = str(a.lib.parent)                            # load from the measured library directory
    else:                                                                       # ELF loader search path
        env["LD_LIBRARY_PATH"] = str(a.lib.parent)                              # apply the same library directory
    results = {}                                                                # collect trials by transport and client
    boot = {}                                                                   # server readiness by transport
    tcp_seed_ns = {}                                                            # record upload cost separately
    with tempfile.TemporaryDirectory(prefix="l-ipc-bench-") as work:            # isolate executables, modules and data
        temp = Path(work)                                                       # use one scratch root
        env["LHOME"] = str(temp)                                                # isolate interpreter state
        clients = compile_clients(a, temp, env)                                 # build C and Rust against the same library
        if a.backend == "public":                                               # include the Python package
            env["PYTHONPATH"] = str(module_directory(a.python_module,           # resolve the requested extension
                a.python_wheel, temp / "python"))                               # extract the wheel if needed
            clients["Python"] = ([python, str(HERE / "bench_python.py"),        # use the common Python driver
                "buffer"])                                                      # request typed views
            if a.python_lists:                                                  # optional materialized results
                clients["Python list"] = ([python,                              # add a list based trial
                    str(HERE / "bench_python.py"), "public"])                   # select ordinary Python conversion
                print("Python list converts results with l.to_py and uses"      # explain result conversion
                    " list input.", flush=True)                                 # report the input format
            if a.python_typed_io:                                               # optional buffer uploads
                clients["Python typed I/O"] = ([python,                         # add a typed trial
                    str(HERE / "bench_python.py"), "typed-io"])                 # select immutable typed input
                print("Python typed I/O uses an immutable typed upload"         # state how the source is prepared
                    " buffer and typed numeric results.", flush=True)           # also keep typed replies
        for lane in a.transports:                                               # test each requested transport
            server, port, ready = start_server(a, temp, env, lane)              # launch the matching server
            boot[lane] = ready                                                  # retain readiness outside client timing
            print(f"Server ready {lane} {ready/1e6:.2f} ms", flush=True)        # report startup in milliseconds
            try:                                                                # ensure server shutdown on failure
                checksum = sums = None                                          # start without integrity observations
                if a.server_data:                                               # raw input generated in the interpreter
                    sums = server_sums(a.lanes, columns)                        # derive each column sum independently
                    checksum = sum(sums) & ((1 << 64) - 1)                      # combine modulo 64 bits
                elif a.raw_fixture or a.table_mib:                              # upload raw fixture over TCP
                    seed = ({**env, "L_IPC_BENCH_ACCESS": "span",               # span needs no result buffer, and the seeder reads no lanes
                        "L_IPC_BENCH_SEED": "1"})                               # activate the C seed path
                    seed_args = map(str, (port, "tcp", 1, 0, 1, 0, a.lanes))    # single upload with no warmups
                    rc, output, errors, _ = (run_client(pin(a.client_cpu,       # apply the client affinity
                        [*clients["C"], *seed_args]), temp, seed))              # use the C client as the seed source
                    lines = output.splitlines()                                 # inspect the seed protocol
                    seeded_lib = (next((Path(line[4:]).resolve() for line in    # find the loaded library
                        lines if line.startswith("LIB ")), None))               # require its normalized file path
                    if (rc or errors or "SEEDED" not in lines or "TRANSPORT 0"  # check status, diagnostics and transport
                        not in lines or seeded_lib != a.lib):                   # also verify provider identity
                        raise RuntimeError(                                     # reject an unreliable seed
                            f"raw fixture seed failed\n{output}\n{errors}")     # include both child streams
                    if a.scan:                                                  # validate later scans against the seed
                        checksum, = ([int(line[9:]) for line in lines           # extract the unique unsigned sum
                            if line.startswith("CHECKSUM ")])                   # select the checksum record
                        elapsed, = ([int(line[8:]) for line in lines            # extract the initialization duration
                            if line.startswith("SEED_NS ")])                    # use the C seed timer
                        tcp_seed_ns[lane] = elapsed                             # retain cost by transport
                        print(                                                  # report upload separately
                            f"TCP seed for {lane} server {elapsed / 1e6:.3f} ms"# convert setup time to milliseconds
                            , flush=True)                                       # flush before timed trials
                fresh = True                                                    # first client can use this server
                order = list(clients)                                           # start with registration order
                for repeat in range(a.runs):                                    # repeat interleaved comparisons
                    shift = repeat % len(order)                                 # rotate the starting client
                    round_order = order[shift:] + order[:shift]                 # wrap earlier clients to the end
                    for name in (round_order if repeat % 2 == 0 else reversed(  # alternate forward and reverse order
                        round_order)):                                          # keep every client in the round
                        key = f"{lane}/{name}"                                  # key observations by actual trial
                        if key in results and not results[key][0]["supported"]: # a previous round found no support
                            continue                                            # avoid retrying the same unavailable client
                        # Charge once-only server work to every first read.
                        if a.server_data and not fresh:                         # each server generated run needs a fresh process
                            stop_server(server)                                 # retire the previous instance
                            server, port, ready = (start_server(a, temp, env,   # rebuild the data before measuring
                                lane))                                          # keep transport fixed
                        fresh = False                                           # mark this instance as used
                        args = ([port, lane, a.iterations, a.warmup,            # pass endpoint and small sample counts
                            a.bulk_iterations, a.bulk_warmup, a.lanes])         # include bulk counts and payload length
                        client_env = ({**env, "L_RING": "20" if lane == "shm"   # enable the ring for shared memory only
                            else "0"})                                          # disable it elsewhere
                        rc, stdout, stderr, launch = run_client(                # collect a full trial record
                            pin(a.client_cpu, [*clients[name], *map(str,        # pin the client command
                            args)]), temp, client_env,)                         # pass text arguments in the trial environment
                        allow_absent = (lane == "shm" and a.allow_missing_shm   # allow only an optional shared memory miss
                            and rc == 77)                                       # 77 signals transport mismatch
                        if (rc and not allow_absent) or stderr:                 # reject all other failures or diagnostics
                            raise RuntimeError(                                 # retain enough context to diagnose the trial
                                f"{name}/{lane} exited {rc}\n{stdout[-3000:]}"  # include client and stdout tail
                                f"\n{stderr}\n"                                 # include client stderr
  f"{(temp / 'server.log').read_text(errors='replace')[-3000:]}")               # include the latest server messages
                        result = parse_client(stdout, lane, a.lib, allow_absent,# check transport and library identity
                            operations, checksum, sums,                         # enforce case coverage and checksums
                            columns if a.require_mapped else 0,                 # count mapping records when required
                            1 + a.bulk_warmup + a.bulk_iterations,)             # include first use, warmups and measured trials
                        if (a.peak_rss and (a.table_rows or name not in ("C",   # require peak RSS for table and Python cases
                            "Rust")) and result["supported"]):                  # skip unavailable combinations
                            if not result["peak_rss_bytes"]:                    # missing or zero is inconclusive
                                raise RuntimeError(                             # reject incomplete memory reporting
                                    f"{name}/{lane} returned no peak RSS")      # identify the client and endpoint
                        if a.server_data:                                       # server was recreated for this trial
                            result["server_ready_ns"] = ready                   # record its individual startup time
                        result["launch_ns"] = launch                            # time to the client boot marker
                        result["load_average"] = load_average()                 # record contemporaneous load
                        results.setdefault(key, []).append(result)              # append the validated observation
            finally:                                                            # stop even after a failed trial
                stop_server(server)                                             # also after an error, or it would stay behind
    if digest(a.lib) != library_hash or digest(a.exe) != server_hash:           # verify both input files stayed unchanged
        raise RuntimeError(                                                     # discard mixed measurements
            "the SDK library or server executable changed during the benchmark")# explain the provenance failure
    if a.scan:                                                                  # include first touch measurements
        report_scans(results)                                                   # print paired payload statistics
    report(results, bulk_bytes)                                                 # a scan run prints this table as well
    if a.json:                                                                  # optional detailed output
        a.json.write_text(json.dumps({                                          # serialize the run settings and observations
            "library": str(a.lib), "library_sha256": library_hash,              # provider path and identity
            "server_sha256": server_hash, "lanes": a.lanes,                     # server identity and vector size
            "receive_only": a.receive_only,                                     # whether uploads ran
            "raw_fixture": a.raw_fixture, "native_access": a.native_access,     # source and native access policies
            "table_mib": a.table_mib, "bulk_bytes": bulk_bytes,                 # requested size and actual bytes
            "table_rows": a.table_rows, "require_mapped": a.require_mapped,     # table shape and mapping requirement
            "mapped": a.mapped, "scan": a.scan,                                 # endpoint and timing policy
            **({"server_data": True} if a.server_data else {}),                 # mark server generated fixtures
            **({"tcp_seed_ns": tcp_seed_ns} if tcp_seed_ns else {}),            # include setup times when measured
            "cpu_affinity": affinity, "server_cpu": a.server_cpu,               # record inherited placement and server pin
            "client_cpu": a.client_cpu,                                         # record client pin
            "server_ready_ns": boot, "results": results, }, indent=2) + "\n")   # save readiness and every trial
if __name__ == "__main__":                                                      # keep imports free of benchmark activity
    main()                                                                      # run the comparison
