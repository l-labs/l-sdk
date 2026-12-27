//! write — an L table to ClickHouse `FORMAT Native`: plain, or in an lz4 or a
//! zstd frame.
use crate::codec::*;                                                            // strings and lengths as the format has them
use crate::ffi::*;                                                              // L's type numbers and nulls
use crate::types::*;                                                            // the type names
use crate::{write_opts, Ctx, WrCodec};                                          // the options that every format has
use l::sys::{L_KEYED, L_TABLE};                                                 // what can be written
use l::{Sym, ValRef};                                                           // an L value and its symbols
use std::io::{BufWriter, Write};                                                // a file, or a codec around it
const CODECS: &[WrCodec] = &[                                                   // around the whole file, not each block
  ("none", None), ("lz4", None), ("zstd", Some((1, 22, 1)))];                   // zstd without a level packs fastest
pub fn write_table(                                                             // a table to one file
  ctx: &l::Ctx, tbl: ValRef<'_>, dest: &str, opts: Option<ValRef<'_>>,          // dest: a path without its colon
) -> Result<(), String> {                                                       // nothing to return but success
  let who = "ch_write";                                                         // in every error
  let (codec, level, rg) = write_opts(ctx, opts, who, CODECS, 65_536,           // blocks of the server's own size
    |_, _| Ok(false))?;                                                         // a Native file has no other options
  let info = tbl.info().ctx(who)?;                                              // which kind of value
  let owned_parts;                                                              // keeps the columns alive to the end
  let (names, col_vals, nrows) = if info.kind == L_TABLE {                      // what the table is made of
    let dict = ctx.parts(tbl).ctx(who)?;                                        // its names and its columns
    let nr = info.len as usize;                                                 // a table's length is its row count
    let k_info = dict.0.info().ctx(who)?;                                       // the names are a symbol vector
    let nms = read_symbols(dict.0.as_ref(), k_info.len as usize)?;              // as bytes
    let names: Vec<String> = nms.into_iter()                                    // the format wants UTF-8
      .map(|b| text(b, who).map(str::to_owned)).collect::<Result<_, _>>()?;     // the first bad one is the error
    let mut vs = Vec::with_capacity(names.len());                               // one handle a column
    for i in 0..names.len() { vs.push(ctx.item(dict.1.as_ref(), i).ctx(who)?); }// a mixed list, each item a column
    owned_parts = (dict, vs);                                                   // moved, so that the borrow lasts
    (names, &owned_parts.1, nr)                                                 // all three of them
  } else if info.kind == L_KEYED {                                              // a table with a key
    return Err(format!("{who}: not a table: unkey it with 0!"));                // and how to get past it
  } else {                                                                      // a list or a dictionary
    return Err(format!("{who}: not a table")); };                               // not a table at all
  if names.is_empty() { return Err(format!("{who}: no columns")); }             // the file would be empty
  let mut seen = std::collections::HashSet::new();                              // a table can have thousands
  if let Some(n) = names.iter().find(|n| !seen.insert(*n)) {                    // the server looks columns up by name
    return Err(format!("{who}: duplicate column {n}")); }                       // nothing is written
  let mut cols = Vec::with_capacity(names.len());                               // the lanes of each column
  let mut ch_types: Vec<String> = Vec::with_capacity(names.len());              // what its type is called in the file
  let mut is_nullable = Vec::with_capacity(names.len());                        // decides if a null map is written
  for (v, name) in col_vals.iter().zip(&names) {                                // the name is for an error
    let of = |e: String| format!("{who}: column {name}: {}",                    // a list, or text as characters
      e.trim_start_matches(&format!("{who}: ")));                               // the name of the call stands once, in front
    let ic = InputColumn::new(v.as_ref(), nrows).map_err(of)?;                  // its lanes, and as many as there are rows
    let base_ty = ChType::from_l_type(ic.ty).map_err(of)?;                      // a type with no counterpart ends it here
    let nul = has_null(&ic, name, nrows)?;                                      // and every value fits
    ch_types.push(if nul { format!("Nullable({base_ty})") }                     // as the server would print it
      else { base_ty.to_string() });                                            // no null, no wrapper
    is_nullable.push(nul);                                                      // for the blocks
    cols.push(ic); }                                                            // in the table's order
  crate::splay::replace_file(who, dest, |file| {                                // a file that nobody else has
    let out = BufWriter::with_capacity(1 << 20, file);                          // a megabyte a write
    let rows = |w: &mut dyn Write| -> Result<(), String> {                      // into the file, or into a codec
      let (mut buf, mut start) = (Vec::with_capacity(FLUSH), 0);                // start: the first row of a block
      while start < nrows || start == 0 {                                       // an empty table is one block without rows
        let nr = rg.min(nrows - start);                                         // the last one may be shorter
        write_block(&names, &ch_types, &is_nullable, &cols, start, nr, w,       // all columns of these rows
          &mut buf)?;                                                           // an error ends the file
        start += nr.max(1); }                                                   // and an empty table ends here
      Ok(()) };                                                                 // the codec has them all
    let out = match codec {                                                     // each gives the writer back, with nothing left inside
      "lz4" => {                                                                // one lz4 frame
        let mut e = lz4_flex::frame::FrameEncoder::new(out);                    // blocks of 64 KB
        rows(&mut e)?;                                                          // through it
        e.finish().ctx(who)? }                                                  // the last block and the end mark
      "zstd" => {                                                               // one zstd frame
        let mut e = zstd::stream::write::Encoder::new(out, level as i32)        // a window as the level has it
          .ctx(who)?;                                                           // no memory for it
        rows(&mut e)?;                                                          // through it
        e.finish().ctx(who)? }                                                  // its end
      _ => { let mut w = out; rows(&mut w)?; w } };                             // none: as they are
    out.into_inner().ctx(who).map(|f| ((), f)) }) }                             // the last bytes: a full disk can show only here or at the close
/// Rows that are taken from L at a time, and bytes that are collected before
/// they are written: a block of any number of rows needs no more memory.
const PIECE: usize = 65_536;                                                    // one symbol call, one map, one flush check
const FLUSH: usize = 1 << 20;                                                   // bytes
/// Null or not, the least and the greatest of `n` lanes that are not null.
unsafe fn span<T: Copy + Into<i64>>(p: *const T, n: usize, null: i64)           // p: n lanes
  -> (bool, i64, i64) {                                                         // (false, MAX, MIN) for none
  (0..n).fold((false, i64::MAX, i64::MIN), |(z, lo, hi), i| {                   // no branch: it vectorizes
    let v: i64 = (*p.add(i)).into();                                            // widened
    (z | (v == null), lo.min(if v == null { i64::MAX } else { v }),             // the null is below all of them
      hi.max(v)) }) }                                                           // so here it does no harm
/// One byte a row: is it null?
unsafe fn null_map<T: Copy + Into<i64>>(p: *const T, n: usize, null: i64,       // p: n lanes
  out: &mut Vec<u8>) {                                                          // the block being written
  out.extend((0..n).map(|i| u8::from((*p.add(i)).into() == null))); }           // 1 is null
/// Does the column hold a null? A date or a timestamp that the server's type
/// cannot hold is an error: it would be another one in the file.
fn has_null(col: &InputColumn<'_>, name: &str, nrows: usize)                    // name: for the error
  -> Result<bool, String> {                                                     // true: write it as Nullable
  let Some((w, null)) = null_of(col.ty) else { return Ok(false); };             // no null of its own
  let (lo, hi, of) = match col.ty {                                             // from the server's own limits, in L's units
    KD => (-36_524, 109_572, "1900.01.01 to 2299.12.31, what a Date32"),        // days since 2000
    KP => (-36_524 * 86_400_000_000_000, i64::MAX - NS2000,                     // ns since 2000
      "1900.01.01 to 2262.04.11, what a DateTime64(9)"),                        // ns since 1970 in 64 bits
    _ => (i64::MIN, i64::MAX, ""), };                                           // the same integer there
  let (mut start, mut any) = (0usize, false);                                   // the next row
  while start < nrows {                                                         // in windows, as a coded column decodes
    let nr = 65_536.min(nrows - start);                                         // the last is shorter
    let win = col.window(start, nr)?;                                           // None: the lanes are there already
    let (sc, off) = match &win { Some(w) => (w, 0), None => (col, start) };     // where they begin
    let (z, a, b) = unsafe { match w {                                          // by width
      2 => span(sc.lanes::<i16>().add(off), nr, null),                          // h
      4 => span(sc.lanes::<i32>().add(off), nr, null),                          // i m u v t d
      _ => span(sc.lanes::<i64>().add(off), nr, null),                          // j n p
    } };                                                                        // the match gives the least and greatest value
    if (a < lo && a != i64::MAX) || b > hi {                                    // one that does not fit
      let v = if b > hi { b } else { a };                                       // name it as L would
      return Err(format!(                                                       // nothing is written
        "ch_write: column {name}: {} is outside {of} holds",                    // which column, and why
        shown(col.ty, v))); }                                                   // as it stands in the table
    any |= z;                                                                   // one null is enough
    start += nr; }                                                              // the next window
  Ok(any) }                                                                     // and all of it fits
/// Write rows `start..start + nr` of every column as one block.  A block has
/// its columns one after another: name, type, null flags, values.
fn write_block(names: &[String], ch_types: &[String], is_nullable: &[bool],     // one of each a column
  cols: &[InputColumn<'_>], start: usize, nr: usize, w: &mut dyn Write,         // w: the file or a codec
  buf: &mut Vec<u8>) -> Result<(), String> {                                    // buf: kept between blocks
  buf.clear();                                                                  // nothing from the block before
  write_varuint(names.len() as u64, buf);                                       // columns
  write_varuint(nr as u64, buf);                                                // behind the count of columns
  let mut syms = Vec::new();                                                    // the names of a piece
  for (c, col) in cols.iter().enumerate() {                                     // one after another
    write_ch_str(names[c].as_bytes(), buf);                                     // its name
    write_ch_str(ch_types[c].as_bytes(), buf);                                  // its type
    for flags in [true, false] {                                                // the null flags of all rows, then the values
      if flags && !is_nullable[c] { continue; }                                 // only a Nullable has flags
      for at in (0..nr).step_by(PIECE) {                                        // in pieces
        let n = PIECE.min(nr - at);                                             // rows of this one
        if flags { put_flags(col, start + at, n, buf)?; }                       // a byte a row
        else { put_rows(col, start + at, n, buf, &mut syms)?; }                 // or the values
        if buf.len() >= FLUSH {                                                 // enough for one write
          w.write_all(buf).ctx("ch_write")?;                                    // a full disk ends it here
          buf.clear(); } } } }                                                  // its memory stays
  w.write_all(buf).ctx("ch_write") }                                            // the rest
/// Add the null flags of rows `start..start + nr`: 1 is null.
fn put_flags(col: &InputColumn<'_>, start: usize, nr: usize,                    // a column that has a null
  out: &mut Vec<u8>) -> Result<(), String> {                                    // or L could not give the rows
  let Some((w, null)) = null_of(col.ty) else { return Ok(()); };                // the others are never Nullable
  let win = col.window(start, nr)?;                                             // a copy, if L keeps them compressed
  let (src, off) = win.as_ref().map_or((col, start), |c| (c, 0));               // else the lanes themselves
  unsafe { match w {                                                            // SAFETY: nr lanes from off, each of w bytes
    2 => null_map(src.lanes::<i16>().add(off), nr, null, out),                  // shorts
    4 => null_map(src.lanes::<i32>().add(off), nr, null, out),                  // ints and dates
    _ => null_map(src.lanes::<i64>().add(off), nr, null, out),                  // longs and timestamps
  } }                                                                           // no other type has a null in the file
  Ok(()) }                                                                      // nr bytes more
/// Add rows `start..start + nr` as the server stores them.
fn put_rows<'a>(col: &InputColumn<'a>, start: usize, nr: usize,                 // of one column
  out: &mut Vec<u8>, syms: &mut Vec<Sym<'a>>) -> Result<(), String> {           // syms: scratch for names
  if col.ty == KS {                                                             // names have no lanes
    syms.resize(nr, Sym::new(b""));                                             // a span a row
    col.read_syms(start, syms)?;                                                // into L's own table: no copy
    for s in syms.iter() {                                                      // each as a String
      write_ch_str(s.as_bytes().ctx("ch_write: sym")?, out); }                  // length, then bytes
    return Ok(()); }                                                            // nr of them
  let win = col.window(start, nr)?;                                             // a copy, if L keeps them compressed
  let (src_col, off) = win.as_ref().map_or((col, start), |c| (c, 0));           // else the lanes themselves
  let w = width(col.ty);                                                        // bytes a lane
  unsafe {                                                                      // SAFETY: nr lanes from off, of the type that the arm reads
    match src_col.ty {                                                          // the lanes tell how to write
      KB | KG | KH | KI | KM | KU | KV | KT | KE | KJ | KN | KF | KZ => {       // the server has the same lanes
        let p = src_col.lanes::<u8>().add(off * w);                             // the first byte
        out.extend_from_slice(std::slice::from_raw_parts(p, nr * w)); }         // all rows at once
      KD => {                                                                   // days
        let p = src_col.lanes::<i32>().add(off);                                // days, as L's ints
        for i in 0..nr {                                                        // no block is longer than its map
          let d = *p.add(i);                                                    // from 2000
          let d32 = if d == NI { 0i32 } else { d + DAY2000 };                   // nulls are in the map, so 0 here
          out.extend_from_slice(&d32.to_le_bytes()); } }                        // from 1970
      KP => {                                                                   // nanoseconds
        let p = src_col.lanes::<i64>().add(off);                                // L's longs
        for i in 0..nr {                                                        // one addition for each
          let v = *p.add(i);                                                    // from 2000
          let ns = if v == NJ { 0i64 }                                          // nulls are in the map, so 0 here
            else { v + NS2000 };                                                // has_null has seen that it fits
          out.extend_from_slice(&ns.to_le_bytes()); } }                         // from 1970
      KUU => {                                                                  // 16 bytes
        let p = src_col.lanes::<u8>().add(off * 16);                            // a guid has no alignment to care for
        let mut tmp = [0u8; 16];                                                // one value turned round
        for i in 0..nr {                                                        // through one buffer of 16 bytes
          let s = std::slice::from_raw_parts(p.add(i * 16), 16);                // its bytes
          swap_uuid_halves(s, &mut tmp);                                        // the server keeps each half reversed
          out.extend_from_slice(&tmp); } }                                      // both halves
      t => return Err(format!("ch_write: unsupported type {t}")), } }           // lists of anything else
  Ok(()) }                                                                      // nr rows more
#[cfg(test)]                                                                    // the rest needs L: tests/test_ch_wfail.q
mod tests {                                                                     // of the replace
  use super::*;                                                                 // span
  #[test]                                                                       // the least long is also L's null
  fn nulls_do_not_count_as_the_least_value() {                                  // or a date column with a null would be refused
    let v = [5i32, NI, -3];                                                     // one null
    let r = unsafe { span(v.as_ptr(), 3, NI as i64) };                          // SAFETY: three lanes
    assert_eq!((r.0, r.1, r.2), (true, -3, 5)); }                               // there is one, and the others' ends
  #[test]                                                                       // the error for a value that does not fit shows it
  fn dates_are_said_as_l_prints_them() {                                        // a bare number helped nobody
    for (v, s) in [(0, "2000.01.01"), (59, "2000.02.29"), (60, "2000.03.01"),   // around a leap day
      (-36_525, "1899.12.31"), (-36_465, "1900.03.01"),                         // 1900 had none
      (109_573, "2300.01.01"), (366, "2001.01.01")] {                           // the first day past the range
      assert_eq!(date(v), s); }                                                 // day by day
    assert_eq!(time(-1), "1999.12.31D23:59:59.999999999");                      // one before the start
    assert_eq!(time(i64::MAX - NS2000 + 1),                                     // one more than the server can hold
      "2262.04.11D23:47:16.854775808"); } }                                     // to the last digit
