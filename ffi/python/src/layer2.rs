//! Layer 2's native half: the bulk symbol paths that would cost one Python
//! object per lane in Python. Everything else in l's conversions is Python
//! over the mirror (l/_convert.py).
use l::sys::{L_ATOM, L_BOOL, L_BYTE, L_CHAR, L_F32, L_F64, L_I16, L_I32};       // the items that _list converts
use l::sys::{L_I64, L_SYM, L_VECTOR};                                           // and the last of them
use l::{Attr, Bool, Char, Ctx as LCtx, Meta, ReadLane, Status, Sym};            // symbols and plain lanes, read and built in bulk
use l::{Val as LVal, ValRef};                                                   // values, owned and borrowed
use pyo3::exceptions::{PyMemoryError, PyValueError};                            // no memory, and an Arrow array that contradicts itself
use pyo3::prelude::*;                                                           // functions and classes seen by Python
use pyo3::types::PyList;                                                        // lists of columns or names
use pyo3::IntoPyObjectExt;                                                      // a number as a Python object
use crate::mirror::{adopt, copied, fill_list, list_of, method, native, no_room, // the base layer's checks and its memory
  room, text, Ctx, Val};                                                        // text and copied: a str and a bytes object
use crate::view_buffer;                                                         // Arrow's buffers are lent like any others
/// The names of a symbol vector: str where UTF-8, else bytes.
#[pyfunction]                                                                   // for l.to_py and l.to_numpy
fn _syms(py: Python<'_>, val: PyRef<'_, Val>) -> PyResult<Py<PyAny>> {          // a list with one object for each lane
  let val = val.get(py)?;                                                       // raises for a dropped value or a stopped context
  convert_symbols(py, val, native(py, val.info())?)                             // the length is needed before the first lane
}                                                                               // other types never get here: the package looks first
/// A general list as a Python list, read in one go, and the places that are
/// still None: those the package converts item by item. Strings, names and
/// numbers are done here. None for a list whose items aren't in memory.
#[pyfunction]                                                                   // for l.to_py
fn _list(py: Python<'_>, ctx: PyRef<'_, Ctx>, val: PyRef<'_, Val>) ->           // the context as well, so that nothing stops it meanwhile
  PyResult<Option<(Py<PyList>, Vec<usize>)>> {                                  // the list and what is left to do
  let call = ctx.core.enter(py)?; let val = val.get(py)?;                       // a collection may run Python code; a stop in it is l.Busy
  let items = match val.items() {                                               // l_read with L_ANY
    Err(e) if e.status == Status::COPY || e.status == Status::TYPE =>           // a column on disk, or an L that can't do this
      return Ok(None),                                                          // l_item can
    items => native(py, items)?,                                                // any other error is one
  };                                                                            // each item borrows val
  if items.len() > 0 {                                                          // the rest needs the owner: refuse here, whatever the items are
    native(py, call.item(val, 0))?;                                             // L's own test and error, as for each item that is left
  }                                                                             // an empty list needs no item
  let list = list_of(py, items.len())?; let mut left = Vec::new();              // usually nothing is left
  for (at, item) in items.enumerate() {                                         // from the first item to the last
    let object = match (item.kind(), item.lane()) {                             // as to_py decides
      (L_VECTOR, L_CHAR) => item.span::<Char>().ok().and_then(|text|            // a string: its bytes, borrowed
        std::str::from_utf8(chars(text)).ok()).map(|t| text(py, t))             // other bytes need surrogates: left to the package
        .transpose()?,                                                          // no memory is an error
      (L_ATOM, L_SYM) => Some(symbol_object(py, native(py, item                 // a name, by the rule of symbol vectors
        .unbox::<Sym>().and_then(Sym::as_bytes))?)?),                           // str or bytes
      (L_ATOM, L_BOOL) => Some(object(py, native(py, item.unbox::<Bool>())      // True or False
        .map(bool::from)?)?),                                                   // not 0 or 1
      (L_ATOM, L_BYTE) => Some(object(py, native(py, item.unbox::<u8>())?)?),   // an int
      (L_ATOM, L_I16) => Some(object(py, native(py, item.unbox::<i16>())?)?),   // nulls stay numbers
      (L_ATOM, L_I32) => Some(object(py, native(py, item.unbox::<i32>())?)?),   // as l_unbox gives them
      (L_ATOM, L_I64) => Some(object(py, native(py, item.unbox::<i64>())?)?),   // of any size
      (L_ATOM, L_F32) => Some(object(py, native(py, item.unbox::<f32>())?)?),   // widened without loss
      (L_ATOM, L_F64) => Some(object(py, native(py, item.unbox::<f64>())?)?),   // a float
      _ => None,                                                                // times, GUIDs, chars, arrays, and what nests
    };                                                                          // one object, or none yet
    if object.is_none() {                                                       // for the package
      left.try_reserve(1).map_err(no_room)?; left.push(at);                     // MemoryError, not an abort
    }                                                                           // its place holds None until then
    fill_list(&list, at, object.unwrap_or_else(|| py.None().into_bound(py)));   // no place stays empty
  }                                                                             // every item was seen once
  Ok(Some((list.unbind(), left)))                                               // nothing in it points into L
}                                                                               // val may go now
fn object<'py, T: IntoPyObject<'py>>(py: Python<'py>, value: T) -> PyResult<    // a number or a bool as Python has it
  Bound<'py, PyAny>> { value.into_bound_py_any(py) }                            // fails only without memory
fn chars(text: &[Char]) -> &[u8] {                                              // the same bytes
  // SAFETY: Char is a transparent u8.
  unsafe { std::slice::from_raw_parts(text.as_ptr().cast(), text.len()) }       // borrowed as text is
}                                                                               // UTF-8 or not
/// A symbol vector as an Arrow large_string array (large_binary where a
/// name is not UTF-8); the empty symbol is null.
#[pyfunction]                                                                   // for l.to_arrow, and through it pandas and Polars
fn _sym_arrow<'py>(py: Python<'py>, val: PyRef<'_, Val>) -> PyResult<Bound<'py, // one array whose text lies in one buffer
  PyAny>> {                                                                     // pyarrow is imported, but not linked
  // pyarrow first: an import runs Python, which may stop the context.
  let pyarrow = py.import("pyarrow")?; let val = val.get(py)?;                  // pyarrow is loaded already, unless the caller skipped it
  let meta = native(py, val.info())?;                                           // metadata only, whatever the length
  arrow_symbols(py, &pyarrow, val, meta)                                        // the module goes along, to make the array with it
}                                                                               // it holds no memory of L
/// A symbol vector from an Arrow string or binary array (wide: 64-bit
/// offsets); null is the empty symbol.
#[pyfunction]                                                                   // the way back, for l.from_arrow
fn _strings(py: Python<'_>, ctx: PyRef<'_, Ctx>, array: &Bound<'_, PyAny>,      // the array type was checked by the package
  wide: bool) -> PyResult<Py<Val>> {                                            // large_string has 64-bit offsets, string 32-bit ones
  let core = &ctx.core;                                                         // the new value belongs to this context
  // The guard is this statement's temporary: it lives through the call.
  let val = from_strings(py, *core.enter(py)?, array, wide)?;                   // all text is copied by L before it returns
  adopt(py, core, val)                                                          // from l::Val to the Python class
}                                                                               // the array may change or go now
fn read_windows<'a, T: ReadLane<'a>>(py: Python<'_>, value: ValRef<'a>,         // keeps memory small beside the result
  meta: Meta, initial: T, mut consume: impl FnMut(&[T]) -> PyResult<()>,        // initial only fills the buffer before the first read
) -> PyResult<()> {                                                             // stops at the first error of either side
  let len = output_len(meta)?;                                                  // so that a list of that length can exist
  if len == 0 { return Ok(()); }                                                // a window of 0 lanes would panic below
  let base = (512 * 1024) / std::mem::size_of::<T>();                           // lanes in half a megabyte, about a level 2 cache
  // Stored values without a window decoder may be realized by each
  // read. Cap their number of reads while keeping scratch below a
  // full materialization for large vectors.
  let window = if meta.flags & l::sys::L_STORED != 0 {                          // decoding may start from the first lane each time
    base.max(len.div_ceil(8))                                                   // so at most eight reads, however long it is
  } else {                                                                      // plain lanes are copied from where they lie
    base                                                                        // as many reads as it takes
  }.min(len);                                                                   // a short vector needs one window
  let mut buffer = room(window)?;                                               // MemoryError, where a Vec would end the process
  buffer.resize(window, initial);                                               // the read needs initialized lanes to write to
  for offset in (0..len).step_by(window) {                                      // in the order of the vector
    let n = window.min(len - offset);                                           // the last one is shorter
    native(py, value.read(offset, &mut buffer[..n]))?;                          // compressed lanes are decoded here
    consume(&buffer[..n])?;                                                     // the slice is overwritten in the next turn
  }                                                                             // the vector cannot change meanwhile
  Ok(())                                                                        // consume has seen every lane once
}                                                                               // the buffer is freed, names stay L's
fn output_len(meta: Meta) -> PyResult<usize> {                                  // a count from the metadata, for reservations
  usize::try_from(meta.len).ok().filter(|len| *len <= isize::MAX as usize)      // Python's lengths are signed
    .ok_or_else(|| PyMemoryError::new_err(                                      // a table on disk may claim any length
      "vector length exceeds Python address space"))                            // raised before anything is allocated
}                                                                               // as a usize it can size a Vec
fn symbol_object<'py>(py: Python<'py>, name: &[u8]) -> PyResult<Bound<'py,      // one rule for lists and for dictionaries
  PyAny>> {                                                                     // str or bytes, as one type
  match std::str::from_utf8(name) {                                             // q does not say what encoding a name has
    Ok(name) => text(py, name),                                                 // nearly always
    Err(_) => Ok(copied(py, name)?.into_any()),                                 // the exact bytes, so nothing is lost
  }                                                                             // a list may hold both kinds
}                                                                               // the caller caches the object
fn convert_symbols<'py>(py: Python<'py>, value: ValRef<'_>, meta: Meta) ->      // a list, as Python has no array of names
  PyResult<Py<PyAny>> {                                                         // a list object, or the first error
  let list = list_of(py, output_len(meta)?)?; let mut at = 0;                   // at: the next place to fill
  // L interns symbols. This per-vector cache keeps Python allocation
  // proportional to the working set for dictionary-like columns.
  let mut cache: [Option<(*const u8, usize, Bound<'py, PyAny>)>; 512] =         // the name's address, its length and its Python object
    std::array::from_fn(|_| None);                                              // 512 empty places: about the names of a small column
  read_windows(py, value, meta, Sym::new(b""), |names| {                        // an empty name as a filler
    for symbol in names {                                                       // many lanes share few names
      let name = native(py, symbol.as_bytes())?; let address = name.as_ptr();   // the address alone tells names apart in L
      let hash = (address as usize >> 4).wrapping_mul(0x9e3779b1);              // names are aligned, so the low bits say nothing
      let entry = &mut cache[(hash >> 12) & 511]; let item = match entry {      // the upper bits are mixed best
        Some((ptr, len, item)) if *ptr == address && *len == name.len(          // a length differs if the address was reused
          ) => item.clone(),                                                    // one more reference, no new string
        _ => {                                                                  // a new name, or one that shares the place
          let item = symbol_object(py, name)?;                                  // the only step that allocates per name
          *entry = Some((address, name.len(), item.clone()));                   // the older name must be made again if it returns
          item                                                                  // as fresh objects are
        }                                                                       // one object for equal names, where it was found
      };                                                                        // the cache holds a reference of its own
      fill_list(&list, at, item); at += 1;                                      // the list takes the reference
    }                                                                           // at most one conversion for each lane
    Ok(())                                                                      // on to the next window
  })?;                                                                          // the cache may go now
  Ok(list.into_any().unbind())                                                  // it holds the references
}                                                                               // the names live on without the value
fn with_bytes<R>(object: &Bound<'_, PyAny>, work: impl FnOnce(&[u8]) ->         // for buffers that pyarrow made
  PyResult<R>) -> PyResult<R> {                                                 // the bytes cannot be kept: they are only lent
  if object.is_none() { return work(&[]); }                                     // Arrow leaves out buffers it does not need
  view_buffer::lend(object.py(), object, false, |data, len, _, _| {             // a pyarrow.Buffer speaks the buffer protocol
    // The buffer loan stays live through the callback.
    work(if len == 0 { &[] } else { unsafe {                                    // an empty one may have a null address
      std::slice::from_raw_parts(data, len) } })                                // len comes from the same buffer
  })?                                                                           // no buffer at all is an error, as is a refusal
}                                                                               // a copy is made only by L
fn invalid_buffers() -> PyErr {                                                 // one text for every contradiction
  PyValueError::new_err("invalid Arrow column buffers")                         // as pyarrow's own validate raises
}                                                                               // the check costs little, a wild read a crash
fn valid(bits: &[u8], index: usize) -> bool {                                   // bits count from the lowest, as Arrow has it
  bits.is_empty() || bits[index / 8] & (1 << (index % 8)) != 0                  // without a bitmap every lane is valid
}                                                                               // the caller has checked the bitmap's length
fn with_array_buffers<R>(array: &Bound<'_, PyAny>,                              // what string and binary arrays have in common
  work: impl FnOnce(&Bound<'_, PyList>, &[u8], usize, usize) -> PyResult<R>,    // the buffers, the bitmap, the first lane and the count
) -> PyResult<R> {                                                              // the bitmap is empty if there is none
  let buffers = method(array, "buffers", ())?.cast_into::<PyList>()?;           // the bitmap, the offsets, the text
  let offset: usize = array.getattr("offset")?.extract()?;                      // a slice shares the buffers of the whole
  let len = array.len()?;                                                       // lanes of the slice only
  let end = offset.checked_add(len).ok_or_else(invalid_buffers)?;               // a wrong number must not wrap around
  let bitmap = buffers.get_item(0)?;                                            // always the first one
  if bitmap.is_none() { return work(&buffers, &[], offset, len); }              // an array without nulls
  with_bytes(&bitmap, |mask| {                                                  // the bitmap must stay while work reads it
    if mask.len() < end.div_ceil(8) { return Err(invalid_buffers()); }          // one bit for every lane up to the end
    work(&buffers, mask, offset, len)                                           // index is offset plus the lane, not the lane
  })                                                                            // its error is passed on as it is
}                                                                               // no buffer is used beyond this
fn from_strings<'ctx>(py: Python<'_>, ctx: &'ctx LCtx, array: &Bound<'_, PyAny>,// one Sym for each lane, then one call of L
  wide: bool,) -> PyResult<LVal<'ctx>> {                                        // also for binary: a name may be any bytes
  if array.len()? == 0 {                                                        // Arrow allows it to have no buffers at all
    return native(py, ctx.array::<Sym<'_>>(&[], Attr::None));                   // a symbol vector of length 0, not an empty list
  }                                                                             // at least one lane, so there are offsets
  let width = if wide { 8 } else { 4 };                                         // of one offset, in bytes
  with_array_buffers(array, |buffers, mask, offset, len| {                      // the bitmap may be missing, the others not
    with_bytes(&buffers.get_item(1)?, |offsets| {                               // the second buffer: where each text begins
      with_bytes(&buffers.get_item(2)?, |data| {                                // the third: all texts, one after the other
        let end = (offset + len).checked_add(1)                                 // there is one offset more than lanes
          .and_then(|count| count.checked_mul(width))                           // in bytes, and it may not wrap either
          .ok_or_else(invalid_buffers)?;                                        // an array that claims more than memory has
        let offsets = offsets.get(offset * width..end)                          // those of the slice
          .ok_or_else(invalid_buffers)?;                                        // the buffer is shorter than the array says
        let at = |i: usize| {                                                   // the i-th offset, from 0 to len
          let raw = &offsets[i * width..(i + 1) * width]; let index = if wide { // Arrow gives no promise that they are aligned
            i64::from_le_bytes(raw.try_into().unwrap())                         // for large_string and large_binary
          } else {                                                              // the older types, up to 2 GB of text
            i64::from(i32::from_le_bytes(raw.try_into().unwrap()))              // Arrow is little-endian on every machine we support
          };                                                                    // one type for both from here on
          usize::try_from(index).map_err(|_| invalid_buffers())                 // a negative one is damage
        };                                                                      // the slice cannot be left by a wrong i
        let mut values = room(len)?;                                            // one pointer and length for each name
        let mut first = at(0)?;                                                 // not 0 in a slice
        for i in 0..len {                                                       // one pass, so each offset is read once
          let next = at(i + 1)?; let text = data.get(first..next).ok_or_else(   // an offset that goes back or past the end
            invalid_buffers)?;                                                  // checked for null lanes too
          values.push(Sym::new(if valid(mask, offset + i) { text }              // a null lane may have any text behind it
            else { b"" }));                                                     // the empty symbol is L's null
          first = next;                                                         // where this text ends, the next one begins
        }                                                                       // all of them point into data
        native(py, ctx.array(&values, Attr::None))                              // L looks each name up and keeps its own copy
      })                                                                        // the text buffer is let go
    })                                                                          // then the offsets
  })                                                                            // and last the bitmap
}                                                                               // the caller wraps the value
fn bitmap(len: usize, missing: impl Fn(usize) -> bool) -> PyResult<Option<Vec<  // None: no bitmap is needed at all
  u8>>> {                                                                       // or MemoryError
  let Some(first) = (0..len).find(|&i| missing(i)) else { return Ok(None); };   // most columns have no null, so none is allocated
  let size = len.div_ceil(8); let mut bits = room(size)?;                       // one bit for each lane
  bits.resize(size, 0xff);                                                      // all valid, the spare bits too
  bits[first / 8] &= !(1 << (first % 8));                                       // it was found by the search
  for i in first + 1..len { if missing(i) { bits[i / 8] &= !(1 << (i % 8)); } } // a bit of 0 means null
  Ok(Some(bits))                                                                // for the caller to give to Arrow
}                                                                               // missing is asked once for each lane
fn arrow_from_buffers<'py>(py: Python<'py>, arrow: &Bound<'py, PyModule>,       // only pyarrow is called: no Arrow library is linked
  dtype: Bound<'py, PyAny>, len: usize, mask: Option<Vec<u8>>,                  // the Arrow type, the count, the bitmap if any
  data: &[Bound<'py, PyAny>],) -> PyResult<Bound<'py, PyAny>> {                 // the buffers that follow it, in Arrow's order
  let buffers = PyList::empty(py);                                              // first the bitmap's place, then data
  if let Some(mask) = mask {                                                    // there is a null
    let mask = copied(py, &mask)?;                                              // bytes, as they keep the memory by themselves
    buffers.append(method(arrow, "py_buffer", (mask,))?)?;                      // the call takes a tuple of one
  } else {                                                                      // no null in the column
    buffers.append(py.None())?;                                                 // its place must be there even so
  }                                                                             // the bitmap has the first place
  for buffer in data {                                                          // bytes objects, not copied again
    buffers.append(method(arrow, "py_buffer", (buffer,))?)?;                    // a wrapper that holds the object
  }                                                                             // Arrow counts them by the type
  method(&arrow.getattr("Array")?, "from_buffers", (dtype, len, buffers))       // pyarrow checks their number, not their contents
}                                                                               // it lives as long as the Python object
fn arrow_symbols<'py>(py: Python<'py>, arrow: &Bound<'py, PyModule>,            // offsets of 64 bits, so no text is too long
  value: ValRef<'_>, meta: Meta,) -> PyResult<Bound<'py, PyAny>> {              // one pass for the text, one for the nulls
  let len = output_len(meta)?; let mut offsets = room(len + 1)?;                // eight bytes a lane: where each name begins
  offsets.push(0_i64);                                                          // the first name begins at 0
  let mut data = Vec::new(); let mut utf8 = true;                               // utf8: true until one name fails
  read_windows(py, value, meta, Sym::new(b""), |lanes| {                        // all names pass here once, in order
    for &lane in lanes {                                                        // repeated names are written out each time
      let s = native(py, lane.as_bytes())?;                                     // lent by L, for as long as the value lives
      utf8 &= std::str::from_utf8(s).is_ok();                                   // one bad name decides for the whole array
      if data.capacity() - data.len() < s.len() {                               // rare, as it doubles
        data.try_reserve(s.len()).map_err(no_room)?;                            // MemoryError
      }                                                                         // extend can't fail now
      data.extend_from_slice(s);                                                // no separator: the offsets do that
      offsets.push(data.len() as i64);                                          // its end is the start of the next
    }                                                                           // this window is written out
    Ok(())                                                                      // on to the next one
  })?;                                                                          // text and offsets are complete
  let mask = bitmap(len, |i| offsets[i] == offsets[i + 1])?; let raw =          // an empty name is null, as in from_strings
    unsafe { std::slice::from_raw_parts(offsets.as_ptr().cast::<u8>(),          // plain numbers, seen as bytes
      offsets.len() * 8) };                                                     // the last offset is the text's length
  let kind = if utf8 { "large_string" } else { "large_binary" };                // a string array must be UTF-8 throughout
  arrow_from_buffers(py, arrow, method(arrow, kind, ())?, len, mask, &[         // Arrow's type object, made by its name
      copied(py, raw)?.into_any(), copied(py, &data)?.into_any()])              // both are copied once into Python's memory
}                                                                               // no pointer into L is left in it
pub(crate) fn register(module: &Bound<'_, PyModule>) -> PyResult<()> {          // called while l._l is imported
  module.add_function(wrap_pyfunction!(_syms, module)?)?;                       // names begin with _: the package wraps them
  module.add_function(wrap_pyfunction!(_list, module)?)?;                       // a general list in one read
  module.add_function(wrap_pyfunction!(_sym_arrow, module)?)?;                  // used when pyarrow is there
  module.add_function(wrap_pyfunction!(_strings, module)?)                      // the last one gives the result
}                                                                               // all three are private to l
