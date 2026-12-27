//! types — ClickHouse type string parser and L type mapping.
use crate::ffi::*;                                                              // L's type numbers, nulls and lanes
#[derive(Clone, Debug, PartialEq, Eq)]                                          // compared between sources
pub enum ChType {                                                               // what a column holds, by the server's names
  Bool,                                                                         // one byte, 0 or 1
  Int8, Int16, Int32, Int64,                                                    // signed
  UInt8, UInt16, UInt32, UInt64,                                                // unsigned
  Float32, Float64,                                                             // IEEE, little endian
  Date, Date32,                                                                 // days since 1970, two bytes or four
  DateTime,                                                                     // u32 seconds
  DateTime64(u8),                                                               // i64 10^-scale s
  String,                                                                       // any bytes, with a length in front
  FixedString(usize),                                                           // bytes that are filled up with zeros
  Uuid,                                                                         // 16B two u64 LE
  IPv4,                                                                         // u32
  Decimal32(u8),                                                                // i32, scale
  Decimal64(u8),                                                                // i64, scale
  Decimal128(u8),                                                               // i128, scale
  Enum8(Vec<(i8, Vec<u8>)>),                                                    // one byte, and the name of each value
  Enum16(Vec<(i16, Vec<u8>)>),                                                  // two bytes, and the name of each value
  Nullable(Box<ChType>),                                                        // a map of nulls beside the values
  LowCardinality(Box<ChType>),                                                  // a dictionary and places in it
  Unsupported(String), }                                                        // its name, for the refusal
impl ChType {                                                                   // what can be asked of a type
  pub fn parse(s: &str) -> Self {                                               // as the file spells it; it never fails
    let s = s.trim();                                                           // inner types can have blanks around them
    let bad = || ChType::Unsupported(s.to_string());                            // every refusal names the whole type
    if let Some(inner) = strip_wrap(s, "Nullable") {                            // a null mask in front of the values
      if inner.trim_start().starts_with("Nullable(") {                          // the server has no such type
        return bad(); }                                                         // and a long chain of them would use up the stack
      return ChType::Nullable(Box::new(Self::parse(inner))); }                  // the type under the mask
    if let Some(inner) = strip_wrap(s, "LowCardinality") {                      // a dictionary and keys
      let t = if inner.contains("LowCardinality(") { bad() }                    // never nested, as above
        else { Self::parse(inner) };                                            // any type the reader has a decoder for
      return match t.unwrap_inner() {                                           // look under Nullable
        ChType::Unsupported(_) | ChType::Enum8(_) | ChType::Enum16(_)           // the server refuses these inside a dictionary
          | ChType::Decimal32(_) | ChType::Decimal64(_)                         // so no file has them
          | ChType::Decimal128(_) => bad(),                                     // and nothing was tested against one
        _ => ChType::LowCardinality(Box::new(t)), }; }                          // strings, numbers, dates, times, UUID and IPv4
    if let Some(inner) = strip_wrap(s, "FixedString") {                         // before the plain names
      if let Ok(n @ 1..=0xff_ffff) = inner.trim().parse() {                     // the server's own limits: 1 byte to 16 MB
        return ChType::FixedString(n); } }                                      // bytes of each value
    if let Some(inner) = strip_wrap(s, "DateTime64") {                          // before DateTime, which begins the same
      let p = inner.split(',').next().unwrap_or("3").trim();                    // the zone behind it has no effect on the value
      if let Ok(sc @ 0..=9) = p.parse() {                                       // the server has nothing finer than nanoseconds
        return ChType::DateTime64(sc); } }                                      // digits of the second
    if strip_wrap(s, "DateTime").is_some() || s == "DateTime" {                 // with a zone or without
      return ChType::DateTime; }                                                // whole seconds
    for (name, p) in [("Decimal32", 9), ("Decimal64", 18),                      // the short names give the scale only
      ("Decimal128", 38), ("Decimal", 0)] {                                     // the long one gives both
      let Some(inner) = strip_wrap(s, name) else { continue; };                 // another name
      let (p, sc) = match inner.split_once(',') {                               // Decimal(P, S) or Decimal(P)
        Some((p, sc)) if name == "Decimal" => (p.trim().parse(), sc),           // both are there
        _ if p == 0 => (inner.trim().parse(), "0"),                             // no scale means 0
        _ => (Ok(p), inner), };                                                 // the scale alone
      return match (p.unwrap_or(0), sc.trim().parse()) {                        // 0 and an error are refused below
        (p @ 1..=9, Ok(sc)) if sc <= p => ChType::Decimal32(sc),                // a scale past the digits is damage
        (p @ 10..=18, Ok(sc)) if sc <= p => ChType::Decimal64(sc),              // and would index past the powers of ten
        (p @ 19..=38, Ok(sc)) if sc <= p => ChType::Decimal128(sc),             // so it is held here, once
        _ => bad(), }; }                                                        // 39 to 76 digits: 256 bits, not read
    if let Some(inner) = strip_wrap(s, "Enum8") {                               // one byte each
      if let Some(e) = parse_enum(inner) {                                      // else it is an unknown type
        return ChType::Enum8(e.into_iter().map(|(k, v)| (k as i8, v))           // the values fit, as the server made them
          .collect()); } }                                                      // names by number
    if let Some(inner) = strip_wrap(s, "Enum16") {                              // two bytes each
      if let Some(e) = parse_enum(inner) {                                      // else it is an unknown type
        return ChType::Enum16(e.into_iter().map(|(k, v)| (k as i16, v))         // the values fit, as the server made them
          .collect()); } }                                                      // names by number
    match s {                                                                   // names without arguments
      "Bool" => ChType::Bool,                                                   // 0 or 1
      "Int8" => ChType::Int8,                                                   // -128 to 127
      "Int16" => ChType::Int16,                                                 // L's short
      "Int32" => ChType::Int32,                                                 // L's int
      "Int64" => ChType::Int64,                                                 // eight bytes
      "UInt8" => ChType::UInt8,                                                 // L has no unsigned lane of its own
      "UInt16" => ChType::UInt16,                                               // also what a Date is made of
      "UInt32" => ChType::UInt32,                                               // also what a DateTime is made of
      "UInt64" => ChType::UInt64,                                               // can be more than a long holds
      "Float32" => ChType::Float32,                                             // L's real
      "Float64" => ChType::Float64,                                             // L's float
      "Date" => ChType::Date,                                                   // from 1970 to 2149
      "Date32" => ChType::Date32,                                               // also before 1970
      "String" => ChType::String,                                               // not always UTF-8
      "UUID" => ChType::Uuid,                                                   // two halves, each reversed
      "IPv4" => ChType::IPv4,                                                   // a number of four bytes
      _ => bad(), } }                                                           // Array, Tuple, Map, IPv6, Int128 and the rest
  pub fn l_type(&self, wide: bool) -> Result<i16, String> {                     // wide: large UInt64 as text
    match self {                                                                // the smallest lane that holds every value
      ChType::Bool => Ok(KB),                                                   // L's boolean
      ChType::Int8 | ChType::UInt8 | ChType::Int16 => Ok(KH),                   // a byte in L is no number
      ChType::UInt16 | ChType::Int32 => Ok(KI),                                 // one size up for the unsigned one
      ChType::UInt32 | ChType::Int64 | ChType::IPv4 => Ok(KJ),                  // one size up; an address stays a number
      ChType::UInt64 => Ok(if wide { KS } else { KJ }),                         // a long is an error above its range
      ChType::Float32 => Ok(KE),                                                // L's 4-byte float
      ChType::Float64 => Ok(KF),                                                // float
      ChType::Date | ChType::Date32 => Ok(KD),                                  // days
      ChType::DateTime | ChType::DateTime64(_) => Ok(KP),                       // nanoseconds, like L's timestamp
      ChType::String | ChType::FixedString(_) | ChType::Enum8(_)                // text becomes symbols
        | ChType::Enum16(_) => Ok(KS),                                          // and so do the names of an enum
      ChType::Uuid => Ok(KUU),                                                  // L's guid
      ChType::Decimal32(0) | ChType::Decimal64(0) => Ok(KJ),                    // no digits after the point: exact
      ChType::Decimal32(_) | ChType::Decimal64(_)                               // a float: 15 digits are exact
        | ChType::Decimal128(_) => Ok(KF),                                      // also the wide ones
      ChType::Nullable(inner) | ChType::LowCardinality(inner) =>                // a null has its place in L's own lane
        inner.l_type(wide),                                                     // as the inner type
      ChType::Unsupported(s) => Err(format!("nyi: clickhouse type {s}")), } }   // only now, so other columns can be read
  /// Wire byte size per row for fixed-width non-null, non-LC types.
  pub fn fixed_wire_width(&self) -> Option<usize> {                             // None: the length varies, or it is not known
    match self {                                                                // as in the file
      ChType::Bool | ChType::Int8 | ChType::UInt8 | ChType::Enum8(_) => Some(1),// values, or places among an enum's names
      ChType::Int16 | ChType::UInt16 | ChType::Date                             // a day count needs no more until 2149
        | ChType::Enum16(_) => Some(2),                                         // an enum of up to 65,536 names
      ChType::Int32 | ChType::UInt32 | ChType::Float32 | ChType::Date32         // also seconds, addresses and small decimals
        | ChType::DateTime | ChType::IPv4 | ChType::Decimal32(_) => Some(4),    // an address, too
      ChType::Int64 | ChType::UInt64 | ChType::Float64                          // eight bytes
        | ChType::DateTime64(_) | ChType::Decimal64(_) => Some(8),              // also the scaled ones
      ChType::Uuid | ChType::Decimal128(_) => Some(16),                         // sixteen bytes
      ChType::FixedString(n) => Some(*n),                                       // its own length
      _ => None, } }                                                            // a wrapper asks its inner type itself
  /// True if raw wire bytes equal L's native lane bytes verbatim (no shift,
  /// no widening, no endian swap).
  pub fn is_zero_copy_lane(&self) -> bool {                                     // decides if a block is read straight into L
    matches!(self, ChType::Int16 | ChType::Int32 | ChType::Int64                // the same width and the same bits
      | ChType::Float32 | ChType::Float64 | ChType::Decimal64(0)) }             // floats: a NaN is made L's null afterwards
  pub fn is_string_like(&self) -> bool {                                        // decides between symbols and lanes
    match self {                                                                // through any wrapper
      ChType::String | ChType::FixedString(_) | ChType::Enum8(_)                // bytes
        | ChType::Enum16(_) => true,                                            // numbers with names
      ChType::Nullable(t) | ChType::LowCardinality(t) => t.is_string_like(),    // what is inside decides
      _ => false, } }                                                           // numbers
  /// The names of an enum are the table's: an ALTER changes them there and
  /// rewrites no part.  Does the table's type `self` name every number that the
  /// part's knows?  None: they agree, or are no two enums of one width.
  pub fn renames(&self, part: &ChType) -> Option<bool> {                        // part: the same column as an older part has it
    fn all<N: PartialEq>(a: &[(N, Vec<u8>)], b: &[(N, Vec<u8>)]) -> bool {      // for both widths
      b.iter().all(|(n, _)| a.iter().any(|(m, _)| m == n)) }                    // is every number of b in a, whatever its name?
    let null = |t: &ChType| matches!(t, ChType::Nullable(_));                   // with a map of nulls beside it
    if self == part || null(self) != null(part) { return None; }                // another layout is for the caller to judge
    match (self.unwrap_inner(), part.unwrap_inner()) {                          // under Nullable
      (ChType::Enum8(a), ChType::Enum8(b)) => Some(all(a, b)),                  // of one byte
      (ChType::Enum16(a), ChType::Enum16(b)) => Some(all(a, b)),                // of two bytes
      _ => None, } }                                                            // any other types
  pub fn is_low_card(&self) -> bool {                                           // is there a dictionary?
    matches!(self, ChType::LowCardinality(_)) }                                 // always the outer wrapper
  pub fn is_nullable(&self) -> bool {                                           // is there a map, or a null in the dictionary?
    match self {                                                                // the two wrappers have one order
      ChType::Nullable(_) => true,                                              // a map
      ChType::LowCardinality(t) => matches!(**t, ChType::Nullable(_)),          // place 0 of the dictionary is null
      _ => false, } }                                                           // no wrapper for it
  /// One value, as stored, of a row without one. A sparse column leaves out
  /// the rows whose bytes are zero, an enum's too; where the part has no
  /// such column (`absent`), an enum is its lowest code and a Date32 is
  /// 1900-01-01.
  pub fn default_bytes(&self, absent: bool) -> Vec<u8> {                        // both rules as the servers apply them
    match self {                                                                // the others are zero either way
      ChType::Date32 if absent => (-25567i32).to_le_bytes().to_vec(),           // days from 1970-01-01
      ChType::Enum8(m) if absent => m.iter().map(|e| e.0).min()                 // names of an enum are kept by number
        .unwrap_or(0).to_le_bytes().to_vec(),                                   // an enum has at least one
      ChType::Enum16(m) if absent => m.iter().map(|e| e.0).min()                // two
        .unwrap_or(0).to_le_bytes().to_vec(),                                   // low byte first
      t => vec![0; t.fixed_wire_width().unwrap_or(0)], } }                      // empty for text
  pub fn unwrap_inner(&self) -> &ChType {                                       // the type of the values
    match self {                                                                // one wrapper or two
      ChType::Nullable(t) | ChType::LowCardinality(t) => t.unwrap_inner(),      // step inside
      _ => self, } }                                                            // no wrapper left
  /// ClickHouse type spelling for `ch_write` from an L lane type.
  pub fn from_l_type(lt: i16) -> Result<&'static str, String> {                 // lt: of the column in L
    match lt {                                                                  // the type that keeps every value
      KB => Ok("Bool"),                                                         // 0 or 1
      KG => Ok("UInt8"),                                                        // a byte in L is unsigned as well
      KH => Ok("Int16"),                                                        // nulls are in the map, not in the lane
      KI | KM | KU | KV | KT => Ok("Int32"),                                    // months, minutes, seconds and times as numbers
      KJ | KN => Ok("Int64"),                                                   // a timespan as nanoseconds
      KE => Ok("Float32"),                                                      // the bits are the same
      KF | KZ => Ok("Float64"),                                                 // an old datetime as a number of days
      KD => Ok("Date32"),                                                       // a date of any year
      KP => Ok("DateTime64(9, 'UTC')"),                                         // the nanosecond stays; UTC, as L's has no zone
      KUU => Ok("UUID"),                                                        // the halves are turned when written
      KS => Ok("String"),                                                       // bytes
      _ => Err(format!("ch_write: unsupported L type {lt}")), } } }             // a list has no type here
/// `s` cut at every `sep` that is outside brackets and quotes.
pub fn split_top(s: &str, sep: u8) -> Vec<&str> {                               // sep outside brackets and quotes
  let (mut out, mut depth, mut start) = (Vec::new(), 0i32, 0usize);             // pieces, and the open one
  let (mut quote, mut skip) = (0u8, false);                                     // the open quote; after a backslash
  for (i, c) in s.bytes().enumerate() {                                         // sep and quotes are ASCII
    if skip { skip = false; continue; }                                         // an escaped byte
    match c {                                                                   // by what it opens or closes
      b'\\' if quote != 0 => skip = true,                                       // the next byte is text
      b'`' | b'\'' if quote == 0 => quote = c,                                  // a name or a string opens
      _ if quote != 0 => if c == quote { quote = 0 },                           // and closes, or goes on
      b'(' => depth += 1,                                                       // opens
      b')' => depth -= 1,                                                       // closes
      _ if c == sep && depth == 0 => {                                          // a cut
        out.push(s[start..i].trim());                                           // the piece before it
        start = i + 1; }                                                        // the next one
      _ => {} } }                                                               // text
  let tail = s[start..].trim();                                                 // after the last cut
  if !tail.is_empty() { out.push(tail); }                                       // none after a closing sep
  out }                                                                         // in order
fn strip_wrap<'a>(s: &'a str, name: &str) -> Option<&'a str> {                  // what is between NAME( and )
  let rest = s.strip_prefix(name)?;                                             // another name
  let rest = rest.strip_prefix('(')?.strip_suffix(')')?;                        // one name can begin another
  Some(rest) }                                                                  // with blanks and commas as they are
/// The byte that a backslash and `c` stand for in the server's text.
fn unesc(c: u8) -> u8 {                                                         // quotes and the backslash stand for themselves
  match c {                                                                     // the letters it writes
    b'0' => 0, b'a' => 7, b'b' => 8, b't' => 9, b'n' => 10,                     // as in C
    b'v' => 11, b'f' => 12, b'r' => 13, _ => c, } }                             // anything else is itself
/// The text from after an opening quote `q` to the next one: its bytes without
/// the escapes, and how many bytes it took with the closing quote. The files
/// in JSON use this form too; they write a control character as `\u001F`,
/// the others as `\x1F`.
pub fn quoted(b: &[u8], q: u8) -> Option<(Vec<u8>, usize)> {                    // None: no end, or no such character
  let (mut v, mut i) = (Vec::new(), 0);                                         // the text so far
  loop {                                                                        // to the first quote that is not escaped
    let c = *b.get(i)?;                                                         // the bytes end inside the text
    i += 1;                                                                     // past it
    if c == q { return Some((v, i)); }                                          // its end
    if c != b'\\' { v.push(c); continue; }                                      // itself
    let e = *b.get(i)?;                                                         // what follows the backslash
    i += 1;                                                                     // past it
    let n = match e { b'x' => 2, b'u' if q == b'"' => 4, _ => 0 };              // hex digits after it
    if n == 0 { v.push(unesc(e)); continue; }                                   // a letter, a quote or a slash
    let h = std::str::from_utf8(b.get(i..i + n)?).ok()?;                        // the digits
    let h = u32::from_str_radix(h, 16).ok()?;                                   // their value
    i += n;                                                                     // past them
    if n == 2 { v.push(h as u8); continue; }                                    // only the first half of a pair is there
    v.extend_from_slice(char::from_u32(h)?                                      // half a pair is refused
      .encode_utf8(&mut [0; 4]).as_bytes()); } }                                // as UTF-8
/// `quoted` for a name, which must be UTF-8.
pub fn quoted_name(s: &str, q: u8) -> Option<(String, usize)> {                 // s: from after its quote
  let (v, n) = quoted(s.as_bytes(), q)?;                                        // its bytes
  Some((String::from_utf8(v).ok()?, n)) }                                       // L's symbols can hold others, the server's files not
fn parse_enum(s: &str) -> Option<Vec<(i32, Vec<u8>)>> {                         // 'name' = number, and so on; None: it is something else
  let mut out = Vec::new();                                                     // in the order of the definition
  let b = s.as_bytes();                                                         // names are bytes
  let mut i = 0;                                                                // the place in s
  while i < b.len() {                                                           // one pair each time
    while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b',') {         // between pairs
      i += 1; }                                                                 // or in front of the first
    if i >= b.len() { break; }                                                  // blanks at the end
    if b[i] != b'\'' { return None; }                                           // a name always has quotes
    let (name, n) = quoted(&b[i + 1..], b'\'')?;                                // the label, any bytes
    i += 1 + n;                                                                 // past both quotes
    while i < b.len() && (b[i].is_ascii_whitespace() || b[i] == b'=') {         // the sign between the two
      i += 1; }                                                                 // blanks around it
    let start = i;                                                              // the number
    while i < b.len() && (b[i] == b'-' || b[i].is_ascii_digit()) { i += 1; }    // with its own sign
    let v: i32 = std::str::from_utf8(&b[start..i]).ok()?.parse().ok()?;         // Enum16 needs 16 bits, so 32 are enough
    out.push((v, name)); }                                                      // number first, as it is what gets looked up
  Some(out) }                                                                   // at least one pair, or an empty list
/// Convert between ClickHouse UUID (two LE u64 halves) and RFC 4122 Guid.
#[inline(always)]                                                               // once a value, both when reading and writing
pub fn swap_uuid_halves(src: &[u8], dst: &mut [u8]) {                           // self-inverse byte swap
  let lo = u64::from_be_bytes(src[0..8].try_into().unwrap());                   // the first half, reversed
  let hi = u64::from_be_bytes(src[8..16].try_into().unwrap());                  // the second half
  dst[0..8].copy_from_slice(&lo.to_le_bytes());                                 // back in the other order
  dst[8..16].copy_from_slice(&hi.to_le_bytes()); }                              // so the function undoes itself
/// The float nearest to `v` / 10^`sc`; `div` is 10^`sc`. One division of exact
/// floats rounds once. Past 2^53 or 10^22 they are not exact: go through text.
#[inline(always)]                                                               // the first arm is the usual one
fn scaled(v: i128, sc: u8, div: f64) -> f64 {                                   // for Decimal64 and Decimal128
  if v.unsigned_abs() < 1 << 53 && sc < 23 { v as f64 / div }                   // both exact, so the result is right
  else { format!("{v}e-{sc}").parse().unwrap_or(NF) } }                         // the parser rounds the true value once
pub const POW10_F: [f64; 19] = [                                                // powers that a double holds exactly
  1e0, 1e1, 1e2, 1e3, 1e4, 1e5, 1e6, 1e7, 1e8, 1e9,                             // one for each number of digits
  1e10, 1e11, 1e12, 1e13, 1e14, 1e15, 1e16, 1e17, 1e18,                         // up to those of Decimal64
];                                                                              // a double holds each of them exactly
/// Decode `n` non-null fixed-width wire values of ClickHouse base type `ty`
/// into destination L column slice starting at row `off`.
pub unsafe fn decode_fixed_slice(ty: &ChType,                                   // n values of one type from raw to the lanes at off
  raw: &[u8], col: &Column<'_>, off: usize, n: usize, who: &str,                // the caller keeps off + n within the column
) -> Result<(), String> {                                                       // only for a short input or a value that does not fit
  let w = ty.fixed_wire_width().ok_or_else(|| format!("{who}: not fixed"))?;    // text and wrappers go elsewhere
  if raw.len() < n * w {                                                        // the file ends too early
    return Err(format!("{who}: short fixed data {} < {}", raw.len(), n * w)); } // both numbers
  match ty {                                                                    // one loop for each pair of types
    ChType::Bool => {                                                           // any value but 0 is true
      let o = v_g(col).add(off);                                                // the first lane
      for i in 0..n { *o.add(i) = (raw[i] != 0) as u8; } }                      // to 0 or 1, as L needs it
    ChType::Int8 => {                                                           // signed bytes
      let o = v_h(col).add(off);                                                // two bytes a lane
      for i in 0..n { *o.add(i) = (raw[i] as i8) as i16; } }                    // with the sign
    ChType::UInt8 => {                                                          // unsigned bytes
      let o = v_h(col).add(off);                                                // two bytes a lane
      for i in 0..n { *o.add(i) = raw[i] as i16; } }                            // no sign to extend
    ChType::Int16 => {                                                          // bits are taken as they are
      std::ptr::copy_nonoverlapping(raw.as_ptr(),                               // the packed block gives no alignment
        v_h(col).add(off).cast(), n * 2); }                                     // so bytes are copied, not lanes
    ChType::UInt16 => {                                                         // 65,535 does not fit in a short
      let o = v_i(col).add(off);                                                // L's int lanes
      for i in 0..n {                                                           // one widening a value
        let v = u16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]);               // little endian
        *o.add(i) = v as i32; } }                                               // never negative
    ChType::Int32 => {                                                          // L's int has the same bits
      std::ptr::copy_nonoverlapping(raw.as_ptr(),                               // a column can start anywhere in a block
        v_i(col).add(off).cast(), n * 4); }                                     // memcpy takes any address
    ChType::UInt32 | ChType::IPv4 => {                                          // 4,294,967,295 does not fit in an int
      let o = v_j(col).add(off);                                                // L's long lanes
      for i in 0..n {                                                           // a loop that vectorises
        let s = &raw[4 * i..4 * i + 4];                                         // from an address that can be odd
        *o.add(i) = u32::from_le_bytes(s.try_into().unwrap()) as i64; } }       // never negative
    ChType::Int64 => {                                                          // L's long has the same bits
      std::ptr::copy_nonoverlapping(raw.as_ptr(),                               // also from the middle of a stream
        v_j(col).add(off).cast(), n * 8); }                                     // as many bytes as lanes
    ChType::UInt64 => {                                                         // the same size, another range
      let o = v_j(col).add(off);                                                // the range is checked for each one
      for i in 0..n {                                                           // until the first that is too large
        let s = &raw[8 * i..8 * i + 8];                                         // its eight bytes
        let v = u64::from_le_bytes(s.try_into().unwrap());                      // with all 64 bits
        if v > i64::MAX as u64 {                                                // it would become negative
          return Err(format!("{who}: UInt64 {v} overflows i64")); }             // and the option `wide` would show it
        *o.add(i) = v as i64; } }                                               // it fits
    ChType::Float32 => {                                                        // copied first, then the NaNs are made alike
      let o = v_e(col).add(off);                                                // L's real lanes
      std::ptr::copy_nonoverlapping(raw.as_ptr(), o.cast(), n * 4);             // copied as bytes
      for i in 0..n { if (*o.add(i)).is_nan() { *o.add(i) = NE; } } }           // every NaN is L's one null
    ChType::Float64 => {                                                        // the same for doubles
      let o = v_f(col).add(off);                                                // L's float lanes
      std::ptr::copy_nonoverlapping(raw.as_ptr(), o.cast(), n * 8);             // copied as bytes
      for i in 0..n { if (*o.add(i)).is_nan() { *o.add(i) = NF; } } }           // every NaN is L's one null
    ChType::Date => {                                                           // the short form of a day
      let o = v_i(col).add(off);                                                // L keeps a day in an int
      for i in 0..n {                                                           // another epoch
        let d = u16::from_le_bytes([raw[2 * i], raw[2 * i + 1]]) as i32;        // days since 1970
        *o.add(i) = d - DAY2000; } }                                            // days since 2000
    ChType::Date32 => {                                                         // the long form of a day
      let o = v_i(col).add(off);                                                // the same width, so only the epoch differs
      for i in 0..n {                                                           // also days before 1970
        let s = &raw[4 * i..4 * i + 4];                                         // signed, unlike a Date
        let d = i32::from_le_bytes(s.try_into().unwrap());                      // days since 1970, also negative
        *o.add(i) = d.checked_sub(DAY2000).unwrap_or(NI); } }                   // a date that L cannot hold is null
    ChType::DateTime => {                                                       // unsigned seconds
      let o = v_j(col).add(off);                                                // L's timestamp lanes
      for i in 0..n {                                                           // seconds to nanoseconds
        let s = &raw[4 * i..4 * i + 4];                                         // the second as the server stores it
        let sec = u32::from_le_bytes(s.try_into().unwrap()) as i64;             // seconds since 1970
        *o.add(i) = (sec - SEC2000) * 1_000_000_000; } }                        // nanoseconds since 2000: always fits
    ChType::DateTime64(sc) => {                                                 // ticks of 10^-sc seconds since 1970
      let o = v_j(col).add(off);                                                // L counts nanoseconds since 2000
      let ns = 10i64.pow(9 - *sc as u32);                                       // of one tick: parse allows no scale past 9
      let (t0, most) = (NS2000 / ns, (i64::MAX - 1) / ns);                      // 2000 in ticks, and the ticks L can hold either side of it
      let tick = |i: usize| i64::from_le_bytes(                                 // the server's number
        raw[8 * i..8 * i + 8].try_into().unwrap());                             // raw's length is checked above
      let fits = |v: i64| v.checked_sub(t0)                                     // the server's range is wider than L's
        .is_some_and(|t| (-most..=most).contains(&t));                          // null and both infinities stay free
      let mut bad = false;                                                      // one test for all rows, so the loop has no exit
      for i in 0..n {                                                           // every row
        let v = tick(i);                                                        // ticks since 1970
        bad |= !fits(v);                                                        // seen after the loop
        *o.add(i) = v.wrapping_sub(t0).wrapping_mul(ns); }                      // exact when it fits
      if bad {                                                                  // name the first one
        let v = (0..n).map(tick).find(|&v| !fits(v)).unwrap_or(0);              // there is one
        return Err(format!("{who}: DateTime64({sc}) {v} is {}",                 // the number as the server stores it
          "outside 1707.09.22 to 2292.04.10")); } }                             // the days L's timestamp ends on
    ChType::Uuid => {                                                           // sixteen bytes
      let o = v_g(col).add(off * 16);                                           // as many in L
      for i in 0..n {                                                           // a guid at a time
        let dst = std::slice::from_raw_parts_mut(o.add(i * 16), 16);            // its place
        swap_uuid_halves(&raw[i * 16..i * 16 + 16], dst); } }                   // both halves turned
    ChType::Decimal32(0) => {                                                   // whole numbers
      let o = v_j(col).add(off);                                                // exact, so a long and not a float
      for i in 0..n {                                                           // its digits are all in front of the point
        let s = &raw[4 * i..4 * i + 4];                                         // a 32-bit decimal
        *o.add(i) = i32::from_le_bytes(s.try_into().unwrap()) as i64; } }       // the sign is kept
    ChType::Decimal32(sc) => {                                                  // with digits after the point
      let div = POW10_F[*sc as usize];                                          // at most nine of them
      let o = v_f(col).add(off);                                                // floats
      for i in 0..n {                                                           // divided, never multiplied by 0.1
        let s = &raw[4 * i..4 * i + 4];                                         // the digits without their point
        *o.add(i) = i32::from_le_bytes(s.try_into().unwrap()) as f64 / div; } } // one division, so rounded once
    ChType::Decimal64(0) => {                                                   // whole numbers of eight bytes
      std::ptr::copy_nonoverlapping(raw.as_ptr(),                               // a decimal is stored as a plain long
        v_j(col).add(off).cast(), n * 8); }                                     // so nothing is computed
    ChType::Decimal64(sc) => {                                                  // with digits after the point
      let (o, div) = (v_f(col).add(off), 10f64.powi(*sc as i32));               // the scale once, not for every row
      for i in 0..n {                                                           // eight bytes each
        let v = i64::from_le_bytes(raw[8 * i..][..8].try_into()                 // the unscaled value
          .unwrap());                                                           // always eight bytes: checked above
        *o.add(i) = scaled(v as i128, *sc, div); } }                            // rounded once
    ChType::Decimal128(sc) => {                                                 // the same at sixteen bytes
      let (o, div) = (v_f(col).add(off), 10f64.powi(*sc as i32));               // up to 18 digits after the point
      for i in 0..n {                                                           // sixteen bytes each
        let v = i128::from_le_bytes(raw[16 * i..][..16].try_into()              // the unscaled value
          .unwrap());                                                           // always sixteen bytes: checked above
        *o.add(i) = scaled(v, *sc, div); } }                                    // rounded once
    _ => return Err(format!("{who}: unsupported fixed type {ty:?}")), }         // cannot happen while fixed_wire_width agrees
  Ok(()) }                                                                      // all lanes are filled
/// Decode one fixed-width wire value to a comparable i64/f64/i32 L scalar for
/// `ch_meta` min/max statistics (stored straight into a `Column` slot `g`).
pub unsafe fn decode_fixed_one(ty: &ChType,                                     // one value, for a bound of a key column
  raw: &[u8], col: &Column<'_>, g: usize, who: &str,                            // g: the row group's place in the statistics
) -> Result<(), String> {                                                       // an error means that the bound is not known
  let r = decode_fixed_slice(ty, raw, col, g, 1, who);                          // one value
  if r.is_err() { put_null(col.ty, col, g); }                                   // a bound that L cannot hold is no bound
  r }                                                                           // the caller may go on without it
/// Fill `n` rows of `col` at `off` with the value of the rows that a sparse
/// column leaves out: 1970-01-01 for a date, 0 for a number.
pub unsafe fn fill_ch_default(ty: &ChType, col: &Column<'_>, off: usize,        // the rows are ours
  n: usize, who: &str) -> Result<(), String> {                                  // a type without a width has none
  if n == 0 { return Ok(()); }                                                  // no first row
  let w = width(col.ty);                                                        // bytes a lane
  decode_fixed_one(ty, &ty.default_bytes(false), col, off, who)?;               // the first one, as if it were stored
  let at = v_g(col).add(off * w);                                               // where it is
  let mut done = 1;                                                             // rows filled
  while done < n {                                                              // twice as many each time
    let k = done.min(n - done);                                                 // never past the end
    std::ptr::copy_nonoverlapping(at, at.add(done * w), k * w);                 // whole lanes
    done += k; }                                                                // filled
  Ok(()) }                                                                      // as decoded
#[cfg(test)]                                                                    // not in the library
mod tests {                                                                     // names to types
  use super::*;                                                                 // private parts too
  #[test]                                                                       // each name a column can have
  fn parse_and_map_types() {                                                    // and the L type that comes out
    assert_eq!(ChType::parse("Bool").l_type(false).unwrap(), KB);               // one bit in a byte
    assert_eq!(ChType::parse("Int8").l_type(false).unwrap(), KH);               // not L's byte
    assert_eq!(ChType::parse("UInt8").l_type(false).unwrap(), KH);              // not L's byte
    assert_eq!(ChType::parse("Int16").l_type(false).unwrap(), KH);              // a short stays a short
    assert_eq!(ChType::parse("UInt16").l_type(false).unwrap(), KI);             // the next lane up
    assert_eq!(ChType::parse("Int32").l_type(false).unwrap(), KI);              // an int stays an int
    assert_eq!(ChType::parse("UInt32").l_type(false).unwrap(), KJ);             // up to 4,294,967,295
    assert_eq!(ChType::parse("Int64").l_type(false).unwrap(), KJ);              // a long stays a long
    assert_eq!(ChType::parse("UInt64").l_type(false).unwrap(), KJ);             // checked while reading
    assert_eq!(ChType::parse("UInt64").l_type(true).unwrap(), KS);              // or as text
    assert_eq!(ChType::parse("Float32").l_type(false).unwrap(), KE);            // four bytes in both
    assert_eq!(ChType::parse("Float64").l_type(false).unwrap(), KF);            // float
    assert_eq!(ChType::parse("Date").l_type(false).unwrap(), KD);               // from two bytes
    assert_eq!(ChType::parse("Date32").l_type(false).unwrap(), KD);             // from four
    assert_eq!(ChType::parse("DateTime").l_type(false).unwrap(), KP);           // without a zone
    assert_eq!(ChType::parse("DateTime('UTC')").l_type(false).unwrap(), KP);    // with a zone
    assert_eq!(ChType::parse("DateTime64(3, 'UTC')").l_type(false).unwrap(),    // digits and a zone
      KP);                                                                      // nanoseconds
    assert_eq!(ChType::parse("UUID").l_type(false).unwrap(), KUU);              // guid
    assert_eq!(ChType::parse("IPv4").l_type(false).unwrap(), KJ);               // a number
    assert_eq!(ChType::parse("Decimal(9, 2)").l_type(false).unwrap(), KF);      // a fraction
    assert_eq!(ChType::parse("Decimal(18, 0)").l_type(false).unwrap(), KJ);     // whole numbers stay exact
    assert_eq!(ChType::parse("String").l_type(false).unwrap(), KS);             // symbols
    assert_eq!(ChType::parse("FixedString(16)").l_type(false).unwrap(), KS);    // the length has no effect
    assert_eq!(ChType::parse("Nullable(Int32)").l_type(false).unwrap(), KI);    // the inner type's
    assert_eq!(ChType::parse("LowCardinality(Nullable(String))")                // two wrappers
      .l_type(false).unwrap(), KS);                                             // the innermost type's
    assert_eq!(ChType::parse("Enum8('a' = 1, 'b' = 2)").l_type(false)           // names, not numbers
      .unwrap(), KS);                                                           // its numbers never reach L
    assert_eq!(ChType::parse("Enum16('x' = -1, 'y' = 300)").l_type(false)       // a negative number
      .unwrap(), KS); }                                                         // more than a byte holds
  #[test]                                                                       // names as columns.txt and Native files have them
  fn refuses_by_the_whole_name() {                                              // types L does not read, and damaged ones
    for t in ["Array(Int32)", "IPv6", "Nullable(Int128)",                       // the server has these
      "LowCardinality(Decimal(9, 2))", "LowCardinality(IPv6)",                  // a dictionary over something not read
      "LowCardinality(Enum8('a' = 1))", "Decimal(76, 5)",                       // 256 bits
      "Decimal(9, 50)", "Decimal(9, 10)", "Decimal(0, 0)",                      // a scale past the digits
      "Decimal(18)x", "Decimal(18, 256)", "DateTime64(10)",                     // finer than nanoseconds
      "FixedString(0)", "FixedString(16777216)",                                // past the server's own limits
      "Nullable(Nullable(Int8))",                                               // never nested
      "LowCardinality(LowCardinality(String))"] {                               // nor this
      let e = ChType::parse(t).l_type(false).unwrap_err();                      // an error, never a guess
      assert!(e.starts_with("nyi: clickhouse type ")                            // the words the q tests look for
        && t.contains(&e[21..]), "{t}: {e}"); }                                 // and the type, or what is under its Nullable
    let deep = "Nullable(".repeat(1 << 20) + "Int8";                            // a damaged file can hold any text
    assert!(ChType::parse(&deep).l_type(false).is_err());                       // no recursion, so no stack to run out of
    let deep = "Nullable( ".repeat(1 << 20) + "Int8";                           // a blank before each inner type
    assert!(ChType::parse(&deep).l_type(false).is_err());                       // is no way round it
    for (t, want) in [("LowCardinality(FixedString(4))", KS),                   // dictionaries the reader decodes
      ("LowCardinality(Nullable(Int64))", KJ),                                  // key 0 is the null
      ("LowCardinality(UUID)", KUU), ("LowCardinality(Date)", KD),              // fixed widths
      ("Decimal(9)", KJ), ("Decimal64(18)", KF),                                // the other two ways to write a decimal
      ("Decimal(38, 38)", KF), ("DateTime64(9)", KP)] {                         // the ends of the ranges
      assert_eq!(ChType::parse(t).l_type(false), Ok(want), "{t}"); } }          // the L type
  #[test]                                                                       // expected values: the nearest float of the exact decimal
  fn decimals_are_the_nearest_float() {                                         // two roundings can miss it by one
    for (v, sc, want) in [(12169508571428571i128, 10, 1216950.8571428571),      // past 2^53: the quotient of two rounded floats
      (-432098765401428571, 7, -43209876540.1428571),                           // negative
      (1234567890123456789012345678901234567, 10,                               // 37 digits
        123456789012345678901234567.8901234567),                                // far past 2^53
      (-225, 2, -2.25), (1, 38, 1e-38), (0, 38, 0.0)] {                         // small ones, and a scale past 10^22
      assert_eq!(scaled(v, sc, 10f64.powi(sc as i32)), want); } } }             // equal to the last bit
