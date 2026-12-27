//! Values cross the plugin boundary through L's public SDK. Decode buffers
//! are owned by this adapter and published only after their workers join.
//! The plugins compile this file into themselves; their `say!` puts the name
//! of the plugin into an error.
#![allow(dead_code)]                                                            // each plugin uses the parts that it needs
use crate::Ctx;                                                                 // adapter interfaces
use l::sys::*;                                                                  // raw SDK declarations
use l::{                                                                        // L handles and operations
  Attr, Date, Datetime, Guid, InputLane, Minute, Month, ReadLane,               // SDK lane types for borrowed and copying reads
    Second, Sym, Time, Timespan, Timestamp, Val, ValRef, };                     // symbol and temporal wrappers
use std::cell::UnsafeCell;                                                      // interior mutability
use std::collections::HashMap;                                                  // lookup tables
use std::mem::MaybeUninit;                                                      // storage layout and ownership
use std::ptr::NonNull;                                                          // raw pointer operations
pub const KB: i16 = L_BOOL as i16;                                              // SDK tag for boolean lanes
pub const KUU: i16 = L_GUID as i16;                                             // SDK tag for GUID lanes
pub const KG: i16 = L_BYTE as i16;                                              // SDK tag for byte lanes
pub const KH: i16 = L_I16 as i16;                                               // SDK tag for short lanes
pub const KI: i16 = L_I32 as i16;                                               // SDK tag for int lanes
pub const KJ: i16 = L_I64 as i16;                                               // SDK tag for long lanes
pub const KE: i16 = L_F32 as i16;                                               // SDK tag for real lanes
pub const KF: i16 = L_F64 as i16;                                               // SDK tag for float lanes
pub const KS: i16 = L_SYM as i16;                                               // SDK tag for symbol lanes
pub const KP: i16 = L_TIMESTAMP as i16;                                         // SDK tag for timestamp lanes
pub const KM: i16 = L_MONTH as i16;                                             // SDK tag for month lanes
pub const KD: i16 = L_DATE as i16;                                              // SDK tag for date lanes
pub const KZ: i16 = L_DATETIME as i16;                                          // SDK tag for datetime lanes
pub const KN: i16 = L_TIMESPAN as i16;                                          // SDK tag for timespan lanes
pub const KU: i16 = L_MINUTE as i16;                                            // SDK tag for minute lanes
pub const KV: i16 = L_SECOND as i16;                                            // SDK tag for second lanes
pub const KT: i16 = L_TIME as i16;                                              // SDK tag for time lanes
pub const NF: f64 = f64::from_bits(0xfff8_0000_0000_0000);                      // 0n: x86's bits on any host
pub const NE: f32 = f32::from_bits(0xffc0_0000);                                // 0Ne: x86's bits on any host
pub const NI: i32 = i32::MIN;                                                   // missing 32 bit integer
pub const NJ: i64 = i64::MIN;                                                   // missing 64 bit integer
pub const NH: i16 = i16::MIN;                                                   // missing short
pub const DAY2000: i32 = 10_957;                                                // days between Unix and L epochs
pub const NS2000: i64 = 946_684_800_000_000_000;                                // nanoseconds between Unix and L epochs
pub fn width(ty: i16) -> usize {                                                // find the lane size
  match ty {                                                                    // dispatch on column type
    KB | KG => 1,                                                               // one byte
    KH => 2,                                                                    // two bytes
    KI | KE | KM | KD | KU | KV | KT => 4,                                      // four bytes a row
    KUU => 16,                                                                  // a guid
    _ => 8, } }                                                                 // longs, floats, spans, and a name's number
fn nyi(ty: i16) -> String {                                                     // L may add a type that no lane here fits
  format!(concat!("nyi: ", say!(data "column type {}")), ty) }                  // the number that L gives it
pub fn symbols<'a, 'names>(ctx: &'a l::Ctx,                                     // a vector of symbols from bytes
  names: impl IntoIterator<Item = &'names [u8]>,) -> Result<Val<'a>, String> {  // a symbol vector from byte strings
  let names: Vec<_> = names.into_iter().map(Sym::new).collect();                // each name is a borrowed span
  ctx.array(&names, Attr::None).ctx(say!(data "symbols")) }                     // L interns each name on its way in
/// The text of an SDK error, without its status.
pub fn msg(e: l::Error) -> String {                                             // the functions of a plugin raise it as it is
  String::from_utf8_lossy(&e.message).into_owned() }                            // a bad byte must not hide the rest
pub fn list<'a>(ctx: &'a l::Ctx, values: &[Val<'a>]) -> Result<Val<'a>, String> // a mixed list of L
  {                                                                             // its values are borrowed
  let refs: Vec<_> = values.iter().map(Val::as_ref).collect();                  // L's call wants references, the owners stay here
  ctx.list(&refs).ctx(say!(data "list")) }                                      // L takes its own hold on each item
pub fn read_symbols<'a>(value: ValRef<'a>, len: usize) -> Result<Vec<&'a [u8]>, // names of L as bytes, without a copy of their text
  String> {                                                                     // the names point into L's symbol table
  let mut names = vec![Sym::new(b""); len];                                     // filled by the read below
  value.read(0, &mut names).ctx(say!(data "symbols"))?;                         // the names themselves stay in L
  names.into_iter().map(|name| name.as_bytes().ctx(say!(data "symbol")))        // fails only for a symbol that L no longer knows
    .collect() }                                                                // all, or the first error
pub fn text<'a>(name: &'a [u8], who: &str) -> Result<&'a str, String> {         // for file names, options and columns
  std::str::from_utf8(name).map_err(|_| format!("{who}: symbol utf8")) }        // L allows any bytes, a file name or an option must be text
/// The byte-string hasher of every symbol map here: the plugin's fxh, one multiply
/// per 8 bytes, where std's SipHash costs a few times that a probe.
#[derive(Default)]                                                              // starts at zero, as a hasher must
pub struct Fx(u64);                                                             // the hash so far
impl std::hash::Hasher for Fx {                                                 // only byte strings are hashed
  fn write(&mut self, bytes: &[u8]) {                                           // called once a key: length and bytes come in one piece
    self.0 = (self.0.rotate_left(5) ^ crate::fxh(bytes)).wrapping_mul(          // both keys of a map entry reach every bit
      0x517c_c1b7_2722_0a95); }                                                 // the multiplier of fxh
  fn finish(&self) -> u64 { self.0 } }                                          // HashMap picks its slot from this
pub type FxMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<Fx>>;        // a map that hashes with Fx
type Cell<T> = UnsafeCell<MaybeUninit<T>>;                                      // storage that workers fill in place
enum Buffer<'a> {                                                               // where the rows are kept until L has them
  Fixed(Box<[Cell<u64>]>), Symbols(Box<[UnsafeCell<Sym<'a>>]>),                 // lanes of one width, or names not yet in L
  Writer(l::Writer<'a>, UnsafeCell<Vec<Piece>>), Native(Option<NonNull<u8>>), } // and the partial grains
/// A run of names at a row: a partial grain a task left for the owner.
pub type Piece = (usize, Vec<Box<[u8]>>);                                       // (first row, the names)
pub struct Column<'a> { pub ty: i16, len: usize, buffer: Buffer<'a>, }          // one result column while it is decoded
// The read planner assigns disjoint row ranges to workers. Every write
// through a lane pointer must stay within its range. The owner reads or
// publishes the completed column only after pfor has joined.
unsafe impl Sync for Column<'_> {}                                              // the rule above makes it sound
impl<'a> Column<'a> {                                                           // made and published by the owner, filled by workers
  pub fn new(ty: i16, len: usize) -> Self {                                     // a column that this library owns
    let buffer = if ty == KS {                                                  // names are pointers with a length, not lanes
      Buffer::Symbols((0..len).map(|_| UnsafeCell::new(Sym::new(                // names start empty
        b""))).collect())                                                       // one a row
    } else {                                                                    // every other type has lanes of a fixed width
      let words = (len * width(ty)).div_ceil(8);                                // the last word may be filled in part
      Buffer::Fixed((0..words).map(|_| UnsafeCell::new(MaybeUninit::new(        // not set until the decode writes it
        0))).collect()) };                                                      // whole words, so every lane type is aligned
    Self { ty, len, buffer } }                                                  // nothing is known of L here: publish copies it in
  /// A symbol column the decode workers write by name: each interns its
  /// own rows into L's symbol table (a fixed L_SYM writer).
  pub fn writer(ctx: &'a l::Ctx, len: usize) -> Result<Self, String> {          // most columns are in no order
    Self::writer_attr(ctx, len, Attr::None) }                                   // so they get no attribute
  pub fn writer_attr(ctx: &'a l::Ctx, len: usize, attr: Attr)                   // attr: L checks the order that it states
    -> Result<Self, String> {                                                   // L owns the vector, and drops it if this column is dropped
    let w = ctx.build::<Sym>(l::Build::Fixed(len), attr)                        // a symbol vector of known length
      .map_err(msg)?;                                                           // no memory, or a refused length
    Ok(Self { ty: KS, len, buffer: Buffer::Writer(w, UnsafeCell::default()) }) }// no partial grain yet
  pub fn is_writer(&self) -> bool { matches!(self.buffer, Buffer::Writer(..)) } // then rows go in by put_names, not by set_name
  /// Rows at..at+n by name (`name(i)`: row at+i's bytes).  The full
  /// grains go to the writer now; the partial grains at either end are
  /// returned, for `seal` to complete with the neighbouring tasks' pieces.
  pub fn put_names<'n>(&self, at: usize, n: usize, name: &dyn Fn(usize) ->      // called on any worker, for rows of its own
    &'n [u8]) -> Result<Vec<Piece>, String> {                                   // the partial grains
    let Buffer::Writer(w, _) = &self.buffer else {                              // any other column takes set_name
      return Err(say!(read "names into a lane column").into()) };               // a fault of ours: only writer columns take names
    let (g, end) = (w.grain(), at + n);                                         // the writer's unit, and the row after the last
    let lo = at.next_multiple_of(g).min(end);                                   // the first whole grain; none may lie in the task
    let hi = if end == self.len { end } else { (end / g * g).max(lo) };         // the last grain may be short, any other has to be whole
    // Eight grains a write: the spans stay one small, reused buffer.
    let mut names = Vec::with_capacity((hi - lo).min(8 * g));                   // the interior alone, at most one write
    for c in (lo..hi).step_by(8 * g) {                                          // the last write may be shorter
      names.clear();                                                            // the buffer stays
      names.extend((c - at..(c + 8 * g).min(hi) - at).map(|i| Sym::new(         // only this task's whole grains
        name(i))));                                                             // row i of the task
      w.write(c, &names).map_err(msg)?; }                                       // L interns the names here, on this worker
    Ok([(at, lo), (hi, end)].into_iter().filter(|(a, b)| a < b).map(|(a,        // the two ends, when they hold rows
      b)| (a, (a - at..b - at).map(|i| name(i).into()).collect())).collect()) } // copied, because the page will go
  /// The owner takes a task's pieces, after the decode joined.
  pub unsafe fn keep(&self, part: Piece) {                                      // SAFETY: no worker runs any more
    if let Buffer::Writer(_, parts) = &self.buffer {                            // a column of lanes has no pieces
      (*parts.get()).push(part); } }                                            // joined with its neighbours in seal
  /// The finished column: the owner writes the stitched partial grains
  /// (runs of adjacent pieces start and end on grains), then seals.  The
  /// pieces come in row order (a column's tasks are planned in row order
  /// and kept in it); the writer refuses a run off a grain or a gap.
  pub fn seal(self) -> Result<Val<'a>, String> {                                // consumed: nothing can be written after it
    let Buffer::Writer(w, parts) = self.buffer else {                           // the writer and what the tasks left
      return Err(say!(read "seal of a lane column").into()) };                  // a fault of ours: only writer columns are sealed
    let parts = parts.into_inner();                                             // the join is over: nobody else can add one
    let mut i = 0;                                                              // the piece
    while i < parts.len() {                                                     // each turn takes one run
      let (at, mut end, mut names) = (parts[i].0, parts[i].0, Vec::new());      // a run of pieces that touch
      while i < parts.len() && parts[i].0 == end {                              // the next piece begins where the last one ended
        end += parts[i].1.len();                                                // the row after this piece
        names.extend(parts[i].1.iter().map(|b| Sym::new(b)));                   // its names, still in the pieces
        i += 1; }                                                               // the run goes on while pieces touch
      w.write(at, &names).map_err(msg)?; }                                      // a run off a grain or a gap is refused
    w.seal().map_err(msg) }                                                     // all rows are there: a value of L
  pub fn native(ty: i16, len: usize) -> Self {                                  // the lanes come later, from L, in fill_native
    Self { ty, len, buffer: Buffer::Native(None) } }                            // a decode before that would find no lanes
  pub fn rows(&self) -> usize { self.len }                                      // also the length of the lanes
  pub fn has_native_lanes(&self) -> bool {                                      // is this the memory of L, between the start and the end of a fill?
    matches!(self.buffer, Buffer::Native(Some(_))) }                            // no lanes before the fill, and none after it
  pub fn native_type(&self) -> Option<i16> {                                    // its type while it waits for lanes of L
    matches!(self.buffer, Buffer::Native(_)).then_some(self.ty) }               // None for storage of our own
  pub fn set_native(&mut self, lanes: Option<NonNull<u8>>) {                    // Some at the start of a fill, None at its end
    assert!(matches!(self.buffer, Buffer::Native(_)));                          // other storage would be lost here
    self.buffer = Buffer::Native(lanes); }                                      // workers write through it
  /// Expose the SDK's unpublished buffer during its synchronous fill
  /// callback. Decode joins before the callback and its borrow end.
  pub fn fill_native<'ctx>(ctx: &'ctx l::Ctx, ty: i16, len: usize,              // the result is L's own vector: no copy at the end
    decode: impl FnOnce(NonNull<u8>) -> Result<(), String>,                     // called once, while the lanes are lent
  ) -> Result<Val<'ctx>, String> {                                              // the finished vector
    macro_rules! fill {                                                         // ctx.fill is generic: one call for each lane type
      ($($tag:ident => $ty:ty),+ $(,)?) => {                                    // the type and its lane, once each
        match ty {                                                              // pick the lane type
          $($tag => ctx.fill::<$ty, _>(len, Attr::None, |lanes| {               // an error in the decode drops the vector
            decode(NonNull::from(lanes).cast())                                 // the workers cast it back to the lane type
              .map_err(|error| l::Error::new(l::Status::ENGINE, error))         // the decode's text goes through the SDK and back
          }),)+ _ => return Err(nyi(ty)), } }; }                                // a type without lanes
    fill!(KB => l::Bool, KUU => Guid, KG => u8, KH => i16, KI => i32,           // bits, bytes and small numbers
       KS => i32, KJ => i64, KE => f32, KF => f64, KP => Timestamp,             // a symbol lane is the number of a name in a dictionary
       KM => Month, KD => Date, KZ => Datetime, KN => Timespan,                 // calendar types, each with a type of its own in Rust
       KU => Minute, KV => Second, KT => Time)                                  // clock types: milliseconds, seconds or minutes in an int
      .map_err(msg) }                                                           // the decode's own text
  pub unsafe fn set_name(&self, row: usize, name: &'a [u8]) {                   // SAFETY: no other worker writes this row
    let Buffer::Symbols(lanes) = &self.buffer else {                            // names have no place in lanes
      unreachable!("name in a lane column") };                                  // a fault of ours, not of a file
    *lanes[row].get() = Sym::new(name); }                                       // the worker that owns the row
  pub unsafe fn bytes(&self) -> &[u8] {                                         // SAFETY: every lane is written, and no worker writes any more
    std::slice::from_raw_parts(self.fixed(), self.len * width(self.ty)) }       // u8 has no alignment and no bad value, so any lane can be seen so
  fn fixed(&self) -> *mut u8 {                                                  // the first lane, wherever the memory came from
    match &self.buffer {                                                        // where the lanes are
      Buffer::Fixed(words) => words.as_ptr().cast_mut().cast(),                 // memory of this library, copied into L at the end
      Buffer::Native(Some(lanes)) => lanes.as_ptr(),                            // memory of L, which becomes the result
      _ => unreachable!("fixed lane in a symbol column"), } }                   // names have no lanes
  fn symbols_ptr(&self) -> *mut Sym<'a> {                                       // address of the symbol slots
    match &self.buffer {                                                        // only for names
      Buffer::Symbols(symbols) => symbols.as_ptr().cast_mut().cast(),           // a slot is a name of L, whoever wrote it
      _ => unreachable!("expected symbol spans"), } }                           // lanes have no names
  pub fn lanes<T>(&self) -> *mut T { self.fixed().cast() }                      // the caller picks T by the column's type
  /// All rows must be initialized and no writer may still access them.
  pub unsafe fn publish<'ctx>(&self, ctx: &'ctx l::Ctx) -> Result<Val<'ctx>,    // hand the completed column to L
    String> {                                                                   // a vector of L
    // The caller has joined all writers. The type fixes the native
    // lane width and the buffer provides alignment for every POD lane.
    unsafe fn publish<'a, T: InputLane>(col: &Column<'_>, ctx: &'a l::Ctx,      // one function for each lane type
    ) -> Result<Val<'a>, String> {                                              // one lane type
      let data = std::slice::from_raw_parts(col.lanes::<T>(), col.len);         // sound only after the last writer, as the caller promises
      ctx.array(data, Attr::None).ctx(say!(data "column")) }                    // the copy is L's, so the buffer can go
    macro_rules! lanes {                                                        // ctx.array is generic, too
      ($($tag:ident => $ty:ty),+ $(,)?) => {                                    // the type and its lane, once each
        match self.ty {                                                         // pick the lane type
          $($tag => unsafe { publish::<$ty>(self, ctx) },)+ KS => {             // names have slots in place of lanes
            let lanes = unsafe { std::slice::from_raw_parts(                    // the same promise holds for names
            self.symbols_ptr(), self.len) };                                    // every slot holds a name since `new`
            ctx.array(lanes, Attr::None).ctx(say!(data "symbols")) },           // one call for all names
          _ => Err(nyi(self.ty)), } }; }                                        // a type that this library never makes
    lanes!(KB => l::Bool, KUU => Guid, KG => u8, KH => i16, KI => i32,          // the same list as in fill_native, without symbols
       KJ => i64, KE => f32, KF => f64, KP => Timestamp, KM => Month,           // a timestamp and a long differ in type only
       KD => Date, KZ => Datetime, KN => Timespan, KU => Minute,                // calendar types
       KV => Second, KT => Time) } }                                            // clock types
pub fn v_g(col: &Column<'_>) -> *mut u8 { col.lanes() }                         // byte and boolean output lanes
pub fn v_h(col: &Column<'_>) -> *mut i16 { col.lanes() }                        // short output lanes
pub fn v_i(col: &Column<'_>) -> *mut i32 { col.lanes() }                        // 32 bit output lanes
pub fn v_j(col: &Column<'_>) -> *mut i64 { col.lanes() }                        // 64 bit output lanes
pub fn v_e(col: &Column<'_>) -> *mut f32 { col.lanes() }                        // single precision output lanes
pub fn v_f(col: &Column<'_>) -> *mut f64 { col.lanes() }                        // double precision output lanes
/// The width and the null of an L type whose null is its least integer.  The
/// other types have no null, or one of their own.
pub fn null_of(ty: i16) -> Option<(usize, i64)> {                               // (bytes a lane, the null)
  match ty {                                                                    // by width
    KH => Some((2, NH as i64)),                                                 // shorts
    KI | KM | KU | KV | KT | KD => Some((4, NI as i64)),                        // ints, dates and clocks
    KJ | KN | KP => Some((8, NJ)),                                              // longs, spans and timestamps
    _ => None, } }                                                              // the floats, the bytes and the rest
/// Write L's null at row `idx`, or zero for a type that has none.
pub unsafe fn put_null(lt: i16, col: &Column<'_>, idx: usize) {                 // SAFETY: idx is a row of col, and the caller's
  match (null_of(lt), lt) {                                                     // by width, else by type
    (Some((2, v)), _) => *v_h(col).add(idx) = v as i16,                         // a short
    (Some((4, v)), _) => *v_i(col).add(idx) = v as i32,                         // any of the four byte types
    (Some((_, v)), _) => *v_j(col).add(idx) = v,                                // any of the eight byte ones
    (_, KB | KG) => *v_g(col).add(idx) = 0,                                     // booleans and bytes have no null
    (_, KE) => *v_e(col).add(idx) = NE,                                         // 0Ne, in the bits that L uses
    (_, KF | KZ) => *v_f(col).add(idx) = NF,                                    // 0n; a datetime is a float too
    (_, KUU) => std::ptr::write_bytes(v_g(col).add(idx * 16), 0, 16),           // 0Ng is all zeros
    _ => {} } }                                                                 // names are written by set_name or put_names
pub struct InputColumn<'a> {                                                    // one column of the table that is written
  pub ty: i16, value: ValRef<'a>, ptr: *const u8,                               // ptr: null while there are no lanes in memory
  // A borrowed SDK span, an owned copy, or no fixed lanes until a
  // worker requests its window. Symbols always use copying reads.
  _owner: Option<Box<dyn Send + Sync + 'a>>, }                                  // what ptr points into: it lives as long as the column
// The handle and any captured fixed lanes stay alive and immutable.
unsafe impl Sync for InputColumn<'_> {}                                         // the rule above makes it sound
impl<'a> InputColumn<'a> {                                                      // made by the owner, read by workers
  pub fn new(value: ValRef<'a>, len: usize) -> Result<Self, String> {           // the whole column
    let info = value.info().ctx(say!(write "column"))?;                         // its type and length
    if info.len != len as u64 {                                                 // a table of L can't have this, a hand made one can
      return Err(format!(say!(write "column length {} != {}"), info.len, len)); // every column has the table's rows
    }                                                                           // so an index below len is good for every column
    Self::load(value, info.r#type as i16, len, None) }                          // borrowed, or copied when it is small
  fn load(value: ValRef<'a>, ty: i16, len: usize, start: Option<usize>) ->      // start: None for the whole column
    Result<Self, String> {                                                      // start: a window of len rows from there
    fn fixed<'a, T>(                                                            // T: the lane as Rust sees it
      value: ValRef<'a>, len: usize, start: Option<usize>, initial: T,          // initial: any value, L overwrites it
    ) -> Result<InputColumn<'a>, String>                                        // with lanes, or with a null ptr when they come later
    where                                                                       // the lanes can be read by copying
      T: ReadLane<'a> + Copy + Send + Sync + 'a, {                              // the copy is shared by the workers
      let ty = T::TYPE as i16;                                                  // the tag that belongs to T
      if start.is_none() {                                                      // the whole column, not a window
        let ptr = match value.span::<T>() {                                     // L's own lanes, if they are plain
          Ok(data) => Some(data.as_ptr().cast()),                               // nothing is copied: value keeps the lanes alive
          Err(error) if error.status == l::Status::COPY => None,                // stored compressed: only a copy can be read
          Err(error) => return Err(format!(say!(write "column: {}"), error)), };// anything else is a real failure
        // Keep small copying reads inexpensive. The task owns
        // the expansion of larger inputs until its encoder closes.
        const MAX_EAGER_BYTES: usize = 64 << 20;                                // a larger column is copied by row group
        if ptr.is_some() || len > MAX_EAGER_BYTES /                             // borrowed, or left for the windows
          std::mem::size_of::<T>() {                                            // bytes, whatever the type
          return Ok(InputColumn { ty, value, ptr: ptr.unwrap_or(                // no copy here
            std::ptr::null()), _owner: None }); } }                             // then `window` reads what a task needs
      let mut data = vec![initial; len];                                        // our own copy, of the column or the window
      value.read(start.unwrap_or(0), &mut data).ctx(say!(write "column"))?;     // L unpacks the rows while it copies them
      let ptr = data.as_ptr().cast();                                           // taken before the box is made
      Ok(InputColumn { ty, value, ptr, _owner: Some(Box::new(data)) }) }        // the box moves, its lanes do not, so ptr stays good
    match ty {                                                                  // the type in the file is chosen elsewhere
      KB => fixed(value, len, start, l::Bool::from(false)),                     // a type for each tag: a wrong one would not compile
      KG => fixed(value, len, start, 0_u8),                                     // bytes, no null
      KH => fixed(value, len, start, 0_i16),                                    // 0Nh is the least short
      KI => fixed(value, len, start, 0_i32),                                    // 0Ni is the least int
      KJ => fixed(value, len, start, 0_i64),                                    // 0N is the least long
      KE => fixed(value, len, start, 0_f32),                                    // 0Ne is a NaN
      KF => fixed(value, len, start, 0_f64),                                    // 0n is a NaN
      KM => fixed(value, len, start, Month(0)),                                 // months since 2000.01
      KD => fixed(value, len, start, Date(0)),                                  // days since 2000.01.01
      KZ => fixed(value, len, start, Datetime(0.)),                             // days since 2000.01.01, with a fraction
      KU => fixed(value, len, start, Minute(0)),                                // minutes since midnight
      KV => fixed(value, len, start, Second(0)),                                // seconds since midnight
      KT => fixed(value, len, start, Time(0)),                                  // milliseconds since midnight
      KP => fixed(value, len, start, Timestamp(0)),                             // nanoseconds since 2000.01.01
      KN => fixed(value, len, start, Timespan(0)),                              // nanoseconds
      KUU => fixed(value, len, start, Guid([0; 16])),                           // sixteen bytes, 0Ng is all zeros
      KS => Ok(Self { ty: KS, value, ptr: std::ptr::null(), _owner: None }),    // names are read a window at a time, by read_syms
      0 => Err("nyi: list column".into()),                                      // text columns and nested ones
      ty => Err(format!("nyi: column type {ty}")), } }                          // a type that L may add
  pub fn window(&self, start: usize, len: usize) -> Result<Option<Self>,        // the rows of one task
    String> {                                                                   // None: the lanes are there already
    if self.ty == KS || !self.ptr.is_null() { return Ok(None); }                // symbols are read in place, too
    Self::load(self.value, self.ty, len, Some(start)).map(Some) }               // just these rows, copied
  pub fn symbols(&self, off: usize, len: usize) -> Result<Vec<Sym<'a>>,         // for a caller that has no buffer
    String> {                                                                   // the names of len rows
    let mut names = vec![Sym::new(b""); len];                                   // one for each row
    self.read_syms(off, &mut names)?;                                           // a refused read leaves no half result
    Ok(names) }                                                                 // in row order, the empty name for a null
  pub fn read_syms(&self, off: usize, out: &mut [Sym<'a>]) -> Result<(),        // a task calls it again and again with the same buffer
    String> {                                                                   // into the caller's buffer
    self.value.read(off, out).ctx(say!(write "symbol column")) }                // the names live as long as the value
  pub fn lanes<T>(&self) -> *const T { self.ptr.cast() } }                      // null when only `window` can serve
/// The day `v` days after 2000.01.01 as L prints it.  A year begins in March
/// here, so that a leap day is its last one.
pub fn date(v: i64) -> String {                                                 // v: any day of L's date
  let z = v + 730_425;                                                          // days since the first of March of year 0
  let (era, d) = (z.div_euclid(146_097), z.rem_euclid(146_097));                // 400 years always have as many days
  let y = (d - d / 1460 + d / 36_524 - d / 146_096) / 365;                      // the year of the 400
  let d = d - (365 * y + y / 4 - y / 100);                                      // the day of that year
  let m = (5 * d + 2) / 153;                                                    // months of 30 and 31 days, in a pattern of five
  let (day, m) = (d - (153 * m + 2) / 5 + 1, (m + 2) % 12 + 1);                 // back to January as the first month
  let y = y + era * 400 + i64::from(m <= 2);                                    // January and February belong to the next one
  format!("{y:04}.{m:02}.{day:02}") }                                           // year, month, day
/// The time `v` nanoseconds after 2000.01.01 as L prints it.
pub fn time(v: i64) -> String {                                                 // v: a timestamp of L
  const DAY: i64 = 86_400_000_000_000;                                          // the unit of L's timestamp is a nanosecond
  let (d, s) = (v.div_euclid(DAY), v.rem_euclid(DAY));                          // the day, and ns since midnight
  let (n, s) = (s % 1_000_000_000, s / 1_000_000_000);                          // the fraction, and whole seconds
  format!("{}D{:02}:{:02}:{:02}.{n:09}", date(d),                               // all nine digits: one ns can be the reason
    s / 3600, s / 60 % 60, s % 60) }                                            // hours, minutes, seconds
/// The date or timestamp `v` of type `ty` as L prints it, for an error.
pub fn shown(ty: i16, v: i64) -> String {                                       // ty: KD, or KP
  let (c, inf) = if ty == KD { ('d', i32::MAX as i64) }                         // the type's letter, and its greatest
    else { ('p', i64::MAX) };                                                   // a timestamp is a long
  match v {                                                                     // the infinities have no day
    _ if v == inf => format!("0W{c}"),                                          // also what most columns mean by "never"
    _ if v == -inf => format!("-0W{c}"),                                        // the null is one below it
    _ => if ty == KD { date(v) } else { time(v) }, } }                          // the others as they stand in the table
