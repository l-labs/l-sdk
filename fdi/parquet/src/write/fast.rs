//! Flat, all-valid chunks do not need Arrow's row-wise definition levels
//! or a second pass through the encoder's byte-array interner. Keep the
//! Parquet page writer, metadata, and compression from arrow-rs.
use super::{Ctx, InputColumn, PtrMap, KS, KI, KJ, KF, KP, NI, NJ, NS2000};      // the writer's column, types and nulls
use bytes::Bytes;                                                               // how the crate takes a finished page
use parquet::basic::{Encoding, PageType};                                       // what a page header states
use parquet::column::page::{CompressedPage, Page, PageWriter};                  // a page as the crate's page writer wants it
use parquet::column::writer::ColumnCloseResult;                                 // a chunk's record for the row group
use parquet::compression::{create_codec, Codec, CodecOptions};                  // the same codecs as the Arrow way
use parquet::data_type::{ByteArray, Int64Type};                                 // types of the statistics and of the DELTA encoder
use parquet::encoding::{get_encoder, Encoder};                                  // only DELTA uses the crate's encoder
use parquet::file::metadata::ColumnChunkMetaData;                               // the footer's record of the chunk
use parquet::file::properties::{EnabledStatistics, WriterProperties};           // the choices that write.rs made for each column
use parquet::file::statistics::Statistics;                                      // smallest and largest value for the footer
use parquet::file::writer::{SerializedPageWriter, TrackedWrite};                // writes page headers, and counts bytes as it goes
use parquet::format::{OffsetIndex, PageLocation};                               // where the pages lie, so readers can take a few
use parquet::schema::types::ColumnDescPtr;                                      // the column's name and place in the schema
pub(super) struct Chunk(pub(super) Bytes, pub(super) ColumnCloseResult);        // its bytes, and what the footer says of it
const PAGE_ROWS: usize = 65_536;                                                // fewer than Arrow puts in a batch of its own
const MIN_ROWS: usize = 8192;                                                   // below this the pages' fixed cost decides
fn varint(mut n: usize, out: &mut Vec<u8>) {                                    // LEB128, as headers of runs need it
  while n >= 128 {                                                              // 128 and up need another byte
    out.push((n as u8) | 128);                                                  // seven bits, and more to come
    n >>= 7;                                                                    // the low bits go first
  }                                                                             // n fits in seven bits now
  out.push(n as u8);                                                            // the last ones
}                                                                               // the reader's varint in read.rs is its inverse
/// Eight ids of W bits are W bytes: W fixed at compile time, every width
/// 1..=16 a u16 id can need; the last group may hold fewer than eight.
fn packed<const W: usize>(ids: &[u16], out: &mut Vec<u8>) {                     // bit packing, least significant bit first
  for lanes in ids.chunks(8) {                                                  // eight ids are W bytes
    let mut bits = 0u128;                                                       // the bits of eight ids
    for (i, &lane) in lanes.iter().enumerate() {                                // the first id in the lowest bits
      bits |= (lane as u128) << (i * W);                                        // pack each code at its fixed bit offset
    }                                                                           // the last group may leave high bits 0
    out.extend_from_slice(&bits.to_le_bytes()[..W]);                            // W whole bytes, also for a short last group
  }                                                                             // no padding between the groups
}                                                                               // the reader knows the count from the page
fn encode_ids(ids: &[u16], width: u32, out: &mut Vec<u8>) {                     // one run, or bit packed groups; never a mix
  out.push(width as u8);                                                        // a data page begins with the width
  if let Some((&first, rest)) = ids.split_first() {                             // an empty page needs neither form
    if rest.iter().all(|&id| id == first) {                                     // one id all along
      varint(ids.len() * 2, out);                                               // low zero bit identifies an RLE run
      out.extend_from_slice(&first.to_le_bytes()[..width.div_ceil(8) as         // the id once, low byte first
        usize]);                                                                // in whole bytes
      return;                                                                   // a run, the smallest form
    }                                                                           // ids differ, so they are packed
  }                                                                             // an empty page falls through too
  varint(ids.len().div_ceil(8) * 2 + 1, out);                                   // groups of eight; the low bit 1 says packed
  macro_rules! at { ($($w:literal)*) => { match width as usize {                // W is a constant in each copy of the loop
    $($w => packed::<$w>(ids, out),)* _ => unreachable!("id width"), } } }      // the caller bounds the width by the u16 ids
  at!(1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16);                                  // width 0 never comes here: it is always one run
}                                                                               // the levels in data() have the same run form
/// One worker's buffers for the length of a write: each chunk it encodes
/// takes them and gives them back, so chunk after chunk asks the allocator
/// only for the chunk's own bytes, once, reserved whole (8 a row: no page
/// grows it; reserved pages never written are never faulted).
#[derive(Default)]                                                              // all empty until the worker's first chunk
pub(super) struct Scratch<'a> {                                                 // the buffers of one worker
  syms: Vec<l::Sym<'a>>,                                                        // a page of symbols
  ids: Vec<u16>, ix: PtrMap, raw: Vec<u8>,                                      // a dictionary: ids, index, bytes
  page: Vec<u8>, zip: Vec<u8>,                                                  // a page, and compressed
  tr: Vec<i64>, dl: Option<Box<dyn Encoder<Int64Type>>>,                        // DELTA's lanes, encoder
}                                                                               // the lifetime ties the symbols to the L value
struct Pages {                                                                  // the chunk that is being made
  output: TrackedWrite<Vec<u8>>, codec: Option<Box<dyn Codec>>,                 // the pages' bytes, and where the next one starts
  locations: Vec<PageLocation>, total_raw: i64, dict: bool, page: Vec<u8>,      // sizes for the footer; is there a dictionary page
  zip: Vec<u8>,                                                                 // and its codec's
}                                                                               // the buffers return to Scratch at the end
impl Pages {                                                                    // page after page
  /// Page `raw` out, through the codec if there is one; the buffer it
  /// went out in comes back for the next page.
  fn put(&mut self, raw: Vec<u8>, page: impl FnOnce(Bytes) -> Page, start:      // page: wraps the body with its header's facts
    usize) -> Result<Vec<u8>, String> {                                         // the buffer to use again
    let size = raw.len(); let (body, raw) = match self.codec.as_mut() {         // its size before the codec
      Some(codec) => {                                                          // compress it
        let mut z = std::mem::take(&mut self.zip);                              // out of self while self is borrowed
        z.clear();                                                              // its room is kept for the next page
        codec.compress(&raw, &mut z).ctx("pq_write")?;                          // the whole page at once
        (z, Some(raw))                                                          // raw comes back at once, z after the write
      }                                                                         // the dictionary page is compressed as well
      None => (raw, None),                                                      // without a codec raw itself becomes the body
    };                                                                          // body: what the file gets
    let b = Bytes::from(body);                                                  // the page wants Bytes; no copy is made
    let mut writer = SerializedPageWriter::new(&mut self.output);               // writes the header and the body
    let spec = writer.write_page(CompressedPage::new(page(b.clone()), size))    // page: what kind it is
      .ctx("pq_write")?;                                                        // the header may be refused
    self.total_raw += spec.uncompressed_size as i64;                            // the footer wants the size before the codec
    if spec.page_type == PageType::DATA_PAGE {                                  // the index lists data pages only
      let page_size = i32::try_from(spec.bytes_written).map_err(|_|             // the format has 32 bits for it
        "pq_write: page too large")?;                                           // over 2^31 bytes
      self.locations.push(PageLocation::new(spec.offset as i64, page_size,      // where it is, and its first row
        start as i64));                                                         // rows count from the chunk's start
    }                                                                           // a dictionary page has no rows to find
    let back = b.try_into_mut().map(Vec::from).unwrap_or_default();             // the page has dropped its share, so no copy
    Ok(match raw { Some(raw) => { self.zip = back; raw } None => back })        // each buffer to its own place
  }                                                                             // pages are in the file in the order of these calls
  fn dictionary(&mut self, raw: Vec<u8>, len: usize) -> Result<Vec<u8>,         // the names or numbers, each once
    String> {                                                                   // the buffer to use again
    self.put(raw, |buf| Page::DictionaryPage { buf, num_values: len as u32,     // 0: it has no first row
      encoding: Encoding::PLAIN, is_sorted: false }, 0)                         // in order of first use, so not sorted
  }                                                                             // it must come before any page of ids
  fn data(&mut self, start: usize, count: usize, encoding: Encoding, size:      // size: a guess for the buffer, not a limit
      usize, write: impl FnOnce(&mut Vec<u8>) -> Result<(), String>) ->         // write: appends the values after the levels
      Result<(), String> {                                                      // rows, not bytes, set the page
    let mut raw = std::mem::take(&mut self.page);                               // goes back below, after the codec
    raw.clear();                                                                // also drops what a failed page left
    raw.reserve(size + 32);                                                     // payload + levels + run headers
    raw.extend_from_slice(&[0; 4]);                                             // a place for the length of the levels
    varint(count * 2, &mut raw);                                                // a run's header: the count, low bit 0
    raw.push(1);                                                                // one run: every row has a value
    let level_size = (raw.len() - 4) as u32;                                    // exclude the four byte length prefix
    raw[..4].copy_from_slice(&level_size.to_le_bytes());                        // now that the length is known
    write(&mut raw)?;                                                           // its error ends the chunk: no page went out
    self.page = self.put(raw, |buf| Page::DataPage { buf, num_values: count     // the page, and the buffer for the next
      as u32, encoding, def_level_encoding: Encoding::RLE,                      // levels as one run, as written above
      rep_level_encoding: Encoding::RLE, statistics: None }, start)?;           // no repetition; the chunk has the min and max
    Ok(())                                                                      // the next page starts at start + count
  }                                                                             // all of a page's rows are present by contract
}                                                                               // no page here ever has a null
enum Values<'a> {                                                               // what the first pass over the rows decided
  Dict(usize, Option<Statistics>, Option<i64>),                                 // how many, min and max, bytes of all names
  Plain(&'a [u8], usize, Option<Statistics>),                                   // LE lanes of a width
  Time(&'a [i64], i64, Option<Statistics>),                                     // DELTA, values + a shift
}                                                                               // lanes are borrowed, not copied
fn symbols<'a>(col: &InputColumn<'a>, off: usize, len: usize, limit: usize,     // limit: bytes that the dictionary page may take
  stats: bool, sc: &mut Scratch<'a>) -> Result<Option<Values<'a>>, String> {    // None: this is for Arrow
  let Scratch { syms, ids, ix: positions, raw, .. } = sc;                       // the worker's buffers
  (ids.clear(), positions.clear(), raw.clear());                                // the buffers stay
  syms.resize(PAGE_ROWS.min(len), l::Sym::new(b""));                            // the lent names of one page at a time
  let mut min = None::<&[u8]>; let mut max = None::<&[u8]>;                     // the smallest and the largest name
  let mut total = 0i64; let mut last = (usize::MAX, 0);                         // total: bytes of all names; last: the row before
  for local in (0..len).step_by(PAGE_ROWS) {                                    // the sample of names stays small in memory
    let count = (len - local).min(PAGE_ROWS);                                   // the last page is shorter
    col.read_syms(off + local, &mut syms[..count])?;                            // L lends the names; no byte is copied
    for sym in &syms[..count] {                                                 // null symbols are empty names here
      let bytes = sym.as_bytes().ctx("pq_write: symbol")?;                      // the name as L holds it
      let key = bytes.as_ptr() as usize; let id = if key == last.0 {            // L keeps a name once, so its address is its id
        last.1                                                                  // no lookup for a run of one name
      } else if let Some(&id) = positions.get(&key) {                           // seen in this chunk
        id                                                                      // numbered by an earlier row
      } else {                                                                  // its first row in this chunk
        if raw.len() + bytes.len() + 4 > limit ||                               // the page's four length bytes count too
          positions.len() == (u16::MAX as usize + 1) ||                         // ids are stored as u16 in Scratch
          std::str::from_utf8(bytes).is_err() { return Ok(None); }              // not text: the slower way has the error
        let id = positions.len() as i32;                                        // the next number
        positions.insert(key, id);                                              // later rows find it by its address
        raw.extend_from_slice(&(bytes.len() as u32).to_le_bytes());             // a dictionary entry: length, then name
        raw.extend_from_slice(bytes);                                           // the bytes behind their length
        if stats {                                                              // off with the option stats
          min = Some(min.map_or(bytes, |v| v.min(bytes)));                      // as bytes, as Parquet orders text
          max = Some(max.map_or(bytes, |v| v.max(bytes)));                      // the same
        }                                                                       // each name is compared once, not each row
        id                                                                      // equal to its place in the dictionary page
      };                                                                        // id is right for this chunk only
      last = (key, id);                                                         // names often repeat in the next row
      ids.push(id as u16);                                                      // at most 65536 names
      total += bytes.len() as i64;                                              // the footer tells it
    }                                                                           // every row has an id
  }                                                                             // the names of the next page overwrite syms
  let order = |value: &[u8]| ByteArray::from(value.to_vec());                   // the footer keeps its own copy
  let stats = stats.then(|| Statistics::byte_array(min.map(order), max.map(     // None for an empty chunk
    order), None, Some(0), false));                                             // no count of distinct names, 0 nulls, no old fields
  Ok(Some(Values::Dict(positions.len(), stats, Some(total))))                   // what the ids mean lies in sc.raw
}                                                                               // the chunk is not written yet
/// An integer lane type: its L null and its footer statistics.
trait Int: Copy + Ord + Into<i64> {                                             // what ints needs from i32 and i64
  const NULL: Self;                                                             // no lane holds it if the chunk is taken
  fn stats(lo: Self, hi: Self) -> Statistics;                                   // every such type is stored as a signed integer
}                                                                               // a new width needs a null and a way to state min, max
impl Int for i32 {                                                              // int, date, time ..
  const NULL: i32 = NI;                                                         // the lowest int, which the footer must not see
  fn stats(lo: i32, hi: i32) -> Statistics {                                    // the 32-bit form of the footer's bounds
    Statistics::int32(Some(lo), Some(hi), None, Some(0), false) }               // no count of distinct values, 0 nulls
}                                                                               // dates never come: their epoch differs
impl Int for i64 {                                                              // long, timestamp ..
  const NULL: i64 = NJ;                                                         // likewise for eight bytes
  fn stats(lo: i64, hi: i64) -> Statistics {                                    // only long uses it: times are shifted first
    Statistics::int64(Some(lo), Some(hi), None, Some(0), false) }               // false: not the deprecated min and max
}                                                                               // floats have a rule for zeros, so not this one
/// An all-valid integer chunk (None at its first null, which only Arrow
/// writes): dictionary codes while the chunk's own distinct values fit
/// `limit` bytes and a u16 id, else PLAIN, in the same pass.  The choice
/// reads this chunk alone, so it is one answer at every width and cut.
fn ints<'a, T: Int>(v: &'a [T], limit: Option<usize>, stats: bool, sc: &mut     // limit None: do not try a dictionary
  Scratch<'_>) -> Option<Values<'a>> {                                          // None: a null was met
  let w = std::mem::size_of::<T>(); let (mut lo, mut hi) = (*v.first()?, v[0]); // w: bytes a value; an empty chunk returns here
  let Scratch { ids, ix, raw, .. } = sc;                                        // the worker's buffers
  (ids.clear(), ix.clear(), raw.clear());                                       // the buffers stay
  let mut dict = limit;                                                         // Some while the codes still fit
  for &x in v {                                                                 // row by row
    if x == T::NULL { return None; }                                            // has a null: for Arrow
    (lo, hi) = (lo.min(x), hi.max(x));                                          // min and max go on after the codes stop
    let Some(cap) = dict else { continue }; let n = ix.len();                   // n: distinct values so far
    let id = *ix.entry(Into::<i64>::into(x) as usize).or_insert(n as i32);      // its number, new or old
    if id as usize == n {                                                       // a new value: its bytes, or overflow
      if raw.len() + w > cap || n > u16::MAX as usize {                         // past the budget, or past the ids
        dict = None;                                                            // too many: plain, from here on
        continue;                                                               // min, max and nulls still need the rows
      }                                                                         // the value fits the page
      raw.extend_from_slice(&Into::<i64>::into(x).to_le_bytes()[..w]);          // little endian, cut to the type's width
    }                                                                           // known values add nothing to the page
    ids.push(id as u16);                                                        // at most 65536 values
  }                                                                             // no null in the chunk, bounds are known
  let st = stats.then(|| T::stats(lo, hi));                                     // left out when the caller wants none
  Some(match dict {                                                             // how it ends
    Some(_) => Values::Dict(ix.len(), st, None),                                // only names have a count of bytes
    None => Values::Plain(unsafe { std::slice::from_raw_parts(v.as_ptr()        // the lanes themselves
      .cast(), v.len() * w) }, w, st),                                          // PLAIN is the lanes' own bytes
  })                                                                            // ids left from a stopped try are ignored
}                                                                               // one pass, whatever was chosen
pub(super) unsafe fn try_encode<'a>(                                            // safe if off..off+len lies in the column
  col: &InputColumn<'a>, off: usize, len: usize,                                // this chunk's rows in the whole column
  descr: ColumnDescPtr, props: &WriterProperties, sc: &mut Scratch<'a>,         // the options, and the worker's buffers
) -> Result<Option<Chunk>, String> {                                            // None: this is for Arrow
  if len < MIN_ROWS { return Ok(None); }                                        // too few rows to gain anything
  let dict = props.dictionary_enabled(descr.path());                            // the option, or the column's sample
  let enc = props.encoding(descr.path());                                       // the encoding that write.rs chose, if any
  let stats = props.statistics_enabled(descr.path()) != EnabledStatistics::None;// the footer's min and max are wanted
  let limit = props.dictionary_page_size_limit(); let value = match col.ty {    // how large a dictionary may grow
    KS if dict => symbols(col, off, len, limit, stats, sc)?,                    // text
    KI if dict || enc == Some(Encoding::PLAIN) => ints(std::slice::             // codes
      from_raw_parts(col.lanes::<i32>().add(off), len), dict.then_some(         // or PLAIN
      limit), stats, sc),                                                       // the page's limit is also the dictionary's
    KJ if dict || enc == Some(Encoding::PLAIN) => ints(std::slice::             // whole numbers of eight bytes
      from_raw_parts(col.lanes::<i64>().add(off), len), dict.then_some(         // lanes that L lent for the write
      limit), stats, sc),                                                       // the choice is made anew in each chunk
    KF if enc == Some(Encoding::PLAIN) => {                                     // floats
      let lanes = std::slice::from_raw_parts(col.lanes::<f64>().add(off), len); // floats go out as they lie
      if lanes.iter().any(|v| v.is_nan()) { return Ok(None); }                  // has a null: for Arrow
      let vals = stats.then(|| {                                                // a second pass, only if bounds are wanted
        let (min, max) = lanes.iter().fold((f64::INFINITY, f64::NEG_INFINITY),  // one pass
          |(min, max), &v| (min.min(v), max.max(v)));                           // no NaN is left to spoil the order
        Statistics::double(Some(if min == 0. { -0. } else { min }),             // 0 could be either zero: the lower one
                 Some(if max == 0. { 0. } else { max }), None, Some(0), false)  // and here the higher one
      });                                                                       // readers may skip groups by these bounds
      Some(Values::Plain(std::slice::from_raw_parts(lanes.as_ptr()              // no conversion: the file has the same form
        .cast(), len * 8), 8, vals))                                            // eight bytes per fixed width lane
    }                                                                           // a dictionary of floats is Arrow's work
    KP | KJ if enc == Some(Encoding::DELTA_BINARY_PACKED) => {                  // sorted, or in small steps
      let lanes = std::slice::from_raw_parts(col.lanes::<i64>().add(off), len); // still in L's epoch
      let sh = if col.ty == KP { NS2000 } else { 0 };                           // a time's epoch shift
      let (min, max) = lanes.iter().fold((i64::MAX, i64::MIN),                  // one pass
        |(min, max), &v| (min.min(v), max.max(v)));                             // one look finds nulls and overflow both
      if min == NJ || sh != 0 && min == NJ + 1 || max > i64::MAX - sh {         // a null, -0Wp, or past the shift
        return Ok(None);                                                        // a null, or it would not fit
      }                                                                         // every shifted lane fits i64
      let vals = stats.then(|| i64::stats(min + sh, max + sh));                 // the bounds are of the values in the file
      Some(Values::Time(lanes, sh, vals))                                       // encoded below
    }                                                                           // the shift is added page by page
    _ => None,                                                                  // booleans, real, guids and all others
  };                                                                            // None: Arrow writes this chunk
  let Some(value) = value else { return Ok(None); };                            // nothing was written so far
  let compression = props.compression(descr.path());                            // of the whole file
  let codec = create_codec(compression, &CodecOptions::default())               // None without a codec
    .ctx("pq_write")?;                                                          // a codec that isn't built in
  let take = |v: &mut Vec<u8>| { v.clear(); std::mem::take(v) };                // empty, with the room of earlier chunks
  let mut pages = Pages {                                                       // taken from Scratch, given back at the end
    output: TrackedWrite::new(Vec::with_capacity(len * 8 + 4096)), codec,       // the chunk's own, once
    locations: Vec::with_capacity(len.div_ceil(PAGE_ROWS)), total_raw: 0,       // one place per page
    dict: matches!(&value, Values::Dict(..)), page: take(&mut sc.page),         // a dictionary goes first and is no data page
    zip: take(&mut sc.zip),                                                     // used only with a codec
  };                                                                            // no byte is written yet
  let (encoding, stats, variable) = match value {                               // what the footer must say of them
    Values::Dict(count, stats, variable) => {                                   // names or numbers by their id
      let enc = Encoding::RLE_DICTIONARY;                                       // ids in runs or packed
      let width = usize::BITS - (count - 1).leading_zeros();                    // bits an id; 0 if there is one value
      sc.raw = pages.dictionary(std::mem::take(&mut sc.raw), count)?;           // the first page; its buffer comes back
      for (page, ids) in sc.ids.chunks(PAGE_ROWS).enumerate() {                 // packed together, so a run stays within a page
        pages.data(page * PAGE_ROWS, ids.len(), enc, (ids.len() * width         // an upper bound: runs are shorter
          as usize).div_ceil(8), |out| {                                        // bits to bytes, rounded up
          encode_ids(ids, width, out);                                          // encode symbol indices
          Ok(())                                                                // encode_ids cannot fail
        })?;                                                                    // the codec can, or a page over 2^31 bytes
      }                                                                         // all ids are written
      (enc, stats, variable)                                                    // variable: only names have it
    }                                                                           // names never get to the arms below
    Values::Plain(b, w, stats) => {                                             // the lanes themselves
      let enc = Encoding::PLAIN;                                                // no encoding
      for (page, b) in b.chunks(PAGE_ROWS * w).enumerate() {                    // a page of lanes
        pages.data(page * PAGE_ROWS, b.len() / w, enc, b.len(), |out| {         // w bytes a row
          out.extend_from_slice(b);                                             // PLAIN is LE lanes: one copy
          Ok(())                                                                // a copy cannot fail
        })?;                                                                    // without a codec only the size can fail
      }                                                                         // the last page has the rest of the rows
      (enc, stats, None)                                                        // fixed width: the footer needs no byte count
    }                                                                           // the dictionary was not worth it, or was off
    Values::Time(lanes, sh, stats) => {                                         // differences
      let enc = Encoding::DELTA_BINARY_PACKED;                                  // packed in blocks
      if sc.dl.is_none() {                                                      // one encoder a worker: each page
        sc.dl = Some(get_encoder::<Int64Type>(enc, &descr)                      // one encoder a worker: each page
          .ctx("pq_write")?);                                                   // flushes it whole
      }                                                                         // the chunk's later pages use it again
      let (encoder, transformed) = (sc.dl.as_mut().expect("encoder"), &mut      // made above
        sc.tr);                                                                 // L's lanes are read only
      for (page, lanes) in lanes.chunks(PAGE_ROWS).enumerate() {                // each is encoded alone
        transformed.clear();                                                    // the page before is encoded
        transformed.extend(lanes.iter().map(|&n| n + sh));                      // from 1970, for timestamps
        encoder.put(&transformed).ctx("pq_write")?;                             // finds the differences
        let data = encoder.flush_buffer().ctx("pq_write")?;                     // the page's encoded bytes
        pages.data(page * PAGE_ROWS, lanes.len(), enc, data.len(), |out| {      // record row count and uncompressed byte size
          out.extend_from_slice(&data);                                         // its header, its blocks, and all differences
          Ok(())                                                                // the encoder's own errors have left above
        })?;                                                                    // the encoder is flushed, so ready again
      }                                                                         // each page starts with its own first value
      (enc, stats, None)                                                        // the size of the blocks is in the pages
    }                                                                           // only for columns that write.rs found to be regular
  };                                                                            // every page is in output
  let size = pages.output.bytes_written();                                      // the chunk as it goes to the file
  let mut encodings = vec![Encoding::RLE, encoding];                            // levels RLE, values `encoding`
  if pages.dict { encodings.push(Encoding::PLAIN); }                            // the dictionary page itself is plain
  let mut metadata = ColumnChunkMetaData::builder(descr)                        // the chunk's footer record
    .set_num_values(len as i64).set_encodings(encodings)                        // rows and values are the same without nulls
    .set_compression(compression).set_total_compressed_size(size as i64)        // for the reader to choose its decoder
    .set_total_uncompressed_size(pages.total_raw)                               // lets readers size their buffers
    .set_data_page_offset(pages.locations[0].offset)                            // from the chunk's start; the caller adds its place
    .set_dictionary_page_offset(pages.dict.then_some(0))                        // it is the chunk's first page
    .set_unencoded_byte_array_data_bytes(variable);                             // None but for names
  if let Some(stats) = stats { metadata = metadata.set_statistics(stats); }     // left out with `stats 0b
  let metadata = metadata.build().ctx("pq_write")?;                             // what the footer says of the chunk
  let buf = pages.output.into_inner().ctx("pq_write")?;                         // the bytes leave without a copy
  (sc.page, sc.zip) = (pages.page, pages.zip);                                  // ours go back
  Ok(Some(Chunk(buf.into(), ColumnCloseResult {                                 // the caller appends it to the file
    bytes_written: size as u64, rows_written: len as u64, metadata,             // the row group checks the rows of its chunks
    bloom_filter: None, column_index: None,                                     // neither is offered by .pq.write
    offset_index: Some(OffsetIndex::new(pages.locations, None)),                // lets a reader take some of the pages
  })))                                                                          // offsets still count from the chunk's start
}                                                                               // None is no failure: Arrow writes the chunk
