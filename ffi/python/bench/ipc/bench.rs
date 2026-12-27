use l::{Attr, Conn, Ctx, Endpoint, Ipc, Open, Start, Sym, Val, Wire};           // the SDK under test
use std::error::Error;                                                          // main may fail with a parse, I/O or SDK error
use std::ffi::{c_char, c_int, c_void, CStr};                                    // for dladdr, and the scan kernel written in C
use std::io::{self, Write};                                                     // BOOT must leave before the first timing
use std::time::Instant;                                                         // monotonic, as the C client's clock
const SMALL: usize = 128;                                                       // the small cells must fit into any lane count
const TABLE_OP: usize = 6;                                                      // its place in NAMES
const TABLE_FIELDS: &[u8; 8] = b"abcdefgh";                                     // the names of its columns, one letter each
const NAMES: [&str; 7] = ["eval-scalar", "call-scalar", "eval-vector",          // what the CASE lines are called, as in bench.c
  "call-vector", "eval-bulk", "call-bulk-in", "eval-table",];                   // the last three take the bulk counts
fn lane(i: usize) -> i64 {                                                      // the i-th value of every vector the server sends
  if cfg!(bench_server_data) { return table_word(i, 0) as i64; }                // then a bulk vector is the table's first column
  3_000_000_000 + ((i * i % 65521) * 8191 + i % 29) as i64                      // above 2^32, so no lane fits a shorter type
}                                                                               // bench.c has the same formula: a change needs both
fn table_word(row: usize, column: usize) -> u64 {                               // the value of one table cell
  if cfg!(bench_server_data) {                                                  // the server made the table itself
    let shift = if cfg!(bench_wide_table) { 27 } else { 24 };                   // log2 of the most rows that a column may have
    let j = (row + 1 + (column << shift)) as u64;                               // from 1, and no two columns share a j
    return 6364136223846793005_u64.wrapping_mul(j * (2 * j + 1));               // sdk_words in run.py, modulo 2^64
  }                                                                             // below, this client's own seed has filled it
  let word = (row as u64).wrapping_add((column as u64 + 1).wrapping_mul(        // splitmix64 with the row and column as its state
    0x9e3779b97f4a7c15));                                                       // the golden ratio in 64 bits, a step per column
  let word = (word ^ (word >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);            // its first mixing step
  let word = (word ^ (word >> 27)).wrapping_mul(0x94d049bb133111eb);            // its second, with the other constant
  word ^ (word >> 31)                                                           // its last, without a multiplication
}                                                                               // all 64 bits depend on both
fn read_rows<'a>(value: &'a Val<'_>, buffer: &'a mut [i64], span: bool,         // the access under test: a loan or a copy
  len: usize) -> l::Result<&'a [i64]> {                                         // the first and last rows are checked by the caller
  if span {                                                                     // L_IPC_BENCH_ACCESS=span
    let rows = value.span::<i64>()?;                                            // L_COPY fails here if the reply were compressed
    assert_eq!(rows.len(), len);                                                // a short reply must not count as a fast one
    Ok(rows)                                                                    // valid as long as the reply lives
  } else {                                                                      // the default, as Python's read does
    let rows = &mut buffer[..len];                                              // a small reply uses the front of it
    value.read(0, rows)?;                                                       // decodes the lanes, should they be compressed
    Ok(rows)                                                                    // good until the next call
  }                                                                             // both ways yield a plain slice
}                                                                               // no byte was checked for its value yet
#[cfg(target_os = "macos")]                                                     // there is no /proc there
fn peak_rss() -> Option<u64> {                                                  // the most memory the process has ever held
  use std::ffi::c_long;                                                         // only this version of the function needs it
  #[repr(C)]                                                                    // as struct timeval in Apple's headers
  struct Timeval { seconds: c_long, microseconds: c_int, }                      // usec is 32 bits there
  #[repr(C)]                                                                    // as struct rusage
  struct Usage { times: [Timeval; 2], max_rss: c_long, counters: [c_long; 13], }// user and system time first, max_rss in bytes
  extern "C" { fn getrusage(who: c_int, usage: *mut Usage) -> c_int; }          // in libSystem, which is always linked
  let mut usage = std::mem::MaybeUninit::<Usage>::uninit();                     // filled in by the call, or not used
  unsafe {                                                                      // one call and one read of its result
    (getrusage(0, usage.as_mut_ptr()) == 0).then(|| usage.assume_init(          // 0: this process, without its children
      ).max_rss as u64)                                                         // on macOS it is in bytes already
  }                                                                             // None if the call failed
}                                                                               // the caller prints it only if there is one
#[repr(C)]                                                                      // as Dl_info in dlfcn.h
struct DlInfo {                                                                 // what dladdr knows about an address
  name: *const c_char, base: *mut c_void, symbol: *const c_char,                // the file, where it is loaded, the nearest symbol
  address: *mut c_void,                                                         // where that symbol begins
}                                                                               // only name is read
#[cfg_attr(target_os = "linux", link(name = "dl"))]                             // glibc before 2.34 has them apart from libc
extern "C" {                                                                    // from dlfcn.h, for four calls a crate is too much
  fn dladdr(address: *const c_void, info: *mut DlInfo) -> c_int;                // 0 means that no library holds the address
  fn dlopen(name: *const c_char, mode: c_int) -> *mut c_void;                   // null as a name: the program with its libraries
  fn dlsym(handle: *mut c_void, name: *const c_char) -> *mut c_void;            // null if there is no such symbol
  fn dlclose(handle: *mut c_void) -> c_int;                                     // ends the use that dlopen began
}                                                                               // all four are the same on both systems
fn library() -> String {                                                        // proves which libl was measured
  let mut info = std::mem::MaybeUninit::<DlInfo>::uninit();                     // room for the answer
  unsafe {                                                                      // the C calls, each checked
    let handle = dlopen(std::ptr::null(), 1);                                   // 1 is RTLD_LAZY
    assert!(!handle.is_null());                                                 // cannot fail for the program itself
    let entry = dlsym(handle, c"l_start".as_ptr());                             // any call of the SDK would do
    assert!(!entry.is_null());                                                  // the program is linked to it, so it is there
    assert_ne!(dladdr(entry, info.as_mut_ptr()), 0);                            // the driver compares the path with its own
    let path = CStr::from_ptr(info.assume_init().name).to_string_lossy()        // a path need not be UTF-8
      .into_owned();                                                            // a copy, before the handle goes
    dlclose(handle);                                                            // the library itself stays loaded
    path                                                                        // as the linker found it, rpath and all
  }                                                                             // nothing of the handle is kept
}                                                                               // printed before the first timing
struct Client<'a> {                                                             // one connection, with its data and buffers
  ctx: &'a Ctx, conn: Conn<'a>, source: Vec<i64>, result: Vec<i64>, sum: i64,   // source goes up, result takes copies, sum checks
  lanes: usize, span: bool,                                                     // rows of a bulk reply; span: borrow, do not copy
}                                                                               // ctx is borrowed, so main can time its end
impl Client<'_> {                                                               // the cells, and what they need
  fn close(self) -> (Vec<i64>, Vec<i64>) {                                      // hands back the buffers, so their release is not timed
    self.conn.close();                                                          // the server sees the end of the stream
    (self.source, self.result)                                                  // main drops them after CLOSE
  }                                                                             // the rest of the fields went with self
  #[cfg(bench_scan)]                                                            // needs the kernel from bench.c
  fn payload(&mut self, table: bool, warm: usize, count: usize)                 // the time to get a reply, and to read it once
    -> l::Result<()> {                                                          // a PAYLOAD line for each sample
    extern "C" {                                                                // bench.c, built with L_BENCH_SCANNER
      fn bench_scan(data: *const *const i64, columns: usize,                    // one address per column
        rows: usize, checksum: *mut u64) -> u64;                                // rows of each; returns the nanoseconds of the scan
    }                                                                           // the kernel is linked by run.py
    let query = if table { "sdk_ipc_table" } else { "sdk_ipc_bulk" };           // both are globals the seeder has made
    let mut fields = Vec::with_capacity(TABLE_FIELDS.len());                    // used again in each round, so it is allocated once
    let mut data = [std::ptr::null(); TABLE_FIELDS.len()];                      // a vector takes the first place alone
    for sample in 0..=warm + count {                                            // one cold sample comes before the warm ones
      let start = Instant::now(); let value = self.conn.eval(query)?;           // the reply comes in whole, compressed or not
      let columns = if table {                                                  // both cases end as a slice of columns
        for &name in TABLE_FIELDS {                                             // in the order of the names
          fields.push(self.ctx.field(value.as_ref(), [name])?);                 // a handle on the column, no copy
        }                                                                       // all eight are taken before the scan
        fields.as_slice()                                                       // they live until the next clear
      } else {                                                                  // a bulk vector
        std::slice::from_ref(&value)                                            // one column, without a table around it
      };                                                                        // the kernel needs addresses only
      for (p, column) in data.iter_mut().zip(columns) {                         // zip ends at the last column there is
        let span = column.span::<i64>()?;                                       // fails for a compressed column: nothing to borrow
        assert_eq!(span.len(), self.lanes);                                     // the kernel trusts this number
        *p = span.as_ptr();                                                     // good while value and fields live
      }                                                                         // no lane has been touched so far
      let acquire = start.elapsed().as_nanos(); let mut sum = 0;                // so page faults count for the scan
      let scan = unsafe {                                                       // the same machine code for all three clients
        bench_scan(data.as_ptr(), columns.len(), self.lanes, &mut sum)          // it times itself, without the call
      };                                                                        // sum must equal what the server has
      fields.clear();                                                           // the columns go before the table does
      if sample == 0 || sample > warm {                                         // the warm ones are not reported
        println!("PAYLOAD {acquire} {scan} {sum}");                             // nanoseconds, nanoseconds, the sum of all lanes
      }                                                                         // the first shows what a cold start costs
    }                                                                           // the reply is dropped here, outside both times
    Ok(())                                                                      // every sample was printed
  }                                                                             // run_table times the same without the kernel
  fn run_table(&mut self, full: bool) -> l::Result<()> {                        // one table reply, checked
    let table = self.conn.eval("sdk_ipc_table")?;                               // the network's part of the cell
    if full {                                                                   // once, before the timing begins
      let meta = table.info()?;                                                 // its kind and its length
      assert_eq!(meta.kind, l::sys::L_TABLE);                                   // a keyed table would be another kind
      assert_eq!(meta.len, self.lanes as u64);                                  // no row is missing
      let (names, _) = self.ctx.parts(table.as_ref())?;                         // the column names, and the columns
      assert_eq!(names.info()?.len, TABLE_FIELDS.len() as u64);                 // nor a column
      let mut fields = [Sym::new(b""); TABLE_FIELDS.len()];                     // to be overwritten by the read
      names.read(0, &mut fields)?;                                              // borrows the texts from names
      for (field, expected) in fields.into_iter().zip(TABLE_FIELDS) {           // the order counts as well
        assert_eq!(field.as_bytes()?, &[*expected]);                            // a letter each
      }                                                                         // all eight are right
    }                                                                           // a timed round skips this
    for (i, &name) in TABLE_FIELDS.iter().enumerate() {                         // the index gives the expected values
      let value = self.ctx.field(table.as_ref(), [name])?;                      // as a client would pick one
      let rows = read_rows(&value, &mut self.result, self.span, self.lanes)?;   // copied or borrowed, whichever is measured
      if full {                                                                 // the first round looks at each cell
        for (row, &value) in rows.iter().enumerate() {                          // a wrong value must not pass as a fast one
          assert_eq!(value as u64, table_word(row, i),                          // table_word knows what the seeder wrote
            "table column {i} row {row}");                                      // where to look for the fault
        }                                                                       // the column is right
      } else {                                                                  // two cells are enough to prove an answer came
        assert_eq!(rows[0] as u64, table_word(0, i));                           // its first row
        assert_eq!(rows[self.lanes - 1] as u64, table_word(self.lanes -         // its last, so that all of it has arrived
          1, i));                                                               // rows count from 0
      }                                                                         // the reads themselves are part of the time
    }                                                                           // the next field reuses the copy buffer
    Ok(())                                                                      // the table is dropped inside the timed call
  }                                                                             // a failure ends the whole program
  fn run(&mut self, op: usize, full: bool) -> l::Result<()> {                   // one round of one cell, the unit of all times
    let (value, len) = match op {                                               // the scalars are checked at once, vectors below
      0 => {                                                                    // eval-scalar
        assert_eq!(self.conn.eval("42")?.unbox::<i64>()?, 42);                  // the shortest question and answer there is
        return Ok(());                                                          // there are no lanes to read
      }                                                                         // one integer came back
      1 => {                                                                    // call-scalar
        let arg = self.ctx.atom(41_i64)?;                                       // the argument goes out as a value, not as text
        assert_eq!(self.conn.call("sdk_ipc_inc", &[arg.as_ref()])?              // a function of one line on the server
            .unbox::<i64>()?, 42);                                              // the type must be right as well
        return Ok(());                                                          // the atom was all of it
      }                                                                         // about the cost of a call over an eval
      2 => (self.conn.eval("sdk_ipc_small")?, SMALL),                           // eval-vector: a kilobyte comes back
      3 => {                                                                    // call-vector
        let arg = self.ctx.atom(SMALL as i64)?;                                 // how many lanes the server shall send
        (self.conn.call("sdk_ipc_return", &[arg.as_ref()])?, SMALL)             // the first SMALL of the fixture
      }                                                                         // as eval-vector, but by a call
      4 => (self.conn.eval("sdk_ipc_bulk")?, self.lanes),                       // eval-bulk: the whole column comes back
      5 => {                                                                    // call-bulk-in
        let arg = self.ctx.array(&self.source, Attr::None)?;                    // the copy into L's memory is part of the cost
        assert_eq!(self.conn.call("sum", &[arg.as_ref()])?.unbox::<i64>()?,     // the server adds up what it got
          self.sum);                                                            // computed here before the clock started
        return Ok(());                                                          // an atom came back, however much went up
      }                                                                         // the only cell that sends much
      TABLE_OP => return self.run_table(full),                                  // eval-table checks its own columns
      _ => unreachable!(),                                                      // main asks for no other cell
    };                                                                          // only the three cells with a vector as reply come here
    let rows = read_rows(&value, &mut self.result, self.span, len)?;            // reading the reply is part of every cell
    if full {                                                                   // the first round of a cell
      for (i, &value) in rows.iter().enumerate() { assert_eq!(value, lane(i)); }// each lane against the formula
    } else {                                                                    // a timed round
      assert_eq!(rows[0], lane(0));                                             // the reply begins as it should
      assert_eq!(rows[len - 1], lane(len - 1));                                 // and ends so
    }                                                                           // what is between was checked once
    Ok(())                                                                      // the reply is freed here, still on the clock
  }                                                                             // the cell's work is complete
  fn benchmark(&mut self, op: usize, warm: usize, count: usize) -> l::Result<(  // all rounds of a cell, and its two output lines
    )> {                                                                        // an error stops the driver as well
    self.run(op, true)?;                                                        // checks every lane, so the timed rounds need not
    for _ in 0..warm { self.run(op, false)?; }                                  // caches, buffers and the server come up to speed
    let start = Instant::now();                                                 // one clock for the block: throughput
    for _ in 0..count { self.run(op, false)?; }                                 // no clock is read between them
    let elapsed = start.elapsed().as_nanos();                                   // divided by count in run.py
    let mut samples = Vec::with_capacity(count);                                // room for all, so that no push allocates
    for _ in 0..count {                                                         // the same rounds again, each with a clock
      let start = Instant::now();                                               // two clock reads are inside each sample
      self.run(op, false)?;                                                     // as in the block above
      samples.push(start.elapsed().as_nanos());                                 // nanoseconds
    }                                                                           // the driver takes median and tail from them
    println!("CASE {} {} {}", NAMES[op], count, elapsed);                       // name, rounds, nanoseconds of the block
    print!("LATENCY");                                                          // the values follow on the same line
    for sample in samples { print!(" {sample}"); }                              // in the order they were taken
    println!();                                                                 // the driver reads whole lines
    Ok(())                                                                      // on to the next cell
  }                                                                             // the buffers are used again there
}                                                                               // the connection is still open
fn main() -> Result<(), Box<dyn Error>> {                                       // exit status 1 and the error's text on failure
  println!("BOOT");                                                             // the driver's clock for the start of a process ends here
  io::stdout().flush()?;                                                        // now, and not when a buffer is full
  let args: Vec<_> = std::env::args().collect();                                // the program's name comes first
  let [_, port, mode, count, warm, bulk_count, bulk_warm, lanes] =              // _ is that name
    args.as_slice() else {                                                      // all seven are needed
    return Err("port mode count warm bulk_count bulk_warm lanes".into());       // run.py is the only caller
  };                                                                            // all are still texts
  let port = port.parse()?; let (endpoint, want) = match mode.as_str() {        // want: the number of the transport, as the server says it
    "tcp" => (Endpoint::Tcp {                                                   // the slowest of the three
        host: b"127.0.0.1", port,                                               // the loopback, even for a server on this machine
      }, 0,),                                                                   // the server's tag for TCP is 0
    "uds" => (Endpoint::UdsPort(port), 1),                                      // a Unix socket, found by the port
    #[cfg(bench_mapped)]                                                        // a build that must not fall back
    "shm" => (Endpoint::Shm(port), 2),                                          // shared memory or an error
    #[cfg(not(bench_mapped))]                                                   // the usual build
    "shm" => (Endpoint::Local(port), 2),                                        // L may choose: shared memory, if both sides can
    _ => return Err("expected tcp, uds, or shm".into()),                        // a mistake in the driver
  };                                                                            // the server is asked below whether it came true
  let count = count.parse()?; let warm = warm.parse()?;                         // rounds of the four small cells
  let bulk_count = bulk_count.parse()?; let bulk_warm = bulk_warm.parse()?;     // and of those that move much
  let lanes: usize = lanes.parse()?;                                            // rows of the bulk vector and of the table
  assert!(lanes >= SMALL && count > 0 && bulk_count > 0);                       // a rate of no rounds would divide by 0
  let mut options = Ipc::new(endpoint);                                         // the login is empty
  options.wire = Wire::V4;                                                      // all clients speak the same format
  options.connect_ms = 5000;                                                    // a server that is up answers at once
  options.io_ms = 30000;                                                        // a big reply on a busy machine may take seconds
  println!("LIB {}", library());                                                // the driver checks that it is the library it built
  let receive_only = std::env::var("L_IPC_BENCH_RECEIVE_ONLY").as_deref() ==    // no upload, for a server that has its own data
    Ok("1");                                                                    // any other value means no
  let table = std::env::var("L_IPC_BENCH_TABLE").as_deref() == Ok("1");         // only the table cell, then
  let source: Vec<i64> = if receive_only {                                      // the upload's data, if there will be one
    Vec::new()                                                                  // no memory for it: PEAK_RSS is a result too
  } else {                                                                      // the call-bulk-in cell needs it
    (0..lanes).map(lane).collect()                                              // made before the clocks start
  };                                                                            // its sum is taken below
  let span = std::env::var("L_IPC_BENCH_ACCESS").as_deref() == Ok("span");      // the same setting as in the other clients
  let result = if span { Vec::new() } else { vec![0; lanes] };                  // the untimed first round writes all of it, so no page fault is timed
  let sum = source.iter().sum(); let begin = Instant::now();                    // the start-up clock runs from here
  let ctx = Ctx::start(Start::Client)?; let started = Instant::now();           // no L is loaded, only the client's part
  let conn = ctx.open(Open::Ipc(options))?; let opened = Instant::now();        // connect, login and the agreement on the format
  let mut client = Client {                                                     // all that the cells use
    ctx: &ctx, conn, source, result, sum, lanes, span,                          // conn moves in, to be closed by close
  };                                                                            // the buffers move in as well
  client.run(0, false)?;                                                        // the first query of the process
  let first = Instant::now();                                                   // the first query is a figure of its own, without the connect
  let actual = client.conn.eval("sdk_ipc_tag[]")?.unbox::<i64>()?;              // the server knows how we are connected
  println!("TRANSPORT {actual}");                                               // 0, 1 or 2, as want
  if want != actual { std::process::exit(77); }                                 // 77 tells the driver: this transport is not to be had
  println!("START 0 {} {} {}", started.duration_since(begin).as_nanos(),        // 0: no import, which is Python's part
    opened.duration_since(begin).as_nanos(),                                    // both count from begin
    first.duration_since(opened).as_nanos());                                   // the first query, with what it had to set up
  #[cfg(bench_scan)]                                                            // only with the C kernel linked in
  client.payload(table, bulk_warm, bulk_count)?;                                // before the cells, while nothing is warm
  let cases = if table {                                                        // the cells that this run is about
    TABLE_OP..TABLE_OP + 1                                                      // the last one alone
  } else if receive_only {                                                      // the server's own vector, and nothing sent
    4..5                                                                        // eval-bulk
  } else {                                                                      // the default
    0..TABLE_OP                                                                 // all but the table
  };                                                                            // a range, in the order of NAMES
  for i in cases {                                                              // a failed one ends the run
    if i >= 4 {                                                                 // bulk cells take longer, so fewer rounds do
      client.benchmark(i, bulk_warm, bulk_count)?;                              // 5, or whatever the driver has asked for
    } else {                                                                    // scalars and short vectors
      client.benchmark(i, warm, count)?;                                        // thousands of rounds
    }                                                                           // its lines are printed
  }                                                                             // the measurements are over
  let take = Instant::now(); let buffers = client.close();                      // the time to disconnect
  drop(ctx);                                                                    // frees what L still holds for the client
  println!("CLOSE {}", take.elapsed().as_nanos());                              // without freeing our own buffers
  #[cfg(target_os = "macos")]                                                   // bytes from getrusage
  if let Some(bytes) = peak_rss() { println!("PEAK_RSS {bytes}"); }             // no line at all if it failed
  #[cfg(target_os = "linux")]                                                   // a file, as rusage may keep the parent's peak
  if let Ok(status) = std::fs::read_to_string("/proc/self/status") {            // without /proc the line is left out
    if let Some(kib) = status.lines().find_map(|line| {                         // the line begins with its name
      line.strip_prefix("VmHWM:")?.split_whitespace().next()?.parse::<u64>()    // the number comes first, then kB
        .ok()                                                                   // a number that does not parse is no peak
    }) {                                                                        // one line has it, if any
      println!("PEAK_RSS {}", kib * 1024);                                      // the driver wants bytes
    }                                                                           // the driver can do without it
  }                                                                             // the two systems print the same line
  drop(buffers);                                                                // freeing them belongs to no figure, so it comes last
  Ok(())                                                                        // exit status 0: every check has passed
}                                                                               // any error above came out as status 1
