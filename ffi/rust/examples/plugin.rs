//! plugin: a new function for L, written in Rust. L is the host here and this
//! library the guest: the twin of ffi/c/examples/03_plugin.c, checked by the
//! same 03_plugin.q. In ffi/rust, with `l` on the PATH:
//!   cargo build --release --no-default-features --example plugin
//!   cp target/release/examples/libplugin.so 03_plugin.so
//!   l -q < ../c/examples/03_plugin.q                  (ends 03_plugin: PASS)
//! --no-default-features links no provider: the L that loads the plugin
//! supplies the SDK's calls. On macOS the library is libplugin.dylib, and the
//! linker must be told so: set
//!   RUSTFLAGS="-C link-arg=-undefined -C link-arg=dynamic_lookup"
use l::{sys::*, Attr, Bool, Ctx, Error, Result, Status, Val, ValRef};           // l.h constants, the context and the lent arguments
l::abi!();                                                                      // once per library: L checks the ABI before anything else
l::plugin!(ema, average);                                                       // export average; L binds it with `:./03_plugin 2:(`ema;2)
fn fail<T>(status: Status, text: &str) -> Result<T> {                           // refuse a call: L raises the text, so "type" is caught as 'type
    Err(Error::new(status, text))                                               // the status tells a C or Rust caller what kind of failure it was
}                                                                               // returns early from any of the checks below
/// The smoothing factor from any numeric atom. unbox converts nothing, so each
/// type is read as itself and widened here.
fn weight(x: ValRef<'_>) -> Result<f64> {                                       // x is lent for this call
    let m = x.info()?;                                                          // its kind and type
    if m.kind != L_ATOM { return fail(Status::TYPE, "type") }                   // a vector or a list is no weight
    Ok(match m.r#type {                                                         // widen each numeric type to a double
        L_BOOL => f64::from(bool::from(x.unbox::<Bool>()?)),                    // a boolean: 0 or 1
        L_BYTE => f64::from(x.unbox::<u8>()?),                                  // an unsigned byte
        L_I16 => f64::from(x.unbox::<i16>()?),                                  // a 16-bit integer
        L_I32 => f64::from(x.unbox::<i32>()?),                                  // a 32-bit integer
        L_I64 => x.unbox::<i64>()? as f64,                                      // a 64-bit integer, rounded to the nearest double
        L_F32 => f64::from(x.unbox::<f32>()?),                                  // a 32-bit float
        L_F64 => x.unbox::<f64>()?,                                             // a double, as it is
        _ => return fail(Status::TYPE, "type"),                                 // a symbol, a date, a GUID
    })                                                                          // a null is NaN or the smallest integer: the range check refuses it
}                                                                               // from here on the weight is a plain double
/// ema[alpha; xs]: s[i] = alpha*x[i] + (1-alpha)*s[i-1], from the first value
/// on. A null passes through and leaves the average as it was.
fn average<'c>(ctx: &'c Ctx, args: &[ValRef<'c>]) -> Result<Val<'c>> {          // the result belongs to the context of this call
    let [alpha, xs] = args else { return fail(Status::ARG, "rank") };           // bound with 2 arguments, so L never gets here with fewer
    let (a, m) = (weight(*alpha)?, xs.info()?);                                 // the weight, and what xs is
    if m.kind != L_VECTOR || m.r#type != L_F64 {                                // only a vector of doubles
        return fail(Status::TYPE, "type")                                       // a long vector is refused, not converted
    }                                                                           // xs is a float vector
    if !(a > 0.0 && a <= 1.0) { return fail(Status::ARG, "domain") }            // NaN fails this test too
    ctx.fill(m.len as usize, Attr::None, |out: &mut [f64]| {                    // a new vector, written in place
        xs.read(0, out)?;                                                       // copy xs into it: read works on a compressed column, span does not
        let mut s = f64::NAN;                                                   // the average so far: none
        for x in out.iter_mut().filter(|x| !x.is_nan()) {                       // in order, over the nulls
            s = if s.is_nan() { *x } else { a * *x + (1.0 - a) * s };           // the first value starts the average, the others move it
            *x = s;                                                             // the average replaces the value
        }                                                                       // the next value needs this one, so this loop cannot be split
        Ok(())                                                                  // an error here would fail the call and free the vector
    })                                                                          // L takes the vector; a panic would be an error in L, not a crash
}                                                                               // L gets the vector, or raises the text of the error
