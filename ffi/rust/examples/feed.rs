//! A feed handler. A producer thread serves 16-byte trade records (seq i64,
//! px f64, little-endian) over TCP in chunks that split records. L watches
//! the socket; the closure reads what arrived, frames the whole records and
//! hands each batch to L's upd; Watch::recv (recv on a watch) drives L's loop.
//! Run in ffi/rust, with L_LIB_DIR naming the SDK's lib directory:
//!   L_PROVIDER=embedl cargo run --example feed        (prints 100000)
//! Inside the L executable (a plugin), open the watch the same way, call
//! `detach()` on the Watch and return: L's own loop fires it.
use l::{Attr, Ctx, Embed, Error, Flow, Open, Result, Start, Status};            // a watch, and the embedded session that stores the trades
use std::cell::Cell;                                                            // the closure tells main that the stream ended
use std::io::{ErrorKind, Read, Write};                                          // the socket's reads and writes, and WouldBlock
use std::net::{TcpListener, TcpStream};                                         // a real socket, as an exchange would offer
use std::rc::Rc;                                                                // main and the closure share one flag
use std::time::{Duration, Instant};                                             // so a lost producer cannot hang the example
const N: i64 = 100_000;                                                         // records
fn io(e: std::io::Error) -> Error { Error::new(Status::IO, e.to_string()) }     // carry a socket error through L
/// Serve N records to the first client, 1000 bytes at a time, then close.
fn produce(listener: TcpListener) -> std::io::Result<()> {                      // stands in for the exchange
  let (mut s, _) = listener.accept()?; let feed: Vec<u8> = (0..N)               // one client; feed is the whole stream in memory
    .flat_map(|i| [i.to_le_bytes(), (i as f64 / 4.0).to_le_bytes()]).flatten()  // seq, then px: 16 bytes with no gap
    .collect();                                                                 // 100000 records are 1.6 MB
  feed.chunks(1000).try_for_each(|c| s.write_all(c))                            // EOF ends the watch
}                                                                               // the socket closes when s is dropped
fn main() -> Result<()> {                                                       // drive the watch until EOF
  let ctx = Ctx::start(Start::Embed(Embed::default()))?;                        // start an embedded interpreter
  let mut host = ctx.open(Open::Host)?;                                         // use its local L session
  host.eval("trade:([]seq:`long$();px:`float$())")?;                            // define the empty destination table
  host.eval("upd:{[s;p]`trade insert (s;p);}")?;                                // insert both columns in one call
  let listener = TcpListener::bind("127.0.0.1:0").map_err(io)?;                 // let the OS choose a loopback port
  let addr = listener.local_addr().map_err(io)?;                                // pass the bound address to the reader
  let producer = std::thread::spawn(move || produce(listener));                 // stream independently of the event loop
  let sock = TcpStream::connect(addr).map_err(io)?;                             // connect to the producer
  let mut rd = sock.try_clone().map_err(io)?;                                   // read through a duplicate while L owns sock
  let done = Rc::new(Cell::new(false));                                         // share EOF state with the event loop
  let fin = done.clone();                                                       // move the cloned handle into the callback
  let mut buf = Vec::new();                                                     // preserve partial records between callbacks
  let mut w = ctx.open(Open::watch(sock.into(), move |c, host, _fd| {           // transfer socket ownership to L
    let mut chunk = [0u8; 1 << 16];                                             // read at most 64 KiB per firing
    let n = match rd.read(&mut chunk) {                                         // L sets nonblocking mode
      Ok(0) => {                                                                // a zero length read means EOF
        fin.set(true);                                                          // let the outer loop finish
        return Ok(Flow::Close);                                                 // release the watch and close its socket
      }                                                                         // a part of a record left in buf at EOF is dropped
      Ok(n) => n,                                                               // use the actual byte count
      Err(e) if e.kind() == ErrorKind::WouldBlock => {                          // readiness raced with the read
        return Ok(Flow::Keep)                                                   // try again on the next firing
      }                                                                         // buf is unchanged, so nothing is lost by waiting
      Err(e) => return Err(io(e)),                                              // report the I/O failure to L
    };                                                                          // n is at least 1 from here on
    buf.extend_from_slice(&chunk[..n]);                                         // append only initialized bytes
    let (recs, split) = buf.as_chunks::<16>();                                  // whole records, then the start of a split one
    let (seq, px): (Vec<i64>, Vec<f64>) = recs.iter().map(|r| {                 // decode each fixed width record
        let (s, p) = r.split_at(8);                                             // eight bytes per field
        (i64::from_le_bytes(s.try_into().unwrap()),                             // signed sequence number
          f64::from_le_bytes(p.try_into().unwrap()))                            // price as a double
      }).unzip();                                                               // gather separate columns
    buf.drain(..buf.len() - split.len());                                       // leave the split record for next time
    if !seq.is_empty() {                                                        // skip an empty batch
      let s = c.array(&seq, Attr::None)?; let p = c.array(&px, Attr::None)?;    // copy both columns into this firing's context
      if let Err(e) = host.call("upd", &[s.as_ref(), p.as_ref()]) {             // send both arrays to L before they expire
        eprintln!("upd: {e}");                                                  // log a rejected batch and keep reading
      }                                                                         // the table lacks this batch, and the check at the end tells
    }                                                                           // a read may bring only a part of one record
    Ok(Flow::Keep)                                                              // release the firing's temporaries
  }))?;                                                                         // watch stays live in w
  let deadline = Instant::now() + Duration::from_secs(30);                      // bound the wait for the producer
  while !done.get() && Instant::now() < deadline {                              // stop at EOF or the deadline
    w.recv(100)?;                                                               // process events for at most 100 ms
  }                                                                             // done, or 30 s have passed: the check below tells which
  producer.join().expect("producer thread").map_err(io)?;                       // propagate producer errors
  let rows = host.eval("count trade")?.unbox::<i64>()?;                         // verify the number of rows
  let seqs = host.eval("sum trade`seq")?.unbox::<i64>()?;                       // check the sequence checksum
  if !done.get() || rows != N || seqs != N * (N - 1) / 2 {                      // require EOF and the entire arithmetic series
    return Err(Error::new(Status::ENGINE, format!("{rows} rows")));             // report how many rows survived
  }                                                                             // every record arrived, once
  println!("{rows}");                                                           // print the accepted row count
  Ok(())                                                                        // feed complete
}                                                                               // any error is printed by main, with exit status 1
