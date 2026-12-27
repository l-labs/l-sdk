//! 04_read: read a large vector in place (span), or copy it out (read) when the
//! status says the storage cannot be lent; then keep one past the context.
//! Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
//!   cargo run --example client_04_read -- [port [host]]   (in ffi/rust)
use l::{Ctx, Open, Start, Status, Sym, Val};                                    // L's client types, including Val for owned values and Sym for symbol names.
use std::process::ExitCode;                                                     // ExitCode is main's exit status. SUCCESS is 0 and FAILURE is 1.

fn sum(v: &Val, q: &str) -> l::Result<i64> {                                    // Borrow a vector of signed 64-bit integers and label the sum with its query.
    let n = v.info()?.len as usize;                                             // Get the number of elements for the block-reading loop.
    let (t, how) = match v.span::<i64>() {                                      // Borrow a read-only integer slice from v. Status::COPY selects block reads.
        Ok(xs) => (xs.iter().sum(), "span"),                                    // Sum the elements in place, from L's own memory, without copying.
        Err(e) if e.status == Status::COPY => {                                 // Compressed or misaligned integers need a copying read.
            let (mut t, mut buf) = (0i64, vec![0i64; 8192]);                    // Use one 8192-element (64 KB) buffer instead of copying the whole vector.
            for o in (0..n).step_by(buf.len()) {                                // Advance by the buffer capacity so consecutive reads do not overlap.
                let k = buf.len().min(n - o);                                   // The final block may be shorter than the buffer.
                v.read(o, &mut buf[..k])?;                                      // Copy or decode k integers starting at offset o. An invalid range gives Status::RANGE.
                t += buf[..k].iter().sum::<i64>();                              // Add only the k newly read integers, especially in the final block.
            }                                                                   // Every element has been read exactly once.
            (t, "read")                                                         // Yield the sum and the label of the read method.
        }                                                                       // Only Status::COPY selects the fallback. Status::TYPE means the vector has the wrong type.
        Err(e) => return Err(e),                                                // Return any other error unchanged.
    };                                                                          // Both successful branches produce a sum and a label for the read method.
    println!("{q:<14} {n} lanes by {how}, sum {t}");                            // Print the query, the element count (l.rs calls an element a lane), the read method and the sum.
    Ok(t)                                                                       // Return the sum. The caller still owns v.
}                                                                               // Nothing of L's is released here. Only the local buffer is.

fn run(host: &[u8], port: u16) -> l::Result<()> {                               // Return the first L error through ? or Ok(()) on success.
    let ctx = Ctx::start(Start::Client)?;                                       // Start a client context owned by this thread. Dropping it stops the context.
    let mut c = ctx.open(Open::tcp(host, port))?;                               // Connect and log in. Refusal gives Status::IO, rejected login Status::REMOTE and expiry Status::TIMEOUT.
    let rnd = c.eval("1000000?1000")?;                                          // Ask for one million random integers from 0 through 999, eight bytes each.
    let seq = c.eval("til 1000000")?;                                           // Ask for 0 through 999999. This sequence may arrive compressed.
    sum(&rnd, "1000000?1000")?;                                                 // Print the random sum and keep rnd for the later transfer attempt.
    if sum(&seq, "til 1000000")? != 499999500000 {                              // Check the sum of 0 through 999999, whichever read method succeeded.
        return Err(l::Error::new(Status::RANGE, "wrong sum"));                  // Report our own Status::RANGE for an incorrect sum.
    }                                                                           // The expected sum does not depend on which read method ran.
    let sym = c.eval("`IBM`MSFT`AAPL")?;                                        // Each backtick begins a symbol name. The reply contains three names.
    let mut nm = [Sym::new(b""); 3];                                            // Make three empty Syms for read to fill. Each will borrow sym.
    sym.read(0, &mut nm)?;                                                      // Read three symbols borrowing sym. A symbol span would give Status::COPY.
    let nm: Vec<_> = nm.iter().map(|s| s.as_bytes()).collect::<Result<_, _>>()?;// Collect byte slices borrowed from sym, propagating any invalid-buffer error.
    println!("symbols        {}", String::from_utf8_lossy(&nm.join(&b' ')));    // Expect IBM MSFT AAPL.
    let lease = match rnd.into_span::<i64>() {                                  // Consume rnd to request a lease. Failure returns the original value and its error.
        Ok(lease) => Some(lease),                                               // The transfer succeeded. rnd is consumed and the lease owns the elements.
        Err((_, e)) if e.status == Status::COPY => None,                        // Transfer is unavailable. Discard the returned vector and continue without a lease.
        Err((_, e)) => return Err(e),                                           // Drop the returned vector and propagate every other transfer error.
    };                                                                          // No borrow of rnd is still alive here, as a transfer requires.
    drop((seq, sym, c)); ctx.stop();                                            // Drop the remaining values and the connection, then stop the context.
    match lease {                                                               // The lease outlives the context.
        Some(ls) => println!("lease          {} lanes after stop, first {}",    // The lease keeps the elements valid after stop.
            ls.as_slice().len(), ls.as_slice()[0]),                             // Read the lease's length and first integer. Other threads can borrow the data while the lease lives.
        None => println!("lease          not transferable here"),               // The vector could not transfer its storage, even if borrowing had worked.
    }                                                                           // Dropping the lease at the end of its arm releases the elements.
    Ok(())                                                                      // All values, the connection and any lease have been dropped.
}                                                                               // The context was already stopped above.

fn main() -> ExitCode {                                                         // Read connection settings and translate the result into a process exit code.
    let arg = |i, var| std::env::args().nth(i).or(std::env::var(var).ok());     // Read argument i, or else the environment variable var.
    let port = arg(1, "L_PORT").map_or(Ok(5010), |p| p.parse()).unwrap_or(0);   // Default to port 5010. An unparsable port becomes 0, where connecting fails.
    let host = arg(2, "L_HOST").unwrap_or("127.0.0.1".into());                  // Default to the local machine. A supplied hostname may require DNS.
    let r = run(host.as_bytes(), port);                                         // Run the example. Err carries the status and its message.
    if let Err(e) = &r { eprintln!("{e}") }                                     // Print the status name and any diagnostic to stderr.
    if r.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }               // Exit 0 on success and 1 on any failure.
}                                                                               // Every L value and connection was dropped inside run.
