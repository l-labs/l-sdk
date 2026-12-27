//! 02_call: call a named function with arguments and read the table it returns.
//! Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
//!   cargo run --example client_02_call -- [port [host]]   (in ffi/rust)
use l::{Ctx, Open, Start, Status, Sym};                                         // L's client context, connection options, status codes and symbol type.
use std::process::ExitCode;                                                     // ExitCode is main's exit status. SUCCESS is 0 and FAILURE is 1.

const SETUP: &str = concat!(                                                    // Join the L source fragments into one server request.
    "trades:([]sym:`IBM`MSFT`IBM`AAPL`IBM;px:101.5 250.25 102 190.75 99.5;",    // ([] starts a table. Backticks introduce symbol names, and px holds five prices.
    "qty:100 200 300 400 500);",                                                // Add one signed 64-bit quantity per trade and finish the table.
    "pick:{[s;lo] select from trades where sym=s, qty>=lo}");                   // Define pick to keep trades with symbol s and quantity at least lo.

fn run(host: &[u8], port: u16) -> l::Result<()> {                               // Return the first L error through ? or Ok(()) on success.
    let ctx = Ctx::start(Start::Client)?;                                       // Start a client context owned by this thread. Dropping it stops the context.
    let mut c = ctx.open(Open::tcp(host, port))?;                               // Connect and log in. Refusal gives Status::IO, rejected login Status::REMOTE and expiry Status::TIMEOUT.
    c.eval(SETUP)?;                                                             // Define trades and pick on the server. Drop the unused reply immediately.
    let (s, lo) = (ctx.atom(Sym::new(b"IBM"))?, ctx.atom(200i64)?);             // Copy IBM and 200 into owned L values. Sym selects a symbol and i64 a signed 64-bit integer.
    let t = c.call("pick", &[s.as_ref(), lo.as_ref()])?;                        // Lend both arguments and wait for the matching trades in a new Val.
    let m = t.info()?;                                                          // Read t's metadata. m.len is the row count.
    if m.kind != l::sys::L_TABLE {                                              // Require a plain table so parts returns names and columns.
        return Err(l::Error::new(Status::TYPE, "pick did not return a table")); // Report the unexpected result as our own Status::TYPE.
    }                                                                           // From here on t is known to be a plain table.
    let (names, _cols) = ctx.parts(t.as_ref())?;                                // Borrow t to get two owned values. Only the column names are needed here.
    let mut hdr = vec![Sym::new(b""); names.info()?.len as usize];              // Make one empty Sym per column name for read to fill.
    names.read(0, &mut hdr)?;                                                   // Fill hdr with symbols whose bytes borrow names. A symbol span would return Status::COPY.
    for n in &hdr { print!("{:<8}", String::from_utf8_lossy(n.as_bytes()?)) }   // Print the header: sym px qty. Each Sym borrows names, so use it while names is alive.
    let sym = ctx.field(t.as_ref(), "sym")?;                                    // Borrow t to get an owned symbol column. An absent name gives Status::MISSING.
    let px = ctx.field(t.as_ref(), "px")?;                                      // Borrow t to obtain an owned price column. A missing name gives Status::MISSING.
    let qty = ctx.field(t.as_ref(), "qty")?;                                    // Get the quantity column. Its integer type is checked when read.
    for i in 0..m.len as usize {                                                // Print one line per row.
        let (mut s, mut p, mut q) = ([Sym::new(b"")], [0f64], [0i64]);          // One-element buffers receive a cell from each column.
        sym.read(i, &mut s)?;                                                   // Read one symbol at row i. Its bytes borrow sym. A type mismatch gives Status::TYPE.
        px.read(i, &mut p)?;                                                    // Copy one 64-bit price into p. Any other element type gives Status::TYPE.
        qty.read(i, &mut q)?;                                                   // Copy one signed 64-bit quantity. A type mismatch gives Status::TYPE.
        let name = String::from_utf8_lossy(s[0].as_bytes()?);                   // A symbol is bytes and not always UTF-8, so convert it lossily for printing.
        print!("\n{name:<8}{:<8.2}{}", p[0], q[0]);                             // Expect IBM 102.00 300 and then IBM 99.50 500.
    }                                                                           // Both rows are IBM trades of at least 200 shares.
    println!("\n{} rows", m.len);                                               // Expect two rows after filtering for IBM and quantities of at least 200.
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
