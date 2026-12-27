//! stat — which file is this?  The one way to open a file by its name, L's own
//! key of a file, a cache that keeps what was read from it for as long as the
//! key holds, and two small answers that the metadata of every plugin has.
//! Each plugin compiles this file into itself.
use crate::ffi::list;                                                           // a list of L values
use crate::pool::Lock;                                                          // guards the cache
use crate::Ctx;                                                                 // names the call in an error
use l::{Attr, Val};                                                             // L handles
use std::collections::BTreeMap;                                                 // files by path
use std::fs::{File, Metadata, OpenOptions};                                     // a file, and what the system says of it
use std::io::{self, Read};                                                      // whole files, for the plugins that want them
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};                           // the numbers in a stat, and O_NONBLOCK
use std::path::Path;                                                            // names of files
use std::time::{SystemTime, UNIX_EPOCH};                                        // how old is a change?
/// Open the file `path` to read it; and what the system says of it.  A link may
/// lead there, but the file has to be a regular one: a pipe would let the
/// open wait for a writer, for ever if there is none.  So the open never waits,
/// and what is asked is the open file: the name can be another's by then.
pub fn open(path: impl AsRef<Path>) -> io::Result<(File, Metadata)> {           // for every file that a user can name
  let f = OpenOptions::new().read(true)                                         // nothing is written through it
    .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY).open(&path);               // no effect on a regular file
  let m = match &f { Ok(f) => f.metadata(),                                     // what was opened
    Err(_) => std::fs::metadata(&path) };                                       // a socket has a name, but cannot be opened
  match (f, m) {                                                                // both answers count
    (_, Ok(m)) if !m.is_file() =>                                               // a pipe, a device, a directory or a socket
      Err(io::Error::other("not a regular file")),                              // as splay.rs says it of a file to replace
    (f, m) => Ok((f?, m?)), } }                                                 // why it could not be opened comes first
/// All bytes of the file `path`.
#[allow(dead_code)]                                                             // Parquet reads its files in pieces
pub fn read(path: impl AsRef<Path>) -> io::Result<Vec<u8>> {                    // for small files, or packed ones
  let mut b = Vec::new(); open(path)?.0.read_to_end(&mut b)?;                   // it asks the file for its size
  Ok(b) }                                                                       // to its end
/// The text of the file `path`.
#[allow(dead_code)]                                                             // Parquet has no text files
pub fn text(path: impl AsRef<Path>) -> io::Result<String> {                     // bytes that are not UTF-8 are an error
  io::read_to_string(open(path)?.0) }                                           // all of it
/// What the filesystem says this file IS: the host's stat key (L's
/// sk(): dev, ino, size, ns mtime, ns ctime).  What is cached is reused
/// only for a file that still answers with the same key, so an edit in
/// place, a replacement, a restored mtime or a reused inode all miss.
/// A key whose ctime is under 20 ms old (or ahead of the clock) is
/// RACY: a same-size rewrite inside one kernel tick keeps every field,
/// so a racy key is neither looked up nor kept.
#[derive(Clone, PartialEq)]                                                     // every field must be equal
pub struct Key {                                                                // one state of a file
  path: String, dev: u64, ino: u64, size: u64, mtime: (i64, i64),               // filesystem location, dev, ino
  ctime: (i64, i64), }                                                          // change time for the file identity check
/// The racy rule, sk()'s: ctime within 20 ms of now, or in the future.
fn racy(ct: (i64, i64)) -> bool {                                               // too young to trust
  let c = ct.0 as i128 * 1_000_000_000 + ct.1 as i128;                          // in ns; 128 bits hold any second
  SystemTime::now().duration_since(UNIX_EPOCH)                                  // sample the clock
    .map_or(true, |d| d.as_nanos() as i128 - c < 20_000_000) }                  // a clock before 1970 is young, too
/// The key of `path` from its stat, None while it is racy; and the identity
/// that L compares, -90!'s order: size, mtime, inode, device, ctime.
pub fn key_of(path: &str, st: &std::fs::Metadata) -> (Option<Key>, [i64; 5]) {  // st: of the open file, or of the path
  let key = Key {                                                               // the state that the bytes belong to
    path: path.to_string(), dev: st.dev(), ino: st.ino(), size: st.len(),       // which file, and its extent
    mtime: (st.mtime(), st.mtime_nsec()), ctime: (st.ctime(), st.ctime_nsec()), // the last write, and the last change
  };                                                                            // two files that agree in all of it are one
  let rk = racy(key.ctime); let ns = |t: (i64, i64)| {                          // whole ns, as L keeps them
    t.0.wrapping_mul(1_000_000_000).wrapping_add(t.1) };                        // C's -fwrapv
  let id = [key.size as i64, ns(key.mtime), key.ino as i64, key.dev as i64,     // what L compares later: size first
    if rk { i64::MIN } else { ns(key.ctime) }];                                 // a racy one equals no other
  ((!rk).then_some(key), id) }                                                  // without a key nothing is cached
/// Refuses what was read from `path`, whose state is `st` now, if that is no
/// longer `id`, the state that its index belongs to: a rewrite in place keeps
/// the descriptor. To be asked after the last byte. All but the ctime counts:
/// a rename over the file changes that, and so does a hard link, not the rows.
/// One case passes: a rewrite of the same size that began before the read and
/// goes on during it, as its mtime is the time of its start. The guides ask
/// for a rename.
pub fn same(path: &str, st: std::io::Result<std::fs::Metadata>, id: &[i64; 5],  // st: of the open file, or of the path
  who: &str,) -> Result<(), String> {                                           // who: the call, for the error
  let st = st.map_err(|e| format!("{who}: {path}: {e}"))?;                      // gone, or no rights to it any more
  if key_of(path, &st).1[..4] == id[..4] { return Ok(()); }                     // size, mtime, inode, device
  Err(format!("{who}: {path}: the file was replaced meanwhile")) }              // rows of two files, or another index
/// What was read from files, for as long as their keys hold.  The files used
/// last stay: 32 of them in any case, more while all of it fits a 64th of the
/// computer's memory and 1 GB.  A count alone would not do: a call walks all
/// files of a table in one order, so a table of one file more than the count
/// would find none of them.  A pool::Lock (a pthread mutex), so TSan sees the
/// hand-off between the threads of a peach that read the same file.
pub struct Kept<T>(Lock<Files<T>>);                                             // T is cheap to clone: it shares
struct Files<T> {                                                               // behind the lock
  at: BTreeMap<String, Entry<T>>,                                               // by path: a new state takes the place of the old one
  bytes: usize, turn: u64, }                                                    // of all entries; and a clock that ticks with every use
struct Entry<T> { key: Key, what: T, bytes: usize, used: u64 }                  // used: the turn of the last use
const FEW: usize = 32;                                                          // always kept, whatever their size
fn room() -> usize {                                                            // for everything beyond the few
  let (n, b) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES),                   // the size of the memory
    libc::sysconf(libc::_SC_PAGESIZE)) };                                       // in pages, and of a page
  (n.max(0) as usize).saturating_mul(b.max(0) as usize)                         // -1 when the system does not say: then only the few
    .min(64 << 30) / 64 }                                                       // at most 1 GB
impl<T: Clone> Kept<T> {                                                        // one static for each kind of source
  pub const fn new() -> Self {                                                  // made at compile time
    Self(Lock::new(Files { at: BTreeMap::new(), bytes: 0, turn: 0 })) }         // empty
  pub fn get(&self, key: &Option<Key>) -> Option<T> {                           // None: read the file
    let key = key.as_ref()?;                                                    // racy: no lock at all
    self.0.with(true, |c| {                                                     // short: nothing is read in here
      c.turn += 1;                                                              // the clock goes on
      let e = c.at.get_mut(&key.path).filter(|e| e.key == *key)?;               // the same file in the same state
      e.used = c.turn;                                                          // the last to be forgotten
      Some(e.what.clone())                                                      // shared with the cache
    }).flatten() }                                                              // the lock waits, so there is an answer
  #[allow(dead_code)]                                                           // the Parquet plugin keeps footers only, which cannot go stale
  pub fn clear(&self) {                                                         // .ch.clear[]
    self.0.with(true, |c| { c.at.clear(); c.bytes = 0; }); }                    // readers keep their share
  /// Keep `what`, which takes about `bytes`, after a read that succeeded.
  pub fn put(&self, key: Option<Key>, what: &T, bytes: usize) {                 // the same file from two threads takes one place
    let Some(key) = key else { return; };                                       // racy: never kept
    self.0.with(true, |c| c.put(key, what.clone(), bytes, room())); } }         // T is shared with the caller
impl<T> Files<T> {                                                              // apart from the lock, for the test
  fn put(&mut self, key: Key, what: T, bytes: usize, room: usize) {             // room: what all may take
    self.turn += 1; self.bytes += bytes;                                        // one more
    let new = Entry { key, what, bytes, used: self.turn };                      // the newest of all
    if let Some(old) = self.at.insert(new.key.path.clone(), new) {              // the file had another state, or another thread read it
      self.bytes -= old.bytes; }                                                // that one is gone
    while self.at.len() > FEW && self.bytes > room {                            // too much, and more than the few
      let Some(p) = self.at.iter().min_by_key(|e| e.1.used)                     // the one not used for longest
        .map(|e| e.0.clone()) else { return; };                                 // there is one: more than the few are left
      if let Some(e) = self.at.remove(&p) { self.bytes -= e.bytes; }            // its readers keep their share of it
    } } }                                                                       // what is left fits, or is few
/// L type char for `meta`'s `t` column — the host's own table, indexed
/// by type number.
pub fn type_char(lt: i16) -> u8 {                                               // spell the L column type
  const T: &[u8] = b"*bg*xhijefcspmdznuvt";                                     // the place is the type's number
  *T.get(lt as usize).unwrap_or(&b'*') }                                        // a type without a letter shows as *
pub fn longs_by_file<'a, 'data>(                                                // a list of vectors, one a file
  ctx: &'a l::Ctx, files: impl Iterator<Item = &'data [i64]>,                   // context owning the handles, files
) -> Result<Val<'a>, String> {                                                  // a list with a vector of longs for each file
  let values = files.map(|data| ctx.array(data, Attr::None).ctx(say!(meta)))    // L's own copy
    .collect::<Result<Vec<_>, _>>()?;                                           // the first refused vector ends it
  list(ctx, &values) }                                                          // also for one file: a list of one
#[cfg(test)]                                                                    // which files are forgotten needs no file and no L
mod tests {                                                                     // the cache alone
  use super::*;                                                                 // its private parts
  fn key(i: usize, mt: i64) -> Key {                                            // file i in the state mt
    Key { path: format!("/t/{i}"), dev: 1, ino: i as u64, size: 9,              // all but the times are fixed
      mtime: (mt, 0), ctime: (mt, 0) } }                                        // long ago, so never racy
  #[test]                                                                       // a table larger than the old count
  fn a_walk_over_many_files_finds_them_all() {                                  // the same order each time, as every call has it
    let c = Kept::new();                                                        // empty
    for i in 0..1000 { c.put(Some(key(i, 1)), &i, 1); }                         // the first call reads all of them
    for i in 0..1000 { assert_eq!(c.get(&Some(key(i, 1))), Some(i)); }          // the second reads none
    assert_eq!(c.get(&Some(key(7, 2))), None);                                  // changed since then: read again
    c.put(Some(key(7, 2)), &70, 1);                                             // the new state
    assert_eq!(c.get(&Some(key(7, 2))), Some(70));                              // is found
    assert_eq!(c.get(&Some(key(7, 1))), None); }                                // and the old one is gone
  #[test]                                                                       // files that are too large to keep them all
  fn the_least_used_go_first_and_a_few_always_stay() {                          // by size, then by use
    let mut f = Files { at: BTreeMap::new(), bytes: 0, turn: 0 };               // with a room of our choice
    for i in 0..40 { f.put(key(i, 1), i, 10, 350); }                            // 35 have room
    assert_eq!((f.at.len(), f.bytes), (35, 350));                               // the sum is kept right
    assert!(!f.at.contains_key("/t/4") && f.at.contains_key("/t/5"));           // the five oldest went
    f.put(key(99, 1), 99, 5000, 350);                                           // one that is too large alone
    assert_eq!(f.at.len(), FEW);                                                // stays, with the newest of the others
    assert!(f.at.contains_key("/t/99")); } }                                    // never the one that was just read
