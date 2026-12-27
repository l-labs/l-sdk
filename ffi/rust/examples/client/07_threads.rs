//! 07_threads: one context and one connection per thread, all at once.
//! A Ctx and its Conns belong to the thread that started it (neither is Send),
//! so each worker starts its own; nothing L made is shared or locked.
//! Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
//!   cargo run --example client_07_threads -- [port [host]]   (in ffi/rust)
use l::{Ctx, Error, Open, Start, Status};                                       // L's client types and the errors each worker can return.
use std::process::ExitCode;                                                     // ExitCode is main's exit status. SUCCESS is 0 and FAILURE is 1.

fn work(host: &[u8], port: u16, id: i64) -> l::Result<()> {                     // A worker starts a context, opens a connection, runs one query and stops.
    let ctx = Ctx::start(Start::Client)?;                                       // Start a client context owned by this thread. Dropping it stops the context.
    let mut c = ctx.open(Open::tcp(host, port))?;                               // Open this worker's own connection so it receives only its own replies.
    let k = 100_000 * (id + 1);                                                 // Choose a different k per worker. L's til k produces the integers 0 through k-1.
    let n = c.eval(format!("sum til {k}"))?.unbox::<i64>()?;                    // Wait for this worker's sum and copy the integer. Other workers may be querying at the same time.
    println!("thread {id}: sum til {k} = {n}");                                 // Print the result. Lines from different workers may appear in any order.
    let ok = n == k * (k - 1) / 2;                                              // Compare the reply with the arithmetic sum of 0 through k-1.
    if ok { Ok(()) } else { Err(Error::new(Status::RANGE, "bad sum")) }         // Return our own Status::RANGE if the sum is wrong.
}                                                                               // c closes and ctx stops here, on the thread that created them, as required.

fn main() -> ExitCode {                                                         // Start every worker, then join them all.
    let arg = |i, var| std::env::args().nth(i).or(std::env::var(var).ok());     // Read argument i, or else the environment variable var.
    let port = arg(1, "L_PORT").map_or(Ok(5010), |p| p.parse()).unwrap_or(0);   // Default to port 5010. An unparsable port becomes 0, where connecting fails.
    let host = arg(2, "L_HOST").unwrap_or("127.0.0.1".into());                  // Default to the local machine. A supplied hostname may require DNS.
    let h = host.as_bytes();                                                    // Share a read-only view of the host string without copying its bytes.
    let bad = std::thread::scope(|s| {                                          // The scope joins its workers before the borrowed host string can expire.
        let hs: Vec<_> = (0..4).map(|id|                                        // Start four workers before joining any.
            s.spawn(move || work(h, port, id))).collect();                      // Start each worker with its own number and a shared borrow of the host. Save its join handle.
        hs.into_iter().map(|h| h.join().unwrap())                               // Join each worker. unwrap would re-raise a worker's panic here.
            .filter_map(Result::err).inspect(|e| eprintln!("{e}")).count()      // Print and count each worker's error.
    });                                                                         // Every worker has returned.
    println!("{} of 4 threads ok", 4 - bad);                                    // Subtract failed queries from the four joined workers.
    if bad == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }                // Exit 0 only if every worker succeeded.
}                                                                               // This thread never created a context.
