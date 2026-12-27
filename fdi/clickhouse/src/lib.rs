//! l-clickhouse — ClickHouse Native & MergeTree reader/writer for L via `2:`.
//!
//! Exports (all arity 1):
//!   ch_meta(files)                       -> metadata dict (no data read)
//!   ch_read((files; cols[; opts]))       -> table | dict (when codes=1b)
//!   ch_rg((files; cols; lo; hi[; opts])) -> table | dict for granule/block
//!                                           window [lo, hi) or vector ranges
//!                                           (los; his) in ONE parallel wave
//!   ch_write((table; `:out.native[; opts])) -> path
//!   ch_stream((`:src; `:dir; names))     -> rows written (splayed table).
//!                                           names: what L reads from the .d
//!                                           of a table to replace, or none
/// The names that errors of fdi/shared/ begin with.
macro_rules! say {                                                              // literals, so that format! takes them
  (data $t:literal) => { concat!("ch ", $t) };                                  // a value on its way to or from L
  (read $t:literal) => { concat!("ch_read: ", $t) };                            // a column that is read
  (write $t:literal) => { concat!("ch_write: ", $t) };                          // a column that is written
  (meta) => { "ch_meta" }; }                                                    // the facts of a file
#[path = "../../shared/args.rs"]                                                // shared by the plugins that come with L
mod args;                                                                       // paths, column names and options
mod codec;                                                                      // compressed blocks and frames
mod ffi;                                                                        // L's types and columns
mod filter;                                                                     // which rows needn't be read
mod mergetree;                                                                  // the parts of a MergeTree table
mod meta;                                                                       // what a call reads, and what L is told of it
mod native;                                                                     // files in the Native format
#[path = "../../shared/pool.rs"]                                                // par and Lock, on L's own worker threads
mod pool;                                                                       // work on L's own threads
#[path = "../../shared/probe.rs"]                                               // the probe of the plugins that come with L
mod probe;                                                                      // what a tracer sees of a read
mod read;                                                                       // columns into L
#[path = "../../shared/splay.rs"]                                               // how a file or a table is replaced
mod splay;                                                                      // splayed tables, and the replace of old data
#[path = "../../shared/stat.rs"]                                                // what tells a changed file from the one in the cache
mod stat;                                                                       // which file is this?
mod stream;                                                                     // a source into a splayed table
mod types;                                                                      // ClickHouse types and their L types
mod write;                                                                      // a table of L into a Native file
use args::*;                                                                    // how a call is read
use ffi::*;                                                                     // type tags and lists
use l::sys::{L_ATOM, L_LIST, L_VECTOR};                                         // the kinds of values
use l::{Status, Val, ValRef};                                                   // L handles
/// What an error is in L: a refused allocation is L's own 'wsfull.
fn raise(e: String) -> l::Error {                                               // e: the text, after the name of the call
  if e.ends_with(codec::WSFULL) {                                               // however deep it came from
    l::Error::new(Status::LIMIT, codec::WSFULL)                                 // q code can trap it by this name
  } else { l::Error::new(Status::ENGINE, e) } }                                 // the text is the message in L
l::abi!();                                                                      // the version that L checks when it loads this
l::plugin!(ch_meta, handle_ch_meta);                                            // names, types, sizes and bounds
l::plugin!(ch_read, handle_ch_read);                                            // all rows
l::plugin!(ch_rg, handle_ch_rg);                                                // some row groups
l::plugin!(ch_write, handle_ch_write);                                          // a table to a file
l::plugin!(ch_stream, handle_ch_stream);                                        // a file or a table to a splayed table
fn longs_of(value: ValRef<'_>, who: &str) -> Result<Vec<i64>, String> {         // the ends of the ranges
  let info = value.info().ctx(who)?;                                            // one or many
  if info.kind == L_ATOM { return Ok(vec![long_of(value, who)?]); }             // one range
  if info.kind == L_VECTOR {                                                    // many
    let n = info.len as usize;                                                  // how many
    return match info.r#type as i16 {                                           // by its width
      KJ => { let mut v = vec![0i64; n]; value.read(0, &mut v).ctx(who)?;       // the usual one
        Ok(v) }                                                                 // as they are
      KI => { let mut v = vec![0i32; n]; value.read(0, &mut v).ctx(who)?;       // `10i`
        Ok(v.into_iter().map(i64::from).collect()) }                            // widened
      KH => { let mut v = vec![0i16; n]; value.read(0, &mut v).ctx(who)?;       // short
        Ok(v.into_iter().map(i64::from).collect()) }                            // widened
      _ => Err(format!("{who}: expected long vector")), }; }                    // floats are no row group numbers
  Err(format!("{who}: expected long or long vector")) }                         // a list, a string
#[derive(Default, Clone)]                                                       // a copy for each worker
pub(crate) enum StrMode {                                                       // which columns stay text
  #[default]                                                                    // without the option
  None,                                                                         // symbols
  AllHighCard,                                                                  // where symbols would be too many
  Cols(Vec<String>), }                                                          // these by name
impl StrMode {                                                                  // for one column
  pub fn wants_col(&self, name: &str) -> bool {                                 // asked once for each
    match self {                                                                // by name, or by a rule
      StrMode::Cols(cols) => cols.iter().any(|c| c == name),                    // it was listed
      _ => false, } } }                                                         // the rule is applied by the reader
#[derive(Default, Clone)]                                                       // all off by default
pub(crate) struct RdOpts {                                                      // of read and rg
  pub codes: bool,                                                              // text as places in a dictionary
  pub zip: bool,                                                                // packed columns
  pub wide: bool,                                                               // UInt64 as decimal text
  pub strings: StrMode,                                                         // which text is not turned to symbols
  pub conds: Vec<filter::Cond>, }                                               // rows that can't pass needn't be read
fn rd_opts(ctx: &l::Ctx, opts: Option<ValRef<'_>>, who: &str) -> Result<RdOpts, // a dictionary, or a table of one
  String> {                                                                     // an unknown name is an error
  let mut r = RdOpts::default();                                                // what is not given stays off
  for (k, v) in options(ctx, opts, who)? {                                      // in any order
    if k == "where" {                                                           // a list of conditions
      r.conds = filter::conds(ctx, v.as_ref(), who)?;                           // those that can be judged here
      continue; }                                                               // a list is no flag
    if k == "strings" {                                                         // takes a flag or names
      let info = v.as_ref().info().ctx(who)?;                                   // which of the two
      if info.kind == L_ATOM && info.r#type as i16 == KB {                      // 1b or 0b
        let b: bool = v.as_ref().unbox::<l::Bool>().ctx(who)?.into();           // as a bool
        r.strings = if b { StrMode::AllHighCard }                               // on: by the rule
          else { StrMode::None };                                               // off
      } else {                                                                  // names
        let names = syms_of(ctx, v.as_ref(), who,                               // one or many
          "boolean or column symbol(s)")?;                                      // the end of the error's text
        r.strings = if names.iter().all(String::is_empty) {                     // ` alone
          StrMode::None                                                         // none
        } else {                                                                // at least one name
          StrMode::Cols(names) }; }                                             // these
      continue; }                                                               // it is no flag, so the match below must not see it
    match (k.as_str(), opt_value(v.as_ref(), who)?) {                           // all others are flags
      ("codes", OptValue::Bool(b)) => r.codes = b,                              // a pair for each text column
      ("zip", OptValue::Bool(b)) => r.zip = b,                                  // as asked
      ("wide", OptValue::Bool(b)) => r.wide = b,                                // as asked
      ("codes" | "zip" | "wide", _) =>                                          // a flag's name with something else
        return Err(format!("{who}: opt `{k} wants a boolean")),                 // 1 is not 1b
      _ => return Err(format!("{who}: unknown opt `{k}")), } }                  // a typing error must not pass silently
  Ok(r) }                                                                       // as given
fn handle_ch_meta<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>])                     // .ch.meta
  -> l::Result<Val<'a>> {                                                       // a dictionary
  let who = "ch_meta";                                                          // names a bad path in an error
  plugin(args, who, |input| {                                                   // a panic in here becomes L's error text
    let files = files_of(ctx, input, who)?;                                     // none: no table is asked about
    if files.is_empty() {                                                       // .ch.clear[]
      native::forget(); meta::forget();                                         // the unpacked bytes go, and what is known of the parts
      return list(ctx, &[]); }                                                  // and nothing to say
    let set = meta::open(&files, who)?;                                         // from headers and marks
    meta::dict(ctx, &set) }) }                                                  // no column is read
fn handle_ch_read<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>])                     // .ch.read
  -> l::Result<Val<'a>> {                                                       // a table
  let who = "ch_read";                                                          // all sources, all rows
  plugin(args, who, |input| {                                                   // L goes on after a panic, with an error
    let (files, columns, opt) = read_args(ctx, input, who, rd_opts)?;           // in any of its forms
    let set = meta::open(&files, who)?;                                         // every source's index
    let sel = read::select(&set, columns.as_deref(), opt.wide, who)?;           // the columns, and a refusal for types L lacks
    read::read_ranges(ctx, &set, &sel, &[(0, set.n_rg())], &opt, who) }) }      // all groups
fn handle_ch_rg<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>]) -> l::Result<Val<'a>> // the q code calls it for a query with a filter
{                                                                               // a table of some groups
  let who = "ch_rg";                                                            // the one call that takes ranges
  plugin(args, who, |input| {                                                   // a panic never reaches L's own frames
    let info = input.info().ctx(who)?;                                          // one list with everything
    if info.kind != L_LIST || !matches!(info.len, 4 | 5) {                      // with or without options
      return Err(format!(                                                       // a wrong count
        "{who}: (files;cols;lo;hi) or (files;cols;lo;hi;opts) expected")); }    // and what it should be
    let mut opt = RdOpts::default();                                            // off
    if info.len == 5 {                                                          // the fifth
      let ov = ctx.item(input, 4).ctx(who)?;                                    // the options
      opt = rd_opts(ctx, Some(ov.as_ref()), who)?; }                            // checked before a file is opened
    let file = ctx.item(input, 0).ctx(who)?;                                    // one path or many
    let set = meta::open(&files_of(ctx, file.as_ref(), who)?, who)?;            // every source's index
    let cols = ctx.item(input, 1).ctx(who)?;                                    // names, or an empty list for all
    let want = cols_of(ctx, cols.as_ref(), who)?;                               // None: all
    let los = longs_of(ctx.item(input, 2).ctx(who)?.as_ref(), who)?;            // the first group of each range
    let his = longs_of(ctx.item(input, 3).ctx(who)?.as_ref(), who)?;            // the group after the last
    if los.len() != his.len() {                                                 // one of each
      return Err(format!("{who}: lo/hi length mismatch")); }                    // they come in pairs
    let ng = set.n_rg() as i64;                                                 // of all sources
    let mut ranges = Vec::with_capacity(los.len());                             // ranges with a row in them
    for (&lo, &hi) in los.iter().zip(&his) {                                    // pair by pair
      if lo < 0 || hi < lo || hi > ng {                                         // outside the set
        return Err(format!("{who}: [{lo},{hi}) of {ng} row groups")); }         // names the range and the limit
      if lo < hi { ranges.push((lo as usize, hi as usize)); } }                 // an empty one is left out
    let sel = read::select(&set, want.as_deref(), opt.wide, who)?;              // a refusal for types L lacks
    read::read_ranges(ctx, &set, &sel, &ranges, &opt, who) }) }                 // in the order of the ranges
fn handle_ch_write<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>])                    // .ch.write
  -> l::Result<Val<'a>> {                                                       // the path, as it came in
  let who = "ch_write";                                                         // also names the options that are wrong
  plugin(args, who, |input| {                                                   // the panic's text becomes L's error
    let (tbl, path, dest, opts) = write_args(ctx, input, who)?;                 // what, where to, and how
    write::write_table(ctx, tbl.as_ref(), &dest, opts.as_ref()                  // the file is at dest when this returns
      .map(Val::as_ref))?;                                                      // or none were given
    Ok(path) }) }                                                               // so that calls can be chained
fn handle_ch_stream<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>])                   // .ch.stream
  -> l::Result<Val<'a>> {                                                       // the rows
  let who = "ch_stream";                                                        // the target is named behind it
  plugin(args, who, |input| {                                                   // a panic drops the unfinished table
    let (src, dst, names) = stream_args(ctx, input, who)?;                      // names: in the .d of dst
    let rows = stream::stream_table(ctx, &src, &dst, &names)?;                  // a window of rows at a time
    ctx.atom(rows).ctx(who) }) }                                                // a long
