//! Every option of an embedded start, and the calls no example shows: a lease
//! handed off as its raw descriptor, enum codes, a boolean read back. Link
//! libembedl (L_PROVIDER=embedl); under libl only the lease and the refusal
//! run. No test harness: L's interpreter runs on main's thread and stack.
use l::{Attr, Bool, Ctx, Embed, EnumCode, Flow, Open, Start, Status};           // the options of a start, and the types of the lanes read back
use std::os::unix::net::UnixStream;                                             // a quiet descriptor: its watch pumps the event loop
extern "C" {                                                                    // libc, which std links already
  fn signal(sig: i32, handler: usize) -> usize;                                 // gives back the handler it replaces
  fn openpty(ours: &mut i32, theirs: &mut i32, name: *mut u8,                   // a new terminal: both ends
    mode: *const u8, size: *const u8) -> i32;                                   // NULL for each: the defaults
  fn dup2(old: i32, new: i32) -> i32;                                           // put a descriptor at a number
}                                                                               // so the test needs no crate for three calls
const SIGINT: i32 = 2;                                                          // the same number on Linux and macOS
/// A client of this same process: it can read, and it cannot write.
fn client(port: u16) -> l::Result<()> {                                         // runs on its own thread, with its own context
  let ctx = Ctx::start(Start::Client)?;                                         // a client beside the embedded context
  let mut conn = ctx.open(Open::tcp(b"127.0.0.1", port))?;                      // over TCP to the embedded interpreter
  assert_eq!(conn.eval("kept")?.unbox::<i64>()?, 7);                            // reading is allowed
  let e = conn.eval("kept::8").err().expect("a refused write");                 // writing is not
  assert_eq!((e.status, &e.message[..]), (Status::REMOTE, &b"noupdate"[..]));   // read_only, by name
  assert_eq!(format!("{e:?}"), "L_REMOTE: noupdate");                           // what a main that returns it prints
  Ok(())                                                                        // the connection closes, then the context stops
}                                                                               // the server never saw kept change
/// A lease handed off as its raw descriptor outlives its context, and any
/// thread may read and release it.
fn lease() -> l::Result<()> {                                                   // runs off the main thread, with a client context
  const N: usize = 1 << 18;                                                     // 2 MiB: a vector under 1 MiB cannot leave its context
  let ctx = Ctx::start(Start::Client)?;                                         // either provider
  let v = ctx.array(&[3i64; N], Attr::None)?;                                   // raw lanes with one owner
  let raw = v.into_span::<i64>().map_err(|(_, e)| e)?.into_raw() as usize;      // ours to release now; an address may cross threads
  ctx.stop();                                                                   // the lanes stay
  let sum = std::thread::spawn(move || unsafe {                                 // SAFETY: the one owner of a live lease
    let l = raw as *const l::sys::l_lease;                                      // the descriptor again
    let (lanes, n) = ((*l).span.data.cast::<i64>(), (*l).span.len);             // valid until release
    let sum: i64 = std::slice::from_raw_parts(lanes, n).iter().sum();           // read before the release
    (*l).release.expect("release")(l);                                          // exactly once
    sum                                                                         // the lanes are gone, the answer is not
  });                                                                           // the reader owns the lease and frees it
  assert_eq!(sum.join().expect("reader"), 3 * N as i64);                        // every lane arrived
  Ok(())                                                                        // nothing left to release
}                                                                               // the context stopped long before the lanes were read
fn main() -> l::Result<()> {                                                    // one embedded session with every option set
  std::thread::spawn(lease).join().expect("lease thread")?;                     // before the interpreter starts
  let home = format!("l-home-{}", std::process::id());                          // a name of our own
  let home = std::env::temp_dir().join(home);                                   // in the temporary directory
  std::fs::create_dir(&home).expect("home");                                    // an L home of our own
  std::fs::write(home.join("probe.q"), "kept:7\n").expect("probe.q");           // a script only that home has
  let old = unsafe { signal(SIGINT, 0) };                                       // SAFETY: the default action, installed on the main thread
  let (mut ours, mut term) = (0, 0); let no = std::ptr::null();                 // ours stays open: closing it hangs the terminal up
  let ok = unsafe { openpty(&mut ours, &mut term, no as _, no, no) };           // SAFETY: two live outputs, no options
  assert!(ok == 0 && unsafe { dup2(term, 0) } == 0);                            // SAFETY: stdin is that terminal from here on
  std::env::set_var("LINES", "40"); std::env::set_var("COLUMNS", "100");        // what console reads
  let opts = Embed { workers: 2, home: home.as_os_str().as_encoded_bytes(),     // two worker threads, our home
    read_only: true, signals: true, console: true };                            // the three flags
  let ctx = match Ctx::start(Start::Embed(opts)) {                              // the one embedded start of this process
    Err(e) if e.status == Status::UNSUPPORTED => {                              // libl has no interpreter
      std::fs::remove_dir_all(&home).expect("clean");                           // nothing was started
      println!("embed: lease and refusal only (libl)");                         // all that this provider can show
      return Ok(());                                                            // the client library cannot do more: not a failure
    }                                                                           // every option below needs the interpreter
    r => r?,                                                                    // the embedded context
  };                                                                            // with two workers, our home and a terminal
  assert_ne!(unsafe { signal(SIGINT, old) }, 0);                                // SAFETY: puts the old one back; signals installed a handler
  let mut host = ctx.open(Open::Host)?;                                         // evaluate in this process
  assert_eq!(host.eval("system\"s\"")?.unbox::<i32>()?, 2);                     // workers
  let size = host.eval("system\"c\"")?;                                         // console: rows and columns
  assert_eq!(size.span::<i32>()?, [40, 100]);                                   // from the environment
  host.eval("\\l probe.q")?;                                                    // home: found there, not in the current directory
  assert!(bool::from(host.eval("kept=7")?.unbox::<Bool>()?));                   // a boolean atom, as a bool
  assert!(!bool::from(Bool::from(false)));                                      // and false stays false
  host.eval("system\"p 127.0.0.1:0W\"")?;                                       // listen on a free port, on this machine only
  let port = host.eval("\"j\"$system\"p\"")?.unbox::<i64>()?;                   // which one
  let peer = std::thread::spawn(move || client(port as u16));                   // needs this thread to run the event loop
  let (a, _quiet) = UnixStream::pair().expect("socket pair");                   // never readable while _quiet lives
  let mut w = ctx.open(Open::watch(a.into(), |_, _, _| Ok(Flow::Keep)))?;       // recv on a watch is the pump
  while !peer.is_finished() { w.recv(50)?; }                                    // serve the client
  peer.join().expect("client thread")?;                                         // its assertions and its errors
  host.eval("dom:`a`b`c")?;                                                     // a symbol list to enumerate over
  let e = ctx.enums("dom", &[2, i32::MIN, 0], Attr::None)?;                     // c, null, a
  let codes = [2, i32::MIN, 0].map(EnumCode);                                   // the positions in dom
  assert_eq!(e.span::<EnumCode>()?, codes);                                     // the null has no position
  drop((e, w, size, host)); ctx.stop();                                         // the one session of this process ends
  std::fs::remove_dir_all(&home).expect("clean");                               // leave nothing behind
  println!("embed: ok");                                                        // every option and call checked
  Ok(())                                                                        // the context and the files of this test are gone
}                                                                               // any error before this is printed and gives exit status 1
