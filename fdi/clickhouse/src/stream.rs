//! stream — a Native file or MergeTree table -> an L splayed table, a window
//! of rows at a time: memory holds one window, not the source.  splay.rs writes
//! the headers, and puts the finished table in the place of the old one.
use crate::ffi::*;                                                              // L column access
use crate::{Ctx, RdOpts, StrMode};                                              // how the source is read
use l::Char;                                                                    // the lanes of a string
use std::io::Write;                                                             // onto the column files
/// Rows that are read at a time, unless one block or granule holds more.
const WINDOW: i64 = 262_144;                                                    // 2 MB of an eight byte column
/// Write the Native file, part or table `src` as the splayed table `dst`.
/// `names`: what L reads from the `.d` of the table that is there.
pub fn stream_table(ctx: &l::Ctx, src: &str, dst: &str, names: &[String])       // paths without the colon
  -> Result<i64, String> {                                                      // the rows
  let who = "ch_stream";                                                        // the call, in every error
  let set = crate::meta::open(&[(src.to_string(), src.to_string())], who)?;     // the layout; no column yet
  if set.rows() > i32::MAX as i64 {                                             // a symbol file's count has 32 bits
    return Err(format!("{who}: >2^31 rows")); }                                 // and L's vectors end there
  let lts: Vec<i16> = set.lts.iter().cloned().collect::<Result<_, _>>()?;       // a type that L lacks ends it before a file is made
  crate::splay::write_splay(who, dst, names, &set.names, &lts, |cfs|            // headers, counts and the replace are there
    fill(ctx, &set, &lts, cfs)) }                                               // the rows are here
/// Append the rows of `set` to its column files, a window at a time.
fn fill(ctx: &l::Ctx, set: &crate::meta::Set, lts: &[i16],                      // lts: the L type of each column
  cfs: &mut [crate::splay::Out]) -> Result<i64, String> {                       // how many rows went into every file
  let who = "ch_stream";                                                        // the call, in every error
  let rows: Vec<i64> = set.srcs.iter().flat_map(|s| s.rg_rows.iter())           // of each granule or block, over all parts
    .copied().collect();                                                        // found once, not for every window
  let sel = crate::read::select(set, None, false, who)?;                        // every column, by its usual type
  let opt = RdOpts { strings: StrMode::Cols(set.names.clone()),                 // text as (offsets;bytes): L need not learn it as symbols
    ..RdOpts::default() };                                                      // and lanes as they are
  let (mut g, mut written) = (0, 0);                                            // the next granule, and the rows so far
  while g < rows.len() {                                                        // a window
    let (mut hi, mut nr) = (g, 0);                                              // its end, and its rows
    while hi < rows.len() && (hi == g || nr < WINDOW) {                         // at least one granule
      (nr, hi) = (nr + rows[hi], hi + 1); }                                     // take it whole
    let tbl = crate::read::read_ranges(ctx, set, &sel, &[(g, hi)], &opt,        // decoded on all threads
      who)?;                                                                    // freed when the next one is read
    let (_, vals) = ctx.parts(tbl.as_ref()).ctx(who)?;                          // the columns, in the order of lts
    for (c, cf) in cfs.iter_mut().enumerate() {                                 // each to the end of its file
      let v = ctx.item(vals.as_ref(), c).ctx(who)?;                             // lanes, or a pair for text
      if lts[c] == KS {                                                         // names
        put_names(ctx, v.as_ref(), nr as usize, cf)                             // each with a zero byte behind it
          .map_err(|e| format!("{who}: column {}: {e}", set.names[c]))?;        // which column
        continue; }                                                             // names have been written above
      let ic = InputColumn::new(v.as_ref(), nr as usize)?;                      // checks that it has nr lanes
      let win = ic.window(0, nr as usize)?;                                     // a copy, if L keeps them compressed
      let at = win.as_ref().unwrap_or(&ic).lanes::<u8>();                       // either way they are plain here
      cf.write_all(unsafe { std::slice::from_raw_parts(at,                      // SAFETY: nr lanes of this width, checked above
        nr as usize * width(ic.ty)) }).ctx(who)?; }                             // the width of the lanes that are there
    (g, written) = (hi, written + nr); }                                        // on to the next window
  Ok(written) }                                                                 // write_splay puts it into the headers
/// Append text, as (offsets;bytes) of `nr` rows, in a symbol file's form.
fn put_names(ctx: &l::Ctx, v: l::ValRef<'_>, nr: usize, f: &mut impl Write)     // f: the column's file
  -> Result<(), String> {                                                       // an error without the column's name
  let (at, text) = (ctx.item(v, 0).ctx("offsets")?,                             // where each row starts
    ctx.item(v, 1).ctx("bytes")?);                                              // all rows, one after another
  let at = at.as_ref().span::<i64>().ctx("offsets")?;                           // no copy
  let text = text.as_ref().span::<Char>().ctx("bytes")?;                        // no copy either
  let text = unsafe { std::slice::from_raw_parts(text.as_ptr()                  // SAFETY: a Char is one byte
    .cast::<u8>(), text.len()) };                                               // as bytes
  if at.len() != nr { return Err(format!("{} of {nr} rows", at.len())); }       // the header will say nr
  let buf = names_of(at, text)?;                                                // the whole window
  f.write_all(&buf).map_err(|e| e.to_string()) }                                // a full disk ends the stream here
/// The rows of `text` that start at `at`, each with a zero byte behind it.
fn names_of(at: &[i64], text: &[u8]) -> Result<Vec<u8>, String> {               // the bytes of a symbol file
  let mut buf = Vec::with_capacity(text.len() + at.len());                      // exactly what is needed
  for (i, &a) in at.iter().enumerate() {                                        // row by row
    let b = at.get(i + 1).map_or(text.len(), |&b| b as usize);                  // it ends where the next one starts
    crate::splay::put_name(&mut buf, &text[a as usize..b])?; }                  // a zero byte inside ends the stream
  Ok(buf) }                                                                     // one write
#[cfg(test)]                                                                    // the rest needs L: tests/test_ch_stream.q
mod tests {                                                                     // of the bytes in a symbol file
  use super::*;                                                                 // names_of
  #[test]                                                                       // a names column on disk ends each text with it
  fn every_row_ends_with_one_zero_byte() {                                      // and none has one inside
    assert_eq!(names_of(&[0, 1, 1], b"abc").unwrap(), b"a\0\0bc\0");            // an empty row counts, too
    assert_eq!(names_of(&[], b"").unwrap(), b"");                               // no rows, no bytes
    assert!(names_of(&[0, 1], b"ab\0c").is_err()); } }                          // it was cut there before, and rows were lost
