//! codec — ClickHouse VarUInt, CompressedWriteBuffer blocks (NONE/LZ4/ZSTD/
//! Multiple), CityHash128 v1.0.2, and outer LZ4/ZSTD frame decoding.
use crate::types::POW10_F;                                                      // the powers that ALP scales by
use crate::Ctx;                                                                 // names the call in an error
use std::io::Read;                                                              // a frame, to its end
pub const METHOD_NONE: u8 = 0x02;                                               // stored as they are
pub const METHOD_LZ4: u8 = 0x82;                                                // one lz4 block, without a frame
pub const METHOD_ZSTD: u8 = 0x90;                                               // one zstd frame
pub const METHOD_MULTI: u8 = 0x91;                                              // a chain of codecs, one inside the other
pub const METHOD_DELTA: u8 = 0x92;                                              // differences between neighbours
pub const METHOD_T64: u8 = 0x93;                                                // 64 values at a time, cut to the bits that differ
const METHOD_DD: u8 = 0x94;                                                     // DoubleDelta: bits of the second difference
const METHOD_GORILLA: u8 = 0x95;                                                // Gorilla: bits of the xor with the value before
pub const METHOD_ALP: u8 = 0x9c;                                                // floats as scaled integers
/// Codecs L does not decode, by the name a column definition gives them.
const NYI: [(u8, &str); 13] = [                                                 // in the order of their numbers
  (0x96, "AES_128_GCM_SIV"), (0x97, "AES_256_GCM_SIV"), (0x98, "FPC"),          // encrypted columns, then floats
  (0x99, "DEFLATE_QPL"), (0x9a, "GCD"), (0x9d, "SZ3"), (0x9e, "Quantized"),     // QPL needs a library of Intel's
  (0x9f, "ZXC"),                                                                // one of the newer ones
  (0xa0, "PCO"), (0xa1, "GDeflate"), (0xa2, "Wallaby"), (0xa3, "MinLZ"),        // newer than 25.3
  (0xa4, "MISA77"),                                                             // the last one of 27.1
];                                                                              // any other byte is shown as a number
pub const BLOCK_HDR: usize = 25;                                                // 16B hash + 1B m + 4B csz + 4B usz
pub const LZ4_FRAME_MAGIC: [u8; 4] = [0x04, 0x22, 0x4D, 0x18];                  // the first bytes of an .lz4 file
pub const ZSTD_FRAME_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];                 // the first bytes of a .zst file
/// A count from a file: `n` items of at least `w` bytes each must fit in the
/// `left` bytes that are still there. Ask before reserving room for them.
#[inline(always)]                                                               // a multiply and a compare
pub fn fits(n: u64, w: usize, left: u64) -> Result<usize, String> {             // the count, now safe to use as a size
  match n.checked_mul(w as u64) {                                               // a damaged count can overflow
    Some(b) if b <= left => Ok(n as usize),                                     // so n is no larger than the file
    _ => Err(format!("damaged file: {n} items of {w} bytes in {left}")), } }    // name the count and what is there
/// What L calls a refused allocation; `plugin` looks for it at the end of an
/// error's text.
pub const WSFULL: &str = "wsfull";                                              // its own word
/// The text of an error of the system: a refused allocation by L's name.
pub fn io_text(e: std::io::Error) -> String {                                   // std reserves with try_reserve
  if e.kind() == std::io::ErrorKind::OutOfMemory { WSFULL.into() }              // while it reads to the end
  else { e.to_string() } }                                                      // what the system said
/// Empty `v` and make room for `n` items. A packed block may claim up to 4 GB,
/// and a sparse granule any number of rows; when the memory is not there this
/// is an error, where `reserve` would abort.
pub fn room<T>(v: &mut Vec<T>, n: usize) -> Result<(), String> {                // for sizes the bytes left cannot bound
  v.clear();                                                                    // nothing to copy if it moves
  v.try_reserve_exact(n).map_err(|_| WSFULL.into()) }                           // the caller fills it
/// A VarUInt, byte by byte from `next`: seven bits each, the lowest first.
#[inline(always)]                                                               // three readers with bytes of their own
pub fn varuint(mut next: impl FnMut() -> Result<u8, String>)                    // each knows its own end
  -> Result<u64, String> {                                                      // or more than 64 bits
  let mut v = 0u64;                                                             // the value so far
  for shift in (0..64).step_by(7) {                                             // ten bytes at most
    let b = next()?;                                                            // the high bit: more to come
    if shift == 63 && b > 1 { break; }                                          // the tenth byte holds one bit
    v |= ((b & 0x7f) as u64) << shift;                                          // seven more
    if b & 0x80 == 0 { return Ok(v); } }                                        // the last one
  Err("varuint overflow".into()) }                                              // damaged
#[inline(always)]                                                               // once a string
pub fn read_varuint(buf: &[u8], pos: &mut usize) -> Result<u64, String> {       // from memory
  varuint(|| { let b = *buf.get(*pos).ok_or("varuint eof")?;                    // the end of the bytes
    *pos += 1; Ok(b) }) }                                                       // one further
#[inline(always)]                                                               // a type name or a short string mostly
pub fn write_varuint(mut v: u64, out: &mut Vec<u8>) {                           // out: behind what is there
  loop {                                                                        // at least one byte, also for 0
    let b = (v & 0x7f) as u8;                                                   // the low seven bits
    v >>= 7;                                                                    // what is left of the value
    if v == 0 { out.push(b); break; }                                           // the last byte has no high bit
    out.push(b | 0x80); } }                                                     // one more follows
#[inline(always)]                                                               // once a value of a String column
pub fn read_ch_str<'a>(buf: &'a [u8], pos: &mut usize) -> Result<&'a [u8],      // a slice of buf, no copy
  String> {                                                                     // pos stays where it was on an error
  let len = read_varuint(buf, pos)? as usize;                                   // bytes, not letters
  let end = pos.checked_add(len).ok_or_else(|| "string len overflow"            // the length can be any number
    .to_string())?;                                                             // in a damaged file
  if end > buf.len() { return Err("unexpected EOF reading string".into()); }    // cut in the middle
  let s = &buf[*pos..end];                                                      // the text itself
  *pos = end;                                                                   // where the next value starts
  Ok(s) }                                                                       // not checked as UTF-8: the server does not either
#[inline(always)]                                                               // the mirror of read_ch_str
pub fn write_ch_str(s: &[u8], out: &mut Vec<u8>) {                              // s: any bytes
  write_varuint(s.len() as u64, out);                                           // its length first
  out.extend_from_slice(s); }                                                   // then the bytes, without an end mark
/// Reusable per-worker ZSTD decompression context.
pub struct Zs { d: zstd::bulk::Decompressor<'static>,                           // costs more to make than to use
  pub seen: (u64, u64), }                                                       // for the probe: bytes of the blocks unpacked, and a bit for each codec
impl Default for Zs {                                                           // so that a worker's scratch can derive it
  fn default() -> Self {                                                        // made once a worker
    Self { d: zstd::bulk::Decompressor::new().expect("zstd decompressor"),      // fails only without memory
      seen: (0, 0) } } }                                                        // nothing yet
/// The codecs whose bits are set in `seen`, joined with `+`; `-` for none.
pub fn codecs(seen: u64) -> String {                                            // for a tracer
  let v: Vec<_> = [(METHOD_DELTA, "delta"), (METHOD_DD, "doubledelta"),         // as they are written in a CODEC clause
    (METHOD_GORILLA, "gorilla"), (METHOD_T64, "t64"), (METHOD_ALP, "alp"),      // what goes before the packing comes first
    (METHOD_LZ4, "lz4"), (METHOD_ZSTD, "zstd"), (METHOD_NONE, "none")]          // the names that .ch.write takes
    .iter().filter(|c| seen & bit(c.0) != 0).map(|c| c.1).collect();            // mostly one
  if v.is_empty() { "-".into() } else { v.join("+") } }                         // no block was unpacked
fn bit(method: u8) -> u64 { 1 << (method % 61) }                                // 0x02 and 0x82 to 0x9c: each has its own
/// Header parsed from one ClickHouse CompressedWriteBuffer block.
#[derive(Copy, Clone, Debug)]                                                   // three numbers: cheap to copy
pub struct BlockHdr {                                                           // behind the 16 byte checksum
  pub method: u8,                                                               // one of the METHOD bytes above
  pub comp_size: usize,                                                         // bytes including 9B inner header
  pub raw_size: usize, }                                                        // uncompressed output bytes
impl BlockHdr {                                                                 // reading it
  #[inline]                                                                     // once a block
  pub fn parse(hdr: &[u8]) -> Result<Self, String> {                            // hdr: from the checksum on
    if hdr.len() < BLOCK_HDR {                                                  // the file ends inside a header
      return Err("short clickhouse compressed header".into()); }                // so the block is not there
    let method = hdr[16];                                                       // right after the checksum
    let comp_size = u32::from_le_bytes(hdr[17..21].try_into().unwrap())         // the packed size, behind the method byte
      as usize;                                                                 // the size with this header
    let raw_size = u32::from_le_bytes(hdr[21..25].try_into().unwrap()) as usize;// the size once unpacked
    if comp_size < 9 {                                                          // less than the header itself
      return Err(format!("bad ch block comp_size {comp_size}")); }              // it would point backwards
    Ok(Self { method, comp_size, raw_size }) }                                  // the sizes are checked by the caller
  #[inline]                                                                     // to step to the next block
  pub fn total_bytes(&self) -> usize { 16 + self.comp_size } }                  // the checksum does not count itself
/// Decode one ClickHouse compressed block payload (starting at byte 16, i.e.
/// method byte .. end of block) into `dst`, resizing `dst` to `raw_size`.
pub fn decode_ch_block(                                                         // returns where the next block starts
  block_from_hdr: &[u8],                                                        // starts at byte 0 (with 16B hash)
  dst: &mut Vec<u8>, zs: &mut Zs,                                               // zs: this worker's own decoder
) -> Result<usize, String> {                                                    // or what is wrong with it
  let hdr = BlockHdr::parse(block_from_hdr)?;                                   // method and sizes
  let total = hdr.total_bytes();                                                // with the checksum
  if block_from_hdr.len() < total {                                             // the file ends inside the block
    return Err("truncated clickhouse compressed block".into()); }               // a download that stopped, mostly
  let sum = city_hash_128(&block_from_hdr[16..total]);                          // it covers the header's sizes as well
  if sum != (f64(block_from_hdr, 0), f64(block_from_hdr, 8)) {                  // the server stores it in front
    return Err("damaged file: a compressed block fails its checksum"            // never decode bytes known to be wrong
      .into()); }                                                               // the caller adds the file name
  decode_inner(hdr.method, &block_from_hdr[BLOCK_HDR..total], hdr.raw_size,     // the payload only
    dst, zs)?;                                                                  // raw_size is a claim, checked in there
  zs.seen.0 += total as u64;                                                    // on disk, with the checksum
  Ok(total) }                                                                   // bytes used of the input
fn decode_inner(method: u8,                                                     // also each step of a chain
  payload: &[u8], raw_size: usize, dst: &mut Vec<u8>, zs: &mut Zs,              // raw_size: what dst must hold after it
) -> Result<(), String> {                                                       // dst is of no use after an error
  dst.clear();                                                                  // its memory is kept from block to block
  zs.seen.1 |= bit(method);                                                     // a chain has a bit that `codecs` does not name, and those of its steps
  let most = match method {                                                     // how many times longer a codec's output can be
    METHOD_NONE | METHOD_DELTA => 1,                                            // the same bytes, or as many differences
    METHOD_DD | METHOD_GORILLA => 64,                                           // eight bytes from one bit
    METHOD_LZ4 => 255,                                                          // one more length byte is 255 bytes more
    METHOD_ZSTD => 1 << 15,                                                     // 128 KB from a block of four bytes
    _ => 1 << 28, };                                                            // T64 and ALP: any run of one value
  fits((raw_size / most) as u64, 1, payload.len() as u64)?;                     // refuse it before touching the memory
  match method {                                                                // each arm fills dst with raw_size bytes
    METHOD_NONE => {                                                            // the server could not make it smaller
      if payload.len() != raw_size {                                            // stored, so the sizes are equal
        return Err(format!("ch NONE len {} != {raw_size}", payload.len())); }   // or one of them is damaged
      dst.extend_from_slice(payload);                                           // a copy, so that the input can go
      Ok(()) }                                                                  // as long as raw_size
    METHOD_LZ4 => {                                                             // the server's default
      room(dst, raw_size)?;                                                     // up to 4 GB may be claimed: refused here, not by an abort
      dst.resize(raw_size, 0);                                                  // the decoder writes into a slice
      let n = lz4_flex::block::decompress_into(payload, dst)                    // checks every match against the bounds
        .map_err(|e| format!("ch LZ4 decode: {e}"))?;                           // damaged in spite of the checksum
      if n != raw_size { return Err(format!("ch LZ4 size {n} != {raw_size}")); }// shorter than the header says
      Ok(()) }                                                                  // full to the end
    METHOD_ZSTD => {                                                            // smaller, and slower to read
      room(dst, raw_size)?;                                                     // zstd writes no further than what is reserved
      zs.d.decompress_to_buffer(payload, dst)                                   // never past the reserved room
        .map_err(|e| format!("ch ZSTD decode: {e}"))?;                          // no frame, or it is damaged
      if dst.len() != raw_size {                                                // shorter than the header says
        return Err(format!("ch ZSTD size {} != {raw_size}", dst.len())); }      // a frame can be sound and still too short
      Ok(()) }                                                                  // the length was set by the decoder
    METHOD_MULTI => decode_multi(payload, raw_size, dst, zs),                   // each step comes back here
    METHOD_DELTA => decode_delta(payload, raw_size, dst),                       // a sum over the values
    METHOD_DD | METHOD_GORILLA =>                                               // the same layout, other bits
      decode_bits(payload, raw_size, dst, method == METHOD_GORILLA),            // so one loop reads both
    METHOD_T64 => decode_t64(payload, raw_size, dst),                           // whole numbers and dates
    METHOD_ALP => decode_alp(payload, raw_size, dst),                           // floats
    m => Err(match NYI.iter().find(|c| c.0 == m) {                              // say which codec the column has
      Some(c) => format!("nyi: clickhouse codec {}", c.1),                      // the name in the column definition
      None => format!("nyi: clickhouse codec 0x{m:02x}"), }), } }               // newer than this list
/// Delta, DoubleDelta and Gorilla all begin with the value width, a byte that
/// is not used, and the `raw_size % width` bytes that do not fill a value.
/// Sizes `dst`, copies those bytes, and gives back (width, their count, rest).
/// Only Delta has values wider than 8 bytes: `most` is the widest allowed.
fn delta_head<'a>(p: &'a [u8], raw_size: usize, dst: &mut Vec<u8>, most: usize) // p is the payload
  -> Result<(usize, usize, &'a [u8]), String> {                                 // the rest is the codec's own
  let w = *p.first().unwrap_or(&0) as usize;                                    // 0 is refused below
  if !w.is_power_of_two() || w > most || p.len() < 2 + raw_size % w {           // 0 is no power of two
    return Err(format!("damaged file: delta of width {w}, {} bytes",            // one message for the three codecs
      p.len())); }                                                              // the width and the length say which
  let skip = raw_size % w;                                                      // 0 for a whole column of values
  room(dst, raw_size)?;                                                         // L asks again here: a chain's inner size is unchecked so far
  dst.resize(raw_size, 0);                                                      // written in place
  dst[..skip].copy_from_slice(&p[2..2 + skip]);                                 // as they were, in front
  Ok((w, skip, &p[2 + skip..])) }                                               // values start here
fn decode_delta(payload: &[u8], raw_size: usize, dst: &mut Vec<u8>) ->          // running sum of the stored differences
  Result<(), String> {                                                          // the only error is a wrong length
  let (w, skip, src) = delta_head(payload, raw_size, dst, 32)?;                 // up to Int256
  if src.len() != raw_size - skip {                                             // a difference is as wide as its value
    return Err(format!("damaged file: delta of width {w}, {} bytes",            // the same words as delta_head
      payload.len())); }                                                        // the whole payload, as there
  macro_rules! sum { ($t:ty, $n:expr) => {{                                     // one loop for each width
    let mut acc: $t = 0;                                                        // the first value is its own difference
    for (d, s) in dst[skip..].chunks_exact_mut($n)                              // the values after the odd bytes
      .zip(src.chunks_exact($n)) {                                              // side by side
      acc = acc.wrapping_add(<$t>::from_le_bytes(s.try_into().unwrap()));       // the server's sum wraps too
      d.copy_from_slice(&acc.to_le_bytes()); }                                  // the value
  }}; }                                                                         // the differences are used up exactly: chunks and values are as many
  match w { 1 => sum!(u8, 1), 2 => sum!(u16, 2), 4 => sum!(u32, 4),             // the lane of each width
    8 => sum!(u64, 8), 16 => sum!(u128, 16),                                    // 16: Int128, UUID, Decimal128
    _ => {                                                                      // 32: Int256 and Decimal256, as two halves
      let half = |b: &[u8]| u128::from_le_bytes(b.try_into().unwrap());         // 16 bytes, the low half first
      let (mut lo, mut hi) = (0u128, 0u128);                                    // the running sum
      for (d, s) in dst[skip..].chunks_exact_mut(32)                            // d: a value
        .zip(src.chunks_exact(32)) {                                            // s: its difference to the one before
        let carry;                                                              // out of the low half
        (lo, carry) = lo.overflowing_add(half(&s[..16]));                       // modulo 2^128
        hi = hi.wrapping_add(half(&s[16..])).wrapping_add(carry as u128);       // so all is modulo 2^256
        d[..16].copy_from_slice(&lo.to_le_bytes());                             // back as it is stored
        d[16..].copy_from_slice(&hi.to_le_bytes()); }                           // both halves
    } }                                                                         // any other width was refused by delta_head
  Ok(()) }                                                                      // with raw_size bytes, the odd ones in front
/// Bits from the most significant end, as DoubleDelta and Gorilla write them.
struct Bits<'a>(&'a [u8], usize);                                               // the bytes, and the next bit
impl Bits<'_> {                                                                 // one method is enough
  #[inline(always)]                                                             // called up to four times a value
  fn get(&mut self, n: u32) -> Result<u64, String> {                            // the next n bits, n <= 64
    let (i, sh) = (self.1 >> 3, self.1 & 7);                                    // the byte, and the bits used of it
    self.1 += n as usize;                                                       // step first: the check needs the end
    if self.1 > self.0.len() * 8 {                                              // past the last byte
      return Err("damaged file: a bit stream ends early".into()); }             // the count in front was too high
    if n == 0 { return Ok(0); }                                                 // a shift by 128 is not defined
    let mut t = [0u8; 16];                                                      // 71 bits at most, so 16 bytes hold them
    let m = (self.0.len() - i).min(16);                                         // fewer at the end of the stream
    t[..m].copy_from_slice(&self.0[i..i + m]);                                  // zeros after it are never returned
    Ok((u128::from_be_bytes(t) << sh >> (128 - n)) as u64) } }                  // drop the used bits, then the rest
/// DoubleDelta and Gorilla: a count, the first value, then a few bits for each
/// value after it. All sums are modulo 2^64; the low `w` bytes are the value.
fn decode_bits(payload: &[u8], raw_size: usize, dst: &mut Vec<u8>,              // payload after the block header
  gorilla: bool) -> Result<(), String> {                                        // else DoubleDelta
  let (w, skip, src) = delta_head(payload, raw_size, dst, 8)?;                  // `le` below holds no more
  let n = (raw_size - skip) / w;                                                // values to come
  let first = 4 + if gorilla { w } else { w * n.min(2) };                       // DoubleDelta stores the first step whole
  if src.len() < 4 || src[..4] != (n as u32).to_le_bytes()                      // the stored count must agree
    || (n > 0 && src.len() < first) {                                           // and the first value must be there
    return Err(format!("damaged file: {n} values in {} bytes",                  // before anything is read
      src.len())); }                                                            // the bytes that are there
  if n == 0 { return Ok(()); }                                                  // only leading bytes
  let le = |o: usize| {                                                         // w bytes at o as a number
    let mut t = [0u8; 8];                                                       // the high ones stay 0
    t[..w].copy_from_slice(&src[o..o + w]);                                     // the numbers in the file have their low byte first
    u64::from_le_bytes(t) };                                                    // zero extended
  let mut v = le(4);                                                            // the first value
  let mut step = if gorilla || n < 2 { 0 } else { le(4 + w) };                  // DoubleDelta: the difference so far
  let mut bits = Bits(&src[first..], 0);                                        // the rest is bits
  let (mut len, mut tail) = (0u32, 0u32);                                       // Gorilla: the xor's width and right zeros
  for (i, d) in dst[skip..].chunks_exact_mut(w).enumerate() {                   // one value each time
    if gorilla && i > 0 && bits.get(1)? == 1 {                                  // 0: the same value again
      if bits.get(1)? == 1 {                                                    // a new window for the xor
        let k = 3 + w.trailing_zeros();                                         // 8 * w is 1 << k
        let lead = bits.get(k)? as u32;                                         // zeros on its left, fewer than 8 * w
        len = bits.get(k + 1)? as u32;                                          // its width, 8 * w at most: one bit more
        if lead + len > 8 * w as u32 {                                          // wider than the value
          return Err("damaged file: a Gorilla window".into()); }                // and the shift would be negative
        tail = 8 * w as u32 - lead - len; }                                     // zeros on its right
      v ^= bits.get(len)? << (tail & 63);                                       // tail is 64 only when len is 0
    } else if !gorilla && i > 0 {                                               // DoubleDelta
      if i > 1 {                                                                // the first step was stored whole
        let mut k = 0;                                                          // the ones in front choose the width
        while k < 5 && bits.get(1)? == 1 { k += 1; }                            // five ones have no 0 after them
        let k = [0, 7, 9, 12, 32, 64][k];                                       // sign and size, or no change
        if k > 0 {                                                              // the step changes
          let neg = bits.get(1)? == 1;                                          // the sign comes first
          let by = bits.get(k - 1)?.wrapping_add(1);                            // stored less one, as 0 cannot occur
          step = if neg { step.wrapping_sub(by) }                               // the new step
            else { step.wrapping_add(by) }; } }                                 // wrapping, as the server's
      v = v.wrapping_add(step); }                                               // the value
    d.copy_from_slice(&v.to_le_bytes()[..w]); }                                 // its low bytes
  Ok(()) }                                                                      // bits left over are padding
fn decode_multi(payload: &[u8],                                                 // payload: the list of codecs, then the last one's block
  raw_size: usize, dst: &mut Vec<u8>, zs: &mut Zs,                              // raw_size: after the first codec of the list
) -> Result<(), String> {                                                       // a wrong step ends it
  if payload.is_empty() || payload[0] == 0 {                                    // a chain of nothing
    return Err("ch Multiple: empty codec chain".into()); }                      // is not written by any server
  let n = payload[0] as usize;                                                  // how many codecs
  if payload.len() < 1 + n { return Err("ch Multiple: short codecs".into()); }  // the list itself is cut
  let codecs = &payload[1..1 + n];                                              // as the column definition has them
  let mut cur: Vec<u8> = Vec::new();                                            // what the step before made
  let mut next: Vec<u8> = Vec::new();                                           // what this step makes
  for step in 0..n {                                                            // the last codec was applied last, so it goes first
    let expected_m = codecs[n - 1 - step];                                      // the list and the block must agree
    let inp: &[u8] = if step == 0 { &payload[1 + n..] } else { &cur };          // the payload, then each result
    if inp.len() < 9 {                                                          // each step has a header without a checksum
      return Err(format!("ch Multiple stage {step}: short hdr {}", inp.len())); // so its sizes are not there
    }                                                                           // method and both sizes can be read
    let m = inp[0];                                                             // the codec, once more
    let csz = u32::from_le_bytes(inp[1..5].try_into().unwrap()) as usize;       // its bytes with this header
    let usz = u32::from_le_bytes(inp[5..9].try_into().unwrap()) as usize;       // its bytes once unpacked
    if m != expected_m {                                                        // two places that say different things
      return Err(format!(                                                       // one of them is damaged
        "ch Multiple stage {step}: 0x{m:02x} != 0x{expected_m:02x}")); }        // both, as numbers
    if csz < 9 || csz > inp.len() {                                             // the block must lie in what is there
      return Err(format!("ch Multiple stage {step}: bad csz {csz}/{}",          // a damaged size
        inp.len())); }                                                          // and how many bytes there were
    let is_last = step + 1 == n;                                                // the first codec of the list
    if is_last {                                                                // its result is the column's bytes
      if usz != raw_size {                                                      // the block's header said another size
        return Err(format!("ch Multiple final size {usz} != {raw_size}")); }    // so one of the two is damaged
      decode_inner(m, &inp[9..csz], usz, dst, zs)?;                             // straight into dst
    } else {                                                                    // an inner step
      decode_inner(m, &inp[9..csz], usz, &mut next, zs)?;                       // into the spare buffer
      std::mem::swap(&mut cur, &mut next); } }                                  // the next step reads it from cur
  Ok(()) }                                                                      // the last codec wrote straight into it
#[inline(always)]                                                               // once a value
fn t64_restore(v: u64, common_neg: u64, common_pos: u64, sign_bit: u64) -> u64 {// v: the low bits that were stored
  if sign_bit != 0 && (v & sign_bit) == 0 { v | common_pos }                    // one sign for all, or a positive value
  else { v | common_neg } }                                                     // the high bits that every value shares
fn decode_t64(payload: &[u8], raw_size: usize, dst: &mut Vec<u8>)               // blocks of 64 values, bit planes inside
  -> Result<(), String> {                                                       // or a kind that is not read
  if payload.is_empty() { return Err("ch T64: empty payload".into()); }         // there is no type in it
  let cookie = payload[0];                                                      // type and kinds in one byte
  let bit_mode = (cookie >> 7) != 0;                                            // planes of bits, or of bytes
  let mask_flag = (cookie >> 5) & 0x2;                                          // written only for some hashes
  if mask_flag != 0 { return Err("nyi: clickhouse T64 mask variant".into()); }  // a layout of its own
  let (width, signed) = match cookie & 0x3f {                                   // the type says how wide and whether signed
    1 | 17 => (1usize, false),                                                  // UInt8, Enum8
    2 | 13 | 18 => (2, false),                                                  // UInt16, Date, Enum16
    3 | 14 | 21 => (4, false),                                                  // UInt32, DateTime, IPv4
    4 => (8, false),                                                            // UInt64
    6 => (1, true),                                                             // Int8
    7 => (2, true),                                                             // Int16
    8 | 19 | 22 | 23 => (4, true),                                              // Int32, Dec32, Date32, Time
    9 | 15 | 20 | 24 => (8, true),                                              // Int64, DT64, Dec64, Time64
    tid => return Err(format!("ch T64: unknown type_id {tid}")), };             // a type that the codec never packs
  let mut src = &payload[1..];                                                  // what follows the first byte
  room(dst, raw_size)?;                                                         // T64 can blow up a block of 17 bytes to any size
  dst.resize(raw_size, 0);                                                      // each value is written below
  let skip = raw_size % width;                                                  // bytes in front that fill no value
  if skip > src.len() { return Err("ch T64: short unaligned prefix".into()); }  // not even those are there
  if skip > 0 { dst[..skip].copy_from_slice(&src[..skip]); src = &src[skip..]; }// they are stored as they are
  let rem_raw = raw_size - skip;                                                // bytes that hold values
  if rem_raw == 0 { return Ok(()); }                                            // nothing else to unpack
  if src.len() < 16 { return Err("ch T64: short min/max header".into()); }      // the range of the values is missing
  let min_u = u64::from_le_bytes(src[0..8].try_into().unwrap());                // the least value, extended to 64 bits
  let max_u = u64::from_le_bytes(src[8..16].try_into().unwrap());               // the greatest
  src = &src[16..];                                                             // the planes
  let num_bits: u32 = if signed {                                               // bits in which the values can differ
    let mn = min_u as i64;                                                      // the same bits, with a sign
    let mx = max_u as i64;                                                      // of both ends
    if mn < 0 && mx >= 0 {                                                      // values on both sides of zero
      let d = if mn.wrapping_add(mx) >= 0 { mx as u64 }                         // the end that needs more bits
        else { (!mn) as u64 };                                                  // -1 needs none, -2 one
      (if d == 0 { 0 } else { 64 - d.leading_zeros() }) + 1                     // and one bit for the sign
    } else {                                                                    // all of one sign
      let d = min_u ^ max_u;                                                    // the bits in which the ends differ
      if d == 0 { 0 } else { 64 - d.leading_zeros() } }                         // above the highest of them all are equal
  } else {                                                                      // no sign to care for
    let d = min_u ^ max_u;                                                      // both ends have the same sign here, too
    if d == 0 { 0 } else { 64 - d.leading_zeros() } };                          // 0 bits: a column of one value
  let n_elems = rem_raw / width;                                                // the last block may be short
  let out = &mut dst[skip..];                                                   // behind the odd bytes
  if num_bits == 0 {                                                            // nothing is stored but the range
    let b = min_u.to_le_bytes();                                                // the one value
    match width {                                                               // as often as there are rows
      1 => out.fill(b[0]),                                                      // one byte each
      2 => for c in out.chunks_exact_mut(2) { c.copy_from_slice(&b[..2]); },    // two bytes each
      4 => for c in out.chunks_exact_mut(4) { c.copy_from_slice(&b[..4]); },    // four bytes each
      _ => for c in out.chunks_exact_mut(8) { c.copy_from_slice(&b[..8]); }, }  // longs, times with fractions, wide decimals
    return Ok(()); }                                                            // the planes are empty
  let src_shift = 8 * num_bits as usize;                                        // bytes a block: 8 for each bit of 64 values
  let n_blocks = n_elems.div_ceil(64);                                          // a short one has all its bytes, too
  if src.len() != n_blocks * src_shift {                                        // the length follows from the range
    return Err(format!("ch T64: len {} != {}*{}", src.len(), n_blocks,          // so a damaged one shows here
      src_shift)); }                                                            // and no index below can be out of bounds
  let common_neg = if num_bits < 64 { (min_u >> num_bits) << num_bits }         // the bits above, as in the least value
    else { 0 };                                                                 // all 64 are stored
  let (sign_bit, common_pos) = if signed && (min_u as i64) < 0                  // the top stored bit is then the sign
    && (max_u as i64) >= 0 && num_bits < 64 {                                   // only when there are both signs
    (1u64 << (num_bits - 1), (max_u >> num_bits) << num_bits)                   // positive values take the high bits of the greatest
  } else {                                                                      // one sign, or all bits stored
    (0u64, 0u64) };                                                             // so common_neg serves every value
  // Fast path for 1-bit flags (common in analytics columns).
  if num_bits == 1 {                                                            // both kinds of planes are the same here
    let v0 = t64_restore(0, common_neg, common_pos, sign_bit).to_le_bytes();    // the value for a 0
    let v1 = t64_restore(1, common_neg, common_pos, sign_bit).to_le_bytes();    // and for a 1
    for i in 0..n_elems {                                                       // row by row
      let bit = (src[i >> 3] >> (i & 7)) & 1;                                   // its bit
      let src_b = if bit != 0 { &v1[..width] } else { &v0[..width] };           // one of two values
      out[i * width..(i + 1) * width].copy_from_slice(src_b); }                 // so nothing is computed
    return Ok(()); }                                                            // all blocks are done
  let full_bytes = (num_bits / 8) as usize;                                     // whole byte planes
  let part_bits = (num_bits % 8) as usize;                                      // and single bits above them
  for b in 0..n_blocks {                                                        // 64 values at a time
    let cnt = 64.min(n_elems - b * 64);                                         // fewer in the last one
    let blk = &src[b * src_shift..(b + 1) * src_shift];                         // its planes
    let mut vals = [0u64; 64];                                                  // the bits are collected here
    if !bit_mode {                                                              // byte planes first
      for pb in 0..full_bytes {                                                 // one byte of each value
        let plane = &blk[pb * 64..(pb + 1) * 64];                               // 64 of them, side by side
        let sh = pb * 8;                                                        // where that byte belongs
        for i in 0..cnt { vals[i] |= (plane[i] as u64) << sh; } }               // put it there
      let bo = full_bytes * 64;                                                 // the bits come after the bytes
      for rb in 0..part_bits {                                                  // one bit of each value
        let w = u64::from_le_bytes(                                             // 64 bits, the first row lowest
          blk[bo + rb * 8..bo + (rb + 1) * 8].try_into().unwrap());             // the length was checked above
        let bit = 1u64 << (full_bytes * 8 + rb);                                // where that bit belongs
        for i in 0..cnt { if ((w >> i) & 1) != 0 { vals[i] |= bit; } } }        // set it where it was set
    } else {                                                                    // bit planes only
      for rb in 0..num_bits as usize {                                          // one bit of each value
        let w = u64::from_le_bytes(                                             // 64 bits, the first row lowest
          blk[rb * 8..(rb + 1) * 8].try_into().unwrap());                       // the length was checked above
        let bit = 1u64 << rb;                                                   // where that bit belongs
        for i in 0..cnt { if ((w >> i) & 1) != 0 { vals[i] |= bit; } } } }      // set it where it was set
    let base_o = b * 64 * width;                                                // where the block's values go
    match width {                                                               // written as wide as the column
      1 => for i in 0..cnt {                                                    // bytes
        out[base_o + i] = t64_restore(vals[i], common_neg, common_pos,          // one byte keeps only the low eight bits
          sign_bit) as u8; },                                                   // cut to its width
      2 => for i in 0..cnt {                                                    // Int16, UInt16, dates
        let v = t64_restore(vals[i], common_neg, common_pos, sign_bit) as u16;  // the high bits come back from the header
        out[base_o + i * 2..base_o + i * 2 + 2]                                 // the value's two bytes
          .copy_from_slice(&v.to_le_bytes()); },                                // low byte first, as the column has it
      4 => for i in 0..cnt {                                                    // four bytes
        let v = t64_restore(vals[i], common_neg, common_pos, sign_bit) as u32;  // the sign decides which high bits they are
        out[base_o + i * 4..base_o + i * 4 + 4]                                 // the value's four bytes
          .copy_from_slice(&v.to_le_bytes()); },                                // as a UInt32 or an Int32: the bits are the same
      _ => for i in 0..cnt {                                                    // eight bytes
        let v = t64_restore(vals[i], common_neg, common_pos, sign_bit);         // nothing to cut off
        out[base_o + i * 8..base_o + i * 8 + 8]                                 // the value's eight bytes
          .copy_from_slice(&v.to_le_bytes()); }, } }                            // the server's own order of bytes
  Ok(()) }                                                                      // every block has been spread out
// ── ClickHouse ALP (Adaptive Lossless Floating-Point, STD + RD) ─────────────
const ALP_BLK: usize = 1024;                                                    // values that are packed together
const ALP_FRACTIONS: [f64; 19] = [                                              // the server multiplies by these, so L must
  1e0, 1e-1, 1e-2, 1e-3, 1e-4, 1e-5, 1e-6, 1e-7, 1e-8, 1e-9,                    // a division would round otherwise
  1e-10, 1e-11, 1e-12, 1e-13, 1e-14, 1e-15, 1e-16, 1e-17, 1e-18,                // one for each digit after the point
];                                                                              // the largest is for 18 digits
/// Generate ClickHouse FFOR bitUnpack over 1024 values (matches FFOR.h).
macro_rules! def_ffor {                                                         // a function for each lane width
  ($name:ident, $t:ty, $w:expr, $nb:expr) => {                                  // name, lane, its bits, its bytes
    fn $name(src: &[u8], out: &mut [$t; ALP_BLK], bits: usize, base: $t) {      // base: added to each value
      const W: usize = $w;                                                      // bits a lane
      const ITERS: usize = ALP_BLK / W;                                         // values that share a lane position
      if bits == 0 { out.fill(base); return; }                                  // all are the base, nothing is stored
      let word = |idx: usize| -> $t {                                           // a word of the packed input
        <$t>::from_le_bytes(src[idx * $nb..(idx + 1) * $nb].try_into().unwrap())// the caller checked the length
      };                                                                        // a macro cannot name the lane's own reader
      if bits == W {                                                            // nothing was cut off
        for i in 0..ALP_BLK { out[i] = word(i).wrapping_add(base); }            // only the base was taken away
        return; }                                                               // no bits to collect
      let mask = (1 as $t << bits) - 1;                                         // the bits of one value
      for i in 0..ITERS {                                                       // each position is a stream of its own
        let mut pack: $t = 0;                                                   // the word that is read now
        for step in 0..W {                                                      // its values, one after another
          let shift = (step * bits) % W;                                        // where the value starts in the word
          let btf = W - shift;                                                  // bits left in the word from there
          let in_off = ITERS * (((step + 1) * bits) / W);                       // the word after this one
          let v = if btf < bits {                                               // the value goes on in the next word
            let m1 = (1 as $t << btf) - 1;                                      // its low bits, the top of this word
            let m2 = (1 as $t << (bits - btf)) - 1;                             // its high bits, the bottom of the next
            let mut v = (pack >> shift) & m1;                                   // the part that is here
            if step < W - 1 {                                                   // the last value of a position ends its word
              pack = word(i + in_off);                                          // the next word of this position
              v |= (pack & m2) << btf; }                                        // the high part above the low one
            v                                                                   // one whole value
          } else {                                                              // it lies within one word
            if shift == 0 {                                                     // a word was used up by the value before
              pack = if step < W - 1 { word(i + in_off) }                       // so take the next one
                else { 0 }; }                                                   // there is none after the last value
            (pack >> shift) & mask };                                           // cut its bits out
          out[i + ITERS * step] = v.wrapping_add(base); } } } }; }              // positions of one step lie side by side
def_ffor!(ffor_unpack_u64, u64, 64, 8);                                         // decimal values, and the right parts of 8-byte floats
def_ffor!(ffor_unpack_u32, u32, 32, 4);                                         // the right parts of 4-byte floats
def_ffor!(ffor_unpack_u16, u16, 16, 2);                                         // the left parts, as places in the dictionary
fn decode_alp(payload: &[u8], raw_size: usize, dst: &mut Vec<u8>)               // payload: a header, then blocks of 1024 floats
  -> Result<(), String> {                                                       // dst: the floats as they were
  if payload.len() < 4 { return Err("ch ALP: short header".into()); }           // version, float width, block length
  let meta = payload[0];                                                        // two fields in one byte
  let ver = meta & 0x0f;                                                        // of the layout
  let is_rd = (meta & 0x10) != 0;                                               // bits split in two, not decimals
  let fw = payload[1] as usize;                                                 // bytes of a float
  let blk_cnt = u16::from_le_bytes([payload[2], payload[3]]) as usize;          // values that a block holds
  if ver != 1 || !matches!(fw, 4 | 8) || blk_cnt != ALP_BLK                     // the one version there is, and its fixed block length
    || raw_size % fw != 0 {                                                     // and whole floats only
    return Err(format!("ch ALP: bad hdr ver={ver} fw={fw} blk={blk_cnt}")); }   // name all three: one is new or damaged
  room(dst, raw_size)?;                                                         // ALP says nothing itself about the size
  dst.resize(raw_size, 0);                                                      // also the last, shorter block
  let n_floats = raw_size / fw;                                                 // values to come
  let mut pos = 4usize;                                                         // behind the header
  let mut out_off = 0usize;                                                     // where the next block's floats go
  if !is_rd {                                                                   // floats that were decimal numbers
    // Standard ALP (decimal integerization + FFOR u64 + exceptions)
    let mut enc = [0u64; ALP_BLK];                                              // a block as whole numbers
    let mut rem = n_floats;                                                     // floats still to come
    while rem > 0 {                                                             // one block each time
      let cnt = rem.min(ALP_BLK);                                               // the last block holds fewer
      if pos >= payload.len() { return Err("ch ALP: truncated".into()); }       // the row count asks for more blocks
      let exp = payload[pos] as usize;                                          // digits after the point
      pos += 1;                                                                 // past it
      if exp == 255 {                                                           // a block that did not pay, as it was
        let nb = cnt * fw;                                                      // its floats without any header
        if pos + nb > payload.len() {                                           // fewer bytes than that
          return Err("ch ALP: truncated raw block".into()); }                   // the block ends inside a float
        dst[out_off..out_off + nb].copy_from_slice(&payload[pos..pos + nb]);    // a copy
        pos += nb;                                                              // the next block
      } else {                                                                  // a packed block
        if pos + 12 > payload.len() {                                           // the rest of the block's header
          return Err("ch ALP: truncated blk hdr".into()); }                     // the file ends in it
        let fac = payload[pos] as usize;                                        // power of ten taken out on top
        let exc_cnt = u16::from_le_bytes([payload[pos + 1],                     // floats that are no such number
          payload[pos + 2]]) as usize;                                          // they follow behind the block
        let bits = payload[pos + 3] as usize;                                   // bits kept for each number
        let base = i64::from_le_bytes(payload[pos + 4..pos + 12]                // the least number
          .try_into().unwrap()) as u64;                                         // wrapping sums need no sign
        pos += 12;                                                              // the packed numbers
        if exp >= POW10_F.len() || fac >= POW10_F.len()                         // both are positions in the table
          || bits > 64 {                                                        // no table entry, or no such lane
          return Err(format!("ch ALP: bad params e={exp} f={fac} b={bits}")); } // the three that are out of range
        let bp = bits * ALP_BLK / 8;                                            // a short block is filled up, so always 1024
        let exc_bytes = exc_cnt * (2 + fw);                                     // each has its place and its bits
        if pos + bp + exc_bytes > payload.len() {                               // both parts have to be there
          return Err("ch ALP: truncated payload".into()); }                     // before either is read
        ffor_unpack_u64(&payload[pos..pos + bp], &mut enc, bits, base);         // all 1024 numbers
        pos += bp;                                                              // behind the packed numbers come the exceptions
        let ef = POW10_F[fac];                                                  // the factor to undo
        let fe = ALP_FRACTIONS[exp];                                            // times this, never divided: see the table
        if fw == 4 {                                                            // 4-byte floats are computed as 8-byte ones
          for i in 0..cnt {                                                     // the numbers of this block
            let v = ((enc[i] as i64 as f64) * ef * fe) as f32;                  // and rounded once, at the end
            dst[out_off + i * 4..out_off + i * 4 + 4]                           // where the float belongs
              .copy_from_slice(&v.to_le_bytes()); }                             // bit for bit
        } else {                                                                // 8-byte floats
          for i in 0..cnt {                                                     // the numbers of this block
            let v = (enc[i] as i64 as f64) * ef * fe;                           // in the server's order of the two products
            dst[out_off + i * 8..out_off + i * 8 + 8]                           // at eight bytes a float
              .copy_from_slice(&v.to_le_bytes()); } }                           // no rounding after the product
        for _ in 0..exc_cnt {                                                   // then the ones that did not fit
          let idx = u16::from_le_bytes(                                         // its place in the block
            [payload[pos], payload[pos + 1]]) as usize;                         // 1024 rows need more than a byte
          pos += 2;                                                             // its bits come next
          if idx >= cnt { return Err("ch ALP: bad exc idx".into()); }           // outside the block: damaged
          dst[out_off + idx * fw..out_off + (idx + 1) * fw]                     // over the number put there above
            .copy_from_slice(&payload[pos..pos + fw]);                          // bit for bit, also a NaN
          pos += fw; } }                                                        // the next exception
      out_off += cnt * fw;                                                      // the next block's floats
      rem -= cnt; }                                                             // until all rows are there
  } else {                                                                      // floats without a decimal form
    // ALP RD (bit-split dictionary on high bits + FFOR right bits)
    if pos + 2 > payload.len() { return Err("ch ALP RD: short hdr".into()); }   // two bytes, then the dictionary
    let left_bits = payload[pos] as usize;                                      // bits of the left part
    let dict_sz = payload[pos + 1] as usize;                                    // left parts that occur often
    pos += 2;                                                                   // the dictionary itself
    if left_bits == 0 || left_bits > 16 || dict_sz == 0 || dict_sz > 8          // no left part at all, or more than the format has
      || pos + dict_sz * 2 > payload.len() {                                    // or the file ends inside it
      return Err("ch ALP RD: bad dict hdr".into()); }                           // damaged
    let mut dict = [0u16; 8];                                                   // room for the most there can be
    for i in 0..dict_sz {                                                       // as many as the file has
      dict[i] = u16::from_le_bytes([payload[pos], payload[pos + 1]]);           // one left part
      pos += 2; }                                                               // the next one
    let dict_bits = if dict_sz <= 1 { 0 }                                       // one entry needs no number
      else { (usize::BITS - (dict_sz - 1).leading_zeros()) as usize };          // bits that tell the entries apart
    let right_bits = fw * 8 - left_bits;                                        // the rest of the float
    let bp_left = dict_bits * ALP_BLK / 8;                                      // of 1024 places in the dictionary
    let bp_right = right_bits * ALP_BLK / 8;                                    // of 1024 right parts
    let mut enc_l = [0u16; ALP_BLK];                                            // one block's places
    let mut enc_r32 = [0u32; ALP_BLK];                                          // its right parts, for 4-byte floats
    let mut enc_r64 = [0u64; ALP_BLK];                                          // or for 8-byte ones
    let mut rem = n_floats;                                                     // floats still to come
    while rem > 0 {                                                             // one block each time
      let cnt = rem.min(ALP_BLK);                                               // the last block holds fewer
      if pos + 2 > payload.len() { return Err("ch ALP RD: eof".into()); }       // the row count asks for more
      let exc_cnt = u16::from_le_bytes([payload[pos], payload[pos + 1]])        // left parts that are not in the dictionary
        as usize;                                                               // or a mark
      pos += 2;                                                                 // past it
      if exc_cnt == 0xffff {                                                    // the mark: a block kept as it was
        let nb = cnt * fw;                                                      // its floats
        if pos + nb > payload.len() {                                           // fewer bytes than that
          return Err("ch ALP RD: truncated raw".into()); }                      // the file has fewer floats than rows
        dst[out_off..out_off + nb].copy_from_slice(&payload[pos..pos + nb]);    // a copy
        pos += nb;                                                              // the next block
      } else {                                                                  // a split block
        let exc_bytes = exc_cnt * (2 + fw);                                     // each has its place and its bits
        if pos + bp_left + bp_right + exc_bytes > payload.len() {               // all three parts have to be there
          return Err("ch ALP RD: truncated blk".into()); }                      // before any is read
        ffor_unpack_u16(&payload[pos..pos + bp_left], &mut enc_l, dict_bits, 0);// places in the dictionary
        pos += bp_left;                                                         // the right parts
        if fw == 4 {                                                            // two halves of 32 bits
          ffor_unpack_u32(&payload[pos..pos + bp_right], &mut enc_r32,          // at most 31 of them
            right_bits, 0);                                                     // no base was taken off
          pos += bp_right;                                                      // now only rare left parts are left
          for i in 0..cnt {                                                     // the floats of this block
            let di = enc_l[i] as usize;                                         // the left part's place
            if di >= dict_sz { return Err("ch ALP RD: dict".into()); }          // it names none: damaged
            let v = ((dict[di] as u32) << right_bits) | enc_r32[i];             // the two halves together
            dst[out_off + i * 4..out_off + i * 4 + 4]                           // the block's rows are contiguous
              .copy_from_slice(&v.to_le_bytes()); }                             // its two halves are one float again
        } else {                                                                // two halves of 64 bits
          ffor_unpack_u64(&payload[pos..pos + bp_right], &mut enc_r64,          // at most 63 of them
            right_bits, 0);                                                     // no base was taken off
          pos += bp_right;                                                      // the exceptions come after both streams
          for i in 0..cnt {                                                     // the floats of this block
            let di = enc_l[i] as usize;                                         // the left part's place
            if di >= dict_sz { return Err("ch ALP RD: dict".into()); }          // it names none: damaged
            let v = ((dict[di] as u64) << right_bits) | enc_r64[i];             // the two halves together
            dst[out_off + i * 8..out_off + i * 8 + 8]                           // a wide float's place
              .copy_from_slice(&v.to_le_bytes()); } }                           // all 64 bits, as they were
        for _ in 0..exc_cnt {                                                   // then the floats with a rare left part
          let idx = u16::from_le_bytes(                                         // its place in the block
            [payload[pos], payload[pos + 1]]) as usize;                         // the same form as the plain ALP has
          pos += 2;                                                             // its bits come next
          if idx >= cnt { return Err("ch ALP RD: exc idx".into()); }            // outside the block: damaged
          dst[out_off + idx * fw..out_off + (idx + 1) * fw]                     // over what was put there above
            .copy_from_slice(&payload[pos..pos + fw]);                          // the whole float, both halves
          pos += fw; } }                                                        // the next exception
      out_off += cnt * fw;                                                      // the next block's floats
      rem -= cnt; } }                                                           // until all rows are there
  Ok(()) }                                                                      // bytes left over do no harm
/// Decode an entire stream of concatenated ClickHouse CompressedWriteBuffer
/// blocks (e.g. `.cmrk2`, `.cmrk4`, `primary.cidx`, or small `.bin` files).
pub fn decode_ch_stream(data: &[u8]) -> Result<Vec<u8>, String> {               // small files only: all of it in memory
  let mut zs = Zs::default();                                                   // one decoder for all blocks
  let mut out = Vec::new();                                                     // the blocks, end to end
  let mut blk = Vec::new();                                                     // one block's bytes
  let mut off = 0usize;                                                         // where the next block starts
  while off < data.len() {                                                      // to the very end: a rest is an error
    let n = decode_ch_block(&data[off..], &mut blk, &mut zs)?;                  // with its checksum checked
    out.try_reserve(blk.len()).map_err(|_| WSFULL)?;                            // many blocks can still be too much
    out.extend_from_slice(&blk);                                                // behind the ones before
    off += n; }                                                                 // block and header
  Ok(out) }                                                                     // empty for an empty file
/// Does a file of `len` bytes that starts with `h` look like a stream of
/// compressed blocks? Its checksum decides: plain values can look like this.
pub fn framed(h: &[u8], len: u64) -> bool {                                     // h: at least BLOCK_HDR bytes, or false
  BlockHdr::parse(h).is_ok_and(|b| b.total_bytes() as u64 <= len                // the first block fits in the file
    && (b.method == METHOD_NONE || b.method == METHOD_LZ4                       // the two low codes
      || (METHOD_ZSTD..=0xa4).contains(&b.method))) }                           // and the block that begins at 0x90
/// Everything `r` unpacks. `take` is there for std's read_to_end, which
/// reports a refused allocation (for a vector that is new: it extends one
/// that holds data without asking); the lz4 decoder's own one aborts.
fn all_of(r: &mut impl Read) -> Result<Vec<u8>, String> {                       // to its end, or an lz4 frame's
  let mut out = Vec::new();                                                     // the size is not known
  r.take(u64::MAX).read_to_end(&mut out).map_err(io_text)?;                     // no limit is meant
  Ok(out) }                                                                     // unpacked
/// The bytes of a file, and whether more were asked for after the last one.
/// The lz4 decoder takes an end between two blocks for the end of the frame,
/// though the frame's own end mark is missing: only this tells them apart.
struct Ends<'a>(&'a [u8], bool);                                                // (what is left, was there too little)
impl Read for Ends<'_> {                                                        // below the decoder
  fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {                  // b: what the decoder still needs
    self.1 |= self.0.is_empty() && !b.is_empty();                               // a whole frame never gets here
    self.0.read(b) } }                                                          // as the slice alone would
/// Decompress an outer-compressed file (LZ4 Frame, ZSTD Frame, or ClickHouse
/// CompressedWriteBuffer stream) if detected by magic bytes. Files that were
/// joined to one hold one frame after another.
pub fn maybe_decompress_outer(data: &[u8]) -> Result<Option<Vec<u8>>, String> { // None: not packed
  if data.starts_with(&ZSTD_FRAME_MAGIC) {                                      // this decoder goes on to the next frame
    let mut d = zstd::stream::read::Decoder::new(data).ctx("zstd frame")?;      // no memory to begin
    return all_of(&mut d).ctx("zstd frame").map(Some); }                        // or damaged
  if data.starts_with(&LZ4_FRAME_MAGIC) {                                       // this one stops after each
    let mut d = lz4_flex::frame::FrameDecoder::new(Ends(data, false));          // watches for a cut file
    let mut out = all_of(&mut d).ctx("lz4 frame")?;                             // most files are one frame
    while !d.get_ref().0.is_empty() {                                           // another frame follows
      let more = all_of(&mut d).ctx("lz4 frame")?;                              // the next one
      out.try_reserve(more.len()).map_err(|_| WSFULL)?;                         // extend would abort
      out.extend_from_slice(&more); }                                           // frame after frame
    if d.get_ref().1 {                                                          // the decoder saw no error
      return Err("lz4 frame: the file ends early".into()); }                    // but rows are missing
    return Ok(Some(out)); }                                                     // all of it
  if framed(data, data.len() as u64) {                                          // no magic number: the header must do
    return decode_ch_stream(data).map(Some); }                                  // every block checks its own sum
  Ok(None) }                                                                    // neither magic: the file as it is
/// Encode one ClickHouse CompressedWriteBuffer block with CityHash128 checksum.
#[cfg(test)]                                                                    // L writes no blocks, only tests do
pub fn encode_ch_block(raw: &[u8], method: u8, level: i32) -> Result<Vec<u8>,   // level: of zstd
  String> {                                                                     // a whole block, ready to be a file
  let body = match method {                                                     // packed by one codec
    METHOD_NONE => raw.to_vec(),                                                // as it is
    METHOD_LZ4 => lz4_flex::block::compress(raw),                               // no frame around it
    METHOD_ZSTD => zstd::bulk::compress(raw, level)                             // a frame, as the server writes it
      .map_err(|e| format!("ch zstd compress: {e}"))?,                          // a level that does not exist
    m => return Err(format!("unsupported ch block codec 0x{m:02x}")), };        // the tests need no other
  let csz = (body.len() + 9) as u32;                                            // its own nine bytes count
  let usz = raw.len() as u32;                                                   // what the reader has to get
  let mut out = Vec::with_capacity(BLOCK_HDR + body.len());                     // the exact size
  out.extend_from_slice(&[0u8; 16]);                                            // the checksum's place, filled in last
  out.push(method);                                                             // the bytes it covers start here
  out.extend_from_slice(&csz.to_le_bytes());                                    // the packed size
  out.extend_from_slice(&usz.to_le_bytes());                                    // the size once unpacked
  out.extend_from_slice(&body);                                                 // the packed bytes
  let (lo, hi) = city_hash_128(&out[16..]);                                     // over all but itself
  out[0..8].copy_from_slice(&lo.to_le_bytes());                                 // low half first
  out[8..16].copy_from_slice(&hi.to_le_bytes());                                // as the server stores it
  Ok(out) }                                                                     // to be read by decode_ch_block
// ── CityHash128 v1.0.2 (exact ClickHouse checksum algorithm) ─────────────────
const K0: u64 = 0xc3a5c85c97cb3127;                                             // the constants are primes, by the authors
const K1: u64 = 0xb492b66fbe98f273;                                             // the most used one
const K2: u64 = 0x9ae16a3b2f90404f;                                             // also the hash of nothing
const K3: u64 = 0xc949d7c7509e6557;                                             // only in seeds and very short texts
#[inline] fn f64(b: &[u8], o: usize) -> u64 {                                   // eight bytes at o
  u64::from_le_bytes(b[o..o + 8].try_into().unwrap()) }                         // little endian on every machine
#[inline] fn f32(b: &[u8], o: usize) -> u32 {                                   // four bytes at o
  u32::from_le_bytes(b[o..o + 4].try_into().unwrap()) }                         // little endian on every machine
#[inline] fn smix(v: u64) -> u64 { v ^ (v >> 47) }                              // high bits into the low ones
#[inline] fn h16(u: u64, v: u64) -> u64 {                                       // two words to one
  const KMUL: u64 = 0x9ddfea08eb382d69;                                         // a constant of its own
  let mut a = (u ^ v).wrapping_mul(KMUL);                                       // a product mixes upwards
  a ^= a >> 47;                                                                 // so bring the top down
  let mut b = (v ^ a).wrapping_mul(KMUL);                                       // once more with the other word
  b ^= b >> 47;                                                                 // and down again
  b.wrapping_mul(KMUL) }                                                        // the last product
#[inline] fn hlen0_16(s: &[u8]) -> u64 {                                        // texts of 16 bytes or less
  let n = s.len();                                                              // each length class has its own rule
  if n > 8 {                                                                    // 9 to 16 bytes
    let a = f64(s, 0);                                                          // the first eight
    let b = f64(s, n - 8);                                                      // the last eight: they may overlap
    return h16(a, b.wrapping_add(n as u64).rotate_right(n as u32)) ^ b; }       // the length takes part, so "a" and "a\0" differ
  if n >= 4 {                                                                   // 4 to 8 bytes
    let a = f32(s, 0) as u64;                                                   // the first four
    return h16((n as u64).wrapping_add(a << 3), f32(s, n - 4) as u64); }        // the last four may overlap them
  if n > 0 {                                                                    // 1 to 3 bytes
    let a = s[0] as u32;                                                        // the first
    let b = s[n >> 1] as u32;                                                   // the middle one
    let c = s[n - 1] as u32;                                                    // the last, maybe the same byte
    let y = a.wrapping_add(b << 8);                                             // two of them
    let z = (n as u32).wrapping_add(c << 2);                                    // the length and the third
    return smix((y as u64).wrapping_mul(K2) ^ (z as u64).wrapping_mul(K3))      // mixed into one word
      .wrapping_mul(K2); }                                                      // spread over all its bits
  K2 }                                                                          // no bytes at all
#[inline] fn weak32(w: u64, x: u64, y: u64, z: u64, mut a: u64, mut b: u64)     // 32 bytes and two words of state to two
  -> (u64, u64) {                                                               // fast, weak: used with stronger steps
  a = a.wrapping_add(w);                                                        // the first word
  b = b.wrapping_add(a).wrapping_add(z).rotate_right(21);                       // the last word
  let c = a;                                                                    // kept for the end
  a = a.wrapping_add(x).wrapping_add(y);                                        // the two in the middle
  b = b.wrapping_add(a.rotate_right(44));                                       // carried over
  (a.wrapping_add(z), b.wrapping_add(c)) }                                      // the new state
#[inline] fn weak32_b(s: &[u8], o: usize, a: u64, b: u64) -> (u64, u64) {       // the same from memory
  weak32(f64(s, o), f64(s, o + 8), f64(s, o + 16), f64(s, o + 24), a, b) }      // its four words
fn city_murmur(s: &[u8], seed: (u64, u64)) -> (u64, u64) {                      // texts below 128 bytes
  let mut a = seed.0;                                                           // half the seed
  let mut b = seed.1;                                                           // the other half
  let (mut c, mut d);                                                           // two more words of state
  let l = s.len() as isize - 16;                                                // what is left before the last 16 bytes
  if l <= 0 {                                                                   // 16 bytes or fewer
    a = smix(a.wrapping_mul(K1)).wrapping_mul(K1);                              // only the seed goes into a
    c = b.wrapping_mul(K1).wrapping_add(hlen0_16(s));                           // the short hash of all bytes
    d = smix(a.wrapping_add(if s.len() >= 8 { f64(s, 0) } else { c }));         // the first eight once more, if there are
  } else {                                                                      // 17 bytes and more
    c = h16(f64(s, s.len() - 8).wrapping_add(K1), a);                           // the last eight bytes first
    d = h16(b.wrapping_add(s.len() as u64),                                     // and the length
      c.wrapping_add(f64(s, s.len() - 16)));                                    // with the eight before them
    a = a.wrapping_add(d);                                                      // the state before the loop
    let mut p = 0usize;                                                         // the first of the 16-byte steps
    let mut rem = l;                                                            // the end was used above
    loop {                                                                      // 16 bytes each time
      a ^= smix(f64(s, p).wrapping_mul(K1)).wrapping_mul(K1);                   // the first eight of them
      a = a.wrapping_mul(K1);                                                   // stirred
      b ^= a;                                                                   // into the other half
      c ^= smix(f64(s, p + 8).wrapping_mul(K1)).wrapping_mul(K1);               // the second eight
      c = c.wrapping_mul(K1);                                                   // stirred
      d ^= c;                                                                   // into its other half
      p += 16;                                                                  // the next 16
      rem -= 16;                                                                // the last ones may overlap the end
      if rem <= 0 { break; } } }                                                // signed, as it can go below 0
  a = h16(a, c);                                                                // four words to two
  b = h16(d, b);                                                                // each mixed with its neighbour
  (a ^ b, h16(b, a)) }                                                          // the 128 bits
pub fn city_hash_128_seed(s: &[u8], seed: (u64, u64)) -> (u64, u64) {           // any length, with a start state
  let n = s.len();                                                              // decides the way
  if n < 128 { return city_murmur(s, seed); }                                   // too short for the loop below
  let mut v = (0u64, 0u64);                                                     // 56 bytes of state: a pair
  let mut w = (0u64, 0u64);                                                     // another pair
  let mut x = seed.0;                                                           // and three words
  let mut y = seed.1;                                                           // from the seed
  let mut z = (n as u64).wrapping_mul(K1);                                      // from the length
  v.0 = (y ^ K1).rotate_right(49).wrapping_mul(K1).wrapping_add(f64(s, 0));     // the pairs start from the first bytes
  v.1 = v.0.rotate_right(42).wrapping_mul(K1).wrapping_add(f64(s, 8));          // the next eight
  w.0 = y.wrapping_add(z).rotate_right(35).wrapping_mul(K1).wrapping_add(x);    // the seed and the length
  w.1 = x.wrapping_add(f64(s, 88)).rotate_right(53).wrapping_mul(K1);           // a word further in, by the authors' choice
  let mut p = 0usize;                                                           // the main loop goes on from the first byte
  let mut rem = n;                                                              // bytes to come
  loop {                                                                        // 128 bytes a turn, in two halves
    x = x.wrapping_add(y).wrapping_add(v.0).wrapping_add(f64(s, p + 16))        // a word of the first 64 bytes
      .rotate_right(37).wrapping_mul(K1);                                       // 37, 42 and 33 are the authors' choice
    y = y.wrapping_add(v.1).wrapping_add(f64(s, p + 48))                        // another one
      .rotate_right(42).wrapping_mul(K1);                                       // so that no bit stays in its place
    x ^= w.1;                                                                   // crossed with the pairs
    y ^= v.0;                                                                   // so each word reaches the others
    z = (z ^ w.0).rotate_right(33);                                             // the third word
    v = weak32_b(s, p, v.1.wrapping_mul(K1), x.wrapping_add(w.0));              // the first 32 bytes
    w = weak32_b(s, p + 32, z.wrapping_add(w.1), y);                            // the second 32
    std::mem::swap(&mut z, &mut x);                                             // the words change places
    p += 64;                                                                    // the second half: the same steps
    x = x.wrapping_add(y).wrapping_add(v.0).wrapping_add(f64(s, p + 16))        // a word of the second 64 bytes
      .rotate_right(37).wrapping_mul(K1);                                       // as in the first half, on new words
    y = y.wrapping_add(v.1).wrapping_add(f64(s, p + 48))                        // another one
      .rotate_right(42).wrapping_mul(K1);                                       // both halves of the turn are alike
    x ^= w.1;                                                                   // crossed with the pairs
    y ^= v.0;                                                                   // as in the first half
    z = (z ^ w.0).rotate_right(33);                                             // the third word
    v = weak32_b(s, p, v.1.wrapping_mul(K1), x.wrapping_add(w.0));              // its first 32 bytes
    w = weak32_b(s, p + 32, z.wrapping_add(w.1), y);                            // its second 32
    std::mem::swap(&mut z, &mut x);                                             // the words change places
    p += 64;                                                                    // the next 128
    rem -= 128;                                                                 // taken from the count
    if rem < 128 { break; } }                                                   // the rest is done from its end
  y = y.wrapping_add(w.0.rotate_right(37).wrapping_mul(K0).wrapping_add(z));    // the pairs flow into the words
  x = x.wrapping_add(v.0.wrapping_add(z).rotate_right(49).wrapping_mul(K0));    // before the rest
  let mut tail = 0usize;                                                        // bytes done, counted from the end
  while tail < rem {                                                            // up to four pieces
    tail += 32;                                                                 // the last one can reach back before p
    y = y.wrapping_sub(x).rotate_right(42).wrapping_mul(K0)                     // y - x: the server's version 1.0.2
      .wrapping_add(v.1);                                                       // the state of the piece before
    w.0 = w.0.wrapping_add(f64(s, p + rem - tail + 16));                        // a word of this piece
    x = x.rotate_right(49).wrapping_mul(K0).wrapping_add(w.0);                  // the words take turns
    w.0 = w.0.wrapping_add(v.0);                                                // crossed with the pair
    v = weak32_b(s, p + rem - tail, v.0, v.1); }                                // all 32 bytes
  x = h16(x, v.0);                                                              // seven words to two
  y = h16(y, w.0);                                                              // the other pair
  (h16(x.wrapping_add(v.1), w.1).wrapping_add(y),                               // the low half
  h16(x.wrapping_add(w.1), y.wrapping_add(v.1))) }                              // the high half
pub fn city_hash_128(s: &[u8]) -> (u64, u64) {                                  // as the server calls it, without a seed
  let n = s.len();                                                              // the seed comes from the text itself
  if n >= 16 {                                                                  // the first 16 bytes are the seed
    city_hash_128_seed(&s[16..], (f64(s, 0) ^ K3, f64(s, 8)))                   // and are not hashed again
  } else if n >= 8 {                                                            // 8 to 15 bytes
    city_hash_128_seed(&[],                                                     // nothing is left to hash
      (f64(s, 0) ^ ((n as u64).wrapping_mul(K0)),                               // the first eight and the length
      f64(s, n - 8) ^ K1))                                                      // the last eight
  } else {                                                                      // below 8 bytes
    city_hash_128_seed(s, (K0, K1)) } }                                         // a fixed seed
#[cfg(test)]                                                                    // not in the library
mod tests {                                                                     // blocks made by hand
  use super::*;                                                                 // private parts too
  #[test]                                                                       // what both plugin directions rely on
  fn varuint_and_str_roundtrip() {                                              // written, then read
    let vals = [0u64, 1, 127, 128, 16383, 16384, u32::MAX as u64, u64::MAX];    // around each change of length
    let mut buf = Vec::new();                                                   // all of them, end to end
    for &v in &vals { write_varuint(v, &mut buf); }                             // one to ten bytes
    let mut p = 0;                                                              // the reader's position
    for &v in &vals { assert_eq!(read_varuint(&buf, &mut p).unwrap(), v); }     // each comes back
    assert_eq!(p, buf.len());                                                   // and nothing is left
    buf.clear();                                                                // now strings
    write_ch_str(b"", &mut buf);                                                // length 0
    write_ch_str(b"clickhouse-native", &mut buf);                               // length 17
    p = 0;                                                                      // and read once more
    assert_eq!(read_ch_str(&buf, &mut p).unwrap(), b"");                        // the empty one
    assert_eq!(read_ch_str(&buf, &mut p).unwrap(), b"clickhouse-native");       // the other
    assert_eq!(p, buf.len()); }                                                 // and nothing is left
  /// Bytes from their hex text.
  fn hex(h: &str) -> Vec<u8> {                                                  // a test vector as it is printed
    (0..h.len()).step_by(2).map(|i|                                             // two digits a byte
      u8::from_str_radix(&h[i..i + 2], 16).unwrap()).collect() }                // a typing error stops the test
  /// The Native file of one UInt8 column `a` with the rows 0..n, modulo 256.
  fn native(n: usize) -> Vec<u8> {                                              // what the server was given to pack
    let mut f = vec![1u8];                                                      // one column
    write_varuint(n as u64, &mut f);                                            // n rows
    write_ch_str(b"a", &mut f);                                                 // its name
    write_ch_str(b"UInt8", &mut f);                                             // its type
    f.extend((0..n).map(|i| i as u8));                                          // the values
    f }                                                                         // the same bytes the server read
  /// `clickhouse compressor --none` (27.1) wrote these sums over native(n).
  #[test]                                                                       // each length takes another path of the hash
  fn checksums_of_a_real_server() {                                             // 16 bytes in front of each block
    for (n, sum) in [(1, "a38fc5474a73e08a4feff4b4e3fe8b9a"),                   // 20 bytes
      (100, "199307a22066f75d8d521f52000b7382"),                                // 119: below the long loop
      (130, "622a394a02ffd760b06de8a3c02ea109"),                                // 150: one turn and a tail
      (190, "3d054e375eea36c32678cd4f8cff53b4"),                                // 210: a longer tail
      (298, "d4c23acb5ee926c38e447802f39251f7"),                                // 319: two turns
      (1000, "1134e19743be0d36a712f030e05c8c07")] {                             // 1020: many turns
      let raw = native(n);                                                      // what the block holds
      let mut f = hex(sum);                                                     // the block begins with its sum
      f.push(METHOD_NONE);                                                      // stored as it is
      f.extend((raw.len() as u32 + 9).to_le_bytes());                           // packed size, with this header
      f.extend((raw.len() as u32).to_le_bytes());                               // plain size
      f.extend(&raw);                                                           // the bytes
      assert_eq!(maybe_decompress_outer(&f).unwrap().unwrap(), raw);            // the whole file as one block
      for at in [0, 15, 24, 25, f.len() - 1] {                                  // the sum, the header, the bytes
        f[at] ^= 1;                                                             // one bit
        assert!(decode_ch_stream(&f).unwrap_err().contains("damaged")           // is always seen
          || at == 24);                                                         // a longer size can also be cut short
        f[at] ^= 1; }                                                           // and put back
      assert!(decode_ch_stream(&f[..f.len() - 1]).is_err()); }                  // a short block is an error too
    let small = concat!("50f54c37b03c9f9cdc9c2686825b4082",                     // 15 bytes: under 16 the hash starts another way
      "020f00000006000000414243444546");                                        // six letters, stored as they are
    assert_eq!(decode_ch_stream(&hex(small)).unwrap(), b"ABCDEF"); }            // the end of most columns is a small block
  /// `clickhouse compressor --codec NAME(WIDTH)` (27.1) wrote these blocks.
  #[test]                                                                       // the bytes are the server's, not ours
  fn delta_codecs_of_a_real_server() {                                          // Delta, DoubleDelta and Gorilla
    let raw: Vec<u8> = (0..34).map(|i| (i * i / 3 + i * 7) as u8).collect();    // 34: two bytes more than 32
    let i64s = [0, 1, 2, 3, 100, 101, 50, 1 << 40, -1 << 62, i64::MAX,          // every size of second difference
      i64::MIN, 0, 0, 0, 7000, -7000, 7000, -7000];                             // and no change at all
    let i32s = [0, 1, 2, 3, 100, 101, 50, 1 << 30, i32::MIN, i32::MAX,          // the same edges for Int32
      0, 0, 0, 7000, -7000, 7000];                                              // 16 values
    let f64s = [0.0f64, 1.5, 1.5, 1.25, -3.75, 1e300, f64::NAN,                 // the same value again, and far ones
      f64::INFINITY, 5e-324, 1.1, 1.2, 1.3];                                    // 1.1 to 1.3 reuse no window
    let f32s = [0.0f32, 1.5, 1.5, 1.25, -3.75, 1e30, f32::NAN, 1.1];            // a real has fewer digits
    let le64 = |v: &[i64]| v.iter().flat_map(|x| x.to_le_bytes())               // as a column stores them
      .collect::<Vec<u8>>();                                                    // raw bytes, as a block holds them
    let le32 = |v: &[i32]| v.iter().flat_map(|x| x.to_le_bytes())               // four bytes each
      .collect::<Vec<u8>>();                                                    // for both 32-bit types
    let le16 = |v: &[u16]| v.iter().flat_map(|x| x.to_le_bytes())               // two bytes each
      .collect::<Vec<u8>>();                                                    // for both 16-bit cases
    let bits64: Vec<i64> = f64s.iter().map(|x| x.to_bits() as i64)              // floats by their bits
      .collect();                                                               // so nan compares equal
    let bits32: Vec<i32> = f32s.iter().map(|x| x.to_bits() as i32)              // reals go through the codecs as bits
      .collect();                                                               // for Gorilla(4)
    let mut zs = Zs::default();                                                 // decode_ch_block wants one
    let mut got = Vec::new();                                                   // reused, as in a read
    for (want, block) in [                                                      // plain bytes, and the server's block
      (raw.clone(), concat!("9ed4098426ab57bc18e6febbbbf85493922d000000",       // Delta(1)
        "22000000010000070809090a0b0b0c0d0d0e0f0f10111112131314151516",         // no odd bytes
        "17171819191a1b1b1c1d")),                                               // 34 differences
      (raw.clone(), concat!("dd38b845782bdf833751f5785560f3ee922d000000",       // Delta(2)
        "22000000020000070f111213151617191a1b1d1e1f212223252627282a2b",         // 17 differences
        "2d2e2f31323335363738")),                                               // of two bytes
      (raw.clone(), concat!("d30857048b073dee954b732491895ccc922d000000",       // Delta(4)
        "22000000040200070f18212b27292c2f313437393c3f414447494c4e5153",         // two odd bytes in front
        "56595c5f616467696b6e")),                                               // 8 differences
      (raw.clone(), concat!("417ebe99584ba0eb8eb99f19a3cf59cb922d000000",       // Delta(8)
        "22000000080200070f18212b36414d5a585d63686d73787d83888d92979c",         // two odd bytes in front
        "a2a7adb2b7bdc3c8ccd2")),                                               // 4 differences
      (raw, concat!("008bd8ec6c0c5bd84f36618b5648751d914400000022000000",       // Delta(4),LZ4 as one column has it
        "02928282380000002d000000f01e922d00000022000000040200070f1821",         // the list of codecs, then LZ4
        "2b27292c2f313437393c3f414447494c4e515356595c5f616467696b6e")),         // which holds the Delta block
      (le64(&i64s), concat!("370d337c241c28dde81202e57627f301946a000000",       // DoubleDelta(8)
        "9000000008001200000000000000000000000100000000000000317f57ee",         // 18 values, the first two whole
        "7f0000010000000000fe00000ffffffffe6fc000003fffffffffbe800000",         // then bits
        "0000000003f7ffffffffffffffefffffffffffffffffbc000036afe80005",         // with the 64-bit form
        "207f000036affa0001b57c")),                                             // and the 12-bit one
      ([b"ab".to_vec(), le32(&i32s)].concat(), concat!(                         // DoubleDelta(4) after two odd bytes
        "b38659bda64eb218226d82cdc6bc3ee594430000004200000004026162",           // "ab" is stored as it is
        "100000000000000001000000317f57ee7e4000000098fb00000003dfffff",         // 16 values
        "ffbf000000007ffffffe7800006d5fd0000a40fe00006d5f")),                   // differences past 32 bits wrap
      (le16(&[5, 0x8000, 0x7fff, 0, 1, 2]), concat!("3e8e768b83405df4",         // DoubleDelta(2)
        "604fe0ce863fd19a94210000000c0000000200060000000500fb7ff40003",         // both ends of the range
        "ffdfa0001fff7d0000fffe")),                                             // padded with ones
      (vec![5, 0, 255, 128, 127, 1, 1, 1], concat!("5482ca1e5ecdb504",          // DoubleDelta(1)
        "296dda5e6ddbdb0194190000000800000001000800000005fb81ebee3eeb",         // the narrowest
        "e63e80")),                                                             // three equal values at the end
      ([b"xyz".to_vec(), le64(&bits64)].concat(), concat!(                      // Gorilla(8) after three odd bytes
        "edc3f1347b9fc7e66d73b0cb3793592b955f00000063000000080378797a",         // "xyz"
        "0c0000000000000000000000c217ffd980bc01ffff701f5f1cf21e44003a",         // 12 values
        "cf00e7f21e44003acf000400000000000182ffff8000000000000cffc666",         // nan and infinity
        "666666666e00055555555555530007fffffffffffe")),                         // new windows to the end
      (le32(&bits32), concat!("d91a6d261a4adc5fd727361cde9a5154952a00",         // Gorilla(4)
        "00002000000004000800000000000000c447fb485e033ff703f6273e5960",         // 8 values
        "e89f2cb85f8099999a")),                                                 // the last one is 1.1
      (le16(&[1, 2, 2, 65535, 0]), concat!("eaaf44aa42a38af99d756d04",          // Gorilla(2)
        "6682b90a95190000000a0000000200050000000100f85b087ffedfffe0")),         // the xor fills the value
      (vec![1, 2, 2, 255, 0, 1], concat!("58a510f231d48e4a31702026f9",          // Gorilla(1)
        "47893495170000000600000001000600000001f16c47edff0080")),               // the narrowest
    ] {                                                                         // each through the door a read uses
      let b = hex(block);                                                       // the server's bytes
      assert_eq!(decode_ch_block(&b, &mut got, &mut zs), Ok(b.len()));          // the sum holds and all is used
      assert_eq!(got, want, "{block}");                                         // the values, bit for bit
      for n in BLOCK_HDR..b.len() {                                             // the same payload, cut anywhere
        let _ = decode_inner(b[16], &b[BLOCK_HDR..n], want.len(),               // past the checksum
          &mut got, &mut zs); }                                                 // an error or not, but no panic
      for at in BLOCK_HDR..b.len() {                                            // and with one byte changed, anywhere
        for x in [1u8, 0x80, 0xff] {                                            // one bit, the sign, all of it
          let mut d = b.clone();                                                // damage a copy
          d[at] ^= x;                                                           // the checksum would have stopped this
          let _ = decode_inner(d[16], &d[BLOCK_HDR..],                          // so go past it
            want.len(), &mut got, &mut zs); } } }                               // an error or not, but no panic
    let fpc = hex(concat!("25fd3d6b050571212b4e3cf433543d159824000000",         // FPC(12,8), which L does not decode
      "18000000080c08000000000000f03f000000000000e03f9700000000000018"));       // the block is sound
    assert_eq!(decode_ch_block(&fpc, &mut got, &mut zs).unwrap_err(),           // so the error must name the codec
      "nyi: clickhouse codec FPC"); }                                           // as the column definition does
  #[test]                                                                       // one block of each kind of layout
  fn t64_multiple_and_alp_codecs() {                                            // with known values
    let mut zs = Zs::default();                                                 // as in a worker
    let mut dst = Vec::new();                                                   // used again by every case
    // 1) T64 constant (num_bits = 0) + 1-bit + multi-bit Byte & Bit modes
    // Constant Int32 = 42, 70 elems
    let mut pay = vec![8u8];                                                    // Int32, Byte mode
    pay.extend_from_slice(&42i64.to_le_bytes());                                // the least value
    pay.extend_from_slice(&42i64.to_le_bytes());                                // is the greatest, so nothing follows
    decode_inner(METHOD_T64, &pay, 70 * 4, &mut dst, &mut zs).unwrap();         // more than one block of 64
    for c in dst.chunks_exact(4) {                                              // each row
      assert_eq!(i32::from_le_bytes(c.try_into().unwrap()), 42); }              // is the one value
    // 1-bit UInt8 (0 or 1, 10 elems): 1 block of 8 bytes
    let mut pay1 = vec![1u8];                                                   // UInt8
    pay1.extend_from_slice(&0u64.to_le_bytes());                                // the least value
    pay1.extend_from_slice(&1u64.to_le_bytes());                                // the greatest: one bit
    let mask10: u64 = 0b10_1010_0101;                                           // ten rows
    pay1.extend_from_slice(&mask10.to_le_bytes());                              // the block is 8 bytes, also when short
    decode_inner(METHOD_T64, &pay1, 10, &mut dst, &mut zs).unwrap();            // one byte a value
    for i in 0..10 { assert_eq!(dst[i], ((mask10 >> i) & 1) as u8); }           // each bit is a row
    // 10-bit Int32 in byte mode: 65 values, so 2 blocks, each with one
    // plane of bytes and two of bits
    let orig: Vec<i32> = (0..65).map(|i| -100 + i * 7).collect();               // [-100..348] -> 10 bits signed
    let mut pay10 = vec![8u8];                                                  // type Int32, byte planes
    pay10.extend_from_slice(&(-100i64).to_le_bytes());                          // the least
    pay10.extend_from_slice(&(348i64).to_le_bytes());                           // the greatest: a sign, so 10 bits
    for b in 0..2 {                                                             // 64 values, then one
      let mut bp0 = [0u8; 64];                                                  // the plane of the low bytes
      let mut p8 = 0u64;                                                        // and one for bit 8
      let mut p9 = 0u64;                                                        // and one for bit 9, the sign
      for i in 0..64.min(orig.len() - b * 64) {                                 // the rows of this block
        let v = orig[b * 64 + i] as u32;                                        // its bits, two's complement
        bp0[i] = (v & 0xff) as u8;                                              // the low byte
        if ((v >> 8) & 1) != 0 { p8 |= 1u64 << i; }                             // its place in the plane
        if ((v >> 9) & 1) != 0 { p9 |= 1u64 << i; } }                           // the high bits are not stored
      pay10.extend_from_slice(&bp0);                                            // byte planes come first
      pay10.extend_from_slice(&p8.to_le_bytes());                               // then the bits
      pay10.extend_from_slice(&p9.to_le_bytes()); }                             // from low to high
    decode_inner(METHOD_T64, &pay10, 65 * 4, &mut dst, &mut zs).unwrap();       // signs on both sides of zero
    for (i, c) in dst.chunks_exact(4).enumerate() {                             // every row
      assert_eq!(i32::from_le_bytes(c.try_into().unwrap()), orig[i]); }         // with its sign back
    // 2) Multiple([T64, LZ4]) with real 9-byte ClickHouse inner headers
    let mut inner_t64 = Vec::new();                                             // as the first codec left it
    inner_t64.push(METHOD_T64);                                                 // which codec
    inner_t64.extend_from_slice(&((9 + pay10.len()) as u32).to_le_bytes());     // with the header
    inner_t64.extend_from_slice(&((65 * 4) as u32).to_le_bytes());              // once unpacked
    inner_t64.extend_from_slice(&pay10);                                        // the block from above
    let lz = lz4_flex::block::compress(&inner_t64);                             // the second codec, over the first
    let mut multi = vec![2u8, METHOD_T64, METHOD_LZ4];                          // the list, in the order of the definition
    multi.push(METHOD_LZ4);                                                     // the outer block is the last codec's
    multi.extend_from_slice(&((9 + lz.len()) as u32).to_le_bytes());            // with its header
    multi.extend_from_slice(&(inner_t64.len() as u32).to_le_bytes());           // what it unpacks to
    multi.extend_from_slice(&lz);                                               // its bytes
    decode_inner(METHOD_MULTI, &multi, 65 * 4, &mut dst, &mut zs).unwrap();     // two steps back
    for (i, c) in dst.chunks_exact(4).enumerate() {                             // every row
      assert_eq!(i32::from_le_bytes(c.try_into().unwrap()), orig[i]); }         // as without the second codec
    // 3) ALP STD (Float64, bits=0 + exception) & ALP RD (Float32 raw)
    let mut alp = vec![1u8, 8u8];                                               // ver=1 STD, f64
    alp.extend_from_slice(&(ALP_BLK as u16).to_le_bytes());                     // the block length, always 1024
    alp.push(1); alp.push(0);                                                   // exp=1, fac=0 -> *0.1
    alp.extend_from_slice(&1u16.to_le_bytes());                                 // 1 exception
    alp.push(0);                                                                // bits=0 -> all base
    alp.extend_from_slice(&125i64.to_le_bytes());                               // 125 * 0.1 = 12.5
    alp.extend_from_slice(&2u16.to_le_bytes());                                 // exc at idx 2
    alp.extend_from_slice(&std::f64::consts::PI.to_le_bytes());                 // its bits, at place 2
    decode_inner(METHOD_ALP, &alp, 4 * 8, &mut dst, &mut zs).unwrap();          // four rows of a block of 1024
    let f64s: Vec<f64> = dst.chunks_exact(8)                                    // back as floats
      .map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect();            // and compared as values below
    assert_eq!(f64s, vec![12.5, 12.5, std::f64::consts::PI, 12.5]); }           // 125 tenths, and the exception
  #[test]                                                                       // the reader must see the end mark
  fn an_lz4_file_cut_between_blocks_is_an_error() {                             // it read as a shorter table before
    use std::io::Write;                                                         // the encoder is a writer
    let raw: Vec<u8> = (0..300_000u32).flat_map(|i| i.wrapping_mul(i)           // many blocks of 64 KB
      .to_le_bytes()).collect();                                                // that pack badly
    let info = lz4_flex::frame::FrameInfo::new()                                // as the server's own writer
      .block_size(lz4_flex::frame::BlockSize::Max64KB);                         // so that there are borders
    let mut e = lz4_flex::frame::FrameEncoder::with_frame_info(info, vec![]);   // into memory
    e.write_all(&raw).unwrap();                                                 // the whole table
    let file = e.finish().unwrap();                                             // with its end mark
    let get = |b: &[u8]| maybe_decompress_outer(b).map(Option::unwrap);         // it is an lz4 file
    assert!(get(&file).unwrap() == raw);                                        // whole: fine
    assert!(get(&[&file[..], &file].concat()).unwrap()                          // two that were joined
      == [&raw[..], &raw].concat());                                            // are both read
    let (mut at, mut cuts) = (7, 0);                                            // behind the frame's header
    while at + 4 < file.len() {                                                 // block after block
      let n = u32::from_le_bytes(file[at..at + 4].try_into().unwrap());         // its size
      assert!(get(&file[..at]).is_err(), "cut at {at}");                        // the file ends where a block could start
      at += 4 + (n & 0x7fff_ffff) as usize;                                     // the top bit says that it is not packed
      cuts += 1; }                                                              // one border
    assert!(cuts > 10 && at + 4 == file.len(), "{cuts} {at}");                  // the walk stopped at the end mark
    assert!(get(&file[..file.len() - 4]).is_err()); }                           // only the end mark is missing
  #[test]                                                                       // widths above eight bytes
  fn delta_of_wide_values() {                                                   // Delta(16) and Delta(32) were refused as damage
    for w in [1usize, 2, 4, 8, 16, 32] {                                        // every width
      let mut x = 7u64;                                                         // a small random generator
      let raw: Vec<u8> = (0..100 * w + w / 2).map(|_| {                         // w/2 bytes that do not fill a value
        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);                // all bits change, so sums carry
        (x >> 56) as u8                                                         // the best bits
      }).collect();                                                             // the values as the server had them
      let skip = raw.len() % w;                                                 // those come first
      let mut p = vec![w as u8, 0];                                             // the head of a Delta payload
      p.extend_from_slice(&raw[..skip]);                                        // then the bytes without a value
      let mut last = vec![0u8; w];                                              // the value before
      for v in raw[skip..].chunks_exact(w) {                                    // subtract byte by byte
        let mut borrow = 0i32;                                                  // from the lower byte
        for (a, b) in v.iter().zip(&last) {                                     // the lowest first
          let d = *a as i32 - *b as i32 - borrow;                               // as on paper
          p.push(d as u8);                                                      // modulo 256
          borrow = (d < 0) as i32; }                                            // for the next byte
        last.copy_from_slice(v); }                                              // the next one differs from this
      let mut out = Vec::new();                                                 // the answer
      decode_inner(METHOD_DELTA, &p, raw.len(), &mut out, &mut Zs::default())   // as a block has it
        .unwrap();                                                              // no width is refused
      assert!(out == raw, "width {w}");                                         // byte for byte
      let bits = decode_inner(METHOD_DD, &p, raw.len(), &mut out,               // the same head
        &mut Zs::default());                                                    // in a codec with values of 8 bytes at most
      assert!(bits.is_err(), "width {w}"); }                                    // the wide ones must not reach its 8 byte buffer
    let no = decode_inner(0x99, &[0; 9], 9, &mut Vec::new(),                    // a codec that L does not have
      &mut Zs::default()).unwrap_err();                                         // is refused
    assert_eq!(no, "nyi: clickhouse codec DEFLATE_QPL"); } }                    // by its name
