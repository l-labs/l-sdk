//! read — Parquet row groups → L table columns.
//!
//! arrow-rs decodes the format (all physical encodings, all supported
//! compressions, dictionary pages); this module converts Arrow arrays
//! into freshly allocated L vectors and schedules the work.  Flat
//! schemas only: a column with no L type raises 'nyi — at open time if
//! it is projected, never otherwise.
//!
//! Projections skip unrequested chunks. The SDK scheduler sends each
//! task to a disjoint range of an adapter-owned decode column. Dictionary
//! batches gather the adapter's stable symbol spans through integer keys.
//! Fixed-width pages decode without building an Arrow array where their
//! physical type permits it. The SDK publishes the columns after the
//! workers join.
//!
//! Null policy: Int32→0Ni, Int64→0Nj, Float64→0n, Float32→0Ne (L's own
//! NaN bit patterns), Int16→0Nh, guid→0Ng, Boolean→0, an L-written
//! byte column→0 (it has none), Utf8→empty symbol.  Timestamps of any
//! unit normalize to ns and shift epoch 1970→2000 (KP); Date32 shifts
//! by 10957 days (KD); Duration keeps its raw ns magnitude (KN).
use crate::ffi::*;                                                              // lane pointers, L type codes and nulls
use crate::meta::{Set, Src};                                                    // the input files with their one schema
use crate::{Ctx, RdOpts};                                                       // error context, and the caller's options
use l::{Conn, Open, Target, Val};                                               // connection, vector builder and owned value
use arrow::array::*;                                                            // the arrays that a decoded batch is made of
use arrow::buffer::NullBuffer;                                                  // validity: a clear bit is a null
use arrow::compute::{cast, cast_with_options, CastOptions};                     // changes a unit or a width before the copy
use arrow::datatypes::*;                                                        // type names, for the table below and for fields
use bytes::Bytes;                                                               // a page or snapshot that readers share by reference
use parquet::arrow::arrow_reader::ParquetRecordBatchReaderBuilder;              // reads row groups as Arrow batches
use parquet::arrow::ProjectionMask;                                             // names the columns to read
use parquet::basic::{Compression, Encoding, Type as PhysType};                  // what decides if a chunk can skip Arrow
use parquet::column::reader::get_column_reader;                                 // opens a chunk one level above its pages
use parquet::encodings::decoding::{Decoder, DictDecoder, get_decoder};          // decoders for the values of one page
use parquet::encodings::rle::RleDecoder;                                        // runs of dictionary indices and levels
use parquet::file::metadata::ColumnChunkMetaData;                               // where a chunk lies, its codec and its counts
use parquet::format::PageLocation;                                              // where the offset index puts a page
use parquet::data_type::{                                                       // Parquet primitive layouts
  DataType as PqType, DoubleType as PqF64, FloatType as PqF32,                  // the trait, and the floats
  Int32Type as PqI32, Int64Type as PqI64, Int96Type as PqI96,                   // the whole numbers, and the old instants
};                                                                              // the machine types that match an L lane
use parquet::file::properties::{ReaderProperties, ReaderPropertiesPtr};         // switches for the page reader
use parquet::file::reader::{ChunkReader, Length};                               // what the parquet crate asks of a source
use parquet::column::page::{Page, PageReader};                                  // pages in file order
use parquet::file::serialized_reader::SerializedPageReader;                     // the general page reader, with page skipping
use std::fs::File;                                                              // opened once for all tasks
use std::io::{self, BufReader, Read};                                           // the crate reads page headers through io::Read
use std::os::unix::fs::FileExt;                                                 // pread, so tasks share no cursor
use std::sync::OnceLock;                                                        // a dictionary that the first task decodes for all
use std::collections::HashSet;                                                  // which symbols a union has met
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};              // row counts and early stops across workers
use std::sync::{Arc, Mutex};                                                    // file handles and results that tasks share
/// Keep one descriptor per file. Parquet's File ChunkReader clones and
/// seeks the descriptor for each page read; those clones share a cursor.
#[derive(Clone)]                                                                // page readers copy it freely: only a count goes up
pub(crate) struct SourceFile {                                                  // one descriptor and an optional snapshot
  file: Arc<File>, data: Option<Bytes>, len: u64, }                             // len: at the open, as the footer's offsets need it
impl SourceFile {                                                               // serve independent page readers
  /// A small file read whole by a window that covers most of it.
  pub(crate) fn open(path: &str, prefetch: bool) -> io::Result<Self> {          // capture size before taking a snapshot
    let (mut file, m) = crate::stat::open(path)?; let len = m.len();            // measure the file through its open descriptor
    let data = if prefetch && (128 << 10..=8 << 20).contains(&len) {            // prefetch only the selected small files
      let mut bytes = Vec::with_capacity(len as usize);                         // the footer told how much
      (&mut file).take(len).read_to_end(&mut bytes)?;                           // a file that grows meanwhile adds nothing
      if bytes.len() as u64 != len {                                            // detect truncation during prefetch
        return Err(io::ErrorKind::UnexpectedEof.into());                        // fail on a short snapshot
      }                                                                         // all of the footer's extent is in memory
      Some(Bytes::from(bytes))                                                  // share the immutable snapshot
    } else {                                                                    // skip prefetch for other sizes or projections
      None                                                                      // read pages on demand
    };                                                                          // None sends every read to the disk
    Ok(Self { file: Arc::new(file), data, len })                                // share the descriptor between readers
  }                                                                             // a source fits any number of readers from here
  /// An error if the open file is no longer the one of the footer, `id`.
  pub(crate) fn same(&self, path: &str, id: &[i64; 5], who: &str,)              // path: for the error only
    -> Result<(), String> {                                                     // to be asked after the last byte
    crate::stat::same(path, self.file.metadata(), id, who)                      // one fstat, no byte is read
  }                                                                             // the caller drops what it has read
  #[cfg(target_os = "linux")]                                                   // Linux positional read path
  fn zstd_page_bytes(&self, start: u64, len: usize) ->                          // zstd's own reader wants the whole page at once
    parquet::errors::Result<Bytes> {                                            // shared with the snapshot, or read just now
    // The exact-size read only for a disk range not held in memory.
    if len < 8 << 10 || start > self.len || len as u64 > self.len - start       // leave small or out of range reads to ChunkReader
      || self.data.is_some() { return self.get_bytes(start, len); }             // reuse a snapshot when available
    read_file_range(&self.file, start, len)                                     // read the requested disk range exactly
  }                                                                             // full length, or the error above
  fn at(&self, offset: u64) -> Option<&[u8]> {                                  // None: the file is not in memory
    self.data.as_ref()?.get(usize::try_from(offset).ok()?..)                    // None without a snapshot, or past its end
  }                                                                             // None too for an offset past the end
}                                                                               // closes only with the last reader
#[cfg(all(test, target_os = "linux"))]                                          // the direct read exists on Linux only
mod snapshot_tests {                                                            // a snapshot must not hide that the file has changed
  use super::SourceFile;                                                        // only the type under test
  use std::fs::{self, File};                                                    // makes and unlinks the fixture
  #[test]                                                                       // a file on disk is enough, no L is needed
  fn source_reads_detect_truncation() {                                         // catch a short positional read
    use parquet::errors::ParquetError;                                          // for the kind of error
    use std::io::Write;                                                         // write_all
    use std::sync::Arc;                                                         // the field's type
    const PAGE: usize = 8 << 10;                                                // exercise the minimum direct read size
    let path = std::env::temp_dir().join(format!("l-parquet-range-{}",          // use a distinct path per process
      std::process::id()));                                                     // the process id isolates concurrent tests
    let mut sink = File::options().write(true).create_new(true).open(           // refuse to overwrite an existing fixture
      &path).unwrap();                                                          // it exists before the file is opened for reading
    sink.write_all(&vec![1u8; 4 * PAGE]).unwrap();                              // ones, so that unread zeros would show
    let file = SourceFile {                                                     // as open makes it, but not prefetched
      file: Arc::new(File::open(&path).unwrap()), data: None,                   // its own descriptor
      len: (4 * PAGE) as u64,                                                   // extent of the range
    };                                                                          // its length stays at four pages, whatever the disk says
    fs::remove_file(&path).unwrap();                                            // unlink the fixture with both descriptors live
    let first = file.zstd_page_bytes(0, PAGE * 2).unwrap();                     // read the first two pages
    assert!(first.iter().all(|&byte| byte == 1));                               // verify every byte of the prefix
    sink.set_len((3 * PAGE + 1) as u64).unwrap();                               // truncate the final page to one byte
    assert!(matches!(file.zstd_page_bytes((3 * PAGE) as u64, PAGE), Err(        // request the original final page
      ParquetError::EOF(_))));                                                  // an error, and not a page padded with zeros
  }                                                                             // a file cut after the open gives no made-up bytes
  #[test]                                                                       // in place: the descriptor stays, the rows don't
  fn a_rewrite_in_place_is_refused() {                                          // as another program would do it
    use std::io::{Seek, Write};                                                 // to begin again at the first byte
    let path = std::env::temp_dir().join(format!("l-parquet-same-{}",           // use a distinct path per process
      std::process::id())).display().to_string();                               // the process id isolates concurrent tests
    let mut sink = File::create(&path).unwrap();                                // stays open for the second write
    sink.write_all(&[1; 4096]).unwrap();                                        // the first state
    let id = crate::stat::key_of(&path, &sink.metadata().unwrap()).1;           // as the footer would keep it
    let file = SourceFile::open(&path, false).unwrap();                         // what a reader holds
    assert_eq!(file.same(&path, &id, "t"), Ok(()));                             // nothing has happened yet
    std::thread::sleep(std::time::Duration::from_millis(30));                   // longer than a tick of the file system's clock
    sink.rewind().unwrap(); sink.write_all(&[2; 4096]).unwrap();                // the same size and inode, other bytes
    fs::remove_file(&path).unwrap();                                            // both descriptors are still good
    assert_eq!(file.same(&path, &id, "t"), Err(format!(                         // only the time of the write has changed
      "t: {path}: the file was replaced meanwhile")));                          // says what to do: read again
  }                                                                             // the reader asks this after each task
}                                                                               // other systems read through ChunkReader
struct SourceFiles<'a> {                                                        // descriptor cache for one input set
  set: &'a Set,                                                                 // files in argument order
  cached: Vec<crate::pool::Lock<Option<Result<Arc<SourceFile>, String>>>>,      // one slot per cached file
  prefetch: bool,                                                               // allow snapshots for dense projections
}                                                                               // an empty cache opens the file for each task
impl<'a> SourceFiles<'a> {                                                      // share descriptors across tasks
  fn new(set: &'a Set, prefetch: bool) -> Self {                                // bound the number of open files
    const MAX_CACHED_FILES: usize = 64;                                         // maximum descriptors retained across tasks
    let cached = if set.srcs.len() <= MAX_CACHED_FILES {                        // cache only when the whole set fits
      (0..set.srcs.len()).map(|_| crate::pool::Lock::new(None)).collect()       // opened by the first task that needs one
    } else {                                                                    // avoid retaining a large descriptor set
      Vec::new()                                                                // skip caching large file sets
    };                                                                          // the slot count tells get which case holds
    Self { set, cached, prefetch }                                              // prefetch: read the file whole
  }                                                                             // no file is open yet
  fn get(&self, f: usize, who: &str) -> Result<Arc<SourceFile>, String> {       // open each source lazily
    let src = &self.set.srcs[f];                                                // resolve the source by file number
    let open = || {                                                             // for the first task that needs the file
      let file = SourceFile::open(&src.path, self.prefetch)                     // whole into memory, or page by page
        .ctx(&format!("{who}: {}", src.path))?;                                 // names the file in an error
      file.same(&src.path, &src.id, who)?;                                      // or its pages are not where the footer says
      Ok(Arc::new(file)) };                                                     // the file that the footer belongs to
    self.cached.get(f).map_or_else(open, |slot| slot.with(true, |s| s           // one worker opens it, the others wait
      .get_or_insert_with(open).clone()).expect("a waiting lock"))              // reuse the first result including errors
  }                                                                             // an open error is kept too, and told to every task
}                                                                               // the cached descriptors close with it
impl Length for SourceFile { fn len(&self) -> u64 { self.len } }                // the crate finds the footer from the end
pub(crate) struct PositionRead { file: SourceFile, at: u64, }                   // a private cursor over shared storage
impl Read for PositionRead {                                                    // support independent buffered readers
  fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {                  // read from the current logical position
    let n = if let Some(available) = self.file.at(self.at) {                    // prefer the prefetched suffix
      let n = output.len().min(available.len());                                // bound by both source and destination
      output[..n].copy_from_slice(&available[..n]);                             // a short read is allowed here
      n                                                                         // the next read goes on from there
    } else {                                                                    // fall back to a positioned disk read
      self.file.file.read_at(output, self.at)?                                  // leave other readers’ cursors untouched
    };                                                                          // n may be less than asked: Read allows that
    self.at += n as u64;                                                        // the next call goes on where this one stopped
    Ok(n)                                                                       // 0 tells the caller that the file ends here
  }                                                                             // the shared descriptor's own cursor never moved
}                                                                               // one per page reader, so it needs no lock
#[cfg(target_os = "linux")]                                                     // the caller above has the same limit
fn read_file_range(file: &File, start: u64, len: usize) ->                      // a short answer of the system is asked again
  parquet::errors::Result<Bytes> {                                              // a short file is an error
  use std::os::fd::AsRawFd;                                                     // the raw number that pread takes
  let mut bytes = Vec::<u8>::with_capacity(len);                                // len bytes of capacity, none of them set yet
  while bytes.len() < len {                                                     // pread may give less than asked
    let offset = libc::off_t::try_from(start + bytes.len() as u64)?;            // position the next read after initialized bytes
    // Only the kernel writes into the spare capacity. The returned
    // length marks exactly the newly initialized portion.
    let n = unsafe {                                                            // bytes read, 0 at the end of the file, -1 on failure
      libc::pread(file.as_raw_fd(), bytes.spare_capacity_mut().as_mut_ptr(      // straight into the vector, without zeros first
        ).cast(), len - bytes.len(), offset)                                    // the rest of it
    };                                                                          // nothing is claimed yet about the buffer
    if n < 0 {                                                                  // the call failed
      let err = io::Error::last_os_error();                                     // read errno before another call changes it
      if err.kind() == io::ErrorKind::Interrupted { continue; }                 // a signal: ask again
      return Err(err.into());                                                   // the system's error
    }                                                                           // zero or more bytes arrived
    if n == 0 {                                                                 // the file ends before len bytes
      return Err(parquet::errors::ParquetError::EOF(                            // the file is shorter than its footer says
        "short column page".into()));                                           // the tasks prefix the path
    }                                                                           // at least one byte came, so the loop makes progress
    unsafe { bytes.set_len(bytes.len() + n as usize) };                         // commit exactly the bytes returned by pread
  }                                                                             // exactly len bytes are set
  Ok(Bytes::from(bytes))                                                        // the vector becomes the page without a copy
}                                                                               // the page is as it was on disk
impl ChunkReader for SourceFile {                                               // what the parquet crate reads through
  type T = BufReader<PositionRead>;                                             // each reader has its own cursor
  fn get_read(&self, start: u64) -> parquet::errors::Result<Self::T> {          // buffer an independent cursor
    let input = PositionRead { file: self.clone(), at: start };                 // the descriptor is shared
    Ok(BufReader::new(input))                                                   // small header reads then cost one system call
  }                                                                             // nothing is read before the first header byte
  fn get_bytes(&self, start: u64, len: usize) ->                                // bound the page by the file length
    parquet::errors::Result<Bytes> {                                            // all len bytes or an error
    if start > self.len || len as u64 > self.len - start {                      // subtract, so a huge length cannot overflow
      return Err(parquet::errors::ParquetError::EOF(                            // the footer points past the end
        "column page exceeds file".into()));                                    // a damaged footer: no read is tried
    }                                                                           // the range lies in the file as it was opened
    if let Some(bytes) = &self.data {                                           // already in memory
      return Ok(bytes.slice(start as usize..start as usize + len));             // a view of the snapshot, not a copy
    }                                                                           // no snapshot: read from the disk
    let input = PositionRead { file: self.clone(), at: start };                 // the descriptor is shared
    let mut bytes = Vec::with_capacity(len);                                    // one allocation of the exact size
    if input.take(len as u64).read_to_end(&mut bytes)? != len {                 // read_to_end stops early only at the end of the file
      return Err(parquet::errors::ParquetError::EOF(                            // it was cut off after the open
        "short column page".into()));                                           // names the fault, not the path
    }                                                                           // as many bytes as asked for
    Ok(Bytes::from(bytes))                                                      // handed to the page decoder without a copy
  }                                                                             // one page's worth, never the whole chunk
}                                                                               // file and snapshot look the same to the crate
/// Rows decoded per Arrow batch.  MEASURED, not guessed: at 1M rows a
/// batch's per-column buffers are ~8 MB, which glibc serves straight
/// from mmap and hands back with munmap — 48 workers churning that pay
/// the kernel's mmap lock and the page zeroing a fresh mapping brings,
/// which is what `clear_page_erms` was doing in the profile.  Smaller
/// buffers are recycled from the arena instead.  100M rows on the
/// 48-core box, min-of-5, fresh process, interleaved:
///
///   batch     8 columns zstd     2-column projection
///   1M            0.544 s              0.115 s
///   256K          0.329 s              0.075 s
///   64K           0.292 s              0.061 s
///   16K           0.244 s              0.078 s
///
/// 16K is where the curve TURNS: the wide read keeps gaining, but the
/// projected one loses 28% to per-batch overhead it no longer has the
/// rows to amortize.  64K is the value that wins both, and it caps
/// `pq_stream`'s transient DRAM as a second win.
pub const BATCH_ROWS: usize = 1 << 16;                                          // per Arrow batch, by the table above
/// THE type table: an Arrow column type → the L vector type it reads
/// as, or 'nyi.  Every target holds every source value EXACTLY (an
/// unsigned type widens to the next signed L width; a scale-0 decimal
/// of at most 18 digits is a long) except the ones this table names as
/// lossy: DECIMAL of any other shape reads as float -- unscaled / 10^scale,
/// exact (the nearest double) while the unscaled value is below 2^53 and
/// within one ulp of it beyond.  The conversion
/// itself is one checked cast to the target's Arrow layout (`widen`),
/// so a UINT_64 above 2^63-1 is an error, never a wrapped value.
pub fn l_type_of(dt: &DataType) -> Result<i16, String> {                        // map Arrow storage to an L tag
  Ok(match dt {                                                                 // see the table above
    DataType::Boolean => KB,                                                    // a byte each in L, a bit in the file
    DataType::Int8 | DataType::UInt8 | DataType::Int16 => KH,                   // 0Nh lies outside a byte, so no value is lost
    DataType::UInt16 | DataType::Int32 => KI,                                   // the next width up holds every UINT_16
    DataType::UInt32 | DataType::Int64 | DataType::UInt64 => KJ,                // a UINT_64 past the maximum fails in widen
    DataType::Float16 | DataType::Float32 => KE,                                // half floats fit a real exactly
    DataType::Float64 => KF,                                                    // the same eight bytes
    DataType::Decimal128(p, 0) if *p <= 18 => KJ,                               // 18 digits fit in 63 bits
    DataType::Decimal128(_, _) | DataType::Decimal256(_, _) => KF,              // scaled, so the nearest double
    DataType::Utf8 | DataType::LargeUtf8 | DataType::Utf8View => KS,            // the L process interns each name
    DataType::Dictionary(_, v) if l_type_of(v) == Ok(KS) => KS,                 // only a dictionary of strings; its keys do not matter
    DataType::Timestamp(_, _) => KP,                                            // any unit becomes ns, any zone is UTC
    DataType::Date32 => KD,                                                     // days, moved to L's epoch in fill_col
    DataType::Time32(TimeUnit::Millisecond) => KT,                              // a clock time in milliseconds
    DataType::Time64(_) | DataType::Duration(_) => KN,                          // a TIME of finer units, or a length of time
    DataType::FixedSizeBinary(16) => KUU,                                       // a Parquet UUID
    other => return Err(format!("nyi: column type {other}")),                   // nested types and all others
  })                                                                            // the tag that the L column will have
}                                                                               // metadata can still change it, see l_type_of_field
/// `l_type_of` for a schema FIELD: a column L itself wrote carries its
/// L type in the field metadata (`L_TYPE`), and reads back as exactly
/// that type when the Arrow type is the one L writes it as.  So L's
/// byte, written as UINT_8, is a byte again, while a UINT_8 from any
/// other writer widens to short and keeps its nulls. A tagged month is an
/// ordinal since 2000. Tagged clocks retain their original precision.
pub fn l_type_of_field(f: &Field) -> Result<i16, String> {                      // honor compatible L metadata
  // Read a tag only when its Arrow layout matches the writer's layout.
  match (f.metadata().get(L_TYPE).map(|t| t.as_str()), f.data_type()) {         // what L wrote, and how it lies in the file
    (Some("4"), DataType::UInt8) => Ok(KG),                                     // a full byte column: no null can be in it
    (Some("13"), DataType::Int32) => Ok(KM),                                    // months since 2000-01
    (Some("17"), DataType::Time32(TimeUnit::Millisecond)) => Ok(KU),            // L keeps minutes, the file milliseconds
    (Some("18"), DataType::Time32(TimeUnit::Millisecond)) => Ok(KV),            // the same for seconds
    _ => l_type_of(f.data_type()),                                              // no tag, or one that does not fit the layout
  }                                                                             // a wrong tag is ignored, not an error
}                                                                               // the schema check and the reader both ask here
/// The field-metadata key under which L records a column's L type.
pub const L_TYPE: &str = "l:type";                                              // the value is the type number in decimal
/// The Arrow layout an L numeric vector type IS (None: not a plain
/// numeric layout, so the column needs no widening).
fn nat(lt: i16) -> Option<DataType> {                                           // find the native numeric layout
  Some(match lt {                                                               // only the numbers
    KH => DataType::Int16,                                                      // 0Nh is its minimum
    KI => DataType::Int32,                                                      // 0Ni likewise
    KJ => DataType::Int64,                                                      // 0N likewise
    KE => DataType::Float32,                                                    // a real's null is a NaN
    KF => DataType::Float64,                                                    // 0n is a NaN as well
    _ => return None,                                                           // every other type
  })                                                                            // what widen casts to
}                                                                               // the epoch types have casts of their own
/// Name the column in a `widen` error: 'type: column c: ...'.
pub(crate) fn named(e: String, nm: &str) -> String {                            // attach column context
  match e.strip_prefix("type: ") {                                              // only errors of the value
    Some(r) => format!("type: column {nm}: {r}"),                               // the column goes in between
    None => e,                                                                  // already says enough
  }                                                                             // other errors pass unchanged
}                                                                               // the path is added further out
/// Bring `arr` to L type `lt`'s Arrow layout: an Arc clone when it is
/// there already, otherwise ONE cast with `safe: false`, so a value the
/// target cannot hold is an ERROR naming the value (arrow's default
/// cast would make it null).  Time64 of any unit goes to nanoseconds
/// for the timespan column.
fn widen(lt: i16, arr: &ArrayRef) -> Result<ArrayRef, String> {                 // no wrapped or rounded value gets through
  if let (KN, DataType::Time64(u)) = (lt, arr.data_type()) {                    // a clock time that becomes a timespan
    // TIME of any unit -> ns since midnight, as Int64, by a CHECKED
    // multiply (arrow's unit cast wraps on overflow).
    let ns = ns_per(u);                                                         // factor to L's unit
    let i = cast(arr, &DataType::Int64).ctx("pq_read: time")?;                  // the count of units
    let i = i.as_primitive::<Int64Type>(); let v: Option<Int64Array> = i.iter() // as Options, so nulls survive the product
      .map(|x| match x {                                                        // None inside Some is a null, None outside an overflow
        Some(x) => x.checked_mul(ns).map(Some),                                 // reject an overflowing product
        None => Some(None),                                                     // a null stays a null
      }).collect();                                                             // None as soon as one overflows
    return v.map(|a| Arc::new(a) as ArrayRef)                                   // the widened column
      .ok_or_else(|| format!("type: {} -> timespan: overflow",                  // which conversion failed
        arr.data_type()));                                                      // the unit that overflowed
  }                                                                             // all other targets need only a width
  let to = match nat(lt) {                                                      // what the lanes need
    Some(t) => t,                                                               // a number
    None => return Ok(arr.clone()),                                             // not a number: as it is
  };                                                                            // the layout whose lanes L can copy
  if arr.data_type() == &to { return Ok(arr.clone()); }                         // already so
  let o = CastOptions { safe: false, ..Default::default() };                    // an overflow is an error, not a null
  let arr = &match arr.data_type() {                                            // what the one cast below starts from
    // The crate's cast looks at 64 bits of a 256-bit number, and 10^23 is
    // no exact double: the digits give the nearest one.
    DataType::Decimal256(_, _) | DataType::Decimal128(_, 23..) =>               // every other shape is one exact division
      cast_with_options(arr, &DataType::Utf8, &o).ctx("pq_read: decimal")?,     // all digits, with sign and point
    _ => arr.clone(),                                                           // a number, or a decimal of another shape
  };                                                                            // the same rows and nulls
  cast_with_options(arr, &to, &o)                                               // one pass over the batch
    .map_err(|e| format!("type: {} -> L type {lt}: {e}", arr.data_type()))      // the value is in Arrow's text
}                                                                               // length and row order are the input's
// ── Symbol columns by name ──────────────────────────────────────────
/// One task's rows of a symbol column, by name, held until the task proves
/// complete (a decoder may still give the chunk up): then `put_names`
/// writes them, and L interns each on the writing worker.
pub(crate) struct SymOut<'c, 'a> {                                              // one per task and column
  col: &'c Column<'a>, at: usize, own: Vec<u8>,                                 // where the rows go, and bytes that no page keeps
  ends: Vec<usize>,                                                             // the end of each such name in own
  span: Vec<Span>,                                                              // the dictionary entries rows use
  rows: Vec<u32>,                                                               // each row's name: OWN | a copied name, or a span
  pages: Vec<Bytes>,                                                            // the dictionary pages spans lie in
}                                                                               // nothing reaches L before finish
/// A dictionary entry: (its page in `pages`, its start, its length).
type Span = (u32, usize, u32);                                                  // no copy of the name
const OWN: u32 = 1 << 31;                                                       // a task's rows fit 31 bits
impl<'c, 'a> SymOut<'c, 'a> {                                                   // filled by one task
  /// Its buffers come from the worker's `ws`, and go back in `finish`.
  pub fn new(col: &'c Column<'a>, at: usize, ws: &mut Ws) -> Self {             // begin a contiguous range of symbol rows
    let (own, ends, span, rows) = ws.names.pop().unwrap_or_default();           // reuse this worker’s name buffers
    Self { col, at, own, ends, span, rows, pages: Vec::new() }                  // the pages stay until the names are L's
  }                                                                             // no row is recorded yet
  pub fn push(&mut self, name: &[u8]) {                                         // a name that no dictionary page has
    self.rows.push(OWN | self.ends.len() as u32);                               // tag the row as owned and record its slot
    self.own.extend_from_slice(name);                                           // end to end, so that no name needs memory of its own
    self.ends.push(self.own.len());                                             // remember the exclusive end for this name
  }                                                                             // the caller may drop name now
  /// A dictionary page's entries (`at`, ranges of `page`): the base id; a
  /// row of entry i pushes base + i.  The page is kept until `finish`,
  /// and every row of one entry hands the writer the same span of it.
  pub fn dict(&mut self, page: &Bytes, at: &[std::ops::Range<usize>]) -> u32 {  // register one dictionary page
    let (base, p) = (self.span.len() as u32, self.pages.len() as u32);          // keep its first id and page number
    self.pages.push(page.clone());                                              // pin the page under its byte ranges
    self.span.extend(at.iter().map(|r| (p, r.start, r.len() as u32)));          // store page number, offset and byte count
    base                                                                        // first id for this dictionary
  }                                                                             // rows refer to these entries by id alone
  pub fn push_id(&mut self, id: u32) { self.rows.push(id) }                     // reuse a registered name by id
  /// Writes the full grains; the partial ones come back, for the owner.
  pub fn finish(mut self, ws: &mut Ws) -> Result<Vec<Piece>, String> {          // materialize names before recycling scratch
    let (own, ends) = (&self.own, &self.ends);                                  // names that no page holds
    let name = |i: usize| match self.rows[i] {                                  // resolve the source for one row
      r if r & OWN != 0 => {                                                    // owned bytes use the high bit
        let k = (r & !OWN) as usize;                                            // the top bit told the two kinds apart
        &own[if k == 0 { 0 } else { ends[k - 1] }..ends[k]]                     // slice between successive end offsets
      }                                                                         // the first name starts at 0
      r => {                                                                    // remaining ids address retained pages
        let (p, at, n) = self.span[r as usize];                                 // resolve page and byte range
        &self.pages[p as usize][at..at + n as usize]                            // the page holds it, nothing is copied
      }                                                                         // nothing is copied until L interns it
    };                                                                          // valid until the buffers are cleared below
    let n = self.rows.len();                                                    // count the recorded row indices
    let parts = if n == 0 { Ok(Vec::new()) } else {                             // avoid a write for an empty batch
      self.col.put_names(self.at, n, &name) };                                  // L sees each name of this task here
    (self.own.clear(), self.ends.clear(), self.span.clear());                   // clear lengths but retain capacities
    self.rows.clear();                                                          // reset the row indices
    ws.names.push((self.own, self.ends, self.span, self.rows));                 // the next task of this worker reuses the memory
    parts                                                                       // the rows at both ends, for the owner
  }                                                                             // all of the task's rows are written or handed back
}                                                                               // without finish nothing of it reaches L
/// Every row's name of a string column, a null as the empty name, in order.
/// One copy for every caller (a dyn callback).  Int32 keys (the reader's,
/// meta.rs) walk the dictionary; any other key type is cast to Utf8.
pub(crate) fn each_name(arr: &ArrayRef, f: &mut dyn FnMut(&[u8])                // f sees a name for each row, null as the empty one
  -> Result<(), String>) -> Result<(), String> {                                // the first error ends it, f's too
  if let Some(d) = arr.as_any().downcast_ref::<DictionaryArray<Int32Type>>() {  // the reader's own form
    let v = utf8_of(d.values())?;                                               // the names of the dictionary, or of the rows
    for k in d.keys().iter() {                                                  // a null key is None
      f(k.map(|k| k as usize).filter(|&k| k < v.len() && v.is_valid(k))         // bound dictionary indices before lookup
        .map_or(b"", |k| v.value(k).as_bytes()))?;                              // a null, or a key past the values, is the empty name
    }                                                                           // one call was made per row
    return Ok(());                                                              // the dictionary was not expanded
  }                                                                             // keys of another width are rare: cast them
  let a = utf8_of(arr)?;                                                        // a plain text array, whatever came in
  (0..a.len()).try_for_each(|i| f(if a.is_null(i) { b"" } else { a.value(i)     // pass empty bytes for a null symbol
    .as_bytes() }))                                                             // the same rule for nulls as above
}                                                                               // names only, so L need not be here
/// The codes path's memo, per worker: dictionary -> union ids, MRU first.
/// A row group's dictionary is ONE Arc shared by its 64K-row batches; the
/// Arc is kept alive in the entry, as identity is a pointer compare.
#[derive(Default)]                                                              // a new worker knows no dictionary
pub struct SymCache { luts: Vec<(ArrayRef, Option<Vec<u32>>)>, }                // (values, their ids; None: one is not in the union)
/// Dictionaries memoized per worker.
const DICTS: usize = 4;                                                         // more columns than that share a worker seldom
impl SymCache {                                                                 // used by one worker
  /// This dictionary's values as UNION ids, built once per dictionary.
  /// None when a value is not in the union at all — the caller then
  /// abandons the pair for that column.
  unsafe fn lut(&mut self, vals: &ArrayRef, cd: &Codes,                         // translate local codes to union ids
  ) -> Result<Option<&[u32]>, String> {                                         // None: a name is missing
    if let Some(i) = self.luts.iter().position(|(v, _)| Arc::ptr_eq(v, vals)) { // met before
      self.luts[..=i].rotate_right(1);                                          // promote the cache hit to the front
      return Ok(self.luts[0].1.as_deref());                                     // the ids, or None from an earlier failure
    }                                                                           // a new dictionary: number its names
    let sa = utf8_of(vals)?; let mut t = Vec::with_capacity(sa.len());          // one id per dictionary entry
    let mut ok = true;                                                          // all names are known so far
    for k in 0..sa.len() {                                                      // every name of the dictionary
      let b: &[u8] = if sa.is_null(k) { b"" } else { sa.value(k).as_bytes() };  // L has one null symbol: the empty name
      match cd.ix.get(b) {                                                      // its number in the union
        Some(&id) => t.push(id),                                                // known
        None => {                                                               // not in the union
          ok = false;                                                           // so the column cannot use codes
          break;                                                                // no later name can repair that
        }                                                                       // this entry has its id
      }                                                                         // ids stay in the dictionary's order
    }                                                                           // t is complete, or ok is false
    self.luts.truncate(DICTS - 1);                                              // the least used one makes room
    self.luts.insert(0, (vals.clone(), ok.then_some(t)));                       // also the failure is remembered
    Ok(self.luts[0].1.as_deref())                                               // borrowed from the entry just made
  }                                                                             // the caller maps row keys through it
}                                                                               // dies with its worker
/// FxHash-style multiplicative hash: one multiply per 8 bytes, against
/// the SipHash a std `HashMap` would run over every row.
#[inline]                                                                       // allow expansion at the call site
pub(crate) fn fxh(b: &[u8]) -> u64 {                                            // hash symbol bytes a word at a time
  const M: u64 = 0x517c_c1b7_2722_0a95;                                         // the multiplier
  let mut h = b.len() as u64; let mut c = b;                                    // seed the hash with the input length
  while c.len() >= 8 {                                                          // whole words
    let w = u64::from_le_bytes(c[..8].try_into().unwrap());                     // the same hash on any byte order
    h = (h ^ w).wrapping_mul(M);                                                // the high half is lost, and folded in at the end
    c = &c[8..];                                                                // the next word
  }                                                                             // at most 7 bytes are left
  if !c.is_empty() {                                                            // a length of a multiple of 8 has none
    let mut t = [0u8; 8];                                                       // zeros behind the last bytes
    t[..c.len()].copy_from_slice(c);                                            // zero pad only the final partial word
    h = (h ^ u64::from_le_bytes(t)).wrapping_mul(M);                            // the length in the seed tells padding from zeros
  }                                                                             // every byte has had its turn
  h ^ (h >> 29)                                                                 // fold high hash bits into the result
}                                                                               // equal names give equal hashes; compare bytes after
// ── Arrow batch → L column ──────────────────────────────────────────
/// Call `f(i)` for every NULL row index: scan the validity bitmap a
/// word at a time and visit only the zero bits, so all-valid columns
/// cost one pass of 64-bit compares and nothing per element.
fn each_null(nb: &NullBuffer, mut f: impl FnMut(usize)) {                       // f takes the row
  let b = nb.inner(); let bc = b.inner().bit_chunks(b.offset(), b.len());       // words from the slice's first row on
  let tail = bc.remainder_bits() | !0u64 << bc.remainder_len();                 // past the last row nothing is null
  for (i, w) in bc.iter().chain([tail]).enumerate() {                           // 64 rows a word
    let mut inv = !w;                                                           // a set bit is a null
    while inv != 0 {                                                            // until every null of the word is told
      f(64 * i + inv.trailing_zeros() as usize);                                // the lowest one
      inv &= inv - 1;                                                           // is done
    }                                                                           // only rows with a clear bit cost a call
  }                                                                             // the padding of the last word gave none
}                                                                               // indices count from the slice's first row
/// Bulk-copy a primitive Arrow column into the L payload at row `off`
/// (the layouts are identical), apply the vectorized in-place epoch
/// shift `sh` (0 = none), then patch nulls to `nullv` by visiting only
/// the null bitmap's zero bits.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // a span in the profile of the hotpath build
unsafe fn fill_prim<A: ArrowPrimitiveType>(arr: &ArrayRef, dst: *mut A::Native, // the fast path for every fixed-width type
  off: usize, nullv: A::Native, sh: A::Native,) -> Result<(), String>           // offset, L null, epoch shift
where                                                                           // the epoch shift needs arithmetic on lanes
  A::Native: ArrowNativeTypeOp, {                                               // arrow's wrapping subtraction and comparison
  let a = arr.as_any().downcast_ref::<PrimitiveArray<A>>()                      // the caller cast it already
    .ok_or("pq_read: unexpected array layout")?;                                // a layout that l_type_of never lets through
  let n = a.len(); let d = dst.add(off);                                        // start this batch at its assigned column offset
  std::ptr::copy_nonoverlapping(a.values().as_ptr(), d, n);                     // the batch and the column never overlap
  if !sh.is_zero() {                                                            // types without an epoch skip the pass
    // Epoch shift must not wrap: an instant below the L epoch's
    // representable floor (ns timestamps before ~1707-09, dates
    // before i32::MIN+10957 days) becomes the L null, never a
    // wrapped-around wrong value.  Use compare-and-select
    // rather than `sub_checked(..).unwrap_or(..)`, because an
    // Option per element does not vectorize and this does: `nullv`
    // IS the type's minimum for every column that reaches here
    // (0Ni/0Nj), so `nullv + sh` is exactly the floor below which
    // the subtraction would wrap, and `sh` is always positive.
    let lo = nullv.add_wrapping(sh);                                            // below this the subtraction would wrap
    for v in std::slice::from_raw_parts_mut(d, n) {                             // every lane, also the nulls
      let w = v.sub_wrapping(sh);                                               // shifts the epoch; nulls are set below
      *v = if v.is_lt(lo) { nullv } else { w };                                 // replace out of range values with the L null
    }                                                                           // each lane is in L's epoch or null
  }                                                                             // the lanes hold what the file says
  if let Some(nb) = a.nulls() {                                                 // there may be nulls
    each_null(nb, |i| unsafe { *d.add(i) = nullv });                            // after the shift, or it would move the null
  }                                                                             // without a bitmap every lane is a value
  Ok(())                                                                        // rows off..off+n are final
}                                                                               // no lane outside the batch was touched
/// 16-byte values → L guid, byte for byte (a Parquet UUID and an L guid
/// are both the RFC 4122 big-endian byte order), nulls → 0Ng (all zero).
unsafe fn fill_uu(arr: &ArrayRef, dst: *mut u8, off: usize) -> Result<(),       // a GUID has no lane type of its own here
  String> {                                                                     // 16 bytes a row
  let a = arr.as_any().downcast_ref::<FixedSizeBinaryArray>()                   // the only form with that width
    .ok_or("pq_read: guid layout")?;                                            // not one the type table admits
  let d = dst.add(16 * off);                                                    // rows count 16 bytes each
  std::ptr::copy_nonoverlapping(a.value_data().as_ptr(), d, 16 * a.len());      // same byte order on both sides
  if let Some(nb) = a.nulls() {                                                 // there may be nulls
    each_null(nb, |i| unsafe { std::ptr::write_bytes(d.add(16 * i), 0, 16) });  // the zero GUID
  }                                                                             // no bitmap: all rows hold a GUID
  Ok(())                                                                        // a GUID needs no epoch or scale
}                                                                               // the caller owns the range it wrote
/// Borrow `arr` as a `StringArray`: one Arrow cast when it is not Utf8
/// already, then the downcast.  The clone is an Arc bump — a
/// `StringArray` is two buffers, a length and an offset.
fn utf8_of(arr: &ArrayRef) -> Result<StringArray, String> {                     // names lie end to end in one buffer
  to_type(arr, DataType::Utf8, "pq_read: string")?.as_any()                     // as text
    .downcast_ref::<StringArray>().cloned()                                     // a cheap handle on the same bytes
    .ok_or_else(|| "pq_read: string layout".into())                             // the cast above promises this layout
}                                                                               // dictionaries are expanded: hot paths avoid it
/// Borrow `arr` as Arrow type `dt`: an O(1) clone of the Arc when it
/// already is, one Arrow cast otherwise (unit / tz / Utf8 flavors).
fn to_type(arr: &ArrayRef, dt: DataType, who: &str,                             // who: the column, for the error
) -> Result<ArrayRef, String> {                                                 // converted, or as it is
  if arr.data_type() == &dt {                                                   // nothing to do
    Ok(arr.clone())                                                             // the same buffers
  } else {                                                                      // another layout
    cast(arr, &dt).ctx(who)                                                     // one cast
  }                                                                             // a failed cast names who asked
}                                                                               // the caller may downcast without a check
/// Copy one Arrow batch column into the adapter-owned column `col`
/// starting at row `off`.  `lt` is the already-validated L target type.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // shows how much of a read is conversion
pub(crate) unsafe fn fill_col(lt: i16, col: &Column<'_>, off: usize,            // place a batch in its L column
  arr: &ArrayRef,) -> Result<(), String> {                                      // written, or why not
  let arr = &widen(lt, arr)?;                                                   // lanes now match the target's width
  match lt {                                                                    // by the type of L
    KB => {                                                                     // bits to bytes
      // Arrow packs bools 1 bit/value; L stores 1 byte/value.
      let a = arr.as_any().downcast_ref::<BooleanArray>()                       // its only layout
        .ok_or("pq_read: bool layout")?;                                        // l_type_of maps no other to KB
      let d = v_g(col); let vb = a.values();                                    // one byte per row, and the bitmap of values
      for i in 0..a.len() { *d.add(off + i) = vb.value(i) as u8; }              // the batch may start at any bit, so by index
      if let Some(nb) = a.nulls() {                                             // L has no null for booleans: 0b
        each_null(nb, |i| unsafe { *d.add(off + i) = 0 });                      // its bit may be anything under a null
      }                                                                         // L cannot tell that these were null
    }                                                                           // all bytes are 0 or 1
    // Only L's own byte columns (UINT_8 tagged L_TYPE 4) land here:
    // L writes them fully valid, so 0 never stands in for a null.
    KG => {                                                                     // no null either
      if arr.null_count() > 0 {                                                 // another writer may have faked the tag
        return Err(                                                             // reject missing bytes
  "type: a null in an L byte column (UINT_8 tagged l:type=4): byte has no null" // byte zero is data
          .into());                                                             // widen and named add the column
      }                                                                         // every byte is a real value
      fill_prim::<UInt8Type>(arr, v_g(col), off, 0, 0)?                         // the null 0 is never used
    }                                                                           // short and wider types have a null
    KH => fill_prim::<Int16Type>(arr, v_h(col), off, NH, 0)?,                   // a null is 0Nh
    KI | KM => fill_prim::<Int32Type>(arr, v_i(col), off, NI, 0)?,              // a null is 0Ni
    KJ => fill_prim::<Int64Type>(arr, v_j(col), off, NJ, 0)?,                   // a null is 0N
    KE => fill_prim::<Float32Type>(arr, v_e(col), off, NE, 0.)?,                // a null is 0Ne
    KF => fill_prim::<Float64Type>(arr, v_f(col), off, NF, 0.)?,                // a null is 0n
    KP => {                                                                     // in ns from 2000
      // Any unit is an i64 since 1970, and a zone changes no instant.
      let DataType::Timestamp(u, _) = arr.data_type() else {                    // l_type_of maps no other to KP
        return Err("pq_read: timestamp layout".into()) };                       // cannot happen
      let m = ns_per(u);                                                        // ns in one unit of the file
      let i = cast(arr, &DataType::Int64).ctx("pq_read: timestamp")?;           // the count itself
      let ns: Int64Array = i.as_primitive::<Int64Type>()                        // with its nulls
        .unary(|w| shift(w, NJ, NS2000 / m, m));                                // as the direct path does it
      fill_prim::<Int64Type>(&(Arc::new(ns) as ArrayRef), v_j(col), off,        // the shift is done
        NJ, 0)?                                                                 // 0Np for a null
    }                                                                           // instants, not local times
    KD => fill_prim::<Date32Type>(arr, v_i(col), off, NI, DAY2000)?,            // in days from 2000
    KU | KV => {                                                                // from ms to minutes or seconds
      let time = arr.as_any().downcast_ref::<Time32MillisecondArray>()          // the only layout that has the tag
        .ok_or("pq_read: clock layout")?;                                       // l_type_of_field saw milliseconds
      let scale = clock_unit_millis(lt); let dst = v_i(col).add(off);           // 60000 or 1000 ms to one L unit
      for (i, lane) in time.iter().enumerate() {                                // a check per value, so no bulk copy
        *dst.add(i) = match lane {                                              // this task's own rows
          None => NI,                                                           // 0Nu or 0Nv
          Some(millis) => clock_from_millis(millis, scale).ok_or(               // a rest or a day overflow is refused
  "type: Parquet TIME is outside the day or has finer precision than its L type"// clock conversion failed
            )?,                                                                 // the file is refused, not rounded
        };                                                                      // a clock value or its null
      }                                                                         // every row passed the check
    }                                                                           // no time of day has lost precision
    KT => { fill_prim::<Time32MillisecondType>(arr, v_i(col), off, NI, 0)? }    // ms already
    // TIME of any unit: widen made it Int64 ns since midnight.
    KN if matches!(arr.data_type(), DataType::Int64) => {                       // only a TIME column arrives as Int64
      fill_prim::<Int64Type>(arr, v_j(col), off, NJ, 0)?                        // no epoch: a time of day
    }                                                                           // other timespans come as Duration
    KUU => fill_uu(arr, v_g(col), off)?,                                        // the zero guid for a null
    KN => {                                                                     // ns
      // Duration has no epoch: only unit normalization to ns.
      let ns = to_type(arr, DataType::Duration(TimeUnit::Nanosecond),           // seconds to microseconds are multiplied out
        "pq_read: duration",)?;                                                 // for its error text
      fill_prim::<DurationNanosecondType>(&ns, v_j(col), off, NJ, 0)?           // a length of time has no epoch
    }                                                                           // nulls are 0Nn, the same bits as 0N
    _ => return Err("pq_read: internal type dispatch".into()),                  // symbols and unknown types never come here
  }                                                                             // one arm for each fixed-width L type
  Ok(())                                                                        // the rows are in L's form
}                                                                               // the caller publishes the column when all batches are in
// ── Zero-copy columns ───────────────────────────────────────────────
/// A column whose Parquet PHYSICAL type and L vector type are the same
/// machine type, so the page decoder can write straight into the L
/// payload — no Arrow array, no allocation, no copy.  The value is the
/// width the decoder uses; `I64` also carries the NANOSECONDS PER UNIT
/// a temporal column needs (1 for everything else).  The epoch shift
/// and the null sentinel come from the L type separately.
#[derive(Clone, Copy, PartialEq)]                                               // compared across the files of one read
enum Raw { I32, I64(i64), I96, F32, F64, }                                      // I64 carries its ns per unit
/// Nanoseconds per time unit — the normalization the Arrow path gets
/// out of `cast`, and which `patch` folds into its own pass.
pub fn ns_per(u: &TimeUnit) -> i64 {                                            // what one step of the unit is worth in L
  match u {                                                                     // each unit
    TimeUnit::Second => 1_000_000_000,                                          // seconds: 10 to the 9th in each
    TimeUnit::Millisecond => 1_000_000,                                         // a millisecond is a million of them
    TimeUnit::Microsecond => 1_000,                                             // and a microsecond a thousand
    TimeUnit::Nanosecond => 1,                                                  // already ns
  }                                                                             // days have no unit here: they are Date32
}                                                                               // exact: every factor is a whole number
/// Is this column decodable straight into L?  BOTH types have to line
/// up: an INT64 column of any timestamp unit is the 8 bytes L wants
/// once each value is multiplied out to ns, which `patch` does in the
/// pass it was already making; an INT96 is a day and its nanoseconds,
/// which `from_i96` puts together.
/// Anything this returns None for keeps the Arrow path, which is still
/// the only path for symbols, booleans, bytes and shorts.
///
/// The unit is part of the ANSWER, not just a filter: two files of one
/// read agree when they agree on the L type, so Timestamp(us) can meet
/// Timestamp(ns) in one `pq_read`, and `select` compares whole `Raw`s
/// precisely so a scale is never taken from the wrong file.
fn raw_of(dt: &DataType, pt: PhysType) -> Option<Raw> {                         // None sends the column through Arrow
  Some(match (dt, pt) {                                                         // how L means it, how the file holds it
    (DataType::Int32, PhysType::INT32)                                          // an L int stored as itself
    | (DataType::Date32, PhysType::INT32)                                       // days, shifted to 2000 by patch
    | (DataType::Time32(TimeUnit::Millisecond), PhysType::INT32) => { Raw::I32 }// clock times that L also counts in ms
    (DataType::Int64, PhysType::INT64) => Raw::I64(1),                          // plain longs need no scale
    (DataType::Timestamp(u, _), PhysType::INT64)                                // any unit: patch multiplies it out to ns
    | (DataType::Duration(u), PhysType::INT64) => Raw::I64(ns_per(u)),          // a length of time, scaled the same way
    (DataType::Timestamp(_, _), PhysType::INT96) => Raw::I96,                   // 12 bytes: a day and a time of day
    (DataType::Float32, PhysType::FLOAT) => Raw::F32,                           // a NaN pattern passes through unread
    (DataType::Float64, PhysType::DOUBLE) => Raw::F64,                          // doubles are copied bit for bit
    _ => return None,                                                           // through Arrow
  })                                                                            // decimals and text are among those left out
}                                                                               // a Raw promises that no lane needs an Arrow array
/// `raw_of` column `c` of one file, or None when it is not flat there: a
/// repeated column needs repetition levels, which the raw path does not
/// read, and a NESTED one has no leaf of its own. A column whose L type is
/// not the table's (the L byte tag) never decodes raw either: raw_of reads
/// the Arrow type.
fn raw_in(s: &Src, c: usize) -> Option<Raw> {                                   // select asks for every file, a task for its own
  let d = s.md.parquet_schema().column(s.leaf.get(c).copied().flatten()?);      // the leaf's physical type and levels
  let f = s.md.schema().field(c);                                               // the file's own field
  if d.max_rep_level() != 0 || l_type_of_field(f) != l_type_of(f.data_type())   // a list, or a tag that changes the type
    { return None; }                                                            // through Arrow
  raw_of(f.data_type(), d.physical_type())                                      // the pair may still have no direct form
}                                                                               // a unit or an epoch is never taken from another file
/// Row group `g` of column `c` for the stream, when it is stored as INT96:
/// Arrow's reader would wrap a day that nanoseconds cannot hold.
pub(crate) fn instants96(src: &Src, file: &Arc<SourceFile>, g: usize,           // None: any other column
  c: usize, ws: &mut Ws, who: &str) -> Result<Option<Column<'static>>, String> {// a column in L's form
  let (Some(Raw::I96), Some(leaf)) = (raw_in(src, c), src.leaf[c])              // a flat one of 12 bytes
    else { return Ok(None) };                                                   // Arrow reads it
  let rows = src.rg_rows[g] as usize; let col = Column::new(KP, rows);          // as many as the footer says
  let n = unsafe { raw_col(src, file, g, leaf, None, Raw::I96, KP, &col, 0,     // the whole chunk
    rows, ws, who)? };                                                          // as a read does it
  if n != rows {                                                                // lanes past n would be unset
    return Err(format!("{who}: {}: row counts disagree", src.path)); }          // the footer names more than the pages hold
  Ok(Some(col))                                                                 // every row, or its null
}                                                                               // the stream appends its bytes
/// Reader properties for the raw path — no bloom filters, nothing to
/// configure; built once for the process.
fn rprops() -> &'static ReaderPropertiesPtr {                                   // one set of settings serves every reader
  static P: OnceLock<ReaderPropertiesPtr> = OnceLock::new();                    // made once
  P.get_or_init(|| Arc::new(ReaderProperties::builder().build()))               // the default skips bloom filters
}                                                                               // cloning it costs a count, not a build
/// A flat page commonly encodes its entire validity as one RLE run.
fn all_valid(mut input: &[u8], rows: usize) -> bool {                           // true only for one run of ones over the page
  let mut header = 0usize;                                                      // the run's length, times two
  for shift in (0..=28).step_by(7) {                                            // 28 is the last shift that a 32-bit count needs
    let Some((&byte, tail)) = input.split_first() else { return false };        // the page ends inside the number
    header |= ((byte & 127) as usize) << shift;                                 // seven bits
    if byte < 128 { return header == rows * 2 && tail == [1]; }                 // one run of ones over all rows
    input = tail;                                                               // the next byte
  }                                                                             // the fifth byte still asked for more
  false                                                                         // longer than any count of rows
}                                                                               // false only means that a slower test must decide
/// Return the byte offset of the first value only when actual page levels
/// prove no nulls. Fall back to the full column reader for other levels.
fn value_offset(page: &Page, maxdef: i16) -> Option<usize> {                    // None: nulls, or levels not read here
  match page {                                                                  // by the page's version
    Page::DataPage { buf, num_values, def_level_encoding, .. } => {             // version 1: the levels begin with their length
      if maxdef == 0 { return Some(0); }                                        // a required column stores no levels at all
      if maxdef != 1 || *def_level_encoding != Encoding::RLE { return None; }   // nested, or an old encoding
      let len = u32::from_le_bytes(buf.get(..4)?.try_into().ok()?) as           // the length counts the levels only, not itself
        usize;                                                                  // checked against the page by the next get
      all_valid(buf.get(4..4 + len)?, *num_values as usize).then_some(4 + len)  // the values follow the levels
    }                                                                           // behind them the values fill the page
    Page::DataPageV2 { buf, num_values, num_nulls, def_levels_byte_len,         // version 2 keeps the lengths in its header
             rep_levels_byte_len, .. } => {                                     // version 2: the header has the length
      let len = *def_levels_byte_len as usize;                                  // the levels are never compressed
      if *num_nulls != 0 || *rep_levels_byte_len != 0 { return None; }          // has nulls, or is nested
      if maxdef == 0 { return (len == 0).then_some(0); }                        // a level stream without a level to encode is damaged
      (maxdef == 1 && all_valid(buf.get(..len)?, *num_values as                 // the count of nulls may be wrong, so look
        usize)).then_some(len)                                                  // a long run of ones
    }                                                                           // behind them the values begin
    _ => None,                                                                  // a dictionary page has no rows
  }                                                                             // Some is a proof that value i belongs to row i
}                                                                               // null_levels takes the pages that have nulls
/// A page with nulls and one definition level: its RLE levels decoded into
/// `defs`, and (the first value's offset, the count of values present).
fn null_levels(page: &Page, maxdef: i16, defs: &mut Vec<i16>) -> Option<(usize, // lets patch spread packed values over their rows
  usize)> {                                                                     // None: not such a page
  let (levels, start, n) = match page {                                         // the levels, where the values start, the rows
    Page::DataPage { buf, num_values, def_level_encoding, .. }                  // V1 puts the levels before the values
      if *def_level_encoding == Encoding::RLE => {                              // not the old bit-packed encoding
      let len = u32::from_le_bytes(buf.get(..4)?.try_into().ok()?) as           // little endian, as all of Parquet
        usize;                                                                  // four bytes stand before the levels
      buf.get(4..4 + len)?;                                                     // slice below would panic past the end
      (buf.slice(4..4 + len), 4 + len, *num_values as usize)                    // the levels alone, without their length
    }                                                                           // V2 stores no length in the page
    Page::DataPageV2 { buf, num_values, def_levels_byte_len,                    // its levels stand first, unlike V1's
      rep_levels_byte_len: 0, .. } => {                                         // version 2, not nested
      let len = *def_levels_byte_len as usize;                                  // the header has it
      buf.get(..len)?;                                                          // the header's length may exceed the page
      (buf.slice(..len), len, *num_values as usize)                             // the values begin right behind the levels
    }                                                                           // a nested column has levels of repetition too
    _ => return None,                                                           // a dictionary page, or an old encoding
  };                                                                            // levels still packed, one bit for each row
  if maxdef != 1 { return None; }                                               // nested, or it cannot have nulls
  defs.clear();                                                                 // the worker's buffer keeps its size between pages
  defs.resize(n, 0);                                                            // get_batch writes over the zeros
  let mut rle = RleDecoder::new(1);                                             // one bit each
  rle.set_data(levels);                                                         // an Arc clone of the page, nothing is copied
  (rle.get_batch(&mut defs[..]).ok()? == n && defs.iter().all(|&d| d <= 1))     // as many as rows, each 0 or 1
    .then(|| (start, defs.iter().filter(|&&d| d == 1).count()))                 // the ones are the values that the page holds
}                                                                               // defs stays filled for patch
fn complete_pages(file: &SourceFile, cc: &ColumnChunkMetaData, rows: usize) ->  // a page list without gaps can replace the headers
  Option<Vec<PageLocation>> {                                                   // None: read the headers one by one
  let (start, len) = cc.byte_range();                                           // the footer's extent, with the dictionary page
  let end = start.checked_add(len).and_then(|end| i64::try_from(end).ok());     // None: past the largest offset
  pages_of(file, cc, rows).filter(|pages| {                                     // an index is only a claim: check it against the extent
    let last_end = |p: &PageLocation| p.offset.checked_add(i64::from(           // the first byte behind a page
      p.compressed_page_size));                                                 // the size counts the page's header too
    end.is_some_and(|end| {                                                     // a chunk past the largest offset proves nothing
      pages.windows(2).all(|w| last_end(&w[0]) == Some(w[1].offset))            // a gap may hide a page that the index leaves out
        && pages.last().and_then(last_end) == Some(end)                         // the last page must end with the chunk
    })                                                                          // true: the list covers all bytes to the end
  })                                                                            // a list that fails is dropped whole
}                                                                               // each location can now be cut from the snapshot
/// TSan's positive control (feature tsan_probe, never shipped): every read
/// task copies into one shared buffer with no lock, so a TSan run with the
/// repo's suppressions loaded must report it.
#[cfg(all(feature = "tsan_probe", target_os = "linux"))]                        // the reader it proves runs on Linux only
#[inline(never)]                                                                // its own frame, named in the report
fn tsan_probe() {                                                               // the sanitizer must report this, else it is blind
  static mut B: [u8; 64] = [0; 64];                                             // what they all write
  let s = [1u8; 64];                                                            // what they write
  // A real call, which TSan intercepts: a known-size memcpy would be
  // lowered to plain stores that it never sees.
  let cp = std::hint::black_box(libc::memcpy as unsafe extern "C" fn(           // keeps the call to memcpy
    *mut libc::c_void, *const libc::c_void, usize) -> *mut libc::c_void);       // the signature, as the cast needs it
  unsafe { cp(std::ptr::addr_of_mut!(B).cast(), s.as_ptr().cast(),              // every task writes here, so two of them race
    std::hint::black_box(64)) };                                                // a constant size would let the compiler inline it
}                                                                               // the written bytes are never read
/// TEST-ONLY positive control (not a timing): which decode ran.  Direct
/// symbol chunks, null-spread pages, Arrow tasks, zstd pages, tasks planned,
/// symbol columns gathered from their dictionary.
/// L_PQ_PATHS, read ONCE a process, names a file each read appends its
/// counts to; unset, a site costs one load and one never-taken branch.
static PATHS: [AtomicU64; 6] = [const { AtomicU64::new(0) }; 6];                // process-wide, as a read is spread over workers
const P_SYM: usize = 0; const P_NULL: usize = 1; const P_ARROW: usize = 2;      // the first three
const P_ZSTD: usize = 3; const P_TASK: usize = 4; const P_GATHER: usize = 5;    // the other three
fn paths() -> Option<&'static std::ffi::OsString> {                             // None on a normal run
  static F: OnceLock<Option<std::ffi::OsString>> = OnceLock::new();             // looked up once
  F.get_or_init(|| std::env::var_os("L_PQ_PATHS")).as_ref()                     // later changes of the variable are not seen
}                                                                               // the value is a path; its writer is elsewhere
fn tally(i: usize, n: u64) {                                                    // i is one of the P_ numbers above
  if paths().is_some() { PATHS[i].fetch_add(n, Relaxed); }                      // off unless a test asked for counts
}                                                                               // a plain sum: no order between workers is needed
/// A worker's page scratch: the level buffer, and the zstd context and two
/// buffers every zstd page of the worker decodes into (two: a column reader
/// holds its page while it asks for the next).
#[derive(Default)]                                                              // its buffers grow with the first pages
pub(crate) struct Ws {                                                          // the buffers of one worker
  defs: Vec<i16>, zs: Zs,                                                       // levels of a page with nulls, and the zstd state
  names: Vec<(Vec<u8>, Vec<usize>, Vec<Span>, Vec<u32>)>,                       // SymOut buffers, kept warm
}                                                                               // one per worker, so the lock in Zs is never contended
#[derive(Clone, Default)]                                                       // a clone is the same context
pub(crate) struct Zs(Arc<Mutex<(Option<zstd::zstd_safe::DCtx<'static>>,         // the context is made at the first page
  [bytes::BytesMut; 2])>>);                                                     // two, as a page may outlive the next request
/// The pages of one column chunk.  The crate's zstd codec builds a context,
/// a zeroed Vec and a stream copy for every page (on 1 MB pages, a fresh
/// mapping and its page faults each time); here the chunk is opened as
/// uncompressed and each zstd body decodes once, through the worker's `Zs`.
pub(crate) struct Pages(SerializedPageReader<SourceFile>, Option<Zs>);          // the crate's reader, and ours for zstd
/// `rows` from the first location's row on (a whole chunk's starts at 0).
/// The reader takes ANY gap between the chunk's start and the first location
/// for a dictionary page and decodes it first (serialized_reader.rs:586-592):
/// a chunk with a dictionary starts at it and a run names it explicitly; a
/// chunk without one is told it starts at the run, or pages before the run
/// would be read as data (and with the rows capped, nothing fails: the
/// values are just wrong; seen on a 1M row round trip).  A run
/// restarts the page ordinal at 0, which keys only decryption (off).
fn pages(                                                                       // a reader over the whole chunk or a run of it
  file: &Arc<SourceFile>, cc: &ColumnChunkMetaData, rows: usize, locations:     // rows counts from the run's first page
    Option<Vec<PageLocation>>, zs: &Zs,) -> parquet::errors::Result<Pages> {    // None: read from the start
  let first = locations.as_ref().and_then(|l| l.first()).map(|p| (p.offset,     // None for a whole chunk, which starts at row 0
    p.first_row_index as usize));                                               // where the run begins
  let zstd = matches!(cc.compression(), Compression::ZSTD(_));                  // we decode those ourselves
  let moved = first.filter(|&(o, _)| cc.dictionary_page_offset().is_none()      // only without a dictionary can a page be taken for one
    && o != cc.data_page_offset());                                             // and only when the run is not the chunk's beginning
  let own = (zstd || moved.is_some()).then(|| {                                 // opened uncompressed, at the run
    let b = cc.clone().into_builder();                                          // the footer's facts, to be changed for the reader
    let b = if zstd { b.set_compression(Compression::UNCOMPRESSED) }            // so the crate hands the bodies over undecoded
      else { b };                                                               // other codecs stay with the crate
    match moved { Some((o, _)) => b.set_data_page_offset(o), None => b }.build()// the run's own start
  }).transpose()?;                                                              // a builder's error leaves here
  let end = first.map_or(0, |(_, r)| r) + rows;                                 // the reader counts rows from the chunk's start
  Ok(Pages(SerializedPageReader::new_with_properties(file.clone(), own          // the reader of the headers
    .as_ref().unwrap_or(cc), end, locations, rprops().clone())?, zstd           // the changed facts, or the footer's own
    .then(|| zs.clone())))                                                      // only for zstd
}                                                                               // no page has been read yet
/// A zstd destination: the spare capacity of a BytesMut past its `len`.
struct Spare<'a>(&'a mut bytes::BytesMut);                                      // the page is written behind the levels
unsafe impl zstd::zstd_safe::WriteBuf for Spare<'_> {                           // zstd writes to the pointer below
  fn as_slice(&self) -> &[u8] { &[] }                                           // write-only: zstd never reads the output through it
  fn capacity(&self) -> usize { self.0.capacity() - self.0.len() }              // zstd stops with an error rather than pass this
  fn as_mut_ptr(&mut self) -> *mut u8 {                                         // the first free byte
    unsafe { self.0.as_mut_ptr().add(self.0.len()) }                            // behind the levels copied there before
  }                                                                             // in bounds: len never exceeds the capacity
  unsafe fn filled_until(&mut self, n: usize) {                                 // zstd has written n bytes and says so
    unsafe { self.0.set_len(self.0.len() + n) }                                 // from here on they are part of the page
  }                                                                             // split() below takes them along
}                                                                               // lives for one decompress call
impl Pages {                                                                    // wraps the crate's reader with our own zstd step
  fn decode(&self, page: Page) -> parquet::errors::Result<Page> {               // the header stays, the body is replaced
    use parquet::errors::ParquetError::General;                                 // the crate's catch-all error
    use zstd::zstd_safe::{decompress_bound, get_error_name, DCtx};              // the raw API, which needs no stream or copy
    let Some(zs) = &self.1 else { return Ok(page) };                            // not zstd: the crate has decoded it
    let at = match page {                                                       // where the compressed body starts
      Page::DataPageV2 { is_compressed: false, .. } => return Ok(page),         // V2 may store a page that did not shrink
      Page::DataPageV2 { def_levels_byte_len: d, rep_levels_byte_len: r,        // skip both level streams before inflation
        .. } => (d + r) as usize,                                               // the levels are not compressed
      _ => 0,                                                                   // V1 and dictionary pages are compressed whole
    };                                                                          // the levels before `at` are copied as they are
    let mut page = page; let src = page.buffer().clone();                       // a cheap clone, as page is changed below
    let body = src.get(at..).ok_or_else(|| General("zstd page levels".into()))?;// the header's lengths pass the page's end
    let fail = |e| General(format!("zstd page: {}", get_error_name(e)));        // zstd's own text
    // One decode, in one pass.  The bound is the frame's size when it
    // records one, as many writers do, and otherwise its block count times
    // the block size, read from the block headers (L's and the crate's
    // writers stream frames and record none).  An empty body holds no
    // frame: the values were empty and the page stands as it is.
    let cap = if body.is_empty() { 0 } else { decompress_bound(body)            // an empty page has no frame to ask
      .map_err(fail)? };                                                        // a damaged frame
    if cap > i32::MAX as u64 {                                                  // a page is at most 2^31 bytes
      return Err(General("zstd page: over 2^31 bytes".into()));                 // a page's length has 31 bits
    }                                                                           // the cast to usize below cannot cut the size
    let cap = at + cap as usize;                                                // levels and body in one buffer
    let mut zs = zs.0.lock().unwrap_or_else(|error| error.into_inner());        // a panic elsewhere left nothing half done here
    let (dc, bufs) = &mut *zs;                                                  // the context, and the two outputs
    let b = usize::from(!bufs[0].try_reclaim(cap) && bufs[1].try_reclaim(cap)); // the first one whose page has been dropped
    let buf = &mut bufs[b];                                                     // a fresh allocation if both pages still live
    buf.clear();                                                                // its length only: reclaimed room stays
    buf.reserve(cap);                                                           // zstd must find room for its whole bound
    buf.extend_from_slice(&src[..at]);                                          // V2's levels, which were never compressed
    if !body.is_empty() {                                                       // process nonempty body
      dc.get_or_insert_with(DCtx::create).decompress(&mut Spare(buf),           // the context is made once and used again
        body).map_err(fail)?;                                                   // straight into the buffer
    }                                                                           // without a frame there is nothing to expand
    tally(P_ZSTD, 1);                                                           // shows a test that this way was taken
    if let Page::DataPageV2 { is_compressed, .. } = &mut page {                 // V1 has no such flag
      *is_compressed = false;                                                   // as the reader must see it now
    }                                                                           // the page now describes itself correctly
    let (Page::DataPage { buf: b, .. } | Page::DataPageV2 { buf: b, .. }        // each kind keeps its body in a field of that name
      | Page::DictionaryPage { buf: b, .. }) = &mut page;                       // all pages have a buffer
    *b = buf.split().freeze();                                                  // the page owns the bytes from here on
    Ok(page)                                                                    // same header, plain body
  }                                                                             // the caller sees a page as if never compressed
}                                                                               // Zs goes back to the worker's next chunk
impl Iterator for Pages {                                                       // as the crate wants it
  type Item = parquet::errors::Result<Page>;                                    // the page or the error
  fn next(&mut self) -> Option<Self::Item> { self.get_next_page().transpose() } // None and Err change places: the crate returns Result<Option>
}                                                                               // the trait PageReader requires an iterator
impl PageReader for Pages {                                                     // what the column reader calls
  fn get_next_page(&mut self) -> parquet::errors::Result<Option<Page>> {        // the only way in for page bodies
    self.0.get_next_page()?.map(|page| self.decode(page)).transpose()           // an error or the end passes unchanged
  }                                                                             // at most two outputs are alive, one per page held
  fn peek_next_page(&mut self) -> parquet::errors::Result<Option<               // sizes only, so no body is expanded
    parquet::column::page::PageMetadata>> { self.0.peek_next_page() }           // the crate reads it from the header or the index
  fn skip_next_page(&mut self) -> parquet::errors::Result<()> {                 // the header is read, the body is not
    self.0.skip_next_page()                                                     // nothing is decoded
  }                                                                             // a skipped page costs no zstd work
}                                                                               // the crate's column reader accepts it like its own
fn whole_pages(                                                                 // the common start of every direct decoder
  file: &Arc<SourceFile>, cc: &ColumnChunkMetaData, rows: usize, use_index:     // use_index: trust an index that passes complete_pages
    bool, run: Option<&[PageLocation]>, zs: &Zs, who: &str,                     // run: only these pages of the chunk
) -> Result<Pages, String> {                                                    // its pages, in order
  // With a verified complete index, page bodies borrow ranges from the
  // prefetched bytes. The cursor reader otherwise copies each body.
  let (start, len) = cc.byte_range();                                           // the bytes that must be in memory
  let prefetched = file.at(start).is_some_and(|bytes| bytes.len() as u64 >=     // only then does an index save a copy
    len);                                                                       // a partly read chunk counts as not read
  let locations = match run {                                                   // which pages
    Some(run) => Some(run.to_vec()),                                            // the reader keeps the list
    None if use_index && prefetched => complete_pages(file, cc, rows),          // None again if the index has a gap
    None => None,                                                               // all, by their headers
  };                                                                            // with a list, page headers are found by offset
  pages(file, cc, rows, locations, zs).ctx(who)                                 // who puts the path into the error
}                                                                               // the caller pulls the pages one by one
#[allow(clippy::too_many_arguments)]                                            // lanes, their type's facts and the page source
unsafe fn flat_native<P: PqType>(                                               // None: this chunk needs the full reader
  file: &Arc<SourceFile>, cc: &ColumnChunkMetaData, target: *mut P::T,          // target holds `rows` lanes of this task alone
  rows: usize, null: P::T, epoch: P::T, scale: P::T, use_index: bool,           // what patch applies to each value
    run: Option<&[PageLocation]>, ws: &mut Ws, who: &str,                       // run, if any, starts at target's first row
) -> Result<Option<usize>, String>                                              // the rows written, for the caller to compare
where                                                                           // the crate's value type is also the lane type
  P::T: ArrowNativeTypeOp, {                                                    // patch does arithmetic on the lanes
  let mut pages = whole_pages(file, cc, rows, use_index, run, &ws.zs, who)?;    // bodies arrive uncompressed
  let defs = &mut ws.defs; let mut dict = None::<DictDecoder<P>>;               // at most one dictionary serves a chunk
  let mut off = 0;                                                              // the row in target where the next page starts
  while let Some(page) = pages.get_next_page().ctx(who)? {                      // a page is decoded and patched while it is in cache
    let n = page.num_values() as usize;                                         // rows of a data page, or entries of a dictionary
    if let Page::DictionaryPage { buf, encoding, .. } = page {                  // comes first, if there is one
      if dict.is_some() || off != 0 { return Ok(None); }                        // a later dictionary would change earlier ids
      if !matches!(encoding, Encoding::PLAIN | Encoding::PLAIN_DICTIONARY)      // the format has no other: the entries themselves lie plain
        || n > buf.len() / std::mem::size_of::<P::T>() {                        // and all of them are there, before a table is made of n
        return Err(format!("{who}: damaged file: a dictionary page")); }        // any other count is that of a damaged page
      let mut values = get_decoder::<P>(cc.column_descr_ptr(),                  // it needs the column's type to read a value
        Encoding::PLAIN).ctx(who)?;                                             // old files have another name for the same
      values.set_data(buf, n).ctx(who)?;                                        // its values
      let mut decoder = DictDecoder::new();                                     // looks the ids up
      decoder.set_dict(values).ctx(who)?;                                       // decodes the values
      dict = Some(decoder);                                                     // for the pages that follow
      continue;                                                                 // a dictionary fills no rows
    }                                                                           // below it is a page of rows
    let maxdef = cc.column_descr().max_def_level();                             // 0 for a required column, 1 for a flat optional one
    if n > rows - off { return Err(format!("{who}: page exceeds row group")); } // the footer and the page disagree
    let (start, vals) = match value_offset(&page, maxdef) {                     // where the values are
      Some(start) => (start, n),                                                // no nulls: a value for each row
      None => match null_levels(&page, maxdef, defs) {                          // nulls: one level, RLE
        Some(levels) => { tally(P_NULL, 1); levels }                            // for the tests of pages with nulls
        None => return Ok(None),                                                // levels that only the full reader knows
      },                                                                        // vals is at most n
    };                                                                          // where the values start, and how many there are
    let values = page.buffer().slice(start.min(page.buffer().len())..);         // min: an offset past the end gives an empty page
    let encoding = page.encoding();                                             // select the page encoding
    let out = std::slice::from_raw_parts_mut(target.add(off), n);               // the bounds check above keeps this inside target
    let got = if matches!(encoding, Encoding::PLAIN_DICTIONARY |                // the number of values that the page yielded
      Encoding::RLE_DICTIONARY) {                                               // the two names of a page of ids
      let Some(decoder) = dict.as_mut() else { return Ok(None) };               // ids without a dictionary: a damaged or odd file
      decoder.set_data(values, vals).ctx(who)?;                                 // the ids
      decoder.get(&mut out[..vals]).ctx(who)?                                   // the values that they stand for
    } else {                                                                    // not by a dictionary
      let mut decoder = get_decoder::<P>(cc.column_descr_ptr(),                 // plain, delta or byte stream split
        encoding).ctx(who)?;                                                    // by the page's encoding
      decoder.set_data(values, vals).ctx(who)?;                                 // the page's bytes
      decoder.get(&mut out[..vals]).ctx(who)?                                   // straight into the lanes
    };                                                                          // either way the values lie at out's front
    if got != vals { return Err(format!("{who}: page values short")); }         // the header promised more than the body holds
    // Present values sit packed at the front; patch spreads them to their
    // rows backwards, the L null in every gap, in the one pass it shifts.
    patch(out.as_mut_ptr(), n, vals, null, epoch, scale, (vals < n).then(||     // spread nulls and apply the time adjustment
      &defs[..n]), maxdef);                                                     // levels only when the page has nulls
    off += n;                                                                   // the page's rows are final
  }                                                                             // the crate's reader has no more pages
  Ok(Some(off))                                                                 // fewer than rows if the chunk ended early
}                                                                               // target is untouched past the returned count
fn flat_symbols(                                                                // names go to codes, or to `out` for later
  file: &Arc<SourceFile>, cc: &ColumnChunkMetaData, col: &Column<'_>,           // the chunk and the column
  code: Option<&Codes>, first: usize, rows: usize, out: &mut SymOut,            // code: the union's ids; first: this chunk's row in col
    ws: &mut Ws, who: &str,) -> Result<bool, String> {                          // false: another way must read it
  let descr = cc.column_descr();                                                // the levels and the type decide if this path fits
  if descr.max_rep_level() != 0 || descr.physical_type() !=                     // nested, or not text
    PhysType::BYTE_ARRAY { return Ok(false); }                                  // text of any logical type lies as BYTE_ARRAY
  let mut pages = whole_pages(file, cc, rows, true, None, &ws.zs, who)?;        // true: a checked index may replace the headers
  let defs = &mut ws.defs; let mut dict = Vec::new();                           // the numbers of its names
  let (mut base, mut spans) = (0u32, Vec::new());                               // names: the page's entries
  let mut identity_codes = false; let mut off = 0;                              // identity_codes: the file's ids are the union's
  while let Some(page) = pages.get_next_page().ctx(who)? {                      // only pages with a known layout come through
    let n = page.num_values() as usize;                                         // names in a dictionary, or rows of a page
    if let Page::DictionaryPage { buf, encoding, .. } = page {                  // its entries are numbered by position
      if off != 0 || !dict.is_empty() || n > buf.len() / 4                      // late, repeated, or more names than bytes allow
        || !matches!(encoding, Encoding::PLAIN | Encoding::PLAIN_DICTIONARY) {  // no encoding that text can have
        return Ok(false);                                                       // the general reader decides about such a file
      }                                                                         // each entry has at least its four length bytes
      let mut src = buf.as_ref();                                               // what is left to parse
      dict.reserve(n);                                                          // n was bounded by the page's size above
      for i in 0..n {                                                           // decode dictionary entries in order
        let bytes = src.get(..4).ok_or("pq_read: short symbol dictionary")?;    // a name's length comes first
        let len = u32::from_le_bytes(bytes.try_into().unwrap()) as              // read its unsigned little endian length
          usize;                                                                // Arrow numbers names in 32 bits
        let name = src.get(4..4 + len).ok_or(                                   // bound the complete name
          "pq_read: short symbol dictionary")?;                                 // reject an incomplete entry
        std::str::from_utf8(name).ctx("pq_read: symbol dictionary utf-8")?;     // reject malformed dictionary text
        let id = if let Some(code) = code {                                     // the id in the union, or in the page
          let Some(&id) = code.ix.get(name) else { return Ok(false) };          // fall back when the union lacks a name
          id as i32                                                             // the number in the whole column's dictionary
        } else {                                                                // no shared union
          let at = name.as_ptr() as usize - buf.as_ptr() as usize;              // a place in the page, not a copy
          spans.push(at..at + len);                                             // keep offsets instead of copying strings
          i as i32                                                              // the number in this page
        };                                                                      // the page's id number i now has its value
        dict.push(id);                                                          // from this page's numbers to the column's
        src = &src[4 + len..];                                                  // consume the length prefix and name
      }                                                                         // dict[i] translates the page's id i
      if code.is_none() { base = out.dict(&buf, &spans) }                       // pin the page when using local ids
      identity_codes = code.is_some() && dict.iter().enumerate().all(|(i,       // equal numberings need no translation at all
        &id)| i as i32 == id);                                                  // compare every id with its position
      continue;                                                                 // the dictionary contributes no output rows
    }                                                                           // what follows are pages with rows
    let maxdef = cc.column_descr().max_def_level();                             // read the present level
    let plain = page.encoding() == Encoding::PLAIN;                             // distinguish literal names from ids
    if n > rows - off {                                                         // stay within the assigned output
      return Err(format!("{who}: symbol page exceeds row group"));              // reject an oversized symbol page
    }                                                                           // all n rows fit the task's range
    let (start, vals) = match value_offset(&page, maxdef) {                     // the count of nulls comes first in the page
      Some(start) => (start, n),                                                // all rows have values
      None if plain => match null_levels(&page, maxdef, defs) {                 // plain pages may contain gaps
        Some(levels) => levels,                                                 // keep offset and present count
        None => return Ok(false),                                               // unknown level encoding needs the general reader
      },                                                                        // a page without nulls came through the first arm
      None => return Ok(false),                                                 // unsupported dictionary layout
    };                                                                          // vals names lie behind start
    if plain {                                                                  // literal names follow their lengths
      let mut src = page.buffer().get(start..).unwrap_or_default();             // skip the definition prefix
      for k in 0..n {                                                           // preserve row order including nulls
        let name: &[u8] = if vals < n && defs[k] == 0 { b"" } else {            // map absent names to the empty symbol
          let len = src.get(..4).map(|b| u32::from_le_bytes(                    // read a four byte length
            b.try_into().unwrap()) as usize).ok_or(                             // fewer than four bytes are left
            "pq_read: short symbol page")?;                                     // fail on truncation
          let name = src.get(4..4 + len).ok_or("pq_read: short symbol page")?;  // bound the requested name by the page
          src = &src[4 + len..];                                                // four bytes of length, then the name
          name                                                                  // the page is kept, so the name is, too
        };                                                                      // src already stands at the next name
        std::str::from_utf8(name).ctx("pq_read: symbol page utf-8")?;           // Parquet promises UTF-8, but nobody enforces it
        let row = first + off + k;                                              // absolute output position
        unsafe {                                                                // the task owns this row interval
          match code {                                                          // use codes only when a union exists
            Some(code) => {                                                     // translate through the shared union
              let Some(&id) = code.ix.get(name) else {                          // look up this spelling
                return Ok(false) };                                             // fall back if any name is absent
              match code.lt {                                                   // col's lanes are as wide as the union needs
                KG => col.lanes::<u8>().add(row).write(id as                    // address a byte slot
                  u8),                                                          // store the compact id
                KH => col.lanes::<i16>().add(row).write(id as                   // address a short slot
                  i16),                                                         // store a 16 bit id
                _ => col.lanes::<i32>().add(row).write(id as                    // address an integer slot
                  i32),                                                         // store a 32 bit id
              }                                                                 // id was given by a union of that size
            }                                                                   // the lane is final, with no string in L
            None => out.push(name),                                             // the caller keeps what it wants of it
          }                                                                     // one of the two forms has the row
        }                                                                       // no other task writes this lane
      }                                                                         // all n rows of a plain page are done
      off += n;                                                                 // the next page's rows follow
      continue;                                                                 // the ids below are for other encodings
    }                                                                           // what follows is a page of dictionary ids
    if !matches!(page.encoding(), Encoding::PLAIN_DICTIONARY |                  // not a page of ids
      Encoding::RLE_DICTIONARY) || dict.is_empty() { return Ok(false); }        // ids before any dictionary cannot be read
    let values = page.buffer();                                                 // levels, then a width byte, then the ids
    let Some(&width) = values.get(start) else { return Ok(false) };             // a page without its width byte
    if width > 32 { return Ok(false); }                                         // no such width
    let mut decoder = RleDecoder::new(width);                                   // runs and packed ids
    decoder.set_data(values.slice(start + 1..));                                // the ids start behind the width
    if identity_codes {                                                         // no translation: decode into the lanes
      macro_rules! direct {                                                     // the three widths differ only in type and bits
        ($lane:ty, $bits:expr) => {{                                            // decode straight into the lanes
          if width > $bits { return Ok(false); }                                // may not fit: the way below checks
          let out = unsafe {                                                    // the rows of this page, as lanes of that type
            std::slice::from_raw_parts_mut(col.lanes::<$lane>().add(            // no other task has this range
            first + off), n)                                                    // col counts rows over all files
          };                                                                    // n was checked against the chunk's rows
          if decoder.get_batch(out).ctx(who)? != n {                            // the runs ended before the rows did
            return Err(format!("{who}: symbol page values short"));             // names this file's first short page
          }                                                                     // the lanes hold ids, not yet checked
          let (lo, hi) = out.iter().fold((0, 0), |(lo, hi), &id|                // the width proves nothing: a run holds whole bytes
            (id.min(lo), id.max(hi)));                                          // no early end, so that it vectorizes
          if (lo as i64) < 0 || hi as usize >= dict.len() {                     // the lanes hold a bad id only until the error
            return Err("pq_read: symbol code outside dictionary".into());       // the page is damaged
          }                                                                     // every id names an entry
          off += n;                                                             // same count as the translated way below
          continue;                                                             // the page is done, none of its ids changed
        }};                                                                     // the caller's arms supply the lane types
      }                                                                         // each use ends in continue or return
      match code.map(|code| code.lt) {                                          // no codes: identity_codes is false then
        Some(KG) => direct!(u8, 8),                                             // up to 256 names
        Some(KH) => direct!(i16, 15),                                           // up to 32768 names
        Some(KI) => direct!(i32, 31),                                           // more
        _ => unreachable!("symbol code width"),                                 // Codes picks one of the three
      }                                                                         // every arm has left with continue
    }                                                                           // ids must be translated, or kept as names
    let mut codes = [0i32; 1024]; let mut done = 0;                             // on the stack: small enough to stay in L1
    while done < n {                                                            // a batch of ids
      let batch = (n - done).min(codes.len());                                  // what is left can be less than a buffer
      if decoder.get_batch(&mut codes[..batch]).ctx(who)? != batch {            // a whole batch or none: a short one is an error
        return Err(format!("{who}: symbol page values short"));                 // found after some rows were written; the read fails
      }                                                                         // all of the batch's ids are set
      for id in &mut codes[..batch] {                                           // the page's id
        *id = *dict.get(*id as usize).ok_or(                                    // to ours
          "pq_read: symbol code outside dictionary")?;                          // the page is damaged
      }                                                                         // union ids, or the page's own when there is no union
      let offset = first + off + done;                                          // the batch's first row in col
      unsafe {                                                                  // the range lies in this task's rows
        match code.map(|code| code.lt) {                                        // where the ids go
          Some(KG) => {                                                         // a byte each
            let out = col.lanes::<u8>().add(offset);                            // a union of at most 256 names
            for (i, &id) in codes[..batch].iter().enumerate() {                 // the ids fit: the union picked this width
            out.add(i).write(id as u8); }                                       // narrowed from the decoder's int
          }                                                                     // a byte for each of the batch's rows
          Some(KH) => {                                                         // two bytes each
            let out = col.lanes::<i16>().add(offset);                           // a union of at most 32768 names
            for (i, &id) in codes[..batch].iter().enumerate() {                 // again one narrowing store a row
            out.add(i).write(id as i16); }                                      // never negative: 15 bits at most
          }                                                                     // two for each of them
          Some(KI) => {                                                         // four bytes each
            let out = col.lanes::<i32>().add(offset);                           // ids as wide as the decoder's
            std::ptr::copy_nonoverlapping(codes.as_ptr(), out, batch);          // no narrowing, so a block copy
          }                                                                     // four, as decoded
          Some(_) => unreachable!("symbol code width"),                         // Codes has no other width
          None => codes[..batch].iter().for_each(|&i| out.push_id(              // as names, each by its id
            base + i as u32)),                                                  // base: where this page's entries start in out
        }                                                                       // a name is written later, by out.finish
      }                                                                         // rows up to off + done + batch have an id
      done += batch;                                                            // the last batch may be short
    }                                                                           // every id of the page is placed
    off += n;                                                                   // decoded in batches, counted by page
  }                                                                             // no page is left in the chunk
  tally(P_SYM, u64::from(off == rows));                                         // a whole chunk went this way, for the tests
  Ok(off == rows)                                                               // false: pages were missing, so read it again
}                                                                               // on false the caller must not publish `out`
#[derive(Clone, Copy)]                                                          // copied into each join
struct Affine { first: i64, delta: i64, rows: usize, }                          // row i holds first + i * delta
impl Affine {                                                                   // of one page or more
  fn join(self, next: Self) -> Option<Self> {                                   // None if the two are not one progression
    let offset = self.delta.checked_mul(self.rows.try_into().ok()?)?;           // the distance from first to the next's first
    if self.delta == next.delta && self.first.checked_add(offset)? ==           // overflow means the rows wrapped: no progression
      next.first {                                                              // the step across the border is delta too
      Some(Self { rows: self.rows.checked_add(next.rows)?, ..self })            // one longer progression
    } else {                                                                    // a gap, or another step
      None                                                                      // not affine
    }                                                                           // a chunk is affine only if all pages join
  }                                                                             // page order matters: self comes before next
}                                                                               // a column that is one needs no lanes at all
fn varint(src: &mut &[u8]) -> Option<u64> {                                     // LEB128: seven bits a byte, low ones first
  let mut out = 0;                                                              // no more than 64 bits, or the file is damaged
  for shift in (0..=63).step_by(7) {                                            // 63 leaves a single bit for the tenth byte
    let (&byte, rest) = src.split_first()?;                                     // the next byte
    if shift == 63 && byte > 1 { return None; }                                 // more than 64 bits
    *src = rest;                                                                // taken
    out |= u64::from(byte & 127) << shift;                                      // the high bit only says that more follow
    if byte < 128 { return Some(out); }                                         // the last byte
  }                                                                             // the tenth byte always returns above
  None                                                                          // longer than ten bytes
}                                                                               // on None src may be partly consumed: give up
fn zigzag(src: &mut &[u8]) -> Option<i64> {                                     // small negative numbers are small codes
  let u = varint(src)?;                                                         // the sign is the lowest bit
  Some(((u >> 1) as i64) ^ -((u & 1) as i64))                                   // 0, 1, 2, 3 stand for 0, -1, 1, -2
}                                                                               // small steps of either sign take one byte
/// Prove the entire data page is affine without expanding its values.
/// A zero-bit mini-block adds the block's minimum delta to each lane.
fn affine_page(mut data: &[u8], rows: usize) -> Option<Affine> {                // None: not proven, so decode it
  let block = usize::try_from(varint(&mut data)?).ok()?;                        // values per block, by the page's header
  let miniblocks = usize::try_from(varint(&mut data)?).ok()?;                   // how many widths each block states
  let count = usize::try_from(varint(&mut data)?).ok()?;                        // values in the page, the first included
  if rows < 2 || count != rows || block == 0 || block % 128 != 0                // one row has no step to test
    || miniblocks == 0 || block % miniblocks != 0 || (block / miniblocks) %     // what the format allows
      32 != 0 { return None; }                                                  // each miniblock packs a multiple of 32 values
  let first = zigzag(&mut data)?; let mut delta = None;                         // the header ends with the first value
  for _ in 0..(rows - 1).div_ceil(block) {                                      // each block states its own step
    let step = zigzag(&mut data)?;                                              // the block's smallest step, and here its only one
    let (widths, rest) = data.split_at_checked(miniblocks)?;                    // one width for each miniblock
    if delta.is_some_and(|delta| delta != step) || widths.iter().any(           // a step differs, or a width isn't 0
      |&bits| bits != 0) { return None; }                                       // a nonzero width needs a real delta decoder
    delta = Some(step);                                                         // the step of all blocks
    data = rest;                                                                // no bits follow a width of 0
  }                                                                             // all rows are first + i * delta
  data.is_empty().then_some(Affine { first, delta: delta?, rows })              // bytes left over prove nothing
}                                                                               // the caller stores three numbers, not the rows
#[cfg(test)]                                                                    // both proofs are pure, so bytes suffice
mod affine_tests {                                                              // hand-made pages, no file
  use super::{affine_page, all_valid, Affine};                                  // no L and no Parquet writer are involved
  #[test]                                                                       // a wrong yes would invent a whole column
  fn zero_width_pages_prove_the_whole_sequence() {                              // a true page, then near misses
    // 128 lanes per block, four mini-blocks, three values. Zigzag
    // first=10 and minimum delta=1, followed by zero-bit widths.
    let encoded = [128, 1, 4, 3, 20, 2, 0, 0, 0, 0];                            // 128 values a block, 4 miniblocks, 3 rows, from 10, by 1
    let a = affine_page(&encoded, 3).unwrap();                                  // fails if a header field is misread
    assert_eq!((a.first, a.delta, a.rows), (10, 1, 3));                         // 10, 11, 12
    let mut nonzero_width = encoded;                                            // one miniblock with a bit a value
    nonzero_width[6] = 1;                                                       // not a constant step any more
    assert!(affine_page(&nonzero_width, 3).is_none());                          // bits in a miniblock mean uneven steps
    assert!(affine_page(&encoded[..9], 3).is_none());                           // the last width byte is missing
    assert!(affine_page(&encoded, 2).is_none());                                // the page and its header count differently
    assert!(a.join(Affine { first: 13, delta: 1, rows: 2 }).is_some());         // 13 continues 10, 11, 12
    assert!(a.join(Affine { first: 14, delta: 1, rows: 2 }).is_none());         // 14 leaves a hole
  }                                                                             // no near miss was taken for a progression
  #[test]                                                                       // a wrong yes would shift values over nulls
  fn validity_must_be_an_exact_run() {                                          // the smallest pages on both sides of the rule
    assert!(all_valid(&[6, 1], 3));                                             // 6 is a run of three, 1 its level
    assert!(all_valid(&[130, 1, 1], 65));                                       // 65 rows need a header of two bytes
    assert!(!all_valid(&[6, 0], 3));                                            // a run of nulls
    assert!(!all_valid(&[6, 1, 0], 3));                                         // a second run follows
    assert!(!all_valid(&[8, 1], 3));                                            // the run is longer than the page
  }                                                                             // so value i is row i wherever it says yes
}                                                                               // the reader's use of them is tested through L
fn affine_chunk(                                                                // prove one progression across pages
  src: &Src, file: &Arc<SourceFile>, g: usize, c: usize, rows: usize, who: &str,// row group g, column c
) -> Result<Option<Affine>, String> {                                           // None: not one progression
  let Some(cc) = src.chunk(g, c) else { return Ok(None) };                      // the file lacks this column
  let mut pages = whole_pages(file, cc, rows, true, None, &Zs::default(), who)?;// the pages stay small: delta data without widths
  let mut result = None::<Affine>;                                              // the progression of the pages so far
  while let Some(page) = pages.get_next_page().ctx(who)? {                      // most columns fail at the first page
    if page.encoding() != Encoding::DELTA_BINARY_PACKED { return Ok(None); }    // another encoding
    let n = page.num_values() as usize;                                         // the header's count, which the page must match
    let Some(start) = value_offset(&page, cc.column_descr().max_def_level(      // 0 or 1 decides whether levels come first
      )) else { return Ok(None); };                                             // it has nulls, or levels not read here
    let Some(a) = affine_page(&page.buffer()[start..], n) else { return Ok(     // only a proof for the whole page counts
      None) };                                                                  // its steps differ
    result = match result {                                                     // one progression over all pages so far
      Some(prev) => prev.join(a),                                               // extend the proven progression across pages
      None => Some(a),                                                          // the first page
    };                                                                          // None: the pages do not meet, or their steps differ
    if result.is_none() { return Ok(None); }                                    // a gap between pages
  }                                                                             // all pages up to here form one progression
  Ok(result.filter(|a| a.rows == rows))                                         // pages missing at the end would shorten the column
}                                                                               // the next chunk joins to it in read_affine
fn could_be_affine(set: &Set, rgs: &[Rg], sel: &Sel, p: usize) -> bool {        // a cheap screen: no page is read here
  matches!(sel.raw[p], Some(Raw::I64(1))) && matches!(sel.lts[p], KJ | KP | KN) // i64 lanes without a scale, so steps stay exact
    && !rgs.is_empty() && rgs.iter().all(|&(f, g, _, rows)| {                   // in every row group
      set.srcs[f].chunk(g, sel.out[p]).is_some_and(|cc| {                       // a file that lacks the column cannot be a range
        cc.dictionary_page_offset().is_none()                                   // a dictionary means that values repeat
          && cc.uncompressed_size() <= 128 + (rows / 8) as i64                  // hardly any bytes: a constant step is likely
      })                                                                        // one chunk too large ends the search
    })                                                                          // true with no chunk read: affine_chunk must still prove it
}                                                                               // a wrong yes costs one read of the small chunks
fn read_affine<'ctx>(ctx: &'ctx l::Ctx, conn: &mut Option<Conn<'ctx>>, lt: i16, // first, step and rows make the column in L
  proofs: &[Result<ChunkDiscovery, String>], who: &str,                         // one proof per row group, in row order
) -> Result<Option<Val<'ctx>>, String> {                                        // None: read it as usual
  let construct = match lt {                                                    // made by L, so that it is stored as a range
    KJ => "{[f;s;n]`#f+s*til n}",                                               // `# keeps the range in its compact form
    KP => r#"{[f;s;n]`#"p"$f+s*til n}"#,                                        // the same as timestamps
    KN => r#"{[f;s;n]`#"n"$f+s*til n}"#,                                        // the same as timespans
    _ => return Ok(None),                                                       // no other type can be one
  };                                                                            // text rather than a kernel: L picks the storage
  let mut result = None::<Affine>;                                              // the progression of the chunks so far
  for proof in proofs {                                                         // chunk by chunk
    let ChunkDiscovery::Affine(a) = proof.as_ref().map_err(String::clone)?      // or the error of the read
      else {                                                                    // a dictionary's names cannot answer for numbers
      unreachable!(                                                             // the jobs of the two kinds are planned apart
        "discovery wave returned a symbol dictionary for an affine job");       // a fault of ours
    };                                                                          // a failed read has left with its error
    let Some(a) = *a else { return Ok(None) };                                  // one chunk that is not a range spoils the column
    result = match result { Some(prev) => prev.join(a), None => Some(a) };      // the chunks must meet as pages do
    if result.is_none() { return Ok(None); }                                    // a chunk isn't affine
  }                                                                             // the proof now covers every row
  let Some(a) = result else { return Ok(None) };                                // no row groups: nothing to build
  let Some(offset) = a.delta.checked_mul(a.rows as i64 - 1) else { return Ok(   // from the first value to the last
    None) };                                                                    // the whole way overflows
  let Some(last) = a.first.checked_add(offset).and_then(|l| l.checked_sub(      // in L's epoch
    epoch(lt))) else { return Ok(None) };                                       // physical end first: a wrap decodes
  let Some(first) = a.first.checked_sub(epoch(lt)) else { return Ok(None) };    // the first value in L's epoch too
  // The arithmetic constructor gives the L null and infinity sentinels
  // their scalar semantics. Keep such exact physical lanes on decode.
  if [first, last, a.delta, offset].into_iter()                                 // a null or an infinity among them
    .any(|lane| !(-i64::MAX + 1..i64::MAX).contains(&lane)) { return Ok(None); }// the open range leaves out 0N, 0W and -0W
  // Off the interpreter thread (inside peach) the host answers L_THREAD,
  // at its open or its first eval: the chunk decodes plainly, the same
  // values without the compact `# form.
  let thread = |e: &l::Error| e.status == l::Status::THREAD;                    // we are not on L's main thread
  if conn.is_none() {                                                           // kept by the caller for its other columns
    *conn = Some(match ctx.open(Open::Host) {                                   // this process itself, no socket
      Err(e) if thread(&e) => return Ok(None),                                  // then it is read as usual
      r => r.ctx(who)?,                                                         // anything but the wrong thread is a failure
    });                                                                         // the connection serves the next column too
  }                                                                             // an earlier column may have opened it
  let conn = conn.as_mut().expect("affine connection");                         // set above or by an earlier column
  let func = match conn.eval(construct) {                                       // the function
    Err(e) if thread(&e) => return Ok(None),                                    // then it is read as usual
    r => r.ctx(who)?,                                                           // the text is ours, so an error is worth seeing
  };                                                                            // a handle, so the arguments go over as values
  let first = ctx.atom(first).ctx(who)?; let step = ctx.atom(a.delta).ctx(who)?;// its first two arguments
  let rows = ctx.atom(a.rows as i64).ctx(who)?;                                 // how many
  let r = conn.call(Target::Handle(func.as_ref()), &[first.as_ref(),            // numbers never pass through text
    step.as_ref(), rows.as_ref()]).ctx(who)?;                                   // the finished column
  Ok(Some(r))                                                                   // the column is complete, no task has to fill it
}                                                                               // on None the caller decodes the chunks as usual
#[cfg(target_os = "linux")]                                                     // preadv into L's lanes is measured there only
fn read_plain_page(                                                             // one copy of memory for all rows
  file: &File, offset: i64, prefix: &mut [u8], lanes: &mut [u8],                // levels to prefix, values to lanes
) -> io::Result<bool> {                                                         // false: the file ends too soon
  use std::os::fd::AsRawFd;                                                     // for the raw number
  let buffers = [                                                               // one call fills both
    libc::iovec { iov_base: prefix.as_mut_ptr().cast(), iov_len: prefix.len() },// first read the page prefix
    libc::iovec { iov_base: lanes.as_mut_ptr().cast(), iov_len: lanes.len() },];// then fill the lane buffer
  loop {                                                                        // one turn a read of the page's reader
    let result = unsafe { libc::preadv(file.as_raw_fd(), buffers.as_ptr(),      // header and values in one system call
      2, offset) };                                                             // the page's place in the file
    if result >= 0 { return Ok(result as usize == prefix.len() + lanes.len()); }// short: false
    let error = io::Error::last_os_error();                                     // read before anything else can change errno
    if error.kind() != io::ErrorKind::Interrupted { return Err(error); }        // a real failure
  }                                                                             // a signal interrupted it: ask again
}                                                                               // the caller must still judge the header it got
#[cfg(target_os = "linux")]                                                     // used only by the direct readers
fn valid_plain_levels(prefix: &[u8], rows: usize, maxdef: i16) -> bool {        // plain pages of V1: is every row present
  if maxdef == 0 { return prefix.is_empty(); }                                  // a required column stores none
  let Some((len, levels)) = prefix.split_first_chunk::<4>() else { return       // a four byte length comes first
    false };                                                                    // not one run of ones
  u32::from_le_bytes(*len) as usize == levels.len() && all_valid(levels, rows)  // the length must fit, and no row may be null
}                                                                               // false sends the page to a decoder that knows nulls
#[cfg(target_os = "linux")]                                                     // bounds a buffer on the stack
const MAX_DIRECT_PAGE_PREFIX: usize = 512;                                      // the header and the levels fit well
// Read only the compact Thrift fields needed to select a direct page path.
// Variable-length fields and collections must fit in the slice before an
// allocation or cursor advance. Other layouts use the sequential reader.
mod compact_thrift {                                                            // a reader of page headers that allocates nothing
  use parquet::format::PageLocation;                                            // the crate's own form of an index entry
  #[cfg(any(target_os = "linux", test))]                                        // the tests run everywhere
  use parquet::format::{Encoding, PageType};                                    // to name the numbers in a header
  const STOP: u8 = 0;                                                           // ends a structure
  const I32: u8 = 5;                                                            // the wire's numbers for types
  const I64: u8 = 6;                                                            // 64 bits
  const BINARY: u8 = 8;                                                         // bytes with a length
  const LIST: u8 = 9;                                                           // its element type and count follow
  const STRUCT: u8 = 12;                                                        // a structure
  #[cfg(any(target_os = "linux", test))]                                        // on macOS only the tests need it
  pub(super) struct Header {                                                    // what tells if the values can go straight to the lanes
    pub(super) uncompressed: usize, pub(super) compressed: usize,               // bytes of the page behind this header
    pub(super) crc: bool, pub(super) data: Data,                                // with a checksum, the crate must read the page
  }                                                                             // other header fields were checked and dropped
  #[cfg(any(target_os = "linux", test))]                                        // for the direct readers and the tests
  pub(super) enum Data {                                                        // the two versions prove their rows differently
    V1 { values: usize, plain_rle: bool },                                      // plain values with levels in runs
    V2 { values: usize, rows: usize, nulls: i32, plain: bool, def_bytes:        // rows and nulls stand in the header
      usize, rep_bytes: i32 },                                                  // levels of repetition: none in a flat column
  }                                                                             // dictionary pages have no form here
  struct Compact<'a>(&'a [u8]);                                                 // what is left to read
  impl Compact<'_> {                                                            // None at the first damage
    fn take(&mut self, n: usize) -> Option<()> {                                // consume from Compact
      self.0 = self.0.get(n..)?;                                                // n bytes less
      Some(())                                                                  // they were there
    }                                                                           // on None self is unchanged, but the caller gives up
    fn byte(&mut self) -> Option<u8> {                                          // consume one byte
      let (&byte, rest) = self.0.split_first()?;                                // or None at the end
      self.0 = rest;                                                            // one less
      Some(byte)                                                                // self has moved past it
    }                                                                           // every other read goes through it or varint
    fn varint(&mut self) -> Option<u64> { super::varint(&mut self.0) }          // the one reader of varints
    fn number(&mut self) -> Option<i32> {                                       // a signed 32-bit number
      let bits = u32::try_from(self.varint()?).ok()?;                           // a larger one is no i32
      Some((bits >> 1) as i32 ^ -((bits & 1) as i32))                           // the sign moves from the lowest bit to the top
    }                                                                           // zigzag, as in super::zigzag but 32 bits wide
    fn long(&mut self) -> Option<i64> { super::zigzag(&mut self.0) }            // a signed one
    fn field(&mut self, last: &mut i16) -> Option<u8> {                         // the type of the next field; its id goes to `last`
      let byte = self.byte()?;                                                  // id step in the high half, type in the low
      if byte == STOP { return Some(STOP); }                                    // the structure ends
      let delta = i16::from(byte >> 4);                                         // the ids are written as steps
      *last = if delta == 0 {                                                   // zero delta introduces an explicit field id
        i16::try_from(self.number()?).ok()?                                     // the id itself, for steps over 15
      } else {                                                                  // the usual case
        last.checked_add(delta)?                                                // the next id
      };                                                                        // the ids of a structure's fields only rise
      let kind = byte & 15;                                                     // the low half is the type
      (kind != STOP && *last > 0).then_some(kind)                               // ids rise
    }                                                                           // None also for an id below 1
    fn skip_scalar(&mut self, kind: u8) -> Option<()> {                         // a value that we don't use
      match kind {                                                              // by the wire's type
        1 | 2 => Some(()),                                                      // true and false are in the type
        3 => self.take(1),                                                      // a double in a byte
        4..=6 => self.varint().map(|_| ()),                                     // all integers share one form
        7 => self.take(8),                                                      // a double
        BINARY => {                                                             // its length, then the bytes
          let bytes = u32::try_from(self.varint()?).ok()?;                      // a length over 4 GB cannot be in a header
          self.take(bytes as usize)                                             // fails if the text would pass the end
        }                                                                       // text and binary look the same
        _ => None,                                                              // a nested one: not in these
      }                                                                         // each arm took the whole value or failed
    }                                                                           // the bytes of the value are gone from self
    fn list_size(&mut self, element: u8, min_element_bytes: usize, limit:       // elements left to read; limit: the most we accept
      usize) -> Option<usize> {                                                 // its length
      let header = self.byte()?;                                                // a field's type, and its distance from the last one
      if header & 15 != element { return None; }                                // not a list of what we want
      let count = match header >> 4 {                                           // a short one has its length here
        15 => usize::try_from(self.varint()?).ok()?,                            // longer lists have it behind this byte
        inline => usize::from(inline),                                          // up to 14
      };                                                                        // long and short form agree from here on
      (count <= limit && count <= self.0.len() /                                // bound the collection by the bytes remaining
        min_element_bytes).then_some(count)                                     // a length that the bytes cannot hold is a lie
    }                                                                           // a buffer for that many cannot be too large
    fn location(&mut self) -> Option<PageLocation> {                            // decode a page index entry
      let mut id = 0; let mut fields = [None; 3];                               // offset, size, first row
      loop {                                                                    // offset, size and first row, until STOP
        let kind = self.field(&mut id)?;                                        // the field's type, or STOP
        match (id, kind) {                                                      // ids are the format's, types the wire's
          (_, STOP) => break,                                                   // no field is left in this entry
          (1 | 3, I64) => {                                                     // offset or first row
            if fields[id as usize - 1].replace(self.long()?).is_some() {        // a field twice is damage, not an update
              return None;                                                      // damaged
            }                                                                   // the first and only value was kept
          }                                                                     // their type tells them from the size
          (2, I32) => {                                                         // size
            if fields[1].replace(i64::from(self.number()?)).is_some() {         // same rule for the size
              return None;                                                      // damaged
            }                                                                   // sizes are kept as i64 like the other two
          }                                                                     // the only 32-bit field of the three
          (_, kind) if id > 3 => self.skip_scalar(kind)?,                       // a field that a newer writer added
          _ => return None,                                                     // a wrong type
        }                                                                       // each arm left the input at the next field
      }                                                                         // all fields of the entry are read
      let [Some(offset), Some(size), Some(first_row)] = fields else {           // displacement from the start
        return None };                                                          // one is missing
      Some(PageLocation::new(offset, i32::try_from(size).ok()?, first_row))     // a size over 2 GB is refused
    }                                                                           // the entry is typed, not yet compared with the chunk
  }                                                                             // more methods follow for the page header
  pub(super) fn page_locations(bytes: &[u8], rows: usize) ->                    // read the offset index
    Option<Vec<PageLocation>> {                                                 // result of page_locations
    let mut input = Compact(bytes); let mut locations = None;                   // data to process
    let mut byte_counts = false; let mut id = 0;                                // the second list, which we skip
    loop {                                                                      // the pages and the byte counts, until STOP
      let kind = input.field(&mut id)?;                                         // the index has two lists at most
      match (id, kind) {                                                        // a list twice falls through to None
        (_, STOP) => return if input.0.is_empty() { locations } else {          // bytes after the end are no index
          None },                                                               // damaged, or one is missing
        (1, LIST) if locations.is_none() => {                                   // the pages
          // Three one-byte field headers and values, plus STOP.
          let n = input.list_size(STRUCT, 7, rows)?;                            // an entry takes 7 bytes at least; no more pages than rows
          let mut pages = Vec::with_capacity(n);                                // one allocation: n is known and bounded
          for _ in 0..n { pages.push(input.location()?); }                      // each of them
          locations = Some(pages);                                              // the first list, even if empty
        }                                                                       // a second one would be refused
        (2, LIST) if !byte_counts => {                                          // sizes that we don't use
          // BYTE_ARRAY byte counts have no role in page geometry.
          let n = input.list_size(I64, 1, rows)?;                               // one number per page
          for _ in 0..n { input.long()?; }                                      // each of them
          byte_counts = true;                                                   // seen: another such list is refused
        }                                                                       // the numbers were checked for form only
        (_, kind) if id > 2 => input.skip_scalar(kind)?,                        // not known here, so step over it
        _ => return None,                                                       // no guess about a damaged index
      }                                                                         // input stands at the next field
    }                                                                           // only STOP leaves it
  }                                                                             // the caller compares the pages with the chunk
  #[cfg(any(target_os = "linux", test))]                                        // its caller exists on Linux only
  impl Compact<'_> {                                                            // the parts of a page header
    fn skip_statistics(&mut self) -> Option<()> {                               // min, max and counts do not help to find the values
      let mut id = 0;                                                           // field ids count from 1
      loop {                                                                    // reads past each statistic, until STOP
        let kind = self.field(&mut id)?;                                        // any known field may be missing
        match (id, kind) {                                                      // a wrong type under a known id is damage
          (_, STOP) => return Some(()),                                         // behind the statistics
          (1 | 2 | 5 | 6, BINARY) | (3 | 4, I64) | (7 | 8, 1 | 2) => {          // all that the format has today
            self.skip_scalar(kind)?;                                            // not used here
          }                                                                     // values of any length are stepped over
          (_, kind) if id > 8 => self.skip_scalar(kind)?,                       // a newer field of a plain type
          _ => return None,                                                     // a wrong type
        }                                                                       // on to the next statistic
      }                                                                         // left through STOP or on damage
    }                                                                           // no value was looked at
    fn data_fields<const N: usize>(&mut self, stats_id: i16) -> Option<[        // decode the data header
      i32; N]> {                                                                // the N numbers that every data header has first
      let mut fields = [0; N]; let mut seen = 0usize; let mut stats = false;    // seen: a bit for each field read
      let mut id = 0;                                                           // ids start again inside each structure
      loop {                                                                    // until STOP: the N numbers, then statistics or what is newer
        let kind = self.field(&mut id)?;                                        // its type decides how to read it
        match (id, kind) {                                                      // the N counted fields, then the optional ones
          (_, STOP) => return (seen == (1 << N) - 1).then_some(fields),         // all N must be there
          (_, I32) if id <= N as i16 => {                                       // one of the N numbers
            let i = id as usize - 1;                                            // position in the sequence
            if seen & (1 << i) != 0 { return None; }                            // its bit is set already
            fields[i] = self.number()?;                                         // lengths and enum values are all i32
            seen |= 1 << i;                                                     // a field that comes twice is damage
          }                                                                     // the i-th number is stored
          (_, STRUCT) if id == stats_id && !stats => {                          // the statistics
            self.skip_statistics()?;                                            // step past page statistics
            stats = true;                                                       // a second structure of statistics is refused
          }                                                                     // back in the data header
          (7, 1 | 2) if N == 6 => {},                                           // version 2: is_compressed
          (_, kind) if id > stats_id => self.skip_scalar(kind)?,                // behind the statistics everything is optional
          _ => return None,                                                     // a header we cannot trust
        }                                                                       // numbers so far sit in `fields`
      }                                                                         // STOP checked that none is missing
    }                                                                           // V1 has 4 such numbers, V2 has 6
  }                                                                             // enough to read page headers, not files
  #[cfg(any(target_os = "linux", test))]                                        // its caller exists on Linux only
  pub(super) fn page_header(bytes: &[u8]) -> Option<(Header, &[u8])> {          // the header, and the bytes behind it
    let mut input = Compact(bytes); let mut fields = [None; 3];                 // data to process
    let mut crc = false; let mut data = None; let mut id = 0;                   // which optional parts were met
    loop {                                                                      // until STOP: all that a header can hold
      let kind = input.field(&mut id)?;                                         // fields come in any order of ids that rises
      match (id, kind) {                                                        // only id and type together are safe to read
        (_, STOP) => break,                                                     // the page's body begins here
        (1..=3, I32) => {                                                       // type, size decoded, size on disk
          let slot = &mut fields[id as usize - 1];                              // fields count from 1
          if slot.replace(input.number()?).is_some() { return None; }           // the header names no field twice
        }                                                                       // stored in the order type, decoded, on disk
        (4, I32) if !crc => {                                                   // a checksum
          input.number()?;                                                      // its value does not matter
          crc = true;                                                           // there is one: for the full reader
        }                                                                       // its value was dropped on purpose
        (5, STRUCT) if data.is_none() => {                                      // version 1
          let [values, encoding, def_encoding, _] = input.data_fields(5)?;      // how many rows, and how both parts are coded
          data = Some(Data::V1 {                                                // its values and encodings
            values: usize::try_from(values).ok()?,                              // a negative count is damage
            plain_rle: Encoding::from(encoding) == Encoding::PLAIN              // values plain, as L's lanes are
              && Encoding::from(def_encoding) == Encoding::RLE,                 // levels in runs
          });                                                                   // whether nulls exist shows only in the levels
        }                                                                       // a header has one kind of page
        (8, STRUCT) if data.is_none() => {                                      // version 2
          let [values, nulls, rows, encoding, def_bytes, rep_bytes] =           // the order of the format's fields 1 to 6
            input.data_fields(8)?;                                              // its statistics are field 8, not 5
          data = Some(Data::V2 {                                                // its values and lengths
            values: usize::try_from(values).ok()?,                              // nulls included
            rows: usize::try_from(rows).ok()?, nulls,                           // for a flat column the same as values
            plain: Encoding::from(encoding) == Encoding::PLAIN,                 // no dictionary and no deltas
            def_bytes: usize::try_from(def_bytes).ok()?, rep_bytes,             // so the values start right behind the levels
          });                                                                   // levels and nulls are known without decoding
        }                                                                       // the other version's header would be refused
        (_, kind) if id > 8 => input.skip_scalar(kind)?,                        // the index page's header, or a later field
        _ => return None,                                                       // no field of a header is guessed at
      }                                                                         // the fields may still be incomplete
    }                                                                           // every byte of the header is read
    let [Some(page_type), Some(uncompressed), Some(compressed)] = fields        // all three are needed
      else { return None; };                                                    // one is missing
    let data = data?;                                                           // neither version's header was there
    if !matches!((PageType::from(page_type), &data),                            // the type and the header must agree
      (PageType::DATA_PAGE, Data::V1 { .. }) | (PageType::DATA_PAGE_V2,         // the type is a plain number until here
        Data::V2 { .. })) { return None; }                                      // dictionary and index pages end here
    Some((Header {                                                              // it is whole
      uncompressed: usize::try_from(uncompressed).ok()?,                        // as decoded, levels included
      compressed: usize::try_from(compressed).ok()?, crc, data,                 // as it lies in the file
    }, input.0))                                                                // the first byte of the page's body
  }                                                                             // None never says why: the full reader reports it
  #[cfg(test)]                                                                  // fixtures come from the crate's own writer
  mod tests {                                                                   // cut, changed and valid bytes
    use super::*;                                                               // parent module types
    use parquet::format::{                                                      // the crate's types, to write what we parse
      DataPageHeader, DataPageHeaderV2, OffsetIndex, PageHeader, Statistics,    // one header of each kind, and the index
    };                                                                          // none of them is used outside the tests
    use parquet::thrift::{TCompactOutputProtocol, TSerializable};               // its writer of the compact protocol
    fn wire(value: impl TSerializable) -> Vec<u8> {                             // bytes as they stand in a file
      let mut bytes = Vec::new();                                               // written by the crate
      value.write_to_out_protocol(&mut TCompactOutputProtocol::new(&mut         // compact, as files carry it
        bytes)).unwrap();                                                       // bytes for wire
      bytes                                                                     // a whole header, as a writer would make it
    }                                                                           // a mistake shared by reader and test cannot hide
    #[test]                                                                     // no file needed
    fn reads_v1_and_v2_headers_and_leaves_the_page_body() {                     // reads version 1 and version 2 headers and leaves the page body
      let statistics = Statistics::new(None, None, 0, u32::MAX as i64,          // fields to skip
        Vec::from(1.0f64.to_le_bytes()), Vec::from(2.0f64.to_le_bytes(          // the format stores them as bytes
          )), true, false);                                                     // min and max are exact
      let v1 = DataPageHeader::new(15, Encoding::PLAIN, Encoding::RLE,          // 15 values
        Encoding::RLE, statistics);                                             // no repetition in a flat column, but it is stated
      let mut bytes = wire(PageHeader::new(PageType::DATA_PAGE, 128, 48, None,  // 128 bytes that take 48 in the file
        v1, None, None, None));                                                 // the other kinds of page are absent
      for end in 0..bytes.len() {                                               // every shorter one
        assert!(page_header(&bytes[..end]).is_none());                          // a cut header is refused, never half read
      }                                                                         // no prefix of a header is a header
      bytes.extend([8, 6, 7]);                                                  // so that a test can see where the header ends
      let (header, rest) = page_header(&bytes).unwrap();                        // the whole
      assert_eq!((header.uncompressed, header.compressed, header.crc),          // sizes on disk and in memory are not swapped
        (128, 48, false));                                                      // the sizes given above, no checksum
      assert!(matches!(header.data, Data::V1 { values: 15, plain_rle:           // field order: values, encoding, levels
        true }));                                                               // both encodings
      assert_eq!(rest, &[8, 6, 7]);                                             // not a byte of the body was taken
      let v2 = DataPageHeaderV2::new(15, 0, 15, Encoding::PLAIN, 2, 0,          // the same in version 2
        false, None);                                                           // no statistics
      let bytes = wire(PageHeader::new(PageType::DATA_PAGE_V2, 122, 122, 990,   // 990 stands for a checksum
        None, None, None, v2));                                                 // no other header
      let (header, rest) = page_header(&bytes).unwrap();                        // the whole
      assert!(header.crc && rest.is_empty());                                   // its presence shows, and no body follows
      assert!(matches!(header.data, Data::V2 {                                  // the numbers keep their places
        values: 15, rows: 15, nulls: 0, plain: true, def_bytes: 2, rep_bytes: 0 // flat: no repetition levels
      }));                                                                      // the two level bytes are what the caller checks
    }                                                                           // both versions are told apart
    #[test]                                                                     // a length may lie
    fn checks_binary_extent_before_advancing() {                                // a length may point past the header
      assert!(Compact(&[3, 1, 2]).skip_scalar(BINARY).is_none());               // it says 3 bytes, 2 are there
      let mut valid = Compact(&[2, 1, 2, 3]);                                   // one byte of text, then two to spare
      assert_eq!(valid.skip_scalar(BINARY), Some(()));                          // a true length passes
      assert_eq!(valid.0, &[3]);                                                // wrong: the byte after the text comes next
      assert!(Compact(&[128; 10]).varint().is_none());                          // a number without an end
    }                                                                           // no read went past the slice
    #[test]                                                                     // a list may lie as well
    fn checks_offset_index_collection_extents() {                               // so may the count of a list
      let locations: Vec<_> = (0..24).map(|i| PageLocation::new(4 + 100 *       // 24 pages of 100 bytes
        i, 100, 10 * i)).collect();                                             // and 10 rows each
      let bytes = wire(OffsetIndex::new(locations.clone(), Vec::from([          // written with its second list
        10_i64; 24])));                                                         // sizes that are skipped
      assert_eq!(page_locations(&bytes, 240).unwrap(), locations);              // 240 rows: enough for 24 pages
      assert!(page_locations(&bytes, locations.len() - 1).is_none());           // more pages than rows is refused
      for end in 0..bytes.len() {                                               // every shorter one
        assert!(page_locations(&bytes[..end], 240).is_none());                  // half an index is no index
      }                                                                         // also a cut inside the second list
    }                                                                           // no allocation came from a false count
  }                                                                             // the direct readers rest on these
}                                                                               // its results are claims that the callers check
#[cfg(target_os = "linux")]                                                     // the direct reader for plain pages needs it
fn valid_plain_prefix(                                                          // does the page hold just `rows` values, none null
  prefix: &[u8], rows: usize, lane_bytes: usize, maxdef: i16,) -> bool {        // prefix, number of rows, lane bytes
  let Some((header, prefix)) = compact_thrift::page_header(prefix) else {       // the page is cut, or is no data page
    return false;                                                               // for the sequential reader to judge
  };                                                                            // prefix now holds only the levels
  if header.crc || header.compressed != header.uncompressed                     // has a checksum, or is compressed
    || Some(header.uncompressed) != lane_bytes.checked_add(prefix.len()) {      // or another size
    return false;                                                               // the values must fill the lanes exactly
  }                                                                             // body and lanes have the same size
  match header.data {                                                           // both versions must prove that no row is null
    compact_thrift::Data::V1 { values, plain_rle } => {                         // version 1
      plain_rle && values == rows && valid_plain_levels(prefix, rows, maxdef)   // in V1 only the levels tell
    }                                                                           // V2 has the counts in the header
    compact_thrift::Data::V2 { values, rows: page_rows, nulls, plain,           // V2 states what V1 must show by its levels
      def_bytes, rep_bytes } => {                                               // version 2
      plain && nulls == 0 && rep_bytes == 0 && values == rows &&                // then a page is its values and nothing else
        page_rows == rows && def_bytes == prefix.len()                          // no other row or level byte is unaccounted for
        && if maxdef == 0 { prefix.is_empty() } else { all_valid(prefix, rows) }// accept no levels or one full valid run
    }                                                                           // no level byte was decoded for a required column
  }                                                                             // true: the lanes already hold the right values
}                                                                               // false: whatever was read is overwritten later
/// The pages a direct reader walks: a run's own, or the chunk's verified
/// complete index.  None for a chunk with a dictionary page, with repeats or
/// with more than one level: the sequential reader takes those.
#[cfg(target_os = "linux")]                                                     // the direct readers are Linux only
fn run_pages(file: &SourceFile, cc: &ColumnChunkMetaData, rows: usize, locs:    // the chunk and its rows
  Option<&[PageLocation]>) -> Option<Vec<PageLocation>> {                       // locs: the run, if it is one
  let descr = cc.column_descr();                                                // the column's levels
  if !cfg!(target_endian = "little") || cc.dictionary_page_offset().is_some()   // the bytes must be L's lanes
    || descr.max_rep_level() != 0 || !(0..=1).contains(&descr.max_def_level())  // one flat column
    { return None; }                                                            // for the sequential reader
  match locs {                                                                  // a run or the whole chunk
    Some(l) => (!l.is_empty()).then(|| l.to_vec()),                             // the run as it was planned
    None => complete_pages(file, cc, rows),                                     // the index, when it covers the chunk
  }                                                                             // None in both cases when a page is in doubt
}                                                                               // the caller still checks each page's header
/// Page `i` of `run_pages`: its rows, and the offset and the length in bytes
/// of its lanes in the target.  None when the index does not fit `rows`.
#[cfg(target_os = "linux")]                                                     // as its two callers
fn page_span(l: &[PageLocation], i: usize, rows: usize, width: usize) ->        // width: bytes a lane
  Option<(usize, usize, usize)> {                                               // (rows, offset, bytes)
  let at = |k: usize| l.get(k).map_or(Some(rows), |p|                           // the first row of page k, or the end
    usize::try_from(p.first_row_index - l[0].first_row_index).ok());            // counted from the run's first
  let (first, stop) = (at(i)?, at(i + 1)?);                                     // the page's rows
  if stop > rows { return None; }                                               // it would leave the target
  let n = stop.checked_sub(first)?;                                             // rows must rise
  Some((n, first.checked_mul(width)?, n.checked_mul(width)?))                   // no product may wrap
}                                                                               // the spans of all pages fill the target once
#[cfg(target_os = "linux")]                                                     // preadv
unsafe fn read_plain_column(                                                    // uncompressed pages, straight into L
  file: &SourceFile, cc: &ColumnChunkMetaData, target: *mut u8, width: usize,   // the lanes to fill, width bytes a row
  rows: usize, locs: Option<&[PageLocation]>,) -> Option<usize> {               // a page run, or the chunk
  let maxdef = cc.column_descr().max_def_level();                               // 0, or 1 when nulls are possible
  let locations = run_pages(file, cc, rows, locs)?;                             // None: not for this reader
  let mut prefix = [0; MAX_DIRECT_PAGE_PREFIX];                                 // the header and the levels go here
  for (i, page) in locations.iter().enumerate() {                               // each page may still turn out unfit
    let (lanes, offset, bytes) = page_span(&locations, i, rows, width)?;        // where its values go
    let page_bytes = usize::try_from(page.compressed_page_size).ok()?;          // on disk: the header, the levels and the values
    let header_len = page_bytes.checked_sub(bytes)?;                            // reject an invalid difference
    if header_len == 0 || header_len > prefix.len() {                           // no header, or one too long to take here
      return None;                                                              // the header doesn't fit
    }                                                                           // header and levels fit the buffer
    let header = &mut prefix[..header_len];                                     // as long as the index says, not longer
    // The index proposes the split. The page header and the level
    // stream still prove the exact byte and row counts before use.
    let body = std::slice::from_raw_parts_mut(target.add(offset), bytes);       // only this task writes these rows
    if !read_plain_page(&file.file, page.offset, header, body).ok()?            // the read was short
      || !valid_plain_prefix(header, lanes, bytes, maxdef) { return None; }     // nulls, or another encoding
  }                                                                             // every page has proved itself
  Some(rows)                                                                    // the caller compares it with the rows it asked for
}                                                                               // on None another reader fills the same range again
#[cfg(target_os = "linux")]                                                     // its page reads are pread
unsafe fn read_zstd_plain_column(                                               // expand zstd pages into the column
  file: &SourceFile, cc: &ColumnChunkMetaData, target: *mut u8, width: usize,   // the lanes to fill, width bytes a row
  rows: usize, use_index: &mut bool, locs: Option<&[PageLocation]>,             // a page run, or the chunk
  zs: &Zs,) -> Option<usize> {                                                  // the worker's context
  let maxdef = cc.column_descr().max_def_level();                               // 0, or 1 when nulls are possible
  let locations = run_pages(file, cc, rows, locs)?;                             // None: not for this reader
  let mut zs = zs.0.lock().unwrap_or_else(|error| error.into_inner());          // a worker's panic elsewhere doesn't spoil the context
  let dc = zs.0.get_or_insert_with(zstd::zstd_safe::DCtx::create);              // the worker's context
  let mut first_page = Vec::new();                                              // a page that is decoded beside the lanes
  let mut previous = [0u8; MAX_DIRECT_PAGE_PREFIX];                             // what the levels overwrite
  let mut last_page: Option<(Bytes, usize, usize)> = None;                      // equal pages are copied, not decoded again
  for (i, page) in locations.iter().enumerate() {                               // one after another, for the scratch in front
    let (lanes, offset, lane_bytes) = page_span(&locations, i, rows, width)?;   // where its values go
    let size = usize::try_from(page.compressed_page_size).ok()?;                // on disk, with the header
    let Ok(page) = file.zstd_page_bytes(page.offset as u64, size) else {        // no room for it, or the file ends before
      *use_index = false;                                                       // the list's place or size is wrong
      return None;                                                              // the page headers will lead instead
    };                                                                          // page holds exactly the listed bytes
    let prefix = &page[..page.len().min(MAX_DIRECT_PAGE_PREFIX)];               // the header lies within these bytes
    let Some((header, rest)) = compact_thrift::page_header(prefix) else {       // cut or unknown: the place was wrong
      *use_index = false;                                                       // no page starts where the list says
      return None;                                                              // found again by walking the headers
    };                                                                          // what follows the header is the body
    let input = &page[prefix.len() - rest.len()..];                             // behind the header, over the whole page
    if header.compressed != input.len() {                                       // the header knows best where the page ends
      // The sequential parser follows the page headers when the
      // optional index disagrees with their encoded extents.
      *use_index = false;                                                       // the size in the list is wrong
      return None;                                                              // nothing of this page was used
    }                                                                           // the header confirms the index
    if header.crc { return None; }                                              // a checksum is the sequential reader's
    let compact_thrift::Data::V1 { values, plain_rle } = header.data else {     // V2 keeps its levels apart, so it goes another way
      return None };                                                            // version 2: for the full reader
    if !plain_rle || values != lanes { return None; }                           // nulls, or another encoding
    let decoded = header.uncompressed;                                          // levels and values
    let levels = decoded.checked_sub(lane_bytes)?;                              // fewer bytes than the rows need: not this page
    if levels > previous.len() { return None; }                                 // too long to save
    if let Some((prior, begin, bytes)) = &last_page {                           // the page before
      if *bytes == lane_bytes && prior == &page {                               // the same bytes: the same values
        // The same complete page already passed decompression and
        // level validation. The checked ranges are disjoint.
        debug_assert!(*begin + *bytes <= offset);                               // the earlier page ends before this one starts
        std::ptr::copy_nonoverlapping(target.add(*begin), target.add(           // cheaper than a second decode
          offset), lane_bytes);                                                 // this page's own first row
        continue;                                                               // nothing to decode; the first copy stays the source
      }                                                                         // a page of other bytes is decoded
    }                                                                           // the first page has nothing to compare with
    if offset < levels {                                                        // no room for the levels in front
      first_page.clear();                                                       // zstd writes from its beginning
      first_page.reserve(decoded);                                              // decompress fills no more than the capacity
      if dc.decompress(&mut first_page, input).ok()? != decoded                 // a damaged frame
        || !valid_plain_levels(&first_page[..levels], lanes, maxdef) {          // has nulls
        return None;                                                            // lanes are untouched so far
      }                                                                         // its values are ready to be moved
      std::ptr::copy_nonoverlapping(first_page.as_ptr().add(levels),            // the levels are left behind
        target.add(offset), lane_bytes);                                        // the page's first row
    } else {                                                                    // the levels go over rows that are done
      // Use the end of the preceding page as scratch for this page's
      // levels. It lies inside this task's unpublished range. Restore
      // the bytes even if decompression or level validation fails.
      let output = std::slice::from_raw_parts_mut(target.add(offset -           // starts in rows of an earlier page
        levels), decoded);                                                      // levels in front, the values in their final place
      previous[..levels].copy_from_slice(&output[..levels]);                    // kept while zstd writes over them
      let exact = dc.decompress(output, input).is_ok_and(|n| n == decoded)      // any failure waits until the bytes are back
        && valid_plain_levels(&output[..levels], lanes, maxdef);                // and no nulls
      output[..levels].copy_from_slice(&previous[..levels]);                    // undo: those rows were already right
      if !exact { return None; }                                                // rows before this page are whole again
    }                                                                           // this page's values are checked and in place
    last_page = Some((page, offset, lane_bytes));                               // may be equal to the next
  }                                                                             // every page passed its own checks
  Some(rows)                                                                    // all lanes of this chunk hold their values now
}                                                                               // on None the lanes hold garbage: decode again
/// Decode column chunk `leaf` of row group `g` — or, with `locs`, one
/// run of its pages into the caller’s disjoint decode range.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // its share of a read shows in the profile
#[allow(clippy::too_many_arguments)]                                            // a struct would only rename them
unsafe fn raw_col(src: &Src, file: &Arc<SourceFile>, g: usize, leaf: usize,     // fills rows off..off+rows of one column
  locs: Option<&[PageLocation]>, rt: Raw, lt: i16, col: &Column, off: usize,    // locs: a run of pages; rt: the type in the file; lt: L's
  rows: usize, ws: &mut Ws, who: &str,) -> Result<usize, String> {              // how many rows were read
  let md = src.md.metadata(); let cc = md.row_group(g).column(leaf);            // the footer names the codec, place and counts
  if col.has_native_lanes() {                                                   // lanes of the file's own width can be decoded in place
    #[cfg(not(target_os = "linux"))]                                            // without the direct reads
    let use_index = true;                                                       // as the caller found it
    #[cfg(target_os = "linux")]                                                 // Linux tries two faster ways first
    let use_index = {                                                           // with the direct reads
      let mut use_index = true; let float = matches!(rt, Raw::F32 | Raw::F64);  // false when the index was wrong
      // PLAIN physical Int32 and SDK int lanes have the same bytes.
      // Other integer tags may require a temporal epoch or scale.  A
      // chunk with nulls has no PLAIN prefix to copy: it goes straight
      // to flat_native, not through pages these readers would discard.
      let full = cc.statistics().and_then(|s| s.null_count_opt())               // a writer may leave this out
        .is_none_or(|n| n == 0);                                                // no count: try, the levels will tell
      if full && (float || matches!((rt, lt), (Raw::I32, KI))) {                // types that need no change
        let lane_width = width(lt);                                             // bytes a row
        let first = col.lanes::<u8>().add(off * lane_width);                    // this task's first row, as bytes
        let decoded = match cc.compression() {                                  // by the codec
          Compression::UNCOMPRESSED if float && file.at(cc.byte_range(          // a snapshot in memory gains nothing from preadv
            ).0).is_none() => {                                                 // float pages are often plain; others would fail
            read_plain_column(file, cc, first, lane_width, rows, locs)          // None on nulls or another encoding
          }                                                                     // an uncompressed int chunk goes to flat_native
          Compression::ZSTD(_) => {                                             // pages of zstd
            read_zstd_plain_column(file, cc, first, lane_width,                 // decodes each page where its rows belong
            rows, &mut use_index, locs, &ws.zs)                                 // clears use_index if the page list lies
          }                                                                     // its pages may still turn out to be V2 or coded
          _ => None,                                                            // other codecs
        };                                                                      // None costs at most the pages tried
        if let Some(read) = decoded { return Ok(read); }                        // every row is in place, no patch is due
      }                                                                         // nulls or a changed unit: flat_native does both
      use_index                                                                 // a list that was caught lying is not used again
    };                                                                          // the two systems meet here
    macro_rules! direct {                                                       // one reader for four machine types
      ($pq:ty, $n:ty, $null:expr, $sh:expr, $scale:expr) => {                   // the crate's type, the lane, its null, epoch and scale
        flat_native::<$pq>(                                                     // pages into the lanes, then patch
          file, cc, col.lanes::<$n>().add(off), rows, $null, $sh,               // the lanes from this task's first row
            $scale, use_index, locs, ws, who,)?                                 // the page source, and who names it in errors
      };                                                                        // None: a page that it cannot read
    }                                                                           // its four uses follow
    let decoded = match rt {                                                    // by the type in the file
      Raw::I32 => direct!(PqI32, i32, NI, epoch(lt) as i32, 1),                 // only dates have an epoch here
      Raw::I64(m) => direct!(PqI64, i64, NJ, epoch(lt) / m, m),                 // m: ns per unit, 1 for plain longs
      Raw::I96 => None,                                                         // 12 bytes are no lane: they go through a buffer
      Raw::F32 => direct!(PqF32, f32, NE, 0.0, 1.0),                            // no epoch: patch only spreads nulls
      Raw::F64 => direct!(PqF64, f64, NF, 0.0, 1.0),                            // the same for eight bytes
    };                                                                          // None sends the chunk to the crate's reader
    if let Some(n) = decoded { return Ok(n); }                                  // the caller compares it with the footer
  }                                                                             // what is left has an odd encoding or lanes elsewhere
  // A run: the page reader walks exactly its locations (the dictionary
  // page first when the chunk has one, see `plan`).
  let pr = pages(file, cc, rows, locs.map(<[_]>::to_vec), &ws.zs).ctx(who)?;    // a second reader: the first may have stopped midway
  let cr = get_column_reader(cc.column_descr_ptr(), Box::new(pr));              // reads values and levels
  let maxdef = cc.column_descr().max_def_level();                               // the level of a value that is there
  let defs = &mut ws.defs;                                                      // the worker's levels again, for another batch size
  // Decoded in batches, like the Arrow path and for the same measured
  // reason: a whole row group's definition levels and the spread pass
  // over them would leave L2, while 64K rows stay in it from the
  // decode to the patch that follows it.
  let mut own = Vec::<i64>::new();                                              // the lanes of a batch of INT96
  macro_rules! run {                                                            // the arms below differ in types and shift
    ($pq:ty, $n:ty, $nullv:expr, $sh:expr, $mul:expr) => {                      // the file's value is the lane
      run!($pq, $n, $nullv, $sh, $mul, |v| v) };                                // nothing to make
    ($pq:ty, $n:ty, $nullv:expr, $sh:expr, $mul:expr, |$v:ident| $l:expr)       // the same, by the crate's column reader
      => {{                                                                     // $l makes lanes of the values $v
      let mut rd = <$pq as PqType>::get_column_reader(cr)                       // for the chunk
        .ok_or_else(|| format!("{who}: column reader type"))?;                  // cannot happen: raw_of looked
      let mut done = 0usize;                                                    // rows done
      let mut values = Vec::<<$pq as PqType>::T>::with_capacity(                // a buffer beside the lanes
        BATCH_ROWS.min(rows));                                                  // 64K rows at most
      while done < rows {                                                       // it may stop at a page's end
        let want = BATCH_ROWS.min(rows - done);                                 // rows of this batch
        values.clear();                                                         // the crate appends, so start empty
        defs.clear();                                                           // the levels go with these values only
        let (recs, vals, _) = rd                                                // the rows and the values
          .read_records(want, Some(defs), None, &mut values).ctx(who)?;         // values come packed, without gaps for nulls
        if recs > want || vals > recs || values.len() != vals {                 // patch relies on all three
          return Err(format!("{who}: invalid decoded column length"));          // the crate broke its promise, or the page did
        }                                                                       // so the copies below stay in their buffers
        if maxdef > 0 && vals < recs && defs.len() < recs {                     // nulls without a level each could not be placed
          return Err(format!("{who}: definition levels short"));                // one level per row, or the rows are unknown
        }                                                                       // patch may index defs by row
        let $v = &mut values; let values: &mut Vec<$n> = $l;                    // packed as they came
        values.resize(recs, $nullv);                                            // room for the nulls behind the packed values
        patch(values.as_mut_ptr(), recs, vals, $nullv, $sh, $mul,               // on the small buffer, while it is in cache
           (maxdef > 0).then(|| &defs[..]), maxdef);                            // a column without nulls has no levels
        std::ptr::copy_nonoverlapping(                                          // finished lanes only
          values.as_ptr(), col.lanes::<$n>().add(off + done), recs);            // where this batch's rows belong
        done += recs;                                                           // also counts rows that are null
        if recs == 0 { break; }                                                 // the chunk ends early: do not spin
      }                                                                         // all rows are done, or no page is left
      done                                                                      // the caller checks it against the footer
    }};                                                                         // a block, so its names stay inside
  }                                                                             // expands to four separate loops
  let recs = match rt {                                                         // by the type in the file
    Raw::I32 => { run!(PqI32, i32, NI, epoch(lt) as i32, 1) }                   // 32-bit: ints, dates and clock times
    Raw::I64(m) => { run!(PqI64, i64, NJ, epoch(lt) / m, m) }                   // 64-bit: longs, instants and spans
    Raw::I96 => run!(PqI96, i64, NJ, 0, 1, |v| {                                // no epoch is left for patch
      own.clear(); own.extend(v.iter().map(from_i96)); &mut own }),             // ns since 2000, or the null
    Raw::F32 => run!(PqF32, f32, NE, 0.0, 1.0),                                 // single precision, only nulls to set
    Raw::F64 => run!(PqF64, f64, NF, 0.0, 1.0),                                 // double precision, likewise
  };                                                                            // every arm yields a count of rows
  // One pass over the rows just written: nulls to the L sentinel and,
  // for the two epoch-shifted types, 1970 -> 2000.  `defs` is empty
  // when the column cannot be null, and the shift is zero for every
  // type but KD and KP, so the common column pays one branch.
  Ok(recs)                                                                      // fewer than rows means a short chunk
}                                                                               // epochs, units and nulls are L's from here on
/// The epoch shift of L type `lt` (1970 -> 2000): KD in days, KP in ns.
fn epoch(lt: i16) -> i64 {                                                      // select the L epoch adjustment
  match lt { KD => DAY2000 as i64, KP => NS2000, _ => 0 }                       // the epoch: L counts from 2000
}                                                                               // 0 lets patch skip its pass
/// THE lane transform, of `patch` and of the Arrow path: first the epoch,
/// `sh` in the FILE's unit, then the unit scale, both CHECKED: an instant
/// that L cannot hold is the L null. In this order 2262 to 2292 fit too:
/// their nanoseconds since 1970 have no 64-bit number, since 2000 they do.
pub(crate) fn shift<T: ArrowNativeTypeOp>(w: T, nullv: T, sh: T, mul: T)        // the null stays what L wants it to be
  -> T {                                                                        // the lane, or the null
  let w = if sh.is_zero() {                                                     // no calendar adjustment needed
    w                                                                           // preserve even a floating NaN
  } else if w.is_lt(nullv.add_wrapping(sh)) {                                   // the subtraction would wrap below this
    return nullv;                                                               // null out dates before the safe floor
  } else {                                                                      // the subtraction now fits
    w.sub_wrapping(sh)                                                          // change the time origin
  };                                                                            // the instant is the same, its number is not
  if mul.is_eq(T::ONE) { w } else { w.mul_checked(mul).unwrap_or(nullv) }       // to L's unit, or the null when it does not fit
}                                                                               // one function, so the two paths agree
/// An INT96: the nanoseconds of a day, then its Julian number. In i128 no
/// day can wrap; what L cannot hold is its null, as in `shift`.
fn from_i96(v: &parquet::data_type::Int96) -> i64 {                             // to ns since 2000
  let d = v.data(); let ns = (d[1] as u64) << 32 | d[0] as u64;                 // the low words come first
  let day = d[2] as i32 as i128 - 2_451_545;                                    // 2000-01-01 has this number
  i64::try_from(day * 86_400_000_000_000 + ns as i64 as i128).unwrap_or(NJ)     // 0Np where 64 bits do not reach
}                                                                               // i64::MIN itself is the null as well
/// Spread, unit-scale, null-fill and epoch-shift one decoded column IN
/// PLACE.
///
/// `read_records` writes only the NON-NULL values, packed at the front:
/// the arrow layer is what normally spreads them, and this path has no
/// arrow layer.  So the pass runs BACKWARDS — the last value belongs at
/// the last non-null level, and every source index is at or below its
/// destination — filling nulls as it goes, and applying the epoch shift
/// to the value it just placed.  `vals == n` means nothing was null and
/// nothing has to move.
///
/// `mul` is the unit scale (1 = none): the multiply must be CHECKED and
/// must answer the L null on overflow, because that is exactly what the
/// Arrow path's `cast(safe = true)` does — it nulls a value whose ns
/// form leaves i64 — and the two paths have to agree byte for byte.
///
/// The floor test appears only where a shift exists.  It must not be
/// applied to a float column: `ArrowNativeTypeOp`'s comparisons are
/// TOTAL, so every finite value is "less than" a NaN null and a plain
/// `is_lt(nullv)` would blank the whole column.
#[allow(clippy::too_many_arguments)]                                            // five facts of the type and three of the page
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // the cost of nulls and epochs, apart from decoding
unsafe fn patch<T: ArrowNativeTypeOp>(d: *mut T, n: usize, vals: usize,         // restore null slots and adjust the epoch
  nullv: T, sh: T, mul: T, defs: Option<&[i16]>, maxdef: i16,) {                // L null, epoch shift, scale factor
  let one = mul.is_eq(T::ONE); let shift = |w: T| shift(w, nullv, sh, mul);     // reuse the unit and epoch conversion per lane
  match defs {                                                                  // nulls or none
    Some(dl) if vals < n && dl.len() >= n => {                                  // the values lie at the front
      let mut vp = vals;                                                        // from the last value back
      for i in (0..n).rev() {                                                   // work backwards to preserve unread input
        *d.add(i) = if dl[i] == maxdef {                                        // only present rows consume packed input
          vp -= 1;                                                              // consume one packed value from the back
          shift(*d.add(vp))                                                     // the last one of the page
        } else {                                                                // a value for each row
          nullv                                                                 // its gap takes nothing from the packed front
        };                                                                      // vp <= i holds, so no value is lost
      }                                                                         // vp is 0 if the levels agree with vals
    }                                                                           // the front has been read and overwritten
    _ if !sh.is_zero() || !one => {                                             // a new epoch or unit
      for v in std::slice::from_raw_parts_mut(d, n) { *v = shift(*v); }         // every lane
    }                                                                           // the values were in their rows already
    _ => {}                                                                     // same bits in file and L: leave them
  }                                                                             // each row has its value or null
}                                                                               // plan and facts use shift alone, so they agree
// ── Symbol columns as (dictionary; codes) ───────────────────────────
/// A symbol column the caller asked for as a PAIR: the union of every
/// row group's dictionary, and one index per row into it.
///
/// Why it exists: a dictionary-encoded Parquet column already IS
/// (dictionary; codes).  Handing L 100M interned POINTERS spends 8
/// bytes and a gather per row, and the storage layer then rebuilds the
/// domain it was just given.  The pair keeps the shape the file had.
pub struct Codes {                                                              // one numbering for all row groups
  /// Union dictionary, interned host symbols, FIRST-SEEN order: row
  /// groups in window order, each dictionary in its own order.  An
  /// unused entry stays (Parquet dictionaries may carry
  /// unused entries and this never scans the codes to find out).
  /// Each entry is a slice of its dictionary page: the pages own the
  /// bytes once, `d` and `ix` hold refcounted views.
  d: Vec<Bytes>,                                                                // the names by id
  /// Union value bytes → id, for turning a row group's own
  /// dictionary into a lookup table at decode time.
  ix: FxMap<Bytes, u32>,                                                        // the ids by name, for the decoder
  /// The id of the empty symbol, which is what BOTH a Parquet null
  /// and an empty string read as.
  empty: u32,                                                                   // set even if no row needs it
  /// L type of the codes vector: KG (<=256 entries), KH (<=32768) or
  /// KI.  The bound is what L can INDEX with, not what the bits hold:
  /// `D[C]` has to stay a legal expression, so KH stops at its
  /// positive range.
  lt: i16,                                                                      // the codes' lane, by the count of names
}                                                                               // shared by all workers, read only
impl Codes {                                                                    // how wide the numbers are
  /// The narrowest L type that can index `n` entries.
  fn width(n: usize) -> i16 {                                                   // find the lane size
    match n {                                                                   // by the count of names
      0..=256 => KG,                                                            // a byte is unsigned as an index
      257..=32768 => KH,                                                        // L has no unsigned short
      _ => KI,                                                                  // 31 bits: more names than a file can hold
    }                                                                           // the bounds are those of indexing in L
  }                                                                             // it only grows with n
}                                                                               // the rest is built in codes_plan
/// One row group of a read window: (file, row group in that file, the
/// result row its rows start at, how many rows).  Laid out before a
/// page is touched, which is what lets the workers write into shared
/// vectors with no synchronization at all.
type Rg = (usize, usize, usize, usize);                                         // file, group in the file, first row, rows
/// Every row group of `rgs` carries a dictionary page for column `c`.
fn all_dict(set: &Set, rgs: &[Rg], c: usize) -> bool {                          // one plain chunk rules the pair out
  rgs.iter().all(|&(f, g, _, _)| set.srcs[f].chunk_dict(g, c))                  // in every row group
}                                                                               // from the footer alone, no read
/// One dictionary page: a hash of its entry SET, the page bytes, and a
/// span per entry into them.  One allocation for the page instead of
/// one per entry, and the hash is taken HERE, in the parallel phase, so
/// the serial merge that follows skips a repeat with one u64 compare.
///
/// The hash is over the set, not the bytes: row groups of one file
/// carry the same values in a DIFFERENT order often enough that a
/// byte-wise key deduplicates nothing (measured — it cost 2.5 ms of a
/// 19 ms read).  A collision would merge nothing and leave a value out
/// of the union, which the decode then notices and answers by reading
/// the column as plain symbols; it cannot produce a wrong code.
type DictBuf = (u64, Bytes, Vec<(u32, u32)>);                                   // hash, the page, (offset, length) of each name
/// The entries of one column chunk's dictionary page.  Only the PAGE is
/// read — no data page, no values — so this costs one small read per
/// row group, which is what lets the union be known before a single
/// code is written.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // the serial cost before any row is decoded
fn dict_page(src: &Src, file: &Arc<SourceFile>, g: usize, c: usize, who: &str,  // the first page of the chunk, unpacked
) -> Result<DictBuf, String> {                                                  // or why it cannot be read
  let md = src.md.metadata(); let rg = md.row_group(g);                         // rows, and where the chunk lies
  let empty = || (0, Bytes::new(), Vec::new());                                 // no names: the caller gives up
  // `chunk` resolves the ROOT index `c` to this file's leaf; a column
  // that has no single leaf simply has no pair path.
  let Some(cc) = src.chunk(g, c) else { return Ok(empty()); };                  // a nested column or one that the file lacks
  let mut pr = pages(file, cc, rg.num_rows() as usize, None, &Zs::default())    // its own context: this wave has no Ws
    .ctx(who)?;                                                                 // opened at the dictionary
  let Some(p) = pr.get_next_page().ctx(who)? else { return Ok(empty()); };      // the chunk holds no page at all
  let Page::DictionaryPage { buf, num_values, .. } = p else {                   // a chunk that has none
    return Ok(empty());                                                         // no dictionary after all
  };                                                                            // a data page came first
  // A byte-array dictionary page is PLAIN: each entry is a 4-byte
  // little-endian length followed by its bytes.  The entries stay in
  // the page BUFFER and come back as spans — a dictionary of 2000
  // values across 100 row groups would otherwise be 200_000 little
  // allocations to make and, worse, to drop.
  let mut out = Vec::with_capacity((num_values as usize).min(buf.len() / 4));   // a false count cannot reserve more than the page
  let mut i = 0usize;                                                           // where we are in the page
  for _ in 0..num_values {                                                      // a length and the bytes
    let n = buf.get(i..i + 4)                                                   // the next name's length
      .map(|b| u32::from_le_bytes(b.try_into().unwrap()) as usize)              // where the name ends decides about the next
      .filter(|n| i + 4 + n <= buf.len()).ok_or_else(|| {                       // the name must end inside the page
        format!("{who}: {}: short dictionary", src.path)                        // names the damaged file
      })?;                                                                      // a cut page, or a count too high
    out.push(((i + 4) as u32, n as u32));                                       // a name
    i += 4 + n;                                                                 // behind the length and the name
  }                                                                             // bytes left over are ignored
  let h = out.iter().fold(fxh(&(out.len() as u64).to_le_bytes()), |h, &(o, n)| {// the count tells sets of one hash sum apart
      h ^ fxh(&buf[o as usize..(o + n) as usize])                               // xor: the order of names does not matter
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)                                    // spreads short names over all 64 bits
    },);                                                                        // 0 names were answered above, or give no spans
  Ok((h, buf, out))                                                             // offsets stay valid: buf goes along
}                                                                               // no data page was read
/// Build the union dictionary for column `c` over the window, or None
/// when the column cannot take the pair path.  The dictionary PAGES are
/// read in parallel; the union is merged in row-group ORDER, which is
/// what makes "first seen" a definition rather than a race.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // the merge runs on one thread
fn codes_plan(                                                                  // None: names, not numbers
  set: &Set, rgs: &[Rg], c: usize, proofs: &[Result<ChunkDiscovery, String>],   // proofs: a dictionary for each of rgs
  cap: usize,) -> Result<Option<Codes>, String> {                               // most entries worth a union
  let mut d: Vec<Bytes> = Vec::new();                                           // the names, first seen first
  let mut ix: FxMap<Bytes, u32> = FxMap::default(); let mut nulls = false;      // id by name; whether a null can occur
  let mut seen: HashSet<u64> = HashSet::new();                                  // hashes of whole dictionaries
  for (i, proof) in proofs.iter().enumerate() {                                 // in row order: ids are given first come
    let proof = proof.as_ref().map_err(String::clone)?;                         // the first error
    let ChunkDiscovery::Codes((h, buf, spans)) = proof else {                   // the request had the other kind
      unreachable!("affine proof for a dictionary job");                        // our own mistake: the jobs are planned by kind
    };                                                                          // h: its hash, spans: where its names lie
    if spans.is_empty() {                                                       // there is no dictionary
      return Ok(None);                                                          // not the dictionary shape
    }                                                                           // every group so far has names to add
    // Row groups of one file carry the same SET of values far more
    // often than not, and a set already in the union contributes
    // nothing: the hash was taken with the page, in PARALLEL, so a
    // repeat costs one compare here.  Hashing the entries in this
    // loop instead was 200_000 hashes on the serial path — 2.3 ms
    // of a 19 ms read, and the whole gap to the plain path.
    if seen.insert(*h) {                                                        // false: an equal set was merged before
      for &(o, n) in spans {                                                    // name by name
        let r = o as usize..(o + n) as usize;                                   // its bytes in the page
        if !ix.contains_key(&buf[r.clone()]) {                                  // probe the bytes; slice a new one
          if d.len() >= cap { return Ok(None); }                                // past the cap: by name
          let v = buf.slice(r);                                                 // a view: the page keeps the bytes
          ix.insert(v.clone(), d.len() as u32);                                 // ids count up from 0
          d.push(v);                                                            // a new one
        }                                                                       // a name of an earlier group keeps its id
      }                                                                         // the union covers this group
    }                                                                           // equal sets add nothing
    let (f, g, _, _) = rgs[i];                                                  // the group's place
    // Statistics are the only cheap answer to "does this chunk hold
    // nulls"; without them, assume it might.
    nulls |= set.srcs[f].chunk(g, c).is_none_or(|cc| {                          // nulls need the empty name
      cc.statistics().is_none_or(|s| s.null_count_opt().is_none_or(|k| k > 0))  // not told counts as yes
    });                                                                         // one group is enough
  }                                                                             // d holds every name of the window
  let empty = match ix.get(&b""[..]) {                                          // the number of the empty name
    Some(&i) => i,                                                              // it is there already
    None => {                                                                   // it isn't
      // The empty symbol is what a null reads as, so the union
      // needs it once the window can produce one.
      let id = d.len() as u32;                                                  // the next free id
      if nulls {                                                                // without nulls nothing will look it up
        d.push(Bytes::new());                                                   // at the end
        ix.insert(Bytes::new(), id);                                            // null rows find it under this name
      }                                                                         // else the id lies one past the names
      id                                                                        // used only where a row is null
    }                                                                           // no name of the file changed its id
  };                                                                            // fixed before any row is written
  let lt = Codes::width(d.len().max(empty as usize + 1));                       // lanes must hold it even if it is unused
  Ok(Some(Codes { d, ix, empty, lt }))                                          // the workers share it by reference
}                                                                               // None gives plain symbols, never an error
#[derive(Clone, Copy)]                                                          // only a position: p of the selection
enum Discover { Codes(usize), Affine(usize), }                                  // the two shortcuts, each by a result position
enum ChunkDiscovery { Codes(DictBuf), Affine(Option<Affine>), }                 // a dictionary page, or a chunk's progression
/// Inspect all dictionary and affine candidates in one scheduler wave.
/// Results stay in column and row-group order for first-seen domain IDs
/// and the cross-group continuity check.
fn discover_chunks(                                                             // one wave for all columns costs one wait
  ctx: &l::Ctx, set: &Set, files: &SourceFiles<'_>, sel: &Sel, rgs: &[Rg],      // the row groups are those of the window
  requests: &[Discover], who: &str,                                             // one per candidate column
) -> Result<Vec<Result<ChunkDiscovery, String>>, String> {                      // one answer for each request and group
  let count = requests.len().checked_mul(rgs.len()).ok_or(                      // a product that cannot overflow
    "pq_read: too many row groups")?;                                           // nobody has that many
  crate::pool::par_map(ctx, count, (count as u64).saturating_mul(FLOOR), |i| {  // each is a small read, so priced at the floor
    let (f, g, _, rows) = rgs[i % rgs.len()]; let src = &set.srcs[f];           // one group of one request
    let file = files.get(f, who)?;                                              // the open file
    let t = crate::probe::start();                                              // the look at one chunk begins
    let got = match requests[i / rgs.len()] {                                   // what is asked
      Discover::Codes(p) => dict_page(src, &file, g, sel.out[p], who)           // only the dictionary page is read
        .map(ChunkDiscovery::Codes),                                            // its dictionary
      Discover::Affine(p) => affine_chunk(src, &file, g, sel.out[p],            // stops at the first page that fails
        rows, who).map(ChunkDiscovery::Affine),                                 // its progression
    };                                                                          // each answer keeps its column's kind
    if let (Some(t), Ok(ChunkDiscovery::Affine(Some(_))), Discover::Affine(p)) =// the whole chunk was read, and is a range
      (t, &got, requests[i / rgs.len()]) {                                      // no task will read it, so a tracer hears of it here
      told(t.elapsed(), set, (f, g, rows), &[sel.out[p]], None); }              // a look at a dictionary is no column's read
    file.same(&src.path, &src.id, who).and(got)                                 // a range is never read again
  }).ctx(who)                                                                   // the first error of a worker
}                                                                               // a failed chunk is an answer too, see its users
/// Fill one batch of a symbol column as CODES.  The row group's own
/// dictionary is turned into a lookup table ONCE per dictionary (the
/// same Arc every batch of a row group shares), and the per-row work is
/// one table lookup and one narrow store — no string is touched, and
/// no pointer is written.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // one lookup and one store a row
unsafe fn fill_codes<T: ArrowDictionaryKeyType>(a: &DictionaryArray<T>,         // T is the key type of the file's dictionary
  cd: &Codes, col: &Column, off: usize, sy: &mut SymCache, give: &AtomicBool,   // give: set when the column must be read as names
) -> Result<(), String> {                                                       // done, or give is set
  let lut = match sy.lut(a.values(), cd)? {                                     // the batch's ids as ours
    Some(l) => l,                                                               // every name is known
    None => {                                                                   // one is not
      // A page fell back to PLAIN and brought a value the union
      // never saw: this column cannot be a pair, and the caller
      // re-reads it as symbols.
      give.store(true, Relaxed);                                                // other workers stop, the column is read again
      return Ok(());                                                            // no error: names are a full answer
    }                                                                           // no row was written with a wrong id
  };                                                                            // lut[key] is the union's id
  let keys = a.keys(); let e = cd.empty;                                        // e stands for null rows
  macro_rules! store {                                                          // written out for the three lane widths
    ($n:ty, $v:expr) => {{                                                      // the lane, how it is stored
      let d = $v.add(off);                                                      // the batch's first row
      for (i, k) in keys.values().iter().enumerate() {                          // what a null's key holds does not matter
        *d.add(i) = *lut.get(k.as_usize()).unwrap_or(&e) as $n;                 // a key past the names can only sit under a null
      }                                                                         // null rows hold any id until the next line
      if let Some(nb) = keys.nulls() { each_null(nb, |i| *d.add(i) = e as $n); }// a null is the empty name
    }};                                                                         // the ids fit: Codes::width chose the lane
  }                                                                             // three uses below, one per width
  match cd.lt {                                                                 // by the width
    KG => store!(u8, v_g(col)),                                                 // a byte each
    KH => store!(i16, v_h(col)),                                                // two bytes each
    _ => store!(i32, v_i(col)),                                                 // KI, the widest
  }                                                                             // the pointer type matches the vector that L made
  Ok(())                                                                        // fill_codes succeeded
}                                                                               // dictionary of the file and union never mix
/// Dispatch a batch of a symbol column to `fill_codes` on whatever
/// integer width the file chose for its dictionary keys.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // includes the choice of the key width
unsafe fn sym_codes(arr: &ArrayRef, cd: &Codes, col: &Column, off: usize,       // finds the array type for the batch's keys
  sy: &mut SymCache, give: &AtomicBool,) -> Result<(), String> {                // give: this column has to be read as names
  // One arm per key width `ArrowDictionaryKeyType` covers.  A width
  // outside the table is NOT an error: this module's contract is that
  // a column which cannot take the pair path is read as plain symbols
  // instead, which is the same answer a PLAIN chunk gets below.
  macro_rules! keyed {                                                          // one arm for each key type listed below
    ($k:expr; $($d:ident $t:ty),*) => {                                         // the keys' types
      match $k {                                                                // each has its own array
        $(DataType::$d => {                                                     // each name makes one arm
          fill_codes(as_dict::<$t>(arr)?, cd, col, off, sy, give)               // the array is typed, so no key is converted
        })*                                                                     // the same for all of them
        _ => {                                                                  // a key type that the format may add
          give.store(true, Relaxed);                                            // names instead of codes
          Ok(())                                                                // done by asking for the other way
        }                                                                       // no arm fails for its key type alone
      }                                                                         // one of the listed arms, as a rule
    };                                                                          // its value is that arm's result
  }                                                                             // the list of types follows once
  match arr.data_type() {                                                       // a dictionary, or not
    DataType::Dictionary(k, _) => keyed!(**k;                                   // **k: the key type behind a Box
      Int8 Int8Type, Int16 Int16Type, Int32 Int32Type,                          // meta.rs asks for Int32 keys
      Int64 Int64Type, UInt8 UInt8Type, UInt16 UInt16Type,                      // the others cost only their code
      UInt32 UInt32Type, UInt64 UInt64Type),                                    // the last of Arrow's eight
    // The hint was refused (a PLAIN chunk): no pair for this column.
    _ => {                                                                      // the reader answered with plain strings
      give.store(true, Relaxed);                                                // its rows are names, which codes cannot hold
      Ok(())                                                                    // the caller sees give, not an error
    }                                                                           // dictionaries never come here
  }                                                                             // give or rows, one of them is set
}                                                                               // the batch itself is never changed
/// Borrow a batch column as a dictionary array of key type `T`.
fn as_dict<T: ArrowDictionaryKeyType>(arr: &ArrayRef,                           // a view of the batch's own array
) -> Result<&DictionaryArray<T>, String> {                                      // the caller looked at the type
  arr.as_any().downcast_ref::<DictionaryArray<T>>()                             // the array itself
    .ok_or_else(|| "pq_read: dictionary layout".into())                         // a key type that the caller did not match
}                                                                               // the borrow ends with the batch
// ── Projection ──────────────────────────────────────────────────────
/// A resolved column projection: which file columns to decode, which L
/// types they land in, and where each RESULT column finds its source
/// inside a projected Arrow batch.
pub struct Sel {                                                                // what is asked for
  /// Result position → column index in the file schema.
  pub out: Vec<usize>,                                                          // repeats are refused in select
  /// Result position → L vector type.
  pub lts: Vec<i16>,                                                            // also for columns that go through raw
  /// The selection as the FILE orders it: sorted, unique, file column
  /// indices.  A projected batch holds exactly these, in this order.
  uniq: Vec<usize>,                                                             // what ProjectionMask can express
  /// Result position → Some(width) when the column decodes straight
  /// into L, None when it goes through Arrow.  Decided once, and only
  /// when EVERY file of the set agrees.
  raw: Vec<Option<Raw>>,                                                        // one answer for all files, or None
}                                                                               // fixed for the read, shared by all workers
/// One column PART of a row group: the result positions it fills, where
/// each of them sits in ITS OWN projected batch, and the projection
/// that reads exactly those columns.  A whole read is one part; a
/// window too small to fill the machine is split into several, so the
/// columns of a single row group decode in parallel (`split`).
struct Part {                                                                   // columns that one task reads
  /// Result positions this part decodes STRAIGHT into L.
  raw: Vec<usize>,                                                              // at most one, see split
  /// Result positions this part decodes through an Arrow batch.
  outs: Vec<usize>,                                                             // empty in a raw part
  /// Batch column index of each of `outs` within this part's batch.
  bat: Vec<usize>,                                                              // the reader orders columns by file
  /// Per FILE, because leaf numbering is a property of that file's
  /// parquet schema — two files may agree on every L column and
  /// still differ in the leaves of an unprojected nested one.
  masks: Vec<ProjectionMask>,                                                   // none in a raw part, which names its leaf
}                                                                               // a task is one of these over some rows
/// Cut `sel` into parts.  A part is EITHER a set of Arrow columns (one
/// reader, one projection) OR a single zero-copy column, never both:
/// they read the same row group through different readers, so sharing a
/// task would make one wait for the other and walk the row group twice.
/// The Arrow columns are split `k` ways, which is what fills L's pool
/// when a window has too few row groups of its own.
fn split(set: &Set, sel: &Sel, k: usize) -> Vec<Part> {                         // k: how many tasks the pool could use
  let mask = |want: &[usize]| {                                                 // the leaves of these columns
    set.srcs.iter().map(|s| {                                                   // for each file
        ProjectionMask::roots(s.md.parquet_schema(), want.iter().copied(),)     // roots, so a nested column counts as one
      }).collect::<Vec<_>>()                                                    // indexed by the file's number
  };                                                                            // only Arrow parts call it
  let mut parts: Vec<Part> = (0..sel.out.len())                                 // the raw columns first, one part each
    .filter(|&p| sel.raw[p].is_some()).map(|p| Part {                           // a raw column has a reader of its own
      raw: vec![p], outs: Vec::new(), bat: Vec::new(), masks: Vec::new(),       // no batch, so neither positions nor masks
    }).collect();                                                               // one for each file
  let arw: Vec<usize> = (0..sel.out.len()).filter(|&p| sel.raw[p].is_none())    // the rest shares readers
    .collect();                                                                 // as positions
  let n = arw.len();                                                            // columns that need Arrow
  if n == 0 { return parts; }                                                   // every column was raw
  let k = k.max(n.div_ceil(NEST)).clamp(1, n);                                  // a part fits one fill group
  for j in 0..k {                                                               // k equal shares
    // Contiguous in FILE order, so each part's projection is the
    // slice of the batch its columns land in.
    let outs: Vec<usize> = arw[j * n / k..(j + 1) * n / k].to_vec();            // the shares differ by one column at most
    if outs.is_empty() { continue; }                                            // more shares than columns
    let want: Vec<usize> = outs.iter().map(|&p| sel.out[p]).collect();          // the columns in the file
    let mut srt = want.clone();                                                 // the reader gives them in file order
    srt.sort_unstable();                                                        // a mask takes any order, the batch has only this
    let bat = want.iter().map(|c| srt.binary_search(c).unwrap()).collect();     // so each has to be found again
    parts.push(Part { raw: Vec::new(), outs, bat, masks: mask(&srt), });        // for Arrow
  }                                                                             // every Arrow column sits in one part
  parts                                                                         // raw parts first, then Arrow's
}                                                                               // no two parts write the same column
/// Resolve `want` (None = every column, in file order) against `set`.
pub fn select(set: &Set, want: Option<&[String]>, wide: bool, who: &str,        // wide: read UINT_64 as text, digit for digit
) -> Result<Sel, String> {                                                      // what will be read, and as what
  let out: Vec<usize> = match want {                                            // the columns that were asked for
    None => (0..set.names.len()).collect(),                                     // all
    Some(w) => w.iter().map(|n| {                                               // by name
        set.names.iter().position(|x| x == n)                                   // the names of the set are unique
          .ok_or_else(|| format!("{who}: no column {n}"))                       // not in the footer
      }).collect::<Result<_, _>>()?,                                            // the first unknown name ends it
  };                                                                            // positions, in the order of the request
  let mut lts = Vec::with_capacity(out.len());                                  // one type for each result column
  for &c in &out {                                                              // column by column
    // Only a PROJECTED column has to have an L type: reading two
    // clean columns out of a file that also holds a list column is
    // exactly what projection is for.
    let mut ty = set.lts[c].clone()?;                                           // or why it has no type
    if wide && ty == KJ {                                                       // the option looks at 64 bits only
      let unsigned = |source: &Src| source.md.schema().field(c).data_type(      // the L type alone no longer tells UINT_64
        ) == &DataType::UInt64;                                                 // the file's type, before widening
      if set.srcs.iter().any(unsigned) {                                        // one file with it decides for the column
        if !set.srcs.iter().all(unsigned) {                                     // the same column cannot be long here and text there
          return Err(format!(                                                   // one file has other digits
            "{who}: wide column {} mixes UInt64 with another type",             // which column
            set.names[c]));                                                     // by name, as the caller asked for it
        }                                                                       // all files hold unsigned longs
        ty = KS;                                                                // digits as text
      }                                                                         // a signed column stays long under the option
    }                                                                           // without it a value past 2^63-1 is an error
    lts.push(ty);                                                               // its type in L
  }                                                                             // no column without a type gets further
  let mut uniq = out.clone();                                                   // to look for repeats
  uniq.sort_unstable();                                                         // repeats now stand side by side
  uniq.dedup();                                                                 // the length now tells if there were any
  if uniq.len() != out.len() {                                                  // a name was asked for twice
    // Two result columns of the same name would build a table whose
    // key dict has a duplicate key — refuse rather than hand the
    // host an object whose lookups answer only the first one.
    return Err(format!("{who}: duplicate column"));                             // a table of L names a column once
  }                                                                             // uniq is also the order of a batch
  let raw: Vec<Option<Raw>> = out.iter().map(|&c| {                             // those that decode straight into the lanes
      set.srcs.iter().map(|s| raw_in(s, c)).reduce(|r, ri| match (r, ri) {      // what all files have in common
        (Some(Raw::I64(_) | Raw::I96), Some(Raw::I64(_) | Raw::I96))            // instants or spans, in two units
          if r != ri => Some(Raw::I96),                                         // no lane as it lies; each task asks its own file
        _ => if r == ri { r } else { None },                                    // one that differs sends all to Arrow
      }).flatten()                                                              // None for a set without files
    }).collect();                                                               // one a column
  Ok(Sel { out, lts, uniq, raw })                                               // nothing was read but the footers
}                                                                               // every later step works with positions in out
// ── Decode pool ─────────────────────────────────────────────────────
/// One unit of decode work: the columns of part `p` of row group `g` of
/// file `f`, whose `rows` rows land at row `off` of every result column
/// the part owns.  Destinations are byte-disjoint across tasks — a
/// different row range, a different column, or both — which is what
/// lets the workers write into shared vectors with no synchronization.
/// A raw part's task may be a RUN of the chunk's pages (`locs`, from its
/// OffsetIndex): its rows are that run's, at the run's own offset.
struct Task {                                                                   // one unit of work
  f: usize, g: usize, off: usize, rows: usize, p: usize,                        // file, group, first result row, rows, part
  locs: Option<Vec<PageLocation>>, cyc: u64,                                    // a run of pages; the price in cycles
}                                                                               // tasks never share a row of a column
/// Estimated decode cycles per output byte set the wave size. For 100M
/// longs in one row group on one thread, zstd took 77% of 989 ms at 3.8 GHz over
/// 800 MB = 3.6; none 182 ms = 0.9.  snappy 1.2 is the 96-row-group
/// difference against none.  Whole cycles (rounded): only the wave width
/// rides on them.  lz4, gzip and brotli are PLACEHOLDERS until a window
/// measures them; Arrow parts get a flat 4 (their per-row work varies by
/// type).
pub(crate) fn price(c: Compression) -> u64 {                                    // cycles per output byte, by codec
  match c {                                                                     // cycles a byte, measured
    Compression::ZSTD(_) => 4,                                                  // the slowest
    Compression::UNCOMPRESSED                                                   // a copy, and still one unit so that tasks stay large
    | Compression::SNAPPY                                                       // the fast ones
    | Compression::LZ4                                                          // with the old framing
    | Compression::LZ4_RAW => 1,                                                // and the new
    _ => 6,                                                                     // gzip and brotli: a guess, see above
  }                                                                             // only the cut of the tasks depends on it
}                                                                               // a wrong price costs time, never a wrong answer
/// Budget 32 times the estimated 32,768 cycles per work claim to
/// keep scheduling overhead near 3%. Setting up a page and column reader took
/// ~10 µs ≈ 38K cycles, so a task at the floor spends ≤ 3.6% on setup; a
/// 1 MiB zstd page of longs is ~7× the floor (one page = one task), a
/// `none` page ~1× (two pages = one task).
const FLOOR: u64 = 32 * 32_768;                                                 // cycles: 32 claims' worth, see above
/// Columns one nest of SDK fills lends at once (a fill lends its vector
/// only inside its callback): a read decodes in groups of at most this.
const NEST: usize = 32;                                                         // columns that are filled at once
/// Read and validate the optional offset index for one column chunk.
/// A missing or unusable index leaves the chunk to the sequential reader.
fn pages_of(file: &SourceFile, cc: &ColumnChunkMetaData, rows: usize) ->        // an I/O or format fault here is no error
  Option<Vec<PageLocation>> {                                                   // None: no index, or one that cannot be trusted
  // An optional index larger than this can be skipped and its data read
  // sequentially. Footer sizes alone do not justify allocating one.
  const MAX_PAGE_INDEX_BYTES: usize = 16 << 20;                                 // larger ones are not worth it
  let offset = u64::try_from(cc.offset_index_offset()?).ok()?;                  // the footer has none, or a negative place
  let bytes = usize::try_from(cc.offset_index_length()?).ok()?;                 // its length in the file
  if bytes > MAX_PAGE_INDEX_BYTES { return None; }                              // far more than any real one
  let input = file.get_bytes(offset, bytes).ok()?;                              // one read, or a view of the snapshot
  let pl = compact_thrift::page_locations(&input, rows)?;                       // its form is right, or None
  let (s, n) = cc.byte_range();                                                 // the extent that its pages must fill
  sane(&pl, cc.data_page_offset(), cc.dictionary_page_offset(), s, n,           // the footer knows where the data starts
    rows).then_some(pl)                                                         // only one that fits the chunk
}                                                                               // what the pages hold is checked as they are read
/// An OffsetIndex is used only if: its pages lie inside the chunk
/// [s, s+n), the first at the data offset (after the dictionary page,
/// which starts the chunk, when there is one), in order, never
/// overlapping, none empty, and their rows rise strictly from 0 and stay
/// below the row group's.  An index that passes this and still lies
/// about rows fails the per-run row count.
fn sane(pl: &[PageLocation], data: i64, dict: Option<i64>, s: u64, n: u64,      // a forged index must not send a task elsewhere
  rows: usize,) -> bool {                                                       // the row group's, by the footer
  let Some(end) = s.checked_add(n).and_then(|end| i64::try_from(end).ok(        // where the chunk ends
    )) else { return false; };                                                  // past any file
  let ok = |p: &PageLocation, end: i64| {                                       // one page
    p.offset >= 0 && p.compressed_page_size > 0                                 // a negative size would read backwards
      && p.offset.checked_add(i64::from(                                        // it ends before the next begins
        p.compressed_page_size)).is_some_and(|stop| stop <= end)                // checked_add: a sum past i64 fails too
  };                                                                            // `end` is the next page, or the chunk's
  pl.first().is_some_and(|a| {                                                  // an index without pages proves nothing
    a.offset == data && a.first_row_index == 0                                  // the first page begins the data
      && dict.map_or(a.offset as u64 == s, |d| d as u64 == s && a.offset > d)   // and a dictionary comes before it
  }) && pl.windows(2).all(|w| {                                                 // each page against the one behind it
    ok(&w[0], w[1].offset) && w[0].first_row_index < w[1].first_row_index       // pages and rows rise
  }) && pl.last().is_some_and(|z| {                                             // the last one has only the chunk's end
    ok(z, end) && (z.first_row_index as usize) < rows                           // the last page ends in the chunk
  })                                                                            // page_span may subtract these without a check
}                                                                               // false leaves the chunk to the sequential reader
#[cfg(test)]                                                                    // sane is pure: no file is made
mod forged {                                                                    // indexes that a damaged or hostile file could hold
  use super::{sane, PageLocation};                                              // the check, and the entries it takes
  #[test]                                                                       // one table of cases, one rule broken in each
  fn index() {                                                                  // 1000 rows, 300 bytes, start 100 throughout
    // a chunk [100, 400): dictionary page at 100, data from 150, 1000 rows
    let ok = [(150, 100, 0), (250, 100, 400), (350, 50, 800)];                  // three good pages
    let cases: [(&[(i64, i32, i64)], i64, Option<i64>, bool); 12] = [           // pages, data offset, dictionary, whether it is good
      (&ok, 150, Some(100), true), (&[(100, 300, 0)], 100, None, true),         // no dictionary: data starts the chunk
      (&ok, 150, None, false),                                                  // no dictionary, data not at the start
      (&[], 150, Some(100), false),                                             // empty
      (&[(140, 110, 0), (250, 100, 400)], 150, Some(100), false),               // first page not at the data offset
      (&[(150, 100, 5), (250, 100, 400)], 150, Some(100), false),               // rows not from 0
      (&[(150, 120, 0), (250, 100, 400)], 150, Some(100), false),               // overlapping pages
      (&[(150, 100, 0), (250, 100, 0)], 150, Some(100), false),                 // rows not strictly rising
      (&[(150, 100, 0), (250, 0, 400)], 150, Some(100), false),                 // an empty page
      (&[(150, 100, 0), (250, 160, 400)], 150, Some(100), false),               // past the chunk's end
      (&[(150, 100, 0), (250, 100, 1000)], 150, Some(100), false),              // rows at the row group's end
      (&ok, 150, Some(120), false),];                                           // dictionary not at the chunk start
    for (i, (v, data, d, want)) in cases.iter().enumerate() {                   // every case
      let pl: Vec<PageLocation> = v.iter()                                      // as the crate has them
        .map(|&(offset, compressed_page_size, first_row_index)| {               // with names
          PageLocation { offset, compressed_page_size, first_row_index }        // the short names above stand for these
        }).collect();                                                           // in the order given
      assert_eq!(sane(&pl, *data, *d, 100, 300, 1000), *want, "case {i}");      // the number finds the row of the table
    }                                                                           // good ones pass, so the check is not just strict
  }                                                                             // each rule of sane has a case
}                                                                               // real files are read in the tests through L
/// Cut part `p` of row group `g` into tasks.  An Arrow part is one task.
/// A raw column chunk is one task too unless its estimated cost clears
/// twice the `grain` AND it holds more than one default page (> 1 MiB
/// uncompressed) AND its footer carries an OffsetIndex: then it is runs
/// of whole pages, each grown until it clears the grain and, for a chunk
/// with a dictionary page (decoded once per RUN), until that page's cost
/// is ≤ 1/8 of the run's.  The grain is never below FLOOR, so a small
/// file is one task per chunk, never reads an index, and the pool runs it
/// inline.
#[allow(clippy::too_many_arguments)]                                            // the place in the read, and where the tasks go
fn plan(set: &Set, sel: &Sel, part: &Part, p: usize, (f, g, off, rows): Rg,     // a group's share of the result, as tasks
  grain: u64, files: &SourceFiles<'_>, out: &mut Vec<Task>, who: &str,          // grain: the least cost worth a task of its own
) -> Result<(), String> {                                                       // the tasks go to out
  let src = &set.srcs[f]; let rg = src.md.metadata().row_group(g);              // the file's leaves, and the group's facts
  let leaf = |q: usize| src.leaf.get(sel.out[q]).copied().flatten();            // the leaf of a column
  let task = |off, rows, locs, cyc| Task { f, g, off, rows, p, locs, cyc };     // with what they share
  let [c] = part.raw[..] else {                                                 // more than one column: Arrow's reader
    let b: i64 = part.outs.iter().filter_map(|&q| leaf(q))                      // the bytes of all
      .map(|l| rg.column(l).uncompressed_size()).sum();                         // decoded
    out.push(task(off, rows, None, b.max(0) as u64 * 4));                       // one task for the group
    return Ok(());                                                              // Arrow's reader cannot start inside a chunk
  };                                                                            // c: the one raw column of this part
  let Some(l) = leaf(c) else {                                                  // select made raw only what has a leaf
    return Err(format!("{who}: {}: column leaf", src.path));                    // nested: cannot happen here
  };                                                                            // l: its leaf in this file
  let cc = rg.column(l);                                                        // its facts
  let pb = width(sel.lts[c]) as u64 * price(cc.compression());                  // cycles for a row
  let cyc = rows as u64 * pb;                                                   // cycles for the values
  let pl = if cyc / 2 >= grain && cc.uncompressed_size() > 1 << 20 {            // a small chunk is not worth the index's read
    pages_of(files.get(f, who)?.as_ref(), cc, rows)                             // None again if the index is missing or wrong
  } else {                                                                      // no index is read
    None                                                                        // one task for the chunk
  };                                                                            // pl: the pages, if the chunk may be cut
  // The dictionary page's size, from the index (it ends where the first
  // data page starts); a size that does not fit the location's i32
  // reads the chunk whole instead.
  let dict = match (cc.dictionary_page_offset(), &pl) {                         // where the dictionary is
    (Some(d), Some(pl)) => match i32::try_from(pl[0].offset - d) {              // its size reaches to the first data page
      Ok(z) => Some((d, z)),                                                    // its length fits
      Err(_) => None,                                                           // a damaged footer
    },                                                                          // None below means: read the chunk whole
    _ => None,                                                                  // there is none, or no index
  };                                                                            // (offset, size), as the reader wants them
  let Some(pl) = pl.filter(|_| dict.is_some()                                   // the pages alone would decode without their names
    || cc.dictionary_page_offset().is_none())                                   // plain chunks need no such page
  else {                                                                        // cannot be cut
    out.push(task(off, rows, None, cyc));                                       // one task for the chunk
    return Ok(());                                                              // no run without its dictionary
  };                                                                            // at least one page
  // The tax a run pays to decode its chunk's dictionary page: its
  // compressed bytes at twice the codec's per-byte price — a STAND-IN
  // for its decoded size (the footer does not carry it), conservative
  // because a dictionary page decodes to more than it occupies.
  let dc = dict.map_or(0, |(_, z)| z as u64 * 2 * price(cc.compression()));     // each task decodes the dictionary again
  let at = |k: usize| pl.get(k).map_or(rows, |x| x.first_row_index as usize);   // the first row of page k
  let mut i = 0;                                                                // the first page of the task
  while i < pl.len() {                                                          // until all pages are taken
    let mut j = i + 1;                                                          // the page after its last
    while j < pl.len() && ((at(j) - at(i)) as u64 * pb < grain                  // too small to be worth a task
        || 8 * dc > (at(j) - at(i)) as u64 * pb) { j += 1; }                    // or the dictionary would cost too much
    let r0 = at(i);                                                             // its first row
    let mut locs: Vec<PageLocation> = Vec::with_capacity(j - i + 1);            // one more for the dictionary
    // The dictionary page goes FIRST and EXPLICITLY: given a first
    // location past the chunk's start, the page reader would invent
    // one spanning [start, it) — the dictionary AND every earlier
    // page (serialized_reader.rs:586-592).  first_row_index = r0 so
    // a peek would count this run's rows; nothing here ever peeks or
    // skips (read_records only reads pages forward).
    if let Some((d, z)) = dict {                                                // comes first in the run
      locs.push(PageLocation {                                                  // as if it were a page
        offset: d, compressed_page_size: z, first_row_index: r0 as i64,         // it holds no rows of its own
      });                                                                       // the reader takes it as the run's first page
    }                                                                           // plain runs start at a data page
    locs.extend_from_slice(&pl[i..j]);                                          // whole pages, in file order
    let n = at(j) - r0;                                                         // up to the next run's first row
    out.push(task(off + r0, n, Some(locs), n as u64 * pb + dc));                // the run
    i = j;                                                                      // the next begins there
  }                                                                             // the runs cover the chunk's rows once
  Ok(())                                                                        // also when out grew by one task only
}                                                                               // the order of tasks does not matter to the result
/// Read global row groups `[g0, g1)` of `set`, columns `sel`, into a
/// fresh L table.  The window is in the same global numbering `pq_meta`
/// reports: files in argument order, row groups in file order.
pub(crate) fn read<'a>(ctx: &'a l::Ctx, set: &Set, sel: &Sel,                   // one call makes the whole result
  groups: std::ops::Range<usize>, opts: RdOpts, who: &str,                      // groups: the window, over all files; who: for errors
) -> Result<Val<'a>, String> {                                                  // a table, or a dictionary with codes
  if sel.out.is_empty() { return Err("nyi".into()); }                           // a table has a column
  // Lay the window out first: every task's destination row is known
  // before a single page is touched, which is what lets the workers
  // write into shared vectors with no synchronization at all.
  let mut rgs: Vec<Rg> = Vec::new(); let mut total = 0usize; let mut g = 0usize;// total: result rows; g: groups seen in all files
  for (f, s) in set.srcs.iter().enumerate() {                                   // file by file
    for (i, &rows) in s.rg_rows.iter().enumerate() {                            // group by group
      if groups.contains(&g) && rows > 0 {                                      // asked for, and not empty
        let rows = rows as usize;                                               // the footer's count, checked by meta.rs
        rgs.push((f, i, total, rows));                                          // its place in the answer
        total = total.checked_add(rows).filter(|&t| t <= i32::MAX as usize)     // an L vector ends at 2^31 rows
          .ok_or_else(|| format!("{who}: >2^31 rows"))?;                        // refused before a task is planned, never cut
      }                                                                         // an empty group makes no task
      g += 1;                                                                   // counted also outside the window
    }                                                                           // the numbering goes on in the next file
  }                                                                             // every row has its place now
  const COMPACT_MIN_ROWS: usize = 1 << 16;                                      // fewer are not worth the search
  let compact = total >= COMPACT_MIN_ROWS;                                      // whether to look for shorter forms
  let prefetch = set.srcs.len() == 1 && rgs.len().saturating_mul(2) >= g        // most of one file: read it whole into memory
    && sel.uniq.len().saturating_mul(2) >= set.names.len();                     // half of the columns, so little is read in vain
  let files = SourceFiles::new(set, prefetch); let nc = sel.out.len();          // nc: columns of the result
  // A dictionary symbol column goes the codes way: its entries are
  // interned once and the rows gathered from them by the engine ({x y}),
  // not a name a row.  The gather needs the host; inside peach (L_THREAD)
  // the column is written by name instead.
  let dict = |p: usize| !rgs.is_empty() && sel.lts[p] == KS && set.lts[sel      // can this column be read as codes
    .out[p]].as_ref() == Ok(&KS) && all_dict(set, &rgs, sel.out[p]);            // not digits as text, and no plain chunk
  // Off the interpreter thread the host answers L_THREAD at its open or
  // at its first eval: the gather's function is asked here, before any
  // plan or decode, and without it the column is written by name.
  let thread = |e: &l::Error| e.status == l::Status::THREAD;                    // we are not on L's main thread
  let (mut conn, mut gather) = (None, None);                                    // both only on the main thread
  if !opts.codes && (0..nc).any(dict) {                                         // no need for the host when codes are the answer
    match ctx.open(Open::Host) {                                                // a connection to L itself
      Err(e) if thread(&e) => {}                                                // then without
      r => {                                                                    // on the main thread
        let mut c = r.ctx(who)?;                                                // any other error counts
        match c.eval("{x y}") {                                                 // indexes names by numbers
          Err(e) if thread(&e) => {}                                            // then without
          f => (gather, conn) = (Some(f.ctx(who)?), Some(c)),                   // both are there
        }                                                                       // c is moved into conn only on success
      }                                                                         // a failed eval drops the connection too
    }                                                                           // an odd thread is no error up to here
  }                                                                             // the plan below depends on what was found
  let gathers = gather.is_some();                                               // may a dictionary column become indexed names
  let mut requests: Vec<_> = (0..nc).filter(|&p| (opts.codes || gathers) &&     // all questions to the file, asked in one wave
    dict(p)).map(Discover::Codes).collect();                                    // columns with a dictionary in every group
  if compact {                                                                  // a range spares a large column its lanes
    requests.extend((0..nc).filter(|&p| could_be_affine(set, &rgs, sel, p))     // could_be_affine reads only the footer
      .map(Discover::Affine));                                                  // columns that may be ranges
  }                                                                             // not both for one column: the types differ
  // A column's full chunk sizes bound its dictionary discovery buffers.
  // Decode very wide or large discoveries a column at a time.
  const MAX_DISCOVERY_BYTES: u64 = 64 << 20;                                    // kept in memory at once
  let discovery_bytes = requests.iter().filter_map(|request| match *request {   // what the dictionaries take
    Discover::Codes(p) => Some(p),                                              // the column
    Discover::Affine(_) => None,                                                // ranges keep nothing
  }).flat_map(|p| rgs.iter().filter_map(move |&(f, g, _, _)| {                  // over all groups
    set.srcs[f].chunk(g, sel.out[p])                                            // its size bounds that of its dictionary
  })).fold(0_u64, |raw, chunk| raw.saturating_add(                              // a forged size must not wrap the sum
    chunk.uncompressed_size().max(0) as u64));                                  // a negative size counts as none
  let batch = if discovery_bytes > MAX_DISCOVERY_BYTES { 1 } else {             // how many columns one wave may ask about
    requests.len().max(1) };                                                    // chunks() below refuses 0
  // A stored column is asked of the engine whole (-18!, below): its form
  // never depends on how the decode was cut.
  let zip = (0..nc).map(|p| zip_column(sel, &opts, p)).collect::<Vec<_>>();     // whether L stores it packed
  // The stored form needs the host: off the interpreter thread (inside
  // peach) a stored read refuses here, before it plans, decodes or interns.
  let mut seal = if zip.iter().any(|&column| column) {                          // asked for before the costly work starts
    let mut connection = ctx.open(Open::Host).ctx(who)?;                        // L_THREAD here is the caller's error
    let function = connection.eval("{-18!x}").ctx(who)?;                        // L's own packing
    Some((connection, function))                                                // both live until the end
  } else {                                                                      // nothing to pack
    None                                                                        // the lanes are plain
  };                                                                            // used once per column, at the end
  // The plan never asks L's width: it cuts by cost alone, into claims of
  // at least FLOOR, and whatever width L dispatches at claims them.  A
  // row group's Arrow COLUMNS split into parts worth FLOOR (plan's 4
  // cycles a byte); raw chunks into page runs worth FLOOR (see `plan`).
  let arrow: u64 = rgs.iter().flat_map(|&(f, g, _, _)| (0..nc).filter(|&p| {    // the cost of all Arrow columns, in cycles
    sel.raw[p].is_none() }).filter_map(move |p| set.srcs[f].chunk(g,            // raw chunks are cut by pages instead
    sel.out[p]))).map(|cc| cc.uncompressed_size().max(0) as u64 * 4).sum();     // the same price as in plan
  let k = (arrow / rgs.len().max(1) as u64 / FLOOR).clamp(1, sel.uniq.len()     // as many parts as a group's work can feed
    .max(1) as u64) as usize;                                                   // clamp needs its upper bound above 0
  let parts = split(set, sel, k); let mut tasks: Vec<Task> = Vec::new();        // the columns by task
  for &r in &rgs {                                                              // group by group
    for (p, part) in parts.iter().enumerate() {                                 // share by share
      plan(set, sel, part, p, r, FLOOR, &files, &mut tasks, who)?;              // an open file and its index may be read here
    }                                                                           // the group is planned in all its columns
  }                                                                             // tasks holds the whole read
  tally(P_TASK, tasks.len() as u64);                                            // the plan, width-free
  // The pair path is decided per COLUMN and before anything is
  // allocated: the width of a codes vector is a property of the union
  // dictionary, which the dictionary PAGES answer without reading a
  // single value.
  let mut cds: Vec<Option<Arc<Codes>>> = vec![None; nc];                        // columns that become numbers
  let mut native: Vec<_> = (0..nc).map(|_| None).collect();                     // columns that are finished already
  for group in requests.chunks(batch) {                                         // as many as fit in memory
    let proofs = discover_chunks(ctx, set, &files, sel, &rgs, group, who)?;     // reads, on the workers
    for (&request, column) in group.iter().zip(proofs.chunks(rgs.len())) {      // a request and its groups
      match request {                                                           // what was asked
        Discover::Codes(p) => {                                                 // a dictionary
          // Asked codes have no cap; a gather pays only while its
          // union is at most a sixteenth of the rows: past that
          // the merge and the interning are the owner's alone, and
          // the writer interns the names on the workers instead.
          let cap = if opts.codes { usize::MAX } else { total / 16 };           // beyond it codes_plan gives up
          cds[p] = codes_plan(set, &rgs, sel.out[p], column, cap)?              // one numbering
            .map(Arc::new);                                                     // shared by the workers
        }                                                                       // None: by name, as if it had no dictionary
        Discover::Affine(p) => {                                                // a range
          native[p] = read_affine(ctx, &mut conn, sel.lts[p], column, who)?;    // None if the chunks do not form one range
        }                                                                       // a built column is never decoded
      }                                                                         // both arms may leave the column as it was
    }                                                                           // proofs are dropped before the next batch
  }                                                                             // dictionaries live on in cds only
  if native.iter().any(Option::is_some) {                                       // ranges were found
    tasks.retain(|t| parts[t.p].raw.first().is_none_or(|&p| native[             // a finished column needs no task
      p].is_none()));                                                           // an Arrow part always stays
  }                                                                             // a raw part has one column, so none is lost
  // A symbol column off the codes path is written by name: each worker
  // interns its own rows into L's symbol table.
  let mut buffers: Vec<_> = cds.iter().enumerate().map(|(p, code)| {            // choose storage once per output column
    let ty = code.as_ref().map_or(sel.lts[p], |code| code.lt);                  // codes may use a narrower integer representation
    Ok(if ty == KS && total > 0 && native[p].is_none() {                        // indirect symbols need an SDK writer
      Column::writer(ctx, total)?                                               // L makes the vector and interns the names
    } else if native[p].is_some() || total > 0 {                                // native or nonempty output
      Column::native(ty, total)                                                 // the lanes come from L in the waves below
    } else {                                                                    // empty fallback column
      Column::new(ty, total)                                                    // no rows: the type is all that counts
    })                                                                          // no lane is written yet
  }).collect::<Result<_, String>>()?;                                           // no memory: refused before the work starts
  let gives: Vec<_> = (0..nc).map(|_| AtomicBool::new(false)).collect();        // track dictionary fallback independently per column
  // Every column decodes straight into its SDK vector.  A fill lends one
  // vector inside its callback, so the parts go in waves of at most NEST
  // columns: the nesting stays shallow and nothing is copied.  A wave
  // holds its own columns and tasks, so a file of many columns is walked
  // once, not once a wave.
  let mut waves: Vec<(Vec<usize>, Vec<Task>)> = vec![Default::default()];       // (result columns, tasks)
  let mut wave = Vec::with_capacity(parts.len());                               // the wave of each part
  for part in &parts {                                                          // in the order of the parts
    let (n, k) = (waves[waves.len() - 1].0.len(), part.raw.len()                // columns in the last wave, and in this part
      + part.outs.len());                                                       // one of the two lists is empty
    if n > 0 && n + k > NEST { waves.push(Default::default()); }                // a part never splits over two waves
    wave.push(waves.len() - 1);                                                 // the last wave takes it
    waves[wave[wave.len() - 1]].0.extend(part.raw.iter().chain(&part.outs));    // with all its columns
  }                                                                             // every column is in one wave
  for t in tasks { waves[wave[t.p]].1.push(t); }                                // a task goes with its part
  for (mine, tasks) in &waves {                                                 // one after the other
    with_native_columns(ctx, mine, &mut buffers, &mut native, &|cols| {         // L lends the lanes of these columns
      decode(ctx, set, &files, sel, &parts, cols, tasks, &cds, &gives, who)     // the workers fill disjoint rows of them
    })?;                                                                        // no lane is lent any more
  }                                                                             // the lanes of this group are L values now
  // A PLAIN page can introduce a value absent from the union dictionary:
  // re-read that column as ordinary symbols.
  for p in 0..nc {                                                              // rare: a chunk whose pages left the dictionary
    if cds[p].is_some() && gives[p].load(Relaxed) {                             // detect a dictionary that missed a symbol
      native[p] = None;                                                         // discard the partial native result
      let one = Sel {                                                           // plan just the affected column
        out: vec![sel.out[p]], lts: vec![sel.lts[p]], uniq: vec![sel.out[p]],   // the same column, as the only one
        raw: vec![None],                                                        // disable the direct codes path
      };                                                                        // it goes through Arrow, which knows every page
      let plain = [Column::writer(ctx, total)?]; let ps = split(set, &one, 1);  // names after all: read again, without numbers
      let mut ts = Vec::new();                                                  // one a group
      for &group in &rgs {                                                      // cover all selected row groups
        plan(set, &one, &ps[0], 0, group, u64::MAX, &files, &mut ts, who)?;     // plan the same projected rows for the retry
      }                                                                         // one task for each row group
      decode(ctx, set, &files, &one, &ps, &plain, &ts, &[None], &[              // decode without a shared dictionary
        AtomicBool::new(false)], who)?;                                         // use a fresh fallback flag
      let [plain] = plain;                                                      // the array has one column
      buffers[p] = plain;                                                       // replace the abandoned codes
      cds[p] = None;                                                            // names now, so no numbers go to the caller
    }                                                                           // the first try's ids are gone
  }                                                                             // every column has its final form
  let columns: Vec<_> = buffers.into_iter().zip(native).enumerate().map(|(p,    // in the order of the request
    (column, native))| {                                                        // its storage, and what L has finished already
    let zip = (cds[p].is_none() || !opts.codes) && zip[p];                      // respect the requested code representation
    // The decoder checked and joined every row range. A failed codes
    // plan was replaced by a fully decoded symbol column above.
    let value = if column.is_writer() {                                         // every worker has ended
      column.seal()?                                                            // L checks that no row is missing
    } else {                                                                    // other columns use native or adapter storage
      match native {                                                            // select the prepared result
        Some(native) => native,                                                 // reuse the native value
        None => unsafe { column.publish(ctx) }?,                                // L copies our lanes
      }                                                                         // L owns the lanes either way
    };                                                                          // ids or numbers so far, or finished names
    // A gathered column: the dictionary's symbols indexed by its codes.
    let value = match (&cds[p], gather.as_mut(), conn.as_mut()) {               // numbers become names with one lookup in L
      (Some(code), Some(f), Some(c)) => {                                       // all gather inputs are available
        tally(P_GATHER, 1);                                                     // for tests of the way that was taken
        let d = symbols(ctx, code.d.iter().map(Bytes::as_ref))?;                // each name is interned once, however many rows have it
        c.call(Target::Handle(f.as_ref()), &[d.as_ref(), value                  // {x y}: the names at the numbers
          .as_ref()]).ctx(who)?                                                 // pass the code vector beside the dictionary
      }                                                                         // names once, rows as an index into them
      _ => value,                                                               // it is what the caller wants
    };                                                                          // opts.codes keeps the ids as they are
    // The stored form is asked of the engine explicitly (-18!), for
    // native, scratch and symbol columns alike: one door, no copy here.
    let value = if zip && value.as_ref().info().ctx(who)?.flags & l::sys::      // L packs, and L decides whether that pays
      L_STORED == 0 {                                                           // skip already stored columns
      let (connection, function) = seal.as_mut().expect("zip form");            // retrieve the prepared sealing function
      connection.call(Target::Handle(function.as_ref()), &[value                // seal the completed value through the host
        .as_ref()]).ctx(who)?                                                   // attach the entry point to any error
    } else {                                                                    // no extra encoding needed
      value                                                                     // plain, or packed already
    };                                                                          // what the engine cannot code stays plain
    match &cds[p] {                                                             // determine whether to expose codes
      Some(code) if opts.codes => list(ctx, &[symbols(ctx, code.d.iter()        // the caller asked for the pair
        .map(Bytes::as_ref))?, value]),                                         // the dictionary, then the numbers
      _ => Ok(value),                                                           // a column as L keeps it
    }                                                                           // with codes, a pair for each symbol column
  }).collect::<Result<_, String>>()?;                                           // the first error drops all values
  if let Some(f) = paths() {                                                    // only for tests
    let n = PATHS.each_ref().map(|c| c.swap(0, Relaxed));                       // read and set back to 0 for the next read
    let _ = std::fs::OpenOptions::new().append(true).create(true).open(f)       // the counts, a line for each read
      .and_then(|mut f| io::Write::write_all(&mut f, format!("{n:?}\n")         // the test sees the file only if this worked
      .as_bytes()));                                                            // a failed write must not fail the read
  }                                                                             // no file is named in normal use
  let names = sel.out.iter().map(|&c| set.names[c].as_bytes());                 // in the order of the request
  if opts.codes {                                                               // the caller wants names and numbers apart
    let keys = symbols(ctx, names)?; let values = list(ctx, &columns)?;         // values may mix pairs and vectors
    ctx.dict(keys.as_ref(), values.as_ref()).ctx(who)                           // L's dictionary of columns
  } else {                                                                      // the usual answer: a table
    let fields: Vec<_> = names.zip(columns.iter().map(Val::as_ref)).collect();  // a column keeps its place and name
    ctx.table(&fields, 0).ctx(who)                                              // 0 key columns
  }                                                                             // ownership passes to the caller
}                                                                               // on an error nothing is left with L
/// Packing is coding, and the engine decides coding: a column is asked
/// its stored form only when the caller asked for it (zip).
fn zip_column(sel: &Sel, opts: &RdOpts, p: usize) -> bool {                     // asked before the read, answered from the plan
  opts.zip && (sel.lts[p] == KS || matches!(sel.raw[p], Some(Raw::I32 |         // types that L can store coded without loss
    Raw::I64(1))))                                                              // longs only without a unit to multiply
}                                                                               // the engine may still leave it uncoded
fn with_native_columns<'col, 'ctx>(ctx: &'ctx l::Ctx, take: &[usize],           // calls itself once for each column of take
  cols: &mut [Column<'col>], values: &mut [Option<Val<'ctx>>],                  // cols lose their lanes when the calls return
  decode: &impl Fn(&[Column<'col>]) -> Result<(), String>,                      // runs once, inside all the fills
) -> Result<(), String> {                                                       // lanes of L, then the work
  let Some((&p, rest)) = take.split_first() else { return decode(cols); };      // all lanes are lent now
  let (Some(ty), None) = (cols[p].native_type(), &values[p]) else {             // symbols go through a writer; a range is finished before
    return with_native_columns(ctx, rest, cols, values, decode); };             // neither needs lanes
  let rows = cols[p].rows();                                                    // every column has the read's row count
  values[p] = Some(Column::fill_native(ctx, ty, rows, |lanes| {                 // L lends the lanes only inside this callback
    cols[p].set_native(Some(lanes));                                            // decode finds them through the column
    let result = with_native_columns(ctx, rest, cols, values, decode);          // the later columns first, then the work
    cols[p].set_native(None);                                                   // the loan ends with the callback
    result                                                                      // of the work
  })?);                                                                         // an error frees L's unfinished vector
  Ok(())                                                                        // deeper calls did the later columns
}                                                                               // on an error no value is kept
#[allow(clippy::too_many_arguments)]                                            // the plan, the lanes and the ways to give up
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // the parallel part of a read
fn decode<'a>(ctx: &l::Ctx, set: &Set, files: &SourceFiles<'_>, sel: &Sel,      // runs all tasks and waits for them
  parts: &[Part], cols: &[Column<'a>], tasks: &[Task],                          // parts tells what a task's columns are
  cds: &[Option<Arc<Codes>>], gives: &[AtomicBool], who: &str,                  // gives: which columns must be read again
) -> Result<(), String> {                                                       // all columns are filled, or the first error
  let cost: Vec<u64> = tasks.iter().map(|task| task.cyc).collect();             // for the order: the largest first
  // Each task's partial grains of its named columns: one slot a task.
  let ends: Vec<OnceLock<Vec<(usize, Piece)>>> = tasks.iter().map(|_|           // names at the edge of a task
    OnceLock::new()).collect();                                                 // set by the task
  crate::pool::par_claim(ctx, &cost, || (SymCache::default(),                   // the largest first evens out the end
    Ws::default()), |(cache, ws), i| {                                          // one of each per worker, not per task
    let task = &tasks[i];                                                       // its rows belong to no other task
    #[cfg(all(feature = "tsan_probe", target_os = "linux"))]                    // for that one test
    tsan_probe();                                                               // absent from every normal build
    let mut mine = Vec::new();                                                  // this task's
    let t = crate::probe::start();                                              // the task begins
    let (src, file) = (&set.srcs[task.f], files.get(task.f, who)?);             // the open file, shared with other tasks
    let done = one(set, &file, sel, &parts[task.p], cols, task,                 // all work of the task happens here
      cache, ws, &mut mine, cds, gives, who);                                   // cache and ws carry over to the next task
    file.same(&src.path, &src.id, who)?; done?;                                 // first: pages of another file can fail in any way
    if let Some(t) = t { let part = &parts[task.p];                             // a tracer hears of a task that is done
      told(t.elapsed(), set, (task.f, task.g, task.rows), &part.raw.iter()      // one raw column, or some of Arrow's
        .chain(&part.outs).map(|&p| sel.out[p]).collect::<Vec<_>>(),            // so one of the two lists is empty
        task.locs.as_deref()); }                                                // a run of pages, or all
    let _ = ends[i].set(mine);                                                  // one task sets it once
    Ok(())                                                                      // this worker takes the next task
  })?;                                                                          // the first error stops further claims
  for (p, part) in ends.into_iter().filter_map(OnceLock::into_inner).flatten() {// the edges, put together by one thread
    unsafe { cols[p].keep(part) };                                              // joined: the owner alone
  }                                                                             // a grain shared by two tasks is whole now
  Ok(())                                                                        // the caller may publish the columns
}                                                                               // the owner's thread is the caller's
/// Tell a tracer what a task has read in `ns`: `rows` rows of the columns `cs`
/// of row group `g` in file `f`, the pages `locs` or all.  A task of several
/// columns cannot time them apart: its column is `*`, its codec each one that
/// it met, its bytes are the sum.
#[cold]                                                                         // kept away from the code of the read
pub(crate) fn told(ns: std::time::Duration, set: &Set,                          // for a tracer only
  (f, g, rows): (usize, usize, usize), cs: &[usize],                            // cs: numbers in the file
  locs: Option<&[PageLocation]>) {                                              // a run of one column's pages, with its dictionary
  let (mut codecs, mut bytes) = (Vec::new(), 0);                                // mostly one codec
  for cc in cs.iter().filter_map(|&c| set.srcs[f].chunk(g, c)) {                // the footer's facts of each: all there, as the file was read
    bytes += cc.byte_range().1 as i64;                                          // the whole chunk
    let c = match cc.compression() {                                            // the names that .pq.write takes, and two more
      Compression::UNCOMPRESSED => "none", Compression::SNAPPY => "snappy",     // without a level
      Compression::GZIP(_) => "gzip", Compression::BROTLI(_) => "brotli",       // the footer does not tell the level
      Compression::LZ4 | Compression::LZ4_RAW => "lz4",                         // the old framing and the new
      Compression::ZSTD(_) => "zstd", Compression::LZO => "lzo" };              // lzo is never read
    if !codecs.contains(&c) { codecs.push(c); } }                               // each once
  if let Some(l) = locs {                                                       // only some pages: with their headers
    bytes = l.iter().map(|x| x.compressed_page_size as i64).sum(); }            // a dictionary counts in each run that reads it
  crate::probe::done(ns, &codecs.join("+"), rows, bytes,                        // nothing is kept
    if let [c] = cs { &set.names[*c] } else { "*" }) }                          // its name, if it was alone
/// Decode one part of one row group into its row range of the shared
/// columns.
#[allow(clippy::too_many_arguments)]                                            // what a worker holds and what the read shares
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // shows how the tasks differ in length
#[inline(always)]                                                               // one call site: decode's claim
fn one<'a>(set: &Set, file: &Arc<SourceFile>, sel: &Sel, part: &Part,           // three ways: raw, names, or Arrow
  cols: &[Column<'a>], t: &Task, sy: &mut SymCache, ws: &mut Ws,                // t: the rows; sy, ws: the worker's buffers
  ends: &mut Vec<(usize, Piece)>, cds: &[Option<Arc<Codes>>],                   // partial grains, by column
  gives: &[AtomicBool], who: &str,) -> Result<(), String> {                     // one task
  let src = &set.srcs[t.f];                                                     // the file that t names
  // A column whose bytes are already what L wants is decoded by the
  // page reader without constructing an Arrow array.  `split` makes it a part of its own, and its
  // task is the whole chunk or one run of its pages.
  if let [p] = part.raw[..] {                                                   // a raw part has one column by construction
    // Leaf, not root: `select` proved every file has exactly one
    // leaf for this column, but not that it is at `out[p]`.
    let Some(leaf) = src.leaf.get(sel.out[p]).copied().flatten() else {         // the leaf's number can differ between files
      return Err(format!("{who}: {}: column leaf", src.path));                  // nested: cannot happen here
    };                                                                          // leaf: counted over nested columns too
    let n = unsafe {                                                            // rows delivered, to be compared with the plan
      raw_col(src, file, t.g, leaf, t.locs.as_deref(),                          // a run of pages, or None for the chunk
        raw_in(src, sel.out[p]).expect("raw part"), sel.lts[p], &cols[p],       // this file's own unit
        t.off, t.rows, ws,                                                      // where its rows go
        who,)?                                                                  // for its errors
    };                                                                          // lanes past n would be unset
    if n != t.rows {                                                            // publishing them would show garbage
      return Err(format!(                                                       // the file and its footer disagree
        "{who}: {}: row group {} delivered {} rows, footer says {}",            // where and how many
        src.path, t.g, n, t.rows));                                             // the footer's count laid out the result
    }                                                                           // every lane of the task is set
    return Ok(());                                                              // raw and Arrow columns never share a part
  }                                                                             // a part of Arrow columns from here on
  if part.outs.iter().all(|&p| {                                                // one other type sends the part to Arrow
    sel.lts[p] == KS && (cols[p].has_native_lanes() || cols[p].is_writer())     // codes have lanes, names a writer
      && src.chunk(t.g, sel.out[p]).is_some_and(|cc| {                          // nulls: PLAIN pages only
        cc.dictionary_page_offset().is_none() || cc.statistics()                // without a dictionary all its pages are plain
          .and_then(|s| s.null_count_opt()).is_none_or(|n| n == 0)              // the footer says: no nulls
      })                                                                        // pages of ids with nulls need Arrow
  }) {                                                                          // all are symbols of a readable kind
    // Names are written only once every column of the part decoded: a
    // column given up goes to the Arrow path whole, and a written row
    // could not be written again.
    let mut outs = Vec::with_capacity(part.outs.len());                         // one per column, in the part's order
    for &p in &part.outs {                                                      // the columns of the share
      let Some(cc) = src.chunk(t.g, sel.out[p]) else { break };                 // a file without the column
      let mut out = SymOut::new(&cols[p], t.off, ws);                           // names wait here, codes go to the lanes
      if !flat_symbols(file, cc, &cols[p], cds[p].as_deref(), t.off,            // false: a page it cannot read
        t.rows, &mut out, ws, who)? { break; }                                  // the part is then decoded again from its start
      outs.push((p, out));                                                      // filled batch by batch
    }                                                                           // breaks leave outs shorter than the part
    if outs.len() == part.outs.len() {                                          // no column gave up
      for (p, out) in outs {                                                    // the task is complete
        ends.extend(out.finish(ws)?.into_iter().map(|part| (p, part)));         // what finish could not write alone
      }                                                                         // all rows of the names are written or kept
      return Ok(());                                                            // no Arrow array was made
    }                                                                           // the names collected so far are dropped
  }                                                                             // Arrow reads whatever the other ways refuse
  tally(P_ARROW, 1);                                                            // a test can tell that Arrow was needed
  // new_with_metadata reuses the footer parsed at open time: a 1000
  // row-group read parses one footer per FILE, not per row group.
  let rdr = ParquetRecordBatchReaderBuilder::new_with_metadata(                 // Arrow's reader
    file.as_ref().clone(), src.md.clone(),)                                     // the shared descriptor and footer
  .with_projection(part.masks[t.f].clone()).with_row_groups(vec![t.g])          // the other groups are other tasks
  .with_batch_size(BATCH_ROWS).build().ctx(who)?;                               // one batch fits in the cache
  let mut off = t.off;                                                          // the result row of the next batch
  for b in rdr {                                                                // batch by batch
    let b = b.ctx(who)?;                                                        // a damaged page
    if b.num_rows() > t.rows - (off - t.off) {                                  // the footer promised fewer
      return Err(format!("{who}: {}: row group {} exceeds footer rows",         // before a lane is written past the end
        src.path, t.g));                                                        // the path, and the group's number in it
    }                                                                           // the batch fits the task's rows
    for (i, &p) in part.outs.iter().enumerate() {                               // column by column
      let arr = b.column(part.bat[i]);                                          // in the order that was asked
      unsafe {                                                                  // fits by the check above
        match &cds[p] {                                                         // numbers, names or lanes
          Some(c) => sym_codes(arr, c, &cols[p], off, sy, &gives[p])?,          // sets give if a name is unknown
          None if cols[p].is_writer() => {                                      // names, straight to L
            let mut out = SymOut::new(&cols[p], off, ws);                       // a batch at a time, so buffers stay small
            each_name(arr, &mut |name| { out.push(name); Ok(()) })?;            // one a row
            ends.extend(out.finish(ws)?.into_iter().map(|part| (p, part)));     // grains at its edges are joined later
          }                                                                     // nothing refers to the batch any more
          None => fill_col(sel.lts[p], &cols[p], off, arr)                      // converts units, epochs and nulls
            .map_err(|e| named(e, &set.names[sel.out[p]]))?,                    // with the column's name
        }                                                                       // its rows are written, or give is set
      };                                                                        // no other task has these rows
    }                                                                           // the batch is in all its columns
    off += b.num_rows();                                                        // the next batch goes below
  }                                                                             // the reader is done with the group
  if off - t.off != t.rows {                                                    // too few rows
    // arrow-rs CAPS the read at the footer's row count; it does not
    // guarantee it.  The whole window was laid out from those
    // counts, so a row group that delivers a different number has
    // either left this task's tail unwritten (a forged, inflated
    // count) or dropped rows. Abort before publication
    // so no reader can access unwritten slots.
    return Err(format!(                                                         // the file and its footer disagree
      "{who}: {}: row group {} delivered {} rows, footer says {}", src.path,    // where and how many
      t.g, off - t.off, t.rows));                                               // off counts from the start of the result
  }                                                                             // the counts agree
  Ok(())                                                                        // all lanes and names of the task are set
}                                                                               // the edges in `ends` are the caller's to join
