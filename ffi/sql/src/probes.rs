//! BPF USDT probes (`provider: lsql`) and lock-free telemetry for `ffi/sql`.

use std::cell::RefCell;                                                         // the report is replaced in place
use std::ffi::CString;                                                          // a tracer reads text up to a zero byte
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};                          // counters that any thread may add to

/// How an L column crossed into Apache Arrow (`lsql:bridge__col` arg4).
#[repr(i64)]                                                                    // a probe sends it as a 64-bit number
#[derive(Copy, Clone, Debug, Eq, PartialEq)]                                    // passed around like a number
pub enum BridgeHow {                                                            // the numbers are what a tracer sees
  ZeroCopyNoNulls = 0,                                                          // Arrow reads L's memory, and no row is null
  ZeroCopyBitmap = 1,                                                           // L's memory too, with a new bitmap of the nulls
  EpochShift = 2,                                                               // copied and converted: dates, times of day, booleans
  DictOrString = 3,                                                             // symbols as a dictionary; text and lists built anew
  StoredDecode = 4,                                                             // L keeps it compressed, so it was decompressed
}                                                                               // the numbers are fixed: probes.bt and probes.d count by them

impl BridgeHow {                                                                // the same ways as words
  pub fn as_str(self) -> &'static str {                                         // the word in `bridge_modes` of `.sql.last[]`
    match self {                                                                // each way has one word
      Self::ZeroCopyNoNulls => "zero_copy",                                     // nothing was copied or added
      Self::ZeroCopyBitmap => "zero_copy_bitmap",                               // only the bitmap is new
      Self::EpochShift => "epoch_shift",                                        // such as days from 2000 to days from 1970
      Self::DictOrString => "dict_or_string",                                   // text in one of its forms, or a list
      Self::StoredDecode => "stored_decode",                                    // whatever its type is
    }                                                                           // a new way must get a word here, or it does not compile
  }                                                                             // `as_str` is the only place where the words are written
}                                                                               // the number goes to a tracer, the word to a user

/// Failure phase reported by `lsql:error` arg1 and `.sql.last[]`.
#[repr(i64)]                                                                    // a plain number for the probes
#[derive(Copy, Clone, Debug, Eq, PartialEq)]                                    // small enough to copy
#[allow(dead_code)]                                                             // None is part of the numbering, but nothing here makes it
pub enum ErrorPhase {                                                           // the numbers a tracer sees; Plan comes before Pushdown in time
  None = 0,                                                                     // the statement worked
  Parse = 1,                                                                    // the text is not SQL, or the call is wrong
  Catalog = 2,                                                                  // a table or view: unknown, of the wrong kind or not allowed
  Pushdown = 3,                                                                 // L failed to filter, aggregate or hand over a table
  Plan = 4,                                                                     // a column, function or type that does not fit
  Exec = 5,                                                                     // the query failed as it ran, or L refused to store it
  Materialize = 6,                                                              // the answer could not become an L table
}                                                                               // a new phase goes to the end: tracing scripts know the numbers

impl ErrorPhase {                                                               // the phases as words
  pub fn as_str(self) -> &'static str {                                         // `status` in `.sql.last[]`, and the word in sql[parse 1:15]
    match self {                                                                // one word for each phase
      Self::None => "ok",                                                       // no phase failed
      Self::Parse => "parse",                                                   // reading the text
      Self::Catalog => "catalog",                                               // finding the tables
      Self::Pushdown => "pushdown",                                             // L's own part of the work
      Self::Plan => "plan",                                                     // choosing how to run it
      Self::Exec => "exec",                                                     // running it
      Self::Materialize => "materialize",                                       // building the answer in L
    }                                                                           // the last word a failed statement can have
  }                                                                             // `.sql.last[]` and the error text agree on the word
}                                                                               // the user reads the word, a tracer gets the number

extern "C" {                                                                    // from c/probes.c: one function to fire each probe
  fn lsql_fire_query__start(                                                    // a statement arrives
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, text, dialect, mode, tables of the call
  fn lsql_fire_query__done(                                                     // it is over, well or not
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, ns, rows, columns, status
  fn lsql_fire_parse__start(                                                    // before a letter of the text is read
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, dialect, length of the text
  fn lsql_fire_parse__done(                                                     // the parser is done
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, ns, rewrites, tables, status
  fn lsql_fire_plan__start(                                                     // the tables are known, planning begins
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, tables
  fn lsql_fire_plan__done(                                                      // the operators are chosen
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, ns, plan text, filters, columns
  fn lsql_fire_pushdown__start(                                                 // L begins with one table
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, table, all columns, those read, filters
  fn lsql_fire_pushdown__done(                                                  // L has handed the table over
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, table, ns, rows before, rows after
  fn lsql_fire_bridge__col(                                                     // one column has crossed to Arrow
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, column, L type, rows, BridgeHow
  fn lsql_fire_exec__start(                                                     // the engine starts to run the plan
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, parallel streams
  fn lsql_fire_exec__done(                                                      // the engine has all rows
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, ns, batches, rows, bytes
  fn lsql_fire_materialize__start(                                              // the answer goes to L
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, rows, columns
  fn lsql_fire_materialize__done(                                               // the answer is an L table
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, ns, rows, bytes, columns made in parallel
  fn lsql_fire_error(                                                           // a statement failed
    a: i64, b: i64, c: i64, d: i64, e: i64);                                    // number, ErrorPhase, message, line, column

  fn lsql_on_query__start() -> i32;                                             // these answer 1 while a tracer listens, else 0
  fn lsql_on_query__done() -> i32;                                              // does one listen for the end of statements
  fn lsql_on_parse__start() -> i32;                                             // for the start of the parser
  fn lsql_on_parse__done() -> i32;                                              // for the parser's time
  fn lsql_on_plan__start() -> i32;                                              // for the start of planning
  fn lsql_on_plan__done() -> i32;                                               // for the plan; its text is made only then
  fn lsql_on_pushdown__start() -> i32;                                          // for the start of L's work on a table
  fn lsql_on_pushdown__done() -> i32;                                           // for the time of that work
  fn lsql_on_bridge__col() -> i32;                                              // for the columns that cross
  fn lsql_on_exec__start() -> i32;                                              // for the start of the engine
  fn lsql_on_exec__done() -> i32;                                               // for the engine's time
  fn lsql_on_materialize__start() -> i32;                                       // for the start of the way back to L
  fn lsql_on_materialize__done() -> i32;                                        // for the time of the way back
  fn lsql_on_error() -> i32;                                                    // for failures
}                                                                               // the linker finds them in the archive that build.rs made

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]                        // only this form of the probes has counters in memory
extern "C" {                                                                    // the data of c/probes.c
  static lsql_probe_sem: [u16; 16];                                             // how many tracers hold each probe; a tracer writes it
}                                                                               // other systems have no such array, so nothing may name it there

macro_rules! probe_on {                                                         // makes the test "does a tracer listen" for one probe
  ($name:ident, $idx:expr, $ext:ident) => {                                     // the test's name, the probe's counter, the C function
    #[inline(always)]                                                           // with no tracer a probe costs little more than this test
    pub fn $name() -> bool {                                                    // true while at least one listens
      #[cfg(all(target_os = "linux", target_arch = "x86_64"))]                  // here one read of memory is enough
      {                                                                         // the form with counters
        unsafe {                                                                // SAFETY: the array lives as long as the plugin, and $idx is below 16
          std::ptr::read_volatile(                                              // read it each time: a tracer may come at any moment
            std::ptr::addr_of!(lsql_probe_sem[$idx])) != 0                      // above zero while the probe is held
        }                                                                       // a stale answer costs one event at most
      }                                                                         // a plain load: no call and no lock
      #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]             // macOS on Arm asks DTrace; elsewhere the answer is no
      {                                                                         // the form without counters
        unsafe { $ext() != 0 }                                                  // SAFETY: the C function takes nothing and only answers
      }                                                                         // the call costs more than a load, but still very little
    }                                                                           // the answer is only a hint: a tracer may go before the probe fires
  };                                                                            // each use gives one public function
}                                                                               // used once for each probe, right below

probe_on!(on_query_start, 0, lsql_on_query__start);                             // the numbers are the probe ids in c/probes.h
probe_on!(on_query_done, 1, lsql_on_query__done);                               // the end of a statement
probe_on!(on_parse_start, 2, lsql_on_parse__start);                             // armed on its own, apart from the end of the parser
probe_on!(on_parse_done, 3, lsql_on_parse__done);                               // the parser ends
probe_on!(on_plan_start, 4, lsql_on_plan__start);                               // planning begins
probe_on!(on_plan_done, 5, lsql_on_plan__done);                                 // the plan is ready
probe_on!(on_pushdown_start, 6, lsql_on_pushdown__start);                       // L begins with a table
probe_on!(on_pushdown_done, 7, lsql_on_pushdown__done);                         // its time leaves out the crossing of the columns
probe_on!(on_bridge_col, 8, lsql_on_bridge__col);                               // a column crossed
probe_on!(on_exec_start, 9, lsql_on_exec__start);                               // the engine begins
probe_on!(on_exec_done, 10, lsql_on_exec__done);                                // the engine ends
probe_on!(on_materialize_start, 11, lsql_on_materialize__start);                // the answer starts to go to L
probe_on!(on_materialize_done, 12, lsql_on_materialize__done);                  // the answer is in L
probe_on!(on_error, 13, lsql_on_error);                                         // a failure

fn cstr_sanitized(s: &str) -> CString {                                         // text for a tracer: it ends at the first zero byte
  if !s.as_bytes().contains(&0) {                                               // nearly every text has none inside
    if let Ok(c) = CString::new(s) {                                            // a copy with a zero byte at its end
      return c;                                                                 // the text as it is
    }                                                                           // it fails only for a zero byte inside
  }                                                                             // the text holds one
  let clean: Vec<u8> = s.bytes()                                                // so that the tracer sees all of the text
    .map(|b| if b == 0 { b' ' } else { b }).collect();                          // a blank stands for each zero byte
  CString::new(clean).unwrap_or_default()                                       // no zero byte is left, so it is never the empty default
}                                                                               // a tracer that prints the text never runs past its end

macro_rules! fire_num {                                                         // makes the function that fires a probe with numbers only
  ($fn_name:ident, $on:ident, $ext:ident,                                       // its name, the test for a tracer, the C function
    ($($arg:ident : $ty:ty),*)                                                  // what the caller passes
    => ($a:expr, $b:expr, $c:expr, $d:expr, $e:expr)) => {                      // the five words that the probe sends
    pub fn $fn_name($($arg: $ty),*) {                                           // called whether a tracer listens or not
      if $on() {                                                                // without one nothing more is done
        unsafe {                                                                // SAFETY: the C function takes five numbers and keeps nothing
          $ext($a as i64, $b as i64, $c as i64, $d as i64, $e as i64)           // every word of a probe has 64 bits
        };                                                                      // the probe has fired
      }                                                                         // an untraced statement goes on right here
    }                                                                           // there is no result, so no caller depends on a tracer
  };                                                                            // the order of the five words is chosen at each use
}                                                                               // without a tracer the words are not even computed

macro_rules! fire_str1 {                                                        // the same for a probe whose second word is text
  ($fn_name:ident, $on:ident, $ext:ident,                                       // the names, as in fire_num
    ($qid:ident : u64, $s:ident : &str, $($arg:ident : $ty:ty),*)               // the statement's number, the text, then numbers
    => ($c:expr, $d:expr, $e:expr)) => {                                        // the last three words; the first two are fixed
    pub fn $fn_name($qid: u64, $s: &str, $($arg: $ty),*) {                      // the text is borrowed from the caller
      if $on() {                                                                // the text is copied only for a tracer
        let cs = cstr_sanitized($s);                                            // it lives until the probe has fired
        unsafe {                                                                // SAFETY: the pointer is good during the call, and C keeps nothing
          $ext($qid as i64, cs.as_ptr() as i64,                                 // the tracer reads the text at this address
            $c as i64, $d as i64, $e as i64)                                    // the numbers that belong to it
        };                                                                      // the tracer has its copy
      }                                                                         // `cs` is freed here, after the tracer has read it
    }                                                                           // its callers need not know about zero bytes
  };                                                                            // the first two words are always the number and the text
}                                                                               // the text is only valid while the probe fires

fire_str1!(fire_query_start, on_query_start, lsql_fire_query__start,            // a statement arrives
  (qid: u64, sql: &str, dialect: i64, mode: i64, bound: usize)                  // dialect: 0 PostgreSQL, 1 ClickHouse; mode: 1 only explains
  => (dialect, mode, bound));                                                   // bound: how many tables came with the call
fire_num!(fire_query_done, on_query_done, lsql_fire_query__done,                // the statement is over
  (qid: u64, dur: u64, rows: usize, cols: usize, st: i64)                       // nanoseconds from the call, and the size of the answer
  => (qid, dur, rows, cols, st));                                               // st: 0, or the ErrorPhase that failed
fire_num!(fire_parse_start, on_parse_start, lsql_fire_parse__start,             // its number ties it to the parse_done that follows
  (qid: u64, dialect: i64, len: usize)                                          // len: bytes of SQL text
  => (qid, dialect, len, 0, 0));                                                // the last two words are not used
fire_num!(fire_parse_done, on_parse_done, lsql_fire_parse__done,                // the statement is read, or refused
  (qid: u64, dur: u64, rw: u64, tbls: usize, st: i64)                           // rw: one bit for each kind of rewrite that was made
  => (qid, dur, rw, tbls, st));                                                 // tbls: tables that the statement names
fire_num!(fire_plan_start, on_plan_start, lsql_fire_plan__start,                // the planner begins
  (qid: u64, tbls: usize)                                                       // tbls: tables that were found in L
  => (qid, tbls, 0, 0, 0));                                                     // three words are not used
fire_str1!(fire_pushdown_start, on_pushdown_start,                              // L begins to read or aggregate a table
  lsql_fire_pushdown__start,                                                    // the C side of it
  (qid: u64, tbl: &str, tot: usize, proj: usize, flt: usize)                    // which table
  => (tot, proj, flt));                                                         // all its columns, those that are used, the filters L applies
fire_str1!(fire_pushdown_done, on_pushdown_done,                                // the table's rows are ready for the engine
  lsql_fire_pushdown__done,                                                     // the C side of that
  (qid: u64, tbl: &str, dur: u64, rin: usize, rout: usize)                      // dur: without the time that the columns took to cross
  => (dur, rin, rout));                                                         // rows of the table, and rows that are left
fire_str1!(fire_bridge_col, on_bridge_col, lsql_fire_bridge__col,               // one column is an Arrow array now
  (qid: u64, col: &str, lt: i64, rows: usize, how: BridgeHow)                   // col: "table.column"; lt: the number of its L type
  => (lt, rows, how as i64));                                                   // lent, converted or decompressed
fire_num!(fire_exec_start, on_exec_start, lsql_fire_exec__start,                // the engine begins
  (qid: u64, parts: usize)                                                      // parts: streams that may run beside each other
  => (qid, parts, 0, 0, 0));                                                    // nothing else is known yet
fire_num!(fire_exec_done, on_exec_done, lsql_fire_exec__done,                   // the engine has every row of the answer
  (qid: u64, dur: u64, batches: usize, rows: usize, bytes: usize)               // the rows come in batches
  => (qid, dur, batches, rows, bytes));                                         // bytes: the size of the rows in Arrow
fire_num!(fire_materialize_start, on_materialize_start,                         // the way back to L begins
  lsql_fire_materialize__start,                                                 // the C function for it
  (qid: u64, rows: usize, cols: usize)                                          // the size of the answer
  => (qid, rows, cols, 0, 0));                                                  // two words stay zero
fire_num!(fire_materialize_done, on_materialize_done,                           // the answer is a table of L
  lsql_fire_materialize__done,                                                  // the C function for that
  (qid: u64, dur: u64, rows: usize, bytes: usize, par: usize)                   // bytes: written into L
  => (qid, dur, rows, bytes, par));                                             // par: columns that were made in parallel

pub fn fire_plan_done(                                                          // written out, for its text is the third word
  qid: u64,                                                                     // the statement's number
  dur_ns: u64,                                                                  // time for the engine's rules and the choice of operators
  plan_text: impl FnOnce() -> String,                                           // makes the text of the plan, if it is wanted
  pushed_filters: usize,                                                        // filters that L applied
  pushed_cols: usize,                                                           // columns that were read from L
) {                                                                             // nothing is answered
  if on_plan_done() {                                                           // a plan can be long, so only for a tracer
    let txt = plan_text();                                                      // the operators as text
    let cs = cstr_sanitized(&txt);                                              // in the form that a tracer reads
    unsafe {                                                                    // SAFETY: `cs` outlives the call, and C keeps no pointer
      lsql_fire_plan__done(                                                     // in the order that README.md lists
        qid as i64,                                                             // joins it to the statement's other probes
        dur_ns as i64,                                                          // nanoseconds
        cs.as_ptr() as i64,                                                     // the address of the plan's text
        pushed_filters as i64,                                                  // over all tables
        pushed_cols as i64,                                                     // over all tables as well
      );                                                                        // the plan has been sent
    }                                                                           // C keeps none of the five words
  }                                                                             // the plan's text is freed again
}                                                                               // the plan is not turned into text for nobody

pub fn fire_error(                                                              // a statement has failed
  qid: u64, phase: ErrorPhase, msg: &str, line: u64, col: u64) {                // where in the text; 0 and 0 when that is not known
  if on_error() {                                                               // failures are counted elsewhere, traced or not
    let cs = cstr_sanitized(msg);                                               // the full message, also where L raises a short one
    unsafe {                                                                    // SAFETY: the message is not freed before the call returns
      lsql_fire_error(qid as i64, phase as i64, cs.as_ptr() as i64,             // which statement, how far it came, why
        line as i64, col as i64);                                               // the place in the SQL text
    }                                                                           // the failure has been sent
  }                                                                             // `msg` itself was never changed
}                                                                               // counting it in STATS is left to the caller

static NEXT_QID: AtomicU64 = AtomicU64::new(1);                                 // so 0 in a report means that no statement ran
pub fn next_qid() -> u64 {                                                      // the number of a new statement
  NEXT_QID.fetch_add(1, Relaxed)                                                // no two statements of a process share one
}                                                                               // a number says nothing about the order in which statements end

macro_rules! define_stats {                                                     // the counters are named once, below
  ($($field:ident),+ $(,)?) => {                                                // a list of names
    pub struct Stats {                                                          // one counter for each name
      $(pub $field: AtomicU64),+                                                // threads add to it without a lock
    }                                                                           // its fields are public: other modules add to them directly
    impl Stats {                                                                // what can be done with all counters at once
      const fn new() -> Self {                                                  // const, so that a static can hold them
        Self { $($field: AtomicU64::new(0)),+ }                                 // all start at 0
      }                                                                         // it runs at compile time, not at load
      pub fn reset(&self) {                                                     // for `.sql.reset`
        $(self.$field.store(0, Relaxed);)+                                      // each back to 0
      }                                                                         // not one step: a statement that runs may count in between
      pub fn snapshot(&self) -> Vec<(&'static str, i64)> {                      // names and values for `.sql.stat[]`
        vec![$((stringify!($field),                                             // the name as it is written below
          self.$field.load(Relaxed) as i64)),+]                                 // the value as a long of L
      }                                                                         // in the order of the list below
    }                                                                           // only the loops over all counters have to be made
  };                                                                            // a comma after the last name is allowed
}                                                                               // a counter cannot be left out of reset or snapshot

define_stats!(                                                                  // the order here is the order in `.sql.stat[]`
  queries, errors,                                                              // statements begun, and those that failed
  parse_ns, pushdown_ns, bridge_ns, plan_ns,                                    // nanoseconds: parser, L's scans, columns to Arrow, planner
  exec_ns, materialize_ns,                                                      // and the engine's run, and the answers into L
  zero_copy_cols, bitmap_cols, epoch_cols,                                      // columns lent, lent with a bitmap, converted
  dict_cols, decoded_cols,                                                      // columns made into text or lists, and decompressed
  pushed_filters,                                                               // conditions that L applied
  pushed_aggs, rows_in, rows_out,                                               // aggregates done by L, rows the engine got, rows given to L
);                                                                              // a new name at the end keeps the places of the others

impl Stats {                                                                    // and one method that is not made by the macro
  pub fn record_bridge(&self, how: BridgeHow) {                                 // counts a column that crossed
    let ctr = match how {                                                       // every way has its own counter
      BridgeHow::ZeroCopyNoNulls => &self.zero_copy_cols,                       // lent as it is
      BridgeHow::ZeroCopyBitmap => &self.bitmap_cols,                           // lent, and it may have nulls
      BridgeHow::EpochShift => &self.epoch_cols,                                // converted value by value
      BridgeHow::DictOrString => &self.dict_cols,                               // symbols, text and lists
      BridgeHow::StoredDecode => &self.decoded_cols,                            // compressed in L
    };                                                                          // no way is without a counter: the compiler checks it
    ctr.fetch_add(1, Relaxed);                                                  // one column more
  }                                                                             // called once for each column of a scan
}                                                                               // `reset`, `snapshot` and `new` come from the macro

pub static STATS: Stats = Stats::new();                                         // one set of counters for the whole process

#[derive(Clone, Debug, Default)]                                                // by default empty: what `.sql.last[]` shows at first
pub struct LastQueryReport {                                                    // what `.sql.last[]` tells about the latest statement
  pub qid: u64,                                                                 // the number that its probes carry
  pub dialect: String,                                                          // pg or ch
  pub sql: String,                                                              // the text as the caller wrote it
  pub normalized: String,                                                       // the text as it was planned
  pub status: String,                                                           // ok, or the phase that failed
  pub error: String,                                                            // the full message, empty if it worked
  pub line: u64,                                                                // where the error is in the text, 0 if not known
  pub col: u64,                                                                 // the column in that line
  pub parse_us: f64,                                                            // microseconds, like every time below
  pub pushdown_us: f64,                                                         // L's filters and aggregates
  pub bridge_us: f64,                                                           // columns from L to Arrow
  pub plan_us: f64,                                                             // the statement's own plan, before the engine's rules
  pub exec_us: f64,                                                             // the engine's run
  pub materialize_us: f64,                                                      // the answer into L
  pub total_us: f64,                                                            // from the call to the answer or the error
  pub rows_in: u64,                                                             // rows that the tables gave to the engine, after L's filters
  pub rows_out: u64,                                                            // rows of the answer, or rows written
  pub cols_out: u64,                                                            // and the columns of those rows
  pub pushed_tables: Vec<String>,                                               // one name for each scan of a table
  pub pushed_exprs: Vec<String>,                                                // what L ran for that scan
  pub bridge_cols: Vec<String>,                                                 // each column that crossed, as "table.column"
  pub bridge_modes: Vec<String>,                                                // the word of BridgeHow for each of them
  pub physical_plan: String,                                                    // the operators that ran, as text
}                                                                               // all in owned text: it outlives the statement

thread_local! {                                                                 // each thread has a report of its own, so there is no lock
  static LAST_REPORT: RefCell<LastQueryReport> =                                // only the latest one is kept
    RefCell::new(LastQueryReport::default());                                   // empty until a statement has run
}                                                                               // a statement on another thread cannot be seen here

pub fn set_last_report(report: LastQueryReport) {                               // at the end of a statement, good or bad
  LAST_REPORT.with(|cell| *cell.borrow_mut() = report);                         // the one before is dropped
}                                                                               // also after an error, with the phase in `status`
pub fn get_last_report() -> LastQueryReport {                                   // for `.sql.last[]`
  LAST_REPORT.with(|cell| cell.borrow().clone())                                // a copy, so the report can be read again
}                                                                               // one that never ran a statement has the empty report
pub fn clear_last_report() {                                                    // `.sql.reset` forgets the statement too
  LAST_REPORT.with(|cell|                                                       // on this thread
    *cell.borrow_mut() = LastQueryReport::default());                           // back to the empty report
}                                                                               // `.sql.reset` clears STATS beside it

#[cfg(test)]                                                                    // not part of the plugin
mod tests {                                                                     // these run without L and without a tracer
  use super::*;                                                                 // everything above

  #[test]                                                                       // both halves of this file in one test
  fn probes_unarmed_and_stats_roundtrip() {                                     // probes that nobody holds do no harm, and columns are counted
    let qid = next_qid();                                                       // one number for all of the calls
    fire_query_start(qid, "SELECT 1", 0, 0, 0);                                 // PostgreSQL, to be run, no tables with the call
    fire_parse_start(qid, 0, 8);                                                // eight bytes of text
    fire_parse_done(qid, 100, 0, 0, 0);                                         // no rewrite, no table, no error
    fire_plan_start(qid, 0);                                                    // a plan without tables
    fire_plan_done(qid, 200, || "EmptyExec".into(), 0, 0);                      // the text is made only if a tracer listens
    fire_pushdown_start(qid, "t", 4, 2, 1);                                     // two of four columns, one filter
    fire_pushdown_done(qid, "t", 50, 100, 10);                                  // ten of a hundred rows are left
    fire_bridge_col(qid, "t.x", 7, 10,                                          // ten rows of L type 7, which is long
      BridgeHow::ZeroCopyNoNulls);                                              // lent without nulls
    fire_exec_start(qid, 4);                                                    // four streams
    fire_exec_done(qid, 300, 1, 10, 80);                                        // one batch of ten rows, 80 bytes
    fire_materialize_start(qid, 10, 1);                                         // ten rows, one column
    fire_materialize_done(qid, 40, 10, 80, 0);                                  // no column was made in parallel
    fire_error(qid, ErrorPhase::Parse, "bad", 1, 8);                            // line 1, column 8
    fire_query_done(qid, 690, 10, 1, 0);                                        // getting here is the test: nothing crashed

    STATS.reset();                                                              // start from zero
    STATS.record_bridge(BridgeHow::ZeroCopyNoNulls);                            // one column lent
    STATS.record_bridge(BridgeHow::StoredDecode);                               // one decompressed
    let snap = STATS.snapshot();                                                // what `.sql.stat[]` would show
    assert_eq!(snap[8], ("zero_copy_cols", 1));                                 // the ninth name, and its one column
    assert_eq!(snap[12], ("decoded_cols", 1));                                  // the thirteenth, also with one
  }                                                                             // the probes and the counters share no state
}                                                                               // only a real tracer can show that a probe fires
