//! meta — Parquet footers: open a set of files, agree ONE schema for
//! them, and hand the footer facts to L as `pq_meta`.
//!
//! Everything here is FOOTER-ONLY — not a single data page is touched.
//! A file is opened once into an `ArrowReaderMetadata` (footer bytes,
//! parsed thrift, arrow schema) that every decode worker then CLONES,
//! an Arc bump; that is why a 10-file / 1000-row-group read parses ten
//! footers rather than a thousand.  Footers of different files load in
//! PARALLEL: the cost is one seek + one small read each, and a 10-file
//! glob would otherwise serialize ten round trips.
//!
//! The second job done here is the SYMBOL DICTIONARY HINT.  arrow-rs
//! infers `Utf8` for a byte-array column, which inflates the on-disk
//! dictionary into one heap string per ROW before L ever sees it.
//! Re-declaring those fields `Dictionary(Int32, Utf8)` through
//! `ArrowReaderOptions::with_schema` makes the reader hand back the
//! dictionary page plus an index vector instead, so the read path
//! takes each row's name from the dictionary (read.rs `each_name`).  The
//! hint is all-or-nothing per file — arrow-rs validates the supplied
//! schema as a whole — so if any field is rejected we silently fall
//! back to the inferred schema and the plain string path, which is
//! correct either way, only slower.
use crate::ffi::*;                                                              // L column access
use crate::read::{fill_col, l_type_of_field};                                   // a bound is written as a value is
use crate::Ctx;                                                                 // adapter interfaces
use crate::stat::{self, key_of, longs_by_file, type_char, Kept};                // which file, and what a cache keeps
use l::{Attr, Char, Val};                                                       // L handles and operations
use arrow::datatypes::*;                                                        // a type of Arrow by its short name
use arrow::array::{Array, AsArray};                                             // the statistics come as arrays
use parquet::arrow::arrow_reader::statistics::StatisticsConverter;              // Arrow batch projection
use parquet::arrow::arrow_reader::{ArrowReaderMetadata, ArrowReaderOptions};    // Arrow batch projection
use parquet::file::metadata::ColumnChunkMetaData;                               // chunk boundaries and statistics
use parquet::basic::{Encoding, PageType, SortOrder};                            // how a page is coded, and how bounds were ordered
use std::sync::Arc;                                                             // the footers are shared by the cache and all tasks
/// One opened Parquet file: its parsed footer plus the two facts every
/// caller wants without re-walking the metadata.
pub struct Src {                                                                // a file and what its footer says
  /// Filesystem path (the `:` hsym prefix already stripped).
  pub path: String,                                                             // filesystem location
  /// The symbol text the caller passed, echoed back by `pq_meta`.
  pub orig: String,                                                             // preserve the spelling supplied by L
  /// Parsed footer + arrow schema; cloned (Arc bump) per worker.
  pub md: ArrowReaderMetadata,                                                  // share the parsed footer across readers
  /// Row count of each row group, in file order.
  pub rg_rows: Arc<Vec<i64>>,                                                   // row group rows
  /// The footer's descriptor identity, -90!'s order; racy ctime i64::MIN.
  pub id: [i64; 5],                                                             // lookup key
  /// ROOT column index → the index of its one LEAF column, or None
  /// when the root has anything but exactly one (a Struct, a Map, a
  /// List).  Two numberings meet here and they are equal only while
  /// every column is flat: `names`, `lts` and `ProjectionMask::roots`
  /// speak ROOT indices, while `SchemaDescriptor::column`,
  /// `RowGroupMetaData::column` and `get_column_reader` all speak
  /// LEAF ones.  A Struct column ahead of a flat one shifts every
  /// leaf after it, and decoding the wrong leaf is silent.
  pub leaf: Vec<Option<usize>>, }                                               // resolve flat roots to physical columns
impl Src {                                                                      // facts of one column in one row group
  /// Chunk metadata of ROOT column `c` in row group `g`, or None when
  /// `c` is not a single-leaf column of this file.
  pub fn chunk(&self, g: usize, c: usize,) -> Option<&ColumnChunkMetaData> {    // g counts within this file
    let l = self.leaf.get(c).copied().flatten()?;                               // its one leaf, if it is flat
    Some(self.md.metadata().row_group(g).column(l)) }                           // the footer says all there is to know of a chunk
  /// Does row group `g` carry root column `c` WHOLLY as dictionary
  /// codes?  A dictionary page alone does not say so: a writer whose
  /// dictionary overflowed writes the rest of the chunk PLAIN, and such
  /// a chunk on the codes path decodes TWICE (the pair is given up only
  /// once the read has met a value the union lacks, and the column is
  /// read again as symbols).  The footer's page encoding stats name
  /// every data page's encoding, so the codes path takes a chunk only
  /// when all of them are dictionary codes.  A chunk without the stats
  /// is taken on its dictionary page, and the re-read stays its net.
  pub fn chunk_dict(&self, g: usize, c: usize) -> bool {                        // a page of plain names beside it rules the codes out
    self.chunk(g, c).is_some_and(|cc| {                                         // a column of several leaves has no codes
      cc.dictionary_page_offset().is_some()                                     // the footer says where its dictionary lies
        && cc.page_encoding_stats().is_none_or(|st| {                           // without the statistics the page alone decides
          st.iter().all(|s| {                                                   // one line for each kind of page
            !matches!(s.page_type, PageType::DATA_PAGE                          // only the pages with values count
              | PageType::DATA_PAGE_V2) || matches!(s.encoding,                 // only data pages count
              Encoding::RLE_DICTIONARY                                          // a dictionary page itself is plain
              | Encoding::PLAIN_DICTIONARY) }) }) }) } }                        // the old name of the same encoding
/// Root column index → its one leaf index (see `Src::leaf`).  Sized by
/// the ARROW schema, which is what every caller indexes with.
fn leaf_map(md: &ArrowReaderMetadata) -> Vec<Option<usize>> {                   // resolve leaves by name
  let sd = md.parquet_schema();                                                 // the leaves
  let mut v = vec![None; md.schema().fields().len()];                           // start with no physical leaf per root
  let mut n = vec![0usize; v.len()];                                            // count leaves separately for each root
  for l in 0..sd.num_columns() {                                                // every leaf, in file order
    let r = sd.get_column_root_idx(l);                                          // selected range
    if let Some(k) = n.get_mut(r) {                                             // an index past the fields is ignored
      *k += 1;                                                                  // leaves of this root column so far
      v[r] = (*k == 1).then_some(l); } }                                        // the first leaf only; a second one takes it back
  v }                                                                           // one optional physical leaf per root
/// A set of files that all present the SAME table: same column names
/// in the same order, each mapping to the same L vector type.
pub struct Set {                                                                // the files of one read
  pub srcs: Vec<Src>,                                                           // one entry for each source file
  /// Column names in file order.
  pub names: Vec<String>,                                                       // ordered names
  /// Per column: its L vector type, or the `'nyi` message explaining
  /// why it has none.  Kept as an error rather than raised at open
  /// time so a PROJECTION can read the mappable columns of a file
  /// that also holds, say, a list column.
  pub lts: Vec<Result<i16, String>>, }                                          // defer unsupported types until projection
impl Set {                                                                      // over all files
  /// Total rows across every file.
  pub fn rows(&self) -> i64 {                                                   // over all files
    self.srcs.iter().flat_map(|s| s.rg_rows.iter())                             // every group of every file
      .fold(0, |a, &r| a.saturating_add(r)) }                                   // files with too many rows together stay too many
  /// Total row groups across every file — the GLOBAL numbering that
  /// `pq_meta`'s `rg` reports and `pq_rg`'s window indexes into, in
  /// file-argument order.
  pub fn n_rg(&self) -> usize {                                                 // counted over all files, as pq_rg counts them
    self.srcs.iter().map(|s| s.rg_rows.len()).sum() } }                         // sum groups in file order
/// Open every `(orig, path)` pair, in parallel, and agree their schema.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // timed by --features hotpath
pub fn open(ctx: &l::Ctx, files: &[(String, String)], who: &str) -> Result<Set, // open the backing file
  String> {                                                                     // the files, open and in agreement
  if files.is_empty() { return Err(format!("{who}: no files")); }               // a pattern that matched none is an error in L already
  // One footer a range on L's pool.  A cold footer is ~1.8 ms ≈ 7M
  // cycles, which is the cost the pool's law sizes the wave from.
  let load1 = |i: usize| load(&files[i].0, &files[i].1, who);                   // one file
  let out = crate::pool::par_map(ctx, files.len(), files.len() as u64 *         // schedule one footer read per input
    7_000_000, load1).ctx(who)?;                                                // about 7 million cycles for a footer
  let mut srcs = Vec::with_capacity(out.len());                                 // in the order of the call
  for r in out { srcs.push(r?); }                                               // the first error, in the order of the files
  let s0 = srcs[0].md.schema().clone(); let names: Vec<String> =                // the first file sets the names
    s0.fields().iter().map(|f| f.name().clone()).collect();                     // the user's select sees them in this order
  let lts: Vec<Result<i16, String>> = s0.fields().iter().map(|f| {              // and the types
      l_type_of_field(f).map_err(|_| {                                          // kept for the column that needs it
        format!("nyi: column {} type {}", f.name(), f.data_type()) })           // the file's own word for the type
    }).collect();                                                               // one a column
  // Files agree when their columns line up POSITIONALLY by name and
  // land on the same L type: Timestamp(us) and Timestamp(ns) both
  // normalize to KP, so they are the same table as far as L cares.
  for s in &srcs[1..] {                                                         // the others must be the same
    let f = s.md.schema().fields(); let same = f.len() == names.len()           // names and types, in the same order
      && f.iter().zip(&names).all(|(a, b)| a.name() == b)                       // the same names in the same order
      && f.iter().zip(&lts).all(|(a, b)| {                                      // and the same types in L
        l_type_of_field(a).ok() == b.as_ref().ok().copied() });                 // two types that L lacks agree, too
    if !same { return Err(format!("{who}: schema {}", s.orig)); } }             // the file is named: with a pattern nobody knows which
  Ok(Set { srcs, names, lts }) }                                                // a type that L lacks is still only noted
/// Parsed footers.  Parsing one is ~1.8 ms, which a table of many files would
/// otherwise pay for each of them on every call.  A footer is tens of KB for a
/// normal file and a couple of MB for one of a thousand row groups.
static FOOTERS: Kept<(ArrowReaderMetadata, Arc<Vec<i64>>)> = Kept::new();       // and the row counts: a clone is two Arc bumps
/// Parse one file's footer, applying the dictionary hint if it takes.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // timed by --features hotpath
fn load(orig: &str, path: &str, who: &str) -> Result<Src, String> {             // read the backing data
  let (f, st) = stat::open(path).ctx(&format!("{who}: {path}"))?;               // of the open file, not of the path
  let (key, id) = key_of(path, &st);                                            // the state that the footer belongs to
  let mk = |md: ArrowReaderMetadata, rg_rows: Arc<Vec<i64>>| Src {              // the same from the cache and from the file
    path: path.to_string(), orig: orig.to_string(), leaf: leaf_map(&md), md,    // filesystem location, orig, leaf
    rg_rows, id, };                                                             // the identity is that of the open file
  if let Some((md, rg)) = FOOTERS.get(&key) { return Ok(mk(md, rg)); }          // read before, and the file is the same
  // The schema that an Arrow writer leaves in the footer can name a type that
  // this Arrow does not know (decimal32), and it panics on it. The file's own
  // schema then says what the columns are.
  let load = |skip| ArrowReaderMetadata::load(&f,                               // reads the footer only
    ArrowReaderOptions::new().with_skip_arrow_metadata(skip));                  // with that schema, or without it
  let base = std::panic::catch_unwind(std::panic::AssertUnwindSafe(||           // f is only read
    load(false))).unwrap_or_else(|_| load(true)).ctx(who)?;                     // every column is readable or named in an error
  let (roots, cols) = (base.parquet_schema().root_schema().get_fields().len(),  // what the file declares
    base.schema().fields().len());                                              // and what Arrow makes of it
  if roots != cols { return Err(format!(                                        // a group without columns is one that Arrow leaves out
    "{who}: nyi: {path}: a column that is an empty group")); }                  // every later column would be read as its neighbour
  let md = match dict_hint(base.schema()) {                                     // text columns as dictionaries, if there are any
    Some(h) => ArrowReaderMetadata::try_new(base.metadata().clone(),            // a second look at the footer, with another schema
      ArrowReaderOptions::new().with_schema(h),).unwrap_or(base),               // the hint fits no file with a type that arrow-rs coded its own way
    None => base, };                                                            // no text column
  let m = md.metadata().clone(); let rg_rows: Arc<Vec<i64>> = Arc::new(         // share ownership of m
    (0..m.num_row_groups()).map(|g| m.row_group(g).num_rows()).collect(),);     // count rows in the current batch
  // The two row counts a footer carries must agree: the decode window
  // is laid out from the per-row-group counts, and a file whose own
  // total disagrees with their sum is describing a table that does
  // not exist.  Refuse it here, before anything is sized from either.
  // A REJECTED footer is never cached: the next call re-reads the
  // file and answers from what is there then.
  let declared = m.file_metadata().num_rows();                                  // count rows in the current batch
  if crate::args::rows_sum(&rg_rows) != Some(declared) {                        // also none below 0, and no sum that wraps
    return Err(format!("{who}: {path}: row counts disagree")); }                // the footer contradicts itself
  let kept = (md, rg_rows);                                                     // the next call with this file needs no read
  FOOTERS.put(key, &kept, kept.0.metadata().memory_size());                     // for the next call
  Ok(mk(kept.0, kept.1)) }                                                      // the first reader pays
/// The inferred schema with every string field re-declared as a
/// dictionary of 32-bit keys, or None when there is nothing to change.
/// Name, nullability and field metadata are copied VERBATIM: arrow-rs
/// rejects a supplied schema that differs from the file in any of the
/// three, and only the data type is ours to change.
fn dict_hint(s: &SchemaRef) -> Option<SchemaRef> {                              // None: no text, nothing to ask for
  let dict = DataType::Dictionary(Box::new(DataType::Int32),                    // what the hint asks for
    Box::new(DataType::Utf8),);                                                 // the names once, a number for each row
  let mut any = false; let fs: Vec<FieldRef> = s.fields().iter()                // any: there is a text column
    .map(|f| match f.data_type() {                                              // only text has more than one form in memory
      DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => {            // three forms of the same text
        any = true;                                                             // the hint is needed
        Arc::new(Field::new(f.name(), dict.clone(), f.is_nullable())            // only the type changes
            .with_metadata(f.metadata().clone()),) }                            // without it arrow-rs refuses the schema
      // Another writer's dictionary: Arrow would read it with that writer's
      // keys, and 8 bits are too few for the names of two pages. Text takes
      // the keys above, any other value is read as itself.
      DataType::Dictionary(_, v) => {                                           // a category column of another library
        any = true; let text = matches!(crate::read::l_type_of(v), Ok(KS));     // names, or numbers
        Arc::new(Field::new(f.name(), if text { dict.clone() } else {           // only the type changes
            v.as_ref().clone() }, f.is_nullable())                              // what the pages hold
            .with_metadata(f.metadata().clone())) }                             // the facts of the field stay
      _ => f.clone(),                                                           // numbers and times have one form
    }).collect();                                                               // one field for each of the file's
  any.then(|| {                                                                 // no text column: the file's own schema will do
    Arc::new(Schema::new_with_metadata(fs, s.metadata().clone()))               // the file's own facts go with it
      as SchemaRef }) }                                                         // as the reader wants it
/// Every column must map to an L type. Build the dictionary with
/// owned SDK values so a failed publication releases all prior values.
pub fn dict<'a>(ctx: &'a l::Ctx, set: &Set) -> Result<Val<'a>, String> {        // what pq_meta answers
  let lts: Vec<i16> = set.lts.iter().cloned().collect::<Result<_, _>>()?;       // the first column without a type is an error
  let nc = lts.len();                                                           // all vectors below are as long
  let files = symbols(ctx, set.srcs.iter().map(|s| s.orig.as_bytes()))?;        // as the caller wrote them
  let cols = symbols(ctx, set.names.iter().map(|name| name.as_bytes()))?;       // in the order of the file
  let chars: Vec<_> = lts.iter().map(|t| Char(type_char(*t))).collect();        // as meta shows them
  let types = ctx.array(&chars, Attr::None).ctx("pq_meta: types")?;             // one letter for each column
  let rows = ctx.atom(set.rows()).ctx("pq_meta: rows")?;                        // of all files
  let rg = longs_by_file(ctx, set.srcs.iter().map(|src| src.rg_rows.as_slice(   // for each file a list
    )))?;                                                                       // a file without groups has an empty one
  let (bytes, ubytes) = sizes(ctx, set, nc)?;                                   // compressed and decoded
  let stats = stats_of(ctx, set, &lts)?; let enc: Vec<_> = (0..nc).map(|c| {    // the bounds need the types
    l::Bool::from(set.n_rg() > 0 && set.srcs.iter().all(|src|                   // a file without rows proves nothing
      (0..src.rg_rows.len()).all(|g| src.chunk_dict(g, c))))                    // one plain chunk is enough for 0b
  }).collect();                                                                 // 1b: a dictionary in every row group
  let enc = ctx.array(&enc, Attr::None).ctx("pq_meta: encoding")?;              // one flag for each column
  let ids = longs_by_file(ctx, set.srcs.iter().map(|src| src.id.as_slice()))?;  // five numbers a file: size, times and the like
  // Preserve the established positional order.
  let keys = symbols(ctx, [                                                     // the planner reads these by name...
    &b"files"[..], b"cols", b"types", b"rows", b"rg", b"bytes",                 // ...so a new one goes to the end
    b"stats", b"ubytes", b"enc", b"ids",])?;                                    // pq.q must know every one of them
  let vals = list(ctx, &[files, cols, types, rows, rg, bytes, stats, ubytes,    // the same order as the names
    enc, ids])?;                                                                // one value for each name
  ctx.dict(keys.as_ref(), vals.as_ref()).ctx("pq_meta") }                       // a plain dictionary, no table
fn sizes<'a>(ctx: &'a l::Ctx, set: &Set, nc: usize) -> Result<(Val<'a>,         // both from the footer alone
  Val<'a>), String> {                                                           // (stored, decoded), each by file, group and column
  let (mut cf, mut uf) = (Vec::new(), Vec::new());                              // for each file
  for src in &set.srcs {                                                        // in the order given
    let m = src.md.metadata(); let (mut cg, mut ug) = (Vec::new(), Vec::new()); // for each row group
    for g in 0..m.num_row_groups() {                                            // numbered as the reader asks for them
      let group = m.row_group(g);                                               // select row group metadata
      let (mut compressed, mut raw) = (Vec::with_capacity(nc),                  // one number a column
        Vec::with_capacity(nc));                                                // of both kinds
      for c in 0..nc {                                                          // meta.rs refused nested columns, so c is the leaf too
        let col = group.column(c);                                              // column position
        compressed.push(col.compressed_size());                                 // on disk
        raw.push(col.uncompressed_size()); }                                    // as pages without a codec
      cg.push(ctx.array(&compressed, Attr::None).ctx("pq_meta: bytes")?);       // what a read costs the disk
      ug.push(ctx.array(&raw, Attr::None).ctx("pq_meta: ubytes")?); }           // and what it costs the memory
    cf.push(list(ctx, &cg)?);                                                   // one vector a row group
    uf.push(list(ctx, &ug)?); }                                                 // the same
  Ok((list(ctx, &cf)?, list(ctx, &uf)?)) }                                      // packed first, as the dictionary's keys have it
/// Build per-column bounds in global row-group order: parquet's own
/// statistics converter states each bound in the column's Arrow type, and
/// `fill_col` -- the read's own Arrow -> L step -- writes it, so a bound
/// is the value the read would give.  Absent, inexact or unrepresentable
/// bounds keep the type's null.
fn stats_of<'a>(ctx: &'a l::Ctx, set: &Set, lts: &[i16]) -> Result<Val<'a>,     // for the planner, which leaves groups out by them
  String> {                                                                     // a dictionary of min, max and null for each column
  let mut out = Vec::with_capacity(lts.len());                                  // as many as columns
  for (c, &lt) in lts.iter().enumerate() {                                      // every column
    // a symbol bound is a name: kept here, set once the scan is done
    let mut nm: Vec<(bool, usize, Vec<u8>)> = Vec::new();                       // names, set when no more are added
    let (mn, mx) = (Column::new(lt, set.n_rg()), Column::new(lt, set.n_rg()));  // one bound for each row group
    let mut nulls = Vec::with_capacity(set.n_rg());                             // one count a group
    for src in &set.srcs {                                                      // the row groups are numbered over all files
      let rgs = src.md.metadata().row_groups();                                 // in the order of the file
      // The converter states no Duration: ask for its INT64, cast back.  //
      let s = src.md.schema(); let dt = s.field(c).data_type();                 // the unit of a time decides how it is shifted
      let d = matches!(dt, DataType::Duration(_));                              // a time span: the format has no name for it
      let s = if d { Arc::new(Schema::new(s.fields().iter().enumerate()         // the same schema, with one field changed
        .map(|(i, f)| if i == c { Arc::new(f.as_ref().clone()                   // replace only the selected schema field
        .with_data_type(DataType::Int64)) } else { f.clone() })                 // the converter has no durations
        .collect::<Vec<_>>())) } else { s.clone() };                            // any other column as it is
      let sc = StatisticsConverter::try_new(&set.names[c], &s,                  // reads the footer's statistics
        src.md.parquet_schema()).ctx("pq_meta: stats")?                         // by the file's own schema
        .with_missing_null_counts_as_zero(false);                               // an unknown count must stay unknown
      let g = nulls.len();                                                      // the groups of the files before
      // A pre-2.x writer's min/max (the deprecated fields) are in SIGNED
      // order: a bound only where that is the column's own order.
      let leaf = sc.parquet_column_index();                                     // its number in the file
      let sgn = leaf.is_none_or(|i| src.md.parquet_schema().column(i)           // no order given: signed
        .sort_order() == SortOrder::SIGNED);                                    // a signed order fits numbers, not unsigned ones or text
      let old = |r: usize| !sgn && leaf.and_then(|i| rgs[r].column(i)           // r: the group in this file
        .statistics()).is_some_and(|t| t.is_min_max_deprecated());              // such bounds can be wrong for this order
      nulls.extend(sc.row_group_null_counts(rgs).ctx("pq_meta: stats")?         // the footer has statistics of the old kind
        .iter().map(|v| v.map_or(NJ, |v| v as i64)));                           // not told: null
      for (hi, col, v, ex) in [(false, &mn, sc.row_group_mins(rgs), sc          // both bounds, by the same steps
        .row_group_is_min_value_exact(rgs)), (true, &mx, sc                     // false: the writer cut the text short
        .row_group_maxes(rgs), sc.row_group_is_max_value_exact(rgs))] {         // the same for the upper bound
        let (v, ex) = (v.ctx("pq_meta: stats")?, ex.ctx("pq_meta")?);           // the bounds, and whether they are exact
        let v = if d { arrow::compute::cast(&v, dt).ctx("pq_meta")? }           // the numbers of a duration are its unit's
          else { v };                                                           // already in the column's type
        for r in 0..rgs.len() {                                                 // every row group of the file
          unsafe {                                                              // SAFETY: row g + r is inside of both columns
            put_null(lt, col, g + r);                                           // write the missing statistic
            let ok = ex.is_valid(r) && ex.value(r) && !old(r);                  // a cut or old bound is no bound
            if !ok || !v.is_valid(r) { } else if lt == KS {                     // names have no lanes: their bytes are kept
              let b = arrow::compute::cast(&v.slice(r, 1),                      // restrict the view to the requested range
                &DataType::Binary).ctx("pq_meta: stats")?;                      // its bytes
              nm.push((hi, g + r, b.as_binary::<i32>().value(0).to_vec()));     // kept until the column is complete
            } else {                                                            // a type with lanes: the converter's array fits
              let _ = fill_col(lt, col, g + r, &v.slice(r, 1)); } } } } }       // restrict the view to the requested range
    for (hi, g, b) in &nm {                                                     // the columns now own nothing that moves
      unsafe { if *hi { &mx } else { &mn }.set_name(*g, b) } }                  // write the corresponding upper or lower name
    let keys = symbols(ctx, [&b"min"[..], b"max", b"null"])?;                   // as pq.q asks for them
    let nc = ctx.array(&nulls, Attr::None).ctx("pq_meta: nulls")?;              // a count that the file leaves out is L's null
    let vals = list(ctx, &[unsafe { mn.publish(ctx) }?, unsafe {                // stored entries
      mx.publish(ctx) }?, nc])?;                                                // L's own vectors of the bounds
    out.push(ctx.dict(keys.as_ref(), vals.as_ref()).ctx("pq_meta: stats")?); }  // associate keys with values
  list(ctx, &out) }                                                             // in the order of the columns
