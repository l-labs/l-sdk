//! L_WATCH through the Rust binding. Every end of a watch drops its closure
//! exactly once and closes an owned fd; a kept fd stays open. A wait lasts as
//! long as it was asked to, however often signals come. Link libembedl
//! (L_PROVIDER=embedl); under libl only the client refusal runs. No test
//! harness: L's interpreter runs on main's thread and stack.
use l::{Attr, Ctx, Embed, Error, Flow, Open, Start, Status, Watch, WatchOpts};  // watches, and the embedded context that fires them
use std::cell::Cell;                                                            // counters that a closure and the test both change
use std::io::{ErrorKind, Read, Write};                                          // one byte per fire, and the error that a closed peer gives
use std::os::fd::{AsFd, AsRawFd};                                               // the watched number, and a lent descriptor for keep_fd
use std::os::unix::net::UnixStream;                                             // a descriptor that both ends control
use std::rc::Rc;                                                                // the closure and the test hold the same counter
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};              // what a handler and another thread may touch
use std::time::{Duration, Instant};                                             // how long a wait took
extern "C" {                                                                    // libc, which std links already
  fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;                    // installs a handler
  fn pthread_self() -> usize;                                                   // a number on Linux, a pointer on macOS: one word on both
  fn pthread_kill(thread: usize, sig: i32) -> i32;                              // to main's thread, the one that waits
}                                                                               // so the test needs no crate for three calls
static HITS: AtomicU32 = AtomicU32::new(0);                                     // how many signals the program's handler has seen
extern "C" fn hit(_: i32) { HITS.fetch_add(1, Relaxed); }                       // all that a handler should do: leave a note
/// Counts its drops: the closure that owns one was released.
struct Tick(Rc<Cell<u32>>);                                                     // the counter that the test reads
impl Drop for Tick { fn drop(&mut self) { self.0.set(self.0.get() + 1); } }     // runs when the closure is dropped, and not before
fn code<T>(r: l::Result<T>) -> Status {                                         // so a refusal can be compared with one word
  r.err().map_or(Status::OK, |e| e.status)                                      // a success that should have failed shows as OK
}                                                                               // the text is not compared: it may change
/// The peer was closed: a write to it fails.
fn closed(peer: &mut UnixStream) -> bool {                                      // true once no process holds the other end any more
  peer.write(b"x").is_err_and(|e| e.kind() == ErrorKind::BrokenPipe)            // SIGPIPE ignored
}                                                                               // a true answer means nobody holds the other end
/// Watch one end of a socket pair with f; the peer is the producer's end.
fn watch<'c>(ctx: &'c Ctx, f: impl l::WatchFn) -> (Watch<'c>, UnixStream) {     // for the cases that differ only in their closure
  let (a, peer) = UnixStream::pair().expect("socket pair");                     // L gets a, the test keeps the other end
  (ctx.open(Open::watch(a.into(), f)).expect("open watch"), peer)               // the pair gives up a, so only L can close it
}                                                                               // the caller must keep peer, or its closing would fire the watch
/// A watch ended by fn: one fire tears it down and releases the closure.
fn ends(ctx: &Ctx, mut f: impl FnMut() -> l::Result<Flow> + 'static) {          // each way to fail must clean up like a Close
  let drops = Rc::new(Cell::new(0)); let t = Tick(drops.clone());               // zero releases so far
  let (mut w, mut peer) = watch(ctx, move |_, _, _| {                           // the closure's answer is the case under test
    let _ = &t;                                                                 // the closure owns t
    f()                                                                         // run the supplied callback policy
  });                                                                           // the watch holds the only Tick
  peer.write_all(b"x").expect("write");                                         // makes the fd readable, so the closure fires
  assert!(w.recv(1000).expect("pump"));                                         // fired
  assert_eq!(drops.get(), 1);                                                   // released once
  assert_eq!(code(w.sock()), Status::CLOSED);                                   // the watch is gone
  assert!(closed(&mut peer));                                                   // owned fd closed
  drop(w);                                                                      // close after teardown: OK
  assert_eq!(drops.get(), 1);                                                   // no second release
}                                                                               // the same answers for an error, an empty one and a panic
/// Signals 0.2 ms apart end no wait early and make none longer. Each one can
/// cut a wait of L short; recv takes up the rest of ms, and no more than that.
fn signals(ctx: &Ctx) {                                                         // the signals must hit the thread that waits
  static OVER: AtomicBool = AtomicBool::new(false);                             // tells the sender to stop
  let usr1 = if cfg!(target_os = "macos") { 30 } else { 10 };                   // SIGUSR1: L has no use for it
  let main = unsafe { signal(usr1, hit); pthread_self() };                      // SAFETY: a handler that only counts; this thread outlives the sender
  let (mut w, mut peer) = watch(ctx, |_, _, _| Ok(Flow::Close));                // quiet until the last case
  let sender = std::thread::spawn(move || {                                     // a thread of its own
    let t = Instant::now();                                                     // it ends by itself, so a wait without end fails, not hangs
    while !OVER.load(Relaxed) && t.elapsed() < Duration::from_secs(3) {         // ten times the wait below
      unsafe { pthread_kill(main, usr1) };                                      // SAFETY: main's thread is alive: it joins this one
      std::thread::sleep(Duration::from_micros(200));                           // less than the 1 ms that recv counts in
    }                                                                           // far more signals than milliseconds
    peer.write_all(b"x").expect("write");                                       // makes the fd readable at last
    peer                                                                        // kept open until the watch has fired
  });                                                                           // main is hit from here on
  while HITS.load(Relaxed) == 0 { std::thread::yield_now(); }                   // until the first one has come
  let (t, before) = (Instant::now(), HITS.load(Relaxed));                       // the wait begins under fire
  assert!(!w.recv(300).expect("wait"));                                         // nothing was readable
  let (took, seen) = (t.elapsed().as_millis(), HITS.load(Relaxed) - before);    // how long, and under how many
  assert!((299..1500).contains(&took), "300 ms took {took}");                   // all of ms and no more
  assert!(seen > 30, "only {seen} signals");                                    // they did come during the wait
  assert!(!w.recv(l::NO_WAIT).expect("look"));                                  // a look is false, too, not an error
  OVER.store(true, Relaxed);                                                    // the sender writes its byte now
  assert!(w.recv(l::WAIT_FOREVER).expect("wait"));                              // a wait without end goes on to the event
  drop(sender.join().expect("sender"));                                         // no signal comes after this
}                                                                               // the handler stays: it only counts
fn main() {                                                                     // cases in one process, since L starts once
  let drops = Rc::new(Cell::new(0)); let t = Tick(drops.clone());               // the client case and the feed share the counter
  let client = Ctx::start(Start::Client).expect("client");                      // a context without an interpreter
  let (a, mut peer) = UnixStream::pair().expect("socket pair");                 // L would own a; peer shows whether it is closed
  let r = client.open(Open::watch(a.into(), move |_, _, _| {                    // refused before anything is read
    let _ = &t;                                                                 // moves t into the closure
    Ok(Flow::Keep)                                                              // never reached: the watch does not open
  }));                                                                          // the failed open has already dropped the closure
  assert_eq!(code(r), Status::UNSUPPORTED);                                     // watches need an interpreter
  assert_eq!(drops.get(), 1);                                                   // a failed open drops the closure
  assert!(closed(&mut peer));                                                   // and closes the owned fd
  client.stop();                                                                // so the embedded context is the only one left
  let ctx = match Ctx::start(Start::Embed(Embed::default())) {                  // fails under libl
    Err(e) if e.status == Status::UNSUPPORTED => {                              // libl: no interpreter
      return println!("watch: client refusal only (libl)");                     // there is nothing more to test without an interpreter
    }                                                                           // every other failure is a real one
    r => r.expect("embed"),                                                     // require success on a provider that can embed
  };                                                                            // from here on an interpreter runs in this process
  let mut host = ctx.open(Open::Host).expect("host");                           // the watches below are pumped beside this session
  host.eval("seen:0#0;upd:{`seen set seen,x}").expect("upd");                   // upd collects what the callbacks deliver
  // Feed: bytes become longs in L; EOF ends the watch with Flow::Close.
  let (a, mut peer) = UnixStream::pair().expect("socket pair");                 // a stream whose end the test decides
  let (fd, mut rd) = (a.as_raw_fd(), a.try_clone().expect("dup"));              // rd reads through a copy, as L takes a itself
  let t = Tick(drops.clone());                                                  // this closure must be released too: drops goes to 2
  let mut w = ctx.open(Open::watch(a.into(), move |c, host, _| {                // a small feed handler, as a user would write it
    let _ = &t; let mut b = [0u8; 64];                                          // moves t in; 64 bytes are more than the test sends
    let n = match rd.read(&mut b) {                                             // nonblocking: L set it
      Ok(0) => return Ok(Flow::Close),                                          // EOF
      Ok(n) => n,                                                               // the bytes that came with this fire
      Err(e) if e.kind() == ErrorKind::WouldBlock => {                          // spurious
        return Ok(Flow::Keep)                                                   // no data after all: wait for the next fire
      }                                                                         // WouldBlock is not a failure of the feed
      Err(e) => return Err(Error::new(Status::IO, e.to_string())),              // any other failure ends the watch with its text
    };                                                                          // b[..n] is new data
    let v: Vec<i64> = b[..n].iter().map(|&x| i64::from(x)).collect();           // a long per byte, so that L can sum them
    host.call("upd", &[c.array(&v, Attr::None)?.as_ref()])?;                    // in the fire's own context, whose handles end with it
    Ok(Flow::Keep)                                                              // the watch waits for the next bytes
  })).expect("open watch");                                                     // L has taken the descriptor over
  assert_eq!(w.sock().expect("sock").as_raw_fd(), fd);                          // lends the watched fd
  assert!(!w.recv(l::NO_WAIT).expect("idle pump"));                             // nothing ready: false
  assert!(!w.recv(10).expect("timed pump"));                                    // false too, once 10 ms have passed
  peer.write_all(&[1, 2, 3]).expect("write");                                   // three bytes in one write
  assert!(w.recv(1000).expect("pump"));                                         // fired and delivered
  let sum = host.eval("sum seen").expect("sum").unbox::<i64>();                 // what upd stored, seen from the host session
  assert_eq!(sum.expect("long"), 6);                                            // 1+2+3: nothing lost, nothing twice
  assert_eq!(drops.get(), 1);                                                   // still watching
  drop(peer);                                                                   // EOF
  assert!(w.recv(1000).expect("pump"));                                         // the end of the stream is a readable event
  assert_eq!(drops.get(), 2);                                                   // Flow::Close released it
  assert_eq!(code(w.sock()), Status::CLOSED);                                   // the handle remains, but its watch is over
  drop(w);                                                                      // closes the handle; the closure is gone already
  // An error, a CLOSED error and a panic each end the watch, once.
  ends(&ctx, || Err(Error::new(Status::IO, "feed broke")));                     // L prints 'feed broke
  ends(&ctx, || Err(Error::new(Status::CLOSED, "")));                           // quiet
  ends(&ctx, || panic!("feed panicked"));                                       // CALLBACK
  signals(&ctx);                                                                // waits, while signals come
  // Dropping the Watch unwatches, closes the fd and releases.
  let drops = Rc::new(Cell::new(0)); let d = Tick(drops.clone());               // one counter from zero for all cases that follow
  let (w, mut peer) = watch(&ctx, move |_, _, _| {                              // a watch that never fires
    let _ = &d;                                                                 // keeps d alive as long as the closure
    Ok(Flow::Keep)                                                              // the test ends this watch before any byte
  });                                                                           // the peer stays silent
  drop(w);                                                                      // while the watch is live, so this ends it
  assert_eq!(drops.get(), 1);                                                   // the drop released the closure
  assert!(closed(&mut peer));                                                   // and closed the descriptor
  // L's hclose on the watched fd is the same teardown; close is then a no-op.
  let d = Tick(drops.clone()); let (w, mut peer) = watch(&ctx, move |_, _, _| { // a second owner of the counter, and its watch
    let _ = &d;                                                                 // moved in, so a leak would show in the count
    Ok(Flow::Keep)                                                              // not reached: hclose comes first
  });                                                                           // L can now close the fd by its number
  let fd = w.sock().expect("sock").as_raw_fd();                                 // the number that hclose needs
  host.eval(format!("hclose {fd}")).expect("hclose");                           // L code ends the watch, not Rust
  assert_eq!(drops.get(), 2);                                                   // the first watch and this one
  assert_eq!(code(w.sock()), Status::CLOSED);                                   // its handle does not reach a reused number
  drop(w);                                                                      // stale handle: freed, OK
  assert_eq!(drops.get(), 2);                                                   // dropping the stale handle released nothing twice
  assert!(closed(&mut peer));                                                   // hclose closed the descriptor for good
  // hclose of its own fd inside the callback: release waits for the return.
  let d = Tick(drops.clone()); let seen = Rc::new(Cell::new(0));                // seen is set inside the closure
  let (n, mut v) = (seen.clone(), vec![1_u8; 64]);                              // captured state
  let (mut w, mut peer) = watch(&ctx, move |_, host, fd| {                      // the closure gets the number of its own fd
    let _ = &d;                                                                 // released only after the closure returns
    host.eval(format!("hclose {fd}"))?;                                         // ends this watch
    v.push(2);                                                                  // the closure is still alive
    n.set(v.len());                                                             // record that state survived hclose
    Ok(Flow::Keep)                                                              // the watch is gone anyway
  });                                                                           // the vector would be freed memory if L released early
  peer.write_all(b"x").expect("write");                                         // one fire is enough
  assert!(w.recv(1000).expect("pump"));                                         // the pump survives a watch that ends itself
  assert_eq!(seen.get(), 65);                                                   // ran past the hclose
  assert_eq!(drops.get(), 3);                                                   // released once, after the return
  assert_eq!(code(w.sock()), Status::CLOSED);                                   // ended by hclose, not by the answer Keep
  drop(w);                                                                      // closes a handle whose watch is gone
  assert_eq!(drops.get(), 3);                                                   // still three: no release after the drop
  assert!(closed(&mut peer));                                                   // the watch owned it, so hclose closed it
  // keep_fd: the end only unwatches; the fd stays open and readable.
  let (a, mut peer) = UnixStream::pair().expect("socket pair");                 // a stays with the test this time
  let a: &'static UnixStream = Box::leak(Box::new(a));                          // outlives the watch
  let d = Tick(drops.clone());                                                  // the fourth closure
  let mut w = ctx.open(WatchOpts::keep_fd(a.as_fd(), move |_, _, _| {           // L borrows the descriptor
    let _ = &d;                                                                 // its release is what the count of 4 shows
    Ok(Flow::Close)                                                             // unread: x stays queued
  })).expect("open kept watch");                                                // a kept fd is accepted like an owned one
  peer.write_all(b"x").expect("write");                                         // x fires the watch, which leaves it unread
  assert!(w.recv(1000).expect("pump"));                                         // the closure ran and closed the watch
  assert_eq!(drops.get(), 4);                                                   // a kept fd changes nothing about the closure
  peer.write_all(b"y").expect("fd still open");                                 // would fail if L had closed the fd
  let mut b = [0u8; 2];                                                         // one place for x and one for y
  (&*a).read_exact(&mut b).expect("kept fd reads");                             // nonblocking, but queued
  assert_eq!(&b, b"xy");                                                        // both bytes survive removal of the watch
  drop(w);                                                                      // the handle of an ended watch
  assert_eq!(drops.get(), 4);                                                   // as with an owned fd
  // Detached: no handle is left, and the watch lives on until ctx stops.
  let d = Tick(drops.clone()); let hit = Rc::new(Cell::new(false));             // set by its first fire
  let h = hit.clone();                                                          // the closure keeps the other handle
  let (w, mut peer) = watch(&ctx, move |_, _, _| {                              // a watch whose handle is given up
    let _ = &d; h.set(true);                                                    // the closure still owns its Tick
    Ok(Flow::Keep)                                                              // the byte stays unread, so it may fire again
  });                                                                           // only L holds this closure after detach
  w.detach();                                                                   // no l_close
  let (mut pump, _quiet) = watch(&ctx, |_, _, _| Ok(Flow::Keep));               // an idle watch runs the event loop
  peer.write_all(b"x").expect("write");                                         // make the detached watch readable
  while !hit.get() { assert!(pump.recv(1000).expect("pump")); }                 // L fires it without a handle
  drop((pump, host));                                                           // drop every handle that is left
  assert_eq!(drops.get(), 4);                                                   // the detached watch is still alive
  ctx.stop();                                                                   // and ends here
  assert_eq!(drops.get(), 5);                                                   // its closure was dropped once
  assert!(closed(&mut peer));                                                   // and its descriptor closed
  println!("watch: ok");                                                        // report the outcome
}                                                                               // a failed assertion ends the process with 101
