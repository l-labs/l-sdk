//! read — ClickHouse MergeTree & Native parallel column decoder -> L vectors.
use crate::codec::*;                                                            // strings and lengths
use crate::ffi::*;                                                              // L's lanes, symbols and dictionaries
use crate::mergetree::*;                                                        // parts, marks and streams
use crate::meta::{Set, SrcKind};                                                // what is read
use crate::native::*;                                                           // files with blocks
use crate::pool::{par, par_claim};                                              // over all of L's workers
use crate::types::*;                                                            // types and their lanes
use crate::{filter, Ctx, RdOpts, StrMode};                                      // the options, and names for errors
use l::{Attr, Char, Open, Target, Val};                                         // columns that L makes and this fills
use std::ptr::NonNull;                                                          // L's lanes are not null
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};                         // a worker's word to the others
use std::sync::{Arc, OnceLock};                                                 // a file or a dictionary is made once
pub struct Sel {                                                                // what one call wants
  pub out: Vec<usize>,                                                          // column index in Set
  pub lts: Vec<i16>, }                                                          // L vector type
pub fn select(                                                                  // checked before anything is read
  set: &Set, want: Option<&[String]>, wide: bool, who: &str,                    // want: None is every column
) -> Result<Sel, String> {                                                      // the first column that cannot be read is the error
  let out: Vec<usize> = match want {                                            // places in the set's list
    None => (0..set.names.len()).collect(),                                     // in the table's order
    Some(cols) => {                                                             // in the order that was asked for
      let mut idx = Vec::with_capacity(cols.len());                             // as many
      for c in cols {                                                           // names are few: a plain search
        let pos = set.names.iter().position(|n| n == c)                         // the same name can come twice
          .ok_or_else(|| format!("{who}: no column {c}"))?;                     // spelled as in the table
        idx.push(pos); }                                                        // a name can be asked for twice
      idx } };                                                                  // all of them exist
  let mut lts = Vec::with_capacity(out.len());                                  // L's type of each
  for &c in &out {                                                              // only of those that were asked for
    let lt = set.types[c].l_type(wide)                                          // a type that L lacks ends it here
      .map_err(|e| format!("{who}: {}: {e}", set.names[c]))?;                   // with the column's name
    if wide && set.srcs.iter().any(|s|                                          // text for UInt64 only: a file may have Int64 there
      s.types()[c].l_type(wide).ok() != Some(lt)) {                             // meta::open compares without `wide`
      return Err(format!(                                                       // one L type for the whole column
        "{who}: wide column {} mixes UInt64 with another type",                 // which files cannot be read as one
        set.names[c])); }                                                       // its name
    lts.push(lt); }                                                             // the type of its lanes
  Ok(Sel { out, lts }) }                                                        // as wanted
/// One contiguous run of granules/blocks inside one source file/part.
#[derive(Clone, Debug)]                                                         // for debug output
pub(crate) struct Slice {                                                       // what one worker takes at a time
  pub src_idx: usize,                                                           // which file or part
  pub g_lo: usize,                                                              // its first granule
  pub g_hi: usize,                                                              // the one after its last
  pub dst_off: usize,                                                           // the row of the answer where it starts
  pub rows: usize, }                                                            // how many it fills
pub(crate) fn build_slices(set: &Set, ranges: &[(usize, usize)])                // the ranges are of row groups over all sources
  -> (Vec<Slice>, usize) {                                                      // with the rows of the answer
  let mut slices = Vec::new();                                                  // in the order of the answer
  let mut dst_off = 0usize;                                                     // rows so far
  for &(glo, ghi) in ranges {                                                   // map global [lo,hi) to srcs
    let mut g_base = 0usize;                                                    // the source's first group
    for (si, src) in set.srcs.iter().enumerate() {                              // source by source
      let ng = src.rg_rows.len();                                               // its groups
      let g_end = g_base + ng;                                                  // the first one of the next source
      let (a, b) = (glo.max(g_base), ghi.min(g_end));                           // what the range has of them
      if a < b {                                                                // something
        let (l_lo, l_hi) = (a - g_base, b - g_base);                            // numbered within the source
        let mut cur = l_lo;                                                     // chunk ~64K..131K rows/task
        while cur < l_hi {                                                      // cut into pieces of work
          if src.rg_rows[cur] == 0 { cur += 1; continue; }                      // a granule without a row left isn't opened
          let mut end = cur;                                                    // at least one granule
          let mut work = 0;                                                     // rows to unpack: more than rows when a filter took some
          let mut rows = 0usize;                                                // counted while granules are added
          while end < l_hi && (end == cur || work < 65_536) {                   // one block of a sorted table is 8192 rows
            rows += src.rg_rows[end] as usize;                                  // counts were checked when it was opened
            work += src.work(end);                                              // the few left can lie far apart
            end += 1; }                                                         // always whole granules
          slices.push(Slice { src_idx: si, g_lo: cur, g_hi: end,                // one piece of work
            dst_off, rows });                                                   // it knows where to write
          dst_off += rows;                                                      // the next one's place
          cur = end; } }                                                        // the next one's granule
      g_base = g_end; } }                                                       // the next source
  (slices, dst_off) }                                                           // the total sizes every column
/// The packed Native files that these slices read, unpacked once for the whole
/// call.  None for what a worker opens itself.
struct BaseSrcs(Vec<Option<Body>>);                                             // [source]
impl BaseSrcs {                                                                 // made before the workers start
  fn open(set: &Set, slices: &[Slice], who: &str) -> Result<Self, String> {     // a window of one file unpacks one file
    let mut v: Vec<_> = set.srcs.iter().map(|_| None).collect();                // nothing yet
    for s in slices {                                                           // a source can have many
      if let (SrcKind::Native(ni), None) = (&set.srcs[s.src_idx].kind,          // a file, not a part
        &v[s.src_idx]) {                                                        // not seen yet
        if matches!(ni.backing, NativeBacking::Packed { .. }) {                 // a plain one takes a descriptor, not memory
          v[s.src_idx] = Some(Body::open(ni, who)?); } } }                      // all of it in memory
    Ok(Self(v)) } }                                                             // alive until the last column is read
/// What a worker has open: the streams of one column in one part, or one
/// Native file.  Its next slice is mostly of the same one; for another it lets
/// go of this first.  So however many parts a table has, no more files are open
/// than the workers need.
#[derive(Default)]                                                              // nothing is open yet
pub(crate) struct Held { pub part: Option<(usize, usize, ColReader)>,           // (source, column, its streams)
  file: Option<(usize, Body)> }                                                 // (source, its bytes)
impl Held {                                                                     // part of a worker's scratch
  /// The streams of column `ci` of part `si`.  The caller puts them back.
  pub fn part(&mut self, mt: &MtPart, si: usize, ci: usize, who: &str)          // si: its number among the sources
    -> Result<ColReader, String> {                                              // at any position: a mark places each stream
    match self.part.take() {                                                    // what the last slice used
      Some((s, c, r)) if (s, c) == (si, ci) => Ok(r),                           // the same, with the block it has unpacked
      old => { drop(old); mt.reader(&mt.subs[ci], who) } } }                    // closed before the next is opened
  /// The bytes of the Native file `si`.
  fn file(&mut self, base: &BaseSrcs, ni: &Arc<NativeIndex>, si: usize,         // base: those that are unpacked
    who: &str) -> Result<Body, String> {                                        // a clone shares the descriptor
    if let Some(b) = &base.0[si] { return Ok(b.clone()); }                      // in memory for all workers
    if self.file.as_ref().is_none_or(|f| f.0 != si) {                           // another file than before
      self.file = None;                                                         // closed first
      self.file = Some((si, Body::open(ni, who)?)); }                           // refused if it was replaced meanwhile
    Ok(self.file.as_ref().expect("set above").1.clone()) } }                    // stays open for the next slice
#[derive(Default)]                                                              // a worker's own memory, kept from slice to slice
pub(crate) struct Ws {                                                          // grows once, and is used for every slice
  pub held: Held,                                                               // the files it has open
  pub zs: Zs,                                                                   // a decoder
  raw: Vec<u8>,                                                                 // stored bytes of a granule
  lc: LcRows,                                                                   // LowCardinality values of a granule
  nulls: Vec<u8>,                                                               // null flags; empty when there are none
  pub sizes: Vec<u8>,                                                           // lengths of texts
  sidx: Vec<u32>,                                                               // rows that are not the default
  pub str_buf: Vec<u8>,                                                         // texts of one granule, end to end
  pub spans: Vec<(usize, usize)>,                                               // (start, len) in str_buf
  tmp_spans: Vec<(usize, usize)>,                                               // sparse/nullable staging
  ht: Vec<u32>, }                                                               // reusable open-addressed HT
impl Ws {                                                                       // between granules
  fn lc_begin(&mut self) {                                                      // every reader appends
    (self.raw.clear(), self.nulls.clear());                                     // plain values and flags
    self.lc.clear(); }                                                          // LowCardinality ones
  fn lc_strings(&mut self) {                                                    // rows read as text
    std::mem::swap(&mut self.str_buf, &mut self.lc.buf);                        // no copy: both are scratch
    std::mem::swap(&mut self.spans, &mut self.lc.spans); } }                    // a null is empty text
// ── Native + MergeTree column slice decoders ────────────────────────────────
#[inline]                                                                       // a loop over lanes
unsafe fn fix_float_nans(base: &ChType, col: &Column<'_>, off: usize,           // normalize NaNs to 0Ne/0n
  n: usize) {                                                                   // n: rows from off on
  if matches!(base, ChType::Float32) {                                          // real
    let o = v_e(col).add(off);                                                  // in place
    for i in 0..n { if (*o.add(i)).is_nan() { *o.add(i) = NE; } }               // every NaN is L's one null
  } else if matches!(base, ChType::Float64) {                                   // float
    let o = v_f(col).add(off);                                                  // in place
    for i in 0..n { if (*o.add(i)).is_nan() { *o.add(i) = NF; } } } }           // every NaN is L's one null
/// Decode a non-string column slice of a part into `col`, without the rows a
/// DELETE took.
pub(crate) unsafe fn decode_mt_fixed(                                           // SAFETY: the slice's rows of col are this worker's
  mt: &MtPart,                                                                  // the part
  ci: usize,                                                                    // its column
  sl: &Slice,                                                                   // which rows
  col: &Column<'_>,                                                             // where to
  ws: &mut Ws,                                                                  // scratch
  who: &str,                                                                    // names the call in errors
) -> Result<(), String> {                                                       // sl.rows lanes written
  let ty = &mt.types[ci];                                                       // the type in this part
  let base = ty.unwrap_inner();                                                 // what the bytes are
  let w = base.fixed_wire_width()                                               // bytes a stored value
    .ok_or_else(|| format!("{who}: non-fixed {ty:?}"))?;                        // strings go elsewhere
  let is_sparse = mt.subs[ci].is_sparse;                                        // only the non-default rows are stored
  let is_null = ty.is_nullable();                                               // a sparse one has no flags: absent is null
  if mt.subs[ci].names.is_empty() {                                             // added after the part was written
    ws.lc_begin();                                                              // values and null flags
    push_defaults(base, sl.rows, &mut ws.raw)?;                                 // as if they were stored
    if is_null {                                                                // all of them null
      room(&mut ws.nulls, sl.rows)?;                                            // rows is only what the marks say
      ws.nulls.resize(sl.rows, 1); }                                            // a flag a row
    return put_fixed(base, &ws.raw, &ws.nulls, col, sl.dst_off, sl.rows,        // types, nulls and signs are settled there
      who); }                                                                   // no stream to read
  let mut r = ws.held.part(mt, sl.src_idx, ci, who)?;                           // opened here, for this slice
  let data = mt.subs[ci].names.len() - 1;                                       // the values are the last stream
  let mut off = sl.dst_off;                                                     // the first row of the slice
  if is_sparse && !is_null { fill_ch_default(base, col, off, sl.rows, who)?; }  // zero, or 1970
  if is_sparse && is_null {                                                     // the default is a null
    for i in 0..sl.rows { put_null(col.ty, col, off + i); } }                   // stored rows overwrite it
  // Zero-copy fast path: contiguous non-sparse, non-null Wide lane.
  if data == 0 && base.is_zero_copy_lane()                                      // the bytes are the lanes
    && matches!(mt.kind, PartKind::Wide)                                        // granules lie end to end
    && mt.live[sl.g_lo..sl.g_hi].iter().all(Option::is_none) {                  // and no row is left out
    let dst = std::slice::from_raw_parts_mut(                                   // the bytes of the lanes this slice owns
      v_g(col).add(off * w), sl.rows * w);                                      // no other worker has a reference into them
    r.at(0, sl.g_lo, &mut ws.zs)?.read_into(dst, &mut ws.zs)?;                  // one seek, one read
    fix_float_nans(base, col, off, sl.rows);                                    // one NaN in L
    ws.held.part = Some((sl.src_idx, ci, r));                                   // the next slice is mostly of the same part
    return Ok(()); }                                                            // no granule was looked at alone
  for g in sl.g_lo..sl.g_hi {                                                   // a mark each
    if mt.rg_rows[g] == 0 { continue; }                                         // a filter or a DELETE took every row
    let gr = mt.stored[g] as usize;                                             // rows in the files
    let live = &mt.live[g];                                                     // and which of them are seen
    if is_sparse {                                                              // positions, then values
      r.at(0, g, &mut ws.zs)?;                                                  // the positions
      read_sparse_indices(&mut r.curs[0], gr, &mut ws.sidx, &mut ws.zs)?;       // relative to the granule
      let nnz = ws.sidx.len();                                                  // stored values
      if nnz > 0 {                                                              // an all-default granule has none
        r.at(data, g, &mut ws.zs)?.read_exact(nnz * w, &mut ws.raw,             // the values
          &mut ws.zs)?;                                                         // granule after granule in one buffer
        for (v, &ri) in ws.raw.chunks_exact(w).zip(&ws.sidx) {                  // each to its row
          let Some(at) = seen(live, ri) else { continue; };                     // a deleted row
          decode_fixed_one(base, v, col, off + at, who)?; } }                   // over the default
    } else if ty.is_low_card() {                                                // ids, and a list of what they mean
      ws.lc_begin();                                                            // the last granule's text is not needed
      read_mt_lc(mt, ci, g, &mut r, |_, v, b| b.extend_from_slice(v),           // stored bytes, once a value
        &mut ws.lc, &mut ws.zs)?;                                               // and a span a row
      lc_plain(&ws.lc, w, &mut ws.raw, &mut ws.nulls);                          // a value and a flag a row
      let n = keep_raw(live, w, &mut ws.raw, &mut ws.nulls, gr);                // what a DELETE took must not reach L
      put_fixed(base, &ws.raw, &ws.nulls, col, off, n, who)?;                   // then as plain values
    } else {                                                                    // plain
      ws.nulls.clear();                                                         // none unless Nullable
      if is_null {                                                              // the flags come first
        r.at(0, g, &mut ws.zs)?.read_exact(gr, &mut ws.nulls,                   // one byte a row
          &mut ws.zs)?; }                                                       // 1 is null
      r.at(data, g, &mut ws.zs)?.read_exact(gr * w, &mut ws.raw,                // then the values
        &mut ws.zs)?;                                                           // a null row has one too
      let n = keep_raw(live, w, &mut ws.raw, &mut ws.nulls, gr);                // values and nulls move up together
      put_fixed(base, &ws.raw, &ws.nulls, col, off, n, who)?; }                 // the kept rows of this granule
    off += mt.rg_rows[g] as usize; }                                            // the rows that are left of it
  ws.held.part = Some((sl.src_idx, ci, r));                                     // its streams stay open for this worker
  Ok(()) }                                                                      // the values are in place
/// The place of a stored row among the rows seen; None when it was deleted.
fn seen(live: &Live, row: u32) -> Option<usize> {                               // row counts from the granule's first
  match live { None => Some(row as usize),                                      // no mask: its own
    Some(l) => l.binary_search(&row).ok() } }                                   // positions rise
/// Drop the deleted rows from `n` plain values and their null flags; the
/// number left.
fn keep_raw(live: &Live, w: usize, raw: &mut Vec<u8>, nulls: &mut Vec<u8>,      // w: bytes a value
  n: usize) -> usize {                                                          // nulls has a byte for each row, or none at all
  let Some(l) = live else { return n; };                                        // no mask
  for (to, &i) in l.iter().enumerate() {                                        // to <= i: nothing is lost
    let i = i as usize;                                                         // a stored row
    raw.copy_within(i * w..(i + 1) * w, to * w);                                // its value
    if !nulls.is_empty() { nulls[to] = nulls[i]; } }                            // and its flag
  raw.truncate(l.len() * w);                                                    // the rest is old
  nulls.truncate(l.len());                                                      // in both
  l.len() }                                                                     // rows seen
/// Decode `n` stored values into `col` at `off`, then the nulls over them.
unsafe fn put_fixed(base: &ChType, raw: &[u8], nulls: &[u8], col: &Column<'_>,  // no map for a type without nulls
  off: usize, n: usize, who: &str) -> Result<(), String> {                      // SAFETY: n lanes at off
  if let Err(e) = decode_fixed_slice(base, raw, col, off, n, who) {             // checks raw's length and the range of L's type
    let w = base.fixed_wire_width().unwrap_or(0);                               // bytes a value
    if raw.len() < n * w || nulls.iter().all(|&b| b == 0) { return Err(e); }    // nothing hidden: it is a real one
    let mut z = raw[..n * w].to_vec();                                          // the server leaves any value under a null
    for (i, _) in nulls.iter().enumerate().filter(|(_, &b)| b != 0) {           // so take those away
      z[i * w..(i + 1) * w].fill(0); }                                          // 0 fits every type
    decode_fixed_slice(base, &z, col, off, n, who)?; }                          // an error now is about a value that is seen
  for (i, &b) in nulls.iter().enumerate() {                                     // every flag
    if b != 0 { put_null(col.ty, col, off + i); } }                             // L's null for the lane
  Ok(()) }                                                                      // n lanes written
/// LowCardinality rows as plain ones: `w` stored bytes and a null flag each.
fn lc_plain(lc: &LcRows, w: usize, raw: &mut Vec<u8>, nulls: &mut Vec<u8>) {    // raw and nulls start empty
  for &(at, len) in &lc.spans {                                                 // one span for each kept row
    if len == 0 { raw.resize(raw.len() + w, 0); }                               // any value does under a null
    else { raw.extend_from_slice(&lc.buf[at..at + len]); }                      // w bytes
    nulls.push(u8::from(len == 0)); } }                                         // only a null has no bytes
/// One granule of a LowCardinality column of a part, added to `out`.
fn read_mt_lc(mt: &MtPart, ci: usize, g: usize, r: &mut ColReader,              // the column's cursors
  put: fn(&ChType, &[u8], &mut Vec<u8>), out: &mut LcRows, zs: &mut Zs)         // put: a value into out.buf
  -> Result<(), String> {                                                       // every stored row
  let (ty, cs) = (&mt.types[ci], &mt.subs[ci]);                                 // type and streams
  let rows = mt.stored[g] as usize;                                             // deleted ones too
  let data = cs.names.len() - 1;                                                // the codes are the last stream
  if r.per_col { r.at(0, g, zs)?.read_u64(zs)?; }                               // one mark: a version comes first
  r.at(data, g, zs)?;                                                           // the granule's first block
  if !matches!(mt.kind, PartKind::Wide) {                                       // Compact: keys within the blocks
    let k = if r.per_col { 0 } else { data };                                   // the cursor that was placed
    return read_lc_rows(&mut r.curs[k], ty, rows, &mut no_dict, put, out,       // no shared dictionary
      zs); }                                                                    // as in a Native file
  let first = r.mark(0, g)?;                                                    // the dictionary in use here
  let (dicts, rest) = r.curs.split_at_mut(data);                                // two files, two cursors
  read_lc_rows(&mut rest[0], ty, rows, &mut |next, zs| mt.lc_dict(              // the codes, and on demand
    &cs.names[0], next.unwrap_or(first), ty.unwrap_inner(),                     // this one or the next
    &mut dicts[0], zs), put, out, zs) }                                         // read once per part
/// Where no shared dictionary exists, asking for one is an error.
fn no_dict(_: Option<Mark>, _: &mut Zs) -> Result<Arc<LcDict>, String> {        // Native and Compact
  Err("LowCardinality block without its dictionary".into()) }                   // a damaged file
/// A LowCardinality column of one Native block: a version, then blocks.
fn read_native_lc(data: &[u8], ty: &ChType, rows: usize,                        // data: the column's bytes
  put: fn(&ChType, &[u8], &mut Vec<u8>), out: &mut LcRows, zs: &mut Zs)         // put: a value into out.buf
  -> Result<(), String> {                                                       // every row
  if rows == 0 { return Ok(()); }                                               // an empty block stores nothing
  let mut cur = SubstreamCursor::mem(data.to_vec());                            // not in compressed blocks
  cur.read_u64(zs)?;                                                            // the version, always 1
  read_lc_rows(&mut cur, ty, rows, &mut no_dict, put, out, zs) }                // keys within the blocks
/// Decode one fixed-width column slice from a Native file into `col`.
unsafe fn decode_native_fixed(ni: &NativeIndex,                                 // a stream has the whole column of a block in one place
  ci: usize, sl: &Slice,                                                        // the column and the rows
  file: &Body,                                                                  // of the same source
  col: &Column<'_>, ws: &mut Ws, who: &str,                                     // the worker's own buffers
) -> Result<(), String> {                                                       // or what is damaged in it
  let ty = &ni.types[ci];                                                       // the file's type, not L's
  let base = ty.unwrap_inner();                                                 // without its wrappers
  let is_null = ty.is_nullable();                                               // is there a map in front?
  let w = base.fixed_wire_width()                                               // bytes a stored value
    .ok_or_else(|| format!("{who}: non-fixed {ty:?}"))?;                        // a text does not come here
  let mut off = sl.dst_off;                                                     // the row of the answer
  for g in sl.g_lo..sl.g_hi {                                                   // block by block
    let blk = &ni.blocks[g];                                                    // its place in the file
    let gr = blk.rows as usize;                                                 // as the block's header says
    let boff = blk.col_off[ci];                                                 // the column in it
    let blen = blk.col_len[ci] as usize;                                        // its length from the index
    let data = file.get(boff, blen, &mut ws.raw, who)?;                         // may be ws.raw
    if ty.is_low_card() {                                                       // the column's own dictionary precedes the ids
      let (mut lc, mut v, mut nl) = <(LcRows, Vec<_>, Vec<_>)>::default();      // data may be ws.raw
      read_native_lc(data, ty, gr, |_, v, b| b.extend_from_slice(v),            // stored bytes, once a value
        &mut lc, &mut ws.zs)?;                                                  // and a span a row
      lc_plain(&lc, w, &mut v, &mut nl);                                        // a value and a flag a row
      put_fixed(base, &v, &nl, col, off, gr, who)?;                             // then as plain values
    } else {                                                                    // plain
      let (nulls, body) = data.split_at(if is_null { gr } else { 0 });          // flags first, if any
      put_fixed(base, body, nulls, col, off, gr, who)?; }                       // one block's worth
    off += gr; }                                                                // the next block's rows
  Ok(()) }                                                                      // all blocks of the slice
// ── String / Symbol Decoding (Flat-Arena Dict, Flat KC, Writer) ─────────────
#[inline(always)]                                                               // for each text of such a column
fn trim_fixed_str(s: &[u8]) -> &[u8] {                                          // strip trailing NULs
  let mut n = s.len();                                                          // its full length
  while n > 0 && s[n - 1] == 0 { n -= 1; }                                      // the zeros that fill it up
  &s[..n] }                                                                     // what was written
fn push_enum8_spans(map: &[(i8, Vec<u8>)], body: &[u8], nulls: &[u8],           // shared by MergeTree & Native
  str_buf: &mut Vec<u8>, out: &mut Vec<(usize, usize)>) {                       // str_buf: the names, once for a granule
  let mut lut = [(0usize, 0usize); 256];                                        // by the byte as it is stored
  for (k, v) in map {                                                           // each name
    let st = str_buf.len();                                                     // behind the ones before
    str_buf.extend_from_slice(v);                                               // appended to the arena
    lut[(*k as u8) as usize] = (st, v.len()); }                                 // negative numbers in the upper half
  let has_n = !nulls.is_empty();                                                // nulls is empty for a type without them
  for (i, &b) in body.iter().enumerate() {                                      // the stored number is only looked up
    out.push(if has_n && nulls[i] != 0 { (0, 0) } else { lut[b as usize] }); } }// a number without a name is an empty text
fn push_enum16_spans(map: &[(i16, Vec<u8>)], body: &[u8], nulls: &[u8],         // shared by MergeTree & Native
  str_buf: &mut Vec<u8>, out: &mut Vec<(usize, usize)>) {                       // str_buf: the names, once for a granule
  let mut lut: FxMap<i16, (usize, usize)> = FxMap::default();                   // up to 65,536 numbers, mostly few
  for (k, v) in map {                                                           // each name
    let st = str_buf.len();                                                     // behind the ones before
    str_buf.extend_from_slice(v);                                               // kept once, however many rows name it
    lut.insert(*k, (st, v.len())); }                                            // by number
  let has_n = !nulls.is_empty();                                                // nulls is empty for a type without them
  for (i, ch) in body.chunks_exact(2).enumerate() {                             // two bytes of the block at a time
    let k = i16::from_le_bytes([ch[0], ch[1]]);                                 // little endian
    out.push(if has_n && nulls[i] != 0 { (0, 0) }                               // a null is the empty text
      else { lut.get(&k).copied().unwrap_or((0, 0)) }); } }                     // and so is a number without a name
/// Decode one MergeTree string granule into `(ws.str_buf, ws.spans)`.
pub(crate) fn read_mt_strings_granule(                                          // deleted rows are left out
  mt: &MtPart,                                                                  // the part
  ci: usize,                                                                    // its column
  g: usize,                                                                     // the granule
  r: &mut ColReader,                                                            // the column's cursors
  ws: &mut Ws,                                                                  // output and scratch
  who: &str,                                                                    // names the call in errors
) -> Result<(), String> {                                                       // rows of a DELETE are left out already
  let ty = &mt.types[ci];                                                       // as declared
  let base = ty.unwrap_inner();                                                 // what the bytes are
  let cs = &mt.subs[ci];                                                        // its streams
  let gr = mt.stored[g] as usize;                                               // rows in the files
  ws.str_buf.clear();                                                           // bytes of the strings
  ws.spans.clear();                                                             // and where each lies
  let kept = mt.rg_rows[g] as usize;                                            // and how many of them are seen
  if kept == 0 { return Ok(()); }                                               // no row is left: nothing is unpacked
  if cs.names.is_empty() {                                                      // added after the part was written
    if ty.is_nullable() || *base == ChType::String {                            // null and empty look alike
      room(&mut ws.spans, kept)?;                                               // the count is only what the marks say
      ws.spans.resize(kept, (0, 0));                                            // no bytes
      return Ok(()); }                                                          // no stream to read
    push_defaults(base, kept, &mut ws.raw)?;                                    // an enum's first name, or zeros
    return push_fixed_spans(base, &ws.raw, &[], &mut ws.str_buf,                // as text
      &mut ws.spans, who); }                                                    // a span a row
  if ty.is_low_card() {                                                         // its texts are read once for the part
    ws.lc.clear();                                                              // an old dictionary would give wrong texts
    read_mt_lc(mt, ci, g, r, push_text, &mut ws.lc, &mut ws.zs)?;               // the values as L spells them
    ws.lc_strings();                                                            // the granule's spans and bytes
    keep_live(&mt.live[g], &mut ws.spans);                                      // the spans of removed rows go
    return Ok(()); }                                                            // no plain streams to read
  let is_sparse = cs.is_sparse;                                                 // only the non-empty rows are stored
  let is_null = ty.is_nullable() && !is_sparse;                                 // a sparse one has no flags
  let count = if is_sparse {                                                    // stored strings
    r.at(0, g, &mut ws.zs)?;                                                    // their positions
    read_sparse_indices(&mut r.curs[0], gr, &mut ws.sidx, &mut ws.zs)?;         // relative to the granule
    ws.sidx.len()                                                               // absent rows are empty, or null
  } else {                                                                      // every row is stored
    if is_null {                                                                // the flags come first
      r.at(0, g, &mut ws.zs)?.read_exact(gr, &mut ws.nulls, &mut ws.zs)?; }     // one byte a row
    gr };                                                                       // a null row stores an empty string
  let first = usize::from(is_sparse || is_null);                                // the stream after positions or flags
  // Reuse ws.spans directly on the non-sparse, non-null common path.
  let items = if first > 0 {                                                    // spans need placing
    ws.tmp_spans.clear();                                                       // staged
    &mut ws.tmp_spans                                                           // a span a stored string
  } else { &mut ws.spans };                                                     // a span a row already
  if count > 0 {                                                                // an empty granule may have no bytes
    let c = r.at(first, g, &mut ws.zs)?;                                        // sizes, or the data
    match base {                                                                // by storage
      ChType::String if cs.string_v1 => {                                       // sizes, then bytes
        c.read_exact(count * 8, &mut ws.sizes, &mut ws.zs)?;                    // eight bytes each
        let mut total = 0usize;                                                 // bytes of the granule
        for ch in ws.sizes.chunks_exact(8) {                                    // each string
          let len = u64::from_le_bytes(ch.try_into().unwrap())                  // its size
            as usize;                                                           // from the file
          items.push((total, len));                                             // where it will lie
          total = total.checked_add(len)                                        // and the next one
            .ok_or_else(|| format!("{who}: string sizes"))?; }                  // a damaged file
        r.at(first + 1, g, &mut ws.zs)?.read_exact(total,                       // the bytes
          &mut ws.str_buf, &mut ws.zs)?; }                                      // the text stream, for all rows at once
      ChType::String => {                                                       // each has its length first
        let mut tmp = Vec::new();                                               // one string
        for _ in 0..count {                                                     // a length in front of each
          c.read_str_into(&mut tmp, &mut ws.zs)?;                               // length, then bytes
          items.push((ws.str_buf.len(), tmp.len()));                            // where it goes
          ws.str_buf.extend_from_slice(&tmp); } }                               // into the arena
      _ => {                                                                    // a fixed width each
        let w = base.fixed_wire_width()                                         // bytes a value
          .ok_or_else(|| format!("{who}: string type {ty:?}"))?;                // no such type
        c.read_exact(count * w, &mut ws.raw, &mut ws.zs)?;                      // all rows have the same width
        push_fixed_spans(base, &ws.raw, &[], &mut ws.str_buf, items,            // as text
          who)?; } } }                                                          // refuses a type without one
  if is_sparse {                                                                // each to its row
    room(&mut ws.spans, kept)?;                                                 // the count is only what the marks say
    let gap = if ty.is_nullable() || *base == ChType::String { (0, 0) }         // null, or empty text
      else {                                                                    // a label or a number has a text of its own
        push_fixed_spans(base, &base.default_bytes(false), &[],                 // of the bytes that were left out
          &mut ws.str_buf, &mut ws.spans, who)?;                                // behind the stored ones
        ws.spans.pop().unwrap_or((0, 0)) };                                     // its span was the last one made
    ws.spans.resize(kept, gap);                                                 // the rows left out
    for (&ri, &sp) in ws.sidx.iter().zip(&ws.tmp_spans) {                       // positions and strings
      if let Some(at) = seen(&mt.live[g], ri) { ws.spans[at] = sp; } }          // not a deleted row
    return Ok(()); }                                                            // the sparse form has filled str_buf and spans
  if is_null {                                                                  // a null is empty
    ws.spans.extend(ws.tmp_spans.iter().zip(&ws.nulls)                          // whatever is stored under it
      .map(|(&sp, &n)| if n != 0 { (0, 0) } else { sp })); }                    // the null rows get the empty text
  keep_live(&mt.live[g], &mut ws.spans);                                        // after the nulls, so both are still in step
  Ok(()) }                                                                      // str_buf and spans belong to this granule
/// Fill `raw` with `n` values of a column that the part does not have.
fn push_defaults(base: &ChType, n: usize, raw: &mut Vec<u8>)                    // one after another
  -> Result<(), String> {                                                       // no memory for them
  let one = base.default_bytes(true);                                           // what the server would show for a missing value
  room(raw, n.saturating_mul(one.len()))?;                                      // n is the part's claim
  for _ in 0..n { raw.extend_from_slice(&one); }                                // as stored
  Ok(()) }                                                                      // n of them
/// Drop the spans of the rows a DELETE took.
fn keep_live(live: &Live, spans: &mut Vec<(usize, usize)>) {                    // a span a stored row
  if let Some(l) = live {                                                       // a masked granule
    for (to, &i) in l.iter().enumerate() { spans[to] = spans[i as usize]; }     // to <= i: nothing is lost
    spans.truncate(l.len()); } }                                                // the rest is old
/// A stored value as the text L shows.
fn push_text(base: &ChType, v: &[u8], buf: &mut Vec<u8>) {                      // base: String, or a fixed type
  match base {                                                                  // stored bytes to text
    ChType::FixedString(_) => buf.extend_from_slice(trim_fixed_str(v)),         // without the padding
    ChType::UInt64 if v.len() == 8 => {                                         // wide=1b: decimal symbols
      use std::io::Write;                                                       // into a Vec
      let n = u64::from_le_bytes(v.try_into().unwrap());                        // eight bytes: checked above
      let _ = write!(buf, "{n}"); }                                             // a Vec takes every write
    _ => buf.extend_from_slice(v), } }                                          // a string is its bytes
/// Text of the fixed-width values L shows as symbols.
fn push_fixed_spans(base: &ChType, body: &[u8], nulls: &[u8],                   // a null row needs no text
  buf: &mut Vec<u8>, out: &mut Vec<(usize, usize)>, who: &str)                  // a span a value
  -> Result<(), String> {                                                       // or a type that is no symbol
  match base {                                                                  // by type
    ChType::Enum8(map) => push_enum8_spans(map, body, nulls, buf, out),         // names by code
    ChType::Enum16(map) => push_enum16_spans(map, body, nulls, buf, out),       // two bytes a code
    ChType::FixedString(_) | ChType::UInt64 => {                                // one at a time
      let w = base.fixed_wire_width().unwrap_or(1);                             // both have one
      for (i, v) in body.chunks_exact(w).enumerate() {                          // v: as wide as the type says
        let null = nulls.get(i).is_some_and(|&n| n != 0);                       // flagged
        let at = buf.len();                                                     // where it goes
        if !null { push_text(base, v, buf); }                                   // a null is empty
        out.push((at, buf.len() - at)); } }                                     // without the zeros that filled it up
    _ => return Err(format!("{who}: unsupported string type {base:?}")), }      // by name
  Ok(()) }                                                                      // a span a value
fn read_native_strings_block(ni: &NativeIndex,                                  // the texts of one block as spans
  ci: usize, g: usize,                                                          // the column and the block
  file: &Body,                                                                  // of the same source
  ws: &mut Ws, who: &str,                                                       // leaves them in str_buf and spans
) -> Result<(), String> {                                                       // or what is damaged in it
  let ty = &ni.types[ci];                                                       // decides which layout follows
  let blk = &ni.blocks[g];                                                      // the block's places
  let gr = blk.rows as usize;                                                   // as many values follow
  let boff = blk.col_off[ci];                                                   // the column in the file
  let blen = blk.col_len[ci] as usize;                                          // the slice of the block that is read
  ws.str_buf.clear();                                                           // from the block before
  ws.spans.clear();                                                             // from the block before
  ws.spans.reserve(gr);                                                         // one a row
  let data = file.get(boff, blen, &mut ws.raw, who)?;                           // may be ws.raw
  if ty.is_low_card() {                                                         // a dictionary for each block
    ws.lc.clear();                                                              // a block brings its own dictionary
    read_native_lc(data, ty, gr, push_text, &mut ws.lc, &mut ws.zs)?;           // the values as L spells them
    ws.lc_strings();                                                            // the block's spans and bytes
    return Ok(()); }                                                            // a span a row
  let is_null = ty.is_nullable();                                               // is there a map in front?
  let base = ty.unwrap_inner();                                                 // bytes, a fixed length or an enum
  let (nulls, body) = if is_null { (&data[..gr], &data[gr..]) }                 // a byte for each row
    else { (&[][..], data) };                                                   // or none
  match base {                                                                  // texts of any length, or of a fixed one
    ChType::String => {                                                         // a length in front of each
      let mut p = 0usize;                                                       // from the first
      for i in 0..gr {                                                          // row by row
        let s = read_ch_str(body, &mut p)?;                                     // also a null has its text
        if is_null && nulls[i] != 0 {                                           // which does not count
          ws.spans.push((0, 0));                                                // empty, L's null symbol
        } else {                                                                // a value
          let st = ws.str_buf.len();                                            // it starts where the last one ended
          ws.str_buf.extend_from_slice(s);                                      // a copy: the block's buffer is used again
          ws.spans.push((st, s.len())); } } }                                   // start and length
    _ => push_fixed_spans(base, body, nulls, &mut ws.str_buf,                   // a fixed width each
      &mut ws.spans, who)?, }                                                   // refuses a type without text
  Ok(()) }                                                                      // one span a row
/// Iterate every decoded granule/block of string column `ci` in `sl`.
/// Stops early if `on_granule` returns `Ok(false)`.
fn for_slice_strings(set: &Set,                                                 // the texts of a slice, granule by granule
  ci: usize, sl: &Slice, base: &BaseSrcs, ws: &mut Ws, who: &str,               // the column and the rows
  mut on_granule: impl FnMut(usize, &[u8], &[(usize, usize)],                   // with the row, the text and the spans
    &mut Vec<u32>) -> Result<bool, String>,                                     // and the worker's hash table
) -> Result<(), String> {                                                       // an error in either ends it
  let src = &set.srcs[sl.src_idx];                                              // the part or the file
  let t = crate::probe::start(); ws.zs.seen = (0, 0);                           // one slice of a text column begins
  let mut off = sl.dst_off;                                                     // the row of the answer
  match &src.kind {                                                             // two ways to the same spans
    SrcKind::MergeTree(mt) => {                                                 // a stream of its own, or a place in data.bin
      let mut r = ws.held.part(mt, sl.src_idx, ci, who)?;                       // opened here, for this slice
      for g in sl.g_lo..sl.g_hi {                                               // each granule
        let gr = mt.rg_rows[g] as usize;                                        // as marked, before any DELETE
        read_mt_strings_granule(mt, ci, g, &mut r, ws, who)?;                   // one granule in memory at a time
        if !on_granule(off, &ws.str_buf, &ws.spans, &mut ws.ht)? { break; }     // the caller has seen enough
        off += gr; }                                                            // on to the next
      ws.held.part = Some((sl.src_idx, ci, r)); }                               // the same column goes on in the next slice
    SrcKind::Native(ni) => {                                                    // one file for all columns
      let f = ws.held.file(base, ni, sl.src_idx, who)?;                         // opened here, or unpacked already
      for g in sl.g_lo..sl.g_hi {                                               // each block
        let gr = ni.blocks[g].rows as usize;                                    // a block is never split
        read_native_strings_block(ni, ci, g, &f, ws, who)?;                     // into the scratch
        if !on_granule(off, &ws.str_buf, &ws.spans, &mut ws.ht)? { break; }     // the caller has seen enough
        off += gr; } } }                                                        // the next block's rows
  if let (Some(t), true) = (t, off == sl.dst_off + sl.rows) {                   // not a look at a few rows, nor a try given up
    told(t.elapsed(), set, ci, sl, ws.zs.seen); }                               // the slice, with what it unpacked
  Ok(()) }                                                                      // all rows, or as many as were wanted
/// Tell a tracer of one column's slice, read in `ns`.  `seen`: what the
/// decoder unpacked for it.  A Native file that is packed as a whole was
/// unpacked before, so nobody can say how many of its bytes are this column's.
#[cold]                                                                         // kept away from the code of the read
fn told(ns: std::time::Duration, set: &Set, ci: usize, sl: &Slice,              // for a tracer only
  seen: (u64, u64)) {                                                           // bytes and codecs
  let (codec, bytes) = match &set.srcs[sl.src_idx].kind {                       // by format
    SrcKind::MergeTree(_) => (codecs(seen.1), seen.0 as i64),                   // whole blocks, with their checksums
    SrcKind::Native(ni) => match ni.backing {                                   // no codec for a column
      NativeBacking::File(..) => ("none".into(), ni.blocks[sl.g_lo..sl.g_hi]    // the blocks of this slice
        .iter().map(|b| b.col_len[ci] as i64).sum()),                           // from the index
      NativeBacking::Packed { .. } => ("packed".into(), -1) } };                // the file has a codec, the column none
  crate::probe::done(ns, &codec, sl.rows, bytes, &set.names[ci]) }              // rows of the answer
/// Fast cardinality sample over up to 4 spread slices: dict wins at <= 35%.
fn sample_should_dict(set: &Set,                                                // is a dictionary worth it?
  ci: usize, slices: &[Slice], base: &BaseSrcs, total: usize, who: &str,        // total: the rows of the answer
) -> bool {                                                                     // only for speed: both ways give the same table
  if total == 0 || slices.is_empty() { return false; }                          // nothing to sample
  let ty = &set.types[ci];                                                      // of the whole set
  if ty.is_low_card() || matches!(ty.unwrap_inner(),                            // has one in the file, or few values
    ChType::Enum8(_) | ChType::Enum16(_) | ChType::FixedString(1)) {            // a single byte at most
    return true; }                                                              // no need to sample
  if total < 4096 { return true; }                                              // too few rows for it to matter
  let mut ws = Ws::default();                                                   // its own buffers
  let mut seen: FxMap<Vec<u8>, ()> = FxMap::default();                          // the different texts
  let mut sampled = 0usize;                                                     // rows seen
  let picks = [0, slices.len() / 3, (slices.len() * 2) / 3, slices.len() - 1];  // from the start, the middle and the end
  let mut last_si = usize::MAX;                                                 // no slice yet
  for &si in &picks {                                                           // up to four
    if si == last_si || si >= slices.len() { continue; }                        // with few slices some are the same
    last_si = si;                                                               // seen
    let mut sl1 = slices[si].clone();                                           // sample 1st granule only
    sl1.g_hi = sl1.g_lo + 1;                                                    // one granule of it
    let ok = for_slice_strings(set, ci, &sl1, base, &mut ws,                    // one granule of the slice
      who, |_, buf, sp, _| {                                                    // the granule's texts
        let take = sp.len().min(1024);                                          // the first thousand rows
        for &(st, ln) in &sp[..take] {                                          // each of them
          let b = if ln == 0 { &[][..] } else { &buf[st..st + ln] };            // the empty text has no place
          if !seen.contains_key(b) { seen.insert(b.to_vec(), ()); } }           // a copy only for a new one
        sampled += take;                                                        // counted
        Ok(false) });                                                           // one granule is enough
    if ok.is_err() { return false; } }                                          // the reader proper will report it
  sampled > 0 && seen.len() * 100 <= sampled * 35 }                             // a third or less are different
/// Flat-arena per-slice local dictionary (zero per-string Vec<u8> allocs).
struct LocalDict {                                                              // one slice's texts, each once
  buf: Vec<u8>,                                                                 // contiguous distinct bytes
  offs: Vec<u32>,                                                               // entry id = buf[offs[id]..+1]
  hashes: Vec<u64>,                                                             // 64-bit fxh per entry
  codes: Vec<u32>,                                                              // local code per slice row
  dst_off: usize, }                                                             // where the slice's codes go
impl LocalDict {                                                                // ids run from 0
  #[inline(always)]                                                             // once a slice
  fn n_entries(&self) -> usize { self.offs.len().saturating_sub(1) }            // offsets have one more than there are texts
  #[inline(always)]                                                             // once a text of the global one
  fn entry(&self, id: usize) -> &[u8] {                                         // without the zero byte that symbols have on disk
    &self.buf[self.offs[id] as usize..self.offs[id + 1] as usize] } }           // from its offset to the next
/// Double open-addressed `ht` (0 = empty, id+1 = occupied) and rehash entries.
#[inline(never)]                                                                // seldom, so out of the hot loop
fn grow_ht(ht: &mut Vec<u32>, hashes: &[u64], start_id: usize) {                // hashes: of all texts so far, so none is computed again
  let cap = ht.len() * 2;                                                       // a power of two
  ht.clear();                                                                   // filled again below
  ht.resize(cap, 0);                                                            // 0: free
  let mask = cap - 1;                                                           // for a cheap remainder
  for (i, &h) in hashes[start_id..].iter().enumerate() {                        // each text once more
    let mut slot = (h as usize) & mask;                                         // where it belongs
    while ht[slot] != 0 { slot = (slot + 1) & mask; }                           // or the next free slot
    ht[slot] = (start_id + i + 1) as u32; } }                                   // its id, plus one
struct Shard {                                                                  // texts of one range of the order, from all slices
  refs: Vec<(u32, u32)>,                                                        // (part_idx, local_id)
  assigns: Vec<(u32, u32, u32)>, }                                              // (part_idx, local_id, sid)
/// Zero-copy sorted sample-partitioned global dictionary for KC or KS publish.
struct DictPlan<'a> {                                                           // the global dictionary before it is L's
  parts: Vec<LocalDict>,                                                        // keeps arena bytes alive
  buckets: Vec<Vec<(u32, u32)>>,                                                // balanced sorted buckets
  base_id: Vec<usize>,                                                          // the first id of each bucket
  base_byte: Vec<usize>,                                                        // its first byte
  g_len: usize,                                                                 // all different texts
  total_bytes: usize,                                                           // their bytes
  code_val: Val<'a>, }                                                          // the rows, as ids
impl<'a> DictPlan<'a> {                                                         // the two forms that L can get
  /// Publish `(offs_KJ; flat_KC; codes)` straight from slice arenas via par.
  fn into_flat(self, ctx: &'a l::Ctx, who: &str) -> Result<Val<'a>, String> {   // for the option `codes`
    let Self { parts, buckets, base_id, base_byte, g_len, total_bytes,          // taken apart, so the threads can borrow
      code_val } = self;                                                        // the rows are done
    let ns = buckets.len();                                                     // a bucket for each thread
    let mut flat_val: Option<Val<'a>> = None;                                   // filled inside the other
    let offs_val = Column::fill_native(ctx, KJ, g_len, |o_lanes| {              // one offset a text
      let o_ptr = o_lanes.as_ptr() as usize;                                    // a raw pointer cannot be shared, a number can
      unsafe { *(o_ptr as *mut i64) = 0; }                                      // the empty text is id 0 and starts at 0
      let fv = ctx.fill::<Char, _>(total_bytes, Attr::None, |c_lanes| {         // as a string of L's
        let c_ptr = c_lanes.as_mut_ptr() as usize;                              // as above, for the bytes
        par(ctx, ns, (total_bytes as u64).max(1) * 2, |b| {                     // each bucket has its own bytes and ids
          let mut id = base_id[b];                                              // from its first id
          let mut bo = base_byte[b];                                            // and its first byte
          for &(pi, lid) in &buckets[b] {                                       // in sorted order
            let s = parts[pi as usize].entry(lid as usize);                     // the text in its slice's dictionary
            unsafe {                                                            // this bucket's range only
              *(o_ptr as *mut i64).add(id) = bo as i64;                         // where it starts
              if !s.is_empty() {                                                // the empty text has no bytes
                std::ptr::copy_nonoverlapping(s.as_ptr(),                       // one copy
                  (c_ptr as *mut u8).add(bo), s.len()); } }                     // the length was added up in base_byte
            bo += s.len();                                                      // the next one's start
            id += 1; }                                                          // the next one's id
          Ok(())                                                                // the bucket is written
        }).map_err(|e| l::Error::new(l::Status::ENGINE, e))                     // L's status and this library's words
      }).ctx(who)?;                                                             // freed by L if a worker failed
      flat_val = Some(fv);                                                      // out of the closure
      Ok(()) })?;                                                               // the offsets are written
    list(ctx, &[offs_val, flat_val.unwrap(), code_val]) }                       // offsets, text, rows
  /// Publish `(D_KS; codes)` borrowing directly from slice arenas (`s#` D).
  fn into_symbols(self, ctx: &'a l::Ctx) -> Result<(Val<'a>, Val<'a>),          // for a plain symbol column
    String> {                                                                   // and the rows as ids
    if self.g_len < 4096 {                                                      // few: no threads
      let mut syms: Vec<l::Sym<'_>> = Vec::with_capacity(self.g_len);           // one call to L for all
      syms.push(l::Sym::new(b""));                                              // it sorts before all others
      for brefs in &self.buckets {                                              // each bucket
        for &(pi, lid) in brefs {                                               // in sorted order
          syms.push(l::Sym::new(self.parts[pi as usize].entry(lid as usize))); }// no copy: L reads it from the slice's arena
      }                                                                         // now in one sorted list
      let d_val = ctx.array(&syms, Attr::Sorted).ctx("ch symbols")?;            // sorted, so L can search it
      return Ok((d_val, self.code_val)); }                                      // the dictionary and the rows
    let Self { parts, buckets, base_id, g_len, code_val, .. } = self;           // many: L's symbols are made in parallel
    let ns = buckets.len();                                                     // one for each range of the order
    let col = Column::writer_attr(ctx, g_len, Attr::Sorted)?;                   // g_len symbols that the threads fill
    const CSZ: usize = 16_384;                                                  // as many as make a call worth it
    let n_chunks = g_len.div_ceil(CSZ);                                         // the last one is shorter
    let ends: Vec<OnceLock<Vec<Piece>>> = (0..n_chunks)                         // each chunk's symbols, to be handed over at the end
      .map(|_| OnceLock::new()).collect();                                      // the dictionary's parts, one for each chunk
    par(ctx, n_chunks, (g_len as u64) * 64, |ci| {                              // a symbol costs about this much
      let at = ci * CSZ;                                                        // its first id
      let n = (at + CSZ).min(g_len) - at;                                       // how many
      let pcs = col.put_names(at, n, &|i| {                                     // L makes n symbols from this
        let idx = at + i;                                                       // the id
        if idx == 0 { return b""; }                                             // the empty text leads
        let b = base_id[..ns].partition_point(|&x| x <= idx) - 1;               // the bucket that holds it
        let (pi, lid) = buckets[b][idx - base_id[b]];                           // its place there
        parts[pi as usize].entry(lid as usize) })?;                             // the text in its slice's arena
      let _ = ends[ci].set(pcs);                                                // only this thread sets it
      Ok(()) })?;                                                               // the chunk is done
    for pcs in ends.into_iter().filter_map(OnceLock::into_inner) {              // after the last thread
      for pc in pcs { unsafe { col.keep(pc); } } }                              // L owns them from here
    Ok((col.seal()?, code_val)) } }                                             // now it is a vector, with its ids
#[inline]                                                                       // once a column
fn trim_heap(total: usize) {                                                    // total: rows, as a measure of what was used
  #[cfg(target_os = "linux")]                                                   // other systems give it back themselves
  if total >= 65_536 { unsafe { libc::malloc_trim(0); } } }                     // not for small answers: it costs a call to the system
/// Parallel flat-arena dictionary coding. Returns None if cardinality > cap.
fn decode_string_dict<'a>(ctx: &'a l::Ctx,                                      // None: too many different texts, so it is not worth it
  set: &Set, ci: usize, slices: &[Slice], base: &BaseSrcs,                      // base: what is unpacked once for the whole call
  total: usize, for_flat_codes: bool, who: &str,                                // the option `codes` allows more texts
) -> Result<Option<DictPlan<'a>>, String> {                                     // or symbols, or their two parts
  const GLOBAL_CAP: usize = 33_554_432;                                         // a limit for the memory of the dictionary
  let local_cap: usize = if for_flat_codes { 1_048_576 } else { 524_288 };      // different texts of one slice
  let aborted = AtomicBool::new(false);                                         // one slice found too many
  let out: Vec<OnceLock<LocalDict>> = (0..slices.len())                         // a dictionary for each slice
    .map(|_| OnceLock::new()).collect();                                        // a slot for each slice's dictionary
  let costs: Vec<u64> = slices.iter().map(|s| (s.rows as u64).max(1) * 32)      // hashing and comparing a text
    .collect();                                                                 // rows, weighed by the work of hashing
  par_claim(ctx, &costs, Ws::default, |ws, si| {                                // so the last tasks to run are short
    if aborted.load(Relaxed) { return Ok(()); }                                 // another slice gave up
    let sl = &slices[si];                                                       // the rows of this task
    let mut buf: Vec<u8> = Vec::with_capacity(4096);                            // lean start for sparse cols
    let mut offs: Vec<u32> = Vec::with_capacity(1024);                          // where each text starts
    offs.push(0); offs.push(0);                                                 // the empty text: from 0 to 0
    let mut hashes: Vec<u64> = Vec::with_capacity(1024);                        // hashes are kept for the merge
    hashes.push(fxh(b""));                                                      // id 0 is the empty text
    let mut codes: Vec<u32> = Vec::new();                                       // a code a row
    room(&mut codes, sl.rows)?;                                                 // rows is only what the file says
    if ws.ht.len() < 4096 { ws.ht.resize(4096, 0); } else { ws.ht.fill(0); }    // the table is this worker's, used again
    let mut hit_cap = false;                                                    // this slice found too many
    for_slice_strings(set, ci, sl, base, ws, who,                               // only one granule is unpacked at a time
      |_, str_buf, spans, ht| {                                                 // off is not needed: codes are in row order
        if aborted.load(Relaxed) { return Ok(false); }                          // stop in the middle, too
        for &(st, ln) in spans {                                                // most rows hit a text that is known
          if ln == 0 { codes.push(0); continue; }                               // no hash for it
          let b = &str_buf[st..st + ln];                                        // the text
          let h = fxh(b);                                                       // computed once, compared often
          let mask = ht.len() - 1;                                              // the size is a power of two
          let mut slot = (h as usize) & mask;                                   // where to look first
          loop {                                                                // until found or free
            let e = ht[slot];                                                   // an id plus one
            if e == 0 {                                                         // a new text
              let id = hashes.len();                                            // the next id
              if id >= local_cap || buf.len() + ln > u32::MAX as usize {        // offsets have 32 bits
                hit_cap = true;                                                 // so that nothing is stored
                aborted.store(true, Relaxed);                                   // the others stop at the next granule
                return Ok(false); }                                             // and so does this one
              buf.extend_from_slice(b);                                         // only a new text is copied
              offs.push(buf.len() as u32);                                      // its end
              hashes.push(h);                                                   // a larger table needs it again
              ht[slot] = (id + 1) as u32;                                       // now it can be found
              codes.push(id as u32);                                            // the row's id
              if hashes.len() * 10 > ht.len() * 7 { grow_ht(ht, &hashes, 1); }  // more than 70% full: twice the size
              break; }                                                          // the row is done
            let id = (e - 1) as usize;                                          // a slot that is taken
            if hashes[id] == h && &buf[offs[id] as usize..offs[id + 1] as usize]// the hash first: it is mostly enough
                == b { codes.push(id as u32); break; }                          // the same text
            slot = (slot + 1) & mask; } }                                       // the next slot
        Ok(true) })?;                                                           // go on until the slice ends
    if !hit_cap && !aborted.load(Relaxed) {                                     // a whole slice
      if buf.capacity() > buf.len().saturating_mul(2) { buf.shrink_to_fit(); }  // doubling can leave half unused
      if offs.capacity() > offs.len().saturating_mul(2) {                       // it lives until all slices are done
        offs.shrink_to_fit(); }                                                 // the same for the offsets
      if hashes.capacity() > hashes.len().saturating_mul(2) {                   // and for the hashes
        hashes.shrink_to_fit(); }                                               // so memory follows the texts
      let _ = out[si].set(LocalDict { buf, offs, hashes, codes,                 // cannot fail: a slice is one task
        dst_off: sl.dst_off }); }                                               // and where its rows go
    Ok(()) })?;                                                                 // its arena stays until the merge
  if aborted.load(Relaxed) { return Ok(None); }                                 // the caller takes the other way
  let mut parts: Vec<LocalDict> = out.into_iter()                               // in the order of the slices
    .filter_map(OnceLock::into_inner).collect();                                // set by every task that did not abort
  // Parallel 64-shard merge (zero string byte copies; code 0 = "" stays 0).
  let max_global = if for_flat_codes {                                          // when is a dictionary larger than it is worth?
    GLOBAL_CAP.min(((total * 4) / 5).max(65_536))                               // up to four rows in five can be different
  } else {                                                                      // as symbols
    GLOBAL_CAP.min((total / 3).max(65_536)) };                                  // up to a third
  let shard_cap = (max_global / 32).max(16_384);                                // twice an even share of 64
  let merge_aborted = AtomicBool::new(false);                                   // one shard found too many
  let shards: Vec<OnceLock<Shard>> = (0..64).map(|_| OnceLock::new()).collect();// a shard for each value of the hash's top six bits
  let tot_entries: u64 = parts.iter().map(|x| x.n_entries() as u64).sum();      // before texts of two slices are matched
  let init_ht = (((tot_entries as usize) / 64).saturating_mul(2))               // of one shard, at half full
    .next_power_of_two().clamp(1024, 1 << 20);                                  // from a small table to a million slots
  par(ctx, 64, tot_entries.max(1) * 32, |b| {                                   // a shard is one task, so none needs a lock
    let mut ht = vec![0u32; init_ht];                                           // low bits probe; top 6 = b
    let mut s_hashes: Vec<u64> = Vec::with_capacity(init_ht / 4);               // the shard's texts, by id
    let mut refs: Vec<(u32, u32)> = Vec::with_capacity(init_ht / 4);            // slice and id of each: no copy of the bytes
    let mut assigns: Vec<(u32, u32, u32)> = Vec::new();                         // which id each slice's text has got here
    for (pi, part) in parts.iter().enumerate() {                                // every slice's texts
      if merge_aborted.load(Relaxed) { return Ok(()); }                         // another shard gave up
      for lid in 1..part.n_entries() {                                          // all but the empty one
        let h = part.hashes[lid];                                               // computed when it was read
        if ((h >> 58) as usize) != b { continue; }                              // another shard's
        let s = part.entry(lid);                                                // bytes of the first slice that had it
        let mask = ht.len() - 1;                                                // the size is a power of two
        let mut slot = (h as usize) & mask;                                     // other bits than those that chose the shard
        loop {                                                                  // until found or free
          let e = ht[slot];                                                     // an id plus one
          if e == 0 {                                                           // the first slice that has it
            let sid = refs.len();                                               // the next id
            if sid >= shard_cap {                                               // too many different texts
              merge_aborted.store(true, Relaxed);                               // the others stop
              return Ok(()); }                                                  // and so does this one
            refs.push((pi as u32, lid as u32));                                 // where its bytes are
            s_hashes.push(h);                                                   // to compare before the bytes are
            ht[slot] = (sid + 1) as u32;                                        // now it can be found
            assigns.push((pi as u32, lid as u32, sid as u32));                  // to translate the slice's rows later
            if refs.len() * 10 > ht.len() * 7 {                                 // more than 70% full
              grow_ht(&mut ht, &s_hashes, 0); }                                 // twice the size
            break; }                                                            // the text is done
          let sid = (e - 1) as usize;                                           // a slot that is taken
          if s_hashes[sid] == h {                                               // the hash first
            let (rpi, rlid) = refs[sid];                                        // where its bytes are
            if parts[rpi as usize].entry(rlid as usize) == s {                  // the same text
              assigns.push((pi as u32, lid as u32, sid as u32));                // to translate the slice's rows later
              break; } }                                                        // the text is done
          slot = (slot + 1) & mask; } } }                                       // the next slot
    let _ = shards[b].set(Shard { refs, assigns });                             // cannot fail: a shard is one task
    Ok(()) })?;                                                                 // the shard is done
  if merge_aborted.load(Relaxed) { return Ok(None); }                           // the caller takes the other way
  for part in &mut parts { part.hashes = Vec::new(); }                          // free hashes early
  let shard_res: Vec<Shard> = shards.into_iter()                                // by number
    .filter_map(OnceLock::into_inner).collect();                                // none gave up, or this is not reached
  let total_uniq: usize = shard_res.iter().map(|s| s.refs.len()).sum();         // no text is in two shards
  let g_len = 1 + total_uniq;                                                   // and the empty one
  if g_len > max_global { return Ok(None); }                                    // not worth it
  // Balanced 128-splitter sample-sort so even skewed UTF-8 prefixes stay flat.
  let (buckets, base_id, base_byte, shard_to_gid) = if total_uniq == 0 {        // ids follow the order of the bytes
    let s2g = shard_res.iter().map(|s| vec![0u32; s.refs.len()]).collect();     // only empty texts
    (vec![Vec::new()], vec![1, 1], vec![0, 0], s2g)                             // one bucket without a text
  } else {                                                                      // a sort in ranges, each by a thread
    let mut all_u: Vec<(u32, u32, u32, u32)> = Vec::with_capacity(              // (pi, lid, sb, sid)
      total_uniq);                                                              // one entry for each different text
    for (sb, sh) in shard_res.iter().enumerate() {                              // each shard
      for (sid, &(pi, lid)) in sh.refs.iter().enumerate() {                     // its texts by id
        all_u.push((pi, lid, sb as u32, sid as u32)); } }                       // where the bytes are, and who they are
    let step = (total_uniq / 4096).max(1);                                      // four to eight thousand samples
    let mut samp: Vec<&[u8]> = all_u.iter().step_by(step)                       // taken evenly
      .map(|&(pi, lid, ..)| parts[pi as usize].entry(lid as usize)).collect();  // the bytes, in place
    samp.sort_unstable();                                                       // in order
    samp.dedup();                                                               // a text is in one shard, so this is only for safety
    let target_b = 128usize.min((total_uniq / 256).max(1));                     // a range has at least 256 texts
    let mut splits: Vec<&[u8]> = Vec::new();                                    // the first text of each range but the first
    if target_b > 1 && samp.len() >= target_b {                                 // worth it, and enough samples
      for k in 1..target_b {                                                    // one fewer than ranges
        let idx = (k * samp.len()) / target_b;                                  // at even steps
        splits.push(samp[idx]); }                                               // a border
      splits.dedup(); }                                                         // a range must not be empty by two equal borders
    let nb = splits.len() + 1;                                                  // ranges
    let n_p = 64usize.min(total_uniq.div_ceil(4096).max(1));                    // tasks that deal them out
    let csz = total_uniq.div_ceil(n_p);                                         // texts a task
    let part_bks: Vec<OnceLock<Vec<Vec<(u32, u32, u32, u32)>>>> =               // what each task put in each range
      (0..n_p).map(|_| OnceLock::new()).collect();                              // a slot for each dealing task
    par(ctx, n_p, (total_uniq as u64).max(1) * 16, |ci| {                       // a search among the borders for each text
      let lo = ci * csz;                                                        // its first text
      let hi = (lo + csz).min(total_uniq);                                      // the last task can have fewer
      let mut loc = vec![Vec::new(); nb];                                       // one list for each range
      for &it in &all_u[lo..hi] {                                               // each text
        let s = parts[it.0 as usize].entry(it.1 as usize);                      // read in place, for the comparison
        let b = splits.partition_point(|&sp| sp < s);                           // the borders that are not above it
        loc[b].push(it); }                                                      // only the reference moves
      let _ = part_bks[ci].set(loc);                                            // cannot fail: a chunk is one task
      Ok(()) })?;                                                               // the task is done
    drop(all_u);                                                                // its memory is needed below
    let p_bks: Vec<Vec<Vec<(u32, u32, u32, u32)>>> = part_bks.into_iter()       // by task, then range
      .filter_map(OnceLock::into_inner).collect();                              // so p_bks has n_p entries
    let sort_out: Vec<OnceLock<(Vec<(u32, u32)>, Vec<(u32, u32)>, usize)>>      // of each range: texts, who they are, bytes
      = (0..nb).map(|_| OnceLock::new()).collect();                             // a slot for each range
    par(ctx, nb, (g_len as u64).max(1) * 32, |b| {                              // one sort for each range
      let cap: usize = p_bks.iter().map(|v| v[b].len()).sum();                  // its texts from all tasks
      let mut items = Vec::with_capacity(cap);                                  // as many
      for v in &p_bks { items.extend_from_slice(&v[b]); }                       // together
      items.sort_unstable_by(|x, y| {                                           // by their bytes, as L orders symbols
        parts[x.0 as usize].entry(x.1 as usize)                                 // of one
          .cmp(parts[y.0 as usize].entry(y.1 as usize)) });                     // and the other
      let mut refs = Vec::with_capacity(items.len());                           // where the bytes are
      let mut orig = Vec::with_capacity(items.len());                           // who they are
      let mut bytes = 0usize;                                                   // for the flat form's offsets
      for (pi, lid, sb, sid) in items {                                         // in order
        bytes += parts[pi as usize].entry(lid as usize).len();                  // added up
        refs.push((pi, lid));                                                   // for the dictionary
        orig.push((sb, sid)); }                                                 // for the rows
      let _ = sort_out[b].set((refs, orig, bytes));                             // cannot fail: a range is one task
      Ok(()) })?;                                                               // the range is sorted
    drop(p_bks);                                                                // its memory is needed below
    let mut buckets = Vec::with_capacity(nb);                                   // the texts in order
    let mut base_id = vec![0usize; nb + 1];                                     // the first id of each range
    let mut base_byte = vec![0usize; nb + 1];                                   // and its first byte
    base_id[0] = 1;                                                             // 0 stays for the empty text
    let mut s2g: Vec<Vec<u32>> = shard_res.iter()                               // from a shard's id to the global one
      .map(|s| vec![0u32; s.refs.len()]).collect();                             // all get one below
    for (b, slot) in sort_out.into_iter().enumerate() {                         // range by range
      let (refs, orig, bytes) = slot.into_inner().unwrap();                     // every task has set its own
      let off = base_id[b];                                                     // its first id
      for (k, (sb, sid)) in orig.into_iter().enumerate() {                      // each text
        s2g[sb as usize][sid as usize] = (off + k) as u32; }                    // its place in the order
      base_id[b + 1] = off + refs.len();                                        // the next range's
      base_byte[b + 1] = base_byte[b] + bytes;                                  // and its bytes
      buckets.push(refs); }                                                     // moved, not copied
    (buckets, base_id, base_byte, s2g) };                                       // all four
  let total_bytes = *base_byte.last().unwrap_or(&0);                            // of the flat form
  let mut remaps: Vec<Vec<u32>> = parts.iter()                                  // from a slice's id to the global one
    .map(|x| vec![0u32; x.n_entries()]).collect();                              // 0 for the empty text
  for (sb, sh) in shard_res.into_iter().enumerate() {                           // shard by shard
    let map = &shard_to_gid[sb];                                                // its ids
    for (pi, lid, sid) in sh.assigns {                                          // what each slice called them
      remaps[pi as usize][lid as usize] = map[sid as usize]; } }                // straight to the global id
  drop(shard_to_gid);                                                           // used up
  let code_lt = if g_len <= 256 { KG }                                          // the narrowest type that holds them
    else if g_len <= 32_768 { KH } else { KI };                                 // bytes to 0xff, then shorts, then ints
  let code_val = Column::fill_native(ctx, code_lt, total, |lanes| {             // as many as there are rows
    let base_ptr = lanes.as_ptr() as usize;                                     // the workers cannot borrow L's pointer
    par(ctx, parts.len(), (total as u64).max(1) * 4, |i| {                      // each slice writes its own rows
      let part = &parts[i];                                                     // its ids
      let rm = &remaps[i];                                                      // their translation
      let off = part.dst_off;                                                   // its first row
      unsafe {                                                                  // the slices are apart and within total
        match code_lt {                                                         // one loop for each width
          KG => {                                                               // up to 256 texts
            let o = (base_ptr as *mut u8).add(off);                             // a byte a row
            for (j, &c) in part.codes.iter().enumerate() {                      // the slice's id becomes the global one
              *o.add(j) = rm[c as usize] as u8; } }                             // fits, by g_len
          KH => {                                                               // up to 32,768
            let o = (base_ptr as *mut i16).add(off);                            // a short a row
            for (j, &c) in part.codes.iter().enumerate() {                      // as above, two bytes wide
              *o.add(j) = rm[c as usize] as i16; } }                            // fits, by g_len
          _ => {                                                                // more
            let o = (base_ptr as *mut i32).add(off);                            // an int a row
            for (j, &c) in part.codes.iter().enumerate() {                      // as above, four bytes wide
              *o.add(j) = rm[c as usize] as i32; } } } }                        // fits, by the limit above
      Ok(()) }) })?;                                                            // the vector is L's after the last one
  drop(remaps);                                                                 // free ~550 MiB before publish
  for part in &mut parts { part.codes = Vec::new(); }                           // only the texts are needed now
  trim_heap(total);                                                             // release glibc arenas early
  Ok(Some(DictPlan { parts, buckets, base_id, base_byte, g_len,                 // the texts stay in their arenas
    total_bytes, code_val })) }                                                 // and the rows are L's already
/// Parallel high-cardinality string decode straight into an `l_build` writer.
fn decode_string_writer<'a>(ctx: &'a l::Ctx,                                    // for columns where most texts differ
  set: &Set, ci: usize, slices: &[Slice], base: &BaseSrcs,                      // every row's text becomes a symbol of L
  total: usize, who: &str,                                                      // the vector is as long as the answer
) -> Result<Val<'a>, String> {                                                  // a symbol vector
  if total == 0 { return symbols(ctx, std::iter::empty::<&[u8]>()); }           // nothing to fill
  let col = Column::writer_attr(ctx, total, Attr::None)?;                       // its lanes are filled by L's own writer
  let ends: Vec<OnceLock<Vec<Piece>>> = (0..slices.len())                       // each slice's symbols, handed over at the end
    .map(|_| OnceLock::new()).collect();                                        // a slot for each slice's symbols
  let costs: Vec<u64> = slices.iter().map(|s| (s.rows as u64).max(1) * 64)      // a symbol costs about twice a hash
    .collect();                                                                 // making a symbol is the main cost
  par_claim(ctx, &costs, Ws::default, |ws, si| {                                // a long slice does not come last
    let mut my_pieces = Vec::new();                                             // of this slice
    for_slice_strings(set, ci, &slices[si], base, ws, who,                      // str_buf is used again after each
      |off, buf, sp, _| {                                                       // L copies the text before this returns
        let pcs = col.put_names(off, sp.len(), &|i| {                           // one call to L for all its rows
          let (st, ln) = sp[i];                                                 // the span
          if ln == 0 { b"" } else { &buf[st..st + ln] } })?;                    // the empty one has no place
        my_pieces.extend(pcs);                                                  // kept until all slices are done
        Ok(true) })?;                                                           // all granules of the slice
    let _ = ends[si].set(my_pieces);                                            // kept until every worker is done
    Ok(()) })?;                                                                 // its symbols are not visible yet
  for pcs in ends.into_iter().filter_map(OnceLock::into_inner) {                // after the last thread
    for pc in pcs { unsafe { col.keep(pc); } } }                                // L owns them from here
  col.seal() }                                                                  // now it is a vector
struct SliceStrings { lens: Vec<u32>, bytes: Vec<u8>, dst_off: usize, }         // a slice's texts, end to end
type Told = Option<(std::time::Duration, (u64, u64))>;                          // of a first pass: its time, its bytes and codecs
/// The texts of Wide parts that keep their lengths apart, straight into L: each
/// slice reads its lengths where its offsets go, then its text where they say.
fn try_direct_v1_flat<'a>(ctx: &'a l::Ctx,                                      // None: a slice has another layout
  set: &Set, ci: usize, slices: &[Slice], total: usize, who: &str,              // one column, any number of parts
) -> Result<Option<Val<'a>>, String> {                                          // or an error of the file
  let part = |s: &Slice| match &set.srcs[s.src_idx].kind {                      // the part of a slice that can be read so
    SrcKind::MergeTree(mt) if matches!(mt.kind, PartKind::Wide)                 // a file for each stream
      && matches!(mt.types[ci], ChType::String) && mt.subs[ci].string_v1        // plain text, its lengths kept apart
      && !mt.subs[ci].is_sparse && !mt.subs[ci].names.is_empty()                // every row is in it, and the column is there
      && mt.live[s.g_lo..s.g_hi].iter().all(Option::is_none) => Some(mt),       // no row was taken by a DELETE
    _ => None };                                                                // a Native block has its lengths between the texts
  if !slices.iter().all(|s| part(s).is_some()) { return Ok(None); }             // all of them, or the general way
  let read = |ws: &mut Ws, s: &Slice, stream: usize, dst: &mut [u8]| {          // one stream of a slice, whole
    let mt = part(s).ok_or("a slice changed")?;                                 // it was one above
    let mut r = ws.held.part(mt, s.src_idx, ci, who)?;                          // mostly the files of the last slice
    r.at(stream, s.g_lo, &mut ws.zs)?.read_into(dst, &mut ws.zs)?;              // granules lie end to end
    ws.held.part = Some((s.src_idx, ci, r));                                    // for the next slice
    Ok::<(), String>(()) };                                                     // dst is full
  let sums: Vec<OnceLock<(usize, Told)>> = slices.iter().map(|_| OnceLock::new( // bytes of text in each slice, and what a tracer hears of it
    )).collect();                                                               // set by the first pass
  let mut text = None;                                                          // made inside, when its size is known
  let offs = Column::fill_native(ctx, KJ, total, |lanes| {                      // an offset a row
    let at = lanes.as_ptr() as usize;                                           // each worker writes its own rows
    let rows = |s: &Slice| unsafe { std::slice::from_raw_parts_mut(             // rows of one slice: inside total, and of no other slice
      (at as *mut i64).add(s.dst_off), s.rows) };                               // so no two threads have the same lanes
    let costs: Vec<u64> = slices.iter().map(|s| (s.rows as u64).max(1) * 16)    // unpacked, then summed
      .collect();                                                               // by rows
    par_claim(ctx, &costs, Ws::default, |ws, i| {                               // first the lengths
      let t = crate::probe::start(); ws.zs.seen = (0, 0);                       // for a tracer only
      let to = rows(&slices[i]);                                                // the offsets' place holds them
      read(ws, &slices[i], 0, unsafe { std::slice::from_raw_parts_mut(          // eight bytes each, as in the file
        to.as_mut_ptr().cast(), to.len() * 8) })?;                              // the same lanes as bytes
      let mut sum = 0i64;                                                       // where the next text of this slice starts
      for x in to {                                                             // a length becomes a start
        let n = std::mem::replace(x, sum);                                      // the length
        sum = sum.checked_add(n).filter(|_| n >= 0)                             // sizes are from the file
          .ok_or_else(|| format!("{who}: string sizes"))?; }                    // before room is made by them
      let _ = sums[i].set((sum as usize, t.map(|t| (t.elapsed(), ws.zs.seen))));// for the second pass
      Ok(()) })?;                                                               // every slice knows its size
    let mut starts = Vec::with_capacity(slices.len());                          // where the text of each slice goes
    let mut size = 0usize;                                                      // of all texts
    for n in &sums {                                                            // in the order of the rows
      starts.push(size);                                                        // after the slice before
      size = size.checked_add(n.get().ok_or("a slice was not read")?.0)         // the first pass set them all
        .ok_or_else(|| format!("{who}: string sizes"))?; }                      // damaged sizes add up to anything
    let costs: Vec<u64> = sums.iter().map(|n| n.get().map_or(0, |n| n.0) as u64 // by bytes now
      + 1).collect();                                                           // an empty slice is a task too
    text = Some(ctx.fill::<Char, _>(size, Attr::None, |lanes| {                 // then the text, one vector for all
      let to = lanes.as_mut_ptr() as usize;                                     // each worker writes its own bytes
      par_claim(ctx, &costs, Ws::default, |ws, i| {                             // the longest first
        let t = crate::probe::start(); ws.zs.seen = (0, 0);                     // the second half of the same slice
        for x in rows(&slices[i]) { *x += starts[i] as i64; }                   // from the slice's start to the vector's
        read(ws, &slices[i], 1, unsafe { std::slice::from_raw_parts_mut(        // its bytes, as many as were added up
          (to as *mut u8).add(starts[i]), costs[i] as usize - 1) })?;           // from its start to the next one's: inside size
        if let (Some(t), Some((_, Some((ns, a))))) = (t, sums[i].get()) {       // both halves were watched
          told(*ns + t.elapsed(), set, ci, &slices[i],                          // one report for the slice
            (a.0 + ws.zs.seen.0, a.1 | ws.zs.seen.1)); }                        // with the blocks of its two streams
        Ok(())                                                                  // ready for another
      }).map_err(|e| l::Error::new(l::Status::ENGINE, e))                       // L knows it by its status
    }).ctx(who)?);                                                              // the vector, or why there is none
    Ok(()) })?;                                                                 // offsets and text are ready together
  let text = text.ok_or("no text was made")?;                                   // fill ran, or its error ended this call
  Ok(Some(list(ctx, &[offs, text])?)) }                                         // no copy beside the unpacking
/// Parallel raw string decode into L `(offs_KJ; flat_KC)` (zero sym interning).
fn decode_string_flat<'a>(ctx: &'a l::Ctx,                                      // for the option `strings`
  set: &Set, ci: usize, slices: &[Slice],                                       // offsets and bytes, no symbols
  base: &BaseSrcs, total: usize, who: &str,                                     // two vectors, whatever the texts are
) -> Result<Val<'a>, String> {                                                  // offsets and one long text
  if total == 0 {                                                               // nothing to read
    let offs = ctx.array::<i64>(&[], Attr::None).ctx(who)?;                     // no offsets
    let chars = ctx.array::<Char>(&[], Attr::None).ctx(who)?;                   // no text
    return list(ctx, &[offs, chars]); }                                         // the same form as with rows
  if let Some(v) = try_direct_v1_flat(ctx, set, ci, slices, total, who)? {      // the short way, if the layout allows
    return Ok(v); }                                                             // that was the whole column
  let out: Vec<OnceLock<SliceStrings>> = (0..slices.len())                      // each slice's texts
    .map(|_| OnceLock::new()).collect();                                        // a slot for each slice's text
  let costs: Vec<u64> = slices.iter().map(|s| (s.rows as u64).max(1) * 32)      // a copy for each text
    .collect();                                                                 // rows, weighed by the copy
  par_claim(ctx, &costs, Ws::default, |ws, si| {                                // as elsewhere: the longest first
    let sl = &slices[si];                                                       // the rows of this task
    let mut lens = Vec::new();                                                  // a length a row
    room(&mut lens, sl.rows)?;                                                  // rows is only what the file says
    let mut bytes = Vec::with_capacity(sl.rows.min(8192) * 8);                  // lean initial arena
    for_slice_strings(set, ci, sl, base, ws, who,                               // its texts are copied out at once
      |_, buf, sp, _| {                                                         // row numbers follow from the order
        for &(st, ln) in sp {                                                   // the empty ones too: they need an offset
          lens.push(ln as u32);                                                 // a block has fewer than 4 GB
          if ln > 0 { bytes.extend_from_slice(&buf[st..st + ln]); } }           // end to end with the one before
        Ok(true) })?;                                                           // no granule is skipped
    let _ = out[si].set(SliceStrings { lens, bytes, dst_off: sl.dst_off });     // joined below, when all sizes are known
    Ok(()) })?;                                                                 // only its own memory was written
  let parts: Vec<SliceStrings> = out.into_iter()                                // in the order of the slices
    .filter_map(OnceLock::into_inner).collect();                                // in the same order as the slices
  let mut byte_offs = Vec::with_capacity(parts.len());                          // where each slice's text starts
  let mut total_bytes = 0usize;                                                 // of all
  for part in &parts {                                                          // slice by slice
    byte_offs.push(total_bytes);                                                // its start
    total_bytes += part.bytes.len(); }                                          // the next one's
  let offs_val = Column::fill_native(ctx, KJ, total, |lanes| {                  // one offset a row
    let base_ptr = lanes.as_ptr() as usize;                                     // each worker writes its own range of offsets
    par(ctx, parts.len(), (total as u64).max(1) * 8, |i| {                      // each slice writes its own rows
      let part = &parts[i];                                                     // its lengths
      let mut cur = byte_offs[i] as i64;                                        // its first text's start
      unsafe {                                                                  // the slices are apart and within total
        let dst = (base_ptr as *mut i64).add(part.dst_off);                     // its lanes
        for (j, &ln) in part.lens.iter().enumerate() {                          // a running sum
          *dst.add(j) = cur;                                                    // where it starts
          cur += ln as i64; } }                                                 // the next one's
      Ok(()) }) })?;                                                            // offsets are ready, bytes are next
  let chars_val = ctx.fill::<Char, _>(total_bytes, Attr::None, |lanes| {        // the bytes
    let base_ptr = lanes.as_mut_ptr() as usize;                                 // each worker copies one part
    par(ctx, parts.len(), (total_bytes as u64).max(1) * 2, |i| {                // each slice copies its own text
      let part = &parts[i];                                                     // the text of one slice
      if !part.bytes.is_empty() {                                               // there can be none
        unsafe {                                                                // the slices are apart and within total_bytes
          std::ptr::copy_nonoverlapping(part.bytes.as_ptr(),                    // one copy
            (base_ptr as *mut u8).add(byte_offs[i]),                            // to its place
            part.bytes.len()); } }                                              // as long as was counted
      Ok(())                                                                    // the whole text is in L's vector
    }).map_err(|e| l::Error::new(l::Status::ENGINE, e))                         // L knows it by its status
  }).ctx(who)?;                                                                 // the vector goes with the error
  list(ctx, &[offs_val, chars_val]) }                                           // offsets and text
// ── Top-level parallel read over one or more granule/block ranges ───────────
/// Say which column holds a name that no symbol can be, and what to do.
fn named(e: String, who: &str, col: &str) -> String {                           // e: any error of the column
  if !e.contains("invalid symbol bytes") { return e; }                          // L's words for a zero byte in a name
  format!("{who}: column {col}: a symbol cannot hold a zero byte: {}",          // the column is fine as text
    "read the column with the option `strings") }                               // which gives each row as it is stored
/// Read columns `sel` of the granules `ranges` into L: a table, or a
/// dictionary when a column is text or codes.
pub fn read_ranges<'a>(ctx: &'a l::Ctx, set: &Set, sel: &Sel,                   // set: the sources
  ranges: &[(usize, usize)], opts: &RdOpts, who: &str,                          // ranges: (first, past the last), over all sources
) -> Result<Val<'a>, String> {                                                  // all columns, or the first error
  let r = filter::narrow(ctx, set, sel, ranges, &opts.conds, who)               // the option `where` first
    .and_then(|few|                                                             // a set with fewer rows
    read_all(ctx, few.as_ref().unwrap_or(set), sel, ranges, opts, who));        // then the work
  for s in &set.srcs {                                                          // also after an error
    if let SrcKind::MergeTree(mt) = &s.kind { mt.forget_dicts(); } }            // the sources stay cached, these need not
  set.same(who)?; r }                                                           // first: the bytes of another part can fail in any way
fn read_all<'a>(ctx: &'a l::Ctx,                                                // everything but the freeing of dictionaries
  set: &Set, sel: &Sel, ranges: &[(usize, usize)], opts: &RdOpts, who: &str,    // what select found, and where
) -> Result<Val<'a>, String> {                                                  // a table, or a dictionary when a column is no vector
  let (slices, total) = build_slices(set, ranges);                              // pieces of work, and rows
  if total > i32::MAX as usize { return Err(format!("{who}: >2^31 rows")); }    // L's own limit for these columns
  let nc = sel.out.len();                                                       // columns
  let base = BaseSrcs::open(set, &slices, who)?;                                // files that are unpacked as a whole
  let mut returns_dict = opts.codes;                                            // pairs do not go into a table
  let thread_err = |e: &l::Error| e.status == l::Status::THREAD;                // L refuses a second handle on some threads
  let need_host = total > 0 && (opts.zip                                        // to seal, or to index a dictionary
    || (!opts.codes && sel.lts.iter().any(|&t| t == KS)));                      // to pack columns, or to index a dictionary
  let mut host = if need_host {                                                 // without codes, symbols are gathered by L
    match ctx.open(Open::Host) {                                                // a handle on this L itself
      Ok(c) => Some(c),                                                         // there it is
      Err(e) if !opts.zip && thread_err(&e) => None,                            // without it symbols are made one by one
      Err(e) => return Err(format!("{who}: {e}")), }                            // packing cannot do without
  } else { None };                                                              // not needed
  let seal_fn = if opts.zip && total > 0 {                                      // the option `zip`
    Some(host.as_mut().unwrap().eval("{-18!x}").ctx(who)?)                      // packs one vector as L does
  } else { None };                                                              // not wanted
  let gather_fn = if !opts.codes && total > 0                                   // makes a column from a dictionary and its rows
    && sel.lts.iter().any(|&t| t == KS) {                                       // only for symbols
    if let Some(ref mut c) = host {                                             // if there is a handle
      match c.eval("{x y}") {                                                   // one index in L itself
        Ok(f) => Some(f),                                                       // there it is
        Err(e) if thread_err(&e) => None,                                       // symbols are made one by one
        Err(e) => return Err(format!("{who}: {e}")), }                          // anything else is an error
    } else { None }                                                             // no handle
  } else { None };                                                              // no symbols
  let fixed_pos: Vec<usize> = (0..nc).filter(|&p| sel.lts[p] != KS).collect();  // the columns without text
  let mut col_vals: Vec<Option<Val<'a>>> = (0..nc).map(|_| None).collect();     // by place in the answer
  if total == 0 {                                                               // a range without rows, or a table without
    for p in 0..nc {                                                            // the same types as with rows
      let ci = sel.out[p];                                                      // which file column stands here
      if sel.lts[p] == KS && opts.strings.wants_col(&set.names[ci]) {           // text that stays text
        let offs = ctx.array::<i64>(&[], Attr::None).ctx(who)?;                 // no offsets
        let chars = ctx.array::<Char>(&[], Attr::None).ctx(who)?;               // no bytes
        if opts.codes {                                                         // and rows
          let codes = ctx.array::<i32>(&[], Attr::None).ctx(who)?;              // none
          col_vals[p] = Some(list(ctx, &[offs, chars, codes])?);                // three parts
        } else {                                                                // as without the option
          col_vals[p] = Some(list(ctx, &[offs, chars])?); }                     // two parts
        returns_dict = true;                                                    // lists are no columns
      } else {                                                                  // a vector
        let c = Column::new(sel.lts[p], 0);                                     // without lanes
        col_vals[p] = Some(unsafe { c.publish(ctx) }?); } }                     // of its type
  } else {                                                                      // something to read
    // 1. Fixed-width columns: 1 at a time with immediate `-18!` when zip.
    let chunk_w = if seal_fn.is_some() { 1 } else { 4 };                        // one by one, so that a column is packed before the next is read
    for grp in fixed_pos.chunks(chunk_w) {                                      // up to four columns in one go
      let mut cols: Vec<Column<'_>> = grp.iter()                                // their lanes
        .map(|&p| Column::native(sel.lts[p], total)).collect();                 // L's, for each type that allows it
      let mut vals: Vec<Option<Val<'a>>> = (0..grp.len()).map(|_| None)         // what they become
        .collect();                                                             // set when L has made each vector
      with_native_cols(ctx, 0, &mut cols, &mut vals, &|live| {                  // the lanes are L's while this runs
        let nt = grp.len() * slices.len();                                      // a task for each column and slice
        let mut costs = Vec::with_capacity(nt);                                 // its costs
        for &p in grp {                                                         // column by column
          let w = width(sel.lts[p]) as u64;                                     // its bytes a row
          for s in &slices { costs.push((s.rows as u64).max(1) * w * 4); } }    // by what is written
        par_claim(ctx, &costs, Ws::default, |ws, tid| {                         // a task is one column of one slice
          let (gi, si) = (tid / slices.len(), tid % slices.len());              // the task's column and slice
          let p = grp[gi];                                                      // its place in the answer
          let ci = sel.out[p];                                                  // the file's number for it
          let sl = &slices[si];                                                 // the rows
          let src = &set.srcs[sl.src_idx];                                      // the file or part
          let t = crate::probe::start(); ws.zs.seen = (0, 0);                   // the time, for a tracer only
          let done = unsafe {                                                   // no two tasks share a lane
            match &src.kind {                                                   // by format
              SrcKind::MergeTree(mt) => decode_mt_fixed(mt, ci,                 // stored by stream, with marks
                sl, &live[gi], ws, who),                                        // only this slice's rows are written
              SrcKind::Native(ni) => {                                          // a file
                let b = ws.held.file(&base, ni, sl.src_idx, who)?;              // opened here, or unpacked already
                decode_native_fixed(ni, ci, sl, &b, &live[gi], ws, who) } } };  // its blocks
          done?;                                                                // only a task that is done
          if let Some(t) = t { told(t.elapsed(), set, ci, sl, ws.zs.seen); }    // a tracer hears of it now
          Ok(()) })                                                             // ready for another
      })?;                                                                      // an error in one ends all
      for (gi, v) in vals.into_iter().enumerate() {                             // in their order
        let mut v = v.expect("decoded fixed column");                           // set by with_native_cols
        if let (Some(ref mut c), Some(ref f)) = (&mut host, &seal_fn) {         // the option `zip`
          if v.as_ref().info().ctx(who)?.flags & l::sys::L_STORED == 0 {        // not one that is packed already
            v = c.call(Target::Handle(f.as_ref()), &[v.as_ref()]).ctx(who)?; } }// the packed one takes its place
        col_vals[grp[gi]] = Some(v); } }                                        // where it was asked for
    // 2. String/symbol columns: per-column FDs, flat-arena dict or writer.
    for p in 0..nc {                                                            // the text, one column each time
      if sel.lts[p] != KS { continue; }                                         // done above
      let ci = sel.out[p];                                                      // the text column that comes now
      let name = &set.names[ci];                                                // for an error
      if opts.strings.wants_col(&set.names[ci]) {                               // the option names it
        if opts.codes {                                                         // wanted as places in a dictionary
          if let Some(plan) = decode_string_dict(ctx, set, ci,                  // worth it?
            &slices, &base, total, true, who)? {                                // None: too many distinct
            col_vals[p] = Some(plan.into_flat(ctx, who)?);                      // offsets, bytes, rows
            returns_dict = true;                                                // three vectors in a list
            continue; } }                                                       // the next column
        let v = decode_string_flat(ctx, set, ci, &slices,                       // or as it is
          &base, total, who)?;                                                  // offsets and characters
        col_vals[p] = Some(v);                                                  // offsets and bytes
        returns_dict = true;                                                    // two vectors in a list
        continue; }                                                             // the next column
      let try_dict = (opts.codes || gather_fn.is_some())                        // can the result be used, and is it worth it?
        && sample_should_dict(set, ci, &slices, &base,                          // few enough distinct
          total, who);                                                          // a guess from a few granules
      let mut done = false;                                                     // the dictionary can still grow too large
      if try_dict {                                                             // worth a try
        if let Some(plan) = decode_string_dict(ctx, set, ci, &slices,           // None: too many different texts
          &base, total, false, who)? {                                          // None: too many distinct
          let (d_val, code_v) = plan.into_symbols(ctx)                          // L learns each name once
            .map_err(|e| named(e, who, name))?;                                 // a name that L cannot hold
          if opts.codes {                                                       // the caller indexes
            col_vals[p] = Some(list(ctx, &[d_val, code_v])?);                   // the pair itself
            done = true;                                                        // no second read
          } else if let (Some(ref mut c), Some(ref f)) =                        // or a plain vector
            (&mut host, &gather_fn) {                                           // by the handle on L
            let g_val = c.call(Target::Handle(f.as_ref()),                      // one index over all rows
              &[d_val.as_ref(), code_v.as_ref()]).ctx(who)?;                    // the dictionary and the rows
            col_vals[p] = Some(g_val);                                          // a symbol vector
            done = true; } } }                                                  // no second read
      if !done {                                                                // without a dictionary
        if matches!(opts.strings, StrMode::AllHighCard) {                       // the option that leaves such columns as text
          let v = decode_string_flat(ctx, set, ci, &slices,                     // not made into symbols
            &base, total, who)?;                                                // offsets and characters
          col_vals[p] = Some(v);                                                // offsets and bytes
          returns_dict = true;                                                  // as with the option for this column
        } else {                                                                // one symbol for each row
          let v = decode_string_writer(ctx, set, ci, &slices, &base,            // made in parallel
            total, who)                                                         // the column is known here
            .map_err(|e| named(e, who, name))?;                                 // a symbol per row
          col_vals[p] = Some(v); } } } }                                        // a vector
  trim_heap(total);                                                             // give the workers' free pages back
  let columns: Vec<Val<'a>> = col_vals.into_iter()                              // in the order that was asked for
    .map(|v| v.expect("decoded column")).collect();                             // one branch above has set each
  let names = sel.out.iter().map(|&c| set.names[c].as_bytes());                 // as in the table
  if returns_dict {                                                             // not all of them are vectors
    let keys = symbols(ctx, names)?;                                            // the same names
    let values = list(ctx, &columns)?;                                          // the columns, or their parts
    ctx.dict(keys.as_ref(), values.as_ref()).ctx(who)                           // names to columns
  } else {                                                                      // all are vectors
    let fields: Vec<_> = names.zip(columns.iter().map(Val::as_ref)).collect();  // name and vector
    ctx.table(&fields, 0).ctx(who) } }                                          // as many rows as they have
fn with_native_cols<'col, 'ctx>(ctx: &'ctx l::Ctx,                              // makes each vector, then fills all of them together
  first: usize, cols: &mut [Column<'col>], values: &mut [Option<Val<'ctx>>],    // the first one to make, and all of them
  decode: &impl Fn(&[Column<'col>]) -> Result<(), String>,                      // what fills them, once their lanes are there
) -> Result<(), String> {                                                       // each call to L lends its lanes only while it runs
  for p in first..cols.len() {                                                  // so the calls lie inside each other
    if values[p].is_some() { continue; }                                        // made already
    let Some(ty) = cols[p].native_type() else { continue; };                    // a type that is filled otherwise
    let rows = cols[p].rows();                                                  // its length
    let value = Column::fill_native(ctx, ty, rows, |lanes: NonNull<u8>| {       // inside this call its lanes are valid
      cols[p].set_native(Some(lanes));                                          // the column writes to them
      let res = with_native_cols(ctx, p + 1, cols, values, decode);             // the next one, or the decoder
      cols[p].set_native(None);                                                 // no pointer outlives the call
      res })?;                                                                  // an error drops the vector
    values[p] = Some(value);                                                    // it is filled
    return Ok(()); }                                                            // the inner calls have made the rest
  decode(cols) }                                                                // all lanes are there
#[cfg(test)]                                                                    // what does not need L
pub(crate) mod tests {                                                          // one_part is used by mergetree.rs, too
  /// L has this one; a test runs without L and never gives a vector up.
  #[no_mangle]                                                                  // the library asks for it by this name
  extern "C" fn l_abort(_: *mut *mut l::sys::l_writer) -> l::sys::l_status {    // as the SDK declares it
    unreachable!() }                                                            // a test that comes here is wrong
  use super::*;                                                                 // the decoder of fixed columns
  use std::path::PathBuf;                                                       // where the parts are
  /// Part `i` of a new table: one row of `a Int64`, 100 + i, in a Wide part.
  pub fn write_part(tbl: &std::path::Path, i: usize) {                          // as a server writes it
    let d = tbl.join(format!("all_{i}_{i}_0"));                                 // a part of one block
    std::fs::create_dir_all(&d).unwrap();                                       // and the table, for the first
    let put = |n: &str, b: &[u8]| std::fs::write(d.join(n), b).unwrap();        // a file in it
    put("columns.txt", b"columns format version: 1\n1 columns:\n`a` Int64\n");  // its schema
    put("count.txt", b"1");                                                     // one row for each part
    put("a.bin", &encode_ch_block(&(100 + i as i64).to_le_bytes(),              // its value
      METHOD_LZ4, 1).unwrap());                                                 // in one block
    put("a.mrk2", &[0u64, 0, 1].map(u64::to_le_bytes).concat()); }              // one granule of one row, at the start
  /// A new table of one part: the part's directory, and the part as read.
  pub fn one_part(name: &str, i: usize) -> (PathBuf, Arc<MtPart>) {             // the caller deletes the table
    let t = std::env::temp_dir().join(format!("ch_{name}_{}",                   // named after the test
      std::process::id()));                                                     // and this process
    write_part(&t, i);                                                          // its only part
    let d = t.join(format!("all_{i}_{i}_0"));                                   // where it is
    let mt = open_part(&d, None, "w").unwrap();                                 // without DDL
    (d, Arc::new(mt)) }                                                         // both
  #[test]                                                                       // the test starts itself again under a low limit
  fn a_table_of_many_parts_needs_few_descriptors() {                            // in a process of its own, with a low limit
    let me = std::env::current_exe().unwrap();                                  // this test binary
    let out = std::process::Command::new("sh").arg("-c").arg(                   // sh can set the limit
      concat!("ulimit -n 64; exec \"$0\" --exact --ignored --nocapture ",       // for that process alone
        "read::tests::three_hundred_parts")).arg(me).output().unwrap();         // the test below
    let say = String::from_utf8_lossy(&out.stdout);                             // what it printed
    assert!(out.status.success() && say.contains("1 passed"), "{say}"); }       // it ran, and passed
  #[test]                                                                       // one test in two parts
  #[ignore = "run by a_table_of_many_parts_needs_few_descriptors"]              // it says nothing without the limit
  fn three_hundred_parts() {                                                    // five times as many as files may be open
    let t = std::env::temp_dir().join(format!("ch_many_{}",                     // a table
      std::process::id()));                                                     // of this process
    for i in 0..300 { write_part(&t, i); }                                      // 300 parts
    let files = [(String::new(), t.to_str().unwrap().to_owned())];              // named by its directory
    let set = crate::meta::open(&files, "w").unwrap();                          // closes what it opens
    let (slices, n) = build_slices(&set, &[(0, set.n_rg())]);                   // a slice for each part
    assert_eq!((slices.len(), n), (300, 300));                                  // a slice for each part
    let (col, mut ws) = (Column::new(KJ, n), Ws::default());                    // one worker
    for sl in &slices {                                                         // as par_claim gives them out
      let SrcKind::MergeTree(mt) = &set.srcs[sl.src_idx].kind else {            // written as one just above
        panic!("not a part") };                                                 // which it is
      unsafe { decode_mt_fixed(mt, 0, sl, &col, &mut ws, "w").unwrap(); } }     // SAFETY: one thread, rows of col
    let got = unsafe { std::slice::from_raw_parts(v_j(&col), n) };              // SAFETY: every row was written
    assert!(got.iter().copied().eq(100..400));                                  // in the order of the blocks
    std::fs::remove_dir_all(&t).unwrap(); }                                     // the table made above
  #[test]                                                                       // a symbol ends at the first one, so it is refused
  fn a_zero_byte_names_the_column() {                                           // L's own text names nothing
    let e = named("invalid symbol bytes".into(), "ch_read", "c");               // as L says it
    assert!(e.starts_with("ch_read: column c: ") && e.contains("`strings"));    // where, and what to do
    assert_eq!(named("wsfull".into(), "ch_read", "c"), "wsfull"); } }           // other errors keep their end
