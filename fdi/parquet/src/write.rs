//! write — L table → Parquet file.
//!
//! The file is a stream of `row group × column` chunks: a worker claims
//! the next task in order, slices its row range out of the L column,
//! encodes and compresses it into a column chunk, and appends every chunk
//! next in (row group, column) order to `SerializedFileWriter`.  The
//! writer keeps schema, row-group ordering, encoding policy, and statistics
//! across both the flat page path and the general Arrow encoder.  A task
//! starts only while the finished chunks waiting for the append are no more
//! than the tasks still encoding, which bounds memory.
//!
//! Compatible lanes borrow the SDK's contiguous spans. Large stored
//! columns are copied in row-group windows. Arrow borrows fixed-width lanes and
//! converts epoch-shifted values, booleans, symbols, and datetimes into
//! the layouts the encoder needs.
//!
//! Encoding policy (standard Parquet only, which every common reader takes):
//!   * compression defaults to UNCOMPRESSED: the light encodings below
//!     already take most of what a block codec would have found, and
//!     what is left is a storage question rather than a CPU one — the
//!     write is bound by bytes-reaching-the-disk, so on a slow volume
//!     a codec can be FASTER than none (measured once: zstd-3
//!     writes 1.45 GB in 1.67 s where none writes 2.60 GB in 2.31 s);
//!   * symbols → dictionary + RLE_DICTIONARY (arrow-rs falls back to
//!     PLAIN by itself once the dictionary outgrows its page limit);
//!   * integral and temporal columns → sampled rule, see `pick_int`:
//!     sorted → DELTA_BINARY_PACKED, low cardinality → dictionary,
//!     otherwise PLAIN;
//!   * floats → PLAIN (BYTE_STREAM_SPLIT was measured and rejected:
//!     see `pick`);
//!   * booleans → RLE;
//!   * statistics → chunk-level min/max/null_count.
//!
//! Nulls: 0Ni, 0Nj, a 64-bit NaN, the zero guid and the null dates and
//! times become Parquet nulls; short/byte/real/bool/symbol columns are
//! written fully valid — the empty symbol round-trips as the empty
//! string, NOT as null.  KH is ASYMMETRIC on purpose: 0Nh goes out as its bit pattern
//! (-32768), visible to a foreign reader and in the chunk statistics,
//! yet a Parquet Int16 null still reads back AS 0Nh.
mod fast;                                                                       // the page writer for the common types
use crate::ffi::*;                                                              // L column access
use crate::{long_of, opt_value, options, wants, write_opts, Ctx, OptValue,      // the readers of L's arguments
  WrCodec};                                                                     // and the form of the list below
use l::ValRef;                                                                  // the table is lent for the call
use arrow::array::*;                                                            // one array for each task, thrown away once encoded
use arrow::buffer::{ BooleanBuffer, Buffer, NullBuffer, ScalarBuffer, };        // L's lanes serve as Arrow's memory
use arrow::datatypes::*;                                                        // what the file says of each column
use arrow_schema::extension::Uuid;                                              // marks 16 bytes as a guid
use arrow::ipc::writer::{                                                       // only for the schema in the footer
  DictionaryTracker, IpcDataGenerator, IpcWriteOptions,                         // they turn a schema into the bytes that Arrow reads
};                                                                              // no Arrow IPC file is written
use parquet::arrow::arrow_writer::{                                             // the way for types that fast.rs does not take
  compute_leaves, get_column_writers, ArrowColumnChunk,                         // from an array to pages, one column at a time
};                                                                              // one encoder for each chunk, so workers share none
use parquet::arrow::{ArrowSchemaConverter, ARROW_SCHEMA_META_KEY};              // to Parquet's schema, and the key that Arrow's is stored under
use parquet::basic::{Compression, Encoding, GzipLevel, ZstdLevel};              // what the options and `pick` choose from
use parquet::file::properties::{EnabledStatistics, WriterProperties};           // the choices of one file, column by column
use parquet::file::writer::{SerializedFileWriter, SerializedRowGroupWriter};    // they append finished chunks in order
use parquet::format::KeyValue;                                                  // a named text in the footer
use parquet::schema::types::ColumnPath;                                         // names a column in the properties
use std::collections::hash_map::Entry;                                          // a name's code, or the place for it
use std::collections::{HashMap, HashSet};                                       // options by column, codes by symbol, samples by value
use std::hash::{BuildHasherDefault, Hasher};                                    // for PtrHash
use std::io::BufWriter;                                                         // gathers small writes, see WRITE_BUF
use std::ptr::NonNull;                                                          // Arrow wants an address that is not null
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::{Acquire, Relaxed,   // the state that the workers share
  Release}};                                                                    // pairs with Acquire: a chunk is seen whole
use std::sync::Arc;                                                             // schema and properties go to every worker
use crate::pool::Lock;                                                          // a lock whose waiters do not sleep in the kernel
use crate::splay::Out;                                                          // the new file, before it takes its name
/// Default rows per Parquet row group: big enough for good compression
/// and column-chunk locality, small enough to bound reader memory.
const ROW_GROUP: usize = 1 << 20;                                               // about a million rows
/// Values probed per column when choosing an integral encoding.  The
/// probe is a STRIDE of `n / SAMPLE`, so it costs at most this many
/// cache misses — a millisecond against a multi-second write.  A
/// stride, not a spread: it starts at row 0, so it stops within one
/// stride of the end, and for `SAMPLE <= n < 2*SAMPLE` the stride is 1
/// and the probe is the first `SAMPLE` rows only.
const SAMPLE: usize = 8192;                                                     // see pick_int
/// Cardinality below which a dictionary beats the alternatives: the
/// indices pack into 16 bits or fewer, and the dictionary page itself
/// (2^16 * 8 bytes = 512 KB) still fits arrow-rs's 1 MB page limit, so
/// the encoder never has to fall back mid-chunk.
const DICT_CARD: usize = 1 << 16;                                               // codes of 16 bits at most
/// Bytes buffered before one write(2).  arrow-rs splices a
/// finished chunk with `std::io::copy` into its own 8 KiB `BufWriter`,
/// which without this would turn a 2.6 GB file into ~325_000 syscalls
/// (measured: 1.7 s of the 2.8 s write).  One more buffer in front of
/// the file turns that into ~2,600.
const WRITE_BUF: usize = 1 << 20;                                               // coalesce small writes into MiB blocks
// ── options ────────────────────────────────────────────────────────────
/// Writer options, as parsed from the optional third argument.
pub struct Opts {                                                               // the defaults, changed by the caller's dictionary
  comp: Compression, rg: usize, dict: bool, stats: bool,                        // codec, group size, dictionary and statistics policy
  uint: HashMap<String, DataType>,                                              // unsigned layout overrides by field
}                                                                               // checked once, then read by every worker
/// The codecs and their levels.  `none` is the default: the
/// column encodings carry the compression, and a file that no reader has to
/// inflate is the one that composes with everything.
const CODECS: &[WrCodec] = &[                                                   // brotli and others are only read
  ("none", None), ("zstd", Some((1, 22, 1))), ("snappy", None),                 // 1 is the fastest of the usual levels
  ("lz4", None), ("gzip", Some((0, 9, 6)))];                                    // 6 is gzip's usual middle
/// Parse the `opts` dict.  Every key is optional; an unknown key or a
/// wrongly typed value is an error that names the key.
fn parse_opts(ctx: &l::Ctx, opts: Option<ValRef<'_>>) -> Result<Opts, String> { // parse writer settings
  let (mut dict, mut stats, mut uint) = (true, true, HashMap::new());           // L's signed layouts unless the caller names a column
  let (codec, level, rg) = write_opts(ctx, opts, "pq_write", CODECS, ROW_GROUP, // codec, level and rg are read there
    |key, value| {                                                              // and the three that only Parquet has here
    if key == "uint" {                                                          // a dictionary in the dictionary
      for (name, width) in options(ctx, Some(value),                            // a column and its width in bits
        "pq_write: opt `uint")? {                                               // its errors begin with this
        let ty = match long_of(width.as_ref(), "pq_write: opt `uint")? {        // the width as an Arrow type
          8 => DataType::UInt8,                                                 // for 0 to 255
          16 => DataType::UInt16,                                               // for a column of ports, say
          32 => DataType::UInt32,                                               // half of the range of L's int
          64 => DataType::UInt64,                                               // L's long lacks its upper half
          _ => return Err(format!(                                              // any other width
           "pq_write: unsigned column {name} requires width 8, 16, 32, or 64")),// the column that has it
        };                                                                      // ty is the type that the file will name
        if uint.insert(name.clone(), ty).is_some() {                            // false for the first mention
          return Err(format!("pq_write: duplicate unsigned column {name}"));    // `a`a!8 16 says nothing clear
        }                                                                       // the next column, if there is one
      }                                                                         // two names cannot differ in width
      return Ok(true); }                                                        // whether the table has these columns is seen later
    let flag = match key {                                                      // which of them
      "dict" => &mut dict,                                                      // 0b: no dictionaries; floats have none either way
      "stats" => &mut stats,                                                    // 0b: no min, max or count of nulls to skip groups by
      _ => return Ok(false), };                                                 // not Parquet's own
    match opt_value(value, "pq_write")? {                                       // 1 is not 1b
      OptValue::Bool(b) => *flag = b,                                           // the last mention counts
      v => return Err(wants("pq_write", key, "boolean", &v)), }                 // with the type that came
    Ok(true) })?;                                                               // the next option
  let comp = match codec {                                                      // the level is in the codec's range
    "zstd" => Compression::ZSTD(ZstdLevel::try_new(level as i32)                // 1 to 22 fits
      .ctx("pq_write")?),                                                       // the crate has the same range
    "gzip" => Compression::GZIP(GzipLevel::try_new(level as u32)                // 0 to 9 fits
      .ctx("pq_write")?),                                                       // so this is not reached
    "snappy" => Compression::SNAPPY,                                            // one fixed way of packing
    "lz4" => Compression::LZ4_RAW,                                              // the framing that all readers know
    _ => Compression::UNCOMPRESSED, };                                          // `none`, as the list has no other
  Ok(Opts { comp, rg, dict, stats, uint }) }                                    // write_table checks `uint` against its columns
// ── encoding policy ────────────────────────────────────────────────────
/// The Parquet encoding chosen for one column.
#[derive(Clone, Copy, PartialEq)]                                               // a plain value
enum Enc { Plain, Delta, Dict, Rle, }                                           // only encodings that every reader has
/// Widen L element `i` of an integral/temporal column to i64, or None
/// for the L null sentinel (which the writer emits as a Parquet null
/// and which therefore says nothing about the value distribution).
unsafe fn probe(col: &InputColumn<'_>, t: i16, i: usize) -> Option<i64> {       // sample the column before selecting its encoding
  Some(match t {                                                                // by the lane's width
    KG => *col.lanes::<u8>().add(i) as i64,                                     // every byte is a value
    KH => match *col.lanes::<i16>().add(i) {                                    // a short
      NH => return None,                                                        // 0Nh would spoil the order of the sample
      v => v as i64,                                                            // widened
    },                                                                          // dates and times of day come next
    KI | KD | KT => match *col.lanes::<i32>().add(i) {                          // four bytes
      NI => return None,                                                        // the lowest int is no date
      v => v as i64,                                                            // widened
    },                                                                          // eight bytes come next
    // Every remaining type this is called for is 8 bytes wide;
    // anything else must not be read through an i64 pointer.
    KJ | KP | KN => match *col.lanes::<i64>().add(i) {                          // eight bytes
      NJ => return None,                                                        // 0Np and 0Nn are the same bits
      v => v,                                                                   // a long, timestamp or timespan needs no widening
    },                                                                          // the last width there is
    _ => return None,                                                           // months, minutes, seconds: no sample, so they go out plain
  })                                                                            // a null gives None through the returns above
}                                                                               // one value, so no lane is copied
unsafe fn unsigned_array<T: ArrowPrimitiveType>(                                // for a column that the caller named in `uint
  col: &InputColumn<'_>, off: usize, len: usize, field: &Field,                 // the lanes and rows of one task, and the column's name and type
) -> Result<ArrayRef, String>                                                   // an array of the unsigned type, or the value that does not fit
where                                                                           // every long that fits is one
  T::Native: TryFrom<i64>, {                                                    // an unsigned type of 8 to 64 bits
  let values = (off..off + len).map(|i| {                                       // row by row
      probe(col, col.ty, i).map(|value| {                                       // a null stays a null
        T::Native::try_from(value).map_err(|_| {                                // -1 as a UInt8 would be 255: refused instead
          format!("pq_write: column {}: {value} is outside {}",                 // a negative number, or one too large
            field.name(), field.data_type())                                    // so that the message says which column and which type
        })                                                                      // the write stops; no file is left
      }).transpose()                                                            // a null is no error
    }).collect::<Result<PrimitiveArray<T>, _>>()?;                              // the first error wins
  Ok(Arc::new(values))                                                          // nulls are in its bitmap
}                                                                               // one group at a time, as every column
fn unsigned_text(col: &InputColumn<'_>, off: usize, len: usize, field: &Field)  // for numbers above L's largest long
  -> Result<ArrayRef, String> {                                                 // strings of digits as numbers
  let values = col.symbols(off, len)?.into_iter().map(|symbol| {                // the names of these rows
    let bytes = symbol.as_bytes().ctx("pq_write: uint64 as decimal text")?;     // the digits stay where L holds them
    if bytes.is_empty() {                                                       // the empty symbol: a null
      return Ok(None);                                                          // ` is a null
    }                                                                           // every other name must be a number
    std::str::from_utf8(bytes).ok().filter(|s| s.bytes().all(|b|                // parse alone would take a leading +
      b.is_ascii_digit())).and_then(|s| s.parse::<u64>().ok()).map(Some)        // more than 20 digits fail here
      .ok_or_else(|| format!(                                                   // a sign, a point or a letter
        "pq_write: column {} requires UInt64 decimal text", field.name()))      // digits only: no sign, no space
  }).collect::<Result<UInt64Array, _>>()?;                                      // stops at the first name that is no number
  Ok(Arc::new(values))                                                          // as numbers: the text is gone
}                                                                               // .pq.read gives them back as such names
/// Choose the encoding for an integral/temporal column from a STRIDED
/// sample of at most `SAMPLE` values — rows `0, step, 2*step, ...` for
/// `step = n / SAMPLE`, which is a PREFIX when `n < 2 * SAMPLE`:
///   * monotonic (either direction) → DELTA_BINARY_PACKED.  Sorted
///     timestamps and dense counters shrink to the delta's bit width;
///     this is the time column of ticks and every clock-like column.
///   * estimated cardinality under `DICT_CARD` → dictionary.  The
///     RLE-packed indices cost bits where PLAIN costs bytes and DELTA
///     costs the full span between neighbours (sizes of trades:
///     999 distinct in 100M rows).
///   * otherwise → PLAIN.  Random wide integers make DELTA *larger*
///     than the values it encodes (the delta of two unrelated i64s
///     needs 65 bits), and a dictionary bigger still.
///
/// Cardinality comes from the sample's COLLISIONS, not its distinct
/// count: drawing `m` values from a population of `C` collides about
/// `m^2 / 2C` times, so `C ~ m^2 / 2(m - distinct)`.  That separates
/// 10^3 from 10^6 with 8192 probes, which counting distinct values
/// alone cannot.  It assumes the values are spread evenly through the
/// column AND that the stride sees enough of it; a column whose period
/// aliases with the stride can fool it, and so can one whose tail — or,
/// under `SAMPLE <= n < 2*SAMPLE`, whose whole second half — is not
/// what the prefix showed.  Being fooled only costs bytes: every
/// encoding here is lossless and every reader takes all of them.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // timed by --features hotpath
unsafe fn pick_int(col: &InputColumn<'_>, t: i16, n: usize, dict: bool) ->      // reads at most 8192 rows, however long the column
  Result<Enc, String> {                                                         // or why a row could not be read
  if n < 2 { return Ok(Enc::Plain); }                                           // one value has no order
  let m = SAMPLE.min(n); let step = (n / m).max(1);                             // rows are taken evenly, not at random
  let mut v = Vec::with_capacity(m);                                            // the sample, without its nulls
  for i in 0..m {                                                               // every step-th row
    let index = i * step; let window = col.window(index, 1)?;                   // a stored column decodes only these rows
    let (sample, offset) = window.as_ref().map_or((col, index), |window| (      // a window holds just the one row
      window, 0));                                                              // a raw column is read in place
    if let Some(x) = probe(sample, t, offset) { v.push(x); }                    // nulls say nothing
  }                                                                             // v is in the order of the rows
  if v.len() < 2 { return Ok(Enc::Plain); }                                     // nearly all nulls: nothing to choose by
  let asc = v.windows(2).all(|w| w[0] <= w[1]);                                 // also when all are equal
  let desc = v.windows(2).all(|w| w[0] >= w[1]);                                // falling
  if asc || desc { return Ok(Enc::Delta); }                                     // a sorted column, or one that never changes
  let (s, d) = (v.len(), v.iter().collect::<HashSet<_>>().len());               // values and distinct values
  let card = if m == n {                                                        // a short column was read completely
    d                                                                           // the sample IS the column: an exact count
  } else if d == s {                                                            // no value came twice: far more than we saw
    usize::MAX                                                                  // no collisions: far above the threshold
  } else {                                                                      // some values came twice
    s * s / (2 * (s - d))                                                       // estimate cardinality from sample collisions
  };                                                                            // a guess, and a wrong one costs only bytes
  if card < DICT_CARD {                                                         // its codes fit 16 bits
    // Without a dictionary the same shape is still delta-friendly:
    // few distinct values means small gaps between neighbours.
    return Ok(if dict { Enc::Dict } else { Enc::Delta });                       // few values: small steps, too
  }                                                                             // many values in no order are left
  Ok(Enc::Plain)                                                                // random numbers do not shrink
}                                                                               // lossless whatever it answers
/// The encoding for a column of L type `t`.
unsafe fn pick(col: &InputColumn<'_>, t: i16, n: usize, o: &Opts) ->            // once for each column, before any task
  Result<Enc, String> {                                                         // the encoding for the whole column
  Ok(match t {                                                                  // the type alone decides most
    KB => Enc::Rle,                                                             // bits, in runs
    // Floats: PLAIN, always.  BYTE_STREAM_SPLIT only shuffles the
    // bytes, so with no codec behind it the file is byte-for-byte
    // the same size — and WITH one it is a trap: measured on the
    // trades and quotes it takes zstd-1 from 2.33 to 2.25 GB but zstd-3 from
    // 1.45 to 2.25 GB and gzip from 1.47 to 2.22 GB, because
    // splitting the byte planes destroys the whole-value matches a
    // stronger compressor lives on (price/bid/ask hold 1_000_183
    // distinct doubles in 100M rows).
    KE | KF => Enc::Plain,                                                      // see above: splitting the bytes loses with a codec
    KS if o.dict => Enc::Dict,                                                  // names repeat
    // KZ is computed (f64 days → ns), so the payload we would
    // sample is not the payload we write.
    KS | KZ => Enc::Plain,                                                      // many names without a dictionary; or fractions of a day
    _ => return pick_int(col, t, n, o.dict),                                    // whole numbers and times: look at some
  })                                                                            // `uint` columns never come here
}                                                                               // set_enc turns it into properties
/// Apply one column's encoding to the writer properties.  Dictionary
/// encoding is a MODE, not an encoding: with it on, the fallback
/// encoding is what arrow-rs uses once the dictionary outgrows its page
/// limit, and naming a dictionary encoding explicitly is rejected.
fn set_enc(b: parquet::file::properties::WriterPropertiesBuilder, name: &str,   // the encoding of one column, whatever the others have
  e: Enc,) -> parquet::file::properties::WriterPropertiesBuilder {              // the builder is passed on, as its methods want
  let p = ColumnPath::new(vec![name.to_string()]); let e = match e {            // a path of one name, as no column is nested
    Enc::Dict => return b.set_column_dictionary_enabled(p, true),               // plain when the dictionary grows too large
    Enc::Plain => Encoding::PLAIN,                                              // no dictionary
    Enc::Delta => Encoding::DELTA_BINARY_PACKED,                                // differences, packed
    Enc::Rle => Encoding::RLE,                                                  // runs of one value
  };                                                                            // Dict has left already
  b.set_column_dictionary_enabled(p.clone(), false).set_column_encoding(p, e)   // both for this column alone
}                                                                               // columns without a call keep the file's defaults
// ── L column → Arrow array ─────────────────────────────────────────────
/// The Arrow type each L column type is written as.  `sym_dict` picks
/// the SYMBOL spelling: the writer feeds arrow-rs a dictionary array
/// (no per-row string bytes), while the file's embedded Arrow schema
/// advertises plain Utf8 — the Parquet column is BYTE_ARRAY/String
/// either way, and readers should see a string column, not a
/// dictionary one.
pub(crate) fn arrow_type(t: i16, sym_dict: bool) -> Result<DataType, String> {  // or a type that Parquet has no form for
  Ok(match t {                                                                  // the one place that maps types on write
    KB => DataType::Boolean,                                                    // a bit for each row in the file
    KG => DataType::UInt8,                                                      // L's byte is 0 to 255
    KH => DataType::Int16,                                                      // also L's 0Nh, as a value
    KI | KM => DataType::Int32,                                                 // months have no type of their own in Parquet
    KJ => DataType::Int64,                                                      // the most common column
    KE => DataType::Float32,                                                    // L's real
    KF => DataType::Float64,                                                    // a double, with NaN for a null
    KS if sym_dict => DataType::Dictionary(Box::new(DataType::Int32),           // four bytes for each row, and each name once
      Box::new(DataType::Utf8),),                                               // the names themselves
    KS => DataType::Utf8,                                                       // what other readers see
    KD => DataType::Date32,                                                     // days from 1970, not 2000
    KU | KV | KT => DataType::Time32(TimeUnit::Millisecond),                    // Parquet has no time in minutes or seconds
    // KZ (f64 days since 2000) is WRITE-ONLY: emitted as
    // Timestamp[ns] so it reads back as KP.
    KP | KZ => DataType::Timestamp(TimeUnit::Nanosecond, None),                 // no time zone: L's times name none
    KN => DataType::Duration(TimeUnit::Nanosecond),                             // comes back only through the Arrow schema
    // guid: 16 bytes, annotated UUID by the field's extension type
    // (`field`), so other readers see a UUID column.
    KUU => DataType::FixedSizeBinary(16),                                       // Parquet's form for 16 bytes
    0 => return Err("nyi: list column".into()),                                 // text columns, tables in a table
    _ => return Err(format!("nyi: column type {t}")),                           // a type that L may add
  })                                                                            // `field` adds the marks that tell equal ones apart
}                                                                               // on read, `L_TYPE` and the Arrow schema undo it
/// The schema field for L column `nm` of type `t`.  A guid carries the
/// UUID extension (Parquet logical type UUID); a byte column carries
/// its L type under `L_TYPE`, because UINT_8 from any other writer
/// reads as short (it may hold nulls) while L's own reads back as byte.
/// Months use Int32 ordinals. Minutes and seconds use standard TIME with
/// a tag to recover the original L precision.
fn field(nm: &str, t: i16, sym_dict: bool) -> Result<Field, String> {           // the column in the file's schema
  let f = Field::new(nm, arrow_type(t, sym_dict)?, true);                       // every column may hold nulls
  Ok(match t {                                                                  // what the type alone does not say
    KUU => f.with_extension_type(Uuid),                                         // or readers see 16 bytes
    KG | KM | KU | KV => f.with_metadata(HashMap::from([(                       // so that .pq.read gives the same type
      crate::read::L_TYPE.to_string(), t.to_string(),)])),                      // our own reader looks for this key
    _ => f,                                                                     // the Arrow type says it all
  })                                                                            // other readers ignore a key they do not know
}                                                                               // the same field for every row group
/// The L payload `[src, src+n)` AS an Arrow values buffer — no copy at
/// all: the encoder reads the captured column storage directly.  Sound
/// because the SDK column handles and any copying-read allocations stay
/// live for the whole call,
/// and every array built from this is consumed by the task that built
/// it long before the call returns; the buffer's owner is a unit, so
/// dropping it frees nothing.  None when the payload is not aligned for
/// `T` (arrow ASSERTS on that) or is empty — the caller copies instead.
unsafe fn borrow_buf<T: ArrowNativeType>(src: *const T, n: usize,               // the caller keeps src alive and unchanged
) -> Option<ScalarBuffer<T>> {                                                  // None when Arrow could not read the lanes in place
  if n == 0 || src.align_offset(std::mem::align_of::<T>()) != 0 { return None; }// the caller copies
  let p = NonNull::new(src as *mut u8)?; let b = Buffer::from_custom_allocation(// dropping it frees nothing: the owner is `()`
    p,                                                                          // L's own address
    n * std::mem::size_of::<T>(), Arc::new(()),);                               // its length in bytes
  Some(ScalarBuffer::new(b, 0, n))                                              // as an array of T
}                                                                               // sound only inside this write
/// L payload → Arrow values buffer: BORROWED when the layouts allow it
/// (they do for every fixed-width L type), copied only as a fallback.
unsafe fn vals_of<T: ArrowNativeType>(src: *const T, n: usize,                  // borrow if we can, copy if we must
) -> ScalarBuffer<T> {                                                          // the same values either way
  match borrow_buf(src, n) {                                                    // borrowed if possible
    Some(b) => b,                                                               // nothing was copied
    None => ScalarBuffer::from(std::slice::from_raw_parts(src, n).to_vec(),),   // a copy, for lanes that are not aligned
  }                                                                             // the copy belongs to Arrow
}                                                                               // valid while L's column lives
/// L payload → Arrow primitive array with no L null sentinel: the captured
/// numeric lanes, no bitmap and no copy.
unsafe fn col_raw<A: ArrowPrimitiveType>(src: *const A::Native, n: usize,       // for the types where every value counts
) -> ArrayRef { Arc::new(PrimitiveArray::<A>::new(vals_of(src, n), None)) }     // no bitmap, and no look at a value
/// The null bitmap `valid` implies for `s`, or None when every value is
/// valid.  One pass, assembled a WORD at a time rather than a bit at a
/// time, and it never touches the values again after the caller's own
/// pass (or instead of it, when the values are borrowed).
fn null_bits<T>(s: &[T], mut valid: impl FnMut(&T) -> bool) ->                  // asked once a row, in order
  Option<NullBuffer> {                                                          // None: the column has no null
  let mut bits: Vec<u64> = Vec::with_capacity(s.len().div_ceil(64));            // one word for 64 rows
  let mut nulls = false;                                                        // most columns have none
  for c in s.chunks(64) {                                                       // a word of the bitmap
    let mut w = 0u64;                                                           // no row yet
    for (i, x) in c.iter().enumerate() { w |= (valid(x) as u64) << i; }         // one bit a row
    // A full chunk is all-valid iff every bit is set; the last one
    // only owns its own `c.len()` bits.
    nulls |= w != (!0u64 >> (64 - c.len()));                                    // ignore unused bits in the final word
    bits.push(w);                                                               // the word is complete
  }                                                                             // as many bits as rows
  nulls.then(|| {                                                               // a column without nulls gets no bitmap
    NullBuffer::new(BooleanBuffer::new(Buffer::from_vec(bits), 0, s.len(),))    // the last word may have bits past the end
  })                                                                            // bits is dropped if nothing was null
}                                                                               // `valid` ran once for each row, also when it pushes
/// L payload → Arrow primitive array.  With no epoch shift the values
/// are BORROWED — the encoder reads the captured numeric lanes and the only
/// thing allocated is the null bitmap, one pass over the source.  A
/// shift (KD/KP) is the one case that must materialize a transformed
/// copy, and then the copy and the bitmap come out of the SAME pass.
/// An all-valid column carries no bitmap at all.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // timed by --features hotpath
unsafe fn col_prim<A: ArrowPrimitiveType>(src: *const A::Native, n: usize,      // numbers and times, with their nulls
  sh: A::Native, valid: impl Fn(&A::Native) -> bool,) -> ArrayRef               // what to add to get to 1970, and what is no null
where                                                                           // the shift adds without a check
  A::Native: ArrowNativeTypeOp, {                                               // also zero, to see that nothing is added
  let s = std::slice::from_raw_parts(src, n);                                   // the rows of this task
  if sh.is_zero() {                                                             // the same epoch: the lanes go out as they are
    let nb = null_bits(s, &valid);                                              // the only memory that this branch takes
    return Arc::new(PrimitiveArray::<A>::new(vals_of(src, n), nb));             // two references, no copy of a value
  }                                                                             // dates and timestamps are left
  // ONE pass, deliberately: splitting it into a clean vectorizable
  // value pass plus a bitmap pass was measured on the mac and LOST —
  // 8M KP rows went 17.0 ms to 18.7-20.0 ms, because a second walk of
  // a column that does not fit L2 costs more memory traffic than the
  // vectorization saves.  It only pays where the encoder is CPU
  // bound, and with any codec behind it the write is bytes bound.
  let mut v: Vec<A::Native> = Vec::with_capacity(n);                            // the shifted copy
  let nb = null_bits(s, |&x| {                                                  // one pass makes the copy and the bitmap
    v.push(x.add_wrapping(sh));                                                 // a null's sum is never looked at
    valid(&x)                                                                   // null when the shifted value would not fit
  });                                                                           // the copy and its bitmap have the same length
  Arc::new(PrimitiveArray::<A>::new(ScalarBuffer::from(v), nb))                 // v becomes Arrow's memory without another copy
}                                                                               // the shift cannot wrap: such rows are null
/// The error for a value `v` of type `ty` that the file cannot hold.
fn outside(nm: &str, ty: i16, v: String) -> String {                            // v: as L prints it
  let of = if ty == KD { "a Parquet date" } else {                              // days in 32 bits: five million years
    "1707.09.22 to 2262.04.11, what L and Parquet both hold" };                 // L's first timestamp, and Parquet's last
  format!("pq_write: column {nm}: {v} is outside {of}") }                       // the user can see what to change
/// `a`, made from the lanes `s` of a column of type `ty`, if all of them are
/// between `low`, which is -0W, and `most`.  Those outside are nulls in `a`:
/// without a null there is nothing to look at.
fn fits<T: Copy + PartialOrd + Into<i64>>(s: &[T], low: T, most: T, ty: i16,    // most: the last lane that the file can hold
  nm: &str, a: ArrayRef) -> Result<ArrayRef, String> {                          // a again
  let bad = if a.null_count() == 0 { None }                                     // the usual case costs no second pass
    else { s.iter().find(|&&v| v > most || v == low) };                         // L's null is one below low
  match bad {                                                                   // the first one
    None => Ok(a),                                                              // each null in a is one in L
    Some(&v) => Err(outside(nm, ty, shown(ty, v.into()))), } }                  // nothing is written
/// Hash for INTERNED POINTER keys: one multiply by the 64-bit golden
/// ratio plus a xor-shift, so the aligned (hence constant) low bits of
/// a symbol pointer still spread across hashbrown's bucket index.
/// SipHash — the default — would cost more than the work it guards.
#[derive(Default)]                                                              // starts at zero, as a hasher must
struct PtrHash(u64);                                                            // the hash so far
impl Hasher for PtrHash {                                                       // made for one address
  #[inline]                                                                     // it runs once for each name in a row
  fn write_usize(&mut self, v: usize) {                                         // the address of a name
    let h = (v as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);                     // golden ratio: neighbours land far apart
    self.0 = h ^ (h >> 32);                                                     // the high half moves down
  }                                                                             // finish has nothing left to do
  // Never used (the only key type is usize) but the trait demands it.
  fn write(&mut self, bytes: &[u8]) {                                           // a key is one number, so a shift does
    for &b in bytes {                                                           // the trait asks for it, no key uses it
      self.0 = (self.0 ^ b as u64).wrapping_mul(0x0100_0000_01B3);              // FNV-1a's step, for a caller that may come
    }                                                                           // the state carries over if write is called again
  }                                                                             // no key of this file comes here
  #[inline]                                                                     // a load of one field
  fn finish(&self) -> u64 { self.0 }                                            // the map asks once for each key
}                                                                               // good enough for addresses, and for nothing else
type PtrMap = HashMap<usize, i32, BuildHasherDefault<PtrHash>>;                 // the address of a name to its number
/// Symbol slice → `DictionaryArray<Int32>`: the L symbols are interned,
/// so pointer equality IS string equality.  Each distinct pointer is
/// resolved once (strlen + utf8 check) and lands in the dictionary; the
/// per-row work is one integer-hashed lookup and one i32 store, never a
/// string hash or a byte copy.  A name that is not UTF-8 is an error:
/// Parquet text cannot hold it, and a null in its place would lose it.
fn col_sym(names: &[l::Sym<'_>], nm: &str) -> Result<ArrayRef, String> {        // the names of one row group as a dictionary; nm: the column
  let n = names.len(); let mut ids: PtrMap = PtrMap::default();                 // equal names share an address in L
  let mut vals: Vec<&str> = Vec::new();                                         // the dictionary, first seen first
  let mut keys: Vec<i32> = Vec::with_capacity(n);                               // one code for each row
  // A symbol column is routinely CLUSTERED — sorted by sym, or
  // partitioned by it — and a run of one pointer has one answer, so
  // the run's second row onward costs a compare instead of a probe.
  let mut last = (usize::MAX, 0i32);                                            // usize::MAX is no pointer
  for symbol in names {                                                         // row by row
    let bytes = symbol.as_bytes().ctx("pq_write: symbol")?;                     // L's own bytes, not a copy
    let p = bytes.as_ptr() as usize; if p != last.0 {                           // a name that repeats needs no lookup
      let id = match ids.entry(p) {                                             // met earlier in this group?
        Entry::Occupied(e) => *e.get(),                                         // it has its code
        Entry::Vacant(e) => {                                                   // a new name
          vals.push(std::str::from_utf8(bytes).map_err(|_| format!(             // its number is its place
            "pq_write: column {nm}: {:?} is not UTF-8",                         // Parquet text must be
            String::from_utf8_lossy(bytes)))?);                                 // what can be shown of it
          *e.insert(vals.len() as i32 - 1) } };                                 // codes count from 0
      last = (p, id); }                                                         // names often repeat in the next row
    keys.push(last.1);                                                          // the code of this row
  }                                                                             // as many codes as rows
  let k = Int32Array::new(ScalarBuffer::from(keys), None);                      // the numbers; every row has a name
  let v: ArrayRef = Arc::new(StringArray::from(vals));                          // each name once
  Ok(Arc::new(DictionaryArray::new(k, v)))                                      // Arrow encodes it without looking at the rows' text
}                                                                               // the dictionary is made anew for each group
/// One L column's rows `[off, off+n)` → Arrow array of `arrow_type`.
/// Slicing is pointer arithmetic on the captured lanes, so a task touches
/// only its own rows and nothing is built for the table as a whole.
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // timed by --features hotpath
unsafe fn col_to_arrow(col: &InputColumn<'_>, off: usize, n: usize, nm: &str,   // the rows of one task as an Arrow array
) -> Result<ArrayRef, String> {                                                 // what the encoder takes
  let t = col.ty;                                                               // L's own number for the type
  Ok(match t {                                                                  // borrowed where the bits agree, built where not
    KB => {                                                                     // bytes to bits
      let s = col.lanes::<u8>().add(off);                                       // L holds a boolean in a byte
      let bb = BooleanBuffer::collect_bool(n, |i| unsafe { *s.add(i) != 0 });   // any byte but 0 is true
      Arc::new(BooleanArray::new(bb, None))                                     // booleans are always valid on write
    }                                                                           // L has no null boolean
    // KG/KE have no null sentinel at this boundary and KH's is
    // asymmetric: all three write fully valid (f32 NaN and 0Nh
    // alike go out as VALUES, no null scan), while a Parquet Int16
    // null still reads back as 0Nh.
    KG => col_raw::<UInt8Type>(col.lanes::<u8>().add(off), n),                  // no bitmap, and nothing is scanned
    KH => col_raw::<Int16Type>(col.lanes::<i16>().add(off), n),                 // 0Nh is written as -32768
    KE => col_raw::<Float32Type>(col.lanes::<f32>().add(off), n),               // 0Ne is written as a NaN
    KI | KM => col_prim::<Int32Type>(col.lanes::<i32>().add(off), n, 0,         // the null is the lowest int
      |&x| x != NI),                                                            // 0Ni, or 0Nm
    KJ => col_prim::<Int64Type>(col.lanes::<i64>().add(off), n, 0, |&x| x       // the null is the lowest long
      != NJ),                                                                   // what else is there is data
    // f64: NaN IS the L float null → Parquet null.
    KF => {                                                                     // every NaN is a null
      col_prim::<Float64Type>(col.lanes::<f64>().add(off), n, 0., |x| {         // a double needs no shift
        !x.is_nan()                                                             // also a NaN that L did not make
      })                                                                        // infinities are values
    }                                                                           // the lanes are borrowed
    KS => col_sym(&col.symbols(off, n)?, nm)?,                                  // a dictionary of the names
    KD => {                                                                     // days from 1970
      // A date or a time that the file cannot hold, an infinity among them,
      // is an error: a null in its place would be silent.
      let (p, most) = (col.lanes::<i32>().add(off), i32::MAX - DAY2000);        // the largest dates would wrap
      fits(std::slice::from_raw_parts(p, n), NI + 1, most, KD, nm,              // only 0Nd may be a null in the file
        col_prim::<Date32Type>(p, n, DAY2000, |&x| x > NI + 1 && x <= most))?   // 10957 days are added to each
    }                                                                           // the array goes to the encoder
    KU | KV => {                                                                // a TIME in milliseconds
      let source = std::slice::from_raw_parts(col.lanes::<i32>().add(off), n);  // L holds minutes or seconds here
      let scale = clock_unit_millis(t);                                         // 60000 or 1000
      let time: Option<Time32MillisecondArray> = source.iter().map(|&value| {   // the first bad value ends it
          if value == NI {                                                      // 0Nu or 0Nv
            Some(None)                                                          // a null
          } else {                                                              // a time that may be out of range
            value.checked_mul(scale)                                            // an int of minutes may not fit in milliseconds
              .filter(|millis| (0..MILLIS_PER_DAY).contains(millis)).map(Some)  // Parquet's TIME ends before 24:00
          }                                                                     // None here fails the whole column
        }).collect();                                                           // None: a value outside of the day
      Arc::new(time.ok_or(concat!(                                              // the write stops
          "type: Parquet TIME requires minutes and seconds ", "within one day", // and nothing is lost in silence
        ),)?)                                                                   // names the rule, as the value alone would not help
    }                                                                           // the `L_TYPE` mark brings minutes back
    KT => col_prim::<Time32MillisecondType>(col.lanes::<i32>().add(off),        // milliseconds already
      n, 0, |&x| x != NI,),                                                     // 0Nt
    KP => {                                                                     // nanoseconds
      let (p, most) = (col.lanes::<i64>().add(off), i64::MAX - NS2000);         // past 2262 there is no such number
      fits(std::slice::from_raw_parts(p, n), NJ + 1, most, KP, nm,              // only 0Np may be a null in the file
        col_prim::<TimestampNanosecondType>(p, n, NS2000,                       // from 1970
          |&x| x > NJ + 1 && x <= most))?                                       // -0Wp would be a day of 1707
    }                                                                           // the array goes to the encoder
    // Duration keeps raw ns.  Parquet has no duration logical type;
    // arrow-rs stores Int64 plus the embedded Arrow schema, so
    // Arrow readers, this crate too, restore
    // Duration[ns] and L reads it back as KN.
    KN => col_prim::<DurationNanosecondType>(col.lanes::<i64>().add(off),       // no epoch
      n, 0, |&x| x != NJ,),                                                     // 0Nn
    KZ => {                                                                     // days with a fraction
      let s = col.lanes::<f64>().add(off);                                      // days with a fraction, from 2000
      let a: TimestampNanosecondArray = (0..n).map(|i| {                        // as whole ns from 1970
          let v = *s.add(i); let u = v * 86_400e6;                              // microseconds, with a fraction
          let u = (u + if u < 0. { -0.5 } else { 0.5 }).trunc();                // to a whole one, as L's cast to a timestamp does
          if v.is_nan() { return Ok(None); }                                    // 0Nz is the only null
          (u as i64).checked_mul(1000).and_then(|v| v.checked_add(NS2000))      // a float past the range is the largest long: None, too
            .map(Some).ok_or_else(|| outside(nm, KZ, match v {                  // the first one that has no such number
              f64::INFINITY => "0Wz".into(), f64::NEG_INFINITY => "-0Wz".into(),// as L prints them
              _ if v.abs() < 1e9 => date(v.floor() as i64),                     // the day says enough
              _ => format!("{v:e} days from 2000"), }))                         // no calendar goes that far
        }).collect::<Result<_, String>>()?;                                     // nothing is written
      Arc::new(a)                                                               // comes back as timestamps, not as datetimes
    }                                                                           // L no longer needs the fraction of a day here
    // guid: 16 bytes a row; the zero guid (0Ng) is the null.
    KUU => {                                                                    // 16 bytes a row
      let s = std::slice::from_raw_parts(col.lanes::<u8>().add(16 * off),       // L keeps a guid's bytes in the file's order
        16 * n);                                                                // without gaps between them
      let nb = NullBuffer::from(s.chunks_exact(16)                              // the zero guid is the null
          .map(|g| g.iter().any(|&b| b != 0)).collect::<Vec<bool>>(),);         // any byte but zero
      Arc::new(FixedSizeBinaryArray::try_new(16, Buffer::from_slice_ref(s),     // a copy: the array wants bytes that it owns
          Some(nb),).map_err(|e| format!("pq_write: guid: {e}"))?,)             // cannot happen: the length is right
    }                                                                           // the name of the type is in `field`
    0 => return Err("nyi: list column".into()),                                 // text columns, tables in a table
    _ => return Err(format!("nyi: column type {t}")),                           // a type that L may add
  })                                                                            // new types need a line here and in arrow_type
}                                                                               // the caller encodes it and drops it
// ── footer metadata ────────────────────────────────────────────────────
/// base64 (standard alphabet, padded) — the ARROW:schema key-value
/// encoding.  Hand-rolled to keep the dependency set at arrow+parquet.
fn b64(data: &[u8]) -> String {                                                 // the footer holds text, not bytes
  const A: &[u8; 64] =                                                          // the letters
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";        // standard base64 alphabet
  let mut out = String::with_capacity(data.len().div_ceil(3) * 4);              // four letters for three bytes
  for ch in data.chunks(3) {                                                    // three bytes are four letters
    let b = [ch[0], *ch.get(1).unwrap_or(&0), *ch.get(2).unwrap_or(&0)];        // a missing byte counts as 0
    let w = u32::from_be_bytes([0, b[0], b[1], b[2]]);                          // 24 bits
    for k in 0..4 {                                                             // six bits a letter
      out.push(if k <= ch.len() {                                               // one byte gives 2 letters, two give 3
        A[(w >> (18 - 6 * k) & 63) as usize] as char                            // the letter for six bits
      } else {                                                                  // the group was short
        '='                                                                     // fills up the last four
      });                                                                       // always four signs
    }                                                                           // one group is out
  }                                                                             // only the last group can be short
  out                                                                           // as the format's metadata wants it
}                                                                               // plain ASCII, as the footer wants
/// The ARROW:schema footer metadata ArrowWriter would have embedded:
/// length-prefixed legacy-IPC schema message, base64'd.  Readers use it
/// to restore Arrow-level types Parquet cannot express (Duration → KN).
fn arrow_schema_meta(schema: &Schema) -> KeyValue {                             // what Parquet cannot say about our columns
  let gen = IpcDataGenerator::default();                                        // writes an Arrow schema as bytes
  let mut track = DictionaryTracker::new(true); let msg = gen                   // the schema alone, no dictionaries
    .schema_to_bytes_with_dictionary_tracker(schema, &mut track,                // the call wants a tracker even without dictionaries
      &IpcWriteOptions::default(),).ipc_message;                                // Arrow's own defaults
  let mut buf = Vec::with_capacity(msg.len() + 8);                              // 8: the mark and the length
  buf.extend_from_slice(&[255, 255, 255, 255]);                                 // marks the length that follows as a 32-bit one
  buf.extend_from_slice(&(msg.len() as u32).to_le_bytes());                     // Arrow's messages are little-endian
  buf.extend_from_slice(&msg);                                                  // the schema itself
  KeyValue::new(ARROW_SCHEMA_META_KEY.to_string(), b64(&buf))                   // under the key that Arrow's readers ask for
}                                                                               // the only key we add
// ── the (row group × column) tasks ─────────────────────────────────────
enum Chunk { Arrow(ArrowColumnChunk), Flat(fast::Chunk), }                      // a chunk ready for the file, from either encoder
/// The file a write appends to, lent to whichever worker holds `open`.
struct Fw(*mut SerializedFileWriter<BufWriter<Out>>);                           // a pointer, because it crosses threads
unsafe impl Send for Fw {}                                                      // one worker at a time, under the lock
type Open<'a> = Lock<(Fw, Option<SerializedRowGroupWriter<'a, BufWriter<        // the file and the group that is being written
  Out>>>)>;                                                                     // at most one group is open, as the file is written in order
/// Append every chunk next in order that is ready, then look again for one
/// deposited while the lock was held.  The ONE hand-off between workers:
/// a chunk deposited under its slot's Lock, taken here under the same Lock
/// and appended under `open`, a Lock too (fdi/shared/pool.rs: why not std's).
fn append_due(open: &Open<'_>, slots: &[Lock<Option<Chunk>>], done:             // any worker may call it, at any time
  &AtomicUsize, waiting: &AtomicUsize, nc: usize) -> Result<(), String> {       // done: chunks in the file; waiting: chunks that are not
  let ready = |i: usize| slots.get(i).and_then(|s| s.with(true, |c| c           // is the next chunk there?
    .is_some())) == Some(true);                                                 // locked, so a chunk is seen whole or not at all
  loop {                                                                        // a chunk may arrive between the last look and the unlock
    let held = open.with(false, |(fwp, rgw)| -> Result<(), String> {            // None if another worker holds the lock
    while let Some(chunk) = slots.get(done.load(Acquire)).and_then(|s| s        // the holder
      .with(true, Option::take).flatten()) {                                    // taken out, so its memory goes after the append
      let w = match rgw {                                                       // the group that is open
        Some(w) => w,                                                           // go on in it
        None => rgw.insert(unsafe { &mut *fwp.0 }.next_row_group()              // or open the next
          .ctx("pq_write")?),                                                   // the disk may be full
      };                                                                        // a group opens with its first chunk
      match chunk {                                                             // how it was encoded
        Chunk::Arrow(chunk) => chunk.append_to_row_group(w),                    // it has its own way to write its pages
        Chunk::Flat(fast::Chunk(data, result)) => w.append_column(              // by fast.rs
          &data, result),                                                       // its bytes, and what the footer must know of them
      }.ctx("pq_write")?;                                                       // the disk may be full
      waiting.fetch_sub(1, Relaxed);                                            // atomically reduce the count
      if done.fetch_add(1, Release) % nc == nc - 1 {                            // the last column
        rgw.take().map_or(Ok(()), |w| w.close().map(drop)).ctx("pq_write")?;    // closes the group
      }                                                                         // a reader finds the group only once it is closed
    }                                                                           // the next chunk is not ready
    Ok(()) });                                                                  // the lock is free again after this
    match held { Some(r) => r?, None => return Ok(()) }                         // None: another worker appends
    if !ready(done.load(Acquire)) { return Ok(()) }                             // deposited while we held it?
  }                                                                             // only the holder can go round again
}                                                                               // no worker waits here
/// Encode cycles a payload byte, by codec, measured on one cpu: the 5e6-row
/// five-column table (36 B a row) wrote in 156 ms plain and 237 ms zstd,
/// about 4 and 6 cycles a byte.  Others take zstd's until measured.
fn encode_price(c: Compression) -> u64 {                                        // so that L gives small writes few threads
  if c == Compression::UNCOMPRESSED { 4 } else { 6 }                            // zstd's work comes on top of ours
}                                                                               // a guess is enough: it only sets the width
/// Write L table `tbl` → Parquet at `path` with `opts` (see `parse_opts`).
pub fn write_table(ctx: &l::Ctx, tbl: ValRef<'_>, path: &str,                   // the whole of .pq.write
  opts: Option<ValRef<'_>>,) -> Result<(), String> {                            // the file is there, or an error and no file
  let mut o = parse_opts(ctx, opts)?;                                           // a wrong option must not touch the file
  let info = tbl.info().ctx("pq_write: table")?;                                // the kind and the count of rows
  if info.kind != l::sys::L_TABLE {                                             // also a keyed one, which is a dictionary
    return Err("pq_write: not a table".into());                                 // also a keyed one
  }                                                                             // rows and columns are fixed from here on
  let (names, columns) = ctx.parts(tbl).ctx("pq_write: table")?;                // columns by name
  let nc = names.info().ctx("pq_write: columns")?.len as usize;                 // may be 0: a table without columns
  let names = read_symbols(names.as_ref(), nc)?; let values = (0..nc)           // the names as bytes
    .map(|i| ctx.item(columns.as_ref(), i).ctx("pq_write: column"))             // column i of the table, in the order of the names
    .collect::<Result<Vec<_>, _>>()?;                                           // values holds them until the write ends
  let nrows = info.len as usize;                                                // the same in every column
  let cols = values.iter().map(|value| InputColumn::new(value.as_ref(), nrows)) // reading them needs no L thread
    .collect::<Result<Vec<_>, _>>()?;                                           // a column that cannot be read stops it here
    // Schemas: `wf` is what the writer encodes (symbols as
    // dictionary arrays), `mf` is what the file advertises.
    let mut wf = Vec::with_capacity(nc); let mut mf = Vec::with_capacity(nc);   // they differ in symbols alone
    let mut props = WriterProperties::builder().set_compression(o.comp)         // for all columns
      .set_dictionary_enabled(o.dict).set_max_row_group_size(o.rg)              // pick may switch single columns off
      .set_statistics_enabled(if o.stats {                                      // for all columns alike
        EnabledStatistics::Chunk                                                // for each chunk; none by page
      } else {                                                                  // the caller wants none
        EnabledStatistics::None                                                 // a file without min and max
      });                                                                       // columns now set only their encoding
    let mut row = Vec::with_capacity(nc);                                       // payload bytes a row, by column
    let mut seen: HashSet<&str> = HashSet::with_capacity(nc);                   // names met so far
    for (name, col) in names.into_iter().zip(&cols) {                           // in the table's order
      let nm = std::str::from_utf8(name).map_err(|_|                            // names of L can hold any bytes
        "pq_write: column name utf8")?;                                         // not text
      if !seen.insert(nm) {                                                     // most readers refuse such a file
        return Err(format!("pq_write: duplicate column {nm}"));                 // Parquet finds columns by name
      }                                                                         // a reader could reach only one of the two
      let t = col.ty;                                                           // decides the type and the encoding
      // nullable=true unconditionally: L cannot promise absence
      // of sentinels, and readers treat it as "may contain".
      if let Some(uint) = o.uint.remove(nm) {                                   // removed, so what is left names no column
        if !matches!(t, KG | KH | KI | KJ) && !(uint ==                         // text of digits is an unsigned number too, floats are not
          DataType::UInt64 && t == KS) {                                        // names of digits are fine for UInt64 alone
          return Err(format!(                                                   // a float, a date and so on
    "pq_write: unsigned column {nm} requires integers or UInt64 decimal text"));// the column that cannot
        }                                                                       // the type holds what the column has
        let output = Field::new(nm, uint, true);                                // without L's mark: it reads back by its unsigned type
        wf.push(output.clone());                                                // the field as it is encoded
        mf.push(output);                                                        // and as readers see it: the same
        props = set_enc(props, nm, Enc::Plain);                                 // the sample would see signed values
      } else {                                                                  // the usual column
        wf.push(field(nm, t, true)?);                                           // names as a dictionary
        mf.push(field(nm, t, false)?);                                          // readers see text
        props = set_enc(props, nm, unsafe { pick(col, t, nrows, &o)? });        // looks at a sample of its values
      }                                                                         // one property set for each column, by name
      // Bytes one row of this column occupies, for the in-flight
      // budget below: a symbol is its pointer and its name, the names
      // priced from 1,024 rows sampled over the column.
      row.push(crate::ffi::width(t) as u64 + if t == KS && nrows > 0 {          // a name's own bytes come on top of its pointer
        let s = (0..16).flat_map(|k| col.symbols(k * (nrows - 1) / 15,          // 16 places over the whole column
          64.min(nrows - k * (nrows - 1) / 15)).unwrap_or_default())            // 64 names at each, fewer at the end
          .map(|n| n.as_bytes().map_or(0, |b| b.len() + 1) as u64)              // 1 for the NUL that ends a name in L
          .collect::<Vec<_>>();                                                 // a list, as sum and count are both wanted
        s.iter().sum::<u64>() / s.len().max(1) as u64                           // max(1): the sample may be empty
      } else { 0 });                                                            // a fixed width says it all
    }                                                                           // the budget and the schema are complete
    if let Some(name) = o.uint.keys().min() {                                   // the first by name, so the message is always the same
      return Err(format!("pq_write: unknown unsigned column {name}"));          // a name that is no column of the table
    }                                                                           // every wish of `uint` was met
    let schema = Arc::new(Schema::new(wf)); let props = Arc::new(props          // both go to every worker
        .set_key_value_metadata(Some(vec![arrow_schema_meta(&Schema::new(mf),   // mf: symbols as plain text
        )])).build(),);                                                         // the properties cannot change after this
    let pq_schema = ArrowSchemaConverter::new()                                 // the file's schema
      .with_coerce_types(props.coerce_types()).convert(&schema)                 // the same choice as below, or the two schemas would differ
      .ctx("pq_write")?;                                                        // a type that it cannot say
    if nrows.div_ceil(o.rg) > i16::MAX as usize {                               // the format counts them in 16 bits
      return Err(format!("pq_write: {} row groups, and a file holds 32767; {}", // before any work, not at the end of it
        nrows.div_ceil(o.rg), "write more rows a group: opt `rg"));             // what to do
    }                                                                           // a file can have all its groups
    // Build beside the target, never on it: the reader sees either
    // the previous file or the finished one, never a prefix of this
    // one.
  crate::splay::replace_file("pq_write", path, |file| {                         // a crash leaves the old file, and nothing half written
    let mut fw = SerializedFileWriter::new(                                     // the file and its footer
      BufWriter::with_capacity(WRITE_BUF, file), pq_schema.root_schema_ptr(),   // 1 MiB before each write to the disk
      props.clone(),).ctx("pq_write")?;                                         // writes the first four bytes
    // Tasks (`rg * nc + col`) are claimed IN ORDER from one cursor, a
    // range a task, at whatever width L runs.  A worker encodes its task,
    // deposits the chunk, and appends every chunk next in (row group,
    // column) order while it is still in cache: no wave holds one back.
    // The append is the one serial step, so encoding further ahead than
    // it buys nothing: a task starts only while the finished chunks that
    // wait are no more than the tasks still encoding, and memory holds
    // about twice the tasks running, whatever the width.
    let nrg = nrows.div_ceil(o.rg); let ntasks = nrg * nc;                      // the last group may be short
    let payload: u64 = (0..ntasks).map(|i| row[i % nc] * o.rg.min(nrows - i     // the bytes of all rows of all columns
      / nc * o.rg) as u64).sum();                                               // par sets its width by it
    let one = schema.fields().iter().map(|f| {                                  // a writer's own schema, for
      let s = Arc::new(Schema::new(vec![f.clone()]));                           // the chunks fast:: cedes
      ArrowSchemaConverter::new().with_coerce_types(props.coerce_types())       // as for the whole file above
        .convert(&s).map(|d| (d, s)).ctx("pq_write") })                         // a schema with one column, for its writer
      .collect::<Result<Vec<_>, _>>()?;                                         // made once, shared by all groups
    // SAFETY: fw stays put and is touched only through `open` until every
    // row group writer it lends is closed (all are once the last chunk is
    // in); one appender at a time holds that lock.
    let open = Lock::new((Fw(&mut fw), None));                                  // file, row group writer
    let slots: Vec<Lock<Option<Chunk>>> = (0..ntasks).map(|_| Lock::new(        // a place for each finished chunk
      None)).collect();                                                         // not finished
    let (cursor, done) = (AtomicUsize::new(0), AtomicUsize::new(0));            // claimed; appended
    let waiting = AtomicUsize::new(0);                                          // finished, not yet appended
    let running = AtomicUsize::new(0);                                          // claimed, not yet finished
    let failed = AtomicBool::new(false);                                        // a worker has stopped with an error
    let gate = crate::pool::Gate::new();                                        // a waiter sleeps until `done` moves
    let drain = || { let d = done.load(Acquire); let r = append_due(&open,      // append what is due, and tell the others
      &slots, &done, &waiting, nc); if done.load(Acquire) != d {                // wake blocked workers when append progress changes
      gate.open() } r };                                                        // they sleep until the append moves
    let behind = |t: usize| t > done.load(Acquire) && waiting.load(Relaxed)     // too many chunks wait for the append
      > running.load(Relaxed) && !failed.load(Relaxed);                         // as many as are being encoded is enough
    // A worker that leaves by an error or a panic stops the others: its
    // guard marks the write failed and wakes the sleepers, unless the
    // worker ended clean (every exit, `?` and unwind alike).
    struct Leave<'g>(&'g AtomicBool, &'g crate::pool::Gate, bool);              // on every way out of a worker
    impl Drop for Leave<'_> {                                                   // also on a panic
      fn drop(&mut self) { if !self.2 { self.0.store(true, Relaxed);            // true only after a clean end
        self.1.open(); } }                                                      // sleepers look at `failed` and leave
    }                                                                           // so no worker waits for a chunk that never comes
    crate::pool::par(ctx, ntasks.max(1), payload * encode_price(o.comp),        // a table without rows still gets one task
      |_| { let mut leave = Leave(&failed, &gate, false);                       // not done yet
      let r = (|| -> Result<(), String> {                                       // so that ? leaves the closure, not the worker
      let mut sc = fast::Scratch::default();                                    // a worker's buffers: this write
      loop {                                                                    // one task each time
      let t = cursor.fetch_add(1, Relaxed);                                     // no two workers get the same one
      if t >= ntasks { return Ok(()) }                                          // failed: seen below
      while behind(t) {                                                         // the append is behind: help it,
        drain()?;                                                               // then sleep until it moves
        gate.wait(|| behind(t));                                                // (the task at `done` never waits)
      }                                                                         // t is close enough to the append now
      if failed.load(Relaxed) { return Ok(()) }                                 // another worker failed, and its error is reported
      running.fetch_add(1, Relaxed);                                            // before the encoding, so `behind` counts it
      #[cfg(feature = "fail_probe")]                                            // test only: a worker
      if t == 37 { panic!("fail_probe: task 37") }                              // that never deposits
      encode(&cols, &schema, &pq_schema, &one[t % nc], &props, nc, nrows,       // encode a column chunk
        o.rg, t, &mut sc).and_then(|chunk| {                                    // an error leaves by the ? below
        waiting.fetch_add(1, Relaxed);                                          // it has a slot, but not yet a place in the file
        running.fetch_sub(1, Relaxed);                                          // the encoding is over
        slots[t].with(true, |s| *s = Some(chunk));                              // counted before it is seen
        drain() })?;                                                            // whoever holds the lock appends it for us
      } })();                                                                   // the worker's result
      leave.2 = r.is_ok();                                                      // true: the others go on
      r })?;                                                                    // par gives back one worker's error
    drain()?;                                                                   // the last chunk may have come after the last look
    if done.load(Acquire) != ntasks {                                           // fewer would be a file with a hole
      return Err("pq_write: a chunk was not appended".into());                  // a fault of ours
    }                                                                           // every group is closed as well
    let out = fw.into_inner().ctx("pq_write")?;                                 // the footer
    out.into_inner().ctx("pq_write").map(|f| ((), f))                           // the last byte was handed to the system
  })                                                                            // synced and renamed: a reader never sees a prefix of it
}                                                                               // on an error the temporary file is gone
/// Encode task `i` (row group i / nc, column i % nc) with its writer.
#[allow(clippy::too_many_arguments)]                                            // they are what one task needs
#[cfg_attr(feature = "hotpath", hotpath::measure)]                              // timed by --features hotpath
fn encode<'a>(cols: &[InputColumn<'a>], schema: &SchemaRef,                     // runs on a worker, for one column of one group
  pq: &parquet::schema::types::SchemaDescriptor,                                // the file's schema, for fast.rs
  one: &(parquet::schema::types::SchemaDescriptor, SchemaRef),                  // this column's own schema, for Arrow
  props: &Arc<WriterProperties>, nc: usize, nrows: usize, rg: usize, i: usize,  // nc columns, nrows rows, rg rows in a group; i counts the tasks
  sc: &mut fast::Scratch<'a>,) -> Result<Chunk, String> {                       // the encoded column of one group
  let (g, c) = (i / nc, i % nc); let off = g * rg;                              // the group, the column, the first row
  let len = rg.min(nrows - off); let source = &cols[c];                         // the last group is shorter
  let window = source.window(off, len)?;                                        // a stored column is copied out for these rows
  let (column, off) = window.as_ref().map_or((source, off), |window| (          // a window begins at row 0
    window, 0));                                                                // its first row is ours
  let field = schema.field(c); let a = unsafe {                                 // lives until the column is encoded
    match field.data_type() {                                                   // what the file holds
      DataType::UInt8 if column.ty != KG =>                                     // a byte is unsigned already and goes the usual way
        unsigned_array::<UInt8Type>(column, off, len, field)?,                  // a value outside 0 to 255 stops the write
      DataType::UInt16 => unsigned_array::<UInt16Type>(column,                  // outside 0 to 65535 as well
        off, len, field)?,                                                      // the field gives the name for a message
      DataType::UInt32 => unsigned_array::<UInt32Type>(column,                  // a long column narrows here
        off, len, field)?,                                                      // a negative number has no place in it
      DataType::UInt64 if column.ty == KS => unsigned_text(                     // digits in names, up to 2^64
        column, off, len, field)?,                                              // an empty name is a null
      DataType::UInt64 => unsigned_array::<UInt64Type>(column,                  // from longs, so only the lower half
        off, len, field)?,                                                      // values that fit are copied
      _ => {                                                                    // every column without `uint`
        if let Some(chunk) = fast::try_encode(column, off, len,                 // None: it has nulls, or no fast form
        pq.column(c), props, sc)? { return Ok(Chunk::Flat(chunk)); }            // cheaper: no Arrow array is built
        col_to_arrow(column, off, len, field.name())?                           // the general way
      }                                                                         // a is an Arrow array of one group
    }                                                                           // all arms give one array
  };                                                                            // an unaligned or shifted column was copied, others borrowed
  // Only a chunk fast:: ceded builds an Arrow writer, its column's own.
  let mut w = get_column_writers(&one.0, props, &one.1).ctx("pq_write")?        // Arrow's encoder
    .pop().ok_or("pq_write: column writer")?;                                   // cannot happen: one column has one
  for leaf in                                                                   // one array may hold several columns if it is nested
    compute_leaves(field, &a).ctx("pq_write")? {                                // one leaf, as no column is nested
    w.write(&leaf).ctx("pq_write")?;                                            // encodes page by page
  }                                                                             // only one, so this ran once
  w.close().ctx("pq_write").map(Chunk::Arrow)                                   // compresses the last page
}                                                                               // a chunk without a tie to the file yet
