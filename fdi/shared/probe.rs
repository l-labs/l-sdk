//! probe — what a tracer sees of a read: `lfdi:decode__done`, fired once for
//! each task or column chunk, never for a row.  Its five words are the codec,
//! the time in ns, the rows, the bytes in the file and the column.  Without a
//! tracer a task pays for one look at a counter in memory: no clock is read
//! and no text is made.  Each plugin compiles this file into itself.
//!
//! Linux has it, on x86-64 and Arm.  Elsewhere it is never on.
use std::time::{Duration, Instant};                                             // the clock, read for a tracer only
/// The time now if a tracer listens, None if not: the start of a task.
#[inline(always)]                                                               // without a tracer it is a compare and a branch
pub fn start() -> Option<Instant> { usdt::on().then(Instant::now) }             // a tracer that comes later sees the next task
/// The end of a task that took `ns`.  `bytes`: in the file, -1 if unknown.
pub fn done(ns: Duration, codec: &str, rows: usize, bytes: i64, col: &str) {    // for a tracer only, so it may allocate
  let (codec, col) = (format!("{codec}\0"), format!("{col}\0"));                // a tracer reads up to a zero byte, while these two live
  usdt::fire([codec.as_ptr() as i64, ns.as_nanos() as i64, rows as i64, bytes,  // every word has 64 bits
    col.as_ptr() as i64]) }                                                     // a text goes by its address
#[cfg(all(target_os = "linux", any(target_arch = "x86_64",                      // the two that L runs on
  target_arch = "aarch64")))]                                                   // with the same note
mod usdt {                                                                      // a nop, and a note that says where it is
  use std::sync::atomic::{AtomicU16, Ordering::Relaxed};                        // the kernel writes it while we read
  #[used]                                                                       // no code of ours writes it, yet it is not constant
  #[link_section = ".probes"]                                                   // in the file, not only in memory: the kernel finds it by its offset
  static HELD: AtomicU16 = AtomicU16::new(0);                                   // how many tracers hold the probe
  #[inline(always)]                                                             // one compare with memory
  pub fn on() -> bool { HELD.load(Relaxed) != 0 }                               // does a tracer listen
  #[cfg(target_arch = "x86_64")]                                                // where the words are, as each assembler writes a register
  macro_rules! words { () => {                                                  // -8: signed, eight bytes
    ".asciz \"-8@%{0} -8@%{1} -8@%{2} -8@%{3} -8@%{4}\"" } }                    // %rax and so on
  #[cfg(target_arch = "aarch64")]                                               // the same for Arm
  macro_rules! words { () => {                                                  // a macro, as asm! takes only a literal
    ".asciz \"-8@{0} -8@{1} -8@{2} -8@{3} -8@{4}\"" } }                         // x0 and so on, bare
  #[inline(never)]                                                              // one nop in the library, one note
  pub fn fire(a: [i64; 5]) {                                                    // codec, ns, rows, bytes, column
    unsafe { std::arch::asm!("2: nop",                                          // SAFETY: a nop; the tracer puts its breakpoint here
      ".pushsection .note.stapsdt,\"?\",\"note\"", ".balign 4",                 // not loaded with the library
      ".4byte 4f-3f,6f-5f,3", "3: .asciz \"stapsdt\"", "4: .balign 4",          // the sizes, type 3, and whose note it is
      "5: .8byte 2b,_.stapsdt.base,{5}",                                        // the nop, the base, the counter
      ".asciz \"lfdi\"", ".asciz \"decode__done\"", words!(),                   // provider, name, words
      "6: .balign 4", ".popsection",                                            // a tool compares the base with its address in the note,
      ".pushsection .stapsdt.base,\"aGR\",\"progbits\",.stapsdt.base,comdat",   // so it finds the nop in a file whose addresses have moved;
      ".weak _.stapsdt.base", ".hidden _.stapsdt.base",                         // R: the linker keeps it, though only a note names it
      "_.stapsdt.base: .space 1", ".size _.stapsdt.base,1", ".popsection",      // one byte that nobody reads
      in(reg) a[0], in(reg) a[1], in(reg) a[2], in(reg) a[3], in(reg) a[4],     // in any registers: the note names them
      sym HELD, options(nostack, preserves_flags)) } } }                        // memory is read: the texts must be there
#[cfg(not(all(target_os = "linux", any(target_arch = "x86_64",                  // every other system
  target_arch = "aarch64"))))]                                                  // or processor
mod usdt {                                                                      // has no such probe
  pub fn on() -> bool { false }                                                 // so the compiler drops all the rest
  pub fn fire(_: [i64; 5]) {} }                                                 // never called
