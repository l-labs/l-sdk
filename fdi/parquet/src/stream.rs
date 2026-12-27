//! stream — Parquet file → L splayed table directory, one row group in
//! memory at a time (peak DRAM = one row group's columns, not the file).
//!
//! splay.rs writes the files and puts the finished table in its place.
//!
//! The decode itself is read.rs's: the same footer (parsed once, with
//! the symbol dictionary hint applied), the same converters, the same
//! symbol cache — carried across row groups here, so a symbol seen in
//! group 0 is never re-interned in group 99.
use crate::ffi::*;                                                              // L column access
use crate::read::{each_name, fill_col, instants96, named, told, SourceFile,     // the steps of a read, a batch at a time
  Ws, BATCH_ROWS};                                                              // rows at a time
use crate::Ctx;                                                                 // adapter interfaces
use arrow::array::ArrayRef;                                                     // a column of a batch
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;              // Arrow batch projection
use crate::splay::Out;                                                          // the columns' files
use std::io::Write;                                                             // buffered I/O and errors
/// Append one L column chunk to its open file in the native layout.
unsafe fn append_chunk(f: &mut Out, lt: i16, arr: &ArrayRef, nr: usize,         // the rows of one batch
  nm: &str,                                                                     // the column, for an error
) -> Result<(), String> {                                                       // written, or the reason why not
  if lt == KS {                                                                 // names have no lanes
    // Names straight from the array: a symbol file holds bytes.
    let mut buf = Vec::new();                                                   // the batch, name by name
    each_name(arr, &mut |name| crate::splay::put_name(&mut buf, name))          // each with a zero byte behind it
      .map_err(|e| format!("pq_stream: column {nm}: {e}"))?;                    // which column
    f.write_all(&buf).ctx("pq_stream")                                          // one zero byte ends each name
  } else {                                                                      // fixed width: what is in memory goes to the file
    let col = Column::new(lt, nr);                                              // filled from the batch, then written as it lies in memory
    fill_col(lt, &col, 0, arr)?;                                                // place a batch in its L column
    f.write_all(col.bytes()).ctx("pq_stream") } }                               // L's column files hold the lanes as they are
/// Stream Parquet `src` → splayed table directory `dst`; returns rows.
pub fn stream_table(ctx: &l::Ctx, src: &str, dst: &str, names: &[String],       // src: one file; dst: a folder
) -> Result<i64, String> {                                                      // names: the columns of the table at dst, read by L
  let who = "pq_stream"; let files = [(src.to_string(), src.to_string())];      // the reader takes a list of files
  let set = crate::meta::open(ctx, &files, who)?; let s0 = &set.srcs[0];        // the footer
  if s0.rg_rows.iter().sum::<i64>() > i32::MAX as i64 {                         // L can't open a longer table
    // The 0xFF01 symbol header stores an i32 count and L vectors
    // are 2^31-bounded — refuse rather than write a corrupt splay.
    return Err(format!("{who}: >2^31 rows")); }                                 // a splayed column of L cannot be longer
  let mut lts = Vec::with_capacity(set.lts.len());                              // a type for each column, or the error that it has none
  for t in &set.lts {                                                           // every column must have a type
    // Validate the whole schema before touching the filesystem.
    lts.push(t.clone()?); }                                                     // or the stream ends before a file is made
  crate::splay::write_splay(who, dst, names, &set.names, &lts, |cfs| {          // the files are open, the headers written
    let mut total = 0i64; let at = format!("{who}: {}", s0.path);               // rows so far; what an error begins with
    let src = SourceFile::open(&s0.path, false).ctx(&at)?;                      // one file for all groups, whatever is renamed over it
    let (src, mut ws) = (std::sync::Arc::new(src), Ws::default());              // and buffers for columns of INT96
    for rg in 0..s0.rg_rows.len() {                                             // process row groups in order
      // A fresh reader per row group — with_row_groups is what bounds
      // memory to one group — but over the footer parsed at open.
      let t = crate::probe::start();                                            // a row group begins
      let mut old = vec![false; lts.len()];                                     // the columns that Arrow cannot read right
      for c in 0..lts.len() {                                                   // each has its own file, so the order is free
        if let Some(col) = instants96(s0, &src, rg, c, &mut ws, who)? {         // INT96
          cfs[c].write_all(unsafe { col.bytes() }).ctx(who)?;                   // every lane is set
          old[c] = true; } }                                                    // the whole group at once
      let f = src.as_ref().clone();                                             // the same descriptor, read by position
      let rdr =                                                                 // 64K rows of it at a time
        ParquetRecordBatchReaderBuilder::new_with_metadata(f, s0.md.clone(),)   // the footer is not read again
        .with_row_groups(vec![rg]).with_batch_size(BATCH_ROWS).build()          // so no more than a group is unpacked at once
        .ctx(who)?;                                                             // the pages are read as the loop asks for them
      for b in rdr {                                                            // 64K rows at a time
        let b = b.ctx(who)?; let nr = b.num_rows();                             // count rows in the current batch
        unsafe {                                                                // SAFETY: one thread, and the rows of this batch only
          for c in (0..lts.len()).filter(|&c| !old[c]) {                        // the old ones are filled above
            append_chunk(&mut cfs[c], lts[c], b.column(c), nr, &set.names[c])   // behind what is there
              .map_err(|e| named(e, &set.names[c]))?; } }                       // the column is in the error
        total += nr as i64; }                                                   // a batch counts once all its columns are written
      if let Some(t) = t { told(t.elapsed(), &set, (0, rg,                      // for a tracer: the time to write them is in it
        s0.rg_rows[rg] as usize), &Vec::from_iter(0..lts.len()), None); } }     // all columns of the group
    if total != s0.rg_rows.iter().sum::<i64>() {                                // the pages against the footer
      return Err(format!("{at}: row counts disagree")); }                       // columns of two lengths, or too few rows
    src.same(&s0.path, &s0.id, who)?;                                           // no rows of two files
    Ok(total) }) }                                                              // write_splay puts it into every header
