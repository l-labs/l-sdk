//! native — ClickHouse `FORMAT Native` reader (uncompressed, LZ4/ZSTD frame,
//! and ClickHouse CompressedWriteBuffer-framed `.native` files).
//!
//! Indexes the exact place of every block's columns, `(block, col) ->
//! (off, len)`, so a read goes straight to the columns it wants, by `pread` or
//! from the unpacked bytes, on all of L's workers, and passes the others by.
use crate::codec::*;                                                            // strings and lengths
use crate::pool::Lock;                                                          // guards the unpacked files
use crate::types::*;                                                            // to know how long a column is
use crate::Ctx;                                                                 // names the call in an error
use std::borrow::Cow;                                                           // the cursor's window: owned or not
use std::fs::File;                                                              // read by position, so workers can share it
use std::os::unix::fs::FileExt;                                                 // pread
use std::sync::{Arc, Weak};                                                     // who holds the unpacked bytes
#[derive(Clone, Debug)]                                                         // small beside the data
pub struct NativeBlock {                                                        // one block of the file
  pub rows: i64,                                                                // every column has as many
  pub col_off: Vec<u64>,                                                        // byte offset of col data in stream
  pub col_len: Vec<u64>, }                                                      // byte length of col data in stream
pub enum NativeBacking {                                                        // where the bytes behind the offsets are
  File(String, (u64, u64)),                                                     // path, and (inode, bytes) when it was indexed
  Packed { path: String, len: usize, mem: Lock<Weak<Vec<u8>>> }, }              // unpacked, by whoever needs them first
/// Unpacked files, last used first, so that a table read window by window
/// unpacks each file once. More bytes than UNPACKED_MAX and the oldest go; the
/// newest always stays. A reader keeps its own file alive through `mem`.
static UNPACKED: Lock<Vec<Arc<Vec<u8>>>> = Lock::new(Vec::new());               // nothing else holds them between two calls
pub const UNPACKED_MAX: usize = 1 << if cfg!(test) { 20 } else { 30 };          // `turns` deals the granules by it too
fn keep(raw: &Arc<Vec<u8>>) {                                                   // make it the newest
  UNPACKED.with(true, |c| {                                                     // short: nothing is unpacked in here
    c.retain(|r| !Arc::ptr_eq(r, raw));                                         // once
    c.insert(0, raw.clone());                                                   // in front
    let mut sum = 0;                                                            // bytes so far
    let n = c.iter().take_while(|r| { sum += r.len();                           // from the newest
      sum <= UNPACKED_MAX }).count();                                           // as many as fit
    c.truncate(n.max(1)); }); }                                                 // the oldest go
/// Forget every unpacked file; one that is being read goes with its reader.
pub fn forget() { UNPACKED.with(true, Vec::clear); }                            // .ch.clear[]
/// Is this still the file that was indexed?  (inode, bytes)
fn file_id(m: &std::fs::Metadata) -> (u64, u64) {                               // of the open file, whatever its path is now
  (std::os::unix::fs::MetadataExt::ino(m), m.len()) }                           // a file put in its place has another inode
/// The bytes of a packed file, or as they are when it is not packed.
fn unpack(path: &str) -> Result<Vec<u8>, String> {                              // all of it at once
  let b = crate::stat::read(path).map_err(io_text)?;                            // the packed bytes
  Ok(maybe_decompress_outer(&b)?.unwrap_or(b)) }                                // by its first bytes
/// The blocks of one file, open for reading.
#[derive(Clone)]                                                                // a clone shares the descriptor or the bytes
pub enum Body { File(Arc<File>), Mem(Arc<Vec<u8>>) }                            // on disk, or unpacked
impl Body {                                                                     // one per source of a read
  pub fn open(ni: &Arc<NativeIndex>, who: &str) -> Result<Self, String> {       // called once for every read that needs it
    let (p, n, mem) = match &ni.backing {                                       // by kind
      NativeBacking::File(p, id) => {                                           // each worker opens it for itself
        let (f, m) = crate::stat::open(p).ctx(&format!("{who}: {p}"))?;         // it may be gone by now
        if file_id(&m) != *id {                                                 // or another file has its name
          return Err(format!("{who}: {p}: changed while it was read")); }       // the offsets would be those of the old one
        return Ok(Self::File(Arc::new(f))); }                                   // the file that was indexed
      NativeBacking::Packed { path, len, mem } => (path, *len, mem), };         // unpacked before, maybe dropped since
    let raw = mem.with(true, |w| {                                              // the others wait for this file only
      if let Some(m) = w.upgrade() { return Ok(m); }                            // kept, or in use by another reader
      let m = Arc::new(unpack(p)?);                                             // the first one in unpacks it
      if m.len() != n { return Err("changed".into()); }                         // the offsets are of another file
      *w = Arc::downgrade(&m);                                                  // for those who wait
      Ok(m)                                                                     // shared from here on
    }).expect("waits").map_err(|e: String| format!("{who}: {p}: {e}"))?;        // the lock waits, so there is an answer
    keep(&raw);                                                                 // the last one used
    Ok(Self::Mem(raw)) }                                                        // bytes in memory
  /// `n` bytes at `at`: a slice of the unpacked file, or read into `buf`.
  pub fn get<'a>(&'a self, at: u64, n: usize, buf: &'a mut Vec<u8>,             // buf: the worker's own
    who: &str) -> Result<&'a [u8], String> {                                    // valid until its next use
    match self {                                                                // by kind
      Self::Mem(m) => Ok(&m[at as usize..at as usize + n]),                     // nothing to copy
      Self::File(f) => {                                                        // one pread
        buf.resize(n, 0);                                                       // to the block's size
        f.read_exact_at(buf, at)                                                // shorter than the index says: an error
          .map_err(|e| format!("{who}: pread: {e}"))?;                          // from the system
        Ok(buf) } } } }                                                         // all n bytes
pub struct NativeIndex {                                                        // where everything is in one file
  pub cols: Vec<String>,                                                        // from the first block
  pub types: Vec<ChType>,                                                       // one for each name
  pub blocks: Vec<NativeBlock>,                                                 // at least one
  pub rg_rows: Vec<i64>,                                                        // rows of each block, a row group to L
  pub backing: NativeBacking, }                                                 // the file, or its unpacked bytes
/// One forward cursor over a Native file: a rolling `pread` window on an
/// uncompressed file, or the whole of a file that was unpacked in memory.  The
/// window is one page after a jump over a column, as only the next header is
/// wanted, and grows to 256 KiB while the bytes are read in order.
struct PreadCur<'a> {                                                           // the only reader of the format
  file: Option<&'a File>,                                                       // None: buf already holds every byte
  len: u64,                                                                     // bytes in the file, or in memory
  pos: u64,                                                                     // the next byte to read
  buf: Cow<'a, [u8]>,                                                           // the window, owned only when it rolls
  b_off: u64,                                                                   // where the window starts in the file
  b_len: usize,                                                                 // bytes of it that are filled
  step: usize, }                                                                // how much the next read asks for
impl<'a> PreadCur<'a> {                                                         // reads move pos and never go back
  const CAP: usize = 256 << 10;                                                 // the largest window, for texts one after another
  const JUMP: usize = 4096;                                                     // the smallest: a page of the system's cache
  fn new(file: &'a File, len: u64) -> Self {                                    // a file on disk
    Self { file: Some(file), len, pos: 0, b_off: 0, b_len: 0, step: 1024,       // nothing is read yet; the first read asks for a page
      buf: Cow::Owned(vec![0u8; Self::CAP]) } }                                 // one buffer for the whole file
  fn over(buf: &'a [u8]) -> Self {                                              // a file unpacked in memory
    Self { file: None, len: buf.len() as u64, pos: 0, b_off: 0, step: 0,        // the window is the whole file
      b_len: buf.len(), buf: Cow::Borrowed(buf) } }                             // so it never rolls
  fn left(&self) -> u64 { self.len.saturating_sub(self.pos) }                   // what a count in the file may ask for
  fn ensure(&mut self, need: usize, who: &str) -> Result<usize, String> {       // need bytes at pos, and where in the window they are
    if self.pos >= self.b_off {                                                 // pos can be inside it
      let rel = (self.pos - self.b_off) as usize;                               // how far
      if rel + need <= self.b_len { return Ok(rel); } }                         // all of them are there: no read
    let avail = self.left() as usize;                                           // what the file still holds
    if avail < need { return Err(format!("{who}: unexpected eof")); }           // the file is shorter than it says
    let gap = self.pos.saturating_sub(self.b_off + self.b_len as u64);          // bytes passed over since the last read
    self.step = if gap > self.step as u64 { Self::JUMP }                        // over a column: a header comes next
      else { (self.step * 4).min(Self::CAP) };                                  // in order: ever more at a time
    let want = avail.min(self.step.max(need));                                  // never less than what was asked for
    let Some(file) = self.file else {                                           // in memory the first test above was enough
      return Err(format!("{who}: unexpected eof")); };                          // so this is past the end
    let buf = self.buf.to_mut();                                                // owned already, so nothing is copied
    let mut done = 0usize;                                                      // a read can give less than asked
    while done < want {                                                         // so ask until it is full
      let n = file.read_at(&mut buf[done..want],                                // a read may return less than was asked
        self.pos + done as u64).map_err(|e| format!("{who}: pread: {e}"))?;     // behind what came
      if n == 0 { return Err(format!("{who}: short pread")); }                  // the file was cut meanwhile
      done += n; }                                                              // bytes in the window
    self.b_off = self.pos;                                                      // it starts here now
    self.b_len = done;                                                          // and is this long
    Ok(0) }                                                                     // the first of them
  #[inline(always)]                                                             // most columns are passed over like this
  fn skip(&mut self, n: u64, who: &str) -> Result<(), String> {                 // zero-I/O offset advance
    let end = self.pos.checked_add(n)                                           // a damaged length
      .ok_or_else(|| format!("{who}: offset overflow"))?;                       // is no way round the end
    if end > self.len { return Err(format!("{who}: unexpected eof")); }         // cut inside the column
    self.pos = end;                                                             // nothing is read
    Ok(()) }                                                                    // the next call reads from there
  #[inline(always)]                                                             // one byte, mostly from the window
  fn read_u8(&mut self, who: &str) -> Result<u8, String> {                      // a null map's length, or a flag
    let rel = self.ensure(1, who)?;                                             // at least one
    let b = self.buf[rel];                                                      // it
    self.pos += 1;                                                              // one further
    Ok(b) }                                                                     // as a number
  #[inline(always)]                                                             // one for each string of a column
  fn read_varuint(&mut self, who: &str) -> Result<u64, String> {                // short ones without a call
    if self.pos >= self.b_off {                                                 // fast path inside buffer
      let rel = (self.pos - self.b_off) as usize;                               // inside the window
      if rel < self.b_len {                                                     // one byte is there
        let b0 = self.buf[rel];                                                 // the usual one: below 128
        if b0 < 0x80 { self.pos += 1; return Ok(b0 as u64); } } }               // 1-byte varuint fast path
    varuint(|| self.read_u8(who)).ctx(who) }                                    // the general way
  fn read_u64_le(&mut self, who: &str) -> Result<u64, String> {                 // an offset or a count
    let rel = self.ensure(8, who)?;                                             // all eight
    let v = u64::from_le_bytes(self.buf[rel..rel + 8].try_into().unwrap());     // little endian
    self.pos += 8;                                                              // past it
    Ok(v) }                                                                     // as a number
  fn read_str_vec(&mut self, out: &mut Vec<u8>, who: &str)                      // a name; out is used again
    -> Result<(), String> {                                                     // or cut inside it
    let ln = self.read_varuint(who)? as usize;                                  // its length
    if self.pos.checked_add(ln as u64).is_none_or(|e| e > self.len) {           // past the end of the file
      return Err(format!("{who}: short string")); }                             // before any memory is asked for
    out.resize(ln, 0);                                                          // not more than the file has
    if ln == 0 { return Ok(()); }                                               // nothing to read
    if ln <= Self::CAP || self.file.is_none() {                                 // in the window, or in memory
      let rel = self.ensure(ln, who)?;                                          // from the window
      out.copy_from_slice(&self.buf[rel..rel + ln]);                            // a copy
    } else {                                                                    // longer than the window
      self.file.unwrap().read_exact_at(out, self.pos)                           // longer than the window: straight into out
        .map_err(|e| format!("{who}: pread: {e}"))?; }                          // the file was cut meanwhile, or the disk failed
    self.pos += ln as u64;                                                      // past it
    Ok(()) } }                                                                  // in out
/// A type L has no column for, taken apart: its name and the types in it.
/// A named element of a tuple is `name type`.
fn split_type(s: &str) -> (&str, Vec<ChType>) {                                 // no brackets: no types
  let Some((name, rest)) = s.split_once('(') else { return (s, vec![]); };      // a plain name
  let rest = rest.strip_suffix(')').unwrap_or(rest);                            // what the brackets hold
  (name, split_top(rest, b',').into_iter().map(|e|                              // a type each
    ChType::parse(split_top(e, b' ').last().unwrap_or(&e))).collect()) }        // without the element's name
/// One level further into a type.  A damaged file can nest a million of them,
/// and each takes some of the stack; no table has a hundred.
fn deeper(deep: u8, who: &str) -> Result<u8, String> {                          // deep: the levels so far
  if deep < 100 { Ok(deep + 1) } else {                                         // far below what a worker's stack can hold
    Err(format!("{who}: a type nested more than 100 deep")) } }                 // without its text, which can be long
/// Step over what comes before a column's values: the version of each
/// dictionary in it, however deep.
fn skip_head(cur: &mut PreadCur<'_>, ty: &ChType, deep: u8, who: &str)          // nothing for most types; deep: the types around it
  -> Result<(), String> {                                                       // or the end of the file
  match ty {                                                                    // by what it holds
    ChType::LowCardinality(_) => cur.skip(8, who),                              // one version
    ChType::Unsupported(s) => {                                                 // it may hold some
      let (name, inner) = split_type(s);                                        // its parts
      if name == "LowCardinality" { return cur.skip(8, who); }                  // of a type L has no column for
      let deep = deeper(deep, who)?;                                            // not without an end
      inner.iter().try_for_each(|t| skip_head(cur, t, deep, who)) }             // in order
    _ => Ok(()), } }                                                            // the values begin here
/// Step over the values of one column of `rows` rows. Each takes at least one
/// byte, so a row count that passes here is no larger than the file.
fn skip_vals(cur: &mut PreadCur<'_>, ty: &ChType, rows: usize, deep: u8,        // after skip_head; deep: as there
  who: &str)                                                                    // for an error
  -> Result<(), String> {                                                       // or a type it cannot measure
  if rows == 0 { return Ok(()); }                                               // nothing is written
  let all = |cur: &mut PreadCur<'_>, ts: &[ChType], n| ts.iter()                // one after another
    .try_for_each(|t| skip_vals(cur, t, n, deeper(deep, who)?, who));           // n values each, one level down
  match ty {                                                                    // by how it is stored
    ChType::Nullable(inner) => {                                                // flags, then values
      cur.skip(rows as u64, who)?;                                              // one byte a row
      skip_vals(cur, inner, rows, deep, who) }                                  // the nulls have one too
    ChType::LowCardinality(inner) =>                                            // a dictionary and keys
      skip_dict(cur, inner.unwrap_inner(), rows, deep, who),                    // its values have no flags
    ChType::String => {                                                         // a length each
      for _ in 0..rows {                                                        // no shortcut
        let ln = cur.read_varuint(who)?;                                        // its bytes
        cur.skip(ln, who)?; }                                                   // one text after the other: no total is stored
      Ok(()) }                                                                  // after the last
    ChType::Unsupported(s) => {                                                 // L has no column for it
      let (name, inner) = split_type(s);                                        // the server's name
      let pair = || ChType::parse("Tuple(Float64, Float64)");                   // a point
      let nest = |t: &str| [ChType::Unsupported(t.into())];                     // the shapes are arrays of others
      let w = match name {                                                      // bytes a value
        "Array" | "Map" | "Nested" | "Ring" | "LineString" | "Polygon"          // offsets, then all the items
          | "MultiLineString" | "MultiPolygon" => {                             // a list a row
          cur.skip((rows as u64 - 1) * 8, who)?;                                // each is the end of its row
          let n = cur.read_u64_le(who)?;                                        // the last one: how many items
          let n = fits(n, 1, cur.left()).ctx(who)?;                             // no more than bytes
          return match name {                                                   // what the items are
            "Ring" | "LineString" => all(cur, &[pair()], n),                    // points
            "Polygon" | "MultiLineString" => all(cur,                           // rings
              &nest("Ring"), n),                                                // or lines
            "MultiPolygon" => all(cur, &nest("Polygon"), n),                    // polygons
            _ => all(cur, &inner, n), }; }                                      // as named
        "Tuple" if inner.is_empty() => 1,                                       // a byte a row
        "Tuple" => return all(cur, &inner, rows),                               // a column each
        "Point" => 16,                                                          // two floats
        "SimpleAggregateFunction" => return all(cur,                            // stored as its value
          &inner[inner.len().min(1)..], rows),                                  // the first is the function
        "LowCardinality" if inner.len() == 1 => return                          // of a type L has no column for
          skip_dict(cur, inner[0].unwrap_inner(), rows, deeper(deep, who)?,     // the same form
            who),                                                               // one level down
        "Nothing" => 1,                                                         // NULL has a type too
        "BFloat16" => 2,                                                        // half a Float32
        "Time" => 4,                                                            // seconds
        "Time64" => 8,                                                          // ticks
        "IPv6" | "Int128" | "UInt128" => 16,                                    // two words
        "Int256" | "UInt256" | "Decimal256" | "Decimal" => 32,                  // the narrow decimals have a column
        n if n.starts_with("Interval") => 8,                                    // a count
        _ => return Err(format!(                                                // its size is not known, so nor where the next column starts
          "{who}: nyi: a Native file with a column of type {}",                 // one such column refuses the file
          s.escape_debug())), };                                                // a damaged file may have anything here
      cur.skip(fits(rows as u64, w, cur.left()).ctx(who)? as u64                // all there?
        * w as u64, who) }                                                      // all values have the same width
    _ => {                                                                      // fixed width
      let w = ty.fixed_wire_width().ok_or_else(||                               // the match is complete
        format!("{who}: no width of {ty:?}"))?;                                 // but the compiler cannot see it
      let bytes = (rows as u64).checked_mul(w as u64)                           // rows is the file's claim
        .ok_or_else(|| format!("{who}: fixed col overflow"))?;                  // damaged
      cur.skip(bytes, who) } } }                                                // checked against the end
/// Step over a dictionary of `ty` and the keys of `rows` rows.
fn skip_dict(cur: &mut PreadCur<'_>, ty: &ChType, rows: usize, deep: u8,        // after its version
  who: &str)                                                                    // deep: as in skip_vals
  -> Result<(), String> {                                                       // or a damaged count
  let flg = cur.read_u64_le(who)? & 0xff;                                       // the width of a key
  let dsz = cur.read_u64_le(who)?;                                              // values
  let dsz = fits(dsz, 1, cur.left()).ctx(who)?;                                 // no more than bytes
  skip_vals(cur, ty, dsz, deep, who)?;                                          // plain ones
  let nkeys = cur.read_u64_le(who)?;                                            // one a row
  if flg > 3 || nkeys != rows as u64 {                                          // the rows after it would shift
    return Err(format!(                                                         // so it is an error
      "{who}: damaged file: {nkeys} keys of {rows} rows")); }                   // both counts
  let n = fits(nkeys, 1 << flg, cur.left()).ctx(who)?;                          // all there?
  cur.skip((n as u64) << flg, who) }                                            // ids of 1, 2, 4 or 8 bytes
fn parse_block_cur(cur: &mut PreadCur<'_>,                                      // one block from its first byte
  schema: Option<(&[String], &[ChType])>, nm_buf: &mut Vec<u8>,                 // schema: of the first block, which the others must match
  ty_buf: &mut Vec<u8>, who: &str,                                              // two buffers that are kept between blocks
) -> Result<Option<(Vec<String>, Vec<ChType>, NativeBlock)>, String> {          // names and types only from the first block
  if cur.pos >= cur.len { return Ok(None); }                                    // the end of the file is the end of the blocks
  let (nc, nr) = (cur.read_varuint(who)?, cur.read_varuint(who)?);              // columns, then rows
  if nc == 0 && nr == 0 && cur.left() == 0 { return Ok(None); }                 // an empty block may end the file
  let nc = fits(nc, 2, cur.left()).ctx(who)?;                                   // a name and a type take two bytes or more
  if nc == 0 {                                                                  // rows without columns, or bytes after the end
    return Err(format!("{who}: damaged file: no columns")); }                   // never a shorter table instead
  let nr = usize::try_from(nr).ctx(who)?;                                       // skip_vals holds it against the file
  if let Some((sc, _)) = schema {                                               // a later block
    if nc != sc.len() {                                                         // fewer or more columns
      return Err(format!("{who}: block cols {nc} != {}", sc.len())); } }        // cannot be one table
  let (mut cols, mut types) = (Vec::new(), Vec::new());                         // filled from the first block only
  let (mut col_off, mut col_len) = (Vec::new(), Vec::new());                    // they grow with what is really there
  for c in 0..nc {                                                              // name, type, values
    cur.read_str_vec(nm_buf, who)?;                                             // the name, then the type
    cur.read_str_vec(ty_buf, who)?;                                             // the type, as text
    if !ty_buf.first().is_some_and(u8::is_ascii_alphabetic) {                   // every type's name begins with a letter
      return Err([&format!("{who}: nyi: the type of column {:?} is not text",   // which column
        String::from_utf8_lossy(nm_buf)), ": a damaged file, or one written",   // damage, or a setting
        " with output_format_native_encode_types_in_binary_format"].concat()); }// that makes the server write codes
    let ct = if let Some((sc, st)) = schema {                                   // the type rules the length
      if nm_buf.as_slice() != sc[c].as_bytes() {                                // the same name in the same place
        return Err(format!("{who}: block col {c} name mismatch")); }            // L would mix two columns
      if std::str::from_utf8(ty_buf).map(ChType::parse)                         // the first block's type decodes them all
        .as_ref() != Ok(&st[c]) {                                               // files put end to end can differ here
        return Err(format!("{who}: block col {c} type mismatch")); }            // as the name does above
      st[c].clone()                                                             // it was parsed for the first block
    } else {                                                                    // the first block
      let nms = std::str::from_utf8(nm_buf)                                     // L's symbols are bytes, but q code is text
        .map_err(|_| format!("{who}: col name utf8"))?.to_string();             // kept for the later blocks
      let tys = std::str::from_utf8(ty_buf)                                     // a type name is ASCII
        .map_err(|_| format!("{who}: col type utf8"))?;                         // or it is no type name
      cols.push(nms);                                                           // in the file's order
      let ct = ChType::parse(tys);                                              // unknown ones fail only when read
      types.push(ct.clone());                                                   // kept for the later blocks
      ct };                                                                     // to pass over its values
    let start = cur.pos;                                                        // of the values, behind the type
    if nr > 0 { skip_head(cur, &ct, 0, who)?; }                                 // a block without rows has neither
    skip_vals(cur, &ct, nr, 0, who)?;                                           // over the values
    col_off.push(start);                                                        // where to read it from
    col_len.push(cur.pos - start); }                                            // and how much
  Ok(Some((cols, types, NativeBlock { rows: nr as i64, col_off, col_len }))) }  // the block, and the names if it was the first
fn index(mut cur: PreadCur<'_>, backing: NativeBacking, who: &str)              // where every column of every block starts
  -> Result<NativeIndex, String> {                                              // names and types come from the first block
  let mut nm_buf = Vec::with_capacity(64);                                      // kept over all blocks
  let mut ty_buf = Vec::with_capacity(64);                                      // a type can be longer: it grows
  let Some((cols, types, b0)) = parse_block_cur(&mut cur, None, &mut nm_buf,    // the first block sets the schema
    &mut ty_buf, who)? else {                                                   // which is empty until then
    return Err(format!("{who}: empty native stream")); };                       // not a single byte
  let mut blocks = vec![b0];                                                    // only an empty file has no block
  while cur.pos < cur.len {                                                     // at least this one
    match parse_block_cur(&mut cur, Some((&cols, &types)), &mut nm_buf,         // to the end of the file
      &mut ty_buf, who)? {                                                      // the same names and types
      Some((_, _, blk)) => blocks.push(blk),                                    // its place and its rows
      None => break, } }                                                        // the end was reached exactly
  let rg_rows = blocks.iter().map(|b| b.rows).collect();                        // what L asks for first
  Ok(NativeIndex { cols, types, blocks, rg_rows, backing }) }                   // the reader goes back to the same bytes
/// Open and index a ClickHouse `FORMAT Native` file (raw, `.lz4`, `.zst`, or
/// ClickHouse CompressedWriteBuffer-framed).
pub fn open_native(path: &str, who: &str) -> Result<Arc<NativeIndex>,           // the index, small enough to keep
  String> {                                                                     // an index without the values
  let (f, m) = crate::stat::open(path).ctx(&format!("{who}: {path}"))?;         // it must exist
  let id = file_id(&m); let len = id.1;                                         // which file this is
  if len == 0 { return Err(format!("{who}: {path}: empty file")); }             // no block, so no columns
  // Peek first 32 bytes to detect outer compression vs raw `.native`.
  let mut head = [0u8; 32];                                                     // the longest magic and one block's header
  let hn = (len as usize).min(32);                                              // a file can be shorter
  f.read_exact_at(&mut head[..hn], 0)                                           // from its start
    .map_err(|e| format!("{who}: {path}: {e}"))?;                               // a directory, say
  let blocks = framed(&head[..hn], len);                                        // blocks of the server's own framing, perhaps
  let named = |e: String| format!("{who}: {path}: {}",                          // which file is cut or damaged
    e.trim_start_matches(&format!("{who}: ")));                                 // the name of the call stands once, in front
  let plain = |f: &File| index(PreadCur::new(f, len),                           // an unpacked file: a page for each fixed column
    NativeBacking::File(path.to_string(), id), who).map(Arc::new)               // read block by block
    .map_err(named);                                                            // a cut file shows here
  if !blocks && (hn < 4 || (head[..4] != ZSTD_FRAME_MAGIC                       // neither blocks nor a frame
    && head[..4] != LZ4_FRAME_MAGIC)) { return plain(&f); }                     // the usual file
  match unpack(path) {                                                          // read again from the start: rarely more than the head
    Ok(raw) => {                                                                // the blocks lie in these bytes
      let raw = Arc::new(raw);                                                  // shared with the readers
      let mem = Lock::new(Arc::downgrade(&raw));                                // they find it here
      let ni = Arc::new(index(PreadCur::over(&raw), NativeBacking::             // offsets into the unpacked bytes
        Packed { path: path.to_string(), len: raw.len(), mem }, who)            // and what it takes to get them again
        .map_err(named)?);                                                      // what was packed can be cut, too
      keep(&raw);                                                               // the first read comes soon
      Ok(ni) }                                                                  // the index alone stays in SOURCES
    Err(e) => plain(&f).map_err(|_| format!(                                    // plain values can look like blocks, or like a frame
      "{who}: {path}: {e}")), } }                                               // neither: say what the first try said
#[cfg(test)]                                                                    // not in the library
mod tests {                                                                     // files made by hand
  use super::*;                                                                 // private parts too
  use std::io::Write;                                                           // for write_all
  fn push_str(out: &mut Vec<u8>, s: &[u8]) {                                    // as the format writes text
    write_varuint(s.len() as u64, out);                                         // its length
    out.extend_from_slice(s); }                                                 // its bytes
  #[test]                                                                       // the index of a file and of its bytes
  fn pread_cursor_indexes_multiblock_native() {                                 // must be the same
    let mut raw = Vec::new();                                                   // three blocks
    for blk in 0..3u64 {                                                        // 3 blocks: Int64, String, Nullable(Int32)
      let nr = 100 + blk * 50;                                                  // of different length
      write_varuint(3, &mut raw);                                               // nc = 3
      write_varuint(nr, &mut raw);                                              // nr
      push_str(&mut raw, b"id"); push_str(&mut raw, b"Int64");                  // eight bytes a row
      for i in 0..nr { raw.extend_from_slice(&((blk * 1000 + i) as i64)         // values that name their block
        .to_le_bytes()); }                                                      // little endian
      push_str(&mut raw, b"s"); push_str(&mut raw, b"String");                  // a length before each value
      for i in 0..nr {                                                          // so the reader has to walk
        let s = format!("row_{blk}_{i}");                                       // a different text each
        push_str(&mut raw, s.as_bytes()); }                                     // in turn
      push_str(&mut raw, b"ni"); push_str(&mut raw, b"Nullable(Int32)");        // a null map, then values
      for i in 0..nr { raw.push((i % 7 == 0) as u8); }                          // null mask
      for i in 0..nr { raw.extend_from_slice(&(i as i32).to_le_bytes()); } }    // values
    let p = std::env::temp_dir().join(format!("ch_pread_{}.native",             // a name of its own
      std::process::id()));                                                     // for this process
    let mut f = File::create(&p).unwrap();                                      // a new file
    f.write_all(&raw).unwrap();                                                 // all blocks
    drop(f);                                                                    // closed, so it is on the system's side
    let rf = File::open(&p).unwrap();                                           // as the plugin opens it
    let idx_f = index(PreadCur::new(&rf, raw.len() as u64),                     // through the rolling window
      NativeBacking::File(String::new(), (0, 0)), "test").unwrap();             // the path is not used here
    let idx_m = index(PreadCur::over(&raw),                                     // through memory
      NativeBacking::File(String::new(), (0, 0)),                               // the same bytes
      "test").unwrap();                                                         // read through the window
    let _ = std::fs::remove_file(&p);                                           // gone before anything can fail
    assert_eq!(idx_f.cols, idx_m.cols);                                         // the same names
    assert_eq!(idx_f.rg_rows, vec![100, 150, 200]);                             // the rows of each block
    assert_eq!(idx_f.blocks.len(), 3);                                          // all three found
    for (a, b) in idx_f.blocks.iter().zip(&idx_m.blocks) {                      // one with the other
      assert_eq!(a.rows, b.rows);                                               // the same rows
      assert_eq!(a.col_off, b.col_off);                                         // the same places
      assert_eq!(a.col_len, b.col_len); } }                                     // the same lengths
  #[test]                                                                       // the limit, the sharing, and a file read again
  fn unpacked_files_are_shared_and_limited() {                                  // UNPACKED_MAX is 1 MiB here
    let file = |i: usize| {                                                     // 700,000 values of one byte
      let mut raw = Vec::new();                                                 // one block
      write_varuint(1, &mut raw);                                               // a column
      write_varuint(700_000, &mut raw);                                         // its rows
      push_str(&mut raw, b"u"); push_str(&mut raw, b"UInt8");                   // name and type
      raw.extend((0..700_000).map(|r| (r % 7 + i) as u8));                      // another file, other bytes
      let p = std::env::temp_dir().join(format!(                                // beside the other test's
        "ch_unp_{i}_{}.native.zst", std::process::id()));                       // of this run
      std::fs::write(&p, zstd::bulk::compress(&raw, 1).unwrap())                // packed as a whole
        .unwrap();                                                              // on disk
      (open_native(p.to_str().unwrap(), "test").unwrap(), raw, p) };            // the index, and what it must give
    let fs: Vec<_> = (0..3).map(file).collect();                                // 2.1 MB: two of them pass the limit
    let get = |i: usize| match Body::open(&fs[i].0, "test").unwrap() {          // as a read does
      Body::Mem(m) => m, Body::File(_) => panic!("not packed") };               // shared bytes
    let held = || UNPACKED.with(true, |c| c.iter().map(|r| r.len())             // what is kept
      .sum::<usize>()).unwrap();                                                // in bytes
    assert!(held() <= UNPACKED_MAX);                                            // the three were opened just now
    for i in [0, 1, 2, 0] {                                                     // each was dropped for the next
      assert_eq!(*get(i), fs[i].1);                                             // and is read again
      assert!(held() <= UNPACKED_MAX); }                                        // within the limit
    forget();                                                                   // .ch.clear[]
    assert_eq!(held(), 0);                                                      // nothing is kept
    let go = std::sync::Barrier::new(8);                                        // eight workers at once
    let all: Vec<_> = std::thread::scope(|s| {                                  // on one file
      let w: Vec<_> = (0..8).map(|_| s.spawn(|| {                               // each opens it
        go.wait(); get(1) })).collect();                                        // together
      w.into_iter().map(|h| h.join().unwrap()).collect() });                    // what each one got
    assert!(all.iter().all(|m| Arc::ptr_eq(m, &all[0])));                       // one copy for all
    get(2);                                                                     // drops the file they hold
    assert!(Arc::ptr_eq(&get(1), &all[0]));                                     // still the same copy, as it is in use
    for f in &fs { let _ = std::fs::remove_file(&f.2); } }                      // this test's own files
  #[test]                                                                       // what an index costs
  fn a_jump_over_a_column_reads_one_page() {                                    // and texts in order still come in large pieces
    let p = std::env::temp_dir().join(format!("ch_win_{}",                      // a file of zeros
      std::process::id()));                                                     // of this process
    std::fs::write(&p, vec![0u8; 4 << 20]).unwrap();                            // 4 MiB
    let f = File::open(&p).unwrap();                                            // read by the cursor alone
    let mut c = PreadCur::new(&f, 4 << 20);                                     // at its start
    for _ in 0..8 {                                                             // eight columns of 300,000 bytes
      c.read_u8("w").unwrap(); c.skip(300_000, "w").unwrap();                   // a header, and over the values
      assert_eq!(c.b_len, PreadCur::JUMP); }                                    // one page each
    for _ in 0..1_000_000 { c.read_u8("w").unwrap(); }                          // a million bytes in order
    assert_eq!(c.b_len, PreadCur::CAP);                                         // soon the full window
    std::fs::remove_file(&p).unwrap(); }                                        // the file made above
  #[test]                                                                       // damage must not end L
  fn a_type_nested_without_an_end_is_refused() {                                // both ways into the recursion
    let no = |ty: String, rows: u8| {                                           // one column of this type
      let mut raw = vec![1, rows]; push_str(&mut raw, b"a");                    // one column, its rows and its name
      push_str(&mut raw, ty.as_bytes());                                        // its type
      raw.extend_from_slice(&[0; 4096]);                                        // more bytes than the levels need
      index(PreadCur::over(&raw), NativeBacking::File(String::new(),            // from memory
        (0, 0)), "w").err().unwrap() };                                         // is refused
    for t in ["Array(", "Tuple(", "'(", "LowCardinality(Array(",                // a quote hides no bracket
      "Nullable( ", "Array(Nullable( "] {                                       // nor does a blank
      let e = no(t.repeat(1 << 18), 1);                                         // this used up the stack
      assert!(e.starts_with("w: "), "{t}"); }                                   // an error, and L is still there
    assert!(no("Tuple(".repeat(200) + &")".repeat(200), 1)                      // well formed, and still no table
      .contains("100 deep")); }                                                 // says why
  #[test]                                                                       // two refusals with a text of their own
  fn types_in_binary_and_replaced_files_are_refused() {                         // both gave raw bytes or wrong rows
    let mut raw = vec![1, 2];                                                   // one column, two rows
    push_str(&mut raw, b"a");                                                   // its name
    raw.push(0x0a);                                                             // the server's code for Int64, where a text would have its length
    raw.extend_from_slice(&[7; 16]);                                            // two values
    let no = index(PreadCur::over(&raw), NativeBacking::File(String::new(),     // from memory
      (0, 0)), "w").err().unwrap();                                             // is refused
    assert!(no.contains("types_in_binary_format") && no.is_ascii(), "{no}");    // with the setting, and no raw bytes
    let p = std::env::temp_dir().join(format!("ch_repl_{}.native",              // a file
      std::process::id()));                                                     // of this process
    let one = |v: u8| { let mut r = vec![1, 1]; push_str(&mut r, b"a");         // one column, one row
      push_str(&mut r, b"UInt8"); r.push(v); r };                               // and its value
    std::fs::write(&p, one(1)).unwrap();                                        // the first version
    let ni = open_native(p.to_str().unwrap(), "w").unwrap();                    // is indexed
    assert!(Body::open(&ni, "w").is_ok());                                      // and can be read
    let q = p.with_extension("new");                                            // beside it
    std::fs::write(&q, one(2)).unwrap();                                        // the second version, as long as the first
    std::fs::rename(&q, &p).unwrap();                                           // takes its place
    assert!(Body::open(&ni, "w").is_err());                                     // no worker mixes the two
    std::fs::remove_file(&p).unwrap(); } }                                      // the file made above
