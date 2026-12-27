//! Where DataFusion runs: its worker threads and their stacks, the memory limit, and the way a query stops.
//! Planning and execution both run on the workers. L's interpreter thread only waits, so it can answer Ctrl-C.

use datafusion::arrow::array::{                                                 // what a symbol column is made of
  new_empty_array, new_null_array, Array, ArrayRef, AsArray,                    // in every form
  DictionaryArray, FixedSizeListArray, Int32Array, LargeListArray, ListArray,   // its names and places together, and what holds others
  MapArray, OffsetSizeTrait, StringArray, StringBuilder, StringViewArray,       // its names
  StructArray};                                                                 // and structs
use datafusion::arrow::buffer::OffsetBuffer;                                    // where each list begins
use datafusion::arrow::compute::{cast, take};                                   // another form of a column, and chosen rows
use datafusion::arrow::datatypes::{DataType, Field, Int32Type};                 // the type of a condition, and of a place
use datafusion::common::config::ConfigOptions;                                  // settings a function may read
use datafusion::common::{exec_err, HashMap};                                    // an error while a query runs
use datafusion::common::tree_node::{Transformed, TreeNode};                     // the walk that wraps the joins
use datafusion::error::DataFusionError;                                         // the pool's refusal
use datafusion::execution::disk_manager::{DiskManagerBuilder, DiskManagerMode}; // spilling to disk, turned off
use datafusion::execution::memory_pool::{                                       // the pool DataFusion asks
  MemoryLimit, MemoryPool, MemoryReservation};                                  // its limit, its calls, and one operator's share
use datafusion::execution::runtime_env::{RuntimeEnv, RuntimeEnvBuilder};        // where a session finds its pool
use datafusion::logical_expr::{                                                 // functions made here
  create_udf, sort_properties::ExprProperties, Aggregate, ColumnarValue, Expr,  // one around a join's condition, two around a sort
  ExprSchemable, LogicalPlan, Projection, ScalarFunctionArgs,                   // or an array_agg
  ScalarFunctionImplementation, ScalarUDF, ScalarUDFImpl, Signature,            // with what the planner knows of them
  SimpleScalarUDF, Volatility};                                                 // and the parts of a plan
use datafusion::physical_expr::expressions::Column;                             // a column read by its number
use datafusion::physical_expr::{                                                // expressions over batches
  LexOrdering, PhysicalExpr, PhysicalSortExpr, ScalarFunctionExpr};             // the keys of a sort, and a function's call
use datafusion::physical_plan::coalesce_partitions::CoalescePartitionsExec;     // all parts one after the other
use datafusion::physical_plan::coop::CooperativeExec;                           // a node that lets its task be cancelled
use datafusion::physical_plan::filter::FilterExec;                              // rows that a condition keeps
use datafusion::physical_plan::limit::{GlobalLimitExec, LocalLimitExec};        // the first rows of all parts, or of each
use datafusion::physical_plan::projection::ProjectionExec;                      // the operator for computed columns
use datafusion::physical_plan::sorts::sort::SortExec;                           // a sort
use datafusion::physical_plan::sorts::sort_preserving_merge::{                  // sorted parts
  SortPreservingMergeExec as Merge};                                            // made one
use datafusion::physical_plan::ExecutionPlan;                                   // the nodes it wraps
use crate::bridge::l_type_to_arrow;                                             // the type of a symbol column
use crate::catalog::LScanPlan;                                                  // the operator that reads a table
use l::sys::{L_SYM, L_VECTOR};                                                  // what L calls it
use l::Conn;                                                                    // the interpreter's own connection
use sqlparser::keywords::Keyword;                                               // AND and OR
use sqlparser::tokenizer::{Token, TokenWithSpan};                               // what `levels` counts
use std::alloc::{GlobalAlloc, Layout, System};                                  // the counted heap
use std::any::Any;                                                              // asks an operator what it is
use std::collections::HashSet;                                                  // names, each once
use std::future::Future;                                                        // work for a worker
use std::hint::black_box;                                                       // keeps a call that seems useless
use std::ops::Deref;                                                            // reading through `Far`
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};                        // the two memory words
use std::sync::mpsc::{channel, RecvTimeoutError};                               // the end-of-work signal
use std::sync::{Arc, Mutex, OnceLock, RwLock};                                  // the shared runtime, what is set once, and what grows
use std::time::Duration;                                                        // the length of one wait
use tokio::runtime::{Builder, Runtime};                                         // the worker threads

/// How deep one statement may nest: 16,384 AND or OR terms, or as many tokens of a chain like `a + 1 + 1`,
/// whose planning time grows with the square of its length.
pub const MAX_LEVELS: usize = 16_384;                                           // the views of a query together may have as many
/// A worker's stack: room for the views of a query and the query itself, each `MAX_LEVELS` deep.
/// It is address space only. A page is used once a query reaches it.
const STACK: usize = 128 << 20;                                                 // 4 KB for each token of both

/// The plugin's heap, counted, because DataFusion charges its pool for some operators only.
pub struct Counted;                                                             // it has no state: the two counters below are the books
static LIVE: AtomicUsize = AtomicUsize::new(0);                                 // bytes the plugin holds now
static LIMIT: AtomicUsize = AtomicUsize::new(usize::MAX);                       // bytes it may hold during this query

// SAFETY: every call goes to `System` unchanged; the counter never touches the memory.
unsafe impl GlobalAlloc for Counted {                                           // the calls every allocation goes through
  unsafe fn alloc(&self, l: Layout) -> *mut u8 {                                // a new block
    LIVE.fetch_add(l.size(), Relaxed);                                          // a refused block ends the process, so there is nothing to undo
    System.alloc(l)                                                             // the real allocation
  }                                                                             // null, if there is none, goes on to Rust's own handler
  unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {                         // kept apart so that fresh pages stay untouched
    LIVE.fetch_add(l.size(), Relaxed);                                          // count it
    System.alloc_zeroed(l)                                                      // the real allocation
  }                                                                             // zeroed pages count at once, though nobody has touched them
  unsafe fn dealloc(&self, p: *mut u8, l: Layout) {                             // a block's end
    LIVE.fetch_sub(l.size(), Relaxed);                                          // uncount it
    System.dealloc(p, l)                                                        // the real release
  }                                                                             // for a moment the count is too low here, as it is too high in `alloc`
  unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {        // growth in place where the system can
    LIVE.fetch_add(n.wrapping_sub(l.size()), Relaxed);                          // wraps back to a decrease when the block shrinks
    System.realloc(p, l, n)                                                     // the real change
  }                                                                             // a move by the system is not counted twice
}                                                                               // the counters see Rust's allocations only, not L's

#[global_allocator]                                                             // Rust allocates through this one
static HEAP: Counted = Counted;                                                 // every Rust allocation of this library

/// Whether `extra` more bytes fit in the limit, and the system would give them: L's own error text if not. Rust knows no error for a block that is
/// refused, the process ends: so whoever knows the size of a large block asks here first.
pub fn room(extra: usize) -> Result<(), String> {                               // before a large copy, and with 0 while a query runs
  let ok = LIVE.load(Relaxed).saturating_add(extra) <= LIMIT.load(Relaxed);     // what is held plus what is asked
  let given = || Layout::array::<u8>(extra).is_ok_and(|l| {                     // nothing is written to it, so it costs no memory
    // SAFETY: `l` has a size, and the block goes back at once with the same layout.
    let p = black_box(unsafe { System.alloc(l) });                              // without this the compiler may leave both calls out
    if !p.is_null() { unsafe { System.dealloc(p, l) } }                         // it is there
    !p.is_null()                                                                // or it is not
  });                                                                           // one call into the system, or none for a small one
  (ok && (extra == 0 || given())).then_some(())                                 // both
    .ok_or_else(|| "wsfull".to_string())                                        // the name L gives this error
}                                                                               // a guess, not a promise: others may allocate meanwhile
/// About how many bytes L needs for a column. A symbol is one word there, and its name is in L already or shared by all rows; with the names
/// counted, a table's one array of them came in once for each batch, and answers that fit were refused.
pub fn size(c: &ArrayRef) -> usize {                                            // for `room`, before the copy
  match c.data_type() {                                                         // by its type
    DataType::Dictionary(..) => 8 * c.len(),                                    // symbols
    DataType::List(_) => {                                                      // lists of anything
      let (l, o) = (c.as_list::<i32>(), c.as_list::<i32>().offsets());          // where each begins
      let (a, z) = (o[0] as usize, o[c.len()] as usize);                        // the items of these rows
      let v = l.values().slice(a, z - a);                                       // and of no others
      8 * c.len() + match v.as_dictionary_opt::<Int32Type>()                    // a word for each list
        .and_then(|d| d.downcast_dict::<StringArray>()) {                       // its items may be symbols
        Some(d) => d.into_iter().flatten().map(|s|                              // in a list L keeps each as text of its own
          (s.len() + 32).next_power_of_two()).sum(),                            // in a block of L's heap, with a head of 32 bytes
        None => size(&v),                                                       // anything else as in a column
      }                                                                         // a null is one shared empty text
    }                                                                           // and its items
    DataType::LargeList(i) | DataType::FixedSizeList(i, _) =>                   // the other two layouts
      cast(c, &DataType::List(Arc::clone(i))).map_or(0, |l| size(&l)),          // are brought into the usual one for L as well
    DataType::Struct(_) =>                                                      // a dictionary in each row
      c.as_struct().columns().iter().map(size).sum(),                           // made of the vectors of its fields
    _ => c.to_data().get_slice_memory_size().unwrap_or(0),                      // numbers, text, times: as they are here
  }                                                                             // an estimate, as the headers of small lists are not in it
}                                                                               // never more than the rows have

/// DataFusion's memory pool. It keeps no books: it looks at the real heap, where a lent column costs nothing.
#[derive(Debug)]                                                                // the pool must be printable
struct Pool;                                                                    // no state of its own
impl std::fmt::Display for Pool {                                               // the trait asks for it
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {          // one word is enough
    f.write_str("l")                                                            // the pool's name
  }                                                                             // L's messages never print it
}                                                                               // DataFusion puts the name into its own errors only
impl MemoryPool for Pool {                                                      // the calls DataFusion's operators make
  fn name(&self) -> &str { "l" }                                                // the name DataFusion shows
  fn grow(&self, _: &MemoryReservation, _: usize) {}                            // the heap has counted it already
  fn shrink(&self, _: &MemoryReservation, _: usize) {}                          // the heap uncounts it when it is freed
  fn try_grow(                                                                  // an operator asks for more
    &self, _: &MemoryReservation, _: usize                                      // the figures are not used
  ) -> datafusion::error::Result<()> {                                          // yes, or an error that ends the query
    room(0).map_err(DataFusionError::ResourcesExhausted)                        // its figure repeats lent columns, so the heap decides
  }                                                                             // lets the operator try with less, or fail with `wsfull`
  fn reserved(&self) -> usize { LIVE.load(Relaxed) }                            // what is held now
  fn memory_limit(&self) -> MemoryLimit {                                       // asked by operators that adapt to it
    MemoryLimit::Finite(LIMIT.load(Relaxed))                                    // what may be held
  }                                                                             // L may change `-w` between two statements
}                                                                               // no reservation is ever recorded

/// The resources of one session: L's memory limit, and no spilling to disk behind the user's back.
pub fn env() -> Result<Arc<RuntimeEnv>, String> {                               // made anew for each session
  let disk = DiskManagerBuilder::default()                                      // where operators would spill
    .with_mode(DiskManagerMode::Disabled);                                      // too big is an error, never a temporary file
  RuntimeEnvBuilder::new().with_memory_pool(Arc::new(Pool))                     // the heap's own count
    .with_disk_manager_builder(disk)                                            // and no disk
    .build_arc().map_err(|e| format!("sql runtime: {e}"))                       // nothing here touches the disk or the network
}                                                                               // cheap: it opens nothing

static RUNTIME: Mutex<Option<Arc<Runtime>>> = Mutex::new(None);                 // the workers, kept between queries

/// Read L's `-s` and `-w`, set the memory limit, and return as many workers as `-s` says (at least one).
pub fn runtime(conn: &mut Conn<'_>) -> Result<Arc<Runtime>, String> {           // called at the start of each statement
  let mut w = [0i64; 4];                                                        // threads, bytes L uses, its limit (0: none), all memory
  conn.eval(b"\"j\"$(system\"s\"),.Q.w[]`used`wmax`mphy")                       // one trip to L
    .and_then(|v| v.read(0, &mut w))                                            // the four numbers
    .map_err(|e| format!("sql limits: {e}"))?;                                  // it has no reason to fail
  let cap = if w[2] > 0 { w[2] } else { w[3] / 4 * 3 };                         // without -w: three quarters of the machine
  LIMIT.store(cap.saturating_sub(w[1]).max(0) as usize, Relaxed);               // L's own data is inside the same limit
  let n = w[0].unsigned_abs().max(1) as usize;                                  // -s 0 is one thread; a negative -s counts processes
  let mut slot = RUNTIME.lock().map_err(|_| "sql runtime lock".to_string())?;   // held for these few lines only
  if let Some(rt) = slot.as_ref()                                               // there are workers already
    .filter(|rt| rt.metrics().num_workers() == n) {                             // the width has not changed
    return Ok(Arc::clone(rt));                                                  // use the same threads again
  }                                                                             // no workers yet, or another number of them
  let rt = Builder::new_multi_thread().worker_threads(n)                        // one for each of L's threads
    .thread_stack_size(STACK).thread_name("lsql-worker")                        // deep plans, and a name for debuggers
    .build().map_err(|e| format!("sql runtime init: {e}"))?;                    // start n threads
  Ok(Arc::clone(slot.insert(Arc::new(rt))))                                     // the old ones end when their last user lets go
}                                                                               // the lock is free while the statement runs

/// Wait until no task is left, so that a failed query's memory is free again when its error is raised.
/// Call it when the query's plan is gone: a plan owns some of its tasks.
pub fn settle() {                                                               // called after an error
  let rt = RUNTIME.lock().ok().and_then(|slot| slot.clone());                   // the workers, if any query has run
  while rt.as_ref().is_some_and(|rt| rt.metrics().num_alive_tasks() > 0) {      // batches, and the drops of `Far`
    std::thread::sleep(Duration::from_micros(20));                              // each ends with its batch
  }                                                                             // all tasks have ended
}                                                                               // L can take the memory now

/// Run `work` on a worker and wait for it. Ctrl-C and the memory limit end the wait with an error;
/// the worker then stops at its next batch, and whoever lent it columns waits for that (`QueryArena`).
pub fn on_worker<T: Send + 'static>(                                            // L waits here, a worker works
  rt: &Runtime,                                                                 // the workers
  conn: &mut Conn<'_>,                                                          // where L reports a pending Ctrl-C
  work: impl Future<Output = Result<T, String>> + Send + 'static,               // it may not touch L
) -> Result<T, String> {                                                        // the work's own answer or error
  let (tx, done) = channel::<()>();                                             // nothing is sent: the sender's end is the signal
  let task = rt.spawn(async move {                                              // hand the work over
    let _tx = tx;                                                               // dropped after the work, also when it panics or is cancelled
    work.await                                                                  // the work itself
  });                                                                           // a panic drops `tx` too, so nobody waits for ever
  while done.recv_timeout(Duration::from_millis(10))                            // look up every 10 ms
    == Err(RecvTimeoutError::Timeout) {                                         // still running
    let live = conn.eval(b"do[1;0]")                                            // does nothing, but raises 'stop if it was asked for
      .map_err(|e| String::from_utf8_lossy(&e.message).into_owned());           // L's own word
    if let Err(e) = live.and_then(|_| room(0)) {                                // stopped, or over the limit
      task.abort();                                                             // cancel at the next batch
      return Err(e);                                                            // `stop` or `wsfull`
    }                                                                           // no reason to stop
  }                                                                             // the work is over
  rt.block_on(task).unwrap_or_else(|e| Err(format!("sql worker: {e}")))         // a panic is an error here
}                                                                               // a cancelled task never comes here: it returned above

/// A value that ends on a worker, for plans whose drop recurses deeper than L's own stack allows.
pub struct Far<T: Send + 'static>(Option<T>, Arc<Runtime>);                     // the value, and the workers that will drop it
impl<T: Send + 'static> Far<T> {                                                // made here, dropped there
  /// Hold `v` here; its drop runs there.
  pub fn new(v: T, rt: &Arc<Runtime>) -> Self { Self(Some(v), Arc::clone(rt)) } // the runtime lives as long as the value
}                                                                               // cloning the handle keeps the threads alive for the drop
impl<T: Send + 'static> Deref for Far<T> {                                      // read it as if it were local
  type Target = T;                                                              // the value's own type
  fn deref(&self) -> &T { self.0.as_ref().expect("set until drop") }            // only `drop` takes it
}                                                                               // the option is only for taking it once
impl<T: Send + 'static> Drop for Far<T> {                                       // the end of its scope
  fn drop(&mut self) {                                                          // hand it over
    let v = self.0.take();                                                      // the value itself
    self.1.spawn(async move { drop(v) });                                       // nobody waits, except the arena if columns are inside
  }                                                                             // the drop has been handed over
}                                                                               // so the last drop of a plan never happens on L's thread

/// Make every join and every sort a place where its task can be cancelled: a join can turn a few batches into billions of rows
/// without returning to the scheduler, and a sort hands on all its rows without returning to it. The wrapper returns to it after
/// 128 batches, 8.4 million rows, not after each: a shorter sort below an operator that reads all its input first, such as a
/// window, still runs to its end. At the top of a plan the answer is taken batch by batch with a look whether the query still goes on
/// (lib.rs), and a sort that carries symbols looks at each of its batches (`names`).
pub fn cancellable(                                                             // the last change before the plan runs
  plan: Arc<dyn ExecutionPlan>                                                  // the operators as planned
) -> datafusion::error::Result<Arc<dyn ExecutionPlan>> {                        // the same, with joins and sorts wrapped
  plan.transform_up(|p| {                                                       // children first
    let (n, any) = (p.name(), p.as_ref() as &dyn Any);                          // the kind of operator
    let wrap = n.ends_with("JoinExec") || n.starts_with("Sort");                // every kind of join, a sort and the merge of sorted parts
    let p = if let Some(s) = any.downcast_ref::<SortExec>() {                   // a sort, whole or of the first rows only
      placed(&p, s.input(), s.expr(), |k, i| Arc::new(                          // its symbol columns go through as places
        SortExec::new(k, i).with_fetch(s.fetch())                               // the same sort
          .with_preserve_partitioning(s.preserve_partitioning())))?             // of each part or of all
    } else if let Some(m) = any.downcast_ref::<Merge>() {                       // sorted parts become one
      placed(&p, m.input(), m.expr(), |k, i| Arc::new(                          // the same for a merge
        Merge::new(k, i).with_fetch(m.fetch())))?                               // with its limit
    } else {                                                                    // any other kind of operator
      p                                                                         // goes on unchanged
    };                                                                          // a sort without a symbol column is unchanged as well
    Ok(if wrap {                                                                // one of those
      Transformed::yes(                                                         // the operator, wrapped
        Arc::new(CooperativeExec::new(p)) as Arc<dyn ExecutionPlan>)            // each batch uses up a part of the task's turn
    } else {                                                                    // any other kind of operator
      Transformed::no(p)                                                        // unchanged
    })                                                                          // the batches are the same either way
  })                                                                            // every operator has been seen
  .map(|t| t.data)                                                              // the plan alone
}                                                                               // for a plan without a join or a sort nothing changes

/// Whether every batch of a column brings the same array of names: it comes from one read of one table, which is one batch cut in slices.
fn one(p: &Arc<dyn ExecutionPlan>, i: usize) -> bool {                          // column i of an operator's rows
  let (any, inner) = (p.as_ref() as &dyn Any, p.children());                    // what it is and what it reads
  if let Some(j) = any.downcast_ref::<ProjectionExec>() {                       // a projection: its columns are expressions
    let e = &j.expr()[i].expr;                                                  // this one
    let call = e.downcast_ref::<ScalarFunctionExpr>()                           // or one of the two functions around a sort, see `names`
      .filter(|f| ["place", "named"].contains(&f.name())).map(|f| &f.args()[0]);// which read one column
    let t = coded(j.schema().field(i).data_type(), true);                       // what its symbols are as places
    call.unwrap_or(e).downcast_ref::<Column>().is_some_and(|c|                  // a column passed on as it is
      call.is_some() && t.as_ref() == Some(inner[0].schema()                    // or made of places by `named`
        .field(c.index()).data_type())                                          // which gives every batch the names that it has kept
      || one(inner[0], c.index()))                                              // is what it was below
  } else if let Some(f) = any.downcast_ref::<FilterExec>() {                    // a join puts one over the read; it keeps the array of names, but for lists of which few rows stay
    one(inner[0], f.projection().as_ref().map_or(i, |p| p[i]))                  // it may leave columns out
  } else {                                                                      // operators that hand on their input's rows
    any.is::<LScanPlan>() || (any.is::<CooperativeExec>()                       // a read, or one that changes no array
      || any.is::<SortExec>() || any.is::<Merge>()                              // a sort gets places in and hands places on
      || any.is::<CoalescePartitionsExec>()                                     // the parts of one read are slices of it as well
      || any.is::<GlobalLimitExec>() || any.is::<LocalLimitExec>())             // these cut slices
      && one(inner[0], i)                                                       // the column is what it was below
  }                                                                             // any other operator may make new arrays
}                                                                               // so for its columns the answer is no

/// A type as `coded` and `items` read it: three layouts have a plainer one with the same rows, and any dictionary of text is a symbol column.
fn flat(t: &DataType) -> DataType {                                             // the outermost layer alone
  match t {                                                                     // SQL can make each of them with arrow_cast
    DataType::ListView(f) => DataType::List(Arc::clone(f)),                     // its rows may lie anywhere among the items
    DataType::LargeListView(f) => DataType::LargeList(Arc::clone(f)),           // with 64-bit places
    DataType::RunEndEncoded(_, f) => f.data_type().clone(),                     // a value for each row
    DataType::Dictionary(_, v) if v.is_string() =>                              // other keys or another kind of text
      l_type_to_arrow(L_VECTOR, L_SYM, None),                                   // the array of names is shared by the cast
    t => t.clone(),                                                             // any other type is plain already
  }                                                                             // `cast` goes there and back
}                                                                               // its fields and items come later

/// The type that a column has inside a sort or an array_agg if there are symbols in it, at any depth, see `names`. None if there are none.
/// Arrow joins the values of any dictionary batch by batch, such as the lengths of all names in length(s): these go through as plain values.
fn coded(t: &DataType, one: bool) -> Option<DataType> {                         // asked for every column that is carried
  let of = |f: &Arc<Field>| coded(f.data_type(), one)                           // a field, or the items of a list
    .map(|c| Arc::new(f.as_ref().clone().with_data_type(c)));                   // under the same name, null where it was
  match flat(t) {                                                               // by its type alone
    DataType::List(f) => of(&f).map(DataType::List),                            // a list of what its items become
    DataType::LargeList(f) => of(&f).map(DataType::LargeList),                  // the same
    DataType::FixedSizeList(f, n) =>                                            // as many items in each row
      of(&f).map(|f| DataType::FixedSizeList(f, n)),                            // the same
    DataType::Map(f, o) => of(&f).map(|f| DataType::Map(f, o)),                 // its entries are a struct of key and value
    DataType::Struct(fs) => fs.iter().any(|f| of(f).is_some()).then(||          // one field with symbols is enough
      DataType::Struct(fs.iter()                                                // all fields
        .map(|f| of(f).unwrap_or_else(|| Arc::clone(f))).collect())),           // the others stay
    DataType::Dictionary(_, v) => Some(if !v.is_string() { *v }                 // a plain value for each row
      else if one { DataType::Int32 }                                           // a place among the names that all batches share
      else { DataType::Utf8View }),                                             // 16 bytes: the name, or where it lies among those of its batch
    _ => None,                                                                  // numbers, text, times: they go through as they are
  }                                                                             // the engine has no other type with columns inside, but unions, which SQL can't make
}                                                                               // the answer is the type `place` returns

/// The rows of a column of lists that begins inside its items, as a batch cut from a longer column does: its offsets from 0, and its items alone.
fn cut<O: OffsetSizeTrait>(o: &OffsetBuffer<O>, v: &dyn Array)                  // for the three kinds that have offsets
  -> (OffsetBuffer<O>, ArrayRef) {                                              // the same lists
  let (a, z) = (o[0], o[o.len() - 1]);                                          // the first item, and the one after the last
  (if a == O::zero() { o.clone() } else {                                       // the usual case: nothing to do
    OffsetBuffer::new(o.iter().map(|x| *x - a).collect()) },                    // or counted from the first item of these rows
    v.slice(a.as_usize(), (z - a).as_usize()))                                  // not copied
}                                                                               // without it each batch would work on the items of all

/// `f` of every column of dictionaries inside a column, at any depth: each is seen once, whole. `t` is the type of the result.
fn items(                                                                       // what `place` and `named` do to a column of any kind
  a: &ArrayRef, t: &DataType,                                                   // the column, and the type it gets
  f: &dyn Fn(&ArrayRef, &DataType) -> datafusion::error::Result<ArrayRef>,      // symbols to places, or back
) -> datafusion::error::Result<ArrayRef> {                                      // the same rows
  let (from, to) = (flat(a.data_type()), flat(t));                              // without the odd layouts
  if a.data_type() == t { return Ok(Arc::clone(a)); }                           // nothing in it changes
  if from != *a.data_type() { return items(&cast(a, &from)?, t, f); }           // on the way in
  if to != *t { return Ok(cast(&items(a, &to, f)?, t)?); }                      // on the way out
  let n = a.nulls().cloned();                                                   // null rows stay null
  Ok(match t {                                                                  // both types have the same shape now
    DataType::Struct(fs) => Arc::new(StructArray::try_new(fs.clone(),           // the same fields
      a.as_struct().columns().iter().zip(fs)                                    // one by one
        .map(|(c, g)| items(c, g.data_type(), f))                               // with what is inside
        .collect::<datafusion::error::Result<_>>()?, n)?),                      // or the first error
    DataType::List(i) => {                                                      // a list in each row
      let l = a.as_list::<i32>();                                               // the lists of this batch
      let (o, v) = cut(l.offsets(), l.values());                                // their offsets from 0, and only their items
      Arc::new(ListArray::try_new(                                              // as many lists, as long as before
        Arc::clone(i), o, items(&v, i.data_type(), f)?, n)?)                    // names in the items become what `t` says
    }                                                                           // the items of all rows are one column
    DataType::LargeList(i) => {                                                 // the same with 64-bit offsets
      let l = a.as_list::<i64>();                                               // the same lists, with 64-bit offsets
      let (o, v) = cut(l.offsets(), l.values());                                // counted from the first item of this batch
      Arc::new(LargeListArray::try_new(                                         // a column of such lists again
        Arc::clone(i), o, items(&v, i.data_type(), f)?, n)?)                    // with the items that `f` has changed
    }                                                                           // no other difference
    DataType::Map(i, sorted) => {                                               // a list of pairs in each row
      let (o, v) = cut(a.as_map().offsets(), a.as_map().entries());             // the maps of this batch, and only their pairs
      let v = items(&v, i.data_type(), f)?;                                     // keys and values
      Arc::new(MapArray::try_new(                                               // as many maps
        Arc::clone(i), o, v.as_struct().clone(), n, *sorted)?)                  // of the same length
    }                                                                           // the order of the keys stays
    DataType::FixedSizeList(i, k) =>                                            // without offsets
      Arc::new(FixedSizeListArray::try_new_with_length(Arc::clone(i), *k,       // a slice has cut its items already
        items(a.as_fixed_size_list().values(), i.data_type(), f)?, n,           // the items change, their number in a row does not
        a.len())?),                                                             // said, as a list may be of no items
    _ => f(a, t)?,                                                              // the symbols themselves
  })                                                                            // in the same order
}                                                                               // the shape of a column never changes
/// One of the two functions of `names`. A sort by views is a sort by the symbols above it, so a window above need not sort again. Of places no
/// order is ever stated: such a sort reads its keys through `named`.
#[derive(Debug, PartialEq, Eq, Hash)]                                           // as every function
struct Same(SimpleScalarUDF);                                                   // what the engine makes of a closure
impl ScalarUDFImpl for Same {                                                   // that function, and one word more
  fn name(&self) -> &str { self.0.name() }                                      // `one` looks for it
  fn signature(&self) -> &Signature { self.0.signature() }                      // one column in
  fn return_type(&self, a: &[DataType]) -> Result<DataType, DataFusionError> {  // one column out
    self.0.return_type(a)                                                       // its type
  }                                                                             // fixed when it was made
  fn invoke_with_args(&self, a: ScalarFunctionArgs)                             // one batch
    -> Result<ColumnarValue, DataFusionError> { self.0.invoke_with_args(a) }    // the closure
  fn preserves_lex_ordering(&self, _: &[ExprProperties])                        // the word: rows in order stay in order
    -> Result<bool, DataFusionError> { Ok(true) }                               // as every row keeps its symbol
  fn strictly_order_preserving(&self, _: &[ExprProperties])                     // and equal ones stay equal
    -> Result<bool, DataFusionError> { Ok(true) }                               // others differ as before
}                                                                               // any other order would make a wrong answer

/// The two functions that take one symbol column through a sort or an array_agg: `place` below it and `named` above it, where they are symbols again.
/// A table's batches share one array of names. Where `one` says so, a row goes through as its 32-bit place there. An expression such as CASE makes
/// an array for each batch, and a UNION ALL has several: such a row goes through as a view of its name. The first array is shared as it is; of any
/// other the names that a batch uses, and no others, live as long as its rows, so a sort with a limit drops both together. Arrow moves either form
/// without a look at the names. Views alone would do, but made a sort by one name column half as slow again as before: `named` must hash them.
/// The engine may still put a filter or a sort below, or send rows through again in a recursion. Then a batch brings another array: its names are
/// looked up in the first, and those that aren't there get places behind it, so `one` and `read` only say which way is fast.
/// A symbol inside a list, a struct or a map goes the same way: `items` finds it. The batches of one place in a type share an array, as a rule.
/// Both also look whether the query still goes on, as `wanted` does for a join: Ctrl-C and the memory limit end such a sort at its
/// next batch, also below an operator that reads all its input first. `t` is the column's type and `c` its type inside; `lt` and `lc` those above.
fn names([t, c]: [&DataType; 2], [lt, lc]: [&DataType; 2]) -> [ScalarUDF; 2] {  // one pair for each column of each operator
  let shared = Arc::new(OnceLock::<ArrayRef>::new());                           // the first array of names
  let more = Arc::new(RwLock::new(                                              // names of later arrays that aren't in the first, once each
    (HashMap::<Arc<str>, i32>::new(), Vec::<Arc<str>>::new())));                // the place of every name, and the new ones in their order
  let (first, late) = (Arc::clone(&shared), Arc::clone(&more));                 // `named` reads what `place` wrote
  let views = OnceLock::<ArrayRef>::new();                                      // a view of each of them
  let query = number();                                                         // the sort's query
  let place = move |a: &ArrayRef, c: &DataType|                                 // called for each batch that enters the sort
    -> datafusion::error::Result<ArrayRef> {                                    // one column, or the items of its lists
    let Some(d) = a.as_dictionary_opt::<Int32Type>()                            // places and names
      .filter(|d| d.values().data_type() == &DataType::Utf8) else {             // a dictionary of other values
      return Ok(cast(a, c)?);                                                   // a plain value for each row
    };                                                                          // `flat` has made symbols of any other text
    if d.values().is_empty() { return Ok(new_null_array(c, a.len())); }         // no names, so no symbols: `named` had none yet, see there
    let same = shared.get_or_init(|| Arc::clone(d.values()))                    // held by the table as well, or by the first batch
      .to_data().ptr_eq(&d.values().to_data());                                 // the same memory
    if *c == DataType::Int32 {                                                  // all batches have the same names, as a rule
      if same { return Ok(Arc::new(d.keys().clone())); }                        // the places as they are, not copied: four bytes a row
      let v = shared.get().expect("set above").as_string::<i32>();              // the first array
      let mut m = more.write().expect("no panic below");                        // one batch at a time
      let (at, new) = &mut *m;                                                  // the engine may add a filter or a sort below after the plan was read, or run it again
      if at.is_empty() {                                                        // the first time
        at.extend(v.iter().zip(0..).filter_map(|(n, i)| Some((n?.into(), i)))); // its names have the places that they have there
      }                                                                         // so far
      let to: Vec<Option<i32>> = d.values().as_string::<i32>().iter()           // each name of this batch
        .map(|n| n.map(|n| at.get(n).copied().unwrap_or_else(|| {               // its place, or a new one behind all others
          let (n, i) = (Arc::<str>::from(n), (v.len() + new.len()) as i32);     // the next
          at.insert(Arc::clone(&n), i);                                         // for later batches
          new.push(n);                                                          // for `named`; places never change
          i                                                                     // this one
        }))).collect();                                                         // in the order of this array
      return Ok(Arc::new(d.keys().iter()                                        // four bytes a row again
        .map(|k| k.and_then(|k| to[k as usize])).collect::<Int32Array>()));     // nulls stay nulls
    }                                                                           // here a batch may have names of its own
    if same {                                                                   // a table's column, as a rule
      let v = views.get_or_init(|| Arc::new(                                    // made once
        StringViewArray::from(d.values().as_string::<i32>())));                 // they point into the names, which are not copied
      return Ok(take(v, d.keys(), None)?);                                      // 16 bytes a row
    }                                                                           // other names: an expression's, or a second table's
    let used = Int32Array::from_iter_values(                                    // the names that these rows use
      d.occupancy().set_indices().map(|i| i as i32));                           // in their order
    let mut to = vec![0; d.values().len()];                                     // where each of them goes
    used.values().iter().zip(0..).for_each(|(&i, n)| to[i as usize] = n);       // one behind the other
    let k = d.keys().unary::<_, Int32Type>(|k|                                  // a null row may hold any place
      to.get(k as usize).copied().unwrap_or(0));                                // which nobody reads
    let own = cast(&take(d.values(), &used, None)?, &DataType::Utf8View)?;      // without the array that they came from
    Ok(take(&own, &k, None)?)                                                   // a name of up to 12 bytes stands in the view itself
  };                                                                            // nulls stay nulls
  let named = move |a: &ArrayRef, t: &DataType|                                 // called for each batch that leaves, and for places as sort keys
    -> datafusion::error::Result<ArrayRef> {                                    // the same rows
    if let Some(v) = a.as_string_view_opt() {                                   // names, not places
      let max = i32::MAX as usize;                                              // one array holds 2 GB of text
      let (mut at, mut all, mut n) = (HashMap::new(), Vec::new(), 0);           // the places of the views that came, their names, and the bytes of these
      let k = v.iter().zip(v.views()).map(|(s, b)|                              // a view says where the name lies, or is the name
        s.map(|s| *at.entry(*b).or_insert_with(|| {                             // so the same view is the same name, and nobody reads it here
          n += s.len();                                                         // equal names of two arrays may count twice
          all.push(s);                                                          // once for all rows that have it
          all.len() as i32 - 1                                                  // its place
        }))).collect::<Int32Array>();                                           // a null row has none
      let twice = n > max;                                                      // hardly any batch
      if twice {                                                                // long symbols, or long lists of them
        n = all.iter().collect::<HashSet<_>>().iter()                           // now the names are read
          .map(|s| s.len()).sum::<usize>();                                     // equal ones once
        if n > max { return exec_err!("{TEXT}"); }                              // `f` below says whether smaller batches cure it
      }                                                                         // so they fit
      room(n).map_err(DataFusionError::ResourcesExhausted)?;                    // the largest block of such a query, asked for before it is made
      if twice { return Ok(cast(a, t)?); }                                      // here equal names become one
      let mut text = StringBuilder::with_capacity(all.len(), n);                // the names one behind the other
      all.iter().for_each(|s| text.append_value(s));                            // copied once
      return Ok(Arc::new(DictionaryArray::try_new(                              // the same column as before the sort
        k, Arc::new(text.finish()))?));                                         // checked: every place lies inside the names
    }                                                                           // here all batches have the same names
    let v = first.get().cloned()                                                // those that `place` has kept
      .unwrap_or_else(|| new_empty_array(&DataType::Utf8));                     // no row with a symbol has come
    let k = match t {                                                           // a number may be a place or a value
      DataType::Dictionary(_, v) if v.is_string() =>                            // symbols
        a.as_primitive::<Int32Type>().clone(),                                  // the places share their memory
      _ => return Ok(cast(a, t)?),                                              // a dictionary of the values that this batch has
    };                                                                          // for what stands above
    let (_, new) = &*late.read().expect("no panic above");                      // those of later arrays
    if !new.is_empty() {                                                        // hardly ever
      let v = v.as_string::<i32>();                                             // the first ones
      return Ok(Arc::new(k.iter().map(|k| {                                     // not all names for each batch, but those of its rows
        let i = k? as usize;                                                    // a null stays null
        new.get(i.wrapping_sub(v.len())).map(|n| &**n)                          // a new one
          .or_else(|| v.is_valid(i).then(|| v.value(i)))                        // or one of the first
      }).collect::<DictionaryArray<Int32Type>>()));                             // equal names of a batch become one
    }                                                                           // as a rule all batches share one array
    Ok(Arc::new(DictionaryArray::try_new(k, v)?))                               // checked: every place lies inside the names
  };                                                                            // the same column as before the sort
  let f = |n, i: &DataType, o: &DataType,                                       // a function of one column
    f: Box<dyn Fn(&ArrayRef, &DataType)                                         // and of its type
    -> datafusion::error::Result<ArrayRef> + Send + Sync>| {                    // or of the items of its lists
    let t = o.clone();                                                          // the type it returns
    let f: ScalarFunctionImplementation = Arc::new(move |a| {                   // as the engine calls it
      if over(query) {                                                          // nobody waits for this query any more
        return exec_err!("the query is over");                                  // so the sort ends at this batch, wherever it stands in the plan
      }                                                                         // without it a sort below a window would run to its end
      let a = &ColumnarValue::values_to_arrays(a)?[0];                          // one column
      let r = items(a, &t, f.as_ref());                                         // of as many rows
      let long = |r: &datafusion::error::Result<_>|                             // more than one array holds
        matches!(r, Err(e) if e.to_string().contains(TEXT));                    // see `named`
      if long(&r) && a.len() > 1 && (a.as_string_view_opt().is_some()           // one symbol is always shorter than that
        || !(0..a.len()).any(|i| over(query)                                    // a list may be longer: no smaller batch cures it
          || long(&items(&a.slice(i, 1), &t, f.as_ref())))) {                   // so each row is tried alone
        LONG.store(query, Relaxed);                                             // for `long`: the query runs again
      }                                                                         // or the error is the answer at once
      Ok(ColumnarValue::Array(r?))                                              // always a column
    });                                                                         // an error ends the query
    ScalarUDF::from(Same(SimpleScalarUDF::new(                                  // the planner may trust that equal input gives equal output
      n, vec![i.clone()], o.clone(), Volatility::Immutable, f)))                // and that the order stays
  };                                                                            // both functions are made the same way
  [f("place", t, c, Box::new(place)), f("named", lc, lt, Box::new(named))]      // symbols to places, and back
}                                                                               // both end with the plan

/// A sort or a merge of sorted parts whose symbol columns go through as `names` says. Arrow, when it merges batches into one, puts the names of all
/// of them into the new batch, the same array once for each: a sort of 62 batches with a million names held 23 GB. A sort key reads the names
/// through `named`, or a view as it is, so the order is that of the names. Without a symbol column it is `p` itself.
/// This step, `names` and what they call go when the engine's Arrow keeps one shared array of names itself as it merges.
fn placed(                                                                      // called for every sort of a plan
  p: &Arc<dyn ExecutionPlan>, input: &Arc<dyn ExecutionPlan>,                   // the operator and what it reads
  order: &LexOrdering,                                                          // its keys
  sort: impl FnOnce(LexOrdering, Arc<dyn ExecutionPlan>)                        // makes the same operator again
    -> Arc<dyn ExecutionPlan>,                                                  // over other keys and another input
) -> datafusion::error::Result<Arc<dyn ExecutionPlan>> {                        // two projections around it, or `p`
  let conf = Arc::new(ConfigOptions::default());                                // the functions read no setting
  let call = |f: ScalarUDF, x: &Arc<dyn PhysicalExpr>, t: &DataType| {          // f(x), of type t
    Arc::new(ScalarFunctionExpr::new(f.name(), Arc::new(f.clone()),             // its name in a plan's text
      vec![Arc::clone(x)], Arc::new(Field::new("", t.clone(), true)),           // a symbol may be null
      Arc::clone(&conf))) as Arc<dyn PhysicalExpr>                              // an expression like any other
  };                                                                            // made without the planner, which has finished
  let (mut down, mut up) = (Vec::new(), Vec::new());                            // the columns below the sort and above it
  for (i, f) in input.schema().fields().iter().enumerate() {                    // every column the sort carries
    let x = Arc::new(Column::new(f.name(), i)) as Arc<dyn PhysicalExpr>;        // the column itself
    let t = f.data_type();                                                      // its type
    let (d, u) = if let Some(c) = coded(t, one(input, i)) {                     // symbols in it, at any depth
      let [place, named] = names([t, &c], [t, &c]);                             // its own pair
      (call(place, &x, &c), call(named, &x, t))                                 // places below, names above
    } else {                                                                    // any other column
      (Arc::clone(&x), x)                                                       // goes through as it is
    };                                                                          // the same expression twice means: not changed
    down.push((d, f.name().clone()));                                           // under its own name
    up.push((u, f.name().clone()));                                             // so the columns above keep their numbers and names
  }                                                                             // all columns
  if down.iter().zip(&up).all(|(d, u)| Arc::ptr_eq(&d.0, &u.0)) {               // no symbol column
    return Ok(Arc::clone(p));                                                   // nothing to do
  }                                                                             // at least one
  let bare = |e: &Arc<dyn PhysicalExpr>| e.downcast_ref::<Column>()             // a key that is a column and nothing more
    .is_some_and(|c| !one(input, c.index()));                                   // needs no names made of it, unless it goes through as places
  let keys = order.iter().map(|k| Ok(PhysicalSortExpr::new(                     // each key with its direction
    if bare(&k.expr) { Arc::clone(&k.expr) } else {                             // views have the order of their names
      Arc::clone(&k.expr).transform_up(|e| {                                    // wherever a key reads a column
        let c = e.downcast_ref::<Column>().map(|c| c.index());                  // which one
        Ok(c.map_or(Transformed::no(e), |i|                                     // anything else is read as before
          Transformed::yes(Arc::clone(&up[i].0))))                              // the symbols, as the expression wants them
      })?.data                                                                  // for a column that goes through as it is, itself
    }, k.options)))                                                             // the key's own direction and place of nulls
    .collect::<datafusion::error::Result<Vec<_>>>()?;                           // all keys
  let order = LexOrdering::new(keys).expect("a sort has a key");                // as many as before
  let below = Arc::new(ProjectionExec::try_new(down, Arc::clone(input))?);      // places go in
  Ok(Arc::new(ProjectionExec::try_new(up, sort(order, below))?))                // names come out
}                                                                               // the rows and their order are those of `p`

static STARTED: AtomicUsize = AtomicUsize::new(0);                              // plans that may run, counted
static ENDED: AtomicUsize = AtomicUsize::new(0);                                // how many of them nobody waits for any more
static LONG: AtomicUsize = AtomicUsize::new(0);                                 // the last of them with more than 2 GB of symbols in one batch
const TEXT: &str = "more than 2 GB of symbols in one batch";                    // the error that ended it

/// The query is over, by its answer, an error or Ctrl-C: work of it that still runs ends with an error that nobody reads.
pub fn end() { ENDED.store(STARTED.load(Relaxed), Relaxed); }                   // L runs one query at a time, so all plans so far are over

/// The number of the query that is planned or runs now, and whether the query of a number is over: asked where work can go on
/// without anybody waiting for it.
pub fn number() -> usize { STARTED.load(Relaxed) }                              // taken after `wanted` has counted the query
pub fn over(n: usize) -> bool { ENDED.load(Relaxed) >= n }                      // set by `end` right after the wait for the query

/// Did query `n` end because the names of one batch are too long for one array? `named` says so itself: a text alone may come from a user's value.
pub fn long(n: usize, e: &str) -> bool {                                        // `stop` can come just after it, and goes first
  LONG.load(Relaxed) == n && e.contains(TEXT)                                   // then smaller batches cure it
}                                                                               // any other error is the answer

/// `one` for a plan before its operators are chosen: whether column i is read from a table and passed on as it is.
fn read(p: &LogicalPlan, i: usize) -> bool {                                    // then all its batches have the same names
  match p {                                                                     // what makes the column
    LogicalPlan::TableScan(_) => true,                                          // one of L, read by `LScanPlan`, or the work table of WITH RECURSIVE: `place` takes its other arrays
    LogicalPlan::SubqueryAlias(a) => read(&a.input, i),                         // another name for the same rows
    LogicalPlan::Projection(j) => matches!(j.expr[i].clone().unalias(),         // an expression of the statement for each column
      Expr::Column(c) if j.input.schema().index_of_column(&c)                   // or passes one on
        .is_ok_and(|i| read(&j.input, i))),                                     // which is what it was below
    _ => false,                                                                 // anything else may make new arrays
  }                                                                             // a filter of one table is part of its read
}                                                                               // so for its columns the answer is no
/// An array_agg of symbols collects views of them, and its lists become lists of symbols again above it, see `names`. As symbols, Arrow joined the
/// names of all batches when it made the lists, a table's own array once for each: 24 GB for 8 million rows and 2 million names of 100 bytes.
/// A table's column is collected as places, which is less than half the work, but not for DISTINCT: an enumeration may name a symbol twice.
/// With an ORDER BY the engine gathers each group alone, and as symbols it went over all names for each. Views it would copy one by one.
fn collected(a: Aggregate)                                                      // any aggregation of a plan
  -> Result<Transformed<LogicalPlan>, DataFusionError> {                        // the same, or a projection above another one
  let (old, mut aggr) = (Arc::clone(&a.schema), a.aggr_expr.clone());           // the columns must stay as they are
  let first = old.fields().len() - aggr.len();                                  // the groups stand before the aggregates
  let mut back = vec![None; old.fields().len()];                                // what makes symbols again, for each column
  for (i, e) in aggr.iter_mut().enumerate() {                                   // each aggregate
    let Expr::AggregateFunction(mut f) = e.clone().unalias() else { continue }; // its name comes back above
    let p = &mut f.params;                                                      // its argument, order and filter
    if f.func.name() != "array_agg" { continue; }                               // no other one keeps the rows of many batches as they came
    let one = !p.distinct && matches!(&p.args[0], Expr::Column(c)               // one argument
      if a.input.schema().index_of_column(c).is_ok_and(|i| read(&a.input, i))); // straight from a table
    if !(one || p.distinct || p.order_by.is_empty()) { continue; }              // ordered inside, and the names may differ: views would be copied one by one
    let (t, l) = (p.args[0].get_type(a.input.schema())?,                        // the type of an item
      old.field(first + i).data_type());                                        // and of the lists
    let (Some(v), Some(vl)) = (coded(&t, one), coded(l, one)) else {            // symbols in it, at any depth
      continue;                                                                 // numbers, text, times
    };                                                                          // both have the same inside
    let [place, named] = names([&t, &v], [l, &vl]);                             // below for the items, above for the lists
    let x = place.call(vec![p.args[0].clone()]);                                // the views or places
    p.order_by.iter_mut().filter(|o| !one && o.expr == p.args[0])               // DISTINCT allows an order by the argument alone
      .for_each(|o| o.expr = x.clone());                                        // which is the same by its views, but places have no order
    p.args[0] = x;                                                              // a symbol is never seen by the aggregate
    *e = Expr::AggregateFunction(f);                                            // the same function otherwise
    back[first + i] = Some(named);                                              // for the projection
  }                                                                             // all aggregates
  if back.iter().all(|b| b.is_none()) {                                         // nearly every aggregation
    return Ok(Transformed::no(LogicalPlan::Aggregate(a)));                      // unchanged
  }                                                                             // at least one
  let new = Aggregate::try_new(a.input, a.group_expr, aggr)?;                   // over the same rows
  let up = new.schema.columns().into_iter().map(Expr::Column).zip(back)         // its columns
    .zip(old.iter()).map(|((c, b), (q, f))| match b {                           // with the name that each had
      Some(b) => b.call(vec![c]).alias_qualified(q.cloned(), f.name()),         // lists of symbols again
      None => c,                                                                // any other column
    }).collect();                                                               // as many as before
  Ok(Transformed::yes(LogicalPlan::Projection(Projection::try_new_with_schema(  // in place of the aggregation
    up, Arc::new(LogicalPlan::Aggregate(new)), old)?)))                         // so the plan above it does not change
}                                                                               // the rows are the same

/// Let the condition of every join look whether its query still goes on. A join whose condition rejects nearly all pairs returns
/// no batch for minutes, and a task can be cancelled only between batches.
pub fn wanted(plan: LogicalPlan) -> datafusion::error::Result<LogicalPlan> {    // the plan that runs
  let mine = STARTED.fetch_add(1, Relaxed) + 1;                                 // its number
  let look = create_udf("wanted", vec![DataType::Boolean], DataType::Boolean,   // a condition in, the same condition out
    Volatility::Volatile,                                                       // so that the planner does not compute it beforehand
    Arc::new(move |a: &[ColumnarValue]| {                                       // called for each block of pairs
      if over(mine) {                                                           // nobody waits any more
        exec_err!("the query is over")                                          // ends this worker's part
      } else {                                                                  // the query still goes on
        Ok(a[0].clone())                                                        // the condition's own answer
      }                                                                         // the condition is not computed again here
    }));                                                                        // one function per plan, as it carries the plan's number
  plan.transform_up_with_subqueries(|n| Ok(match n {                            // every node
    LogicalPlan::Join(mut j) if j.filter.is_some() => {                         // joins on keys alone return batches
      j.filter = j.filter.map(|f| look.call(vec![f]));                          // around the whole condition
      Transformed::yes(LogicalPlan::Join(j))                                    // the same join
    }                                                                           // its keys and its kind stay
    LogicalPlan::Aggregate(a) if !a.group_expr.is_empty() => collected(a)?,     // one list alone is joined with its names shared
    n => Transformed::no(n),                                                    // nothing to change
  })).map(|t| t.data)                                                           // the plan alone
}                                                                               // subqueries carry the same number as their query

/// How deep the tree of a statement can be, at most: each token may add a level, but an AND or OR adds one for all
/// of its term, and a comma starts again at the depth of its bracket, so long IN and VALUES lists count little. Short text is not worth splitting.
pub fn levels(tokens: &[TokenWithSpan]) -> usize {                              // counted before anything recurses over the statement
  if tokens.len() < 4096 {                                                      // at most one level for each token
    return tokens.len();                                                        // good enough
  }                                                                             // a long text is worth counting
  let (mut run, mut max, mut open) = (0, 0, Vec::new());                        // the depth here, the greatest, what each bracket left
  let (mut start, mut base) = (0, 0);                                           // the depth of this bracket, and of the term in it
  for t in tokens {                                                             // one pass, no recursion
    match &t.token {                                                            // what the token does to the chain
      Token::Whitespace(_) => {}                                                // nothing, comments included
      Token::LParen => {                                                        // a level of its own
        open.push((start, base, run));                                          // what holds outside
        (start, base) = (run, run);                                             // inside it begins here
      }                                                                         // no level counts for the bracket itself, its first token does
      Token::RParen => (start, base, run) = open.pop().unwrap_or_default(),     // as before the bracket
      Token::Comma => (base, run) = (start, start),                             // a sibling
      Token::Word(w) if matches!(w.keyword, Keyword::AND | Keyword::OR) => {    // the next term
        base += 1;                                                              // the chain is one longer
        run = base;                                                             // and the term starts there
      }                                                                         // terms side by side share one level, not one per token
      _ => run += 1,                                                            // possibly one level more
    }                                                                           // `run` is the depth of the chain that this token belongs to
    max = max.max(run);                                                         // keep the longest
  }                                                                             // all tokens are read
  max                                                                           // tokens on the longest path
}                                                                               // an estimate from above: the tree is never deeper
