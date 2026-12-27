//! mergetree — ClickHouse MergeTree Wide & Compact part/table reader.
//!
//! Supports ClickHouse 22..27+ MergeTree directories:
//!   - A single part's directory (`columns.txt` + `count.txt`) or a table's,
//!     also through the links `data/<db>/<table>` into `store/<pfx>/<uuid>`.
//!     A part whose blocks a newer part covers does not count.
//!   - `columns_substreams.txt`, the list of streams (Wide: `<stream>.bin` with
//!     `.cmrk2`/`.mrk2`; Compact: `data.bin` with `data.cmrk4`/`.mrk4`/
//!     `.cmrk3`/`.mrk3`).
//!   - `serialization.json`: `Sparse` (`.sparse.idx`), `string:1` (`.size` and
//!     the bytes) and `string:0` (strings with a VarUInt length in front).
//!   - `Nullable` (`.null`), `LowCardinality` (Wide `.dict` and the column,
//!     Compact inline).
//!   - `primary.cidx` / `primary.idx` granule min/max stats (with `.sql` DDL
//!     primary-key discovery).
use crate::codec::*;                                                            // marks and keys can be packed
use crate::pool::Lock;                                                          // several workers ask for the same marks
use crate::stat;                                                                // how files are opened, and which file one is
use crate::types::*;                                                            // the columns' types
use std::collections::HashMap;                                                  // columns and files by name
use std::fs::File;                                                              // only for data that is read in place
use std::os::unix::fs::FileExt;                                                 // pread
use std::path::{Path, PathBuf};                                                 // of the table and its parts
use std::sync::Arc;                                                             // marks are shared, not copied
#[derive(Clone, Copy, Debug)]                                                   // three numbers
pub struct Mark { pub comp_off: u64, pub uncomp_off: u64, pub rows: u64, }      // the packed block, the byte in its contents, the rows
#[derive(Clone, Debug)]                                                         // one place in a file
pub struct ColSubstreams {                                                      // one column's streams, in the order written
  pub names: Vec<String>,                                                       // substream file stems
  pub indices: Vec<usize>,                                                      // mark column of each stream (Compact)
  pub is_sparse: bool,                                                          // only the non-default rows are stored
  pub string_v1: bool, }                                                        // string sizes in a stream of their own
#[derive(Clone)]                                                                // shared with the cache
pub enum PartKind {                                                             // how the part lays its streams out
  Wide,                                                                         // a file per stream
  /// One file. `marks[k][granule]`: `k` is a stream, or a whole column when
  /// `per_col` (its streams then follow each other from the one mark).
  Compact { data_bin: PathBuf, marks: Vec<Arc<Vec<Mark>>>, per_col: bool }, }   // .mrk4, or .mrk3
/// Positions of the rows a DELETE kept in one granule, rising; None when it
/// took none. Positions, not a flag a row: a kept row has bytes in the file.
pub type Live = Option<Box<[u32]>>;                                             // below the granule's stored rows
#[derive(Clone)]                                                                // shared with the cache
pub struct MtPart {                                                             // an open part; copied when columns are added to it
  pub dir: PathBuf,                                                             // where its files are
  pub rows: i64,                                                                // from count.txt
  pub cols: Vec<String>,                                                        // in the file's order
  pub types: Vec<ChType>,                                                       // one for each column
  pub subs: Vec<ColSubstreams>,                                                 // which files or places hold each column
  pub rg_rows: Vec<i64>,                                                        // rows a query sees, per granule
  pub stored: Vec<i64>,                                                         // rows in the files, per granule
  pub live: Vec<Live>,                                                          // which of the stored rows are seen
  pub kind: PartKind,                                                           // one file for all columns, or some for each
  pub pk_bounds: HashMap<usize, Vec<(Option<Vec<u8>>, Option<Vec<u8>>)>>,       // col -> per-granule wire [min,max]
  pub pk_lead: Option<usize>,                                                   // leading ORDER BY / PRIMARY KEY col
  pub col_bytes: Vec<(i64, i64)>,                                               // packed and unpacked bytes of each column in the part
  pub wide_marks: Arc<Lock<HashMap<String, Arc<Vec<Mark>>>>>,                   // cached .cmrk2/.mrk2 per substream
  pub lc_dicts: Arc<Lock<HashMap<LcKey, Arc<LcDict>>>>, }                       // dictionaries read so far
impl MtPart {                                                                   // what readers ask for
  /// The same files with other rows seen: for one read, not for the cache.
  pub fn with_rows(&self, live: Vec<Live>, rg_rows: Vec<i64>) -> Self {         // both a granule
    Self { live, rg_rows, pk_bounds: HashMap::new(), pk_lead: None,             // bounds are for the planner
      dir: self.dir.clone(), rows: self.rows, cols: self.cols.clone(),          // names and numbers
      types: self.types.clone(), subs: self.subs.clone(),                       // where the columns are
      stored: self.stored.clone(), kind: self.kind.clone(),                     // what is in the files stays
      col_bytes: self.col_bytes.clone(),                                        // sizes too
      wide_marks: Arc::clone(&self.wide_marks),                                 // marks are read once for both
      lc_dicts: Arc::clone(&self.lc_dicts) } }                                  // and dictionaries
  /// About the bytes this part takes in memory once all its columns were read.
  pub fn weight(&self) -> usize {                                               // an estimate for the cache: nothing is allocated by it
    let marks: usize = self.subs.iter().map(|s| s.names.len()).sum();           // a list of marks for each stream
    let dicts: i64 = self.types.iter().zip(&self.col_bytes)                     // a dictionary is never larger than its column
      .filter(|(t, _)| t.is_low_card()).map(|(_, b)| b.1).sum();                // unpacked, codes and all
    self.rg_rows.len() * (64 + marks * size_of::<Mark>())                       // what each granule needs
      + dicts.max(0) as usize }                                                 // a size that is not known counts as 0
  pub fn get_wide_marks(&self, stem: &str, who: &str)                           // stem: a file name without its ending
    -> Result<Arc<Vec<Mark>>, String> {                                         // shared with every other reader of the part
    if let Some(hit) = self.wide_marks.with(true, |m| m.get(stem).cloned())     // read by another column or call
      .flatten() { return Ok(hit); }                                            // the lock is not held while a file is read
    let v = Arc::new(read_wide_marks(&self.dir, stem, who)?);                   // the first time
    self.wide_marks.with(true, |m| {                                            // two workers can both have read it
      m.entry(stem.to_string()).or_insert_with(|| Arc::clone(&v)); });          // the first one stays
    Ok(v) }                                                                     // the same content in either case
  /// The dictionary of stream `stem` that starts at `at`, read once.
  pub fn lc_dict(&self, stem: &str, at: Mark, base: &ChType,                    // base: the type of its values
    cur: &mut SubstreamCursor, zs: &mut Zs) -> Result<Arc<LcDict>, String> {    // cur: that stream
    let key = (stem.to_string(), at.comp_off, at.uncomp_off);                   // a part holds many of them
    if let Some(d) = self.lc_dicts.with(true, |m| m.get(&key).cloned())         // another granule read it
      .flatten() { return Ok(d); }                                              // shared, not copied
    cur.seek_mark(at, zs)?;                                                     // where the granule's mark points
    let n = cur.read_u64(zs)? as usize;                                         // values in this dictionary
    let keys = LcKeys::read(cur, n, base, zs)?;                                 // then the values
    let d = Arc::new(LcDict { keys, next: cur.mark() });                        // the next one follows it
    self.lc_dicts.with(true, |m| { m.insert(key, Arc::clone(&d)); });           // for the other granules
    Ok(d) }                                                                     // shared
  /// Let go of the dictionaries that a read has collected: this part stays
  /// known after the read, and they can be larger than its columns.
  pub fn forget_dicts(&self) {                                                  // a read that still uses one keeps it alive
    self.lc_dicts.with(true, |m| *m = HashMap::new()); }                        // the table's own memory, too
  /// Cursors and marks over the streams of one column.
  pub fn reader(&self, cs: &ColSubstreams, who: &str)                           // who: names the call in errors
    -> Result<ColReader, String> {                                              // to be copied by each worker
    let mut r = ColReader { curs: Vec::new(), marks: Vec::new(),                // filled per stream
      per_col: matches!(self.kind,                                              // one mark, one cursor
        PartKind::Compact { per_col: true, .. }) };                             // .mrk3 only
    match &self.kind {                                                          // by layout
      PartKind::Wide => for s in &cs.names {                                    // a file and its marks each
        r.marks.push(self.get_wide_marks(s, who)?);                             // read once per part
        r.curs.push(SubstreamCursor::open(                                      // its own descriptor
          &self.dir.join(format!("{s}.bin")), who)?); },                        // beside the marks
      PartKind::Compact { data_bin, marks, .. } => {                            // every stream in one file
        let c = SubstreamCursor::open(data_bin, who)?;                          // so one descriptor
        for &i in &cs.indices {                                                 // and a cursor a mark column
          r.marks.push(Arc::clone(&marks[i]));                                  // shared with the part
          r.curs.push(c.fresh()); } } }                                         // same file, own position
    Ok(r) }                                                                     // positioned nowhere yet
  /// Read the mask a DELETE leaves, and count only the rows it keeps.
  fn apply_row_mask(&mut self, cs: &ColSubstreams, who: &str)                   // cs: the streams of _row_exists
    -> Result<(), String> {                                                     // sets live and rg_rows
    let mut r = self.reader(cs, who)?;                                          // one byte a row, 0 is deleted
    let mut zs = Zs::default();                                                 // block decoder
    let (mut idx, mut raw) = (Vec::new(), Vec::new());                          // scratch
    for g in 0..self.stored.len() {                                             // a granule at a time
      let n = self.stored[g] as usize;                                          // rows in the files
      let b = if cs.is_sparse {                                                 // rows that are not stored are deleted
        r.at(0, g, &mut zs)?;                                                   // positions of the stored ones
        read_sparse_indices(&mut r.curs[0], n, &mut idx, &mut zs)?;             // from the granule's start
        r.at(1, g, &mut zs)?.read_exact(idx.len(), &mut raw, &mut zs)?;         // and their bytes
        &idx[..]                                                                // a byte each
      } else {                                                                  // every row is stored
        r.at(0, g, &mut zs)?.read_exact(n, &mut raw, &mut zs)?;                 // a byte each
        idx.clear();                                                            // the last granule's
        idx.extend(0..n as u32);                                                // n bytes were there
        &idx[..] };                                                             // every position
      let keep: Box<[u32]> = b.iter().zip(&raw)                                 // position and byte
        .filter(|(_, &v)| v != 0).map(|(&i, _)| i).collect();                   // 0 is deleted
      self.rg_rows[g] = keep.len() as i64;                                      // counts and reads use this
      if keep.len() < n { self.live[g] = Some(keep); } }                        // untouched granules carry none
    Ok(()) } }                                                                  // the part now hides its deleted rows
/// Cursors over one column's streams, and the marks that place them.
pub struct ColReader {                                                          // one per worker and slice
  pub curs: Vec<SubstreamCursor>,                                               // one per mark column
  marks: Vec<Arc<Vec<Mark>>>,                                                   // [stream][granule]
  pub per_col: bool, }                                                          // the streams share one mark and cursor
impl ColReader {                                                                // placing a cursor
  /// Where stream `si` starts granule `g`.
  pub fn mark(&self, si: usize, g: usize) -> Result<Mark, String> {             // an absent mark is an error
    self.marks.get(si).and_then(|m| m.get(g)).copied()                          // never a silent stay
      .ok_or_else(|| format!("no mark for granule {g}")) }                      // a damaged part
  /// The cursor of stream `si` at the start of granule `g`. With one mark a
  /// column, a later stream starts where the one before it ended.
  pub fn at(&mut self, si: usize, g: usize, zs: &mut Zs)                        // zs: for the block it lands in
    -> Result<&mut SubstreamCursor, String> {                                   // ready to read
    if self.per_col && si > 0 { return Ok(&mut self.curs[0]); }                 // already there
    let m = self.mark(si, g)?;                                                  // block, and offset within it
    self.curs[si].seek_mark(m, zs)?;                                            // decodes the block if it is new
    Ok(&mut self.curs[si]) } }                                                  // at the granule
/// A dictionary's place: stream stem, block offset, offset within the block.
type LcKey = (String, u64, u64);                                                // what its mark holds
/// Values of a LowCardinality dictionary, as stored.
#[derive(Default)]                                                              // empty: a block without extra keys
pub struct LcKeys { buf: Vec<u8>, ends: Vec<usize> }                            // bytes, and where each value ends
/// One dictionary of a Wide part, and where the next one starts.
pub struct LcDict { keys: LcKeys, next: Mark }                                  // a full one is followed by another
impl LcKeys {                                                                   // reading and indexing
  fn read(cur: &mut SubstreamCursor, n: usize, ty: &ChType, zs: &mut Zs)        // n values of type ty
    -> Result<Self, String> {                                                   // or a short file
    let mut k = Self::default();                                                // grows as bytes arrive, never by n
    if let Some(w) = ty.fixed_wire_width() {                                    // all of one width
      let len = n.checked_mul(w).ok_or("LowCardinality keys overflow")?;        // n is from the file
      cur.read_exact(len, &mut k.buf, zs)?;                                     // the values, end to end
      k.ends = (1..=n).map(|i| i * w).collect();                                // n is proven by now
      return Ok(k); }                                                           // numbers, dates, FixedString
    let mut s = Vec::new();                                                     // one string
    for _ in 0..n {                                                             // each has its length first
      cur.read_str_into(&mut s, zs)?;                                           // refuses at the end of the file
      k.buf.extend_from_slice(&s);                                              // into one arena
      k.ends.push(k.buf.len()); }                                               // and its end
    Ok(k) }                                                                     // n values
  fn get(&self, i: usize) -> Option<&[u8]> {                                    // None past the last value
    let end = *self.ends.get(i)?;                                               // where it ends
    Some(&self.buf[if i == 0 { 0 } else { self.ends[i - 1] }..end]) } }         // and where the last one did
/// Rows of a LowCardinality column: a span a row into `buf`, which holds each
/// value once a block. A null is the span (0, 0).
#[derive(Default)]                                                              // empty
pub struct LcRows {                                                             // kept by the worker
  pub buf: Vec<u8>,                                                             // values, as `put` spells them
  pub spans: Vec<(usize, usize)>,                                               // offset and length, a row each
  codes: Vec<u8>,                                                               // of the block being read
  seen: Vec<(usize, usize)>, }                                                  // [code] its span, once it is met
impl LcRows {                                                                   // between granules
  pub fn clear(&mut self) { self.buf.clear(); self.spans.clear(); } }           // a reader appends
/// How a stored value goes into `LcRows::buf`: as it is, or as text.
type Put = fn(&ChType, &[u8], &mut Vec<u8>);                                    // the type without its wrappers
/// Append `rows` LowCardinality values from `cur` to `out`. They come in
/// blocks, one per write that fed the granule: flags, extra keys, a count,
/// then the codes. A code counts through the shared dictionary first, then
/// the extra keys. `dict(None)` is the granule's dictionary, `dict(Some(m))`
/// the one at `m`.
pub fn read_lc_rows(cur: &mut SubstreamCursor, ty: &ChType, rows: usize,        // cur at the first block
  dict: &mut dyn FnMut(Option<Mark>, &mut Zs) -> Result<Arc<LcDict>, String>,   // Wide parts only
  put: Put, out: &mut LcRows, zs: &mut Zs) -> Result<(), String> {              // exactly rows spans
  const NEW: (usize, usize) = (usize::MAX, 0);                                  // a code not met yet
  let (base, nullable) = (ty.unwrap_inner(), ty.is_nullable());                 // code 0 is the null
  let (mut left, mut shared) = (rows, None::<Arc<LcDict>>);                     // rows to go, dictionary in use
  while left > 0 {                                                              // a block at a time
    let flags = cur.read_u64(zs)?;                                              // width, and which keys
    let w = match flags & 0xff { w @ 0..=3 => 1usize << w,                      // 1, 2, 4 or 8 bytes a code
      w => return Err(format!("LowCardinality code width {w}")) };              // no other exists
    let mut extra = LcKeys::default();                                          // keys of this block alone
    if flags & 0x200 != 0 {                                                     // it brings some
      let n = cur.read_u64(zs)? as usize;                                       // how many
      extra = LcKeys::read(cur, n, base, zs)?; }                                // stored like a dictionary
    let n = cur.read_u64(zs)? as usize;                                         // rows in this block
    if n == 0 || n > left {                                                     // it cannot cross the granule
      return Err(format!("LowCardinality block: {n} rows of {left}")); }        // refused by name
    cur.read_exact(n * w, &mut out.codes, zs)?;                                 // the codes
    if flags & 0x100 == 0 { shared = None; }                                    // the extra keys are all there is
    else if shared.is_none() || flags & 0x400 != 0 {                            // first use, or a new one begins
      shared = Some(dict(shared.map(|d| d.next), zs)?); }                       // the mark's, or the one after
    let first = shared.as_ref().map_or(0, |d| d.keys.ends.len());               // codes below are shared
    out.seen.clear();                                                           // codes are the block's own
    out.seen.resize(first + extra.ends.len(), NEW);                             // one a key
    if nullable && !out.seen.is_empty() { out.seen[0] = (0, 0); }               // the null, in every block
    for c in out.codes.chunks_exact(w) {                                        // in row order
      let k = match *c {                                                        // the code, by its width
        [a] => a as usize,                                                      // no copy of w bytes a row
        [a, b] => u16::from_le_bytes([a, b]) as usize,                          // little endian
        [a, b, c, d] => u32::from_le_bytes([a, b, c, d]) as usize,              // more than 65536 keys
        _ => u64::from_le_bytes(c.try_into().unwrap()) as usize, };             // w is 8
      let sp = out.seen.get_mut(k).ok_or_else(||                                // never an empty string
        format!("LowCardinality code {k}: no key"))?;                           // a damaged file
      if *sp == NEW {                                                           // first row with this value
        let v = match &shared { Some(d) if k < first => d.keys.get(k),          // the shared dictionary
          _ => extra.get(k - first) };                                          // or this block's own
        let at = out.buf.len();                                                 // where it goes
        put(base, v.unwrap_or(b""), &mut out.buf);                              // k is below the count of keys
        *sp = (at, out.buf.len() - at); }                                       // for the other rows too
      out.spans.push(*sp); }                                                    // the row
    left -= n; }                                                                // the next block, if any
  Ok(()) }                                                                      // every row placed
/// True if `path` is a MergeTree single part dir or table dir.
pub fn is_mergetree_dir(path: &Path) -> bool {                                  // decides between this format and Native
  if !path.is_dir() { return false; }                                           // a file is Native, or nothing at all
  if path.join("columns.txt").is_file() && path.join("count.txt").is_file() {   // what every part has
    return true; }                                                              // one part
  if path.join("format_version.txt").is_file() { return true; }                 // what every table has
  // Directory containing active part subdirs (each with columns.txt).
  if let Ok(rd) = std::fs::read_dir(path) {                                     // the first part found is enough
    for e in rd.flatten() {                                                     // one entry
      let p = e.path();                                                         // a link counts as what it leads to
      if p.is_dir() && p.join("columns.txt").is_file()                          // only a directory can be one
        && p.join("count.txt").is_file() { return true; } } }                   // with the files that every part has
  false }                                                                       // neither
#[derive(Debug)]                                                                // for test output
struct PartId {                                                                 // what a part's name says
  part_dir: PathBuf,                                                            // what a reader opens in the end
  partition: String,                                                            // parts compete only within one
  min_blk: u64,                                                                 // the first insert in it
  max_blk: u64,                                                                 // the last one
  level: u64,                                                                   // merges behind it
  mutation: u64, }                                                              // the number of the last mutation
/// `partition_min_max_level[_mutation]`, by the server's rule: a partition has
/// no underline, and its blocks count up. So a copy named backup_all_1_1_0 is
/// no part, nor is what a merge leaves behind.
fn parse_part_name(name: &str, part_dir: PathBuf) -> Option<PartId> {           // None: not the name of an active part
  if name.starts_with("tmp") || name.starts_with('.') { return None; }          // a replica's download under way, or something hidden
  let mut fields = name.split('_'); let partition = fields.next()?.to_string(); // "all" without a partition key
  let n = fields.map(|n| n.parse().ok()).collect::<Option<Vec<u64>>>()?;        // numbers, or it is some other directory
  let (min_blk, max_blk, level, mutation) = match n[..] {                       // the first insert in it, the last, the merges
    [min, max, level] => (min, max, level, 0),                                  // as it was inserted or merged
    [min, max, level, mutation] => (min, max, level, mutation),                 // a mutated part has one number more
    _ => return None, };                                                        // a field too few or too many
  if partition.is_empty() || min_blk > max_blk { return None; }                 // backup_202401_1_1_0 has five fields as well
  Some(PartId { part_dir, partition, min_blk, max_blk, level, mutation }) }     // its neighbours decide whether it is read
/// The text of a file that not every part has; None when it is not there. Any
/// other error is one: a file that may not be opened says how the rest is read,
/// and without it the values would be wrong.
fn text_if(path: &Path, who: &str) -> Result<Option<String>, String> {          // absent, or its text
  absent(stat::text(path), path, who) }                                         // all of it: these files are small
fn absent<T>(r: std::io::Result<T>, path: &Path, who: &str)                     // r: the answer of the system for path
  -> Result<Option<T>, String> {                                                // None: nothing has that name
  use std::io::ErrorKind::{NotADirectory, NotFound};                            // or something above it is a file
  match r {                                                                     // three cases
    Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(None),         // it is not there
    r => r.map(Some).map_err(|e| format!(                                       // there, or no rights, or a failing disk
      "{who}: {}: {e}", path.display())), } }                                   // with the file
/// Discover active MergeTree part directories from either a single part dir
/// or a MergeTree table directory (applying ClickHouse dominance rules).
pub fn discover_parts(path: &Path, who: &str) -> Result<Vec<PathBuf>, String> { // parts that count, in the order of their blocks
  if path.join("columns.txt").is_file() && path.join("count.txt").is_file() {   // the path is a part itself
    return Ok(vec![path.to_path_buf()]); }                                      // the user chose it: no rule applies
  if let Some(v) = text_if(&path.join("format_version.txt"), who)? {            // every table has it; a copy of some parts may not
    if v.trim() != "1" { return Err(format!(                                    // 0: parts are named by their days, not by a partition
      "{who}: nyi: {}: format_version.txt is not 1, as in the old layout",      // their names would be taken for other blocks
      path.display())); } }                                                     // ATTACH ... FROM a new table converts it
  let rd = std::fs::read_dir(path)                                              // a table
    .map_err(|e| format!("{who}: {}: {e}", path.display()))?;                   // it may not be readable
  let mut cands = Vec::new();                                                   // all that look like parts
  for e in rd {                                                                 // each entry
    let e = e.map_err(|e| format!("{who}: {}: {e}", path.display()))?;          // a list that ends early would be fewer rows
    let (p, nm) = (e.path(), e.file_name().to_string_lossy().into_owned());     // partition, blocks, level
    let (pid, patch) = (parse_part_name(&nm, p.clone()),                        // None: not named like a part
      nm.starts_with("patch-"));                                                // rows a lightweight UPDATE changed
    if pid.is_none() && !patch { continue; }                                    // something else that the server keeps there
    if !std::fs::metadata(&p).map_err(|e| format!("{who}: {}: {e}",             // a part that may not be looked into is an error, not absent
      p.display()))?.is_dir() { continue; }                                     // a file is no part; a folder has this name only when it is complete
    if patch {                                                                  // the other parts hold old values
      return Err(format!("{who}: nyi: lightweight UPDATE: {}",                  // until a merge applies it
        p.display())); }                                                        // which one
    cands.extend(pid); }                                                        // with its blocks, level and mutation
  if cands.is_empty() {                                                         // an empty table, or no table
    return Err(format!("{who}: {}: no MergeTree parts", path.display())); }     // is not a table of no rows: its types are not known
  let mut active = uncovered(cands);                                            // without those that a merge or a mutation replaced
  active.sort_by(|a, b| a.partition.cmp(&b.partition)                           // the order in which rows were written
    .then(a.min_blk.cmp(&b.min_blk)).then(a.max_blk.cmp(&b.max_blk)));          // the same on every call
  Ok(active.into_iter().map(|p| p.part_dir).collect()) }                        // their directories
/// Which of these parts to read, when they come from several folders.  Inside of
/// one folder, however often and by whatever link it was named, a part is read
/// once, and not when another one covers it.  Two folders of the same last two
/// names can be one table on two disks of a server, and then a part on one disk
/// can cover a part on the other; or two shards or two backups, where all rows
/// count.  Nothing in their names tells which, so a part that only a part of
/// another folder would cover, or that is there in both, is an error.
pub fn read_across(dirs: &[&Path], who: &str) -> Result<Vec<bool>, String> {    // true: read this one
  let mut ids = Vec::with_capacity(dirs.len());                                 // in the order given
  let mut seen = std::collections::HashSet::new();                              // the parts by their real place
  for (i, d) in dirs.iter().enumerate() {                                       // each was found in a table's folder
    let real = std::fs::canonicalize(d).map_err(|e| format!(                    // data/<db>/<table> can be a link to store/<pfx>/<uuid>
      "{who}: {}: {e}", d.display()))?;                                         // gone meanwhile: no guess about the others
    if !seen.insert(real.clone()) { continue; }                                 // the same folder again
    let name = d.file_name().and_then(|n| n.to_str()).unwrap_or("");            // the part's, as it was listed
    let Some(mut p) = parse_part_name(name, i.to_string().into())               // its place in dirs instead of its path
      else { return Err(format!("{who}: {}: not a part", d.display())); };      // discover_parts gives only parts
    let tbl = real.parent().unwrap_or(&real).to_path_buf();                     // the folder of its table
    p.partition = format!("{}/{}", tbl.display(), p.partition);                 // for now each folder is a table of its own
    ids.push((p, tbl)); }                                                       // the folder is needed again below
  let at = |p: &PartId| p.part_dir.to_string_lossy().parse::<usize>()           // its place in dirs
    .expect("a number, set above");                                             // never a path here
  let tbls: HashMap<usize, PathBuf> = ids.iter()                                // the folder by that place
    .map(|(p, t)| (at(p), t.clone())).collect();                                // for the names below
  let mut left = uncovered(ids.into_iter().map(|(p, _)| p).collect());          // the server's rule, folder by folder
  let mut read = vec![false; dirs.len()];                                       // what is left is read
  for p in &left { read[at(p)] = true; }                                        // in the order given
  for p in &mut left {                                                          // now as if they were disks of one server
    let t = &tbls[&at(p)];                                                      // the folder
    let end: PathBuf = t.iter().rev().take(2).collect();                        // its last two names: the same on every disk
    let part = p.partition.rsplit('/').next().unwrap_or("").to_string();        // the partition alone
    p.partition = format!("{}/{part}", end.display()); }                        // tables of other names have nothing in common
  left.sort_by(|a, b| a.partition.cmp(&b.partition)                             // like parts side by side
    .then(a.min_blk.cmp(&b.min_blk)).then(b.max_blk.cmp(&a.max_blk)));          // a wider one before those in it
  let sums = |p: &PartId| stat::read(dirs[at(p)].join("checksums.txt"));        // sizes and hashes of all its files
  for (i, a) in left.iter().enumerate() {                                       // a: perhaps covers one that comes later
    for b in left[i + 1..].iter().take_while(|b|                                // only these can lie in a
      b.partition == a.partition && b.min_blk <= a.max_blk) {                   // sorted by their first block
      let (ta, tb) = (&tbls[&at(a)], &tbls[&at(b)]);                            // where they are
      if ta == tb { continue; }                                                 // done above
      let same = (a.min_blk, a.max_blk, a.level, a.mutation)                    // the same name
        == (b.min_blk, b.max_blk, b.level, b.mutation);                         // every shard has an all_1_1_0
      let inside = a.max_blk >= b.max_blk && !same;                             // all blocks of b lie in a, or one of them is newer
      if inside || same && !matches!((sums(a), sums(b)), (Ok(x), Ok(y))         // or a copy: only other hashes prove that it is none
        if x != y) {                                                            // rows of its own give other hashes; no list of them proves nothing
        let nm = |p: &PartId| dirs[at(p)].file_name().unwrap_or_default()       // the name of a part
          .to_string_lossy();                                                   // without its folder
        return Err(format!(concat!("{}: {} and {}: one table on two disks,",    // the user knows what they are
          " or two tables? {} and {} can hold the same rows.",                  // the parts that raise the question
          " Read each folder on its own"), who, ta.display(), tb.display(),     // both folders in full
          nm(a), nm(b)                                                          // the wider one first
        )); } } }                                                               // never fewer rows, or rows twice, without a word
  Ok(read) }                                                                    // one answer for each part
/// The parts that no other part covers.  `b` covers `a` when it has all blocks
/// of `a` in the same partition, and a higher level, or the same level and a
/// higher mutation, or the same of both and more blocks.
fn uncovered(mut parts: Vec<PartId>) -> Vec<PartId> {                           // sorts, so 10,000 parts take no longer than reading them
  let age = |p: &PartId| (p.level, p.mutation);                                 // what a merge and a mutation raise
  parts.sort_by(|a, b| a.partition.cmp(&b.partition)                            // a partition at a time
    .then(a.min_blk.cmp(&b.min_blk)).then(b.max_blk.cmp(&a.max_blk))            // so whatever covers a part is before it
    .then(age(b).cmp(&age(a))));                                                // also when both have the same blocks
  let mut out: Vec<PartId> = Vec::with_capacity(parts.len());                   // what is left
  // Of the parts seen, those that can still cover one: `max_blk` falls and
  // the age rises, so the last one that reaches far enough is the newest.
  let mut top: Vec<usize> = Vec::new();                                         // places in out
  for a in parts {                                                              // each is compared with one other
    if out.last().is_some_and(|b| b.partition != a.partition) { top.clear(); }  // a new partition
    let n = top.partition_point(|&i| out[i].max_blk >= a.max_blk);              // those that reach the end of a
    if let Some(b) = n.checked_sub(1).map(|i| &out[top[i]]) {                   // the newest of them
      let wider = (b.min_blk, b.max_blk) != (a.min_blk, a.max_blk);             // it is never narrower
      if age(b) > age(&a) || (age(b) == age(&a) && wider) { continue; } }       // a is covered
    let old = top[n..].partition_point(|&i| age(&out[i]) <= age(&a));           // shorter and no newer than a:
    top.splice(n..n + old, [out.len()]);                                        // a covers whatever they would
    out.push(a); }                                                              // it stays
  out }                                                                         // in the order of the sort
fn parse_columns_txt(path: &Path, who: &str) -> Result<(Vec<String>,            // the names and types of a part's columns
  Vec<ChType>), String> {                                                       // in the order of the file
  let txt = stat::text(path)                                                    // text, one column a line
    .map_err(|e| format!("{who}: {}: {e}", path.display()))?;                   // a part without it cannot be read
  let mut names = Vec::new();                                                   // a list
  let mut types = Vec::new();                                                   // and one of the same length
  for line in txt.lines() {                                                     // a heading first, then the columns
    let line = line.trim();                                                     // blanks around it
    if line.is_empty() || line.starts_with("columns format")                    // the version line
      || line.ends_with("columns:") { continue; }                               // the count of columns
    let (nm, ty) = if let Some(rest) = line.strip_prefix('`') {                 // names are quoted
      let (nm, n) = quoted_name(rest, b'`').ok_or_else(||                       // as the server escapes a name
        format!("{who}: bad columns.txt line: {line}"))?;                       // no closing quote
      (nm, rest[n..].trim())                                                    // the type is the rest
    } else {                                                                    // or were not, in old parts
      let mut sp = line.splitn(2, char::is_whitespace);                         // the name ends at a blank
      (sp.next().unwrap_or("").to_string(),                                     // a plain name
        sp.next().unwrap_or("").trim()) };                                      // and its type
    names.push(nm);                                                             // without its escapes
    types.push(ChType::parse(ty)); }                                            // also one that L cannot read
  let n = txt.lines().nth(1).and_then(|l| l.strip_suffix(" columns:"));         // the count above the names
  if n.and_then(|n| n.parse().ok()) != Some(names.len())                        // a shortened list would
    || !txt.ends_with('\n') {                                                   // read as columns added later
    return Err(format!("{who}: {}: damaged file: not the columns it counts",    // or as another type
      path.display())); }                                                       // the part that a user would look at
  Ok((names, types)) }                                                          // all of them
fn parse_serialization_json(path: &Path, who: &str)                             // who: names the call in errors
  -> Result<(Vec<String>, bool), String> {                                      // sparse columns, strings in two streams
  let Some(txt) = text_if(path, who)? else {                                    // None: it is not there
    return Ok((vec![], false)); };                                              // an old part has none
  if !txt.trim_end().ends_with('}') || !txt.contains("\"version\":") {          // it closes with the version
    return Err(format!("{who}: {}: damaged file: it stops early",               // a sparse column would read as plain
      path.display())); }                                                       // a table can have thousands of them
  let string_v1 = txt.contains("\"string\":1")                                  // strings with their sizes apart
    || txt.contains("\"string\": 1");                                           // the server writes no blank there
  let sparse = sparse_names(txt.as_bytes()).ok_or_else(|| format!(              // a kind or a name it cannot read
    "{who}: {}: damaged file: not the server's list of columns",                // would be decoded as plain
    path.display()))?;                                                          // so it can be left out of the call
  Ok((sparse, string_v1)) }                                                     // both
/// The names of the columns stored as Sparse; None when the text is not the
/// list the server writes: {"columns":[{"kind":..,"name":..},..],..}. What a
/// Tuple says of its own elements lies deeper and is passed by.
fn sparse_names(b: &[u8]) -> Option<Vec<String>> {                              // the whole file
  let (mut out, mut key) = (Vec::new(), String::new());                         // the answer, and the last key seen
  let (mut i, mut depth, mut name) = (0, 0, None);                              // a column's object is at depth 2
  let mut sparse = false;                                                       // what this column is
  while let Some(&c) = b.get(i) {                                               // braces and strings are all that matters
    i += 1;                                                                     // past it
    match c {                                                                   // numbers, commas and brackets are passed by
      b'{' => { depth += 1;                                                     // one object deeper
        if depth == 2 { (sparse, name) = (false, None); } }                     // a column begins
      b'}' => { if depth == 2 && sparse { out.push(name.take()?); }             // a column ends: its name must be there
        depth -= 1; }                                                           // one object up
      b'"' => {                                                                 // a key or a value
        let (s, n) = quoted(&b[i..], b'"')?;                                    // without its escapes
        let s = String::from_utf8(s).ok()?;                                     // JSON is UTF-8
        i += n;                                                                 // past the closing quote
        let rest = b[i..].trim_ascii_start();                                   // what follows it
        if rest.first() == Some(&b':') { key = s; }                             // a key
        else if depth == 2 && key == "name" { name = Some(s); }                 // which column
        else if depth == 2 && key == "kind" {                                   // how it is stored
          sparse = match s.as_str() { "Sparse" => true,                         // only the rows that are not the default
            "Default" => false, _ => return None }; } }                         // a form this code does not know
      _ => {} } }                                                               // no meaning here
  (depth == 0).then_some(out) }                                                 // every object was closed
fn parse_substreams_txt(txt: &str) -> HashMap<String, Vec<String>> {            // which streams each column has, in the order of the marks
  let mut map: HashMap<String, Vec<String>> = HashMap::new();                   // by column
  let mut cur: Option<String> = None;                                           // the column whose lines these are
  for line in txt.lines() {                                                     // a heading for each, then its streams
    if line.starts_with('\t') {                                                 // a stream
      if let Some(ref c) = cur {                                                // of the heading above
        map.entry(c.clone()).or_default().push(line.trim().to_string()); }      // as it is named, without the tab
    } else if let Some(idx) = line.find("for column `") {                       // a heading
      let rest = &line[idx + 12..];                                             // from behind the quote
      if let Some((nm, _)) = quoted_name(rest, b'`') {                          // the name columns.txt gives
        map.entry(nm.clone()).or_default();                                     // also a column without a stream
        cur = Some(nm); } } }                                                   // the next lines are its own
  map }                                                                         // all columns
/// Read a Wide mark file (`.cmrk2` compressed or `.mrk2` raw) -> Vec<Mark>.
pub fn read_wide_marks(dir: &Path, stem: &str, who: &str) -> Result<Vec<Mark>,  // the marks of one stream of a Wide part
  String> {                                                                     // in row order, as the server wrote them
  let cmrk = dir.join(format!("{stem}.cmrk2"));                                 // packed, the usual form
  let mrk = dir.join(format!("{stem}.mrk2"));                                   // or not
  let raw = if cmrk.is_file() {                                                 // the packed one first, as the server does
    let bytes = stat::read(&cmrk)                                               // all of it: 24 bytes for each granule
      .map_err(|e| format!("{who}: {}: {e}", cmrk.display()))?;                 // packed marks, by their full path
    decode_ch_stream(&bytes)?                                                   // and its blocks unpacked
  } else if mrk.is_file() {                                                     // the server's setting compress_marks was off
    stat::read(&mrk).map_err(|e| format!("{who}: {}: {e}", mrk.display()))?     // no blocks to unpack here
  } else {                                                                      // a file that is not there, or an older form
    let at = dir.display();                                                     // names it when neither file is there
    let has = |x: &str| dir.join(format!("{stem}.{x}")).is_file();              // marks of another kind
    return Err(if has("mrk") || has("cmrk") { format!(                          // no row counts in them
      "{who}: nyi: {at}: granules of a fixed number of rows ({})",              // an old table, or made so by a setting
      "index_granularity_bytes = 0") }                                          // the one that does it
      else if stem.len() > 127 { format!(                                       // longer than the server allows for a file
        "{who}: nyi: {at}: column {stem} is stored under a hash of its {}",     // which the part does not list
        "name, which is too long for a file") }                                 // replace_long_file_name_to_hash
      else { format!("{who}: missing mark for {stem} in {at}") }); };           // a file is gone
  if raw.len() % 24 != 0 {                                                      // three numbers of eight bytes
    return Err(format!("{who}: bad mrk2 len {} for {stem}", raw.len())); }      // cut, or another form
  let mut marks = Vec::with_capacity(raw.len() / 24);                           // the length was checked just above
  for ch in raw.chunks_exact(24) {                                              // in order
    let comp_off = u64::from_le_bytes(ch[0..8].try_into().unwrap());            // where the packed block starts
    let uncomp_off = u64::from_le_bytes(ch[8..16].try_into().unwrap());         // where the granule starts in it once unpacked
    let rows = u64::from_le_bytes(ch[16..24].try_into().unwrap());              // rows of the granule
    marks.push(Mark { comp_off, uncomp_off, rows }); }                          // one mark
  Ok(marks) }                                                                   // in the order of the rows
/// Read Compact marks (`data.cmrk4`/`.mrk4`/`.cmrk3`/`.mrk3`).
fn read_compact_marks(dir: &Path,                                               // the marks of all columns of a Compact part
  total_subs: usize, num_cols: usize, who: &str,                                // streams and columns: which of them have a mark depends on the form
) -> Result<(Vec<Arc<Vec<Mark>>>, Vec<i64>, bool), String> {                    // marks, rows, one mark a column
  let (raw, stride_subs) = if dir.join("data.cmrk4").is_file() {                // four forms, the newest first
    let b = stat::read(dir.join("data.cmrk4"))                                  // packed, one mark a stream
      .map_err(|e| format!("{who}: data.cmrk4: {e}"))?;                         // every form has its own name
    (decode_ch_stream(&b)?, total_subs)                                         // unpacked
  } else if dir.join("data.mrk4").is_file() {                                   // not packed, one mark a stream
    let b = stat::read(dir.join("data.mrk4"))                                   // blocks begin only in the packed forms
      .map_err(|e| format!("{who}: data.mrk4: {e}"))?;                          // rights can be missing on one file only
    (b, total_subs)                                                             // one mark a stream
  } else if dir.join("data.cmrk3").is_file() {                                  // packed, one mark a column
    let b = stat::read(dir.join("data.cmrk3"))                                  // marks for whole columns: before version 25
      .map_err(|e| format!("{who}: data.cmrk3: {e}"))?;                         // the older of the two packed forms
    (decode_ch_stream(&b)?, num_cols)                                           // unpacked
  } else if dir.join("data.mrk3").is_file() {                                   // not packed, one mark a column
    let b = stat::read(dir.join("data.mrk3"))                                   // the oldest of them
      .map_err(|e| format!("{who}: data.mrk3: {e}"))?;                          // the last form that is tried
    (b, num_cols)                                                               // one mark a column
  } else {                                                                      // none of the four
    return Err(format!("{who}: missing compact mark file in {}",                // a part cannot be read without
      dir.display())); };                                                       // the directory names the part
  let rec_u64s = stride_subs * 2 + 1;                                           // two numbers for each, then the rows
  let rec_bytes = rec_u64s * 8;                                                 // bytes of a granule's record
  if rec_bytes == 0 || raw.len() % rec_bytes != 0 {                             // cut, or another count of streams
    return Err(format!("{who}: compact marks len {} % {rec_bytes} != 0",        // so no number in it can be trusted
      raw.len())); }                                                            // both lengths
  let n_marks = raw.len() / rec_bytes;                                          // one record for each granule
  let mut per_sub = vec![Vec::with_capacity(n_marks); stride_subs];             // turned round: by stream, then granule
  let mut rg_rows = Vec::with_capacity(n_marks);                                // rows of each granule
  for g in 0..n_marks {                                                         // record by record
    let base = g * rec_bytes;                                                   // its first byte
    let rows = u64::from_le_bytes(                                              // the last number of it
      raw[base + stride_subs * 16..base + rec_bytes].try_into().unwrap());      // behind all places
    if rows == 0 { continue; }                                                  // drop trailing final mark
    rg_rows.push(rows as i64);                                                  // a count of rows
    for s in 0..stride_subs {                                                   // each place
      let co = u64::from_le_bytes(                                              // where the packed block starts
        raw[base + s * 16..base + s * 16 + 8].try_into().unwrap());             // the first of the two
      let uo = u64::from_le_bytes(                                              // where the values start in it once unpacked
        raw[base + s * 16 + 8..base + s * 16 + 16].try_into().unwrap());        // the second
      per_sub[s].push(Mark { comp_off: co, uncomp_off: uo, rows }); } }         // the rows are the same for all of them
  let per_col = !dir.join("data.cmrk4").is_file()                               // .mrk4 marks every stream
    && !dir.join("data.mrk4").is_file();                                        // .mrk3 marks every column
  Ok((per_sub.into_iter().map(Arc::new).collect(), rg_rows, per_col)) }         // shared by the readers
/// One key item, as the primary index stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]                                    // small enough to pass by value
enum PkItem {                                                                   // what one index entry holds, in key order
  Col(usize, usize),                                                            // (column, bytes): L orders it the same way
  Skip(usize),                                                                  // fixed bytes that only step the walk
  Str, }                                                                        // a varint length, then the bytes
impl PkItem {                                                                   // stepping over an entry
  /// Bytes this item takes at the head of `b`; None past the end.
  fn width(self, b: &[u8]) -> Option<usize> {                                   // measured, never assumed
    let w = match self {                                                        // by storage
      Self::Col(_, w) | Self::Skip(w) => w,                                     // the type gives it
      Self::Str => {                                                            // the entry gives it
        let mut p = 0;                                                          // cursor within b
        read_ch_str(b, &mut p).ok()?;                                           // length and bytes, checked
        p } };                                                                  // both together
    (w <= b.len()).then_some(w) } }                                             // a cut entry has no width
/// The stored columns of a table's DDL: name, type, and what it says a row
/// without the column holds. Empty when it is no DDL as the server stores it.
fn ddl_cols(sql: &str) -> Vec<(String, ChType, &str)> {                         // in the table's order
  let body = sql.find("\n(\n").and_then(|a| sql[a..].find("\n)\nENGINE = ")     // the list in brackets
    .map(|n| &sql[a + 3..a + n])).unwrap_or("");                                // newlines in names are escaped
  let mut out = Vec::new();                                                     // indexes and the like are left out
  for item in split_top(body, b',') {                                           // one a line
    let words = split_top(item, b' ');                                          // name, type, then the clauses
    let (Some((nm, _)), Some(ty)) = (words.first().and_then(|w|                 // columns are quoted
      quoted_name(w.strip_prefix('`')?, b'`')), words.get(1))                   // PROJECTION is not
      else { continue; };                                                       // not a column
    let clause = words.get(2).copied().unwrap_or("");                           // DEFAULT, ALIAS, CODEC and so on
    if clause == "ALIAS" || clause == "EPHEMERAL" { continue; }                 // never in the files
    out.push((nm,                                                               // without the quotes and their escapes
      ChType::parse(ty), clause)); }                                            // by the parser of the parts
  out }                                                                         // the table's schema
/// The part as the table has it now: columns the table dropped are left out,
/// and those added since it was written are there without streams.
/// `last`: the table's last mutation, and its last one that renames a column.
/// A part that a rename has not reached cannot be read by name at all: the new
/// name may be missing, or be that of a column which was dropped.  A replicated
/// table keeps its mutations elsewhere; there a column that only the part has
/// shows that some ALTER has not reached it.
pub fn conform(mt: &Arc<MtPart>, sql: Option<&str>, last: &dyn Fn() -> Ages,    // sql: the table's DDL
  who: &str) -> Result<Arc<MtPart>, String> {                                   // the part itself, when nothing changed
  let want = sql.map(ddl_cols).unwrap_or_default();                             // empty: the part speaks for itself
  if !want.is_empty() {                                                         // a table that says nothing cannot differ
    let ((any, renamed), at) = (last(), part_version(&mt.dir));                 // what was asked of the parts, and what this one has seen
    let more = mt.cols.iter().find(|&c| !want.iter().any(|w| w.0 == *c));       // a column that the table has no more, or has under another name
    if renamed > at || more.is_some() && any <= at {                            // in a drop that waits, and that a file here tells of, nothing is unclear
      return Err(format!(concat!("{}: nyi: {}: an ALTER of the table has ",     // never a guess which column is meant
        "not reached this part{}"), who, mt.dir.display(),                      // the server will rewrite it
        more.map_or(String::new(), |c| format!(" with column {c}")))); } }      // the name that shows it, when there is one
  let mut named = false;                                                        // does the table name an enum's numbers in its own way?
  for (nm, ty, _) in &want {                                                    // columns that both have
    let Some(c) = mt.cols.iter().position(|n| n == nm) else { continue; };      // where the part has it
    match ty.renames(&mt.types[c]) {                                            // an ALTER of an enum rewrites no part
      None => {}                                                                // the same names, or no enum
      Some(true) => named = true,                                               // names added or changed: those of the table count
      Some(false) => return Err(format!(                                        // a number without a name there
        "{who}: nyi: {}: the table's enum {nm} lacks a value of the part",      // the server rewrites a part before it drops a value
        mt.dir.display())), } }                                                 // which part
  if !named && (want.is_empty()                                                 // nothing to change:
    || want.iter().map(|w| &w.0).eq(&mt.cols)) {                                // the common case
    return Ok(Arc::clone(mt)); }                                                // types are compared by the caller
  let mut p = MtPart { cols: vec![], types: vec![], subs: vec![],               // filled in the table's order
    col_bytes: vec![], pk_bounds: HashMap::new(), pk_lead: None,                // keyed by the new positions
    ..(**mt).clone() };                                                         // files, marks and rows are the same
  for (ci, (nm, ty, clause)) in want.into_iter().enumerate() {                  // ci: the new position
    if let Some(c) = mt.cols.iter().position(|n| *n == nm) {                    // the part has it
      let own = ty.renames(&mt.types[c]).is_none();                             // whose names count for an enum
      p.types.push(if own { mt.types[c].clone() } else { ty });                 // as it is stored here, or with the table's names
      p.subs.push(mt.subs[c].clone());                                          // its streams
      p.col_bytes.push(mt.col_bytes[c]);                                        // and their size
      if mt.pk_lead == Some(c) { p.pk_lead = Some(ci); }                        // still the first key column
      if let Some(b) = mt.pk_bounds.get(&c) {                                   // and its bounds
        p.pk_bounds.insert(ci, b.clone()); }                                    // under its new position
    } else if clause == "DEFAULT" || clause == "MATERIALIZED"                   // an expression over the row
      || last().0 > part_version(&mt.dir) {                                     // or a mutation that would have filled it
      return Err(format!("{who}: nyi: {} lacks column {nm}",                    // never a guess
        mt.dir.display()));                                                     // the mark belongs to that one
    } else {                                                                    // added since
      p.types.push(ty);                                                         // the table's type
      p.subs.push(ColSubstreams { names: vec![], indices: vec![],               // no streams: every row
        is_sparse: false, string_v1: false });                                  // is the type's default
      p.col_bytes.push((0, 0)); }                                               // nothing to read
    p.cols.push(nm); }                                                          // the table's name
  Ok(Arc::new(p)) }                                                             // shares the marks and dictionaries
/// The last mutation that a part has been through.
fn part_version(dir: &Path) -> u64 {                                            // dir: the part
  dir.file_name().and_then(|n| n.to_str())                                      // all is in its name
    .and_then(|n| parse_part_name(n, PathBuf::new()))                           // blocks, level, mutation
    .map_or(0, |p| p.mutation.max(p.min_blk)) }                                 // a part is written after every mutation of a lower number
/// The highest number of a mutation in the table's directory, and of one that
/// renames a column.
pub type Ages = (u64, u64);                                                     // 0: there is none
pub fn last_mutation(tbl: &Path) -> Ages {                                      // a file for each, which holds its text
  let Ok(rd) = std::fs::read_dir(tbl) else { return (u64::MAX, u64::MAX); };    // unknown: then every part may lack one
  rd.flatten().filter_map(|e| {                                                 // one entry
    let n: u64 = e.file_name().to_str()?.strip_prefix("mutation_")?             // whose name has the number
      .strip_suffix(".txt")?.parse().ok()?;                                     // anything else in the directory is none
    let renames = stat::text(e.path())                                          // its commands, as the server writes them
      .map_or(true, |t| t.contains("RENAME COLUMN"));                           // one that cannot be read may be one
    Some((n, if renames { n } else { 0 }))                                      // 0: it says nothing about names
  }).fold((0, 0), |a, b| (a.0.max(b.0), a.1.max(b.1))) }                        // the last of each kind counts
/// Width of `f(column)`; None for any other expression, whose type (and so
/// whose width) this file does not know.
fn pk_fn_width(expr: &str, cols: &HashMap<&str, usize>, types: &[ChType])       // key text
  -> Option<usize> {                                                            // bytes in the index
  let (f, arg) = expr.strip_suffix(')')?.split_once('(')?;                      // the whole item is one call
  let ty = &types[*cols.get(arg)?];                                             // of one bare column
  let plain = ty.fixed_wire_width().is_some()                                   // not Nullable: it adds a flag byte
    || *ty == ChType::String;                                                   // hashes take strings too
  let day = matches!(ty, ChType::Date | ChType::DateTime);                      // other times change the result type
  match f {                                                                     // by result type
    "intHash32" | "xxHash32" if plain => Some(4),                               // UInt32
    "intHash64" | "sipHash64" | "cityHash64" | "xxHash64" | "farmHash64"        // the 64-bit hashes
    | "metroHash64" if plain => Some(8),                                        // UInt64
    "toDate" | "toStartOfWeek" | "toStartOfMonth" if day => Some(2),            // Date
    "toYYYYMM" | "toUnixTimestamp" | "toStartOfDay" | "toStartOfHour"           // UInt32, or
    | "toStartOfMinute" if day => Some(4),                                      // DateTime
    _ => None, } }                                                              // unknown: no bounds
/// The key's items, and whether one of them could not be sized.
fn parse_pk_items(sql: &str, cols: &[String], types: &[ChType])                 // DDL and the part's schema
  -> (Vec<PkItem>, bool) {                                                      // (items, stopped early)
  let mut out = Vec::new();                                                     // the sized prefix
  let sort = key_clause(sql, "ORDER BY");                                       // the order rows are stored in
  let Some(key) = key_clause(sql, "PRIMARY KEY").or(sort) else {                // the indexed prefix of it
    return (out, false); };                                                     // no key: no index to read
  let sort = split_top(sort.unwrap_or(key), b',');                              // to compare item by item
  let col_map: HashMap<&str, usize> = cols.iter().enumerate()                   // name to position
    .map(|(i, n)| (n.as_str(), i)).collect();                                   // in this part
  for (i, tok) in split_top(key, b',').into_iter().enumerate() {                // in key order
    if sort.get(i) != Some(&tok) { return (out, true); }                        // DESC is only in ORDER BY
    let nm = match tok.strip_prefix('`') {                                      // a quoted name
      Some(t) => quoted_name(t, b'`').map(|q| q.0),                             // a name in backquotes can hold anything
      None => None,                                                             // or a bare one
    }.unwrap_or_else(|| tok.to_string());                                       // or an expression
    let item = match col_map.get(nm.as_str()) {                                 // a column, or an expression
      Some(&ci) => match &types[ci] {                                           // a column: by type
        ChType::String => Some(PkItem::Str),                                    // measured in the entry
        ChType::LowCardinality(t) if **t == ChType::String =>                   // stored as plain strings
          Some(PkItem::Str),                                                    // so measured alike
        t => t.fixed_wire_width().map(|w|                                       // None for Nullable and unknown types
          if t.is_string_like() || *t == ChType::Uuid {                         // no L order on these bytes
            PkItem::Skip(w)                                                     // step over, no bounds
          } else { PkItem::Col(ci, w) }), },                                    // bounds in L's own order
      None => pk_fn_width(tok, &col_map, types).map(PkItem::Skip), };           // a call of known width
    let Some(item) = item else { return (out, true); };                         // no width: the walk cannot pass it
    out.push(item); }                                                           // sized
  (out, false) }                                                                // every item sized
/// A table's definition: its text, and the file with the state it was read in,
/// by which L sees that it was altered. A folder without one has the place
/// where it would be, so that one made later is seen as well.
#[derive(Default)]                                                              // a path too short for a table has no such place
pub struct Def {                                                                // as the server's metadata has it
  pub sql: Option<String>, pub at: PathBuf, pub id: Vec<i64>, }                 // id: -90! of at; empty without a file
/// A definition that cannot be read may be this table's: then none that is
/// found leaves that open, and the first such error is the answer.
fn find_store_sql(canon: &Path, uuid: &str, who: &str)                          // scan store/*/*/*.sql for uuid
  -> Result<Option<Def>, String> {                                              // None: a table without its server
  let Some(store) = canon.parent().and_then(|p| p.parent()).filter(|s|          // the directory of all tables' data
    !uuid.is_empty() && s.file_name().is_some_and(|n| n == "store"))            // only an Atomic layout
    else { return Ok(None) };                                                   // no other one names tables by their uuid
  let own = format!("ATTACH TABLE _ UUID '{uuid}'");                            // a view names its target's uuid too
  let mut bad = None;                                                           // the first that is there and cannot be read
  fn note<T>(r: Result<Option<T>, String>, bad: &mut Option<String>)            // what could be read
    -> Option<T> { r.unwrap_or_else(|e| { bad.get_or_insert(e); None }) }       // the scan goes on
  let ls = |p: &Path, bad: &mut Option<String>| note(absent(                    // the entries of a directory
    std::fs::read_dir(p), p, who), bad).into_iter().flatten().flatten();        // a file has none
  for e1 in ls(store, &mut bad) {                                               // the first letters of the uuids
    for e2 in ls(&e1.path(), &mut bad) {                                        // one directory for each database, among the tables
      for f in ls(&e2.path(), &mut bad) {                                       // the definitions in it
        let p = f.path();                                                       // one file
        if p.extension().is_none_or(|x| x != "sql") { continue; }               // other files lie there, too
        match note(def_if(&p, who), &mut bad) {                                 // its text
          Some(d) if d.sql.as_ref().is_some_and(|t| t.starts_with(&own))        // the table's own DDL
            => return Ok(Some(d)),                                              // the others need not be read
          _ => {} } } } }                                                       // another table's
  bad.map_or(Ok(None), Err) }                                                   // not here for certain, or not known
fn def_if(p: &Path, who: &str) -> Result<Option<Def>, String> {                 // None: no such file
  use std::io::Read;                                                            // read_to_end
  let Some((mut f, st)) = absent(stat::open(p), p, who)?                        // one open file gives the text and its state
    else { return Ok(None) };                                                   // nothing has that name
  let mut b = vec![]; f.read_to_end(&mut b)                                     // the state came first: a later change is seen
    .map_err(|e| format!("{who}: {}: {e}", p.display()))?;                      // a disk can fail
  let id = stat::key_of(&p.to_string_lossy(), &st).1.to_vec();                  // too young a file equals no other state
  let sql = Some(String::from_utf8_lossy(&b).into_owned());                     // a comment in it can hold any byte
  Ok(Some(Def { sql, at: p.to_path_buf(), id })) }                              // names and types are what is read of it
/// The definition of the table whose directory is `tbl`, from the server's
/// metadata. One that is there and cannot be read is an error: without it the
/// columns that were added after a part was written would be missing without a
/// word.
pub fn table_def(tbl: &Path, who: &str) -> Result<Def, String> {                // sql None: the parts stand alone
  // .../data/<db>/<table> -> .../metadata/<db>/<table>.sql
  let near = |t: &Path| { let (db, nm) = (t.parent()?, t.file_name()?);         // the last two names
    let mut f = nm.to_owned(); f.push(".sql");                                  // a name can hold a dot
    Some(db.parent()?.parent()?.join("metadata").join(db.file_name()?)          // beside data/
      .join(f)) };                                                              // None: a path too short for that
  // .../store/<pfx>/<uuid> -> the .sql under store/ that names the uuid
  let mut none = Def::default();                                                // for a table without a definition
  let real = absent(std::fs::canonicalize(tbl), tbl, who)?;                     // a short path, or the server's link
  for t in [Some(tbl), real.as_deref()].into_iter().flatten() {                 // as the user named it, then by its real name
    let Some(p) = near(t) else { continue };                                    // no such place
    if let Some(d) = def_if(&p, who)? { return Ok(d); }                         // found
    none.at = p; }                                                              // where one would be
  let Some(real) = real else { return Ok(none) };                               // the table went away meanwhile
  let uuid = real.file_name().and_then(|n| n.to_str()).unwrap_or("");           // the table's own
  Ok(find_store_sql(&real, uuid, who)?.unwrap_or(none)) }                       // a scan, so last
/// The text of one key clause of the table engine. Stored DDL puts ENGINE and
/// each of its clauses on a line of its own, and a newline inside a quoted
/// string is written escaped, so an ORDER BY in a projection, a comment or a
/// default never matches.
fn key_clause<'a>(sql: &'a str, kw: &str) -> Option<&'a str> {                  // kw: ORDER BY or PRIMARY KEY
  let engine = &sql[sql.find("\nENGINE = ")?..];                                // past the column list
  let line = engine.lines().find_map(|l| l.strip_prefix(kw))?.trim();           // the clause's whole line
  match line.strip_prefix('(').and_then(|l| l.strip_suffix(')')) {              // a tuple, by its outer pair
    Some(t) if t.bytes().try_fold(0, |d, c| match c {                           // is that one pair?
      b'(' => Some(d + 1),                                                      // opens inside
      b')' if d == 0 => None,                                                   // closed early: (a) + (b)
      b')' => Some(d - 1),                                                      // closes inside
      _ => Some(d),                                                             // any other byte
    }) == Some(0) => Some(t),                                                   // the items without the pair
    _ => Some(line), } }                                                        // one bare item
/// Parse `primary.cidx` or `primary.idx` into per-granule `[min, max]` wire
/// bytes for the key columns. A key item without a known width gives none:
/// entries vary in length, so a guessed row width reads another entry's bytes.
fn load_primary_bounds(dir: &Path,                                              // least and greatest of the key in each granule
  pk_items: &[PkItem], unknown_tail: bool, n_granules: usize,                   // the key's columns, and what cannot be read of it
) -> HashMap<usize, Vec<(Option<Vec<u8>>, Option<Vec<u8>>)>> {                  // empty: L then reads the granules it might have passed over
  let mut bounds = HashMap::new();                                              // by column
  if unknown_tail || pk_items.is_empty() || n_granules == 0 {                   // nothing this can size
    return bounds; }                                                            // no bounds: every granule is read
  let raw = if dir.join("primary.cidx").is_file() {                             // packed or not
    let Ok(b) = stat::read(dir.join("primary.cidx")) else { return bounds; };   // without it only speed is lost
    let Ok(d) = decode_ch_stream(&b) else { return bounds; };                   // the same when it is damaged
    d                                                                           // the entries, end to end
  } else if dir.join("primary.idx").is_file() {                                 // an older part
    let Ok(b) = stat::read(dir.join("primary.idx")) else { return bounds; };    // without it only speed is lost
    b                                                                           // packing of the key can be off
  } else {                                                                      // a table without a key
    return bounds; };                                                           // has nothing to give
  // Every item's bytes at every entry, each entry measured as it is passed.
  let mut item_vals: Vec<Vec<&[u8]>> = vec![Vec::new(); pk_items.len()];        // [item][entry]
  let mut off = 0usize;                                                         // start of the next item
  while off < raw.len() && item_vals[0].len() <= n_granules {                   // one entry a turn
    for (vals, it) in item_vals.iter_mut().zip(pk_items) {                      // in key order
      let Some(w) = it.width(&raw[off..]) else { return bounds; };              // cut short: no bounds
      vals.push(&raw[off..off + w]);                                            // kept as wire bytes
      off += w; } }                                                             // on to the next item
  let n_entries = item_vals[0].len();                                           // one per granule, and the last row
  if off != raw.len() || n_entries < n_granules { return bounds; }              // not this part's index
  // Granule g has exact bounds on item k iff all prefix items 0..k are equal
  // at entry g and entry g+1 (and entry g+1 exists).
  for (k, &it) in pk_items.iter().enumerate() {                                 // each column of the key
    let PkItem::Col(ci, _) = it else { continue; };                             // not an expression, and which way it is sorted
    let mut gvec = Vec::with_capacity(n_granules);                              // a pair for each granule
    for g in 0..n_granules {                                                    // granule by granule
      let has_hi = g + 1 < n_entries;                                           // the last granule can have no entry behind it
      let prefix_eq = has_hi                                                    // the columns in front must not change in it
        && (0..k).all(|p| item_vals[p][g] == item_vals[p][g + 1]);              // or this one starts again somewhere inside
      if k == 0 {                                                               // the first column is sorted throughout
        let mn = Some(item_vals[0][g].to_vec());                                // its value in the first row
        let mx = if has_hi { Some(item_vals[0][g + 1].to_vec()) }               // the next granule's first value is an upper bound
          else { None };                                                        // not known for the last one
        gvec.push((mn, mx));                                                    // one or both
      } else if prefix_eq {                                                     // a later one, sorted within this granule
        gvec.push((Some(item_vals[k][g].to_vec()),                              // its first value
          Some(item_vals[k][g + 1].to_vec())));                                 // and the next granule's
      } else {                                                                  // it is not sorted here
        gvec.push((None, None)); } }                                            // so nothing is known
    bounds.insert(ci, gvec); }                                                  // the bounds of this column
  bounds }                                                                      // a column that is missing here has no bounds
/// The unpacked size of each compressed file of the part, from the list that
/// the server keeps in checksums.txt.  Empty when that cannot be read: only
/// the estimate of a read's memory is worse then.
fn unpacked(dir: &Path) -> HashMap<String, i64> {                               // file name to bytes
  let list = || {                                                               // None: not a list of this form
    let b = stat::read(dir.join("checksums.txt")).ok()?;                        // some hundred bytes, whatever the part's size
    let b = decode_ch_stream(b.strip_prefix(                                    // the list itself is packed
      b"checksums format version: 4\n")?).ok()?;                                // another form is no list for us
    let (mut out, mut pos) = (HashMap::new(), 0);                               // pos: the next byte of the list
    for _ in 0..read_varuint(&b, &mut pos).ok()? {                              // a damaged count ends at the end of the bytes
      let name = read_ch_str(&b, &mut pos).ok()?.to_vec();                      // of a file, or of a projection
      read_varuint(&b, &mut pos).ok()?;                                         // its size on disk
      let packed = *b.get(pos + 16)?;                                           // behind the hash of the file
      pos += 17;                                                                // to the size, or to the next name
      if packed == 0 { continue; }                                              // the file is as it was written
      let n = read_varuint(&b, &mut pos).ok()?;                                 // what its blocks unpack to
      pos += 16;                                                                // the hash of that
      out.insert(String::from_utf8(name).ok()?,                                 // streams are asked for by name
        n.min(1 << 50) as i64); }                                               // a damaged size stays small enough to add up
    Some(out) };                                                                // every file was read
  list().unwrap_or_default() }                                                  // a part without the list can still be read
/// Open one MergeTree part directory (metadata only — zero `.bin` read,
/// unless a DELETE left a row mask).
pub fn open_part(dir: &Path, sql: Option<&str>, who: &str)                      // sql: the table's DDL, for the key
  -> Result<MtPart, String> {                                                   // as the part was written
  let count = dir.join("count.txt");                                            // every part has this file
  let rows: i64 = stat::text(&count)                                            // the first thing opened, so a missing part shows here
    .map_err(|e| format!("{who}: {}: {e}", count.display()))?                   // which part
    .trim().parse().map_err(|_| format!("{who}: bad count.txt"))?;              // a number and nothing else
  let (mut cols, mut types) =                                                   // every column in the files
    parse_columns_txt(&dir.join("columns.txt"), who)?;                          // hidden ones leave below
  let (sparse, string_v1) = parse_serialization_json(                           // the columns with rows left out
    &dir.join("serialization.json"), who)?;                                     // how each column is stored
  if let Some(n) = sparse.iter().find(|n| !cols.contains(n)) {                  // two files of one part disagree
    return Err(format!("{who}: {}: damaged file: no column {n:?}",              // its values would be read as plain
      dir.join("serialization.json").display())); }                             // which file
  let sub_map = text_if(&dir.join("columns_substreams.txt"), who)?              // the server's own list
    .as_deref().map(parse_substreams_txt);                                      // None for an older part: names by rule
  let mut subs = Vec::with_capacity(cols.len());                                // by column, the hidden ones too
  let mut flat_idx = 0usize;                                                    // streams counted over all columns, as the marks are
  for (ci, name) in cols.iter().enumerate() {                                   // in file order: marks follow it
    let is_sp = sparse.contains(name);                                          // else every row is there
    let snames = if let Some(ref m) = sub_map {                                 // the part says it itself
      m.get(name).cloned().unwrap_or_else(|| vec![name.clone()])                // a column added later has its own name only
    } else {                                                                    // before that file existed
      default_substreams(name, &types[ci], is_sp, string_v1) };                 // by the type
    let has_size = snames.iter().any(|s| s.ends_with(".size"));                 // strings in two streams
    let own = snames.iter()                                                     // streams the readers place
      .filter(|s| !s.ends_with(".dict_prefix")).count();                        // Compact lists that one apart
    if own != default_substreams(name, &types[ci], is_sp, has_size).len()       // the readers count on them
      && !matches!(types[ci].unwrap_inner(), ChType::Unsupported(_)) {          // never read, any number
      return Err(format!("{who}: {}: column {name} lists {own} streams",        // a damaged list
        dir.display())); }                                                      // a table can mix parts of both kinds
    let mut indices = Vec::with_capacity(snames.len());                         // where its marks are in a Compact part
    for _ in 0..snames.len() { indices.push(flat_idx); flat_idx += 1; }         // one after another
    subs.push(ColSubstreams { names: snames, indices, is_sparse: is_sp,         // all that a reader asks for
      string_v1: has_size }); }                                                 // lengths kept apart from the text
  let raw = unpacked(dir);                                                      // from the part's list of files
  let size = |f: &str| {                                                        // (packed, unpacked), or zeros for no file
    let n = std::fs::metadata(dir.join(f)).map_or(0, |m| m.len() as i64);       // streams of one table can be left out
    (n, raw.get(f).copied().unwrap_or(n.saturating_mul(3))) };                  // three to one is the usual packing
  let is_compact = dir.join("data.bin").is_file();                              // one file for all columns
  let mut seed_marks: HashMap<String, Arc<Vec<Mark>>> = HashMap::new();         // marks read here are not read again
  let (kind, rg_rows, mut col_bytes) = if is_compact {                          // mut: hidden columns go below
    let (marks, rgs, per_col) =                                                 // the only file that gives the rows
      read_compact_marks(dir, flat_idx, cols.len(), who)?;                      // streams, or columns
    if per_col {                                                                // the column's one mark
      for (ci, s) in subs.iter_mut().enumerate() { s.indices = vec![ci]; } }    // not a stream's number
    let (packed, whole) = size("data.bin");                                     // of all columns together
    let each = packed / cols.len().max(1) as i64;                               // spread evenly: the file does not say more
    let data_bin = dir.join("data.bin");                                        // every stream of the part
    (PartKind::Compact { data_bin, marks, per_col }, rgs,                       // no stream sizes
      vec![(each, whole); cols.len()])                                          // whole: no column is larger, and such a part is small
  } else {                                                                      // a file for each stream
    // Wide part: read the first column's first substream mark file to get
    // exact granule row counts without opening any other mark file!
    let marks = |n: &&String| ["cmrk2", "mrk2"].iter()                          // a JSON or an empty tuple has no file of its name
      .any(|x| dir.join(format!("{n}.{x}")).is_file());                         // packed or not
    let first = || subs.iter().filter_map(|c| c.names.first());                 // a stream of each column
    let rgs = if let Some(s0) = first().find(marks).or(first().next()) {        // any column's rows do
      let m = read_wide_marks(dir, s0, who)?;                                   // its marks tell the granules
      let r: Vec<i64> = m.iter().filter(|x| x.rows > 0)                         // the last mark can be an end mark without rows
        .map(|x| x.rows as i64).collect();                                      // rows_sum checks them later
      seed_marks.insert(s0.clone(), Arc::new(m));                               // the first query needs them
      r                                                                         // rows of each granule
    } else {                                                                    // no column was ever written
      Vec::new() };                                                             // so there is nothing to read
    let mut cbytes = Vec::with_capacity(cols.len());                            // the size of each column
    for cs in &subs {                                                           // over its streams
      cbytes.push(cs.names.iter().map(|sn| size(&format!("{sn}.bin")))          // each has a file, named after it
        .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1))); }                        // a stream without one adds nothing
    (PartKind::Wide, rgs, cbytes) };                                            // exact sizes
  if let Some(r) = rg_rows.iter().find(|&&r| r > u32::MAX as i64) {             // positions are four bytes
    return Err(format!("{who}: {}: nyi: a granule of {r} rows",                 // and would wrap
      dir.display())); }                                                        // the others may still be good
  if crate::args::rows_sum(&rg_rows) != Some(rows) {                            // lanes are written by these counts
    return Err(format!("{who}: {}: marks do not add up to count.txt",           // so they must agree
      dir.display())); }                                                        // so the damage can be found
  // Columns the server keeps for itself are not the table's.
  let mut mask = None;                                                          // set by a DELETE that left rows
  for hidden in ["_row_exists", "_block_number", "_block_offset"] {             // none is in the DDL
    let Some(c) = cols.iter().position(|n| n == hidden) else { continue; };     // usually absent
    let cs: ColSubstreams = subs.remove(c);                                     // its streams
    if hidden == "_row_exists" { mask = Some(cs); }                             // the only one that matters here
    (cols.remove(c), types.remove(c), col_bytes.remove(c)); }                   // every list stays in step
  let (pk_items, unknown_tail) = sql.map_or((vec![], false),                    // no DDL, no key
    |s| parse_pk_items(s, &cols, &types));                                      // positions after the removal
  let pk_lead = match pk_items.first() {                                        // is the part sorted by a column?
    Some(&PkItem::Col(ci, _)) => Some(ci),                                      // a plain column, not an expression
    _ => None, };                                                               // no key, or one that is not understood
  let pk_bounds = load_primary_bounds(dir, &pk_items, unknown_tail,             // empty when anything about the key is unclear
    rg_rows.len());                                                             // one pair a granule
  let mut mt = MtPart {                                                         // all but the deleted rows
    dir: dir.to_path_buf(), rows, cols, types, subs,                            // what the part holds
    stored: rg_rows.clone(), live: vec![None; rg_rows.len()], rg_rows,          // every row seen, so far
    kind, pk_bounds, pk_lead, col_bytes,                                        // layout and planning facts
    wide_marks: Arc::new(Lock::new(seed_marks)),                                // one stream's marks are read
    lc_dicts: Arc::new(Lock::new(HashMap::new())), };                           // none read yet
  if let Some(cs) = mask { mt.apply_row_mask(&cs, who)?; }                      // after a DELETE only
  Ok(mt) }                                                                      // ready to plan and read
/// A column's file stem: every byte but letters, digits and `_` as `%XX`.
fn file_stem(name: &str) -> String {                                            // as the server names its files
  name.bytes().map(|b| if b.is_ascii_alphanumeric() || b == b'_' {              // kept as it is
    (b as char).to_string() } else { format!("%{b:02X}") }).collect() }         // or escaped
/// The streams of a column in the order they are written, for parts without a
/// list of them. A sparse column stores its nulls as absent rows.
fn default_substreams(name: &str, ty: &ChType, sparse: bool, string_v1: bool)   // what older servers did not write down
  -> Vec<String> {                                                              // file stems
  let stem = file_stem(name);                                                   // not the bare name
  let of = |s: &str| format!("{stem}.{s}");                                     // a stream beside the data
  let mut v = Vec::new();                                                       // in write order
  if sparse { v.push(of("sparse.idx")); }                                       // positions of the stored rows
  if matches!(ty, ChType::LowCardinality(_)) { v.push(of("dict")); }            // dictionaries, then codes
  else {                                                                        // plain values
    if ty.is_nullable() && !sparse { v.push(of("null")); }                      // one flag a row
    if string_v1 && *ty.unwrap_inner() == ChType::String {                      // lengths kept apart
      v.push(of("size")); } }                                                   // eight bytes each
  v.push(stem);                                                                 // the data is last
  v }                                                                           // never empty
// ── Coalesced compressed-block cursor over a MergeTree substream ────────────
const IO_WIN: usize = 1 << 20;                                                  // 1 MiB read-ahead window
/// Streaming reader over one `.bin` file for a contiguous range of granules.
/// Decompresses each CompressedWriteBuffer block at most once!
pub struct SubstreamCursor {                                                    // one stream of one column, read forwards
  file: Option<Arc<File>>,                                                      // shared descriptor; None for bytes in memory
  file_len: u64,                                                                // 0 for bytes in memory
  blk_comp_off: u64,                                                            // where the block in raw starts in the file
  blk_next_off: u64,                                                            // where the one after it starts
  raw: Vec<u8>,                                                                 // the block, unpacked
  pos: usize,                                                                   // the next byte to give out
  comp_buf: Vec<u8>,                                                            // a block that is larger than the window
  io_buf: Vec<u8>,                                                              // the window: one call for many small blocks
  io_off: u64,                                                                  // where it starts in the file
  io_len: usize, }                                                              // how much of it is filled
impl SubstreamCursor {                                                          // seek first, then read
  fn from_file(file: Option<Arc<File>>, file_len: u64) -> Self {                // at no position
    Self { file, file_len, blk_comp_off: u64::MAX, blk_next_off: 0,             // no block decoded
      raw: Vec::new(), pos: 0, comp_buf: Vec::new(),                            // buffers grow with use
      io_buf: Vec::new(), io_off: u64::MAX, io_len: 0 } }                       // nothing read
  /// The same file for another stream of a Compact part, at no position.
  pub fn fresh(&self) -> Self {                                                 // opens nothing
    Self::from_file(self.file.clone(), self.file_len) }                         // the descriptor is shared
  /// A cursor over bytes that are not in compressed blocks.
  pub fn mem(raw: Vec<u8>) -> Self {                                            // ends where they end
    Self { raw, ..Self::from_file(None, 0) } }                                  // no block to load after them
  /// The current position, as a mark.
  fn mark(&self) -> Mark {                                                      // rows are not known here
    Mark { comp_off: self.blk_comp_off,                                         // this block
      uncomp_off: self.pos as u64, rows: 0 } }                                  // this byte
  fn pread(&self, dst: &mut [u8], off: u64) -> Result<(), String> {             // whole or an error
    self.file.as_ref().ok_or("no file")?.read_exact_at(dst, off)                // position is not shared
      .map_err(|e| format!("ch bin io @{off}: {e}")) }                          // with the offset it failed at
  pub fn open(path: &Path, who: &str) -> Result<Self, String> {                 // one stream of a Wide part
    let (file, m) = stat::open(path)                                            // the caller holds it for all its granules
      .map_err(|e| format!("{who}: {}: {e}", path.display()))?;                 // a stream that columns_substreams.txt promised
    Ok(Self::from_file(Some(Arc::new(file)), m.len())) }                        // the length now bounds every read
  #[inline]                                                                     // mostly a compare
  fn ensure_io(&mut self, off: u64, need: usize) -> Result<bool, String> {      // is [off, off+need) in the window? false: it does not fit in one
    if off >= self.io_off                                                       // behind the start
      && (off - self.io_off) + need as u64 <= self.io_len as u64 {              // and before the end
      return Ok(true); }                                                        // nothing to read
    if need > IO_WIN || off + need as u64 > self.file_len { return Ok(false); } // the caller reads it by itself
    let want = IO_WIN.min((self.file_len - off) as usize);                      // a full window, or up to the end
    if self.io_buf.len() < want { self.io_buf.resize(want, 0); }                // it grows once
    let mut buf = std::mem::take(&mut self.io_buf);                             // lent to pread
    let res = self.pread(&mut buf[..want], off);                                // one window ahead
    self.io_buf = buf;                                                          // back, read or not
    res?;                                                                       // then the error, if any
    self.io_off = off;                                                          // only now, after a read that worked
    self.io_len = want;                                                         // as much
    Ok(true) }                                                                  // the bytes are there
  pub fn seek_mark(&mut self, mark: Mark, zs: &mut Zs) -> Result<(), String> {  // to where a granule starts
    if mark.comp_off == self.file_len && mark.uncomp_off == 0 {                 // a stream with no bytes from here
      self.raw.clear();                                                         // nothing decoded
      (self.blk_comp_off, self.blk_next_off) = (u64::MAX, self.file_len);       // a read past it fails
    } else if self.blk_comp_off != mark.comp_off {                              // another block than the last
      self.load_block(mark.comp_off, zs)?; }                                    // else the block is unpacked already
    self.pos = mark.uncomp_off as usize;                                        // inside the unpacked block
    if self.pos > self.raw.len() {                                              // a mark from another file, or a damaged one
      return Err(format!("mark uncomp_off {} > block len {}",                   // both numbers
        self.pos, self.raw.len())); }                                           // so no index below can be out of bounds
    Ok(()) }                                                                    // at the first byte of the granule
  fn load_block(&mut self, off: u64, zs: &mut Zs) -> Result<(), String> {       // the block at off becomes raw
    if off + BLOCK_HDR as u64 > self.file_len {                                 // not even a header
      return Err(format!("ch bin hdr @{off} past EOF")); }                      // cut, or read past the last row
    let mut hdr_b = [0u8; BLOCK_HDR];                                           // its sizes come first
    if self.ensure_io(off, BLOCK_HDR)? {                                        // from the window
      let s = (off - self.io_off) as usize;                                     // its place there
      hdr_b.copy_from_slice(&self.io_buf[s..s + BLOCK_HDR]);                    // a copy, as the window can move
    } else {                                                                    // at the end of a window
      self.pread(&mut hdr_b, off)?; }                                           // past the window
    let hdr = BlockHdr::parse(&hdr_b)?;                                         // checked for its least size
    let total = hdr.total_bytes();                                              // the whole block
    if off + total as u64 > self.file_len {                                     // the file is shorter than the header says
      return Err(format!("ch bin block @{off} past EOF")); }                    // cut
    if self.ensure_io(off, total)? {                                            // the usual case: no copy
      let s = (off - self.io_off) as usize;                                     // its place in the window
      decode_ch_block(&self.io_buf[s..s + total], &mut self.raw, zs)?;          // the checksum, then the contents
    } else {                                                                    // a block larger than the window
      self.comp_buf.resize(total, 0);                                           // its own buffer
      self.comp_buf[..BLOCK_HDR].copy_from_slice(&hdr_b);                       // the part that is read already
      if total > BLOCK_HDR {                                                    // a block without contents ends here
        let mut buf = std::mem::take(&mut self.comp_buf);                       // lent to pread
        let res = self.pread(&mut buf[BLOCK_HDR..],                             // the body
          off + BLOCK_HDR as u64);                                              // after the header
        self.comp_buf = buf;                                                    // back, read or not
        res?; }                                                                 // then the error, if any
      decode_ch_block(&self.comp_buf, &mut self.raw, zs)?; }                    // the checksum, then the contents
    self.blk_comp_off = off;                                                    // now it is the current one
    self.blk_next_off = off + total as u64;                                     // for a read across its end
    self.pos = 0;                                                               // from its first byte
    Ok(()) }                                                                    // raw is the block
  /// Ensure at least `n` contiguous bytes are available in `out` (fast slice
  /// when within current block, else stitches across consecutive blocks).
  pub fn read_exact(&mut self, n: usize, dst: &mut Vec<u8>, zs: &mut Zs)        // the next n bytes, in dst
    -> Result<(), String> {                                                     // values can go on in the next block
    dst.clear();                                                                // from the last call
    if n == 0 { return Ok(()); }                                                // a row without text
    dst.reserve(n.min(IO_WIN));                                                 // n is from the file: grow as bytes arrive
    let mut rem = n;                                                            // bytes to come
    while rem > 0 {                                                             // block by block
      if self.pos >= self.raw.len() { self.load_block(self.blk_next_off, zs)?; }// the next one, at the end of this
      let avail = self.raw.len() - self.pos;                                    // what is left of it
      let take = avail.min(rem);                                                // or less
      dst.extend_from_slice(&self.raw[self.pos..self.pos + take]);              // a copy: the block is used again
      self.pos += take;                                                         // the next read goes on behind it
      rem -= take; }                                                            // taken from the count
    Ok(()) }                                                                    // dst has n bytes
  /// Read directly into a caller-supplied mutable byte slice (zero copy when
  /// decoding fixed-width columns straight into L's `l_fill` vector!).
  pub fn read_into(&mut self, mut dst: &mut [u8], zs: &mut Zs)                  // the same into memory that is there: L's lanes
    -> Result<(), String> {                                                     // an error leaves the rest as it was
    while !dst.is_empty() {                                                     // block by block
      if self.pos >= self.raw.len() { self.load_block(self.blk_next_off, zs)?; }// the next one, at the end of this
      let avail = self.raw.len() - self.pos;                                    // what is left of it
      let take = avail.min(dst.len());                                          // or less
      dst[..take].copy_from_slice(&self.raw[self.pos..self.pos + take]);        // one copy from the block to L
      self.pos += take;                                                         // pos can be at the block's end now
      dst = &mut dst[take..]; }                                                 // the rest of the lanes
    Ok(()) }                                                                    // every byte is written
  #[inline]                                                                     // for the bytes of a varuint
  pub fn read_u8(&mut self, zs: &mut Zs) -> Result<u8, String> {                // one byte
    if self.pos >= self.raw.len() { self.load_block(self.blk_next_off, zs)?; }  // the next block, at the end of this
    let b = self.raw[self.pos];                                                 // load_block refuses an empty one
    self.pos += 1;                                                              // at most to the end of the block
    Ok(b) }                                                                     // it
  #[inline]                                                                     // for counts and offsets
  pub fn read_u64(&mut self, zs: &mut Zs) -> Result<u64, String> {              // little endian, eight bytes
    let mut b = [0u8; 8];                                                       // on the stack
    self.read_into(&mut b, zs)?;                                                // it can lie across two blocks
    Ok(u64::from_le_bytes(b)) }                                                 // as a number
  #[inline]                                                                     // once a string
  pub fn read_varuint(&mut self, zs: &mut Zs) -> Result<u64, String> {          // a length or a count
    varuint(|| self.read_u8(zs)) }                                              // across blocks too
  /// Read one VarUInt-prefixed string into `dst`.
  #[inline]                                                                     // once a string
  pub fn read_str_into(&mut self, dst: &mut Vec<u8>, zs: &mut Zs)               // dst is used again for each row
    -> Result<(), String> {                                                     // or a block that is damaged
    let len = self.read_varuint(zs)? as usize;                                  // its length
    self.read_exact(len, dst, zs) } }                                           // grows with what is there, not with the claim
/// Decode one granule of `.sparse.idx` into the non-default row offsets
/// relative to granule start (`0..rows`).
pub fn read_sparse_indices(                                                     // which rows of a granule are not the default
  cur: &mut SubstreamCursor, rows: usize, out_idx: &mut Vec<u32>, zs: &mut Zs,  // out_idx: their places, in order
) -> Result<(), String> {                                                       // the runs come from the stream of offsets
  const END_FLAG: u64 = 1u64 << 62;                                             // set in the last run of a granule
  out_idx.clear();                                                              // of the granule before
  let (mut row, mut open) = (0usize, rows > 0);                                 // the server closes every run of positions,
  while open {                                                                  // also right after a value in the last row
    let w = cur.read_varuint(zs)?;                                              // rows of the default value, then one other
    let end = (w & END_FLAG) != 0;                                              // a run without a value behind it
    let zeros = (w & !END_FLAG) as usize;                                       // how many defaults
    row = row.checked_add(zeros).ok_or_else(|| "sparse idx overflow"            // the row of the next value
      .to_string())?;                                                           // a damaged count
    if end {                                                                    // the last run
      if row > rows { return Err(format!("sparse end row {row} > {rows}")); }   // beyond the granule: damaged
      open = row < rows;                                                        // else a block ended inside the granule
      continue; }                                                               // no value goes with a marker
    if row >= rows { return Err(format!("sparse row {row} >= {rows}")); }       // a value beyond the granule: damaged
    out_idx.push(row as u32);                                                   // its place
    row += 1; }                                                                 // the next row
  Ok(()) }                                                                      // the granule is described
#[cfg(test)]                                                                    // not in the library
mod tests {                                                                     // parts, marks and streams
  use super::*;                                                                 // private parts too
  #[test]                                                                       // names, and which of the parts count
  fn part_name_and_dominance() {                                                // as the server gives them, and nothing else
    let p0 = parse_part_name("all_1_1_0", PathBuf::from("a")).unwrap();         // a part from one insert
    assert_eq!((p0.partition.as_str(), p0.min_blk, p0.max_blk, p0.level,        // its four numbers
      p0.mutation), ("all", 1, 1, 0, 0));                                       // 0: never mutated
    let pm = parse_part_name("201307_1_60_2_5", PathBuf::from("b")).unwrap();   // merged and mutated
    assert_eq!((pm.partition.as_str(), pm.min_blk, pm.max_blk, pm.level,        // all five
      pm.mutation), ("201307", 1, 60, 2, 5));                                   // a month as its partition
    for no in ["tmp_insert_all_1_1_0", "tmp-fetch_202401_1_1_0", ".all_1_1_0",  // a merge that did not end, a download, a hidden one
         "backup_all_1_1_0", "backup_202401_1_1_0", "all_1_1", "_1_1_0",        // copies, a field too few, no partition
         "all_1_1_0_x", "all_1_1_0_2_3", "all_5_4_0", "detached"] {             // more behind it, blocks that count down
      assert!(parse_part_name(no, PathBuf::new()).is_none(), "{no}"); }         // the server ignores each of them
    let root = std::env::temp_dir().join(format!("ch_mt_dom_{}",                // a table on disk
      std::process::id()));                                                     // of this process
    let _ = std::fs::remove_dir_all(&root);                                     // left by a test that failed
    for nm in ["all_1_1_0", "all_2_2_0", "all_1_2_1", "all_3_3_0",              // 1 and 2 were merged, 3 was mutated
         "all_3_3_0_2", "tmp_x_1_1_0"] {                                        // one unfinished
      let d = root.join(nm);                                                    // each a directory
      std::fs::create_dir_all(&d).unwrap();                                     // a new one
      let cols_hdr = "columns format version: 1\n1 columns:\n`a` Int32\n";      // one column
      std::fs::write(d.join("columns.txt"), cols_hdr).unwrap();                 // what makes it a part
      std::fs::write(d.join("count.txt"), "10\n").unwrap(); }                   // the rows
    let active = discover_parts(&root, "test").unwrap();                        // what a reader would take
    let names: Vec<_> = active.iter()                                           // the names only
      .map(|p| p.file_name().unwrap().to_str().unwrap().to_string()).collect(); // as text
    assert_eq!(names, vec!["all_1_2_1", "all_3_3_0_2"]);                        // the merged one and the mutated one
    let _ = std::fs::remove_dir_all(&root); }                                   // the table made above
  #[test]                                                                       // the sweep against the plain rule
  fn the_parts_left_are_those_of_the_rule() {                                   // against the rule as it is written, pair by pair
    let covers = |b: &PartId, a: &PartId| b.partition == a.partition            // b covers a
      && b.min_blk <= a.min_blk && a.max_blk <= b.max_blk                       // all of its blocks
      && ((b.level, b.mutation) > (a.level, a.mutation)                         // and it is newer
        || ((b.level, b.mutation) == (a.level, a.mutation)                      // or as new
          && (b.min_blk, b.max_blk) != (a.min_blk, a.max_blk)));                // and has more
    let mut x = 1u64;                                                           // a small random generator
    let mut rnd = |n: u64| {                                                    // below n
      x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);// all bits change
      (x >> 33) % n };                                                          // the high ones are the best
    for round in 0..2000 {                                                      // small sets, so that every relation comes up
      let mk: Vec<_> = (0..1 + rnd(12)).map(|_| {                               // also ranges that only overlap, which a server never makes
        let lo = rnd(6);                                                        // a few blocks
        (rnd(2), lo, lo + rnd(4), rnd(3), rnd(3))                               // partition, blocks, level, mutation
      }).collect::<std::collections::BTreeSet<_>>().into_iter().collect();      // no name twice
      let parts = || mk.iter().map(|&(p, lo, hi, l, m)| PartId {                // the same set twice
        part_dir: format!("{p}_{lo}_{hi}_{l}_{m}").into(), partition:           // its name tells which it is
        p.to_string(), min_blk: lo, max_blk: hi, level: l, mutation: m })       // the parsed form
        .collect::<Vec<_>>();                                                   // in any order
      let all = parts();                                                        // for the rule
      let mut want: Vec<_> = all.iter().filter(|a| !all.iter().any(|b|          // no other one
        covers(b, a))).map(|p| p.part_dir.clone()).collect();                   // covers it
      let mut got: Vec<_> = uncovered(parts()).into_iter()                      // the quick way
        .map(|p| p.part_dir).collect();                                         // by name
      (want.sort(), got.sort());                                                // the order is not the question
      assert_eq!(got, want, "round {round}"); } }                               // the same parts
  #[test]                                                                       // one text for each form that is refused
  fn marks_that_cannot_be_read_say_why() {                                      // three reasons
    let d = std::env::temp_dir().join(format!("ch_marks_{}",                    // a part
      std::process::id()));                                                     // of this process
    std::fs::create_dir(&d).unwrap();                                           // new
    std::fs::write(d.join("a.mrk"), [0; 16]).unwrap();                          // marks without row counts
    let no = |s: &str| read_wide_marks(&d, s, "w").unwrap_err();                // the text of the refusal
    let long = "%D0%B0".repeat(24);                                             // 24 letters that are not ASCII
    assert!(no("a").contains("index_granularity_bytes = 0"));                   // a setting
    assert!(no(&long).contains("a hash of its name"));                          // 144 bytes as a file name
    assert!(no("b").contains("missing mark for b"));                            // a file that is gone
    std::fs::remove_dir_all(&d).unwrap(); }                                     // the directory made above
  #[test]                                                                       // the sizes a query is planned with
  fn sizes_come_from_the_list_of_files() {                                      // a.bin is packed, count.txt is not
    let d = std::env::temp_dir().join(format!("ch_sizes_{}",                    // a part
      std::process::id()));                                                     // two runs side by side do not meet
    std::fs::create_dir(&d).unwrap();                                           // no other test uses it
    let mut b = vec![2];                                                        // two files
    write_ch_str(b"count.txt", &mut b); b.push(1);                              // one byte long
    b.extend([7; 16]); b.push(0);                                               // its hash, and that is all
    write_ch_str(b"a.bin", &mut b); b.push(89);                                 // 89 bytes on disk
    b.extend([7; 16]); b.push(1);                                               // its hash, and there is more
    write_varuint(4000, &mut b); b.extend([7; 16]);                             // unpacked, with a second hash
    let put = |raw: &[u8]| std::fs::write(d.join("checksums.txt"),              // the list as a file
      [&b"checksums format version: 4\n"[..], &encode_ch_block(raw,             // a line of text, then one block
        METHOD_LZ4, 1).unwrap()].concat()).unwrap();                            // as the server packs it
    put(&b);                                                                    // whole
    assert_eq!(unpacked(&d), HashMap::from([("a.bin".to_string(), 4000)]));     // only what is packed has two sizes
    for n in 0..b.len() - 16 { put(&b[..n]);                                    // cut anywhere before the last hash
      assert!(unpacked(&d).is_empty(), "{n}"); }                                // no half list, and no panic
    std::fs::remove_dir_all(&d).unwrap();                                       // the part made above
    assert!(unpacked(&d).is_empty()); }                                         // no list at all
  #[test]                                                                       // memory held by the cache
  fn dictionaries_go_when_the_read_ends() {                                     // the part itself stays known
    let (d, mt) = crate::read::tests::one_part("dict", 1);                      // a part with one column
    let mut raw = 2u64.to_le_bytes().to_vec();                                  // a dictionary of two
    for s in [&b""[..], b"x"] { write_ch_str(s, &mut raw); }                    // empty, and x
    std::fs::write(d.join("k.bin"), encode_ch_block(&raw, METHOD_LZ4, 1)        // in one block
      .unwrap()).unwrap();                                                      // as a server writes it
    let mut cur = SubstreamCursor::open(&d.join("k.bin"), "w").unwrap();        // a reader
    let at = Mark { comp_off: 0, uncomp_off: 0, rows: 1 };                      // from its start
    let k = mt.lc_dict("k", at, &ChType::String, &mut cur, &mut Zs::default())  // read it
      .unwrap();                                                                // it is good
    assert_eq!(k.keys.get(1), Some(&b"x"[..]));                                 // the second entry
    assert_eq!(mt.lc_dicts.with(true, |m| m.len()), Some(1));                   // kept for the next granule
    mt.forget_dicts();                                                          // the read ends
    assert_eq!(mt.lc_dicts.with(true, |m| m.len()), Some(0));                   // nothing is kept
    assert_eq!(k.keys.get(1), Some(&b"x"[..]));                                 // but ours is still whole
    std::fs::remove_dir_all(d.parent().unwrap()).unwrap(); }                    // the table made by one_part
  #[test]                                                                       // the key, as the definition spells it
  fn pk_ddl_and_expressions() {                                                 // names, directions, functions
    let cols = vec!["CounterID".into(), "EventDate".into(),                     // the table's columns
      "UserID".into(), "EventTime".into()];                                     // in the order of the file
    let types = vec![ChType::Int32, ChType::Date, ChType::Int64,                // and their types
      ChType::DateTime];                                                        // one for each
    let keys = |key: &str| parse_pk_items(&format!(concat!(                     // the DDL as it is stored
      "ATTACH TABLE _\n(\n    `CounterID` Int32,\n",                            // the column list
      "    PROJECTION p (SELECT * ORDER BY UserID)\n)\n",                       // a decoy ORDER BY
      "ENGINE = MergeTree\n{}\nSETTINGS a = 1"), key),                          // one clause a line
      &cols, &types);                                                           // against the part's schema
    let bounded = vec![PkItem::Col(0, 4), PkItem::Col(1, 2)];                   // the shared prefix
    assert_eq!(keys(concat!(                                                    // a hash of known width
      "PRIMARY KEY (CounterID, EventDate, intHash32(UserID))\n",                // the indexed prefix
      "ORDER BY (CounterID, EventDate, intHash32(UserID), EventTime)")),        // sorts by one more
      ([&bounded[..], &[PkItem::Skip(4)]].concat(), false));                    // every item sized
    assert_eq!(keys("ORDER BY (CounterID, EventDate, customExpr(UserID))"),     // an unknown width
      (bounded, true));                                                         // so no bounds at all
    assert_eq!(keys(concat!("PRIMARY KEY CounterID\n",                          // the word is lost here
      "ORDER BY (CounterID DESC, UserID)")),                                    // rows are stored falling
      (vec![], true));                                                          // min and max would swap
    for key in ["ORDER BY CounterID + 1", "ORDER BY CounterID DESC",            // not the column itself
      "ORDER BY intHash32(UserID) % 16", "ORDER BY tuple()"] {                  // a width that is not 4
      assert_eq!(keys(key), (vec![], true), "{key}"); } }                       // all refused
  #[test]                                                                       // places of values among defaults
  fn sparse_indices_decode() {                                                  // the runs and the end mark
    // Granule of 10 rows with non-defaults at rows 2 and 7:
    // zeros=2 (row 2), zeros=4 (row 7), end_zeros=2 | END_FLAG (end=10).
    let mut raw = Vec::new();                                                   // the stream by hand
    write_varuint(2, &mut raw);                                                 // two defaults, then a value
    write_varuint(4, &mut raw);                                                 // four more, then a value
    write_varuint(2 | (1u64 << 62), &mut raw);                                  // two at the end
    let blk = encode_ch_block(&raw, METHOD_LZ4, 1).unwrap();                    // as a part has it
    let p = std::env::temp_dir().join(format!("ch_sp_{}.bin",                   // a file of its own
      std::process::id()));                                                     // for this process
    std::fs::write(&p, &blk).unwrap();                                          // one block
    let mut cur = SubstreamCursor::open(&p, "test").unwrap();                   // as a reader opens it
    let mut zs = Zs::default();                                                 // a decoder
    cur.seek_mark(Mark { comp_off: 0, uncomp_off: 0, rows: 10 }, &mut zs)       // the first granule
      .unwrap();                                                                // its start
    let mut idx = Vec::new();                                                   // as a worker keeps it
    read_sparse_indices(&mut cur, 10, &mut idx, &mut zs).unwrap();              // ten rows
    assert_eq!(idx, vec![2u32, 7u32]);                                          // the two values
    let _ = std::fs::remove_file(&p); } }                                       // the file made above
