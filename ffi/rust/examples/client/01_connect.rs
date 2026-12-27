//! 01_connect: open a connection, evaluate source, read the answer, close.
//! Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
//!   cargo run --example client_01_connect -- [port [host]]   (in ffi/rust)
use std::process::ExitCode;                                                     // ExitCode is main's exit status. SUCCESS is 0 and FAILURE is 1.

fn run(host: &[u8], port: u16) -> l::Result<()> {                               // Return the first L error through ? or Ok(()) on success.
    let ctx = l::Ctx::start(l::Start::Client)?;                                 // Start a client context owned by this thread. Dropping it stops the context.
    let mut c = ctx.open(l::Open::tcp(host, port))?;                            // Connect and log in. Refusal gives Status::IO, rejected login Status::REMOTE and expiry Status::TIMEOUT.
    let v = c.eval("sum til 10")?;                                              // Ask the server to sum 0 through 9. The returned Val belongs to ctx. Server errors give Status::REMOTE.
    c.close();                                                                  // Close c and its socket now. v belongs to ctx and stays valid.
    let m = v.info()?;                                                          // Read v's kind, type and length without consuming it.
    let n = v.unbox::<i64>()?;                                                  // Copy one signed 64-bit integer into n. Any other type or a collection gives Status::TYPE.
    println!("sum til 10 = {n} (kind {}, type {})", m.kind, m.r#type);          // Expect 45. Kind 1 means one value and type 7 means a signed 64-bit integer.
    Ok(())                                                                      // Returning drops v and then ctx. Rust drops locals in reverse order of declaration.
}                                                                               // Rust keeps these values and connections within ctx's lifetime.

fn main() -> ExitCode {                                                         // Read connection settings and translate the result into a process exit code.
    let arg = |i, var| std::env::args().nth(i).or(std::env::var(var).ok());     // Read argument i, or else the environment variable var.
    let port = arg(1, "L_PORT").map_or(Ok(5010), |p| p.parse()).unwrap_or(0);   // Default to port 5010. An unparsable port becomes 0, where connecting fails.
    let host = arg(2, "L_HOST").unwrap_or("127.0.0.1".into());                  // Default to the local machine. A supplied hostname may require DNS.
    let r = run(host.as_bytes(), port);                                         // Run the example. Err carries the status and its message.
    if let Err(e) = &r { eprintln!("{e}") }                                     // Print the status name and any diagnostic to stderr.
    if r.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }               // Exit 0 on success and 1 on any failure.
}                                                                               // Every L value and connection was dropped inside run.
