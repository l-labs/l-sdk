//! pool — every parallel phase runs on L's pool through the SDK's `pfor`.
//!
//! `par` states a task count and the cost of the work (`cycles`, the cost
//! model's estimate) and L's own law prices the wave: `l_pfor` sees `n`
//! ranges of `cycles / n` units.  `par_claim` runs a range a task, each
//! claiming tasks, largest first, from one cursor; `par_map` keeps the
//! answers in order.  Every plugin here compiles this file into itself; its
//! `say!` names the plugin in an error.  None asks L's width.
#![allow(dead_code)]                                                            // each plugin uses the parts that it needs
use std::sync::Mutex;                                                           // std's lock, where TSan can follow it
pub fn par(ctx: &l::Ctx, n: usize, cycles: u64,                                 // schedule one range per task on L workers
  work: impl Fn(usize) -> Result<(), String> + Sync,) -> Result<(), String> {   // the callback may fail on any task
  if n == 0 { return Ok(()); }                                                  // skip an empty wave before dividing
  let each = (cycles / n as u64).clamp(1, (usize::MAX / n) as u64) as usize;    // bound the total priced range to usize
  ctx.pfor(n * each, each, |r| work(r.start / each).map_err(|e| {               // L deals in units of cost, a task is `each` of them
    l::Error::new(l::Status::ENGINE, e) }))                                     // translate worker failure into an engine status
  .map_err(crate::ffi::msg) }                                                   // and back into the text the worker gave
/// Tasks of uneven cost on l_pfor, a range a task, whatever width L runs
/// them at: each range claims tasks, largest first, from one cursor until
/// none are left (so a worker's later ranges find it spent and return), and
/// no worker idles on a static cut while another works.
pub fn par_claim<S>(ctx: &l::Ctx, cost: &[u64], init: impl Fn() -> S + Sync,    // claim tasks in descending cost order
  work: impl Fn(&mut S, usize) -> Result<(), String> + Sync,                    // keep local state for each claimant
) -> Result<(), String> {                                                       // report failure through the common scheduler
  if cost.is_empty() { return Ok(()) }                                          // skip empty input without initializing state
  let mut order: Vec<usize> = (0..cost.len()).collect();                        // sort indices so input order stays intact
  order.sort_unstable_by_key(|&i| std::cmp::Reverse(cost[i]));                  // start large jobs first
  let next = std::sync::atomic::AtomicUsize::new(0);                            // share one atomic claim cursor
  par(ctx, cost.len(), cost.iter().sum(), |_| {                                 // price this wave by total cost
    let mut state = None;                                                       // delay allocation until the first claim
    loop {                                                                      // take more work until the queue is spent
      let t = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);          // no two workers get the same number
      match order.get(t) {                                                      // map claim order back to the original index
        Some(&i) => work(state.get_or_insert_with(&init), i)                    // the largest task that is left
          .inspect_err(|_| next.store(                                          // the others find nothing left and stop
          order.len(), std::sync::atomic::Ordering::Relaxed))?,                 // let outstanding workers finish
        None => return Ok(()), } } }) }                                         // no unclaimed task remains
/// Run `f(0)..f(n-1)` across the pool and collect the answers IN ORDER.
/// Every slot is written exactly once, by whichever worker claimed it.
pub fn par_map<T: Send>(ctx: &l::Ctx, n: usize, cycles: u64,                    // preserve input order across the join
  f: impl Fn(usize) -> T + Sync,) -> Result<Vec<T>, String> {                   // the answers, in the order of the tasks
  let out: Vec<Mutex<Option<T>>> = (0..n).map(|_| Mutex::new(None)).collect();  // a slot for each task
  par(ctx, n, cycles, |index| {                                                 // price ranges for L workers
    *out[index].lock().unwrap_or_else(|error| error.into_inner()) = Some(f(     // a slot is locked once, by the task that fills it
      index));                                                                  // so the order of the work doesn't show
    Ok(()) })?;                                                                 // par_map succeeded
  out.into_iter().map(|item| {                                                  // in the order of the tasks
    item.into_inner().unwrap_or_else(|error| error.into_inner())                // no worker panicked, or the error came first
      .ok_or_else(|| say!(data "scheduler left a task unfinished").to_owned())  // cannot happen after a wave that succeeded
  }).collect() }                                                                // or the first that is missing
/// The lock workers hand chunks, the open file and a source file through.
/// It is a pthread mutex, not std's, for TSan: the plugin is not
/// instrumented and std locks with futex(2), which TSan does not intercept,
/// so a hand-off through std's lock reads as a race; this order it sees.
/// Built at compile time (a static can hold one); a Lock is never moved
/// once locked: each lives in a static, a local or a Vec built first.
pub struct Lock<T> {                                                            // a value and its mutex
  m: std::cell::UnsafeCell<libc::pthread_mutex_t>, v: std::cell::UnsafeCell<T>, // mutex guards the adjacent mutable value
}                                                                               // the value is reached through lock and unlock only
// SAFETY: `v` is reached only between a lock and an unlock of `m`.
unsafe impl<T: Send> Sync for Lock<T> {}                                        // the mutex makes it sound
impl<T> Lock<T> {                                                               // for any value that may change threads
  pub const fn new(v: T) -> Self {                                              // unlocked
    Self { m: std::cell::UnsafeCell::new(libc::PTHREAD_MUTEX_INITIALIZER),      // needs no call to start
      v: std::cell::UnsafeCell::new(v) } }                                      // store the protected payload
  /// `f` on the value under the lock; with `wait` false, None when held.
  pub fn with<R>(&self, wait: bool, f: impl FnOnce(&mut T) -> R) -> Option<R> { // run the callback only after acquiring the lock
    struct Held(*mut libc::pthread_mutex_t);                                    // scope guard for early returns and unwinding
    impl Drop for Held {                                                        // unlocks on unwind too
      fn drop(&mut self) { unsafe { libc::pthread_mutex_unlock(self.0); } } }   // unlock when the guard drops
    let m = self.m.get();                                                       // the raw mutex
    // SAFETY: `m` is initialised and outlives the call; `v` is touched
    // only while it is held.
    unsafe {                                                                    // SAFETY: we hold it, since Held is made by lock alone
      if wait { libc::pthread_mutex_lock(m); }                                  // block until the mutex is held
      else if libc::pthread_mutex_trylock(m) != 0 { return None; }              // otherwise return immediately on contention
      let _held = Held(m);                                                      // unlocked also when f panics
      Some(f(&mut *self.v.get())) } } }                                         // lend exclusive access for the callback
impl<T> Drop for Lock<T> {                                                      // a lock that nobody holds
  fn drop(&mut self) { unsafe { libc::pthread_mutex_destroy(self.m.get()); } } }// destroy the unused mutex
/// Workers sleep on a condition variable until the appender advances.
/// A spin loop made 4.2 million sched_yield calls in ten writes.
pub struct Gate {                                                               // a mutex and what is waited on
  l: Lock<()>, c: Box<std::cell::UnsafeCell<libc::pthread_cond_t>>, }           // one mutex and a stable condition variable address
// SAFETY: the cond is a pthread object, made to be shared between threads.
unsafe impl Sync for Gate {}                                                    // made for that
impl Gate {                                                                     // one waits, one opens
  pub fn new() -> Self {                                                        // nobody waits yet
    Self { l: Lock::new(()), c: Box::new(std::cell::UnsafeCell::new(libc::      // boxed: the system keeps its address
      PTHREAD_COND_INITIALIZER)) } }                                            // needs no call that could fail
  /// Sleep while `behind` holds, rechecked under the gate on every wake.
  pub fn wait(&self, behind: impl Fn() -> bool) {                               // recheck the predicate after each wakeup
    self.l.with(true, |_| while behind() {                                      // the lock is given up while it waits
      unsafe { libc::pthread_cond_wait(self.c.get(), self.l.m.get()); } }); }   // release while waiting and reacquire before testing
  /// Wake every sleeper; under the gate, so none checks and then misses it.
  pub fn open(&self) {                                                          // after each step that others wait for
    self.l.with(true, |_| unsafe { libc::pthread_cond_broadcast(self.c          // broadcast while holding the same mutex
      .get()); }); } }                                                          // every waiter looks again at its own condition
impl Drop for Gate {                                                            // after the workers have joined
  fn drop(&mut self) { unsafe { libc::pthread_cond_destroy(self.c.get()); } } } // destroy the condition variable after the join
