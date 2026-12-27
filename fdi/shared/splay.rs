//! splay — how the plugins that come with L write a splayed table or a data
//! file.  Each plugin compiles this file into itself; it is no part of the SDK.
//!
//! On-disk formats (the native splay layouts `get`/`\l` load directly):
//!
//!   fixed width   [u32 0][i16 type][u16 0][i64 count][16B 0] + payload
//!                 — a 32-byte header (type at offset 4, count at 8),
//!                 then the raw vector payload.
//!   symbols / .d  [0xFF 0x01][i16 type=KS][i32 count] + NUL-terminated
//!                 strings — interned pointers have no stable disk form,
//!                 so symbols serialize as their bytes.
//!
//! Both layouts put the count in a fixed slot, so a stream appends raw
//! chunk after raw chunk and PATCHES the count once at the end — no
//! rewrite, no buffering of more than one chunk.
//!
//! A table is built BESIDE `dst` and exchanged with it: a splay is only a
//! table once its counts are patched, and a stream that dies half way would
//! otherwise leave a `.d` naming every column beside column files whose
//! headers still say zero rows — which `get`/`\l` load, silently, as an empty
//! table.  So a failed stream leaves the PREVIOUS splay exactly as it was, and
//! a successful one REPLACES it whole: no column file from an earlier schema
//! survives into the new table.  Only a splay is ever replaced: a `dst` that
//! holds anything else is refused and left as it is.  A data file is written
//! beside its place, too.  Whatever is replaced, the new data is on the disk
//! before the old goes, so a power cut leaves one of them, whole.
use crate::ffi::KS;                                                             // names have a layout of their own
use crate::Ctx;                                                                 // names the call in an error
use std::ffi::{c_int, CString, OsStr, OsString};                                // names as the system has them
use std::fs::{self, File};                                                      // files and directories
use std::io::{self, Seek, SeekFrom, Write};                                     // the kinds of errors, and the header's slots
use std::os::unix::ffi::OsStrExt;                                               // names compare as bytes
use std::path::{Path, PathBuf};                                                 // joined names
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};                        // numbers the scratch paths
/// A scratch path that must NOT survive a failure.  A data file is
/// only a file once its end is on disk and a splay is only a table
/// once its counts are patched, so a write that fails — an error return
/// OR a panic unwinding through it — has to take its half-written bytes
/// with it, or the next read over the directory picks them up.  Drop is
/// what removes them; `keep` is what a completed rename calls instead.
struct Scratch(Option<PathBuf>, bool);                                          // unpublished scratch path and directory flag
impl Scratch {                                                                  // made before the work, dropped after it
  /// A new scratch path beside `path`, made by `make`, and the guard
  /// that removes it.  The pid and the counter keep processes and threads
  /// apart, but a killed process can leave its scratch behind and its pid
  /// comes round again: `make` must fail on a path that exists, and the
  /// next name is tried, so nothing here opens or deletes another's work.
  /// The name ends in `.tmp`: a pattern for data files passes it by.
  fn new<T>(path: &str, dir: bool, make: impl Fn(&str) -> io::Result<T>,        // stage output beside its destination
  ) -> io::Result<(String, T, Scratch)> {                                       // the path, what make made, its guard
    static N: AtomicUsize = AtomicUsize::new(0);                                // distinguish concurrent writes in this process
    loop {                                                                      // until a name is free
      let p = format!("{}.{}.{}.tmp", path.trim_end_matches('/'),               // beside the target, so that the rename stays on one disk
        std::process::id(), N.fetch_add(1, Relaxed));                           // separate processes and overlapping calls
      match make(&p) {                                                          // create it, exclusively
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}                // someone else's: leave it, try the next
        r => return r.map(|t|                                                   // ours
          (p.clone(), t, Scratch(Some(p.into()), dir))), } } }                  // arm cleanup for a failed write
  fn keep(&mut self) { self.0 = None; } }                                       // disarm cleanup after publishing the output
impl Drop for Scratch {                                                         // on an error and on a panic
  fn drop(&mut self) {                                                          // clean up an abandoned staging path
    if let Some(p) = self.0.take() {                                            // only unpublished paths need cleanup
      let _ = if self.1 {                                                       // a directory or a file
        fs::remove_dir_all(p)                                                   // remove an incomplete splay
      } else {                                                                  // single file staging path
        fs::remove_file(p) }; } } }                                             // remove an incomplete data file
/// A new file that a plugin fills.  A process can have a limit for the size of
/// a file (`ulimit -f`), and a write that starts there ends the whole program,
/// L or whatever loaded it, by the signal SIGXFSZ.  How a program takes signals
/// is not a plugin's to change, so no write starts there: it is the error that
/// the system gives where the signal is ignored.  Every error names the file
/// that the caller asked for, not the scratch path.
pub(crate) struct Out { f: File, name: String, at: u64, max: u64 }              // at: where the next byte goes
impl Out {                                                                      // made for each file that is written here
  fn new(f: File, name: String) -> Self {                                       // f: new and empty
    let mut m = libc::rlimit { rlim_cur: 0, rlim_max: 0 };                      // the system fills it in
    // SAFETY: m is ours, and the call writes nothing else.
    let r = unsafe { libc::getrlimit(libc::RLIMIT_FSIZE, &mut m) };             // the limit of this process, in bytes
    let max = if r == 0 { m.rlim_cur } else { u64::MAX };                       // no limit is the largest number
    Self { f, name, at: 0, max } } }                                            // from the start of the file
impl Write for Out {                                                            // plugins put their own buffer before it
  fn write(&mut self, b: &[u8]) -> io::Result<usize> {                          // up to the limit, as the system does it
    let n = (b.len() as u64).min(self.max.saturating_sub(self.at));             // what still has room
    let r = if n == 0 && !b.is_empty() {                                        // none has: this write would raise the signal
      Err(io::Error::from_raw_os_error(libc::EFBIG))                            // "File too large"
    } else { self.f.write(&b[..n as usize]) };                                  // the rest comes with the next call
    let n = r.map_err(|e| io::Error::new(e.kind(),                              // the kind stays: write_all goes on after EINTR
      format!("{}: {e}", self.name)))?;                                         // which file, for a full disk too
    self.at += n as u64;                                                        // a write can be a short one
    Ok(n) }                                                                     // bytes that the system has
  fn flush(&mut self) -> io::Result<()> { Ok(()) } }                            // nothing is held back here
impl Seek for Out {                                                             // for the count in a header
  fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {                         // as in a file
    self.at = self.f.seek(to)?;                                                 // the limit counts from the start
    Ok(self.at) } }                                                             // the new place
/// Let `write` fill a new file beside `dst`, then rename it to `dst`: one
/// step on every file system, so a reader finds the old file or the new.
/// The new one is synced first, unless there is nothing at `dst` to lose.
/// It gets the mode of the old one, and a link at `dst` stays: the file that it
/// points to is replaced.
pub(crate) fn replace_file<T>(who: &str, dst: &str,                             // T: what write knows about the file
  write: impl FnOnce(Out) -> Result<(T, Out), String>)                          // it gives the file back, with nothing left in a buffer
  -> Result<T, String> {                                                        // what write knows, or the first error
  let (at, name) = (format!("{who}: {dst}"), dst.to_string());                  // names the target in every error
  let real = match fs::symlink_metadata(dst) {                                  // what is there now
    Ok(m) if m.is_symlink() => Some(fs::canonicalize(dst).ctx(&at)?),           // where it leads; to nothing is an error
    _ => None, };                                                               // a file, or no such name
  let dst = match &real {                                                       // the name to replace
    Some(p) => p.to_str().ok_or(format!("{at}: utf8 path"))?,                   // the end of the link
    None => dst, };                                                             // the name itself
  if fs::metadata(dst).is_ok_and(|m| !m.is_file()) {                            // a pipe, a device or a directory
    return Err(format!("{at}: not a regular file")); }                          // a rename would put a file in its place
  let (tmp, file, mut new) = Scratch::new(dst, false, |p|                       // beside its destination
    File::create_new(p)).ctx(&at)?;                                             // a file that nobody else has
  if let Some(m) = mode(dst) { grant(&tmp, m).ctx(&at)?; }                      // before a byte is in it: the old file may be private
  let (r, file) = write(Out::new(file, name))?;                                 // its errors carry their own text
  close(file).ctx(&at)?;                                                        // before the old file is touched
  let old = match fs::symlink_metadata(dst) {                                   // is there something to lose?
    Err(e) if e.kind() == io::ErrorKind::NotFound => false,                     // no
    r => r.map(|_| true).ctx(&at)?, };                                          // unknown is not absent
  if old { sync(Path::new(&tmp)).ctx(&at)?; }                                   // the new data first
  fs::rename(&tmp, dst).ctx(&at)?;                                              // in one step
  new.keep();                                                                   // it is not at tmp now
  if old { sync(above(dst)).map_err(|e| format!(                                // the rename itself
    "{at}: {e}; the new file is in place"))?; }                                 // the old one is gone
  Ok(r) }                                                                       // the new file is at dst
/// Close a file that was written.  Some file systems, NFS among them, say only
/// now that a disk or a quota is full, and dropping a File would not look.
fn close(f: Out) -> io::Result<()> {                                            // for every file that is written here
  use std::os::fd::IntoRawFd;                                                   // the descriptor is ours from here on
  let fd = f.f.into_raw_fd();                                                   // and is closed once
  // SAFETY: fd was open and nobody else has it.
  if unsafe { libc::close(fd) } == 0 { Ok(()) }                                 // the system has all the bytes
  else { Err(io::Error::last_os_error()) } }                                    // the file is not whole
/// The permissions of what is at `p`; its owner may read and write in any case,
/// or the steps of a replace could not.  None: nothing is there.
fn mode(p: &str) -> Option<u32> {                                               // nor can it be asked for: then the usual one holds
  use std::os::unix::fs::PermissionsExt;                                        // the bits of chmod
  let m = fs::metadata(p).ok()?;                                                // through a link
  let own = if m.is_dir() { 0o700 } else { 0o600 };                             // a directory has to be entered, too
  Some(m.permissions().mode() & 0o7777 | own) }                                 // without the kind of the file
fn grant(p: &str, m: u32) -> io::Result<()> {                                   // as chmod does
  use std::os::unix::fs::PermissionsExt;                                        // the bits again
  fs::set_permissions(p, fs::Permissions::from_mode(m)) }                       // our own new file, so it is allowed
/// Does this error say that the kernel or the file system cannot do what
/// was asked?  EINVAL, ENOSYS, ENOTSUP and EOPNOTSUPP.
fn unsupported(e: &io::Error) -> bool {                                         // not: that it failed
  let n = if cfg!(target_os = "macos") { [22, 78, 45, 102] }                    // each system has its own numbers
    else { [22, 38, 95, 95] };                                                  // two of them are one on Linux
  e.raw_os_error().is_some_and(|e| n.contains(&e)) }                            // no number: some other error
/// Wait until the disk has the file or directory `p`.  A file system that
/// cannot do this for a directory has said so, and gives what it can.  An
/// error in writing the file out earlier, after it was closed, comes here
/// too.  On macOS sync_all is F_FULLFSYNC: the drive empties its cache.
fn sync(p: &Path) -> Result<(), String> {                                       // an error names the path
  match File::open(p).and_then(|f| f.sync_all()) {                              // what other descriptors wrote too
    Err(e) if unsupported(&e) && p.is_dir() => Ok(()),                          // not possible here
    r => r.map_err(|e| format!("{}: {e}", p.display())), } }                    // a full or failing disk can show here first
/// The directory that holds the name `p`.
fn above(p: &str) -> &Path {                                                    // to sync a rename in it
  Path::new(p).parent().filter(|d| *d != Path::new(""))                         // a bare name has none
    .unwrap_or(Path::new(".")) }                                                // it is in the current one
/// Can a column of this name be one file in the table's directory?  The
/// name comes from the source file, which can hold any text; `.d` is the
/// list of the columns.
fn file_name_ok(n: &str) -> bool {                                              // no name may lead out of the directory
  !matches!(n, "" | "." | ".." | ".d") && !n.contains(['/', '\0']) }            // every other name is one file
/// The files of the splayed table at `dst`: `.d`, the columns it names,
/// and the `#` and `##` files L keeps beside a nested column.  `names` is
/// what L reads from `.d`: only L knows every form that it saves.  Empty
/// when nothing is there, or an empty directory.  ANYTHING else is an error,
/// because the caller is about to replace what it finds: a wrong path (a
/// home directory, a database root, a partition, a link) must cost the
/// user nothing.
fn old_table(dst: &str, names: &[String]) -> Result<Vec<OsString>,              // names of what a replace may delete
  String> {                                                                     // or why nothing may be
  let no = |why: String| format!("{why}, so nothing was replaced");             // every refusal says that much
  match fs::symlink_metadata(dst) {                                             // look at a link itself, not through it
    Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),         // a new table
    Err(e) => return Err(e.to_string()),                                        // unknown is not absent
    Ok(m) if !m.is_dir() => return Err(no("not a directory".into())),           // a file, a link, a device
    Ok(_) => {} }                                                               // look inside
  let have = fs::read_dir(dst).and_then(|d| d.map(|e| Ok(e?.file_name()))       // every entry, hidden ones too
    .collect::<io::Result<Vec<_>>>()).map_err(|e| e.to_string())?;              // a read error is not an empty directory
  if have.is_empty() { return Ok(have); }                                       // nothing to lose
  let dir = Path::new(dst);                                                     // the directory
  let plain = |n: &OsStr| fs::symlink_metadata(dir.join(n))                     // is this entry a file,
    .is_ok_and(|m| m.is_file());                                                // not a directory or a link?
  if !plain(".d".as_ref()) {                                                    // the mark of a splayed table
    return Err(no("it holds files but no .d: not a splayed table".into())); }   // a database root, a partition, a home
  if names.is_empty() {                                                         // L could not read it as one
    return Err(no("its .d is not a list of columns, or not given".into())); }   // some other file called .d
  let names: std::collections::HashSet<_> = names.iter()                        // a table can have thousands
    .map(|n| n.as_bytes()).collect();                                           // as bytes, like the names on disk
  for f in &have {                                                              // now every entry must be accounted for
    let b = f.as_bytes();                                                       // names are bytes on disk
    let of = |tail: &[u8]| b.strip_suffix(tail).is_some_and(|n|                 // the column this could belong to
      names.contains(n));                                                       // is one that .d names
    if !(b == b".d" || of(b"") || of(b"#") || of(b"##")) || !plain(f) {         // one stranger is enough
      return Err(no(format!("{f:?} in it is not a column of the table"))); } }  // name it: the user can look
  Ok(have) }                                                                    // a table and nothing else
/// Append `name` to `buf` as a symbol file has it: its bytes, then a zero byte.
pub(crate) fn put_name(buf: &mut Vec<u8>, name: &[u8]) -> Result<(), String> {  // for the streams of every plugin
  if name.contains(&0) {                                                        // L would read two rows, and every later one shifted
    return Err("a symbol cannot hold a zero byte".into()); }                    // the caller adds the column's name
  buf.extend_from_slice(name); buf.push(0);                                     // the text and its end
  Ok(()) }                                                                      // one row more
/// Let `build` make a splayed table in a new directory beside `dst`, then
/// put it at `dst`.  Only a splayed table, an empty directory or nothing at
/// all may be there: anything else is refused before any work, and looked at
/// again at the end.  `names`: what L reads from `.d` at `dst`, or none.
/// The new directory gets the mode of the old one, its files that of the old `.d`.
pub(crate) fn replace_table<T>(who: &str, dst: &str, names: &[String],          // T: what build knows about the table
  build: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {         // it gets the new directory
  // One spelling of dst from here on: a trailing `/` would make the
  // rename below name a path that does not exist yet, which POSIX
  // refuses (a trailing slash demands an existing directory).
  let dst = dst.trim_end_matches('/');                                          // remove the trailing separator
  if dst.is_empty() { return Err(format!("{who}: empty destination")); }        // "/" is no table
  let at = format!("{who}: {dst}");                                             // names the target in every error
  if matches!(dst.rsplit('/').next(), Some("." | "..")) {                       // a sibling of these is not beside the table
    return Err(format!("{at}: not the name of a table")); }                     // spell the directory's own name
  old_table(dst, names).ctx(&at)?;                                              // only a splay, or nothing
  if let Some(up) = Path::new(dst).parent() {                                   // the directories above it may be new
    fs::create_dir_all(up).ctx(&at)?; }                                         // an empty parent is the current directory
  let (tmp, _, mut new) = Scratch::new(dst, true, |p|                           // stage the table beside its destination
    fs::create_dir(p)).ctx(&at)?;                                               // a directory that nobody else has
  if let Some(m) = mode(dst) { grant(&tmp, m).ctx(&at)?; }                      // before anything is in it: the old table may be private
  let r = build(&tmp)?;                                                         // its errors carry their own text
  if let Some(m) = mode(&format!("{dst}/.d")) {                                 // there is an old table
    for f in fs::read_dir(&tmp).ctx(&at)? {                                     // every new file
      let f = f.ctx(&at)?.path();                                               // a column, or .d
      grant(f.to_str().ok_or("utf8 path")?, m).ctx(&at)?; } }                   // as open to others as the old ones were
  publish(&tmp, dst, names, &mut new, swap).ctx(&at)?;                          // an error leaves the old table as it was
  Ok(r) }                                                                       // the new table is at dst
/// Exchange two directories, so that `b` is always there.
fn swap(a: &str, b: &str) -> io::Result<()> {                                   // not every file system can
  let (a, b) = (CString::new(a)?, CString::new(b)?);                            // a NUL is an error
  #[cfg(target_os = "macos")]                                                   // the call of this system
  let r = {                                                                     // since 10.12
    use std::ffi::{c_char, c_uint};                                             // the C types of this call only
    extern "C" { fn renamex_np(a: *const c_char, b: *const c_char,              // <stdio.h>
      flags: c_uint) -> c_int; }                                                // 0, or -1 and errno
    unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 2) } };                         // RENAME_SWAP: both must exist
  #[cfg(not(target_os = "macos"))]                                              // Linux, by number: no new import from glibc
  let r = {                                                                     // since 3.15
    use std::ffi::c_long;                                                       // the kernel's word
    extern "C" { fn syscall(n: c_long, ...) -> c_long; }                        // -1 and errno
    const NR: c_long = if cfg!(target_arch = "x86_64") { 316 } else { 276 };    // renameat2; 276 on aarch64
    const HERE: c_int = -100;                                                   // AT_FDCWD: relative paths too
    unsafe { syscall(NR, HERE, a.as_ptr(), HERE, b.as_ptr(),                    // both must exist
      2 as std::ffi::c_uint) } };                                               // RENAME_EXCHANGE
  if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) } }               // why not
/// `swap`, or where that is not possible two renames: `b` steps aside into
/// a new directory, `a` takes its place, and what was at `b` goes to `a`.  A
/// process killed after the first of them leaves nothing at `b`: the old
/// data is in `<b>.<pid>.<n>.tmp/old`, the new still at `a`.
fn exchange(a: &str, b: &str, swap: &dyn Fn(&str, &str) -> io::Result<()>)      // swap is an argument so that a test can refuse it
  -> Result<(), String> {                                                       // an error says where the data of b is, if not at b
  let text = |e: io::Error| e.to_string();                                      // the system's words
  match swap(a, b) {                                                            // the usual way
    Err(e) if unsupported(&e) => {}                                             // go on
    r => return r.map_err(text), }                                              // done, or nothing has moved
  let (aside, _, mut own) = Scratch::new(b, true, |p|                           // beside it,
    fs::create_dir(p)).map_err(text)?;                                          // a new directory of our own
  own.keep();                                                                   // it will hold the user's data: never a tree to delete
  let old = format!("{aside}/old");                                             // free, so the rename replaces nothing
  let r = fs::rename(b, &old).and_then(|_| fs::rename(a, b))                    // the old out, the new in
    .and_then(|_| fs::rename(&old, a));                                         // and the old where the new was
  let r = r.map_err(|e| if fs::symlink_metadata(&old).is_err()                  // it never moved,
    || (fs::symlink_metadata(b).is_err() && fs::rename(&old, b).is_ok())        // or it is back
    { text(e) } else { format!("{e}; what was there is now {old}") });          // else say where it is
  let _ = fs::remove_dir(&aside);                                               // empty, unless it still holds the old data
  r }                                                                           // a and b have changed places, or b is as it was
/// Ask the system to begin writing the file `p` out.  Only a hint: `sync`
/// waits for it, and reports what went wrong.
fn start(p: &Path) {                                                            // no effect where the call is missing
  #[cfg(target_os = "linux")]                                                   // <fcntl.h>
  if let Ok(f) = File::open(p) {                                                // sync meets the same error
    use std::os::fd::AsRawFd;                                                   // for this call only
    extern "C" { fn sync_file_range(fd: c_int, at: i64, n: i64,                 // 0 and 0: all of it
      flags: std::ffi::c_uint) -> c_int; }                                      // 0, or -1 and errno
    unsafe { sync_file_range(f.as_raw_fd(), 0, 0, 2); } }                       // SYNC_FILE_RANGE_WRITE
  #[cfg(not(target_os = "linux"))]                                              // macOS and the BSDs start the write by themselves
  let _ = p; }                                                                  // sync does it all
/// Put the finished table `tmp`, which `new` guards, at `dst`: exchange the
/// two, then delete the old files under the temporary name, one by one and
/// never as a tree.  Whether the old directory is a table is asked AFTER it
/// has moved, when nobody finds it by its name: if not, it goes back.  The
/// new files are synced before the exchange, and the exchange before the old
/// ones go; where nothing is replaced there is nothing to lose.
fn publish(tmp: &str, dst: &str, names: &[String], new: &mut Scratch,           // the last step of a stream
  swap: impl Fn(&str, &str) -> io::Result<()>) -> Result<(), String> {          // an error says where the old data is, if not at dst
  match fs::rename(tmp, dst) {                                                  // enough for a new name or an empty directory
    Err(e) if matches!(e.kind(), io::ErrorKind::DirectoryNotEmpty               // a directory with files:
      | io::ErrorKind::AlreadyExists) => {}                                     // go on
    r => { if r.is_ok() { new.keep(); }                                         // nothing was there, so nothing has to be synced or deleted
      return r.map_err(|e| e.to_string()); } }                                  // or refused: a file, a link
  let all = fs::read_dir(tmp).and_then(|d| d.map(|f| f.map(|f|                  // every file of the new table
    f.path())).collect::<io::Result<Vec<_>>>())                                 // two passes over them
    .map_err(|e| e.to_string())?;                                               // an error here changes nothing
  for f in &all { start(f); }                                                   // the disk works on all of them at once...
  for f in &all { sync(f)?; }                                                   // ...so 1000 small files are ten times as fast
  sync(Path::new(tmp))?;                                                        // the names in it
  exchange(tmp, dst, &swap)?;                                                   // now the old data is at tmp
  let guard = new.0.take();                                                     // so tmp is not ours to delete as a tree
  match old_table(tmp, names) {                                                 // may it be deleted?
    Err(why) => Err(match exchange(tmp, dst, &swap) {                           // no: put it back
      Ok(()) => { new.0 = guard; why }                                          // and tmp is ours again
      Err(e) => format!("{why}; {e}; what was there is now {tmp}"), }),         // nothing is lost, and this says where it is
    Ok(files) => {                                                              // a table: its files can go
      sync(above(dst)).map_err(|e| format!(                                     // the exchange itself
        "{e}; the new data is in place, what was there is now {tmp}"))?;        // the old is still whole
      for f in files { let _ = fs::remove_file(Path::new(tmp).join(f)); }       // one that stays is no error: the new data is in place
      let _ = fs::remove_dir(tmp);                                              // stays if anything is in it
      Ok(()) } } }                                                              // dst is the new data
/// Start a fixed-width column file: 32-byte header, count 0 for now
/// (patched by `patch_count` when the total is known).
fn hdr_fixed(f: &mut Out, lt: i16, who: &str) -> Result<(), String> {           // for all but symbols
  let mut h = [0u8; 32];                                                        // zeros, but for the type
  h[4..6].copy_from_slice(&lt.to_le_bytes());                                   // L's number of the lane type
  f.write_all(&h).ctx(who) }                                                    // the lanes follow
/// Start a symbol column (or .d) file: 0xFF01 header holding `n`.  A
/// column file passes 0 and patches the total in afterwards; `.d`
/// knows its count before a byte is written and passes it here.
fn hdr_syms(f: &mut Out, n: i32, who: &str) -> Result<(), String> {             // start a symbol file
  let mut h = [0xFF, 0x01, 0, 0, 0, 0, 0, 0];                                   // L's mark for a vector of names
  h[2..4].copy_from_slice(&KS.to_le_bytes());                                   // the type
  h[4..8].copy_from_slice(&n.to_le_bytes());                                    // and the count
  f.write_all(&h).ctx(who) }                                                    // the names follow, each with a zero byte
/// Patch the element count into its fixed header slot: offset 8 as i64
/// for fixed-width files, offset 4 as i32 for 0xFF01 symbol files.
fn patch_count(f: &mut Out, lt: i16, n: i64, who: &str) -> Result<(), String> { // the last write to a column
  let (at, n) = if lt == KS { (4, &(n as i32).to_le_bytes()[..]) }              // the count of names; write_splay's callers keep it below 2^31
    else { (8, &n.to_le_bytes()[..]) };                                         // or of lanes
  f.seek(SeekFrom::Start(at)).ctx(who)?;                                        // back to its slot
  f.write_all(n).ctx(who) }                                                     // little endian, as L reads it
/// Write the splayed table `dst` and put it in place of what is there.
/// `old`: the names L reads from the `.d` of the table to replace.  `fill`
/// appends all rows to the open column files, whose headers are written, and
/// returns how many there are, fewer than 2^31.
pub(crate) fn write_splay(who: &str, dst: &str, old: &[String],                 // who: the call, for every error
  names: &[String], lts: &[i16],                                                // the new columns and their types
  fill: impl FnOnce(&mut [Out]) -> Result<i64, String>)                         // the plugin's own part
  -> Result<i64, String> {                                                      // the rows
  if let Some(n) = names.iter().find(|n| !file_name_ok(n)) {                    // each column becomes a file of its name
    return Err(format!("{who}: column {n:?} cannot name a file")); }            // quoted: it may hold control characters
  replace_table(who, dst, old, |tmp| {                                          // tmp: a new directory beside dst
    let of_d = format!("{who}: .d");                                            // names the list in an error
    let out = |n: &str| File::create_new(format!("{tmp}/{n}"))                  // new: two columns of one name are not one file
      .map(|f| Out::new(f, format!("{dst}/{n}")));                              // by the name it will have
    let mut df = out(".d").ctx(&of_d)?;                                         // the list of the columns
    hdr_syms(&mut df, names.len() as i32, who)?;                                // its count is known
    for n in names {                                                            // in the table's order
      df.write_all(n.as_bytes()).and_then(|_| df.write_all(&[0])).ctx(&of_d)?; }// names end with a zero byte
    close(df).ctx(&of_d)?;                                                      // .d is complete
    let mut cfs = Vec::with_capacity(names.len());                              // all stay open until the last row
    for (n, &lt) in names.iter().zip(lts) {                                     // a file for each column
      let mut cf = out(n).ctx(&format!("{who}: column {n}"))?;                  // the name is in the error
      if lt == KS { hdr_syms(&mut cf, 0, who)?; }                               // names have a header of their own
      else { hdr_fixed(&mut cf, lt, who)?; }                                    // the count follows at the end
      cfs.push(cf); }                                                           // in the order of the names
    let rows = fill(&mut cfs)?;                                                 // every row, or the reason why not
    for ((mut cf, &lt), n) in cfs.into_iter().zip(lts).zip(names) {             // every column has all rows
      patch_count(&mut cf, lt, rows, who)?;                                     // now the file is a column
      close(cf).ctx(&format!("{who}: column {n}"))?; }                          // and the system has it
    Ok(rows) }) }                                                               // as fill counted them; every file is closed now
#[cfg(test)]                                                                    // the steps that a q test cannot make fail
mod tests {                                                                     // q scripts test the rest
  use super::*;                                                                 // the private parts
  const NOSYS: i32 = if cfg!(target_os = "macos") { 78 } else { 38 };           // no such call
  const NOTSUP: i32 = if cfg!(target_os = "macos") { 45 } else { 95 };          // not on this file system; 22 and 13: EINVAL, EACCES
  /// A new directory for one test, and the path of a table in it.
  fn root(name: &str) -> (PathBuf, String) {                                    // never an existing directory
    let r = std::env::temp_dir().join(format!("splay_{name}_{}",                // named after the test
      std::process::id()));                                                     // and this process
    fs::create_dir(&r).unwrap();                                                // must be new, or the test stops
    let t = r.join("t").to_str().unwrap().to_owned();                           // the target
    (r, t) }                                                                    // both
  fn table(at: &str, v: u8) {                                                   // a splay with the one column a
    fs::create_dir(at).unwrap();                                                // new
    fs::write(format!("{at}/.d"), b"\xff\x01\x0b\0\x01\0\0\0a\0").unwrap();     // the list, as L writes it
    fs::write(format!("{at}/a"), [v; 40]).unwrap(); }                           // the values are not looked at
  fn next(t: &str) -> (String, Scratch) {                                       // a new table of 9s to put at t
    let (p, _, g) = Scratch::new(t, true, |p| Ok(table(p, 9))).unwrap();        // beside it
    (p, g) }                                                                    // its path and its guard
  fn count(r: &Path) -> usize { fs::read_dir(r).unwrap().count() }              // entries in a directory
  #[test]                                                                       // what a user has set on a file or a table
  fn a_replace_keeps_the_mode_and_the_link() {                                  // is still set on the new one
    let (r, t) = root("mode");                                                  // a directory of its own
    let (f, l) = (format!("{t}.f"), format!("{t}.l"));                          // a file, and a link to it
    let put = |to: &str, b: u8| replace_file("w", to, |mut w|                   // writes one byte
      w.write_all(&[b]).ctx("w").map(|_| ((), w)));                             // as a plugin does
    put(&f, 1).unwrap(); grant(&f, 0o600).unwrap();                             // a private file
    std::os::unix::fs::symlink(&f, &l).unwrap();                                // by another name
    put(&l, 2).unwrap();                                                        // written through the link
    assert!(fs::symlink_metadata(&l).unwrap().is_symlink());                    // the link is still one
    assert_eq!((fs::read(&f).unwrap(), mode(&f)),                               // and its file is new
      (vec![2], Some(0o600)));                                                  // and still private
    fs::remove_file(&f).unwrap();                                               // now the link leads nowhere
    assert!(put(&l, 3).is_err());                                               // an error that names it, and no new file
    table(&t, 7);                                                               // a table
    grant(&t, 0o700).unwrap(); grant(&format!("{t}/.d"), 0o640).unwrap();       // private, and its files for a group
    replace_table("w", &t, &["a".to_owned()], |tmp| {                           // a new one in its place
      fs::remove_dir(tmp).ctx("w")?; table(tmp, 9);                             // made by the helper above
      grant(tmp, 0o700).ctx("w") }).unwrap();                                   // which makes the directory itself
    assert_eq!((fs::read(format!("{t}/a")).unwrap(), mode(&t),                  // the new data
      mode(&format!("{t}/a"))), (vec![9; 40], Some(0o700), Some(0o640)));       // with the old modes
    assert_eq!(count(&r), 2);                                                   // the table and the link: nothing is left behind
    fs::remove_dir_all(&r).unwrap(); }                                          // all of it was made by this test
  #[test]                                                                       // the last step of a replace
  fn a_failed_rename_puts_the_old_data_back() {                                 // the new data is gone when its turn comes
    let a = ["a".to_owned()];                                                   // what L reads from the table's .d
    let (r, t) = root("back");                                                  // the only test with a missing new table
    table(&t, 7);                                                               // the old table
    for (i, n) in [22, NOSYS, NOTSUP, 13]                                       // two renames, or an error at once
      .into_iter().enumerate() {                                                // each leaves its new table here
      let (tmp, mut g) = next(&t);                                              // the new table
      let lost = format!("{t}.lost{i}");                                        // where it goes
      assert!(publish(&tmp, &t, &a, &mut g, |a, _| {                            // no exchange here,
        fs::rename(a, &lost)?;                                                  // and the second rename will find nothing
        Err(io::Error::from_raw_os_error(n)) }).is_err());                      // so this must fail
      assert_eq!(fs::read(format!("{t}/a")).unwrap(), [7; 40]);                 // the old table, byte for byte
      let left = old_table(&t, &a).unwrap().len();                              // still a table
      assert_eq!((left, count(&r)), (2, 2 + i)); }                              // whole, beside the lost ones and nothing else
    fs::remove_dir_all(&r).unwrap(); }                                          // all of it was made by this test
  #[test]                                                                       // the limit is a field: a real one would hold for every test
  fn a_write_stops_at_the_limit_and_names_the_file() {                          // where the system would send a signal
    let (r, f) = root("limit");                                                 // the target is a file
    let put = |b: &[u8], max| replace_file("w", &f, |mut w| { w.max = max;      // as if the process had this limit
      w.write_all(b).ctx("w").map(|_| ((), w)) });                              // all of it, or an error
    put(b"old", 3).unwrap();                                                    // a file as long as the limit fits
    let e = put(b"newer", 3).unwrap_err();                                      // a longer one does not
    assert!(e.starts_with(&format!("w: {f}: File too large")), "{e}");          // which file, and why
    assert_eq!((fs::read(&f).unwrap(), count(&r)), (b"old".to_vec(), 1));       // the old one is there, and no scratch file
    fs::remove_dir_all(&r).unwrap(); }                                          // the file is in it
  #[test]                                                                       // the old file or the new one, never less
  fn a_file_is_replaced_whole_or_not_at_all() {                                 // and nothing is left beside it
    let (r, f) = root("file");                                                  // the target is a file this time
    let put = |f: &str, b: &[u8]| replace_file("w", f, |mut w|                  // write b
      w.write_all(b).ctx("w").map(|_| ((), w)));                                // as a plugin does
    put(&f, b"old").unwrap();                                                   // a new path
    assert!(replace_file("w", &f, |_| Err::<((), _), _>("no".into()))           // a writer that fails
      .is_err());                                                               // says so
    assert_eq!((fs::read(&f).unwrap(), count(&r)), (b"old".to_vec(), 1));       // costs nothing
    put(&f, b"new").unwrap();                                                   // one that works
    assert_eq!((fs::read(&f).unwrap(), count(&r)), (b"new".to_vec(), 1));       // takes its place
    let d = format!("{f}d");                                                    // a table
    table(&d, 7);                                                               // is there
    assert!(put(&d, b"x").is_err());                                            // and no file replaces it
    assert_eq!(count(&r), 2);                                                   // the file and the table
    fs::remove_dir_all(&r).unwrap(); }                                          // one file and one table are in it
  #[test]                                                                       // between the look and the rename
  fn a_file_added_meanwhile_is_not_deleted() {                                  // it is seen after the move, and all goes back
    let a = ["a".to_owned()];                                                   // what L reads from the table's .d
    let no = |_: &str, _: &str| Err(                                            // two renames:
      io::Error::from_raw_os_error(NOSYS));                                     // a kernel older than 3.15 answers this
    type Swap<'a> = &'a dyn Fn(&str, &str) -> io::Result<()>;                   // or the exchange
    for (name, swap) in [("late1", &swap as Swap), ("late2", &no)] {            // the same answer from both
      let (r, t) = root(name);                                                  // both ways start from the same state
      table(&t, 7);                                                             // the old table
      let (tmp, mut g) = next(&t);                                              // the new one
      fs::write(format!("{t}/late"), "keep").unwrap();                          // somebody adds a file
      let e = publish(&tmp, &t, &a, &mut g, swap).unwrap_err();                 // refused
      assert!(e.contains("late"), "{e}");                                       // by its name
      assert_eq!(fs::read(format!("{t}/a")).unwrap(), [7; 40]);                 // the old table is there
      assert_eq!(fs::read(format!("{t}/late")).unwrap(), b"keep");              // and the file
      drop(g);                                                                  // the caller gives up: the new table goes
      assert_eq!(count(&r), 1);                                                 // and nothing else is left
      fs::remove_file(format!("{t}/late")).unwrap();                            // now without it
      let (tmp, mut g) = next(&t);                                              // once more
      publish(&tmp, &t, &a, &mut g, swap).unwrap();                             // with only the table's own files it goes through
      let now = fs::read(format!("{t}/a")).unwrap()[0];                         // whose values are there?
      assert_eq!((now, count(&r)), (9, 1));                                     // the new table's, and nothing else is left
      fs::remove_dir_all(&r).unwrap(); } }                                      // so the second way starts clean, too
  #[test]                                                                       // a pid comes round again
  fn a_stale_scratch_is_left_alone() {                                          // another process was killed and left its own
    let (r, t) = root("stale");                                                 // names of a killed process will be put here
    let (p, _, s) = Scratch::new(&t, true, |p| fs::create_dir(p)).unwrap();     // this process's next number
    let n: usize = p.rsplit('.').nth(1).unwrap().parse().unwrap();              // which one it was
    let old: Vec<_> = (n + 1..n + 50).map(|i| format!("{t}.{}.{i}.tmp",         // the names that come next
      std::process::id())).collect();                                           // other tests may take a few
    for o in &old { fs::create_dir(o).unwrap();                                 // all of them exist
      fs::write(format!("{o}/x"), "keep").unwrap(); }                           // with somebody's data
    let (q, _, s2) = Scratch::new(&t, true, |p| fs::create_dir(p)).unwrap();    // takes a free name
    assert!(!old.contains(&q));                                                 // not one of those
    drop((s, s2));                                                              // deletes the two it made
    for o in &old {                                                             // and none of the others
      assert_eq!(fs::read(format!("{o}/x")).unwrap(), b"keep"); }               // is touched
    assert_eq!(count(&r), old.len());                                           // nothing else
    fs::remove_dir_all(&r).unwrap(); }                                          // the kept ones go with it
  #[test]                                                                       // the steps in one
  fn a_splay_is_written_whole_or_not_at_all() {                                 // headers, counts, and the replace
    let (r, t) = root("whole");                                                 // one directory for five writes
    let cols: Vec<String> = vec!["a".into(), "s".into()];                       // a lane column and a names column
    let put = |dst: &str, old: &[String], fail: bool| write_splay("w", dst, old,// as a plugin calls it
      &cols, &[crate::ffi::KJ, KS], |f| {                                       // two rows of each
        f[0].write_all(&[7i64.to_le_bytes(), 8i64.to_le_bytes()].concat())      // 7 8
          .and_then(|_| f[1].write_all(b"x\0yy\0")).ctx("w")?;                  // `x`yy
        if fail { Err("w: no".into()) } else { Ok(2) } });                      // what a full disk does
    assert_eq!(put(&format!("{t}/"), &[], false), Ok(2));                       // a slash at the end is allowed
    let a = fs::read(format!("{t}/a")).unwrap();                                // the lane column
    assert_eq!(a[4..6], crate::ffi::KJ.to_le_bytes());                          // its type
    assert_eq!((&a[8..16], a.len()), (&2i64.to_le_bytes()[..], 48));            // and its count, before two lanes
    assert_eq!(fs::read(format!("{t}/s")).unwrap(),                             // the names column
      b"\xff\x01\x0b\0\x02\0\0\0x\0yy\0");                                      // its count is in another place
    assert!(put(&t, &cols, true).is_err());                                     // a writer that fails
    assert_eq!((fs::read(format!("{t}/a")).unwrap(), count(&r)), (a, 1));       // leaves the table, and nothing beside it
    assert!(put(&t, &[], false).is_err());                                      // L could not read the .d: refused
    assert_eq!(put(&t, &cols, false), Ok(2));                                   // L could: replaced
    assert_eq!(count(&r), 1);                                                   // and the old one is gone
    fs::remove_dir_all(&r).unwrap(); }                                          // the last table goes, too
  #[test]                                                                       // as the column names of a file
  fn names_that_lead_out_of_the_directory() {                                   // are never opened
    for n in ["", ".", "..", ".d", "../x", "a/b", "/x", "a\0b"] {               // none is one file in it
      assert!(!file_name_ok(n), "{n:?}"); }                                     // refused
    for n in ["a", "a b", "...", ".e", "a.d", "a#", "\u{e9}"] {                 // odd, but files
      assert!(file_name_ok(n), "{n:?}"); } } }                                  // accepted
