//! l-parquet — Apache Parquet reader/writer for L, bound via `2:`.
//!
//! Exports (all arity 1 — a multi-argument call passes ONE L list):
//!   pq_meta(files)                       → footer dict (no page read)
//!   pq_read((files; cols))               → table  (cols () or ` = all)
//!   pq_rg((files; cols; lo; hi))         → table of global row groups
//!                                          [lo,hi) — the streaming door
//!   pq_write((table; `:file.parquet))    → path
//!   pq_stream((`:src.parquet; `:dstdir; names)) → rows written (splayed
//!     table; names: what L reads from the .d of a table to replace)
//!
//! `files` is a symbol atom, a symbol vector, or a list of symbol
//! atoms; `pq_read` on a bare symbol atom is the original one-file,
//! all-columns call and keeps working unchanged.
//!
//! Every entry point wraps its body in catch_unwind: a Rust panic must
//! NEVER unwind across the C FFI boundary into the L interpreter —
//! the SDK reports panics as L errors.
/// Per-function profiling, compiled out unless `--features hotpath`:
/// `hp!("pq_read")` opens a measurement scope whose report prints when
/// the entry point returns, and the functions it measures are the ones
/// carrying `#[cfg_attr(feature = "hotpath", hotpath::measure)]`.
#[cfg(feature = "hotpath")]                                                     // a build for whoever tunes this library
macro_rules! hp {                                                               // n: the name in the report
  ($n:expr) => { let _hp = hotpath::HotpathGuardBuilder::new($n).build(); }; }  // the scope ends with the function that holds it
#[cfg(not(feature = "hotpath"))]                                                // every normal build
macro_rules! hp { ($n:expr) => {}; }                                            // not one instruction is left of it
/// The names that errors of fdi/shared/ begin with.
macro_rules! say {                                                              // literals, so that format! takes them
  (data $t:literal) => { concat!("parquet ", $t) };                             // a value on its way to or from L
  (read $t:literal) => { concat!("pq_read: ", $t) };                            // a column that is read
  (write $t:literal) => { concat!("pq_write: ", $t) };                          // a column that is written
  (meta) => { "pq_meta" }; }                                                    // the facts of a file
#[path = "../../shared/args.rs"]                                                // shared by the plugins that come with L
mod args;                                                                       // paths, column names and options
mod ffi;                                                                        // L's values as lanes and names
mod meta;                                                                       // footers: the schema, the groups, their statistics
#[path = "../../shared/pool.rs"]                                                // the pool of L's threads, and a lock that TSan can see
mod pool;                                                                       // its costs and its claims
#[path = "../../shared/probe.rs"]                                               // the probe of the plugins that come with L
mod probe;                                                                      // what a tracer sees of a read
mod read;                                                                       // from pages to columns, the largest part
#[path = "../../shared/splay.rs"]                                               // the replace of a file or a table
mod splay;                                                                      // splayed tables, and the replace of old data
#[path = "../../shared/stat.rs"]                                                // the stat that tells an old file from a new one
mod stat;                                                                       // which file is this?
mod stream;                                                                     // a file into a splayed table, group by group
mod write;                                                                      // a table into a file
use args::*;                                                                    // how a call is read
use l::sys::L_LIST;                                                             // the C names of kinds and types
use l::{Status, Val, ValRef};                                                   // the safe side of the SDK
use read::fxh;                                                                  // hashes the names of fdi/shared/ffi.rs
/// What an error is in L.
fn raise(error: String) -> l::Error { l::Error::new(Status::ENGINE, error) }    // the text is the message in L
l::abi!();                                                                      // L asks for it first, and refuses a library that doesn't fit
l::plugin!(pq_meta, handle_pq_meta);                                            // reads footers only
l::plugin!(pq_read, handle_pq_read);                                            // whole files
l::plugin!(pq_rg, handle_pq_rg);                                                // some row groups
l::plugin!(pq_write, handle_pq_write);                                          // makes one file
l::plugin!(pq_stream, handle_pq_stream);                                        // makes one splayed table
#[derive(Default)]                                                              // all off
pub(crate) struct RdOpts { codes: bool, zip: bool, wide: bool, }                // how a read answers
fn rd_opts(ctx: &l::Ctx, opts: Option<ValRef<'_>>, who: &str) -> Result<RdOpts, // an option can stand in any order
  String> {                                                                     // from the third (fifth) item
  let mut result = RdOpts::default();                                           // all off, until one is named
  for (key, value) in options(ctx, opts, who)? {                                // an unknown one is an error
    match (key.as_str(), opt_value(value.as_ref(), who)?) {                     // by name and type
      ("codes", OptValue::Bool(v)) => result.codes = v,                         // text columns as (dictionary;codes)
      ("zip", OptValue::Bool(v)) => result.zip = v,                             // numbers in L's compressed form
      ("wide", OptValue::Bool(v)) => result.wide = v,                           // unsigned 64-bit numbers as text
      ("codes" | "zip" | "wide", _) => return Err(format!(                      // the name is right, the value is not
        "{who}: opt `{key} wants a boolean")),                                  // say which
      _ => return Err(format!("{who}: unknown opt `{key}")), } }                // a typing error must not pass
  Ok(result) }                                                                  // options that were not given are off
fn handle_pq_meta<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>]) ->                  // one file or many: they have to agree
  l::Result<Val<'a>> {                                                          // a dictionary of facts
  hp!("pq_meta");                                                               // --features hotpath prints this call's own time
  let who = "pq_meta";                                                          // an error of this function begins with it
  plugin(args, who, |input| {                                                   // a panic or an error becomes L's error text
    let set = meta::open(ctx, &files_of(ctx, input, who)?, who)?;               // also refuses files of different columns
    meta::dict(ctx, &set) }) }                                                  // what `.pq.meta` shows
fn handle_pq_read<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>]) ->                  // every row group of every file
  l::Result<Val<'a>> {                                                          // a table, or a dictionary with codes
  hp!("pq_read");                                                               // the time of the whole call, footers too
  let who = "pq_read";                                                          // the same word in every error below
  plugin(args, who, |input| {                                                   // so L never unwinds through its own frames
    let (files, columns, opt) = read_args(ctx, input, who, rd_opts)?;           // in any of its forms
    let set = meta::open(ctx, &files, who)?;                                    // the footers, which must agree
    let sel = read::select(&set, columns.as_deref(), opt.wide, who)?;           // which columns, and how each is decoded
    read::read(ctx, &set, &sel, 0..set.n_rg(), opt, who) }) }                   // all groups, over all files
fn handle_pq_rg<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>]) -> l::Result<Val<'a>> // the groups are counted over all files
  {                                                                             // a table, or a dictionary with codes
  hp!("pq_rg");                                                                 // a query with a filter shows up under this name
  let who = "pq_rg";                                                            // so that an error can be told from one of pq_read
  plugin(args, who, |input| {                                                   // the arguments are lent for the call only
    let info = input.info().ctx(who)?;                                          // three or more items make a mixed list
    if info.kind != L_LIST || !matches!(info.len, 4 | 5) {                      // a range is always given: there is no default
      return Err(format!(                                                       // what it takes
        "{who}: (files;cols;lo;hi) or (files;cols;lo;hi;opts) expected")); }    // both forms
    let opt = if info.len == 5 {                                                // the fifth item
      rd_opts(ctx, Some(ctx.item(input, 4).ctx(who)?.as_ref()), who)?           // the options
    } else {                                                                    // as if every option had been left out
      RdOpts::default() };                                                      // all off
    let file = ctx.item(input, 0).ctx(who)?;                                    // the files
    let set = meta::open(ctx, &files_of(ctx, file.as_ref(), who)?, who)?;       // the footers, which must agree
    let cols = ctx.item(input, 1).ctx(who)?;                                    // the columns
    let want = cols_of(ctx, cols.as_ref(), who)?;                               // None: every column
    let sel = read::select(&set, want.as_deref(), opt.wide, who)?;              // the same as in pq_read
    let lo = long_of(ctx.item(input, 2).ctx(who)?.as_ref(), who)?;              // the first row group
    let hi = long_of(ctx.item(input, 3).ctx(who)?.as_ref(), who)?;              // the row group after the last
    let ng = set.n_rg() as i64;                                                 // how many there are
    if lo < 0 || hi < lo || hi > ng {                                           // an empty range is fine: it gives the types
      return Err(format!("{who}: [{lo},{hi}) of {ng} row groups")); }           // outside of what there is
    read::read(ctx, &set, &sel, lo as usize..hi as usize, opt, who) }) }        // only the pages of these groups are read
fn handle_pq_write<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>]) ->                 // a table in memory, or one that L mapped
  l::Result<Val<'a>> {                                                          // the path, as given
  hp!("pq_write");                                                              // the encoders have names of their own below it
  let who = "pq_write";                                                         // names the writer in the text of every error
  plugin(args, who, |input| {                                                   // an unfinished file is deleted on every way out
    let (tbl, path, dest, opts) = write_args(ctx, input, who)?;                 // what, where to, and how
    write::write_table(ctx, tbl.as_ref(), &dest, opts.as_ref().map(             // the work
      Val::as_ref))?;                                                           // None: every default
    Ok(path) }) }                                                               // the same value back, so that calls can be chained
fn handle_pq_stream<'a>(ctx: &'a l::Ctx, args: &[ValRef<'a>]) ->                // from a file to a folder, never to a table in memory
  l::Result<Val<'a>> {                                                          // the number of rows
  hp!("pq_stream");                                                             // one group at a time, all under this name
  let who = "pq_stream";                                                        // so that an error can be told from one of pq_write
  plugin(args, who, |input| {                                                   // an unfinished table is deleted on every way out
    let (src, dst, names) = stream_args(ctx, input, who)?;                      // names: in the .d of dst
    let rows = stream::stream_table(ctx, &src, &dst, &names)?;                  // the count comes from what was written
    ctx.atom(rows).ctx(who) }) }                                                // a long
