//! 05_async: send three requests, receive their echoes and poll between reads.
//! Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
//!   cargo run --example client_05_async -- [port [host]]   (in ffi/rust)
use l::{Conn, Ctx, Endpoint, Error, Ipc, Open, Start, Status};                  // Ipc configures the server address and connection deadlines.
use std::os::fd::AsRawFd;                                                       // sock lends a BorrowedFd. AsRawFd gets its number for poll.
use std::process::ExitCode;                                                     // ExitCode is main's exit status. SUCCESS is 0 and FAILURE is 1.

#[repr(C)]                                                                      // Lay the struct out as C does, to match struct pollfd.
struct PollFd { fd: i32, events: i16, revents: i16 }                            // The descriptor, the events requested and the events that occurred.
extern "C" { fn poll(fds: *mut PollFd, n: Nfds, ms: i32) -> i32; }              // Declare libc's poll directly, so the example needs no extra crate.
#[cfg(target_os = "linux")]                                                     // nfds_t, the type of poll's count argument, differs by platform.
type Nfds = u64;                                                                // On Linux nfds_t is unsigned long.
#[cfg(not(target_os = "linux"))]                                                // Every other platform: macOS and the BSDs.
type Nfds = u32;                                                                // There nfds_t is unsigned int.

fn wait(c: &Conn) -> l::Result<()> {                                            // Borrow c and wait up to 5 s for a socket event.
    let mut p = PollFd { fd: c.sock()?.as_raw_fd(), events: 1, revents: 0 };    // Borrow the socket number for polling. Event 1 requests notification of incoming data.
    match unsafe { poll(&mut p, 1, 5000) } {                                    // Pass one live C-compatible record to poll with a 5 s timeout.
        -1 => Err(Error::new(Status::IO, "poll failed")),                       // Report poll's own failure as Status::IO, this example's choice.
        0 => Err(Error::new(Status::TIMEOUT, "no message in 5 s")),             // Report our own timeout if poll sees no event in 5 s.
        _ => Ok(()),                                                            // A socket event can mean data, closure or an error. Let recv determine which.
    }                                                                           // Never read or close the descriptor. The connection owns it.
}                                                                               // The borrow of c ends when wait returns.

fn run(host: &[u8], port: u16) -> l::Result<()> {                               // Return the first L error through ? or Ok(()) on success.
    let ctx = Ctx::start(Start::Client)?;                                       // Start a client context owned by this thread. Dropping it stops the context.
    let mut ipc = Ipc::new(Endpoint::Tcp { host, port });                       // Start with a 10 s connect/login deadline and no reply deadline.
    ipc.io_ms = 5000;                                                           // Allow 5 s for a reply or 5 s without write progress. Either timeout closes the connection.
    let mut c = ctx.open(Open::Ipc(ipc))?;                                      // Connect and log in. Refusal gives Status::IO. The separate connect deadline defaults to 10 s.
    c.eval("echo:{(neg .z.w) x;}")?;                                            // Define echo on the server. .z.w identifies the caller and neg sends x back as a separate message.
    match c.recv(100) {                                                         // Wait up to 100 ms for a message. None was requested, so expect Status::TIMEOUT.
        Err(e) if e.status == Status::TIMEOUT => println!("recv 100 ms: {e}"),  // Report the expected timeout. The connection and any partial message remain usable.
        Err(e) => return Err(e),                                                // Propagate unexpected receive errors, including an interrupted wait.
        Ok(_) => return Err(Error::new(Status::ARG, "unsent message")),         // A message that did arrive is unexpected. Report it as Status::ARG, this example's choice.
    }                                                                           // The connection is still usable after the receive timeout.
    let x = ctx.atom(42i64)?;                                                   // Make one owned 64-bit integer to lend to all three sends.
    for _ in 0..3 { c.send("echo", &[x.as_ref()])? }                            // Lend x three times. Each send waits for its write, and echo sends a separate message back.
    let (mut got, mut n) = (0, 0);                                              // got sums the echoes and n counts them.
    while n < 3 {                                                               // Count complete echoes only. Retries leave n unchanged.
        match c.recv(l::NO_WAIT) {                                              // Poll for one whole message, which we then own. Status::AGAIN means none is complete yet.
            Ok(m) => (got, n) = (got + m.unbox::<i64>()?, n + 1),               // Add one integer and count it. A wrong type gives Status::TYPE. The owned message then drops.
            Err(e) if e.status == Status::AGAIN => wait(&c)?,                   // No whole message yet. Wait for the socket to become readable, then poll again.
            Err(e) => return Err(e),                                            // Stop on other receive errors. Status::CLOSED means the connection is unusable.
        }                                                                       // Each pass takes one message or waits once.
    }                                                                           // All three echoes have arrived.
    println!("{n} messages, sum {got}");                                        // Expect 3 messages, sum 126.
    if got != 126 { return Err(Error::new(Status::RANGE, "lost an echo")) }     // Report our own Status::RANGE if the three received integers have the wrong sum.
    Ok(())                                                                      // Returning closes the connection and then stops ctx.
}                                                                               // Rust keeps these values and connections within ctx's lifetime.

fn main() -> ExitCode {                                                         // Read connection settings and translate the result into a process exit code.
    let arg = |i, var| std::env::args().nth(i).or(std::env::var(var).ok());     // Read argument i, or else the environment variable var.
    let port = arg(1, "L_PORT").map_or(Ok(5010), |p| p.parse()).unwrap_or(0);   // Default to port 5010. An unparsable port becomes 0, where connecting fails.
    let host = arg(2, "L_HOST").unwrap_or("127.0.0.1".into());                  // Default to the local machine. A supplied hostname may require DNS.
    let r = run(host.as_bytes(), port);                                         // Run the example. Err carries the status and its message.
    if let Err(e) = &r { eprintln!("{e}") }                                     // Print the status name and any diagnostic to stderr.
    if r.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }               // Exit 0 on success and 1 on any failure.
}                                                                               // Every L value and connection was dropped inside run.
