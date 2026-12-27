//! meta — unified metadata & MRU cache for ClickHouse Native files and
//! MergeTree part/table directories.
use crate::ffi::*;                                                              // columns that L can own
use crate::mergetree::{self, MtPart};                                           // a table on disk
use crate::native::{self, NativeIndex};                                         // a stream in one file
use crate::stat::{key_of, longs_by_file, type_char, Kept};                      // which file, and what a cache keeps
use crate::types::*;                                                            // what a column becomes
use crate::Ctx;                                                                 // names the call in an error
use l::{Attr, Char, Val};                                                       // the values of the answer
use std::path::{Path, PathBuf};                                                 // names of parts
use std::cell::OnceCell;                                                        // asked for once, or never
use std::sync::Arc;                                                             // shared between the cache and its readers
#[derive(Clone)]                                                                // two counted pointers at most
pub enum SrcKind { Native(Arc<NativeIndex>), MergeTree(Arc<MtPart>), }          // one file, or one part
#[derive(Clone)]                                                                // kept in the cache as it is
pub struct Src {                                                                // what the readers get
  pub orig: String,                                                             // as the user wrote it, or a part's own path
  pub kind: SrcKind,                                                            // the index of its columns
  pub rg_rows: Arc<Vec<i64>>,                                                   // rows of each row group
  pub id: (PathBuf, [i64; 5]), }                                                // the file that tells one state from another, and its state
impl Src {                                                                      // the two kinds answer the same questions
  pub fn cols(&self) -> &[String] {                                             // in the file's order
    match &self.kind {                                                          // no copy
      SrcKind::Native(n) => &n.cols,                                            // of a native file
      SrcKind::MergeTree(m) => &m.cols, } }                                     // of a part
  pub fn types(&self) -> &[ChType] {                                            // one for each name
    match &self.kind {                                                          // no copy
      SrcKind::Native(n) => &n.types,                                           // of a native file
      SrcKind::MergeTree(m) => &m.types, } }                                    // of a part
  pub fn work(&self, g: usize) -> usize {                                       // rows to unpack for row group g
    match &self.kind {                                                          // those a query sees can be fewer
      _ if self.rg_rows[g] == 0 => 0,                                           // it isn't opened
      SrcKind::Native(_) => self.rg_rows[g] as usize,                           // a block is read whole
      SrcKind::MergeTree(m) => m.stored[g] as usize, } } }                      // deleted and dropped rows too
#[derive(Clone)]                                                                // with other rows, for one filtered read
pub struct Set {                                                                // all that one call reads
  pub srcs: Vec<Src>,                                                           // in the order they were given
  pub file_ids: Vec<[i64; 5]>,                                                  // 1 per input path (matches -90!)
  pub defs: Vec<(PathBuf, Vec<i64>)>,                                           // the definitions' files and those that name a part's state, with the states
  pub names: Vec<String>,                                                       // from the first source
  pub types: Vec<ChType>,                                                       // the others can differ in spelling only
  pub lts: Vec<Result<i16, String>>, }                                          // or why L has no such type
impl Set {                                                                      // sums over the sources
  /// An error if a file or a part is no longer the one that was indexed.
  pub fn same(&self, who: &str) -> Result<(), String> {                         // to be asked after the last byte
    self.srcs.iter().try_for_each(|s| crate::stat::same(                        // one stat for each
      &s.id.0.to_string_lossy(), std::fs::metadata(&s.id.0), &s.id.1, who)) }   // the first one that was replaced
  pub fn rows(&self) -> i64 {                                                   // of the whole set
    self.srcs.iter().map(|s| s.rg_rows.iter().sum::<i64>()).sum() }             // each source was checked for overflow
  pub fn n_rg(&self) -> usize {                                                 // numbered through all sources
    self.srcs.iter().map(|s| s.rg_rows.len()).sum() } }                         // a granule of a part, or a block
/// Files and parts whose layout is known, with their row counts.  A part is
/// known by its checksums.txt, which changes with any other file of the part.
type Known = (SrcKind, Arc<Vec<i64>>);                                          // a clone shares both
static SOURCES: Kept<Known> = Kept::new();                                      // as many as a part of the memory holds
pub fn forget() { SOURCES.clear(); }                                            // .ch.clear[]: a part changed by hand is looked at again
/// The source at `path`: from the cache, or as `load` finds it.
fn known(path: &Path, who: &str, load: impl FnOnce() -> Result<Known, String>,  // path: what tells one state from another
) -> Result<(Known, (PathBuf, [i64; 5])), String> {                             // with that state; or why it cannot be read
  let st = std::fs::metadata(path)                                              // before load: a change after it misses
    .map_err(|e| format!("{who}: {}: {e}", path.display()))?;                   // which file is gone
  let (key, id) = key_of(&path.to_string_lossy(), &st);                         // no key while the file is too young
  let id = (path.to_owned(), id);                                               // what the source is held against after a read
  if let Some(k) = SOURCES.get(&key) { return Ok((k, id)); }                    // read before, and still the same
  let k = load()?;                                                              // an error is not kept
  let bytes = match &k.0 {                                                      // about what it will take, once its columns were read
    SrcKind::Native(n) => n.blocks.len() * (64 + 16 * n.cols.len()),            // two offsets a column, in every block
    SrcKind::MergeTree(m) => m.weight(), };                                     // marks and dictionaries
  SOURCES.put(key, &k, bytes);                                                  // for the next call
  Ok((k, id)) }                                                                 // as load gave it
/// Each table's directory, its definition, and its last mutation once that is
/// needed: both cost a walk over files, and parts of one table share them.
type Ddl = Vec<(PathBuf, mergetree::Def, OnceCell<mergetree::Ages>)>;           // in the order of the call; the last is of the table seen last
/// The sources at `path`: one file, or every active part of a table.
fn load_one(orig: &str, path: &str, ddl: &mut Ddl, who: &str)                   // orig: the name as L gave it
  -> Result<Vec<Src>, String> {                                                 // in the order of their blocks
  let p = Path::new(path);                                                      // a table, a part or a file
  if mergetree::is_mergetree_dir(p) {                                           // a directory with parts in it, or one part
    let parts = mergetree::discover_parts(p, who)?;                             // those that the server would read
    let tbl = if parts[0] == p { p.parent().unwrap_or(p) } else { p };          // the table is above a single part
    if ddl.last().is_none_or(|d| d.0 != tbl) {                                  // not the same table as the source before
      ddl.push((tbl.to_owned(), mergetree::table_def(tbl, who)?,                // parts given one by one share it
        OnceCell::new())); }                                                    // most tables never need the mutations
    let (_, def, last) = ddl.last().expect("set above");                        // its definition, for defaults and codecs
    let sql = def.sql.as_deref();                                               // None without one
    let last = || *last.get_or_init(|| mergetree::last_mutation(tbl));          // one walk over the directory a table
    let mut out = Vec::with_capacity(parts.len());                              // as many sources as parts
    for pd in parts {                                                           // by partition, then by first block
      let sums = pd.join("checksums.txt");                                      // a hash for every file of the part
      let at = if sums.is_file() { sums } else { pd.join("count.txt") };        // some copies of a part lack it
      let ((kind, rg_rows), id) = known(&at, who, || {                          // an open part is remembered by this file
        let mt = mergetree::open_part(&pd, sql, who)?;                          // names, marks and sizes
        let rgs = Arc::new(mt.rg_rows.clone());                                 // beside the source in the cache
        Ok((SrcKind::MergeTree(Arc::new(mt)), rgs)) })?;                        // opened once for many calls
      let SrcKind::MergeTree(mt) = &kind else { continue; };                    // only parts are kept under these names
      let kind = SrcKind::MergeTree(mergetree::conform(mt, sql,                 // columns that were added after it was written
        &last, who)?);                                                          // or a mutation not yet applied
      let orig = format!(":{}", pd.display());                                  // the path is what `files shows
      out.push(Src { orig, kind, rg_rows, id }); }                              // in the order of the parts
    return Ok(out); }                                                           // every part is a source
  if p.is_dir() {                                                               // empty, or a database's, or with other files
    let no: Vec<_> = ["columns.txt", "count.txt"].into_iter()                   // what every part has
      .filter(|f| !p.join(f).is_file()).collect();                              // and this directory lacks
    return Err(match no[..] {                                                   // instead of the system's word for reading one
      [f] => format!("{who}: {path}: a part without {f}"),                      // a copy that was cut short, or a part that is being removed
      _ => format!("{who}: {path}: not a MergeTree table") }); }                // neither a table nor a part
  let ((kind, rg_rows), id) = known(p, who, || {                                // everything else is a file
    let ni = native::open_native(path, who)?;                                   // its blocks
    if crate::args::rows_sum(&ni.rg_rows).is_none() {                           // counts that add up to too much
      return Err(format!("{who}: {path}: bad row count")); }                    // before L makes a column of it
    let rgs = Arc::new(ni.rg_rows.clone());                                     // beside the source in the cache
    Ok((SrcKind::Native(ni), rgs)) })?;                                         // remembered by its own path
  Ok(vec![Src { orig: orig.to_string(), kind, rg_rows, id }]) }                 // one source, named as it was given
pub fn open(files: &[(String, String)], who: &str) -> Result<Set,               // orig and path of each file
  String> {                                                                     // or the first thing that is wrong
  if files.is_empty() { return Err(format!("{who}: no files")); }               // an empty list
  let (mut srcs, mut ddl) = (Vec::new(), Ddl::new());                           // in the order given
  let mut file_ids = Vec::with_capacity(files.len());                           // in the order they were given
  let mut of_table: Vec<Option<PathBuf>> = Vec::new();                          // for each source: its part, when a table's folder gave it
  for (orig, path) in files {                                                   // the name for errors, the path to open
    let st = std::fs::metadata(path).ctx(&format!("{who}: {path}"))?;           // a path that is not there ends it here
    file_ids.push(key_of(path, &st).1);                                         // of the file or directory that was named
    let new = load_one(orig, path, &mut ddl, who)?;                             // a file, a part, or every part of a table
    of_table.extend(new.iter().map(|s| match &s.kind {                          // where the rule for covered parts holds
      SrcKind::MergeTree(m) if m.dir != Path::new(path) =>                      // found in a folder, not named by the user
        Some(m.dir.clone()),                                                    // the part
      _ => None, }));                                                           // always read
    srcs.extend(new); }                                                         // behind those before it
  if files.len() > 1 {                                                          // perhaps the same folder twice, or two of one table
    let dirs: Vec<&Path> = of_table.iter().flatten()                            // all that can cover one another
      .map(|d| d.as_path()).collect();                                          // in the order of srcs
    let mut left = mergetree::read_across(&dirs, who)?.into_iter();             // an answer for each of them, or a doubt
    let mut it = of_table.iter();                                               // one entry for each source
    srcs.retain(|_| !matches!(it.next(), Some(Some(_)))                         // not of a table: it stays
      || left.next() == Some(true)); }                                          // or it is the first of its name, and nothing covers it
  if srcs.is_empty() { return Err(format!("{who}: no sources")); }              // directories without a part
  let names = srcs[0].cols().to_vec();                                          // the first one leads
  let types = srcs[0].types().to_vec();                                         // the others must fit it
  let lts: Vec<Result<i16, String>> = names.iter().zip(&types)                  // a type that L lacks is no error yet
    .map(|(nm, ty)| ty.l_type(false).map_err(|e| format!("{nm}: {e}")))         // with the column's name
    .collect();                                                                 // only selecting it is one
  for s in &srcs[1..] {                                                         // every other source
    let same = s.cols() == names.as_slice() && s.types().len() == types.len()   // the same names in the same order
      && s.types().iter().zip(&lts)                                             // and types
        .all(|(t, l)| t.l_type(false).ok() == l.as_ref().ok().copied());        // that L reads as the same one
    if !same { return Err(format!("{who}: schema {}", s.orig)); } }             // by the name the user gave
  let parts = srcs.iter().filter(|s| matches!(s.kind, SrcKind::MergeTree(_)))   // a part that is put back changes no folder above it
    .map(|s| (s.id.0.clone(), s.id.1.to_vec()));                                // so the planner looks at each of them
  let defs = ddl.into_iter().map(|d| (d.1.at, d.1.id)).chain(parts).collect();  // the texts are done with
  Ok(Set { srcs, file_ids, defs, names, types, lts }) }                         // ready for read and for meta
pub fn dict<'a>(ctx: &'a l::Ctx, set: &Set) -> Result<Val<'a>, String> {        // what .ch.meta returns
  let lts: Vec<i16> = set.lts.iter().cloned().collect::<Result<_, _>>()?;       // here a type that L lacks is an error
  let nc = lts.len();                                                           // columns
  let files = symbols(ctx, set.srcs.iter().map(|s| s.orig.as_bytes()))?;        // a symbol for each source
  let cols = symbols(ctx, set.names.iter().map(|n| n.as_bytes()))?;             // the names
  let chars: Vec<_> = lts.iter().map(|t| Char(type_char(*t))).collect();        // L's letter for each
  let types = ctx.array(&chars, Attr::None).ctx("ch_meta: types")?;             // as a string
  let rows = ctx.atom(set.rows()).ctx("ch_meta: rows")?;                        // of all sources
  let rg = longs_by_file(ctx, set.srcs.iter().map(|s| s.rg_rows.as_slice()))?;  // rows of each group, a list for each file
  let (bytes, ubytes) = sizes(ctx, set, &lts)?;                                 // packed and unpacked, by file, group and column
  let stats = stats_of(ctx, set, &lts)?;                                        // least, greatest and nulls by column
  // `enc` = true for every string column so `.ch.cds` requests `codes=1b`
  // and our adaptive 3-tier string decoder returns (D;C) whenever cardinality
  // fits (or falls back cleanly to KS for high-cardinality URLs/Titles!).
  let enc: Vec<_> = (0..nc).map(|c| {                                           // which columns can come as codes
    l::Bool::from(set.n_rg() > 0 && lts[c] == KS)                               // text, and there is something to read
  }).collect();                                                                 // one flag a column
  let enc = ctx.array(&enc, Attr::None).ctx("ch_meta: enc")?;                   // as booleans
  let ids = longs_by_file(ctx, set.file_ids.iter().map(|id| id.as_slice()))?;   // inode, length and times of each file
  let at: Vec<_> = set.defs.iter().map(|d| d.0.to_string_lossy()).collect();    // the definitions of the tables, and their parts
  let defs = symbols(ctx, at.iter().map(|p| p.as_bytes()))?;                    // their files, for L to look at
  let dids = longs_by_file(ctx, set.defs.iter().map(|d| d.1.as_slice()))?;      // and their states, as ids has them
  let ord_i: i64 = if set.srcs.len() == 1 {                                     // a sorted column can only be claimed for one part
    match &set.srcs[0].kind {                                                   // as only a part is sorted
      SrcKind::MergeTree(mt) => mt.pk_lead.map_or(-1, |c| c as i64),            // the first column of its key, if L has it
      _ => -1, }                                                                // a stream has no order
  } else { -1 };                                                                // parts overlap
  let ord = ctx.atom(ord_i).ctx("ch_meta: ord")?;                               // -1: none
  let turn = ctx.array(&turns(set), Attr::None).ctx("ch_meta: turn")?;          // which granules may be read together
  let keys = symbols(ctx, [                                                     // as .pq.meta names them
    &b"files"[..], b"cols", b"types", b"rows", b"rg", b"bytes",                 // the same keys, so q code can serve both
    b"stats", b"ubytes", b"enc", b"ids", b"ord", b"turn", b"defs", b"dids",     // the last seven are for the planner
  ])?;                                                                          // the order is the values' order below
  let vals = list(ctx, &[files, cols, types, rows, rg, bytes, stats, ubytes,    // in the order of the names
    enc, ids, ord, turn, defs, dids])?;                                         // in the order of the keys
  ctx.dict(keys.as_ref(), vals.as_ref()).ctx("ch_meta") }                       // a dictionary
/// The turn of each granule. The packed files of one turn fit into the unpacked
/// bytes that are kept, so a reader that takes turn after turn unpacks each
/// file once, with any number of workers.
fn turns(set: &Set) -> Vec<i64> {                                               // rising, in the order of the granules
  let (mut out, mut sum, mut t) = (Vec::new(), 0, 0);                           // bytes in this turn
  for s in &set.srcs {                                                          // files in order
    if let SrcKind::Native(ni) = &s.kind {                                      // only these can be packed
      if let native::NativeBacking::Packed { len, .. } = ni.backing {           // unpacked bytes
        if sum > 0 && sum + len > native::UNPACKED_MAX {                        // one more is too much
          (t, sum) = (t + 1, 0); }                                              // the next turn; one large file has its own
        sum += len; } }                                                         // of this turn
    out.resize(out.len() + s.rg_rows.len(), t); }                               // all its granules
  out }                                                                         // one a granule
fn sizes<'a>(ctx: &'a l::Ctx, set: &Set, lts: &[i16]) -> Result<(Val<'a>,       // what a query would read
  Val<'a>), String> {                                                           // two lists: by file, group, column
  let nc = lts.len();                                                           // columns
  let held = |c: usize, rows: i64, text: i64| rows * width(lts[c]) as i64       // what L will hold: the lanes...
    + if lts[c] == KS { text } else { 0 };                                      // ...and the characters, when a text is read as such
  let (mut cf, mut uf) = (Vec::new(), Vec::new());                              // packed, unpacked
  for src in &set.srcs {                                                        // each source
    let ng = src.rg_rows.len();                                                 // its row groups
    let (mut cg, mut ug) = (Vec::with_capacity(ng), Vec::with_capacity(ng));    // one vector for each of them
    match &src.kind {                                                           // a file knows each block, a part only whole columns
      SrcKind::Native(ni) => {                                                  // a stream knows each length
        for blk in &ni.blocks {                                                 // a block is a group
          let comp: Vec<i64> = blk.col_len.iter().map(|&l| l as i64).collect(); // the bytes in the file
          let raw: Vec<i64> = (0..nc).map(|c|                                   // packed files were unpacked for their index
            held(c, blk.rows, blk.col_len[c] as i64)).collect();                // so a text's length is exact
          cg.push(ctx.array(&comp, Attr::None).ctx("ch_meta")?);                // a vector for each block
          ug.push(ctx.array(&raw, Attr::None).ctx("ch_meta")?); } }             // the same shape as the packed sizes
      SrcKind::MergeTree(mt) => {                                               // a part knows a column's whole size
        let total_r = mt.rows.max(1);                                           // no division by 0
        for &gr in &mt.rg_rows {                                                // so it is spread over the rows
          let comp: Vec<i64> = (0..nc).map(|c|                                  // this group's share
            (mt.col_bytes[c].0 * gr / total_r).max(1)).collect();               // 0 would say that nothing is read
          let raw: Vec<i64> = (0..nc).map(|c| held(c, gr,                       // and its share of the unpacked text
            mt.col_bytes[c].1.saturating_mul(gr) / total_r)).collect();         // whose size is the server's own number
          cg.push(ctx.array(&comp, Attr::None).ctx("ch_meta")?);                // a vector for each granule group
          ug.push(ctx.array(&raw, Attr::None).ctx("ch_meta")?); } } }           // the planner adds them up over columns
    cf.push(list(ctx, &cg)?);                                                   // this source's groups
    uf.push(list(ctx, &ug)?); }                                                 // as many
  Ok((list(ctx, &cf)?, list(ctx, &uf)?)) }                                      // both lists
fn stats_of<'a>(ctx: &'a l::Ctx, set: &Set, lts: &[i16]) -> Result<Val<'a>,     // to pass over groups that cannot match
  String> {                                                                     // a dictionary for each column
  let total_rg = set.n_rg();                                                    // numbered through all sources
  let mut out = Vec::with_capacity(lts.len());                                  // in the table's order
  for (c, &lt) in lts.iter().enumerate() {                                      // each column
    let mn = Column::new(lt, total_rg);                                         // the least of each group
    let mx = Column::new(lt, total_rg);                                         // the greatest
    let mut nulls = vec![NJ; total_rg];                                         // null: not known
    for g in 0..total_rg {                                                      // until something is known
      unsafe { put_null(lt, &mn, g); put_null(lt, &mx, g); } }                  // null in the column's own type
    let mut base = 0usize;                                                      // the first group of a source
    for src in &set.srcs {                                                      // the groups are numbered through
      let ng = src.rg_rows.len();                                               // how many it has
      let ty = &src.types()[c];                                                 // the type decides if nulls can occur
      let t = ty.unwrap_inner();                                                // the values without their wrapper
      let raw = t.is_zero_copy_lane();                                          // L's lanes are the file's bits: a value can be L's null
      if !ty.is_nullable() && !raw && !t.is_string_like()                       // '' and an all-zero UUID are L's nulls too
        && *t != ChType::Uuid { nulls[base..base + ng].fill(0); }               // no value of the others is
      if let SrcKind::MergeTree(mt) = &src.kind {                               // only a part keeps bounds
        if let Some(bnds) = mt.pk_bounds.get(&c) {                              // and only for its key columns
          for (g, (lo, hi)) in bnds.iter().enumerate() {                        // one pair a group
            unsafe {                                                            // g is below total_rg
              if let Some(ref b) = lo {                                         // the least value of the granule
                if raw && !ty.is_nullable() && width(lt) == b                   // an integer's null is its least value...
                  .len() && !matches!(lt, KE | KF)                              // ...a float's is not: it sorts last
                  && b.iter().rev().copied().ne([0x80, 0, 0,                    // the bytes of that value, high one first
                  0, 0, 0, 0, 0].into_iter().take(b.len()))                     // so none in this granule
                  { nulls[base + g] = 0; }                                      // and a filter with < can prune it
                let _ = decode_fixed_one(ty, b, &mn, base + g, "ch_meta"); }    // a value L cannot hold stays null
              if let Some(ref b) = hi {                                         // the last group has no upper one
                let _ = decode_fixed_one(ty, b, &mx, base + g, "ch_meta"); } } }// a value L cannot hold stays null
        } }                                                                     // a source without bounds keeps the nulls
      base += ng; }                                                             // past this source
    let keys = symbols(ctx, [&b"min"[..], b"max", b"null"])?;                   // as .pq.meta names them
    let nc_v = ctx.array(&nulls, Attr::None).ctx("ch_meta: nulls")?;            // counts of nulls
    let vals = list(ctx, &[unsafe { mn.publish(ctx) }?,                         // filled above to the last lane
      unsafe { mx.publish(ctx) }?, nc_v])?;                                     // so L can own them
    out.push(ctx.dict(keys.as_ref(), vals.as_ref()).ctx("ch_meta: stats")?); }  // this column's
  list(ctx, &out) }                                                             // in the table's order
