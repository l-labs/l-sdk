//! args — how the plugins that come with L read their arguments: paths, column
//! names and options, and the text of an error.  Each plugin compiles this file
//! into itself, and says in `crate::raise` what an error becomes in L.
#![allow(dead_code)]                                                            // each plugin uses the parts that it needs
use crate::ffi::*;                                                              // type tags, names and lists
use l::sys::{L_ATOM, L_DICT, L_LIST, L_VECTOR};                                 // the kinds of values
use l::{Status, Sym, Val, ValRef};                                              // L handles and operations
/// Prefix any error with the entry point that raised it — the one
/// error-plumbing shape every module shares.
pub(crate) trait Ctx<T> { fn ctx(self, who: &str) -> Result<T, String>; }       // `?` alone would lose which call it was
impl<T, E: std::fmt::Display> Ctx<T> for Result<T, E> {                         // any error that can be shown
  fn ctx(self, who: &str) -> Result<T, String> {                                // who: the function that the user called
    self.map_err(|e| format!("{who}: {e}")) } }                                 // who failed, and why
/// Run `f` on the one argument of a call.  A panic in it is an error like any
/// other; the text of an error is the message in L.
pub(crate) fn plugin<'a>(args: &[ValRef<'a>], who: &str,                        // every entry of a plugin runs in here
  f: impl FnOnce(ValRef<'a>) -> Result<Val<'a>, String>,                        // the work, with the errors as text
) -> l::Result<Val<'a>> {                                                       // a value of L or its error
  let [input] = args else {                                                     // L passes as many as 2: was told
    return Err(l::Error::new(Status::ARG, format!(                              // the plugin entries have one argument
      "{who}: expected one argument"))); };                                     // (a list, when there is more to say)
  std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(*input)))          // here, as only here the text can say who
    .unwrap_or_else(|_| Err(format!("{who}: damaged data, or a fault in here")))// a decoder met what its author ruled out
    .map_err(crate::raise) }                                                    // the plugin knows its own errors
pub(crate) fn path_of(s: &str) -> String {                                      // as the system wants it
  s.strip_prefix(':').unwrap_or(s).to_string() }                                // a file symbol of L begins with a colon
pub(crate) fn file_path(name: String) -> (String, String) {                     // resolve a file name
  let path = path_of(&name);                                                    // the name goes into the answer, the path to the system
  (name, path) }                                                                // `files` in the header shows the first one
pub(crate) fn syms_of(ctx: &l::Ctx, value: ValRef<'_>, who: &str, what: &str) ->// what: the words for the error
  Result<Vec<String>, String> {                                                 // the names in value, whatever its form
  let info = value.info().ctx(who)?;                                            // one symbol or several?
  let bad = || format!("{who}: expected {what}");                               // one message for every wrong form
  match (info.kind, info.r#type as i16) {                                       // an atom, a vector or a list
    (L_ATOM, KS) => {                                                           // one name
      let name = value.unbox::<Sym>().ctx(who)?.as_bytes().ctx(who)?;           // its bytes belong to L
      Ok(vec![text(name, who)?.to_owned()]) }                                   // an atom: the usual call
    (L_VECTOR, KS) => read_symbols(value, info.len as usize)?                   // many names
      .into_iter().map(|name| text(name, who).map(str::to_owned)).collect(),    // as text
    (L_LIST, _) => (0..info.len as usize).map(|i| {                             // a list of names, as (f;g) makes it
      let item = ctx.item(value, i).ctx(who)?;                                  // the item
      let name = item.unbox::<Sym>().map_err(|_| bad())?.as_bytes().ctx(who)?;  // only a name will do
      Ok(text(name, who)?.to_owned())                                           // a list can hold symbols and nothing else
    }).collect(),                                                               // the first that is no name ends it
    _ => Err(bad()), } }                                                        // a string, a number, a table
pub(crate) fn files_of(ctx: &l::Ctx, value: ValRef<'_>, who: &str) ->           // files, in the order given
  Result<Vec<(String, String)>, String> {                                       // (the name as given, its path)
  Ok(syms_of(ctx, value, who, "symbol path")?.into_iter().map(                  // one or many files
    file_path).collect()) }                                                     // without the colon
pub(crate) fn cols_of(ctx: &l::Ctx, value: ValRef<'_>, who: &str) ->            // () and ` stand for all
  Result<Option<Vec<String>>, String> {                                         // None: every column
  let names = syms_of(ctx, value, who, "column symbol")?;                       // one name is as good as a list of one
  Ok((!names.iter().all(String::is_empty)).then_some(names)) }                  // () and ` name no column
pub(crate) fn long_of(value: ValRef<'_>, who: &str) -> Result<i64, String> {    // a row group, a count, a level
  let info = value.info().ctx(who)?;                                            // the type of the number, or of what is there in its place
  match info.r#type as i16 {                                                    // any whole number
    KJ => value.unbox::<i64>().ctx(who),                                        // what a plain number such as 2 is in L
    KI => value.unbox::<i32>().map(i64::from).ctx(who),                         // a short or an int never loses anything
    KH => value.unbox::<i16>().map(i64::from).ctx(who),                         // 0Nh stays a small number: the ranges refuse it
    _ => Err(format!("{who}: expected long")), } }                              // also 1b and 2f: no guess at what was meant
pub(crate) enum OptValue { Sym(Vec<u8>), Int(i64), Bool(bool), Bad(i16), }      // what an option can hold; Bad: the type of anything else
pub(crate) fn opt_value(value: ValRef<'_>, who: &str) -> Result<OptValue,       // before the option's name is looked at
  String> {                                                                     // what the value is
  let info = value.info().ctx(who)?; let ty = info.r#type as i16;               // its kind and its type decide what it can be
  if info.kind != L_ATOM { return Ok(OptValue::Bad(ty)); }                      // an option is one value, not a list
  Ok(match ty {                                                                 // the types that options have
    KS => OptValue::Sym(value.unbox::<Sym>().ctx(who)?.as_bytes().ctx(          // a codec
      who)?.to_vec()),                                                          // L's text is not ours to keep
    KB => OptValue::Bool(value.unbox::<l::Bool>().ctx(who)?.into()),            // a switch
    KJ | KI | KH => OptValue::Int(long_of(value, who)?),                        // a count or a level, of any width
    _ => OptValue::Bad(-ty), }) }                                               // negative, as L numbers the type of an atom
pub(crate) fn options<'ctx>(                                                    // the one reader of dictionaries, for reads and writes
  ctx: &'ctx l::Ctx, opts: Option<ValRef<'_>>, who: &str,                       // opts: the dictionary, if the caller gave one
) -> Result<Vec<(String, Val<'ctx>)>, String> {                                 // (name, value) for each
  let Some(opts) = opts else { return Ok(Vec::new()) };                         // no options were given
  if opts.info().ctx(who)?.kind != L_DICT {                                     // a list of pairs is a likely slip
    return Err(format!("{who}: opts must be a dict")); }                        // the only form they have
  let (keys, vals) = ctx.parts(opts).ctx(who)?;                                 // the names and the values
  let info = keys.info().ctx(who)?;                                             // one key or many
  if info.len == 0 { return Ok(Vec::new()); }                                   // ()!() asks for nothing
  if info.r#type != l::sys::L_SYM {                                             // strings as names, or numbers
    return Err(format!("{who}: opts keys must be symbols")); }                  // as in `rg`codec!(2;`zstd)
  read_symbols(keys.as_ref(), info.len as usize)?.into_iter().enumerate().map(  // a name and the place of its value
    |(i, key)| {                                                                // one entry
    let value = if vals.info().ctx(who)?.kind == l::sys::L_TABLE {              // one dictionary, `enlist d`, is a table of L
      let (names, cols) = ctx.parts(vals.as_ref()).ctx(who)?;                   // the names are the dictionary's
      let nc = names.info().ctx(who)?.len as usize;                             // its length
      let row = (0..nc).map(|c| ctx.item(cols.as_ref(), c).and_then(            // from each column
        |col| ctx.item(col.as_ref(), i))).collect::<l::Result<Vec<_>>>()        // the item of this row
        .ctx(who)?;                                                             // all, or the first error
      ctx.dict(names.as_ref(), list(ctx, &row)?.as_ref())                       // the dictionary again
    } else { ctx.item(vals.as_ref(), i) }.ctx(who)?;                            // or the value of this name
    Ok((text(key, who)?.to_owned(), value))                                     // names are compared, so they become strings
  }).collect() }                                                                // in the order given
/// An option of the wrong type: the type is named when it is one that no
/// option has.
pub(crate) fn wants(who: &str, key: &str, want: &str, v: &OptValue) -> String { // the whole text of the error
  let got = if let OptValue::Bad(t) = v { format!(" (got type {t})") }          // the number helps to find the mistake
    else { String::new() };                                                     // a number where a symbol belongs says enough
  format!("{who}: opt `{key} wants a {want}{got}") }                            // the same words for every plugin
/// A codec that a plugin writes: its name, and the least, the greatest and
/// the usual level when it has levels.
pub(crate) type WrCodec = (&'static str, Option<(i64, i64, i64)>);              // a plugin lists its own, `none` among them
/// The options of a write that all formats have: codec, level and rg.  `own`
/// sees each option first and answers whether it was one of the plugin's.
/// Returns the codec, its level (0: it has none) and the rows of a group.
pub(crate) fn write_opts(ctx: &l::Ctx, opts: Option<ValRef<'_>>, who: &str,     // checked before a file is made
  codecs: &[WrCodec], mut rg: usize,                                            // rg comes in as the format's usual size
  mut own: impl FnMut(&str, ValRef<'_>) -> Result<bool, String>,                // the format's options, or none
) -> Result<(&'static str, i64, usize), String> {                               // every codec returned is one of the list
  let (mut name, mut level) = ("none".to_string(), None);                       // judged together, in whatever order they come
  for (key, value) in options(ctx, opts, who)? {                                // name by name
    if own(&key, value.as_ref())? { continue; }                                 // read, and kept by the plugin
    match (key.as_str(), opt_value(value.as_ref(), who)?) {                     // the others hold one plain value
      ("codec", OptValue::Sym(b)) => name = String::from_utf8(b)                // names of L can hold any bytes
        .map_err(|_| format!("{who}: opt `codec utf8"))?,                       // so this one was no text
      ("level", OptValue::Int(n)) => level = Some(n),                           // its range depends on the codec
      ("rg", OptValue::Int(n)) if n > 0 => rg = n as usize,                     // the last group may hold fewer
      ("rg", OptValue::Int(_)) =>                                               // 0 or less
        return Err(format!("{who}: opt `rg must be > 0")),                      // groups without rows would never end
      ("codec", v) => return Err(wants(who, &key, "symbol", &v)),               // a string, or a number
      ("level" | "rg", v) => return Err(wants(who, &key, "long", &v)),          // 1b or 1.5 is no count
      _ => return Err(format!("{who}: unknown opt `{key}")), } }                // a misspelt option must not pass
  let Some((name, levels)) = codecs.iter().find(|c| c.0 == name) else {         // a misspelt codec must not write a plain file
    let all: String = codecs.iter().map(|c| format!("`{}", c.0)).collect();     // what the plugin can write
    return Err(format!("{who}: opt `codec `{name} (want {all})")) };            // the wrong name and the right ones
  let Some((least, most, usual)) = *levels else { return Ok((name, 0, rg)) };   // a level is ignored where there is none
  let level = level.unwrap_or(usual);                                           // a long, compared as one: nothing is cut off
  if !(least..=most).contains(&level) {                                         // refused, not moved into the range
    return Err(format!("{who}: opt `level out of range for `{name}")); }        // each codec has a range of its own
  Ok((name, level, rg)) }                                                       // the caller may narrow the level safely
/// The arguments of a read: one or many files, or (files;columns[;options]).
/// `opts` reads the options, None when there are none.
pub(crate) fn read_args<O>(ctx: &l::Ctx, input: ValRef<'_>, who: &str,          // input: the one argument of the call
  opts: impl FnOnce(&l::Ctx, Option<ValRef<'_>>, &str) -> Result<O, String>,    // each plugin has its own
) -> Result<(Vec<(String, String)>, Option<Vec<String>>, O), String> {          // files, columns (None: all), options
  let info = input.info().ctx(who)?;                                            // its shape says which form it is
  if info.kind == L_LIST && matches!(info.len, 2 | 3) {                         // the long form
    let item = |i| ctx.item(input, i).ctx(who);                                 // L hands out its own handle on each
    let (file, cols) = (item(0)?, item(1)?);                                    // the files and the columns
    let o = if info.len == 3 { Some(item(2)?) } else { None };                  // and options, perhaps
    let o = opts(ctx, o.as_ref().map(Val::as_ref), who)?;                       // a wrong option is said first
    return Ok((files_of(ctx, file.as_ref(), who)?,                              // as names and paths
      cols_of(ctx, cols.as_ref(), who)?, o)); }                                 // () and ` are every column
  let o = opts(ctx, None, who)?;                                                // the defaults
  if info.kind == L_VECTOR && info.r#type == l::sys::L_SYM && info.len == 2 {   // two files, or a file and a column
    // L collapses two symbol atoms into a vector. Keep the
    // documented file-versus-(file;column) disambiguation.
    let names = syms_of(ctx, input, who, "symbol path")?;                       // both, as text
    let [first, second]: [String; 2] = names.try_into().expect("two symbols");  // the length was checked
    return Ok(if second.is_empty() || (first.starts_with(':') &&                // only a path begins with a colon
      !second.starts_with(':')) {                                               // so the second is a column
      let want = (!second.is_empty()).then(|| vec![second]);                    // ` : every column
      (vec![file_path(first)], want, o)                                         // one file
    } else { (vec![file_path(first), file_path(second)], None, o) }); }         // two files, whole
  Ok((files_of(ctx, input, who)?, None, o)) }                                   // files only
/// The arguments of a write: (table;path[;options]).
pub(crate) fn write_args<'a>(ctx: &'a l::Ctx, input: ValRef<'_>, who: &str,     // input: the one argument of the call
) -> Result<(Val<'a>, Val<'a>, String, Option<Val<'a>>), String> {              // table, path as given, path, options
  let info = input.info().ctx(who)?;                                            // a list of two or three
  if info.kind != L_LIST || !matches!(info.len, 2 | 3) {                        // nothing else is a write
    return Err(format!("{who}: (table;path) or (table;path;opts) expected")); } // what it takes
  let item = |i| ctx.item(input, i).ctx(who);                                   // the table, the path, then maybe options
  let (tbl, path) = (item(0)?, item(1)?);                                       // what, and where to
  let name = path.unbox::<Sym>().map_err(|_| format!(                           // a string is not a path here
    "{who}: expected symbol path"))?;                                           // say so
  let dest = path_of(text(name.as_bytes().ctx(who)?, who)?);                    // without the colon
  let opts = if info.len == 3 { Some(item(2)?) } else { None };                 // none: the defaults
  Ok((tbl, path, dest, opts)) }                                                 // the plugin reads the options
/// The arguments of a stream into a splayed table: (file;directory[;names]),
/// `names` being what L reads from the `.d` of the table to replace.
pub(crate) fn stream_args(ctx: &l::Ctx, input: ValRef<'_>, who: &str,           // a list, or a symbol vector of two
) -> Result<(String, String, Vec<String>), String> {                            // paths without the colon, and the names
  let n = input.info().ctx(who)?.len;                                           // how many arguments
  if !(2..=3).contains(&n) {                                                    // nothing else
    return Err(format!("{who}: (src;dst) or (src;dst;names) expected")); }      // both forms
  let item = |i| ctx.item(input, i).ctx(who);                                   // source, target, then maybe names
  let path = |i| match &files_of(ctx, item(i)?.as_ref(), who)?[..] {            // one path
    [one] => Ok(one.1.clone()),                                                 // not the first of many
    _ => Err(format!("{who}: one file and one directory expected")), };         // a list would lose files silently
  let (src, dst) = (path(0)?, path(1)?);                                        // in this order
  let names = if n == 3 { syms_of(ctx, item(2)?.as_ref(), who, "names")         // not symbols: not a list of columns
    .unwrap_or_default() } else { vec![] };                                     // which old_table refuses if it needs one
  Ok((src, dst, names)) }                                                       // nothing on disk was looked at
/// All rows of a file, by the counts it gives for its groups or marks. None when
/// one is negative or they pass 2^63: columns are laid out by these counts.
pub(crate) fn rows_sum(rows: &[i64]) -> Option<i64> {                           // in file order
  rows.iter().try_fold(0i64, |s, &r| if r < 0 { None }                          // never a step back: two groups would share rows
    else { s.checked_add(r) }) }                                                // a sum that wraps could look like a small file
#[cfg(test)]                                                                    // not in the library
mod tests {                                                                     // what the counts of a damaged file must not do
  use super::rows_sum;                                                          // the one under test
  #[test]                                                                       // needs neither L nor a file
  fn counts_that_lie_are_refused() {                                            // each of these sums is small when it wraps or goes back
    assert_eq!(rows_sum(&[]), Some(0));                                         // a file without groups is a table without rows
    assert_eq!(rows_sum(&[3, 0, 4]), Some(7));                                  // an empty group is allowed
    assert_eq!(rows_sum(&[-5, 10]), None);                                      // 5 rows by the sum, 10 by the groups that are read
    assert_eq!(rows_sum(&[i64::MAX, i64::MAX, 7]), None); } }                   // 5 rows after the wrap
