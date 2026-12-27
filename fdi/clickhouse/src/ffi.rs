//! ffi — what every plugin has (fdi/shared/ffi.rs), and the hash of the
//! names here.
#[path = "../../shared/ffi.rs"]                                                 // shared by the plugins that come with L
mod shared;                                                                     // columns, names and lanes
pub use shared::*;                                                              // the modules here see one ffi
pub const SEC2000: i64 = 946_684_800;                                           // seconds between the Unix and the L epoch
/// Hash a byte string, eight bytes a multiply; the end mixes the high bits
/// into the low ones, which pick a slot.
#[inline]                                                                       // short names: a call would cost as much
pub fn fxh(b: &[u8]) -> u64 {                                                   // not for data that an attacker picks: chains only get slow
  const M: u64 = 0x517c_c1b7_2722_0a95;                                         // odd, so no bit is lost
  let mut h = b.len() as u64;                                                   // so that zeros at the end count
  let mut c = b;                                                                // what is left
  while c.len() >= 8 {                                                          // whole words
    let w = u64::from_le_bytes(c[..8].try_into().unwrap());                     // the same on any host
    h = (h ^ w).wrapping_mul(M);                                                // one multiply a word
    c = &c[8..]; }                                                              // on to the next
  if !c.is_empty() {                                                            // one to seven bytes
    let mut t = [0u8; 8];                                                       // filled up with zeros
    t[..c.len()].copy_from_slice(c);                                            // a copy cannot read past the end
    h = (h ^ u64::from_le_bytes(t)).wrapping_mul(M); }                          // as one more word
  h ^ (h >> 29) }                                                               // a multiply moves bits only up
