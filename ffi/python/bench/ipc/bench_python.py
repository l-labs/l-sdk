"""Time the l package: its mirror and Layer 2."""
import sys                                                                      # for its platform name, the arguments and the exit status
from time import perf_counter_ns                                                # the same monotonic clock in every phase
if __name__ == "__main__":                                                      # only when invoked as a script
    print("BOOT", flush=True)                                                   # signal that the interpreter has launched
import ctypes as c                                                              # locate the provider and call the shared scan kernel
import os                                                                       # read the driver's workload settings
MAPPED = os.environ.get("L_IPC_BENCH_MAPPED") == "1"                            # require the explicit mapped endpoint
SERVER_DATA = os.environ.get("L_IPC_BENCH_SERVER_DATA") == "1"                  # match the server generated payload
SPAN = os.environ.get("L_IPC_BENCH_ACCESS") == "span"                           # borrow lanes as the C and Rust clients do, or copy them
PEAK_RSS = os.environ.get("L_IPC_BENCH_PEAK_RSS") == "1"                        # include process memory in the report
if PEAK_RSS:                                                                    # avoid the import on ordinary timing runs
    from resource import RUSAGE_SELF, getrusage                                 # read this process's resource counters
SMALL = 128                                                                     # lane count for small replies
NAMES = (("eval-scalar", "call-scalar", "eval-vector", "call-vector",           # shared operation order
    "eval-bulk", "call-bulk-in"))                                               # bulk receive and upload finish the list
class DlInfo(c.Structure):                                                      # match the platform dladdr record
    _fields_ = [("filename", c.c_char_p), ("base", c.c_void_p),                 # preserve the four native field offsets
        ("symbol", c.c_char_p), ("address", c.c_void_p),]                       # nearest exported name
def provider_path(handle):                                                      # identify the provider behind the loaded binding
    dladdr = c.CDLL(None).dladdr                                                # resolve from the process namespace
    dladdr.argtypes = [c.c_void_p, c.POINTER(DlInfo)]                           # pass the function address and output record
    dladdr.restype = c.c_int                                                    # zero denotes lookup failure
    info = DlInfo()                                                             # reserve the result record
    if not dladdr(handle.l_start, c.byref(info)):                               # resolve the actual l_start symbol
        raise RuntimeError("dladdr failed for l_start")                         # refuse an unidentified provider
    return info.filename.decode()                                               # report the library path to the driver
def peak_rss_bytes():                                                           # measure process high water in bytes
    if sys.platform == "linux":                                                 # prefer the current Linux image's peak
        # Linux rusage can retain the runner's peak from before this exec.
        try:                                                                    # allow procfs to be unavailable
            with open("/proc/self/status", encoding="ascii") as status:         # inspect this process
                for line in status:                                             # scan status fields
                    if line.startswith("VmHWM:"):                               # use the resident high water mark
                        return int(line.split()[1]) * 1024                      # convert KiB to bytes
        except OSError:                                                         # procfs unavailable
            pass                                                                # fall back to getrusage
    peak = getrusage(RUSAGE_SELF).ru_maxrss                                     # read peak resident size
    return peak if sys.platform == "darwin" else peak * 1024                    # Darwin already reports bytes
def lane(i):                                                                    # match the fixture generator
    if SERVER_DATA:                                                             # use the server's polynomial
        j = i + 1                                                               # start at one
        return c.c_int64(6364136223846793005 * j * (2 * j + 1)).value           # truncate the product to a signed long
    return 3_000_000_000 + (i * i % 65521) * 8191 + i % 29                      # same wide lanes as the TCP seed
def measure(name, action, check, validate, warm, count):                        # time throughput separately from latency
    validate(action())                                                          # validate the full payload before timing
    for _ in range(warm):                                                       # exclude warmup calls
        check(action())                                                         # fills the caches, and brings the connection to its working state
    start = perf_counter_ns()                                                   # one clock for the block: throughput
    for _ in range(count):                                                      # no clock is read between the calls
        check(action())                                                         # include the inexpensive result check
    elapsed = perf_counter_ns() - start                                         # elapsed time for the entire batch
    samples = [0] * count                                                       # made now, so that the loop below allocates no list
    for i in range(count):                                                      # the same calls again, each with a clock of its own
        start = perf_counter_ns()                                               # one clock reading is part of every sample
        check(action())                                                         # repeat the same work
        samples[i] = perf_counter_ns() - start                                  # stored after the clock has stopped
    print(f"CASE {name} {count} {elapsed}", flush=True)                         # the driver divides the time by the count
    print("LATENCY", *samples, flush=True)                                      # send individual timings for percentiles
def equal(actual, expected):                                                    # compare against the fixture
    if actual != expected:                                                      # stop on the first mismatch
        raise RuntimeError(f"expected {expected}, got {actual}")                # the driver shows this text when the client fails
def measure_payload(evaluate, table, rows, warm, count, scanner):               # separate reply acquisition from first access
    """Keep each exported view alive while the same native kernel scans it."""
    class PyBuffer(c.Structure):                                                # mirror the CPython buffer record
        _fields_ = [("buf", c.c_void_p), ("obj", c.c_void_p),                   # keep native field order
            ("length", c.c_ssize_t), ("itemsize", c.c_ssize_t),                 # total bytes and element size
            ("readonly", c.c_int), ("ndim", c.c_int),                           # access mode and rank
            ("format", c.c_void_p), ("shape", c.c_void_p), ("strides",          # what the lanes are, and how many; both stay unread here
            c.c_void_p), ("suboffsets", c.c_void_p), ("internal", c.c_void_p),] # unread too, but the record must have its full size
    borrow = c.pythonapi.PyObject_GetBuffer                                     # obtain a native loan
    borrow.argtypes = [c.py_object, c.POINTER(PyBuffer), c.c_int]               # exporter, destination and flags
    borrow.restype = c.c_int                                                    # check the integer return convention
    release = c.pythonapi.PyBuffer_Release                                      # pair every successful loan with release
    release.argtypes = [c.POINTER(PyBuffer)]                                    # pass back the same record
    release.restype = None                                                      # release returns no value
    scan = c.CDLL(scanner).bench_scan                                           # load the common C scan kernel
    scan.argtypes = ([c.POINTER(c.c_void_p), c.c_size_t, c.c_size_t,            # column addresses and dimensions
        c.POINTER(c.c_uint64)])                                                 # receive the unsigned checksum
    scan.restype = c.c_uint64                                                   # return scan nanoseconds
    n = 8 if table else 1                                                       # one pointer per column
    query = "sdk_ipc_table" if table else "sdk_ipc_bulk"                        # choose the prepared server global
    buffers = [PyBuffer() for _ in range(n)]                                    # hold exporters through the scan
    data = (c.c_void_p * n)()                                                   # column addresses for the kernel
    checksum = c.c_uint64()                                                     # one aggregate across columns
    def sample():                                                               # measure one fresh reply
        begin = perf_counter_ns()                                               # start before evaluating
        result = evaluate(query)                                                # for a mapped reply no lane has been read yet
        columns = (tuple(result[key] for key in "abcdefgh") if table else (     # keep table fields in fixture order
            result,))                                                           # wrap a vector as one column
        acquire = perf_counter_ns() - begin                                     # stop before touching payload bytes
        try:                                                                    # release partially acquired buffers on failure
            for i, column in enumerate(columns):                                # obtain a pointer for each column
                if (not isinstance(column,                                      # require a real buffer view
                    memoryview) or not column.c_contiguous or (                 # require C contiguous storage
                    not column.readonly or column.format != "q" or column.ndim  # insist on read only signed longs
                    != 1 or column.nbytes != rows * 8)):                        # require one axis of exactly rows lanes
                    raise RuntimeError(                                         # reject before invoking C
                        "expected a contiguous read-only int64 buffer")         # state the shared scanner contract
                borrow(column, c.byref(buffers[i]), 0)                          # keep the exporter pinned
                data[i] = buffers[i].buf                                        # pass its address without a copy
            elapsed = scan(data, n, rows, c.byref(checksum))                    # time the first full read in the shared kernel
        finally:                                                                # release outside both timers
            for buffer in buffers:                                              # visit every loan slot
                if buffer.obj:                                                  # skip failed or unused exports
                    release(c.byref(buffer))                                    # balance PyObject_GetBuffer
        return acquire, elapsed, checksum.value                                 # return timing pair and correctness witness
    for index in range(warm + count + 1):                                       # first acquisition plus warmups and trials
        pair = sample()                                                         # acquire a distinct reply
        if not index or index > warm:                                           # keep the first and post warmup observations
            print("PAYLOAD", *pair)                                             # emit both times and the sum
def measure_table(evaluate, rows, warm, count):                                 # validate table replies outside the scan pass
    import json                                                                 # read the driver's expected values
    from hashlib import sha256                                                  # verify columns by content
    fixture = json.loads(os.environ["L_IPC_BENCH_TABLE_DATA"])                  # load endpoints and optional hashes
    def check(table):                                                           # cheap check for timed iterations
        for name, (_, first, last) in fixture.items():                          # check each named column
            equal(table[name][0], first)                                        # compare the first lane
            equal(table[name][rows - 1], last)                                  # compare the last lane
    def validate(table):                                                        # full check before measuring
        equal(tuple(table), tuple(fixture))                                     # preserve field order
        check(table)                                                            # also check the endpoints
        for name, (digest, _, _) in fixture.items():                            # inspect each payload
            column = table[name]                                                # look up the named column
            if (not isinstance(column, memoryview) or not column.readonly       # require a read only view
                or not column.c_contiguous):                                    # reject strided columns
                raise RuntimeError(                                             # report the offending column
                    f"table column {name} needs a read-only contiguous"         # state the contiguous storage requirement
                    f" memoryview")                                             # require a buffer export
            if column.format != "q" or column.ndim != 1 or len(column) != rows: # check width, rank and row count
                raise RuntimeError(                                             # reject a mismatched shape
                    f"table column {name} needs {rows} int64 lanes")            # identify the expected length
            # For server data, every timed scan verifies the full column sum.
            if digest is not None and sha256(column).hexdigest() != digest:     # compare hashes when the driver supplied them
                raise RuntimeError(f"table column {name} differs")              # identify a changed column
    measure("eval-table", lambda: evaluate("sdk_ipc_table"), check, validate,   # exercise the same query in both passes
        warm, count)                                                            # use the bulk sample counts
class MirrorClient:                                                             # benchmark the Python SDK paths
    """The l package: buffer returns typed lanes, borrowed (l_span) or copied
    (l_read) as the C and Rust clients take them; public is Layer 2's to_py;
    arguments go through l.from_py."""
    def __init__(self, module, port, mode, buffered):                           # connect through the public Python binding
        self.l, self.buffered = module, buffered                                # remember how to present results
        begin = perf_counter_ns()                                               # time startup independently
        self.ctx = module.start()                                               # create the client context
        self.ctx_ns = perf_counter_ns() - begin                                 # record just the context cost
        endpoint = ({"tcp": module.TCP, "uds": module.UDS_PORT,                 # TCP or local socket by port
            "shm": module.SHM,                                                  # explicit mapped transport
                    "local": module.LOCAL}[mode])                               # allow the provider to negotiate locally
        self.conn = (self.ctx.open(endpoint, "127.0.0.1" if mode == "tcp" else  # open the selected endpoint
            None, port, wire=module.V4, connect_ms=5000, io_ms=30000))          # only TCP needs a host address
    def out(self, val):                                                         # convert a reply to the selected representation
        meta = self.ctx.info(val)                                               # inspect shape before borrowing
        if not self.buffered or meta.kind not in (self.l.VECTOR, self.l.TABLE): # use ordinary conversion for other results
            return self.l.to_py(val)                                            # let Layer 2 choose the Python type
        if meta.kind == self.l.VECTOR and SPAN:                                 # the driver asks for borrowed lanes
            return self.ctx.span(val, meta.type)                                # l.CopyRequired ends the run: these must not be copied
        if meta.kind == self.l.VECTOR:                                          # copy or decode the lanes
            return memoryview(self.ctx.read(                                    # a read-only buffer over the copy
                val, 0, meta.type, meta.len)).cast("q")                         # every benchmark vector holds longs
        names, columns = self.ctx.parts(val)                                    # obtain field names and column handles
        return {name: self.out(self.ctx.item(columns, i))                       # convert each column through the same path
                for i, name in enumerate(self.l.to_py(names))}                  # keep the server's field order
    def eval(self, source):                                                     # evaluate source and convert the reply
        return self.out(self.conn.eval(source))                                 # use the configured output policy
    def call(self, name, argument):                                             # one argument through public conversion
        return (self.out(self.conn.call(name, self.l.from_py(self.ctx,          # build the value in the owning context
            argument))))                                                        # convert the returned handle
    def close(self):                                                            # end the connection lifetime
        self.conn.close()                                                       # views may remain alive
def main(argv):                                                                 # benchmark the backend chosen by the driver
    backend, port, mode, count, warm, bulk_count, bulk_warm, lanes = argv       # read the driver argument vector
    port, count, warm, bulk_count, bulk_warm, lanes = (map(int, (port, count,   # parse numeric settings
        warm, bulk_count, bulk_warm, lanes)))                                   # include bulk counts and payload size
    expected = {"tcp": 0, "uds": 1, "shm": 2}[mode]                             # expected transport tag
    assert lanes >= SMALL and count > 0 and bulk_count > 0                      # require nonempty samples and enough lanes
    receive_only = os.environ.get("L_IPC_BENCH_RECEIVE_ONLY") == "1"            # omit upload work when requested
    table = os.environ.get("L_IPC_BENCH_TABLE") == "1"                          # switch to eight column replies
    if backend == "typed-io":                                                   # exercise typed upload and borrowed output
        from array import array                                                 # construct native signed longs
        if receive_only:                                                        # require a real upload workload
            raise ValueError("typed I/O requires the bulk upload workload")     # reject an incompatible trial
        data = array("q", (lane(i) for i in range(lanes))).tobytes()            # pack the deterministic source before timing
        source = memoryview(data).cast("q")                                     # expose its native element type
    else:                                                                       # ordinary Python input path
        source = None if receive_only else [lane(i) for i in range(lanes)]      # avoid allocating an unused upload
    total = sum(source) if source is not None else 0                            # compute the expected sum independently
    buffered = backend in ("buffer", "typed-io")                                # both paths return typed views
    begin = perf_counter_ns()                                                   # time the import
    import l as module                                                          # the wheel under test, first on PYTHONPATH
    imported = perf_counter_ns()                                                # the import ends here
    print("LIB", provider_path(c.CDLL(module._native.__file__)), flush=True)    # the driver checks which library was loaded
    begin_open = perf_counter_ns()                                              # time the context and the connection
    client = (MirrorClient(module, port, "local" if mode == "shm" and not       # let L choose the local transport
        MAPPED else mode, buffered))                                            # unless the mapped endpoint is required
    opened = perf_counter_ns()                                                  # the connection is ready
    ctx_ns = client.ctx_ns                                                      # the context part, measured inside the client
    open_ns = opened - begin_open - ctx_ns                                      # the rest is the connection
    evaluate, invoke = client.eval, client.call                                 # cache both invocation paths
    try:                                                                        # close the client even on validation failure
        equal(evaluate("42"), 42)                                               # verify the first scalar reply
        first = perf_counter_ns()                                               # mark completion of the first request
        actual = client.eval("sdk_ipc_tag[]")                                   # ask the server which transport it saw
        print("TRANSPORT", actual, flush=True)                                  # report the negotiated tag
        if actual != expected: return 77                                        # detect fallback to another transport
        print(f"START {imported - begin} {ctx_ns} {open_ns} {first - opened}",  # report import, context, open and first query
            flush=True)                                                         # flush startup data before the scan
        if scanner := os.environ.get("L_IPC_BENCH_SCANNER"):                    # run the optional shared scan kernel
            measure_payload(evaluate, table, lanes, bulk_warm, bulk_count,      # pair acquisition with a first read
                scanner)                                                        # use the driver supplied library
        if table:                                                               # table mode has a separate measurement
            measure_table(evaluate, lanes, bulk_warm, bulk_count)               # check all eight columns
        actions = (lambda: evaluate("42"),                                      # scalar by evaluation
            lambda: invoke("sdk_ipc_inc", 41),                                  # scalar by named call
            lambda: evaluate("sdk_ipc_small"),                                  # small vector by evaluation
            lambda: invoke("sdk_ipc_return", SMALL),                            # small vector by named call
            lambda: evaluate("sdk_ipc_bulk"),                                   # large vector download
            lambda: invoke("sum", source),)                                     # large vector upload and sum
        cases = () if table else (4,) if receive_only else range(len(actions))  # select table, download only or all cases
        for index in cases:                                                     # time the enabled workloads
            action = actions[index]                                             # reuse the closure for this trial
            if index in (0, 1, 5):                                              # these workloads return scalars
                expected_value = 42 if index != 5 else total                    # compare the upload sum or the scalar answer
                def check(value):                                               # cheap scalar check
                    equal(value, expected_value)                                # require the exact integer
                validate = check                                                # no further payload validation needed
            else:                                                               # check a vector reply
                length = lanes if index == 4 else SMALL                         # pick the size for this workload
                first_lane, last_lane = lane(0), lane(length - 1)               # derive both expected endpoints
                def check(value):                                               # timed endpoint check
                    equal(value[0], first_lane)                                 # leading lane
                    equal(value[length - 1], last_lane)                         # last lane
                def validate(value):                                            # check the whole reply before timing
                    if buffered:                                                # verify the buffer contract
                        if (not isinstance(value,                               # require a memory view
                            memoryview) or not value.readonly or not            # check write protection
                            value.c_contiguous):                                # require contiguous lanes
                            raise RuntimeError(                                 # reject unsafe scan inputs
                                "expected a read-only contiguous memoryview")   # explain the storage requirement
                        if (value.format != "q" or value.ndim != 1              # check signed long format and rank
                            or value.nbytes != length * 8):                     # check exact byte count
                            raise RuntimeError(                                 # reject a shape mismatch
                                "expected a one-dimensional int64 vector buffer"# name the required lane type
                                )                                               # so a copy into a list would be noticed
                    elif backend == "public" and len(value) != length:          # verify the public conversion length
                        raise RuntimeError("expected a Layer 2 array")          # reject an unexpected result shape
                    if any(value[i] != lane(i) for i in range(length)):         # compare every value to the generator
                        raise RuntimeError("vector contents differ")            # fail on any changed lane
            bulk = index >= 4                                                   # use bulk counts for the large transfers
            measure(NAMES[index], action, check, validate,                      # time the selected action
                    bulk_warm if bulk else warm, bulk_count if bulk else count) # apply its warmup and sample counts
        if buffered:                                                            # check lifetime across close
            retained = evaluate("sdk_ipc_small")                                # retain a view of a fresh reply
    finally:                                                                    # teardown on success and failure
        start = perf_counter_ns()                                               # start the close timer
        client.close()                                                          # disconnect this client
    print(f"CLOSE {perf_counter_ns() - start}", flush=True)                     # report teardown nanoseconds
    if buffered and any(retained[i] != lane(i) for i in range(SMALL)):          # check that all retained lanes survived
        raise RuntimeError("vector buffer changed after connection close")      # report invalidation after disconnect
    if PEAK_RSS:                                                                # include the requested memory measurement
        print("PEAK_RSS", peak_rss_bytes(), flush=True)                         # report the process peak in bytes
    return 0                                                                    # 77 above is the only other status that is no error
if __name__ == "__main__":                                                      # only run as a client process
    sys.exit(main(sys.argv[1:]))                                                # return the selected client's exit code
