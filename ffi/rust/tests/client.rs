//! What a client relies on: every type there and back with its null, time
//! limits, and a new connection after a lost one. The server is L in this same
//! process (L_PROVIDER=embedl), served from main's thread; the client runs on
//! its own. Under libl only the types run, without a server.
use l::{Attr, Bool, Char, Conn, Ctx, Date, Datetime, Embed, Endpoint, Flow};    // the types of the lanes, and what a start needs
use l::{Guid, Ipc, Minute, Month, Open, ReadLane, Second, Start, Status};       // Ipc has the time limits
use l::{Sym, Time, Timespan, Timestamp, Val};                                   // the last of the lanes
use std::{net::TcpListener, os::unix::net::UnixStream, time::Instant};          // a free port, a quiet descriptor, a clock
const HOST: &[u8] = b"127.0.0.1";                                               // this machine only
/// The lanes of a vector, copied out: symbols can't be lent.
fn lanes<'a, T: ReadLane<'a>>(v: &'a Val, zero: T) -> l::Result<Vec<T>> {       // zero only fills the buffer
  let mut out = vec![zero; v.info()?.len as usize];                             // one place for each item
  v.read(0, &mut out)?;                                                         // TYPE if the vector isn't of type T
  Ok(out)                                                                       // copies, but for the names of symbols
}                                                                               // they live as long as v
/// Two lanes of each type, the second one L's null, go through a frame and, if
/// there is a server, to it and back. L must agree on the type and the null.
fn types(ctx: &Ctx, mut conn: Option<&mut Conn>) -> l::Result<()> {             // a client context makes every type by itself
  macro_rules! there_and_back { ($($code:literal $two:expr),+) => {$({          // the type's letter in L, and the two lanes
    let two = $two;                                                             // the null is the second lane
    let v = ctx.array(&two, Attr::None)?;                                       // copied into L
    let frame = ctx.dumps(v.as_ref(), l::Wire::Auto)?;                          // as it would travel
    let back = ctx.loads(frame.span::<u8>()?)?;                                 // and what arrives
    let same = format!("{two:?}");                                              // as text, because a NaN is not equal to itself
    assert_eq!(format!("{:?}", lanes(&back, two[0])?), same);                   // no lane has changed
    if let Some(conn) = conn.as_mut() {                                         // with a server
      let back = conn.call("reverse", &[v.as_ref()])?;                          // L gives them back in the other order
      let mut back = lanes(&back, two[0])?; back.reverse();                     // so it has really read them
      assert_eq!(format!("{back:?}"), same);                                    // over the network
      let kind = conn.call(".Q.ty", &[v.as_ref()])?.unbox::<Char>()?;           // what L calls the type
      assert_eq!(kind, Char($code));                                            // not only a type of the same width
      let null = conn.call("null", &[v.as_ref()])?;                             // one boolean for each lane
      let null = lanes(&null, Bool::from(false))?;                              // copied: not every boolean vector can be lent
      let plain = matches!($code, b'b' | b'x');                                 // boolean and byte have no null of their own
      assert_eq!(null, [false, !plain].map(Bool::from), "{same}");              // only the second lane is null
    }                                                                           // without a server the frame was the whole way
  })+} }                                                                        // one block for each type
  there_and_back!(                                                              // the nulls are those of the table in README.md
    b'b' [Bool::from(true), Bool::from(false)], b'x' [7u8, 0],                  // false and 0 are ordinary values
    b'g' [Guid([7; 16]), Guid([0; 16])], b'c' [Char(b'a'), Char(b' ')],         // all bytes 0, and a space
    b'h' [7i16, i16::MIN], b'i' [7i32, i32::MIN], b'j' [7i64, i64::MIN],        // the lowest number
    b'e' [7f32, f32::NAN], b'f' [7f64, f64::NAN],                               // not a number
    b'p' [Timestamp(7), Timestamp(i64::MIN)],                                   // nanoseconds
    b'n' [Timespan(7), Timespan(i64::MIN)],                                     // nanoseconds, too
    b'm' [Month(7), Month(i32::MIN)], b'd' [Date(7), Date(i32::MIN)],           // months and days
    b'z' [Datetime(7.5), Datetime(f64::NAN)],                                   // days with a fraction
    b'u' [Minute(7), Minute(i32::MIN)], b'v' [Second(7), Second(i32::MIN)],     // from midnight
    b't' [Time(7), Time(i32::MIN)]);                                            // milliseconds
  let v = ctx.array(&[Sym::new(b"IBM"), Sym::new(b"")], Attr::None)?;           // a symbol's null is the empty name
  for name in lanes(&v, Sym::new(b""))?.iter().zip([&b"IBM"[..], b""]) {        // each name beside what it should be
    assert_eq!(name.0.as_bytes()?, name.1);                                     // the bytes borrow v
  }                                                                             // Sym has no Debug, so it isn't in the list above
  if let Some(conn) = conn {                                                    // with a server
    let null = conn.call("null", &[v.as_ref()])?;                               // what L says
    let null = lanes(&null, Bool::from(false))?;                                // one boolean for each name
    assert_eq!(null, [false, true].map(Bool::from));                            // only the empty one
  }                                                                             // every type that a client can send has been there
  Ok(())                                                                        // the values end here
}                                                                               // the context goes on
/// The client's thread: types, limits, and connections that end.
fn client(port: u16) -> l::Result<()> {                                         // the server runs on main's thread
  let ctx = Ctx::start(Start::Client)?;                                         // one context for all connections
  let to = Endpoint::Tcp { host: HOST, port };                                  // always the same server
  let mut conn = ctx.open(Open::tcp(HOST, port))?;                              // without limits
  types(&ctx, Some(&mut conn))?;                                                // each type over the network
  let t = Instant::now();                                                       // recv has a limit of its own
  let none = conn.recv(100).err().map(|e| e.status);                            // nobody sends anything
  assert_eq!(none, Some(Status::TIMEOUT));                                      // not AGAIN: that is the answer to a look
  assert!(t.elapsed().as_millis() >= 99);                                       // it did wait
  assert_eq!(conn.eval("6*7")?.unbox::<i64>()?, 42);                            // and the connection goes on
  let hasty = Ipc { io_ms: 200, ..Ipc::new(to) };                               // a reply may take 0.2 s
  let mut late = ctx.open(Open::Ipc(hasty))?;                                   // a second connection
  let t = Instant::now();                                                       // the limit counts from the request
  let e = late.eval("{t:.z.p+0D00:00:01;while[.z.p<t]}[]").err();               // a second of work
  assert_eq!(e.map(|e| e.status), Some(Status::TIMEOUT));                       // given up
  assert!((199..900).contains(&t.elapsed().as_millis()));                       // in time, long before the reply
  let e = late.eval("1").err().map(|e| e.status);                               // the reply may still come: nobody could tell whose it is
  assert_eq!(e, Some(Status::CLOSED));                                          // so the connection is over
  let mut again = ctx.open(Open::tcp(HOST, port))?;                             // waits until the server has done its second
  assert_eq!(again.eval("1+1")?.unbox::<i64>()?, 2);                            // a new connection works
  let e = again.eval("hclose .z.w").err().map(|e| e.status);                    // now the server ends it
  assert!(matches!(e, Some(Status::CLOSED | Status::IO)), "{e:?}");             // instead of a reply
  let mut again = ctx.open(Open::tcp(HOST, port))?;                             // the program connects again
  assert_eq!(again.eval("2+2")?.unbox::<i64>()?, 4);                            // with the same context
  let free = TcpListener::bind(("127.0.0.1", 0)).expect("bind");                // a port that was free a moment ago
  let gone = free.local_addr().expect("address").port();                        // its number
  drop(free);                                                                   // and nobody listens there now
  let e = ctx.open(Open::tcp(HOST, gone)).err().map(|e| e.status);              // no server
  assert_eq!(e, Some(Status::IO));                                              // said at once, not after connect_ms
  Ok(())                                                                        // connections first, then the context
}                                                                               // the first connection was alive all the time
fn main() -> l::Result<()> {                                                    // the server, or only the types
  let ctx = match Ctx::start(Start::Embed(Embed { workers: 2,                   // two threads are enough
      ..Embed::default() })) {                                                  // this process's one L
    Err(e) if e.status == Status::UNSUPPORTED => {                              // libl has no interpreter
      types(&Ctx::start(Start::Client)?, None)?;                                // what needs no server
      println!("client: types only (libl)");                                    // the rest wants embedl
      return Ok(());                                                            // not a failure
    }                                                                           // any other error is one
    r => r?,                                                                    // L runs
  };                                                                            // on this thread
  let mut host = ctx.open(Open::Host)?;                                         // to set the server up
  host.eval("system\"p 127.0.0.1:0W\"")?;                                       // listen on a free port, on this machine only
  let port = host.eval("\"j\"$system\"p\"")?.unbox::<i64>()?;                   // which one
  let work = std::thread::spawn(move || client(port as u16));                   // it needs this thread to serve it
  let (a, _quiet) = UnixStream::pair().expect("socket pair");                   // never readable while _quiet lives
  let mut w = ctx.open(Open::watch(a.into(), |_, _, _| Ok(Flow::Keep)))?;       // recv on a watch runs L's loop
  while !work.is_finished() { w.recv(20)?; }                                    // serve the client
  work.join().expect("client thread")?;                                         // its assertions and its errors
  println!("client: ok");                                                       // types, limits and new connections
  Ok(())                                                                        // the watch, the session and L end
}                                                                               // any error before this gives exit status 1
