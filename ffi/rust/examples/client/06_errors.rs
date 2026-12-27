//! 06_errors: trigger common failures and check their statuses and messages.
//! Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
//!   cargo run --example client_06_errors -- [port [host]]   (in ffi/rust)
use l::{Ctx, Endpoint, Ipc, Open, Start, Status};                               // Ipc configures the server address and connection deadlines.
use std::process::ExitCode;                                                     // ExitCode is main's exit status. SUCCESS is 0 and FAILURE is 1.

fn expect<T>(bad: &mut u32, what: &str, r: l::Result<T>, want: Status) {        // Print one case and count it if its status is not the expected one.
    let (got, msg) = match &r {                                                 // Borrow the result to obtain a status and printable message.
        Ok(_) => (Status::OK, String::new()),                                   // Success has no message.
        Err(e) => (e.status, String::from_utf8_lossy(&e.message).into()),       // Copy the message into a String, replacing invalid UTF-8 for display.
    };                                                                          // The result stays alive until expect returns.
    println!("{what:<26} {:<10} {msg}", got.name());                            // Print the case, the status's C name and the message.
    *bad += u32::from(got != want);                                             // Count any unexpected status, including unexpected success.
}                                                                               // Returning from expect drops r and any successful value or connection it owns.

fn run(host: &[u8], port: u16) -> l::Result<u32> {                              // Return the number of unexpected statuses, or the error of a failed setup step.
    let ctx = Ctx::start(Start::Client)?;                                       // Start a client context owned by this thread. Dropping it stops the context.
    let mut c = ctx.open(Open::tcp(host, port))?;                               // Connect and log in. Refusal gives Status::IO, rejected login Status::REMOTE and expiry Status::TIMEOUT.
    let mut bad = 0;                                                            // Counts the cases whose status differed from the expected one.
    let b = &mut bad;                                                           // A mutable borrow of the count, lent to each expect call.
    expect(b, "refused connect", ctx.open(Open::tcp(b"127.0.0.1", 1)),          // Assume local port 1 is unused so the connection will be refused.
        Status::IO);                                                            // A refused connection gives Status::IO.
    expect(b, "remote error", c.eval("1+`a"), Status::REMOTE);                  // Adding an integer to a symbol produces a server type error, reported as Status::REMOTE.
    expect(b, "same conn after it", c.eval("1+1"), Status::OK);                 // Verify that the same connection still works after a server evaluation error.
    expect(b, "recv deadline", c.recv(50), Status::TIMEOUT);                    // Expect Status::TIMEOUT after 50 ms without a complete message. Keep c and any partial data.
    expect(b, "bad call name", c.call("9lives", &[]), Status::ARG);             // A leading digit makes this name invalid. Status::ARG is returned before sending.
    let v = c.eval("1 2 3")?;                                                   // Get three signed 64-bit integers for the type and index checks.
    let a = ctx.item(v.as_ref(), 0)?;                                           // Borrow v and get its first integer as a separate owned value.
    expect(b, "unbox a long as f64", a.unbox::<f64>(), Status::TYPE);           // Reading an integer as f64 is refused with Status::TYPE. Nothing is converted.
    expect(b, "item 5 of 1 2 3", ctx.item(v.as_ref(), 5), Status::RANGE);       // Valid indexes run from 0 to the length minus 1, so index 5 gives Status::RANGE.
    let t = c.eval("([]a:1 2)")?;                                               // Create a two-row table whose only column is a, for the missing-column test.
    expect(b, "field `b of ([]a)", ctx.field(t.as_ref(), "b"), Status::MISSING);// The table has no column b, so Status::MISSING. Names are matched byte for byte.
    let mut ipc = Ipc::new(Endpoint::Tcp { host, port });                       // Prepare separate TCP options for the deliberate reply timeout.
    ipc.io_ms = 200;                                                            // Limit replies and write stalls to 200 ms. Either timeout closes this connection.
    let mut d = ctx.open(Open::Ipc(ipc))?;                                      // Open a second connection so the timeout cannot disrupt c.
    expect(b, "reply past io_ms",                                               // Run a deliberately slow query on the second connection.
        d.eval("{t:.z.p+0D00:00:01;while[.z.p<t];1}[]"), Status::TIMEOUT);      // Loop on the server clock for one second. The 200 ms reply timeout closes d's socket.
    expect(b, "eval after that", d.eval("1"), Status::CLOSED);                  // The socket is closed. Another query gives Status::CLOSED until the handle is dropped.
    println!("{bad} unexpected");                                               // Zero means every actual status matched its expected status.
    Ok(bad)                                                                     // Return the count. d and c close, and then ctx stops.
}                                                                               // Rust keeps these values and connections within ctx's lifetime.

fn main() -> ExitCode {                                                         // Read connection settings and translate the result into a process exit code.
    let arg = |i, var| std::env::args().nth(i).or(std::env::var(var).ok());     // Read argument i, or else the environment variable var.
    let port = arg(1, "L_PORT").map_or(Ok(5010), |p| p.parse()).unwrap_or(0);   // Default to port 5010. An unparsable port becomes 0, where connecting fails.
    let host = arg(2, "L_HOST").unwrap_or("127.0.0.1".into());                  // Default to the local machine. A supplied hostname may require DNS.
    let r = run(host.as_bytes(), port);                                         // Err means a setup step failed. Ok carries the number of unexpected statuses.
    if let Err(e) = &r { eprintln!("setup: {e}") }                              // Report a failed setup step. Cases before it may already have printed.
    if r == Ok(0) { ExitCode::SUCCESS } else { ExitCode::FAILURE }              // Exit 0 only if every case matched.
}                                                                               // Every L value and connection was dropped inside run.
