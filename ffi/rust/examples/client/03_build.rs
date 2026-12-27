//! 03_build: build a vector, a dict and a table; store them on the server.
//! Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
//!   cargo run --example client_03_build -- [port [host]]   (in ffi/rust)
use l::{Attr, Ctx, Open, Start, Status, Sym};                                   // L's client types, including Sym for names and Attr for vector properties.
use std::process::ExitCode;                                                     // ExitCode is main's exit status. SUCCESS is 0 and FAILURE is 1.

fn run(host: &[u8], port: u16) -> l::Result<()> {                               // Return the first L error through ? or Ok(()) on success.
    let ctx = Ctx::start(Start::Client)?;                                       // Start a client context owned by this thread. Dropping it stops the context.
    let mut c = ctx.open(Open::tcp(host, port))?;                               // Connect and log in. Refusal gives Status::IO, rejected login Status::REMOTE and expiry Status::TIMEOUT.
    let syms = [Sym::new(b"NVDA"), Sym::new(b"AMD"), Sym::new(b"INTC")];        // Each Sym borrows the bytes of a stock symbol's name.
    let vs = ctx.array(&syms, Attr::None)?;                                     // Copy the names into an owned symbol vector with no special properties requested.
    let vp = ctx.array(&[131.25f64, 160.5, 21.75], Attr::None)?;                // Copy the three prices into an owned vector of 64-bit floating-point numbers.
    let vq = ctx.array(&[300i64, 200, 100], Attr::None)?;                       // Copy the quantities into an owned vector of signed 64-bit integers.
    let d = ctx.dict(vs.as_ref(), vp.as_ref())?;                                // Map symbols to prices. The dictionary retains both vectors. Unequal lengths give Status::RANGE.
    let t = ctx.table(&[(b"sym", vs.as_ref()), (b"px", vp.as_ref()),            // Lend each column's name and vector. The table retains the vectors.
                        (b"qty", vq.as_ref())], 0)?;                            // Build a table without key columns. Unequal column lengths give Status::ARG.
    let (price, orders) = (ctx.atom(Sym::new(b"price"))?,                       // Make the symbol naming the server variable for the dictionary.
                           ctx.atom(Sym::new(b"orders"))?);                     // Make the symbol naming the server variable for the table.
    c.send("set", &[price.as_ref(), d.as_ref()])?;                              // Lend the name and dictionary to set. Wait for the write only. Success does not confirm storage.
    c.call("set", &[orders.as_ref(), t.as_ref()])?;                             // Lend the name and table to set. Wait for the returned symbol orders and drop it.
    let rows = c.eval("count orders")?.unbox::<i64>()?;                         // Ask for the row count and copy it into i64. A different reply type gives Status::TYPE.
    let amd = c.eval("price`AMD")?.unbox::<f64>()?;                             // Look up AMD in price after the earlier set request and copy its 64-bit price.
    println!("orders has {rows} rows; price`AMD is {amd:.2}");                  // Expect 3 rows and 160.50.
    if rows != 3 { return Err(l::Error::new(Status::RANGE, "lost rows")) }      // Report our own Status::RANGE if the server's row count differs from three.
    Ok(())                                                                      // Returning drops every value and the connection, and then ctx, which stops the context.
}                                                                               // Rust keeps these values and connections within ctx's lifetime.

fn main() -> ExitCode {                                                         // Read connection settings and translate the result into a process exit code.
    let arg = |i, var| std::env::args().nth(i).or(std::env::var(var).ok());     // Read argument i, or else the environment variable var.
    let port = arg(1, "L_PORT").map_or(Ok(5010), |p| p.parse()).unwrap_or(0);   // Default to port 5010. An unparsable port becomes 0, where connecting fails.
    let host = arg(2, "L_HOST").unwrap_or("127.0.0.1".into());                  // Default to the local machine. A supplied hostname may require DNS.
    let r = run(host.as_bytes(), port);                                         // Run the example. Err carries the status and its message.
    if let Err(e) = &r { eprintln!("{e}") }                                     // Print the status name and any diagnostic to stderr.
    if r.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }               // Exit 0 on success and 1 on any failure.
}                                                                               // Every L value and connection was dropped inside run.
