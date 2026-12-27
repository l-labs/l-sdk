//! filter — the option `where`: rows that certainly fail a condition leave
//! before any other column is made of them. A condition that can't be judged
//! here drops nothing, so L's own `where` on what is left still decides.
use crate::args::{opt_value, OptValue};                                         // an atom as a value of Rust
use crate::ffi::*;                                                              // L's types
use crate::mergetree::*;                                                        // parts and the rows seen of them
use crate::meta::{Set, SrcKind};                                                // what is read
use crate::pool::par_claim;                                                     // over all of L's workers
use crate::read::{build_slices, decode_mt_fixed, read_mt_strings_granule, Sel,  // numbers of a slice...
  Slice, Ws};                                                                   // ...texts of a granule
use crate::types::ChType;                                                       // which column is plain text
use crate::Ctx;                                                                 // names for errors
use l::sys::{L_ATOM, L_CHAR};                                                   // a list of three, or no condition
use l::{Char, ValRef};                                                          // a pattern's lanes
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};                          // what the slices found so far
use std::sync::{Arc, OnceLock};                                                 // a slice is judged once
/// What a text has to be. How a pattern ends is not asked: L ends a text at its
/// first zero byte, so the end in the file can be another one.
#[derive(Clone)]                                                                // with the options
enum Test { In(i16, i64, i64), Some, Has(Vec<u8>), Starts(Vec<u8>) }            // a number from..to, of a type of L; a text not empty; with this in it; with this in front
#[derive(Clone)]                                                                // with the options
pub(crate) struct Cond { col: String, test: Test }                              // one column, one test
/// The conditions in `v`, a list of (verb; column; value); others are left out.
pub(crate) fn conds(ctx: &l::Ctx, v: ValRef<'_>, who: &str)                     // v: the option's value
  -> Result<Vec<Cond>, String> {                                                // those that can be judged here
  let info = v.info().ctx(who)?;                                                // its kind and length
  if info.kind == L_ATOM {                                                      // a name or a flag
    return Err(format!("{who}: opt `where wants a list of conditions")); }      // a mistake of the caller
  let mut out = Vec::new();                                                     // in the order given
  for i in 0..info.len as usize {                                               // each has to hold
    let c = ctx.item(v, i).ctx(who)?;                                           // (verb; column; value)
    let n = c.info().ctx(who)?;                                                 // a list, or three symbols
    if n.kind == L_ATOM || n.len != 3 { continue; }                             // a form that is not known here
    let at = |k| ctx.item(c.as_ref(), k).ctx(who);                              // one of the three
    let (verb, col, arg) = (at(0)?, at(1)?, at(2)?);                            // each a value of L
    let name = |x: ValRef<'_>| Ok::<_, String>(match opt_value(x, who)? {       // a symbol's text
      OptValue::Sym(s) => Some(s), _ => None });                                // or something else
    let (Some(verb), Some(col)) = (name(verb.as_ref())?, name(col.as_ref())?)   // both are symbols
      else { continue; };                                                       // left to L
    let is = arg.info().ctx(who)?;                                              // a pattern is a list of characters
    let test = match &verb[..] {                                                // the verbs known here
      b"ne" if name(arg.as_ref())?.is_some_and(|s| s.is_empty()) =>             // not the empty symbol
        Some(Test::Some),                                                       // which is a text without a byte
      b"like" if is.kind != L_ATOM && is.r#type == L_CHAR => pattern(           // a list of characters
        &arg.as_ref().span::<Char>().ctx(who)?.iter().map(|c| c.0)              // as bytes
          .collect::<Vec<u8>>()),                                               // its stars are looked at once
      verb => between(ctx, verb, arg.as_ref(), who)? };                         // numbers and times; None: any other verb
    if let (Some(test), Ok(col)) = (test, String::from_utf8(col)) {             // names in a file are UTF-8
      out.push(Cond { col, test }); } }                                         // to be judged
  Ok(out) }                                                                     // maybe none
/// The least and the greatest value that verb admits; None: L alone can say.
fn between(ctx: &l::Ctx, verb: &[u8], arg: ValRef<'_>, who: &str)               // arg: an atom, or two for within
  -> Result<Option<Test>, String> {                                             // of arg's own type
  let two = verb == b"within";                                                  // a pair, both ends in
  let info = arg.info().ctx(who)?;                                              // one value or more
  if two != (info.kind != L_ATOM) || two && info.len != 2 { return Ok(None); }  // L has a word for it
  let end = |k: usize| -> Result<Option<(i16, i64)>, String> {                  // one bound
    if two { lane_of(ctx.item(arg, k).ctx(who)?.as_ref(), who) }                // of a list
    else { lane_of(arg, who) } };                                               // the atom
  let (Some((t, a)), Some((u, b))) = (end(0)?, end(1)?)                         // both bounds
    else { return Ok(None); };                                                  // not a number that is exact
  if t != u { return Ok(None); }                                                // a mixed list
  let (lo, hi) = (i64::MIN, i64::MAX);                                          // the null is the least value, as in L
  Ok(match verb { b"eq" => Some((a, a)), b"within" => Some((a, b)),             // by verb
    b"ge" => Some((a, hi)), b"le" => Some((lo, a)),                             // one end is open
    b"gt" => Some((a.checked_add(1).unwrap_or(hi), hi)),                        // nothing is above the greatest: some rows stay, and L drops them
    b"lt" => Some((lo, a.checked_sub(1).unwrap_or(lo))),                        // nor below the null
    _ => None }.map(|(a, b)| Test::In(t, a, b))) }                              // any other word
/// An atom's type and value; a null is the least long, whatever its type.
fn lane_of(v: ValRef<'_>, who: &str) -> Result<Option<(i16, i64)>, String> {    // None: no whole number
  let info = v.info().ctx(who)?;                                                // its type
  if info.kind != L_ATOM { return Ok(None); }                                   // a list inside of a list
  let t = info.r#type as i16;                                                   // as this library names it
  Ok(match t {                                                                  // by width
    KJ => Some(v.unbox::<i64>().ctx(who)?),                                     // its null is the least one already
    KP => Some(v.unbox::<l::Timestamp>().ctx(who)?.0),                          // the same
    KI => wide(v.unbox::<i32>().ctx(who)?.into(), i32::MAX.into()),             // narrow ones are widened
    KD => wide(v.unbox::<l::Date>().ctx(who)?.0.into(), i32::MAX.into()),       // days
    KH => wide(v.unbox::<i16>().ctx(who)?.into(), i16::MAX.into()),             // a short
    _ => None }.map(|x| (t, x))) }                                              // text, a float, or a time that no column has
/// A narrow bound as a long; None for an infinity, which L widens to its own.
fn wide(x: i64, m: i64) -> Option<i64> {                                        // m: the type's infinity
  if x == -m - 1 { Some(i64::MIN) } else { (x.abs() < m).then_some(x) } }       // the null is the null
/// A narrow lane as a long: its null, `m`, is the least one.
fn null(x: i64, m: i64) -> i64 { if x == m { i64::MIN } else { x } }            // 0Ni is 0N
/// Can lanes of type `lt` be held against a bound of type `t`?
fn fits(lt: i16, t: i16, a: i64, b: i64) -> bool {                              // a..b: the range asked for
  let inside = |m: i64| (a == i64::MIN || -m < a && a < m)                      // a null, or a value that the lane has
    && (b == i64::MIN || b == i64::MAX || -m < b && b < m);                     // or an open end
  match lt { KP | KD => t == lt,                                                // a time against its own type
    KJ => matches!(t, KJ | KI | KH),                                            // every whole number
    KI => matches!(t, KJ | KI | KH) && inside(i32::MAX.into()),                 // below its infinity
    KH => matches!(t, KJ | KI | KH) && inside(i16::MAX.into()),                 // the same
    _ => false } }                                                              // bytes and floats are left to L
/// What a pattern asks of a text for certain; None: L alone can say.
fn pattern(p: &[u8]) -> Option<Test> {                                          // p: with its stars
  let q = p.strip_prefix(b"*").unwrap_or(p);                                    // open in front?
  let w = q.strip_suffix(b"*").unwrap_or(q);                                    // what is between them
  if w.is_empty() || w.iter().any(|c| b"*?[".contains(c)) { return None; }      // nothing to look for, or more than letters
  Some(if q.len() < p.len() { Test::Has(w.into()) }                             // anywhere in it
    else { Test::Starts(w.into()) }) }                                          // at its first byte
impl Test {                                                                     // for one text
  fn ok(&self, t: &[u8]) -> bool {                                              // false: no row of L can pass
    match self { Test::In(..) => true,                                          // not for a text
      Test::Some => !t.is_empty(), Test::Has(w) => has(t, w),                   // by the kind
      Test::Starts(w) => t.starts_with(w) } } }                                 // w has at least one byte
/// Is w in t?  Sixteen places at a time by w's first and last byte.
fn has(t: &[u8], w: &[u8]) -> bool {                                            // w: not empty
  let Some(k) = (t.len() + 1).checked_sub(w.len()) else { return false; };      // places where w can start
  let (a, z, mut i) = (w[0], w[w.len() - 1], 0);                                // i: the first place not tried
  while k >= 16 && i < k {                                                      // the last sixteen overlap
    i = i.min(k - 16);                                                          // so that none is outside
    let (x, y) = (&t[i..i + 16], &t[i + w.len() - 1..][..16]);                  // first and last bytes
    if x.iter().zip(y).fold(false, |m, (p, q)| m | (*p == a) & (*q == z))       // no branch: the compiler makes one compare of it
      && t[i..i + 15 + w.len()].windows(w.len()).any(|x| x == w) {              // rare: every byte
      return true; }                                                            // the first one is enough
    i += 16; }                                                                  // the next sixteen
  k < 16 && t.windows(w.len()).any(|x| x == w) }                                // a short text
/// The sources with only the rows that can pass; None: no condition was judged.
///
/// Dropping a row saves the bytes of the columns that are read, and costs a
/// second look at the column that is tested. So it has to save PAYS bytes for
/// each row seen: narrow columns are not filtered, and where few rows go, only
/// one slice in sixteen is still judged, to see if that changes.
pub(crate) fn narrow(ctx: &l::Ctx, set: &Set, sel: &Sel,                        // sel: the columns that will be read
  ranges: &[(usize, usize)], conds: &[Cond], who: &str)                         // ranges: their granules
  -> Result<Option<Set>, String> {                                              // the same columns, fewer rows
  const PAYS: u64 = 32;                                                         // between 19, which lost, and 98, which won
  let mut tests: Vec<(usize, &Test)> = conds.iter().filter_map(|c| {            // places in the set's list
    let i = set.names.iter().position(|n| *n == c.col)?;                        // no such column: L will say so
    match (&set.lts[i], &c.test) {                                              // text for text, numbers for numbers
      (Ok(lt), Test::In(t, a, b)) => fits(*lt, *t, *a, *b),                     // of a type that compares alike
      (lt, _) => matches!(lt, Ok(KS)) }.then_some((i, &c.test)) }).collect();   // others are left to L
  tests.sort_by_key(|t| match t.1 { Test::In(..) => 0, Test::Some => 1,         // numbers, then lengths...
    _ => 2 });                                                                  // ...then texts: by what they cost
  if tests.is_empty() { return Ok(None); }                                      // nothing can go
  let (slices, rows) = build_slices(set, ranges);                               // as the read itself cuts them
  let (seen, gone) = (AtomicU64::new(0), AtomicU64::new(0));                    // rows judged so far, and those that failed
  let left: Vec<OnceLock<Vec<Live>>> = slices.iter().map(|_| OnceLock::new())   // the rows left, granule by granule
    .collect();                                                                 // none for a Native file
  let costs: Vec<u64> = slices.iter().map(|s| (s.rows as u64).max(1) * 64)      // a text is read and searched
    .collect();                                                                 // by rows
  par_claim(ctx, &costs, Ws::default, |ws, i| {                                 // a slice a task
    let sl = &slices[i];                                                        // granules of one source
    let SrcKind::MergeTree(mt) = &set.srcs[sl.src_idx].kind                     // a part keeps lists of the rows seen
      else { return Ok(()); };                                                  // a Native block doesn't
    let wide = sel.out.iter().map(|&c| mt.col_bytes[c].1.max(0) as u64)         // unpacked bytes of the columns that are read
      .sum::<u64>() / mt.rows.max(1) as u64;                                    // for one row
    let (n, d) = (seen.load(Relaxed), gone.load(Relaxed));                      // by the other slices
    if rows > 65_536 && (wide < PAYS || n >= 65_536 && i % 16 != 0              // a small read is always judged
      && d * wide < n * PAYS) { return Ok(()); }                                // not judged: every row stays
    let mut keep: Vec<Vec<bool>> = (sl.g_lo..sl.g_hi)                           // a flag for each row seen
      .map(|g| vec![true; mt.rg_rows[g] as usize]).collect();                   // all, at first
    for &(ci, test) in &tests {                                                 // one column after the other
      if !keep.iter().flatten().any(|&k| k) { break; }                          // every row has failed
      if let Test::In(_, lo, hi) = *test {                                      // a number
        let lt = set.lts[ci].clone()?;                                          // its type in L
        let col = Column::new(lt, sl.rows);                                     // lanes for this slice, as L would get them
        let at = Slice { dst_off: 0, ..sl.clone() };                            // from the first one on
        unsafe { decode_mt_fixed(mt, ci, &at, &col, ws, who)?; }                // SAFETY: col is this task's own and has sl.rows lanes
        for (i, k) in keep.iter_mut().flatten().enumerate() {                   // in the order of the rows seen
          let v = unsafe { match lt { KP | KJ => *v_j(&col).add(i),             // SAFETY: i < sl.rows
            KH => null(*v_h(&col).add(i) as i64, i16::MIN.into()),              // a short
            _ => null(*v_i(&col).add(i) as i64, i32::MIN.into()) } };           // an int or a date
          *k &= lo <= v && v <= hi; }                                           // both ends are in
        continue; }                                                             // to the next condition
      let mut r = ws.held.part(mt, sl.src_idx, ci, who)?;                       // its files stay open for the slice
      for (g, keep) in (sl.g_lo..).zip(&mut keep) {                             // granule by granule
        if !keep.contains(&true) { continue; }                                  // nothing left to ask
        judge(mt, ci, g, &mut r, ws, test, keep, who)?; }                       // fewer flags stay
      ws.held.part = Some((sl.src_idx, ci, r)); }                               // for the next slice
    let bad = keep.iter().flatten().filter(|&&k| !k).count() as u64;            // rows that go
    gone.fetch_add(bad, Relaxed); seen.fetch_add(sl.rows as u64, Relaxed);      // for the slices to come
    let _ = left[i].set((sl.g_lo..).zip(&keep).map(|(g, keep)| {                // flags become places
      if !keep.contains(&false) { return mt.live[g].clone(); }                  // as it was
      Some((0..keep.len()).filter(|&p| keep[p]).map(|p| mt.live[g].as_ref()     // the rows that a DELETE left are counted
        .map_or(p as u32, |l| l[p])).collect()) }).collect());                  // by their place in the file
    Ok(()) })?;                                                                 // every slice is judged
  let mut out = set.clone();                                                    // the cached parts stay as they are
  for (si, src) in out.srcs.iter_mut().enumerate() {                            // part by part
    let SrcKind::MergeTree(mt) = &src.kind else { continue; };                  // a file is read whole
    let (mut live, mut rows) = (mt.live.clone(), mt.rg_rows.clone());           // of all its granules
    for (sl, l) in slices.iter().zip(&left).filter(|(s, _)| s.src_idx == si) {  // those that were judged
      for (g, l) in (sl.g_lo..).zip(l.get().into_iter().flatten()) {            // a list each
        live[g] = l.clone();                                                    // what stays of the granule
        rows[g] = l.as_ref().map_or(mt.stored[g], |l| l.len() as i64); } }      // and how many
    src.rg_rows = Arc::new(rows.clone());                                       // the reader counts by these
    src.kind = SrcKind::MergeTree(Arc::new(mt.with_rows(live, rows))); }        // the same files, other rows
  Ok(Some(out)) }                                                               // to be read in place of the set
/// Clear the flags of granule g's rows whose text in column ci fails the test.
#[allow(clippy::too_many_arguments)]                                            // a worker's scratch and one granule
fn judge(mt: &MtPart, ci: usize, g: usize, r: &mut ColReader, ws: &mut Ws,      // r: the column's streams
  test: &Test, keep: &mut [bool], who: &str) -> Result<(), String> {            // keep: a flag a row seen
  let sub = &mt.subs[ci];                                                       // where the column is
  if matches!(test, Test::Some) && matches!(mt.types[ci], ChType::String)       // plain text
    && sub.string_v1 && !sub.is_sparse && sub.names.len() == 2 {                // with its lengths apart
    r.at(0, g, &mut ws.zs)?.read_exact(mt.stored[g] as usize * 8,               // the lengths alone
      &mut ws.sizes, &mut ws.zs)?;                                              // no text is unpacked
    for (p, k) in keep.iter_mut().enumerate() {                                 // by the row's place in the file
      let at = mt.live[g].as_ref().map_or(p, |l| l[p] as usize) * 8;            // eight bytes a row
      *k &= ws.sizes[at..at + 8] != [0; 8]; }                                   // a length of 0 is the empty text
    return Ok(()); }                                                            // the flags are set
  read_mt_strings_granule(mt, ci, g, r, ws, who)?;                              // the texts of the rows seen
  for (k, &(st, n)) in keep.iter_mut().zip(&ws.spans) {                         // one for each flag
    *k = *k && test.ok(if n == 0 { &[] } else { &ws.str_buf[st..st + n] }); }   // a row that failed isn't asked again
  Ok(()) }                                                                      // to the next granule
#[cfg(test)]                                                                    // without L
mod tests {                                                                     // the search alone
  use super::*;                                                                 // what is tested
  #[test]                                                                       // every place of a word, in texts up to 70 bytes
  fn a_word_is_found_wherever_it_is() {                                         // and only there
    for w in [&b"g"[..], b"gg", b"google", b"goooooooooooooooe"] {              // one byte, two, some, more than sixteen
      for n in 0..70 {                                                          // below, at and above the width
        for bg in *b"zge" {                                                     // other bytes, and the word's own
          let blank = vec![bg; n];                                              // a text of one letter
          assert_eq!(has(&blank, w), blank.windows(w.len()).any(|x| x == w));   // by the plain search
          for at in 0..(n + 1).saturating_sub(w.len()) {                        // each place
            let mut t = blank.clone();                                          // the text
            t[at..at + w.len()].copy_from_slice(w);                             // with the word in it
            assert!(has(&t, w), "{n} {at}");                                    // found
            t[at + w.len() - 1] = b'!';                                         // its last byte is wrong
            assert_eq!(has(&t, w), t.windows(w.len()).any(|x| x == w)); }       // as the plain search says
        } } } }                                                                 // all lengths
  #[test]                                                                       // which patterns are judged here
  fn only_letters_between_stars_are_judged() {                                  // the rest is L's
    for p in ["", "*", "**", "*a*b*", "a?c", "*[ab]*", "a*b"] {                 // classes, any byte, stars inside
      assert!(pattern(p.as_bytes()).is_none(), "{p}"); }                        // left to L
    assert!(matches!(pattern(b"*ab*"), Some(Test::Has(w)) if w == b"ab"));      // anywhere
    assert!(matches!(pattern(b"*ab"), Some(Test::Has(w)) if w == b"ab"));       // an end can lie behind a zero byte
    assert!(matches!(pattern(b"ab*"), Some(Test::Starts(w)) if w == b"ab"));    // in front
    assert!(matches!(pattern(b"ab"), Some(Test::Starts(w)) if w == b"ab")); } } // the whole text begins so
