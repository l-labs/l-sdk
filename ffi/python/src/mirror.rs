//! The base mirror of l.h for the l package: its constants, its 32 calls and
//! its callbacks under the C names, with C's argument order, statuses and
//! ownership. Integer arguments pass through unchanged, so the provider
//! judges them, and every rule (status capture, value adoption, context
//! matching, callback status) comes from the Rust safe layer (ffi/rust).
use std::collections::TryReserveError;                                          // memory that the system refused, before it is an exception
use std::ffi::{c_int, c_void, CStr};                                            // the C types in the calls below
use std::mem::{self, ManuallyDrop, MaybeUninit};                                // the size fields of option structs, and owners freed by hand
use std::ops::{Deref, Range};                                                   // pfor's ranges, and Entered standing for its context
use std::os::fd::{BorrowedFd, RawFd};                                           // a watch takes its descriptor or only borrows it
use std::ptr;                                                                   // empty slices are passed as null
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};                     // state that a finalizer on another thread reads
use std::sync::{Arc, Mutex, PoisonError, TryLockError};                         // one Core under all handles, its queue and its stop guard
use std::thread::{self, ThreadId};                                              // the context is bound to the thread that made it
use std::time::{Duration, Instant};                                             // bounds a receive over many short waits
use l::sys::*;                                                                  // the l_* calls and L_* numbers of l.h
use pyo3::exceptions::{PyException, PyImportError, PyMemoryError,               // the built-in errors raised without the provider
  PyRuntimeError, PyTypeError};                                                 // the others are classes of the package
use pyo3::ffi;                                                                  // the size, buffer and interpreter calls that pyo3 lacks
use pyo3::prelude::*;                                                           // Python binding types
use pyo3::sync::PyOnceLock;                                                     // the exception class, bound once by the package
use pyo3::types::{PyBool, PyByteArray, PyBytes, PyDict, PyList, PyMemoryView,   // the types a caller may pass or gets back
  PyString, PyTuple};                                                           // a watch passes its arguments as a tuple
use crate::view_buffer;                                                         // reads a Python buffer in place where its layout allows
macro_rules! constants {                                                        // the C spelling comes from the constant itself, so it cannot differ
  ($($group:literal: $($name:ident)+;)+) => {                                   // a group name, then its constants
    &[$($(($group, stringify!($name), $name as i64)),+),+]                      // pair C spellings with their integer values
  };                                                                            // one flat array over all groups
}                                                                               // used once, for the table below
/// Every l.h constant as (group, C name, value). The l package exports each
/// without its L_ prefix and builds one IntEnum or IntFlag per group.
const CONSTANTS: &[(&str, &str, i64)] = constants! {                            // where the package gets its enums from
  "ABI": L_ABI_VERSION L_ERR_CAP;                                               // the number in every options struct, and the size of an error text
  "Status": L_OK L_ARG L_TYPE L_RANGE L_MISSING L_UNSUPPORTED L_COPY            // the first seven, from 0 up; the order of l.h
    L_AGAIN L_TIMEOUT L_CLOSED L_THREAD L_BUSY L_IO L_REMOTE L_ENGINE           // waiting, threads, transport and the engine's own errors
    L_LIMIT L_CALLBACK L_OVERLAP L_INCOMPLETE;                                  // sizes, callbacks, overlapping loans and unfinished writers
  "Mode": L_CLIENT L_EMBED;                                                     // a client only, or L in this process
  "StartFlag": L_READ_ONLY L_SIGNALS L_CONSOLE;                                 // what an embedded L may do to its host process
  "Endpoint": L_HOST L_TCP L_LOCAL L_UDS_PORT L_UDS_PATH L_SHM L_WATCH;         // where a connection leads; L_WATCH only listens to a descriptor
  "Wire": L_AUTO L_CLASSIC L_V4;                                                // frame format negotiation
  "Wait": L_WAIT_FOREVER L_NO_WAIT;                                             // for connect_ms and io_ms; 0 means the provider's default
  "ConnFlag": L_INTERRUPT L_KEEP_FD;                                            // let signals end a wait; leave the caller's descriptor open
  "Type": L_ANY L_BOOL L_GUID L_BYTE L_I16 L_I32 L_I64 L_F32 L_F64 L_CHAR       // plain values; the names follow the lane's C type
    L_SYM L_TIMESTAMP L_MONTH L_DATE L_DATETIME L_TIMESPAN L_MINUTE             // names, and counts since 2000 in several units
    L_SECOND L_TIME L_ENUM;                                                     // times of day, and enumerations by their index
  "Kind": L_ATOM L_VECTOR L_LIST L_DICT L_TABLE L_KEYED L_OTHER;                // value shapes
  "Attr": L_NONE L_SORTED L_UNIQUE L_PARTED L_GROUPED;                          // what L may assume about the order of a column
  "MetaFlag": L_STORED L_NO_NULLS;                                              // lanes that are compressed, or known to hold no null
  "BuildMode": L_FIXED L_STREAM;                                                // the length is known at the start, or grows block by block
};                                                                              // a constant missing here is missing in Python
/// The l.h constants as (group, C name, value) triples.
#[pyfunction]                                                                   // called by l/__init__.py when it is imported
fn _constants() -> Vec<(&'static str, &'static str, i64)> { CONSTANTS.to_vec() }// copied, as the interpreter needs its own list
/// l_status_name: the C spelling of a status; L_UNKNOWN past the table.
#[pyfunction]                                                                   // for messages of the package and of its users
fn status_name(status: i32) -> &'static str { l::Status::from(status).name() }  // look up a status spelling
static ERROR: PyOnceLock<Py<PyAny>> = PyOnceLock::new();                        // a Rust panic would be the only alternative while it is unset
/// The l package hands over l.Error, whose constructor picks the subclass.
#[pyfunction]                                                                   // the package calls this once, as soon as l.Error exists
fn _bind(py: Python<'_>, error: Py<PyAny>) { let _ = ERROR.set(py, error); }    // a second import keeps the first class
/// An l.Error carrying a status and the provider's message bytes.
pub(crate) fn raise(py: Python<'_>, error: l::Error) -> PyErr {                 // every failure of the provider ends up here
  let made = (|| {                                                              // any step may itself raise, so the steps are one unit
    if ERROR.get(py).is_none() { py.import("l")?; }                             // Rust code may use the module before the package was imported
    let class = ERROR.get(py).ok_or_else(|| PyImportError::new_err(             // now it must be there, unless the import went wrong
      "the l package did not bind l.Error"))?;                                  // a broken installation, not an L error
    let message = PyBytes::new(py, &error.message);                             // bytes, since the text need not be UTF-8
    run(class.bind(py), (error.status.as_raw(), message)).map(Bound::unbind)    // its constructor picks l.Timeout, l.Closed and so on
  })();                                                                         // class is dropped here, the GIL is still held
  match made {                                                                  // the caller gets an exception in both cases
    Ok(value) => PyErr::from_value(value.into_bound(py)),                       // raise the constructed Python error
    Err(error) => error,                                                        // say why l.Error could not be made; the status is lost
  }                                                                             // no third way out
}                                                                               // the l_status is an attribute of what is raised
pub(crate) fn native<T>(py: Python<'_>, result: l::Result<T>) -> PyResult<T> {  // for calls that return a value or an l::Error
  result.map_err(|error| raise(py, error))                                      // the error is built only when there is one
}                                                                               // the value passes through untouched
pub(crate) fn fail<T>(py: Python<'_>, status: i32, message: &str) ->            // for refusals that this layer decides itself
  PyResult<T> { Err(raise(py, l::Error::new(status, message))) }                // the generic result fits the return type of any caller
// A Conn or Writer a running call holds (its borrow): another thread is
// L_THREAD, as C answers first; the owner (a converter, a signal handler, a
// collector inside the call) is L_BUSY, as stop is. core is None when the
// object's own close, seal or abort holds it (its error being built runs
// Python): L_BUSY too, never a second borrow that would panic.
fn held<T>(py: Python<'_>, core: Option<&Core>) -> PyResult<T> {                // never returns Ok: it only picks which refusal is right
  if core.is_some_and(|core| !core.owner()) {                                   // without a core the caller holds it, so it is the owner
    return fail(py, L_THREAD, "needs the context thread");                      // as the provider would say
  }                                                                             // so this is the owner, inside its own call
  fail(py, L_BUSY, "a call of this object is running")                          // try again when that call has returned
}                                                                               // T is the type the caller would have returned
// A status-only C call (stop, close, drop, abort) has no message to pass on.
fn checked(py: Python<'_>, status: l_status) -> PyResult<()> {                  // for calls that give no l_err
  if status == L_OK { Ok(()) } else { fail(py, status, "") }                    // the class name must tell enough
}                                                                               // L_OK becomes None in Python
/// Moves raw pointers into a GIL-free region that runs on this same thread.
struct Sendable<T>(T);                                                          // the wrapper vouches for what the compiler cannot check
// SAFETY: detach runs the closure on the calling thread.
unsafe impl<T> Send for Sendable<T> {}                                          // no lane ever crosses to another thread
/// Release the GIL around a provider call that can block or run a query.
/// Only the owner releases it: elsewhere the provider answers L_THREAD at
/// once, and holding the GIL keeps the owner from closing what it reads.
fn unlocked<T>(py: Python<'_>, owner: bool, work: impl FnOnce() -> T) -> T {    // owner: a wrong thread gets its answer without a wait
    if !owner { return work(); }                                                // the GIL stays held, see above
    let work = Sendable(work);                                                  // pointers in the closure would not be Send
    py.detach(move || {                                                         // other threads run on while L works
      let work = work;                                                          // the whole wrapper moves, not only its field
      Sendable((work.0)())                                                      // the result may hold pointers as well
    }).0                                                                        // the wrapper has done its duty
}                                                                               // the GIL is held again
/// call, for every place that runs Python code of any length. While Python
/// ends, a daemon thread stops wherever that code asks for the GIL: before
/// 3.14 by pthread_exit, whose unwind may not pass the frames of pyo3 and L
/// below. It ends here, and the thread sleeps until the process is gone, as
/// Python 3.14 lets it do by itself. An unwind of any other kind, a C++
/// exception, holds the GIL: that ends the process with a word.
fn guarded<T>(call: impl FnOnce() -> T) -> T {                                  // call owns nothing: its frame is unwound
  struct Park;                                                                  // dropped by such an unwind alone
  impl Drop for Park { fn drop(&mut self) {                                     // nothing gets past it
    for _ in 0..100 {                                                           // 3.12 ends threads a moment before it says so
      if ending() { loop { thread::park(); } }                                  // the GIL is not held: nobody waits for us
      thread::sleep(Duration::from_millis(10));                                 // a second in all
    }                                                                           // so Python isn't ending
    eprintln!("l: a foreign exception came out of a Python call");              // from an extension that let it out
    std::process::abort()                                                       // asleep with the GIL it would stop them all
  } }                                                                           // no third way
  let park = Park; let got = call(); mem::forget(park); got                     // the usual way back
}                                                                               // one frame between Python and all of ours
#[cfg(not(panic = "unwind"))]                                                   // it would leave no place for Park
compile_error!("the l package needs panic = \"unwind\"");                       // in any profile
/// Is Python ending? The function has had its public name since 3.13.
fn ending() -> bool {                                                           // it needs no GIL
  let mut at = crate::find(c"Py_IsFinalizing");                                 // not in the stable ABI
  if at.is_null() { at = crate::find(c"_Py_IsFinalizing"); }                    // before 3.13
  if at.is_null() { return true; }                                              // an unusual interpreter: as before
  // SAFETY: both are int f(void).
  unsafe { mem::transmute::<*mut c_void, extern "C" fn() -> c_int>(at)() != 0 } // 1 from the first step of the end on
}                                                                               // asked once, by a thread that is lost
/// A function of Python as a call that may unwind. pyo3 declares it as one
/// that never does, and a compiler that sees this is free to drop guarded's
/// landing pad. A volatile read is one that it may not see through.
macro_rules! unwinds {                                                          // a second declaration could be merged with pyo3's
  ($f:path: $($arg:ty),* => $ret:ty) => {{                                      // its name and its type
    static F: unsafe extern "C" fn($($arg),*) -> $ret = $f;                     // Python's own address
    mem::transmute::<unsafe extern "C" fn($($arg),*) -> $ret,                   // only the ABI's name for unwinding differs
      unsafe extern "C-unwind" fn($($arg),*) -> $ret>(ptr::read_volatile(       // one load for each call
        &raw const F))                                                          // never written
  }};                                                                           // for use in an unsafe block
}                                                                               // four functions are called that way
type Obj = *mut ffi::PyObject;                                                  // a reference, borrowed or ours
/// f(*args).
fn run<'py, A>(f: &Bound<'py, PyAny>, args: A) -> PyResult<Bound<'py, PyAny>>   // what f returned, or what it raised
  where A: IntoPyObject<'py, Target = PyTuple, Output = Bound<'py, PyTuple>>,   // a tuple of Rust's or of Python's
    PyErr: From<A::Error> {                                                     // args may be one that can't fail
  let args = args.into_pyobject(f.py())?;                                       // outside of the guarded frame
  let got = guarded(|| unsafe {                                                 // SAFETY: the GIL is held, both live, args is a tuple
    unwinds!(ffi::PyObject_CallObject: Obj, Obj => Obj)(f.as_ptr(),             // a new reference, or null
      args.as_ptr()) });                                                        // with an exception set
  unsafe { Bound::from_owned_ptr_or_err(f.py(), got) }                          // SAFETY: as above
}                                                                               // args is let go last
/// of.name(*args): a method, or a function of a module.                        
pub(crate) fn method<'py, A>(of: &Bound<'py, PyAny>, name: &str, args: A)       // in place of pyo3's own calls, which aren't guarded
  -> PyResult<Bound<'py, PyAny>> where PyErr: From<A::Error>,                   // what it returned, or what it raised
    A: IntoPyObject<'py, Target = PyTuple, Output = Bound<'py, PyTuple>> {      // () for none
  run(&of.getattr(name)?, args)                                                 // C code too can let the lock go and take it back
}                                                                               // pyarrow's does so
/// The items of any iterable: a generator is a function that runs on.
struct Items<'py>(Bound<'py, PyAny>);                                           // Python's iterator
fn items<'py>(of: &Bound<'py, PyAny>) -> PyResult<Items<'py>> {                 // TypeError if it can't be iterated
  let got = guarded(|| unsafe {                                                 // SAFETY: the GIL is held, of lives
    unwinds!(ffi::PyObject_GetIter: Obj => Obj)(of.as_ptr()) });                // calls __iter__
  Ok(Items(unsafe { Bound::from_owned_ptr_or_err(of.py(), got) }?))             // SAFETY: a new reference, or null
}                                                                               // no item is taken yet
impl<'py> Iterator for Items<'py> {                                             // each step may run any code
  type Item = PyResult<Bound<'py, PyAny>>;                                      // an error is an item: gather ends there
  fn next(&mut self) -> Option<Self::Item> {                                    // calls __next__
    let got = guarded(|| unsafe {                                               // SAFETY: the GIL is held, ours is an iterator
      unwinds!(ffi::PyIter_Next: Obj => Obj)(self.0.as_ptr()) });               // null at the end, and for an exception
    if got.is_null() { return PyErr::take(self.0.py()).map(Err); }              // None if there is none
    Some(Ok(unsafe { Bound::from_owned_ptr(self.0.py(), got) }))                // SAFETY: a new reference
  }                                                                             // its length isn't asked
}                                                                               // for generators above all
/// Memory of our own that a caller's size decides: MemoryError, where Rust
/// would end the process.
pub(crate) fn no_room(error: TryReserveError) -> PyErr {                        // for a vector that grows as it is filled
  PyMemoryError::new_err(error.to_string())                                     // the exception that Python itself raises
}                                                                               // the caller's frames free what they have
pub(crate) fn room<T>(len: usize) -> PyResult<Vec<T>> {                         // empty, with the place for len
  let mut out = Vec::new(); out.try_reserve_exact(len).map_err(no_room)?;       // nothing is touched yet
  Ok(out)                                                                       // push doesn't move it up to len
}                                                                               // so a push can't fail either
fn push<T>(out: &mut Vec<T>, item: T) -> PyResult<()> {                         // for a length that nobody knows before
  if out.len() == out.capacity() { out.try_reserve(1).map_err(no_room)?; }      // it doubles, so this is rare
  out.push(item); Ok(())                                                        // there is a place for it
}                                                                               // item is dropped if there is none
fn gather<T>(items: impl Iterator<Item = PyResult<T>>) -> PyResult<Vec<T>> {    // collect, but for its abort without memory
  let mut out = Vec::new(); for item in items { push(&mut out, item?)?; }       // the first error ends it
  Ok(out)                                                                       // all of them
}                                                                               // an iterator's own idea of its length isn't asked
/// A list of len places, each to be filled once by fill_list, in order.
pub(crate) fn list_of(py: Python<'_>, len: usize) -> PyResult<Bound<'_,         // pyo3's own constructor panics without memory
  PyList>> {                                                                    // no Python code runs before it is full
  let len = ffi::Py_ssize_t::try_from(len).map_err(|_|                          // a length from a file may be anything
    PyMemoryError::new_err("longer than a list can be"))?;                      // Python would call it a bad argument
  let made = unsafe { ffi::PyList_New(len) };                                   // SAFETY: the GIL is held; null with MemoryError set
  Ok(unsafe { Bound::from_owned_ptr_or_err(py, made)?.cast_into_unchecked() })  // SAFETY: a new reference to a list
}                                                                               // a list dropped half full is freed as it should be
pub(crate) fn fill_list(list: &Bound<'_, PyList>, at: usize, item: Bound<'_,    // without a second array of references
  PyAny>) {                                                                     // at: below the list's length
  let set = unsafe { ffi::PyList_SetItem(list.as_ptr(),                         // SAFETY: a list of ours; it takes the reference over
    at as ffi::Py_ssize_t, item.into_ptr()) };                                  // Python checks the place
  debug_assert_eq!(set, 0);                                                     // it fails only for a wrong place
}                                                                               // nothing is allocated here
pub(crate) fn copied<'py>(py: Python<'py>, data: &[u8]) -> PyResult<Bound<'py,  // pyo3's own constructor panics without memory
  PyBytes>> {                                                                   // data as a bytes object
  let len = data.len() as ffi::Py_ssize_t;                                      // a slice is never longer than that
  let made = unsafe { ffi::PyBytes_FromStringAndSize(data.as_ptr().cast(), len) // SAFETY: data has len bytes, the GIL is held
    };                                                                          // null with MemoryError set
  Ok(unsafe { Bound::from_owned_ptr_or_err(py, made)?.cast_into_unchecked() })  // SAFETY: a new reference to a bytes object
}                                                                               // written once, without zeroing first
pub(crate) fn text<'py>(py: Python<'py>, data: &str) -> PyResult<Bound<'py,     // the same for a str
  PyAny>> {                                                                     // one for each different name
  let len = data.len() as ffi::Py_ssize_t;                                      // in bytes
  let made = unsafe { ffi::PyUnicode_FromStringAndSize(data.as_ptr().cast(),    // SAFETY: data has len bytes, the GIL is held
    len) };                                                                     // null with MemoryError set
  unsafe { Bound::from_owned_ptr_or_err(py, made) }                             // SAFETY: a new reference
}                                                                               // valid UTF-8, so nothing else can fail
fn bytes(data: &[u8]) -> l_bytes {                                              // borrows data: it must outlive the call
  l_bytes { data: if data.is_empty() { ptr::null() } else { data.as_ptr() },    // a Rust slice of nothing points nowhere useful
    len: data.len() }                                                           // bytes, no closing NUL
}                                                                               // the provider copies what it keeps
/// str as UTF-8, bytes as they are, a path as os.fsencode gives it.
fn blob<'py>(value: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyBytes>> {      // any form of a name that Python has for it
  if let Ok(text) = value.cast::<PyString>() {                                  // the usual case comes first
    return copied(value.py(), text.to_str()?.as_bytes());                       // a lone surrogate raises UnicodeEncodeError
  }                                                                             // not text: bytes or a path
  if let Ok(data) = value.cast::<PyBytes>() { return Ok(data.clone()); }        // the same object, not a copy
  Ok(method(value.py().import("os")?.as_any(), "fsencode", (value,))?           // pathlib and os.DirEntry; others raise TypeError
    .cast_into::<PyBytes>()?)                                                   // fsencode gives bytes for all it accepts
}                                                                               // the caller holds the object while C reads it
fn blobs<'py>(value: Option<&Bound<'py, PyAny>>) -> PyResult<Option<Bound<'py,  // None stays None: the field is left empty
  PyBytes>>> { value.map(blob).transpose() }                                    // an error inside the option comes out first
/// The width and buffer format of a lane type; None for types without lanes.
fn lane(r#type: l_type) -> Option<(usize, &'static CStr)> {                     // the width in bytes, and the code of the struct module
  Some(match r#type {                                                           // L_LIST and mixed values have no lanes to lend
    L_BOOL => (1, c"?"),                                                        // one byte, though Python's bool holds an int
    L_GUID => (16, c"16B"),                                                     // 16 numbers: NumPy cuts the zeros off a 16s
    L_BYTE => (1, c"B"),                                                        // unsigned, as L prints it
    L_I16 => (2, c"h"),                                                         // half a word
    L_I32 | L_MONTH | L_DATE | L_MINUTE | L_SECOND | L_TIME | L_ENUM => (       // days, months, seconds and indexes are all counts
      4, c"i"),                                                                 // signed: the null is the smallest value
    L_I64 | L_TIMESTAMP | L_TIMESPAN => (8, c"q"),                              // nanoseconds are as wide as a long
    L_F32 => (4, c"f"),                                                         // single precision
    L_F64 | L_DATETIME => (8, c"d"),                                            // an old datetime is days as a float
    L_CHAR => (1, c"c"),                                                        // not B: a char must read back as text
    L_SYM => (mem::size_of::<l_bytes>(), c"B"),                                 // raw records: a pointer and a length each
    _ => return None,                                                           // the caller decides what that means
  })                                                                            // every type with lanes is above
}                                                                               // the format is what Python's memoryview shows
/// One Python value as the lane bytes l_atom, l_array and l_write take. A
/// symbol becomes an l_bytes record borrowing names that keep holds.
fn put<'py>(r#type: l_type, value: &Bound<'py, PyAny>, out: &mut [u8],          // out begins at this lane and may run past it
  keep: &mut Vec<Bound<'py, PyBytes>>,) -> PyResult<()> {                       // a failed conversion leaves out as it was
  macro_rules! lanes {                                                          // the numbers differ only in their width
    ($ty:ty) => {{                                                              // the lane's Rust type
      let lane: $ty = value.extract()?;                                         // raises OverflowError when the value does not fit
      out[..mem::size_of::<$ty>()].copy_from_slice(&lane.to_ne_bytes());        // lanes are in the machine's own order
    }};                                                                         // nothing to return
  }                                                                             // names and bytes need more than this
  match r#type {                                                                // one arm for each width
    L_BOOL | L_BYTE => lanes!(u8),                                              // True is an int, so it fits
    L_I16 => lanes!(i16),                                                       // -32768 is the null
    L_I32 | L_MONTH | L_DATE | L_MINUTE | L_SECOND | L_TIME | L_ENUM => {       // Python passes plain counts; dates are converted above
      lanes!(i32)                                                               // the package turned units into counts already
    }                                                                           // four bytes are written
    L_I64 | L_TIMESTAMP | L_TIMESPAN => lanes!(i64),                            // nanoseconds since 2000, or a plain long
    L_F32 => lanes!(f32),                                                       // rounded to the nearest single
    L_F64 | L_DATETIME => lanes!(f64),                                          // days since 2000 with a fraction, or a double
    L_CHAR | L_GUID => {                                                        // bytes whose number the type fixes
      let width = if r#type == L_CHAR { 1 } else { 16 };                        // a guid is 16 bytes in network order
      let data = match value.getattr("bytes") {                                 // uuid.UUID has them as an attribute
        Ok(guid) if r#type == L_GUID => guid,                                   // a UUID gives its bytes
        _ => value.clone(),                                                     // bytes or str as they are
      };                                                                        // now data is something blob takes
      let data = blob(&data)?;                                                  // a one letter str becomes one byte
      if data.as_bytes().len() != width {                                       // a longer one would overrun the next lane
        return Err(PyTypeError::new_err(format!("a {} lane takes {width} bytes",// a TypeError: no lane of this type has such a length
          if width == 1 { "char" } else { "guid" })));                          // name the lane, not the number
      }                                                                         // exactly one lane of bytes
      out[..width].copy_from_slice(data.as_bytes());                            // out is at least one lane long
    }                                                                           // no owner is needed: the bytes are copied
    L_SYM => {                                                                  // a symbol goes out as an address and a length
      let name = blob(value)?; let record = bytes(name.as_bytes());             // the record points into this Python object
      // SAFETY: out holds at least one l_bytes record.
      unsafe { ptr::write_unaligned(out.as_mut_ptr().cast(), record) };         // the scratch need not be aligned to a pointer
      push(keep, name)?;                                                        // so the object must live until the call is over
    }                                                                           // the text itself is not copied here
    _ => {}                                                                     // an unknown type: the provider will refuse it
  }                                                                             // the lane is complete
  Ok(())                                                                        // the caller goes on with the next lane
}                                                                               // keep must outlive out
/// Hand C the lanes of data as an l_slice: a buffer's own bytes (no copy)
/// or a sequence's values gathered into one scratch vector.
fn with_lanes<'py, R>(py: Python<'py>, r#type: l_type, data: &Bound<'py, PyAny>,// one entry for buffers, lists and generators
  mut work: impl FnMut(l_slice) -> PyResult<R>,) -> PyResult<R> {               // it may run Python, for the GIL is held
  let lanes = lane(r#type);                                                     // None: a type that has no lanes
  // A buffer is the lanes its format names: the type's own, a signed int
  // of the lane's width (l is 8 bytes native, 4 under <), or bytes (B, or
  // c; b, a signed int8, is no type's raw lanes, BYTE's included). Any other
  // is C's L_TYPE.
  let int = |c: &[u8]| matches!(c, b"h" | b"i" | b"l" | b"q" | b"n");           // their widths differ by machine, so the size decides
  let whole = |base: *mut u8, size: usize, item: usize, code: &[u8]| {          // view_buffer calls this when the data lies in one piece
    let code = match code { [b'@' | b'=' | b'<', rest @ ..] => rest, all =>     // the mark is optional: NumPy leaves it out for native lanes
      all };                                                                    // a big-endian mark stays, and matches nothing below
    let code: &[u8] = if code == b"c" { b"B" } else { code };                   // chars are bytes to C
    let Some((width, own)) = lanes else {                                       // a list or table type was asked for
      // The provider refuses the type before reading any lane.
      return work(l_slice { r#type, len: 0, data: ptr::null() });               // no pointer is safer than a wrong one
    };                                                                          // from here on the width is known
    let own = own.to_bytes();                                                   // without the closing NUL
    let fits = code == own || int(code) && int(own) && item == width            // an i may be 4 or 8 bytes, a date is an int
      || own == b"16B" && code == b"16s";                                       // NumPy's S16 lends all 16 bytes of a guid
    if code != b"B" && !fits {                                                  // untyped bytes are taken at their word
      return fail(py, L_TYPE, "buffer format is not the lane's");               // reading floats as ints would be silent damage
    }                                                                           // the elements mean what the type says
    if size % width != 0 {                                                      // a cut-off file, for example
      return fail(py, L_TYPE, "buffer bytes are not whole lanes");              // half a lane has no value
    }                                                                           // now the division has no rest
    work(l_slice { r#type, len: size / width, data: base.cast() })              // C counts lanes, not bytes
  };                                                                            // base is valid only inside
  if r#type != L_SYM {                                                          // a buffer cannot hold the names' bytes
    if let Ok(lent) = view_buffer::lend(py, data, false, whole)? {              // inner error: not one readable buffer
      return Ok(lent);                                                          // C has read the caller's memory itself
    }                                                                           // try it as a sequence of values
  }                                                                             // names always go through put
  let width = lanes.map_or(0, |(width, _)| width);                              // 0 for a type without lanes
  let values = gather(items(data)?)?;                                           // a generator can be read only once
  let words = (values.len() * width).div_ceil(8);                               // whole words, so that any lane is aligned
  let mut lanes = room(words)?; lanes.resize(words, 0_u64);                     // zeroed: put may leave a lane alone
  let mut keep = Vec::new();                                                    // the names' bytes, for symbols only
  // SAFETY: lanes holds values.len() * width initialized bytes.
  let raw = unsafe { std::slice::from_raw_parts_mut(lanes.as_mut_ptr().cast::<  // put writes bytes, not words
    u8>(), values.len() * width) };                                             // the last word may have a few to spare
  for (index, value) in values.iter().enumerate() {                             // a wrong element stops here, by its own error
    put(r#type, value, &mut raw[index * width..], &mut keep)?;                  // the slice runs on, put takes what it needs
  }                                                                             // every lane is set
  let len = if width == 0 { 0 } else { values.len() };                          // the provider will refuse the type
  work(l_slice { r#type, len, data: lanes.as_ptr().cast() })                    // C copies before it returns
}                                                                               // lanes and keep die after the call
/// One atom's lane bytes, as l_unbox wrote them, as a Python value.
fn atom_value<'py>(py: Python<'py>, r#type: l_type, lanes: &[u8; 16]) ->        // 16 bytes hold the widest atom, a guid
  PyResult<Bound<'py, PyAny>> {                                                 // the Python type follows the L type
  macro_rules! lane {                                                           // the numbers differ only in width
    ($ty:ty) => {{                                                              // the width comes from the Rust type
      let mut raw = [0_u8; mem::size_of::<$ty>()];                              // lanes are not aligned for it
      raw.copy_from_slice(&lanes[..mem::size_of::<$ty>()]);                     // the bytes beyond are not part of the atom
      <$ty>::from_ne_bytes(raw).into_pyobject(py)?.into_any()                   // an int or a float
    }};                                                                         // the block's value is the Python object
  }                                                                             // names and bytes follow separately
  Ok(match r#type {                                                             // the inverse of put
    L_BOOL => (lanes[0] != 0).into_pyobject(py)?.to_owned().into_any(),         // True and False are shared objects, not new ones
    L_BYTE => lane!(u8),                                                        // 0 to 255, never negative
    L_I16 => lane!(i16),                                                        // nulls stay numbers: 0Nh is -32768
    L_I32 | L_MONTH | L_DATE | L_MINUTE | L_SECOND | L_TIME => lane!(i32),      // a count; the package gives it a unit
    L_I64 | L_TIMESTAMP | L_TIMESPAN => lane!(i64),                             // nanoseconds, or a plain long
    L_F32 => lane!(f32),                                                        // widened to a double without loss
    L_F64 | L_DATETIME => lane!(f64),                                           // a datetime stays days with a fraction
    L_CHAR => PyBytes::new(py, &lanes[..1]).into_any(),                         // one byte: its encoding is not known
    L_GUID => PyBytes::new(py, &lanes[..]).into_any(),                          // the package makes a uuid.UUID of it
    L_SYM => {                                                                  // the lanes hold a pointer, not the text
      // SAFETY: unbox wrote an l_bytes record borrowing the live atom.
      let name = unsafe { ptr::read_unaligned(lanes.as_ptr().cast::<            // the array is not aligned to a pointer
        l_bytes>()) };                                                          // its address and length, 16 bytes together
      PyBytes::new(py, symbol(name)).into_any()                                 // copied, since the atom may go first
    }                                                                           // bytes; the package decodes them
    _ => return fail(py, L_TYPE, "unsupported atom type"),                      // lists and tables have no single value
  })                                                                            // one object for one atom
}                                                                               // no part of it still points into L
fn symbol<'a>(name: l_bytes) -> &'a [u8] {                                      // the null symbol has no bytes
  if name.len == 0 || name.data.is_null() { return &[]; }                       // Rust forbids a slice from a null pointer
  // SAFETY: the provider lends name for as long as its value lives.
  unsafe { std::slice::from_raw_parts(name.data, name.len) }                    // the caller picks 'a, and must not outlive the value
}                                                                               // no copy yet
type Lv = l::Val<'static>;                                                      // the Arc in each handle replaces the borrow of the context
/// Owner-only work a garbage collector may start on another thread.
enum Pending {                                                                  // kept until the owner calls again
  Val(#[allow(dead_code)] Lv), Conn(#[allow(dead_code)] l::Conn<'static>),      // dropping either runs l_drop or l_close
  Writer(#[allow(dead_code)] l::Writer<'static>),                               // dropping it runs l_abort
}                                                                               // nothing reads the fields: dropping is all
/// What other threads left for one thread to free. Each entry holds its
/// context, so the thread's next call of any context frees them all, also
/// when nothing else of theirs is left.
#[derive(Default)]                                                              // a thread starts with nothing to free
struct Queue { left: Mutex<Vec<(Option<Pending>, Arc<Core>)>>, len:             // the handle goes before its context
  AtomicUsize, }                                                                // mirrors the length, to test it without the lock
thread_local! { static MINE: Arc<Queue> = Arc::default(); }                     // shared by all contexts that this thread starts
impl Queue {                                                                    // filled anywhere, emptied by its thread
  fn push(&self, item: Option<Pending>, core: Arc<Core>) {                      // None: only the context itself is due
    let mut left = self.left.lock().unwrap_or_else(                             // held for a push only
      PoisonError::into_inner);                                                 // the handles before it are still good
    left.push((item, core));                                                    // freed at the owner's next call
    self.len.store(left.len(), Ordering::Release);                              // written under the lock, so it never lags
  }                                                                             // the handle is gone for Python in all cases
  /// Run destructors outside the lock: a watch's end can run Python that
  /// calls L, and so this, again.
  fn drain(&self) {                                                             // on its own thread, with the GIL
    while self.len.load(Ordering::Acquire) != 0 {                               // one load when nothing waits, which is the rule
      let mut left = self.left.lock().unwrap_or_else(                           // a list of handles cannot be half written
        PoisonError::into_inner); self.len.store(0, Ordering::Release);         // for a push, both change under the lock
      let jobs = mem::take(&mut *left); drop(left);                             // dropping runs C, which must not hold the lock
      for (item, core) in jobs {                                                // in the order they were left
        core.retire(item);                                                      // freed, or forgotten after a stop
        core.settle();                                                          // a stop that waited for a view of another thread
      }                                                                         // the last holder of a context stops it here
    }                                                                           // a destructor may have left more
  }                                                                             // their memory is free before L needs more
}                                                                               // a thread that ended frees nothing: its contexts stay
/// One context and its owner. Vals, Conns and Writers hold it alive.
pub(crate) struct Core {                                                        // shared by every handle of one context
  ctx: ManuallyDrop<l::Ctx>, owner: ThreadId, embedded: bool,                   // stop must run by hand, and only in some cases
  stopped: AtomicBool, queue: Arc<Queue>,                                       // the owner's, for handles that end on other threads
  // Buffers that still read the context's lanes (borrowed spans, kept
  // fill views): stop waits for the last of them.
  views: AtomicUsize, held: AtomicBool,                                         // held: stop was asked for while views were out
  // Calls of the context running (entered): stop there is L_BUSY.
  calls: AtomicUsize,                                                           // changed only under the GIL
  // lPy's stop guard (Ctx._on_stop): it refuses while an lPy call into
  // Python is live and releases the Python roots lPy registered.
  guard: Mutex<Option<Py<PyAny>>>,                                              // absent unless lPy runs in this context
  // The guard's refusal, for the stop that met it.
  refusal: Mutex<Option<PyErr>>, fire: bool,                                    // a watch's context must die with its callback
}                                                                               // the Arc count says when the last handle went
// SAFETY: the provider checks the owner itself. Core runs owner-only frees
// (drop, close, abort, stop) on the owner and queues them from elsewhere.
unsafe impl Send for Core {}                                                    // a finalizer may run on any thread
unsafe impl Sync for Core {}                                                    // what changes is atomic or behind a mutex
impl Core {                                                                     // the rules of stopping are all here
  /// A context owned by this thread.
  fn new(ctx: l::Ctx, embedded: bool, fire: bool) -> Arc<Self> {                // fire: made for one call of a watch
    Arc::new(Core {                                                             // cloned into each Val, Conn and Writer
      ctx: ManuallyDrop::new(ctx), owner: thread::current().id(), embedded,     // whoever creates it is the owner
      stopped: AtomicBool::new(false), queue: MINE.with(Arc::clone),            // the same one for each context of a thread
      views: AtomicUsize::new(0),                                               // no memory of L is read from outside
      held: AtomicBool::new(false), calls: AtomicUsize::new(0),                 // stop may run at once
      guard: Mutex::new(None), refusal: Mutex::new(None), fire,                 // lPy may set its guard later
    })                                                                          // handles only ever share it
  }                                                                             // the caller wraps it in a Ctx
  fn ctx(&self) -> &'static l::Ctx {                                            // 'static is a promise that the callers keep
    // SAFETY: the Arc keeps the Rust side. Every caller but halt holds an
    // Entered, which keeps the C side (stop is L_BUSY until it ends);
    // halt runs only with no call counted.
    unsafe { &*ptr::from_ref::<l::Ctx>(&self.ctx) }                             // the Arc does not move, so the address holds
  }                                                                             // use it only while Entered lives
  fn owner(&self) -> bool { thread::current().id() == self.owner }              // cheaper than asking the provider
  fn stopped(&self) -> bool { self.stopped.load(Ordering::Acquire) }            // pairs with the store in halt
  /// The context for a call, counted until the call ends; l.Closed after
  /// stop. On the owner, what other threads dropped is freed first.
  pub(crate) fn enter(&self, py: Python<'_>) -> PyResult<Entered<'_>> {         // every call of the package begins here
    if self.queue.len.load(Ordering::Acquire) != 0 && self.owner() {            // one load when nothing waits, which is the rule
      self.queue.drain();                                                       // of this context and the others of this thread
    }                                                                           // other threads leave the queue alone
    if self.stopped() {                                                         // l.Closed for all handles, old and new
      self.settle();                                                            // this may be the owner the delayed stop waits for
      return fail(py, L_CLOSED, "context stopped");                             // the text is ours: C is not asked
    }                                                                           // the context answers calls
    Ok(self.count())                                                            // its drop counts the call out, on errors too
  }                                                                             // stop is refused as long as the guard lives
  /// A call of the context begins: stop is L_BUSY until the guard goes.
  fn count(&self) -> Entered<'_> {                                              // only while the context has not stopped
    // The GIL orders every update and read of calls: no locked op.
    let calls = &self.calls;                                                    // calls nest: a callback's own call counts as well
    calls.store(calls.load(Ordering::Relaxed) + 1, Ordering::Relaxed);          // a plain add under the GIL costs less than an atomic one
    Entered { core: self, ctx: self.ctx() }                                     // the C side lives as long as this
  }                                                                             // for enter, and for whatever drops handles
  /// Free owner-only state now on the owner, queue it elsewhere, and
  /// forget it after stop, which freed it already.
  fn retire(self: &Arc<Self>, item: Option<Pending>) {                          // the way out for every handle; None: it was empty
    if self.stopped() {                                                         // the lanes are gone, C must not see them
      mem::forget(item);                                                        // a leak of a few words, not of lanes
    } else if self.owner() {                                                    // the normal case
      let _call = self.count(); drop(item);                                     // a watch's end can run Python that calls stop: l.Busy
    } else if item.is_some() || Arc::strong_count(self) == 1 {                  // the last handle, even an empty one, leaves its context
      self.queue.push(item, self.clone());                                      // the garbage collector picks its thread
    }                                                                           // an empty one among others has nothing to free
  }                                                                             // no error comes back: a drop has nobody to tell
  /// The provider's stop, once. Every stop path reaches it, so lPy's
  /// guard runs here: on the owner, it releases lPy's Python roots or
  /// refuses (L_BUSY, its error kept for stop) while an lPy call into
  /// Python is live.
  fn halt(&self) -> l_status {                                                  // the status is C's, or L_BUSY for a refusal
    if self.owner() && python() {                                               // at exit there is no interpreter to ask
      if let Err(error) = Python::attach(|py| self.release(py)) {               // the GIL may not be held on this path
        *self.refusal.lock().unwrap_or_else(PoisonError::into_inner) =          // stop raises it instead of a bare l.Busy
          Some(error);                                                          // with its traceback
        return L_BUSY;                                                          // nothing was stopped: a later stop may succeed
      }                                                                         // lPy has let go of its objects
    }                                                                           // on another thread C itself refuses
    // C ends the watches in there, before or after it frees the context: that
    // depends on the library. A destructor of theirs must find L stopped.
    let was = (self.held.swap(false, Ordering::AcqRel),                         // a delayed stop isn't started again in there
      self.stopped.swap(true, Ordering::AcqRel));                               // every handle now raises l.Closed
    let status = unsafe { l_stop(self.ctx().raw()) };                           // frees all values of the context
    if status != L_OK {                                                         // L_THREAD or L_BUSY, before C ran anything
      self.held.store(was.0, Ordering::Release);                                // a later call tries again
      self.stopped.store(was.1, Ordering::Release);                             // and everything stays usable
    }                                                                           // the flags match what C did
    status                                                                      // the caller raises it if it is not L_OK
  }                                                                             // safe to call again after a refusal
  /// Run lPy's guard before L stops. A refusal (an lPy call is live on
  /// this stack) keeps the guard and L; success runs it once.
  /// The guard's own finalizers may stop the context again: that stop
  /// finds the slot held and is refused (L_BUSY), never a deadlock.
  fn release(&self, py: Python<'_>) -> PyResult<()> {                           // an error means: do not stop
    let mut slot = match self.guard.try_lock() {                                // the hook could call stop itself
      Ok(slot) => slot,                                                         // no other stop is running it
      Err(TryLockError::Poisoned(slot)) => slot.into_inner(),                   // the hook may still be set, so run it
      Err(TryLockError::WouldBlock) => return Err(PyRuntimeError::new_err(      // this thread or another is inside it
        "L context stop in progress")),                                         // L is left running
    };                                                                          // the lock is held while the hook runs
    if let Some(guard) = slot.as_ref() {                                        // plain embedding sets none
      run(guard.bind(py), ())?;                                                 // its exception goes to the caller of stop
      *slot = None;                                                             // on refusal it stays, for the next try
    }                                                                           // no Python object is left inside L
    Ok(())                                                                      // the provider may go
  }                                                                             // the slot opens again
  fn pin(&self) { self.views.fetch_add(1, Ordering::AcqRel); }                  // a memoryview now reads L's memory
  fn unpin(self: Arc<Self>) {                                                   // from a buffer's release, on any thread
    self.views.fetch_sub(1, Ordering::AcqRel);                                  // pairs with the load in due
    if self.owner() { self.settle(); }                                          // it may have been the last one
    else if self.due() || Arc::strong_count(&self) == 1 {                       // a stop waits for it, or nobody else holds the context
      let queue = self.queue.clone(); queue.push(None, self);                   // the owner stops it at its next call
    }                                                                           // otherwise some handle is left to do it
  }                                                                             // the memory may be gone now
  /// A stop that waited for views runs on the owner once the last ends:
  /// there, or at the owner's next call when the last view ended elsewhere
  /// or C refused (L_BUSY in a callback).
  fn due(&self) -> bool {                                                       // does a stop wait for nothing more
    self.held.load(Ordering::Acquire) &&                                        // stop was called with views out
      self.views.load(Ordering::Acquire) == 0                                   // and none is left
  }                                                                             // false for almost every context
  fn settle(&self) {                                                            // cheap when no stop waits
    if self.due() && self.owner() { self.halt(); }                              // a refusal leaves held set for the next try
  }                                                                             // otherwise the owner's next call gets here
}                                                                               // all of it assumes that L frees on one thread
/// Python still runs: a Core dropped after finalization (process exit)
/// must not take the GIL, and lPy's roots went with the interpreter.
fn python() -> bool { unsafe { ffi::Py_IsInitialized() != 0 } }                 // false at exit, when finalizers run late
impl Drop for Core {                                                            // the last handle of the context is gone
  fn drop(&mut self) {                                                          // may run on any thread
    if self.held.load(Ordering::Acquire) && self.owner() {                      // the delayed stop never found its moment
      self.halt();                                                              // the return value has nobody to go to
      return;                                                                   // what halt left is dropped with the fields
    }                                                                           // no stop was asked for
    // An embedded context outlives its last handle, but lPy's Python
    // roots do not: its guard releases them, or refuses mid-call.
    if self.embedded && !self.stopped() && self.owner() && python() {           // Python may run on after L's last handle
      let _ = Python::attach(|py| self.release(py));                            // a refusal keeps lPy and L together
    }                                                                           // a client context has no guard
    if self.stopped() || !self.owner() { return; }                              // C freed it, or would refuse: then it stays open
    if !self.embedded {                                                         // an embedded L cannot be started a second time
      // SAFETY: the last holder is gone; this is the only stop.
      unsafe { ManuallyDrop::drop(&mut self.ctx) };                             // l_stop, through the safe layer's drop
    }                                                                           // embedded, it stays up until the process ends
  }                                                                             // the mutexes go by themselves
}                                                                               // no handle can reach this state any more
/// An owned l_val. Its context lives as long as it does; after stop every
/// use raises l.Closed. Collected on another thread, it is queued and
/// freed by the owner's next call.
#[pyclass(module = "l")]                                                        // import path l.Val, though the class lives in l._l
pub struct Val {                                                                // what every query gives back
  val: Option<Lv>, core: Arc<Core>, spans: Arc<AtomicUsize>, dropped: bool,     // spans: views out; dropped: l_drop was called with some
}                                                                               // val is None once a lease or a send took it
// SAFETY: frees go through Core::retire; the rest is any-thread C work.
unsafe impl Send for Val {}                                                     // pyo3 asks for this in every class
unsafe impl Sync for Val {}                                                     // reads need no owner while the value lives
impl Val {                                                                      // not visible in Python
  pub(crate) fn get(&self, py: Python<'_>) -> PyResult<l::ValRef<'_>> {         // the test that stands before every use
    if self.core.stopped() { return fail(py, L_CLOSED, "context stopped"); }    // the lanes were freed with the context
    match &self.val {                                                           // dropped or taken: both mean gone
      Some(val) if !self.dropped => Ok(val.as_ref()),                           // a borrow, so the handle stays ours
      _ => fail(py, L_ARG, "invalid value handle"),                             // a second use after drop, or after a lease
    }                                                                           // the borrow ends with the caller's
  }                                                                             // the caller must stay in the context while it uses the value
}                                                                               // the rest goes through Ctx, as in C
#[pymethods]                                                                    // what a user sees of a value
impl Val {                                                                      // its data is read through the context
  /// The value's context, for l's Layer 2 conversions.
  #[getter]                                                                     // private to the package: users have their Ctx
  fn _ctx(&self, py: Python<'_>) -> PyResult<Py<Ctx>> {                         // so that to_numpy(v) needs no second argument
    Py::new(py, Ctx { core: self.core.clone() })                                // a new wrapper around the same context
  }                                                                             // comparing two of them by identity fails
  fn __repr__(&self, py: Python<'_>) -> String {                                // must never raise: debuggers call it
    match self.get(py).map(|val| val.info()) {                                  // metadata only: no lane is read
      Ok(Ok(meta)) => format!("l.Val(kind={}, type={}, len={})",                // numbers, as l.Kind(n) is a second step
        meta.kind, meta.r#type, meta.len),                                      // no contents, which could be private or huge
      _ => "l.Val(released)".into(),                                            // also for a stopped context
    }                                                                           // one short line in both cases
  }                                                                             // repr(v) is safe on a large table
}                                                                               // iteration and indexing belong to the package
impl Drop for Val {                                                             // the last reference in Python went
  fn drop(&mut self) {                                                          // perhaps from a collector on another thread
    self.core.retire(self.val.take().map(Pending::Val));                        // freed here by the owner, queued elsewhere
  }                                                                             // a dropped or taken value leaves nothing to do
}                                                                               // del v is as good as ctx.drop(v)
/// l_meta: kind, type, attr, flags and len.
#[pyclass(module = "l", frozen, get_all)]                                       // frozen: read once, never updated
pub struct Meta { kind: u32, r#type: u32, attr: u32, flags: u32, len: u64, }    // the plain numbers of C, for l.Type(m.type)
#[pymethods]                                                                    // only a readable form
impl Meta {                                                                     // its fields are attributes already
  fn __repr__(&self) -> String {                                                // for logs and doctests
    format!("l.Meta(kind={}, type={}, attr={}, flags={}, len={})",              // all five fields, in C's order
      self.kind, self.r#type, self.attr, self.flags, self.len)                  // enum names would need the package
  }                                                                             // can be compared as text
}                                                                               // l_meta holds more only for later versions
/// A value context, owned by the thread that started it.
#[pyclass(module = "l", frozen)]                                                // a frozen class is borrowed without a check
pub struct Ctx { pub(crate) core: Arc<Core>, }                                  // pub: Layer 2 builds one from a Val
impl Drop for Ctx {                                                             // the last reference in Python went
  fn drop(&mut self) { self.core.retire(None); }                                // its owner ends the context, unless a value still holds it
}                                                                               // a context that was stopped has nothing left
/// l_start. An embedded context is one per process: while it is live,
/// start(EMBED) is C's L_BUSY, on any thread.
#[pyfunction]                                                                   // l.start is this, with enums allowed
#[pyo3(signature = (mode=L_CLIENT, workers=0, flags=0, home=None))]             // a bare l.start() makes a client
fn start(py: Python<'_>, mode: u32, workers: u32, flags: u32,                   // the thread that calls it owns the context
  home: Option<&Bound<'_, PyAny>>,) -> PyResult<Py<Ctx>> {                      // L's home folder; None: LHOME, else $HOME/l, else the working folder
  MINE.with(Arc::clone).drain();                                                // what this thread's earlier contexts still wait for
  let home = home.map(blob).transpose()?; let opts = l_opts {                   // the bytes live in home until C has read them
    size: mem::size_of::<l_opts>() as u32, abi: L_ABI_VERSION, mode, workers,   // C tells versions of the struct by these two
    flags,                                                                      // l.StartFlag bits
    home: bytes(home.as_ref().map_or(&[][..], |home| home.as_bytes())),         // empty: the provider looks for itself
  };                                                                            // all fields are set
  let ctx = native(py, unlocked(py, true, || l::Ctx::start_raw(&opts)))?;       // starting L takes a while: let others run
  Py::new(py, Ctx { core: Core::new(ctx, mode == L_EMBED, false) })             // embedded ones are left running at the end
}                                                                               // l.stop is a method of what comes back
/// A new owned value of core's context, as a Python Val.
pub(crate) fn adopt(py: Python<'_>, core: &Arc<Core>, val: Lv) -> PyResult<Py<  // every value a call returns passes here
  Val>> {                                                                       // the pointer has one owner from now on
  let core = core.clone();                                                      // one more reason for the context to live
  Py::new(py, Val { val: Some(val), core, spans: Arc::default(), dropped:       // no view is out yet
    false })                                                                    // the user has not dropped it
}                                                                               // dropping it calls l_drop, later
impl Ctx {                                                                      // short cuts for the methods below
  fn val(&self, py: Python<'_>, val: Lv) -> PyResult<Py<Val>> {                 // as adopt, with this context
    adopt(py, &self.core, val)                                                  // C made it in this context, so nothing is checked
  }                                                                             // a wrong context cannot occur here
  fn made(&self, py: Python<'_>, val: l::Result<Lv>) -> PyResult<Py<Val>> {     // for calls that make one value
    self.val(py, native(py, val)?)                                              // the status first, then the wrapper
  }                                                                             // the raw handle never shows in Python
  fn handle(&self, py: Python<'_>, val: &Val) -> PyResult<l_val> {              // for calls that want C's own number
    native(py, self.core.ctx().require(val.get(py)?))                           // L_ARG for a value of another context
  }                                                                             // valid only while val is borrowed
}                                                                               // what follows is what Python can call
#[pymethods]                                                                    // one method for one call of l.h
impl Ctx {                                                                      // in the order of the header
  /// l_stop. Frees every value, connection and writer of the context;
  /// stopping an embedded context is final. A second stop does nothing.
  /// While a call of the context runs (stop from a callback, a signal
  /// handler or other Python code a call runs) it is l.Busy.
  fn stop(&self, py: Python<'_>) -> PyResult<()> {                              // also the end of a with block
    let core = &self.core;                                                      // the state behind all handles
    if core.owner() { core.queue.drain(); }                                     // first: a destructor in there may stop this context
    if core.stopped() {                                                         // the second stop, or one that was delayed
      core.settle();                                                            // perhaps now the views are gone
      return Ok(());                                                            // no error: with blocks and atexit may both stop
    }                                                                           // still running
    // C's statuses in C's order: another thread's stop, then a call of
    // the context still running.
    if !core.owner() { return checked(py, L_THREAD); }                          // the provider's answer, without asking it
    if core.calls.load(Ordering::Relaxed) != 0 {                                // counted by enter
      return fail(py, L_BUSY, "a call of the context is running");              // it would pull L away from under that call
    }                                                                           // nobody is inside L
    if core.views.load(Ordering::Acquire) == 0 {                                // no numpy array reads L's memory
      let status = core.halt();                                                 // C frees everything now
      let refusal = core.refusal.lock().unwrap_or_else(                         // set only if lPy's guard said no
        PoisonError::into_inner).take();                                        // a later stop starts without it
      return refusal.map_or_else(|| checked(py, status), Err);                  // lPy's exception tells more than l.Busy
    }                                                                           // some view is still out
    // Borrowed views still read the lanes: every use is closed now and
    // the provider stops when the last view ends.
    // lPy's guard runs now, not when the last view ends: a refusal is
    // this stop's, and lPy is closed before the context reads stopped.
    core.release(py)?;                                                          // on error the context goes on as before
    core.held.store(true, Ordering::Release);                                   // whoever ends the last view will stop L
    core.stopped.store(true, Ordering::Release);                                // to the user it is stopped already
    core.settle();                                                              // the guard may have ended the last view: stop now
    Ok(())                                                                      // the memory follows, perhaps a little later
  }                                                                             // the context can be forgotten now
  fn __enter__(slf: Py<Self>) -> Py<Self> { slf }                               // with l.start() as ctx
  fn __exit__(&self, py: Python<'_>, _kind: &Bound<'_, PyAny>,                  // the three arguments say how the block ended
    _error: &Bound<'_, PyAny>, _trace: &Bound<'_, PyAny>,) -> PyResult<()> {    // an exception in the block goes on by itself
    self.stop(py)                                                               // on errors as well
  }                                                                             // None: do not swallow the exception
  /// lPy's stop guard, set once: halt calls it first, on the owner, and
  /// its error (an lPy call into Python is live) refuses the stop.
  fn _on_stop(&self, py: Python<'_>, guard: Py<PyAny>) -> PyResult<()> {        // private: only lPy calls it
    let _call = self.core.enter(py)?;                                           // a stopped context has nothing left to guard
    let Ok(mut slot) = self.core.guard.try_lock() else {                        // taken while a stop runs the hook
      return fail(py, L_BUSY, "L context stop in progress");                    // the hook itself tried to set another
    };                                                                          // the slot is ours
    if slot.is_some() || !self.core.embedded || !guard.bind(py).is_callable() { // one guard, for an L in this process
      return fail(py, L_ARG, "invalid L context guard");                        // an error in lPy, not in user code
    }                                                                           // nothing was set before
    *slot = Some(guard);                                                        // held until a stop succeeds
    Ok(())                                                                      // stop asks it from now on
  }                                                                             // there is no way to take it back
  /// Values dropped on other threads and not yet freed by the owner.
  #[getter]                                                                     // for the package's own tests
  fn _pending(&self) -> usize { self.core.queue.len.load(Ordering::Acquire) }   // 0 after any call by the owner
  /// l_open. ms arguments are C's: 0 the provider default, WAIT_FOREVER
  /// (or None) no bound. flags are C's (None is 0): with INTERRUPT any
  /// handled signal during a reply wait closes the connection, and
  /// Ctrl-C then raises KeyboardInterrupt. WATCH takes fd, watch and
  /// keep_fd (KEEP_FD) only: L calls watch(ctx, host, fd) on its thread
  /// each time fd is readable, under the GIL, with a context that dies
  /// when it returns. None or OK and AGAIN keep the watch, CLOSED ends it
  /// quietly; any other status, or an exception (its text the message),
  /// ends it and L prints the message. Every end closes fd (not with
  /// keep_fd) and drops watch once; a failed open leaves it with the caller.
  #[pyo3(signature = (endpoint, address=None, port=0, user=None,                // 0 means C's default time, None no limit
    password=None, connect_ms=Some(0), io_ms=Some(0), wire=L_AUTO,              // the provider picks the frame format
    flags=None, fd=-1, watch=None, keep_fd=false))]                             // no descriptor, so it closes none
  // Show the endpoint, address, port and user first in Python help.
  // Follow with login, timeout and transport defaults before the watch options.
    #[pyo3(text_signature = "(endpoint, address=None, port=0, user=None, \
        password=None, connect_ms=0, io_ms=0, wire=AUTO, flags=None, \
        fd=-1, watch=None, keep_fd=False)")]                                    // as help() shows them: names, not numbers
  #[allow(clippy::too_many_arguments)]                                          // as many as l_conn_opts has fields
  fn open(&self, py: Python<'_>, endpoint: u32,                                 // u32, as an endpoint of a later l.h must pass
    address: Option<&Bound<'_, PyAny>>, port: u16,                              // a host name, or a path for UDS_PATH
    user: Option<&Bound<'_, PyAny>>, password: Option<&Bound<'_, PyAny>>,       // the login, sent while the connection opens
    connect_ms: Option<i32>, io_ms: Option<i32>, wire: u32, flags: Option<u32>, // milliseconds; bits of l.ConnFlag
    fd: RawFd, watch: Option<Py<PyAny>>, keep_fd: bool,) -> PyResult<Conn> {    // for WATCH only: what to listen to, and whom to call
    let flags = flags.unwrap_or(0) | u32::from(keep_fd) * L_KEEP_FD;            // keep_fd is a friendlier form of one bit
    let wt = endpoint == L_WATCH || watch.is_some();                            // a watch argument alone is enough to judge it as one
    let ctx = self.core.enter(py)?;                                             // every call begins so
    if wt {                                                                     // l.WATCH, or a callback on a wrong endpoint
      // Rust's Watch carries no IPC field: they are C's L_ARG here, as
      // is a watch on another endpoint (its fd stays the caller's).
      let ipc = address.or(user).or(password).is_some() || port != 0            // any argument that only a connection uses
        || endpoint != L_WATCH                                                  // a callback given to an ordinary one
        || (connect_ms, io_ms, wire) != (Some(0), Some(0), L_AUTO);             // times and formats at other than their defaults
      let (Some(watch), false, true, 0) = (watch, ipc, fd >= 0, flags &         // callable, no such argument, a descriptor, no other flag
        !L_KEEP_FD) else {                                                      // INTERRUPT has no meaning for a watch
        return fail(py, L_ARG, "a watch takes fd >= 0, watch, keep_fd");        // one text for all four mistakes
      };                                                                        // the arguments fit together
      let w = Watcher(ManuallyDrop::new(watch));                                // freed under the GIL, wherever the watch ends
      let fire = move |c: &l::Ctx, h: &mut l::Conn<'_>, fd| w.fire(c, h, fd);   // runs on the thread that owns the context
      // SAFETY: the caller lends fd for the watch's life, or gives it to L,
      // which takes it only if the open succeeds: another watch may read it.
      let w = unsafe { if flags & L_KEEP_FD == 0 {                              // C's rule, for all of its refusals
        l::WatchOpts::give_fd(fd, fire)                                         // closed when the watch ends
      } else {                                                                  // keep_fd=True, or the bit in flags
        l::WatchOpts::keep_fd(BorrowedFd::borrow_raw(fd), fire)                 // the caller closes it, after the watch
      } };                                                                      // the options hold the callback now
      let conn = unlocked(py, self.core.owner(), || ctx.open(w));               // registering is quick, but it may take L's lock
      // SAFETY: the Watch is its Conn; the copy is the one that closes.
      let conn = native(py, conn).map(|w| unsafe { ptr::read::<l::Conn<         // on failure the callback is dropped by Rust
        'static>>(&**ManuallyDrop::new(w)) })?;                                 // the wrapper must not close the copy
      return Ok(Conn { conn: Some(conn), core: self.core                        // closing it ends the watch
        .clone(), watch: true });                                               // watch: no query can be sent over it
    }                                                                           // an ordinary connection from here on
    let (address, user, pass) = (blobs(address)?, blobs(user)?, blobs(          // held until C has read them
      password)?);                                                              // an empty one means none given
    let raw = |value: &Option<Bound<'_, PyBytes>>| bytes(value.as_ref()         // the closure keeps the three fields short
      .map_or(&[][..], |value| value.as_bytes()));                              // not given: null and 0
    let opts = l_conn_opts {                                                    // C judges every field, wrong ones too
      size: mem::size_of::<l_conn_opts>() as u32, abi: L_ABI_VERSION, endpoint, // C tells versions of the struct by its size
      address: raw(&address), user: raw(&user), pass: raw(&pass),               // the password is not kept by this layer
      connect_ms: connect_ms.unwrap_or(L_WAIT_FOREVER),                         // None waits without a limit
      io_ms: io_ms.unwrap_or(L_WAIT_FOREVER), wire, port, flags, reserved: 0,   // one wait for a reply, or a send that does not move
      // SAFETY: zero is every watch field's unset value.
      ..unsafe { mem::zeroed() }                                                // fd -1 is not zero, but these are ignored here
    };                                                                          // all other fields are ours
    let conn = unlocked(py, self.core.owner(), || ctx.open_raw(&opts));         // the server may take seconds to answer
    Ok(Conn { conn: Some(native(py, conn)?), core: self.core.clone(),           // the connection holds the context alive
      watch: false })                                                           // queries are allowed
  }                                                                             // close it, or let the last reference go
    /// l_keep: a second owned handle.
    fn keep(&self, py: Python<'_>, val: PyRef<'_, Val>) -> PyResult<Py<Val>> {  // the lanes are shared, the count is not
      let ctx = self.core.enter(py)?;                                           // any thread but the owner is refused by C
      self.made(py, ctx.keep(val.get(py)?))                                     // each of the two must be dropped once
    }                                                                           // a dropped original does not hurt the copy
  /// l_drop. The handle is gone at once; the lanes stay while a borrowed
  /// span still reads them. A dropped value drops again as a no-op.
  fn drop(&self, py: Python<'_>, mut val: PyRefMut<'_, Val>) -> PyResult<()> {  // the wrapper stays, but every use fails
    let _call = self.core.enter(py)?;                                           // a stopped context raises l.Closed instead
    if !self.core.owner() { return checked(py, L_THREAD); }                     // not queued: an explicit drop may fail
    if val.dropped || val.val.is_none() { return Ok(()); }                      // as close and stop: twice is fine
    self.handle(py, &val)?;                                                     // a value of another context is l.ArgError
    val.dropped = true;                                                         // no new view can be made from now on
    if val.spans.load(Ordering::Acquire) == 0 { drop(val.val.take()); }         // else the last view's end frees it
    Ok(())                                                                      // its memory may stay a while
  }                                                                             // Python's del does the same without the checks
  /// l_info: any thread while the value lives.
  fn info(&self, py: Python<'_>, val: PyRef<'_, Val>) -> PyResult<Meta> {       // cheap: L keeps all of it in the header
    let _call = self.core.enter(py)?;                                           // the value must not go while C reads it
    self.handle(py, &val)?;                                                     // checked first, so that the error is the same as C's
    let meta = native(py, val.get(py)?.info())?;                                // no lane is touched
    Ok(Meta { kind: meta.kind, r#type: meta.r#type, attr: meta.attr,            // copied, so it outlives the value
      flags: meta.flags, len: meta.len })                                       // rows for a table, keys for a dictionary
  }                                                                             // l.Meta is a plain record
  /// l_item: element index of a vector or list.
  fn item(&self, py: Python<'_>, seq: PyRef<'_, Val>, index: usize) ->          // an element of a vector or list, by its position
    PyResult<Py<Val>> {                                                         // a value of its own, dropped by itself
    let ctx = self.core.enter(py)?;                                             // only the owner may count up a value
    self.made(py, ctx.item(seq.get(py)?, index))                                // L_RANGE past the end
  }                                                                             // no lane leaves L here
  /// l_atom. value is an int, float, bool, bytes (a guid, char or symbol)
  /// or str (a symbol), as the type's lane takes it.
  #[pyo3(signature = (r#type, value))]                                          // l.Type numbers; no guess from the Python type
  fn atom(&self, py: Python<'_>, r#type: u32, value: &Bound<'_, PyAny>) ->      // dates and times come as counts
    PyResult<Py<Val>> {                                                         // the null is the type's own number
    let ctx = self.core.enter(py)?; let mut lanes = [0_u64; 2];                 // u64, since an atom may need 8 byte alignment
    // SAFETY: two u64 lanes are 16 initialized bytes.
    let raw = unsafe { std::slice::from_raw_parts_mut(lanes.as_mut_ptr()        // the bytes that put fills
      .cast::<u8>(), 16) };                                                     // one lane of any type
    let mut keep = Vec::new();                                                  // a symbol's bytes, until C has copied them
    put(r#type, value, raw, &mut keep)?;                                        // TypeError or OverflowError for a wrong value
    let data = lanes.as_ptr().cast();                                           // any type's lane starts at the first byte
    self.made(py, unsafe { ctx.create(|out, err| l_atom(ctx.raw(), r#type,      // L_TYPE for a type that has no atoms
      data, out, err)) })                                                       // C reads as many bytes as the type has
  }                                                                             // an atom is freed like any other value
  /// l_unbox: the atom's value; type must equal the atom's.
  #[pyo3(signature = (atom, r#type))]                                           // the type is asked for, never guessed
  fn unbox<'py>(&self, py: Python<'py>, atom: PyRef<'_, Val>, r#type: u32)      // any thread may read
    -> PyResult<Bound<'py, PyAny>> {                                            // int, float, bool or bytes
    let ctx = self.core.enter(py)?; let handle = self.handle(py, &atom)?;       // the raw handle is good as long as both live
    let mut lanes = [0_u8; 16]; let out = lanes.as_mut_ptr().cast();            // the widest result is 16 bytes, a guid or a name
    native(py, l::status(|err| unsafe { l_unbox(ctx.raw(), handle, r#type,      // L_TYPE if the atom has another type
      out, err) }))?;                                                           // C writes no more than the type's width
    atom_value(py, r#type, &lanes)                                              // a name is copied before the atom can go
  }                                                                             // the package turns counts into dates
  /// l_array: one copy of data (a buffer, or a sequence of lane values).
  #[pyo3(signature = (r#type, data, attr=L_NONE))]                              // no attribute claimed: L then assumes nothing
  fn array(&self, py: Python<'_>, r#type: u32, data: &Bound<'_, PyAny>,         // a buffer is read in place, a list lane by lane
    attr: u32) -> PyResult<Py<Val>> {                                           // L checks the claim; one that does not hold is an error
    let ctx = self.core.enter(py)?;                                             // owner only: it makes a value
    let val = with_lanes(py, r#type, data, |lanes| native(py, unsafe {          // C runs with the lanes lent to it
      ctx.create(|out, err| l_array(ctx.raw(), lanes, attr, out, err))          // L_ENGINE if attr does not hold for the data
    }))?;                                                                       // the loan ended here, L has its copy
    self.val(py, val)                                                           // as a Python object
  }                                                                             // changing data later does not change it
  /// l_span. Borrowed: a read-only memoryview valid while vec lives (it
  /// holds vec). owned=True: a Lease taking the lanes; vec is retired.
  /// A watch fire's lanes end with the fire: span there is COPY (read).
  #[pyo3(signature = (vec, r#type, owned=false))]                               // lending is the default: nothing to release by hand
  fn span<'py>(&self, py: Python<'py>, vec: &Bound<'py, Val>, r#type: u32,      // no copy in either case
    owned: bool,) -> PyResult<Bound<'py, PyAny>> {                              // vec stays usable after a loan, not after a transfer
    let ctx = self.core.enter(py)?;                                             // a stopped context has no lanes to lend
    if self.core.fire {                                                         // L frees its values when the callback returns
      return fail(py, L_COPY, "a watch fire's lanes end with it: read")         // the package then falls back to read
    }                                                                           // ordinary values live as long as their handle
    let val = vec.try_borrow()?; let handle = self.handle(py, &val)?;           // the type and the owner are for C to judge
    drop(val);                                                                  // a transfer below needs the only borrow
    let format = lane(r#type).map_or(c"B", |(_, format)| format);               // C refuses such a type, so B is never seen
    if owned {                                                                  // the caller wants to outlive vec without holding it
      let mut val = vec.try_borrow_mut()?;                                      // RuntimeError while another call uses vec
      if val.spans.load(Ordering::Acquire) != 0 {                               // a view reads the lanes that would move away
        return fail(py, L_COPY, "vector cannot be transferred");                // vec and its views stay as they are
      }                                                                         // nobody else reads the lanes
      let mut lease = ptr::null();                                              // C fills it in only on success
      native(py, l::status(|err| unsafe { l_span(ctx.raw(), handle,             // L_COPY as well for a shared or compressed vector
        r#type, ptr::null_mut(), &mut lease, err) }))?;                         // a lease and a plain span exclude each other
      // The provider retired the handle; the lease owns the lanes.
      mem::forget(val.val.take());                                              // its number means nothing to C now
      val.dropped = true;                                                       // get answers l.ArgError from now on
      // SAFETY: an L_OK transfer hands over one live lease.
      let span = unsafe { (*lease).span };                                      // copied out; the lanes stay where they are
      return lanes::object(py, Span::new(span, format, false, lease, None));    // dropping the exporter releases the lease
    }                                                                           // below, vec keeps its lanes
    let mut span = MaybeUninit::<l_slice>::uninit();                            // C writes it whole or not at all
    native(py, l::status(|err| unsafe { l_span(ctx.raw(), handle, r#type,       // L_COPY if they are compressed, or names: use read
      span.as_mut_ptr(), ptr::null_mut(), err) }))?;                            // null: no transfer is asked for
    // SAFETY: L_OK initialized the slice.
    let span = unsafe { span.assume_init() };                                   // pointer, count and type
    let spans = vec.try_borrow()?.spans.clone();                                // the exporter counts itself out through it
    spans.fetch_add(1, Ordering::AcqRel);                                       // ctx.drop(vec) now waits for the view
    let keep = Some(vec.clone().into_any().unbind());                           // vec itself cannot be collected either
    let mut span = Span::new(span, format, false, ptr::null(), keep);           // read-only: values in L never change
    span.spans = Some(spans);                                                   // counted down when the exporter goes
    span.pin(&self.core);                                                       // stop frees L's memory only after it
    let owner = lanes::object(py, span)?;                                       // the C object that a view needs behind it
    Ok(PyMemoryView::from(&owner)?.into_any())                                  // the usual Python type, with cast and tolist
  }                                                                             // numpy.asarray of it copies nothing
  /// l_read: len lanes from off, as bytes, or into out, a writable buffer,
  /// which is returned. Symbols come back as a list of bytes; they have no
  /// fixed-width lanes to write, so out with L_SYM is L_ARG.
  #[pyo3(signature = (vec, off, r#type, len, out=None))]                        // a bytes object unless the caller brings memory
  fn read<'py>(&self, py: Python<'py>, vec: PyRef<'_, Val>, off: usize,         // works for compressed vectors too
    r#type: u32, len: usize, out: Option<&Bound<'py, PyAny>>,                   // out must hold len lanes, or more
  ) -> PyResult<Bound<'py, PyAny>> {                                            // out itself, or a new object
    let ctx = self.core.enter(py)?; let handle = self.handle(py, &vec)?;        // any thread may read, so C need not check the owner
    let read = |data: *mut c_void, len: usize| l::status(|err| unsafe {         // all three destinations use the same call
      l_read(ctx.raw(), handle, off, r#type, len, data, err) });                // L_RANGE before the first byte is written
    let width = lane(r#type).map(|(width, _)| width);                           // None: C will refuse the type
    if r#type == L_SYM {                                                        // pointers into L are no use to Python
      if out.is_some() {                                                        // a caller with a numpy array, perhaps
        return fail(py, L_ARG, "out takes lanes; symbols are a list");          // before anything is read
      }                                                                         // a list is made for them
      // Room, not records: C judges len (L_RANGE) before it writes.
      let mut names = Vec::<l_bytes>::new();                                    // one pointer and length for each
      if names.try_reserve_exact(len).is_err() {                                // a huge len must not abort the process
        return fail(py, L_LIMIT, "no room for len symbol records");             // the same error as for a buffer that is too large
      }                                                                         // there is room for all of them
      native(py, read(names.as_mut_ptr().cast(), len))?;                        // C checks off and len against the vector
      // SAFETY: L_OK wrote len records.
      unsafe { names.set_len(len) };                                            // now they are records, not just room
      let list = list_of(py, names.len())?;                                     // the package decodes them if asked to
      for (at, name) in names.into_iter().enumerate() {                         // in order
        fill_list(&list, at, copied(py, symbol(name))?.into_any());             // copied while the value is borrowed
      }                                                                         // every place is filled
      return Ok(list.into_any());                                               // bytes, whatever a name holds
    }                                                                           // all other types have a fixed width
    let (width, len) = match width {                                            // the number of bytes to make room for
      Some(width) => (width, len),                                              // the lanes that the caller asked for
      None if r#type == l::sys::L_ANY => return fail(py, L_TYPE,                // C would read a list's items
        "vector type mismatch"),                                                // which are no lanes: l.to_py or item
      None => (0, 0),                                                           // ask for nothing: only the error matters
    };                                                                          // one call for good and bad types
    let Some(need) = len.checked_mul(width) else {                              // a wrong len may be near 2^64
      return fail(py, L_LIMIT, "len lanes overflow the address space");         // bytes would raise something less clear
    };                                                                          // need fits a usize
    if let Some(out) = out {                                                    // no new memory: a loop can reuse its buffer
      let into = |base: *mut u8, size: usize, _: usize, _: &[u8]| {             // item size and format may be anything
        if size < need {                                                        // C cannot see how much room there is
          return fail(py, L_ARG, "out is smaller than len lanes");              // nothing was written
        }                                                                       // a longer one keeps its tail
        native(py, read(base.cast(), len))                                      // straight into the caller's array
      };                                                                        // what lend does with the buffer
      view_buffer::lend(py, out, true, into)??;                                 // outer error: no buffer to write to, or C's; inner: no buffer protocol at all
      return Ok(out.clone());                                                   // so that the call can stand in an expression
    }                                                                           // no destination: make one
    // C refuses a len past the vector's end before it writes, so the
    // vector's own size is room enough, however absurd len is.
    let room = need.min(vec.get(py)?.info().map_or(0, |meta| meta.len as usize  // 0 only if C will refuse the handle as well
      * width));                                                                // equal to need whenever the read succeeds
    let lanes = PyBytes::new_with(py, room, |data| native(py, read(data         // filled in place, before anyone else sees it
      .as_mut_ptr().cast(), len)))?;                                            // L_RANGE leaves data as it is
    Ok(lanes.into_any())                                                        // immutable, and L is no longer involved
  }                                                                             // numpy.frombuffer can wrap it
  /// l_list: a general list of the items, which stay the caller's.
  fn list(&self, py: Python<'_>, items: &Bound<'_, PyAny>) -> PyResult<Py<      // any iterable: a wrong __len__ sizes nothing
    Val>> {                                                                     // L holds each item once more
    let given = self::items(items)?.map(|item| Ok(item?.extract::<              // before enter, as the iterator may run Python that stops L
      PyRef<'_, Val>>()?)); let items = gather(given)?;                         // the items may have different types, but each is an l.Val
    let ctx = self.core.enter(py)?;                                             // a list belongs to one context
    let items = gather(items.iter().map(|item| item.get(py)))?;                 // a dropped item is found before C is called; borrowed: all stay as they are
    self.made(py, ctx.list(&items))                                             // l_list checks that they belong to it
  }                                                                             // the caller drops its items when it likes
  /// l_dict: keys!vals.
  fn dict(&self, py: Python<'_>, keys: PyRef<'_, Val>, vals: PyRef<'_, Val>)    // a table on each side makes a keyed table
    -> PyResult<Py<Val>> {                                                      // both may be of any vector type
    let ctx = self.core.enter(py)?;                                             // only the owner makes values
    self.made(py, ctx.dict(keys.get(py)?, vals.get(py)?))                       // L_RANGE when the lengths differ
  }                                                                             // L holds both parts, the caller too
  /// l_parts: (keys, values), (key table, value table), (names, columns)
  /// or (domain, codes), both owned.
  fn parts(&self, py: Python<'_>, value: PyRef<'_, Val>) -> PyResult<(Py<       // the inverse of dict, table and enums
    Val>, Py<Val>)> {                                                           // two values, each dropped by itself
    let ctx = self.core.enter(py)?;                                             // the parts are counted up on the owner
    let (first, second) = native(py, ctx.parts(value.get(py)?))?;               // L_TYPE for an atom or a plain vector
    Ok((self.val(py, first)?, self.val(py, second)?))                           // if the second fails, the first is dropped
  }                                                                             // no column is copied
  /// l_table: fields are (name, column) pairs or a dict; the first keys
  /// are key columns.
  #[pyo3(signature = (fields, keys=0))]                                         // a plain table unless keys says otherwise
  fn table(&self, py: Python<'_>, fields: &Bound<'_, PyAny>, keys: usize) ->    // a list of pairs may repeat a name, a dict not
    PyResult<Py<Val>> {                                                         // names in the order given
    let ctx = self.core.enter(py)?;                                             // the columns must be this context's
    let fields = match fields.cast::<PyDict>() {                                // both forms become one iterable of pairs
      Ok(dict) => dict.items().into_any(),                                      // in the order of insertion
      Err(_) => fields.clone(),                                                 // a list, or a generator such as zip
    };                                                                          // a mapping of another kind fails at the first pair
    let pairs = gather(items(&fields)?.map(|pair| {                             // the names stay alive in pairs
      let (name, col) = pair?.extract::<(Bound<'_, PyAny>, PyRef<'_, Val>)>()?; // TypeError for a column that is no l.Val
      Ok((blob(&name)?, col))                                                   // names as bytes, since C counts them
    }))?;                                                                       // the first bad pair ends it
    let columns = gather(pairs.iter().map(|(name, col)| Ok((name.as_bytes(),    // now only borrows, as C wants them
      col.get(py)?))))?;                                                        // l.ArgError for a dropped column
    self.made(py, ctx.table(&columns, keys))                                    // C checks the lengths of the columns
  }                                                                             // the columns are shared, not copied
  /// l_field: the named column of a table.
  fn field(&self, py: Python<'_>, table: PyRef<'_, Val>, name: &Bound<'_,       // no copy, however long the column is
    PyAny>) -> PyResult<Py<Val>> {                                              // L_MISSING when there is no such name
    let ctx = self.core.enter(py)?;                                             // the column's count goes up
    self.made(py, ctx.field(table.get(py)?, blob(name)?.as_bytes()))            // the text is not kept
  }                                                                             // the column lives on without the table
  /// l_enums: an enum vector over the global symbol list name names
  /// (str or bytes); codes are int32 lanes (a buffer or a sequence),
  /// INT32_MIN for null.
  #[pyo3(signature = (name, codes, attr=L_NONE))]                               // attr: the codes' claim, proved at the mint
  fn enums(&self, py: Python<'_>, name: &Bound<'_, PyAny>, codes: &Bound<'_,    // name: str or bytes; codes: int32 lanes
    PyAny>, attr: u32) -> PyResult<Py<Val>> {                                   // one Val owned by this ctx
    let ctx = self.core.enter(py)?;                                             // a client has no named lists: L_UNSUPPORTED
    let name = blob(name)?;                                                     // a Val is no name: TypeError here
    let val = with_lanes(py, L_I32, codes, |codes| native(py, unsafe {          // codes borrowed as int32 lanes for the call
      ctx.create(|out, err| l_enums(ctx.raw(), bytes(name.as_bytes()),          // l_enums mints over the named global
        codes.data.cast(), codes.len, attr, out, err)) }))?;                    // the claim and the codes, as given
    self.val(py, val)                                                           // its domain is the list called name
  }                                                                             // parts gives back the domain and the codes
  /// l_dumps: the value's IPC frame as a byte vector Val.
  #[pyo3(signature = (val, wire=L_AUTO))]                                       // AUTO is the classic frame here
  fn dumps(&self, py: Python<'_>, val: PyRef<'_, Val>, wire: u32) ->            // for a file or another transport
    PyResult<Py<Val>> {                                                         // a value, so that span can lend its bytes
    let ctx = self.core.enter(py)?; let val = self.handle(py, &val)?;           // the value is read, not changed
    self.made(py, unsafe { ctx.create(|out, err| l_dumps(ctx.raw(), val,        // the frame lies in memory of L
      wire, out, err)) })                                                       // L_V4 only for a reader that knows it
  }                                                                             // written to a socket, L would understand it
  /// l_loads: a value from an IPC frame (any bytes-like buffer).
  fn loads(&self, py: Python<'_>, data: &Bound<'_, PyAny>) -> PyResult<Py<      // also a memoryview or an mmap
    Val>> {                                                                     // all of it lies in L's own memory
    let ctx = self.core.enter(py)?;                                             // loading makes a value
    let val = with_lanes(py, L_BYTE, data, |frame| native(py, unsafe {          // a bytearray cannot be resized while C reads it
      ctx.create(|out, err| l_loads(ctx.raw(), l_bytes { data: frame.data       // a damaged frame is an error, not a crash
        .cast(), len: frame.len }, out, err)) }))?;                             // C checks the header against this length
    self.val(py, val)                                                           // any type: the frame decides
  }                                                                             // data may be freed or changed now
  /// l_build: a writer of spec, an l.Spec (type, attr, mode, len); FIXED
  /// takes len and reports its grain, STREAM appends on the owner.
  fn build(&self, py: Python<'_>, spec: (u32, u32, u32, usize)) -> PyResult<    // the tuple comes from l.Spec
    Writer> {                                                                   // it raises if the type has no lanes
    let ctx = self.core.enter(py)?; let (r#type, attr, mode, len) = spec;       // the four are judged together by C
    let spec = l_spec { r#type, attr, mode, len };                              // the struct has only these fields
    let writer = native(py, ctx.build_raw(spec))?;                              // all of len's memory, for a fixed one
    Ok(Writer { writer: Some(writer), core: self.core.clone(), r#type })        // the type is kept: C does not tell it later
  }                                                                             // dropped unsealed, it leaves no value behind
  fn __repr__(&self) -> String {                                                // for a person at a prompt
    let state = if self.core.stopped() { "stopped" } else { "live" };           // stopped as Python sees it, not yet C
    let mode = if self.core.embedded { "EMBED" } else { "CLIENT" };             // a watch callback's context is embedded too
    format!("l.Ctx({mode}, {state})")                                           // not a call that would make another one
  }                                                                             // it works after stop, unlike the methods
  /// l_fill: fn gets one writable memoryview of len zeroed lanes, once, on
  /// this thread. The view ends when fn returns, kept or not. An exception
  /// in fn is the call's status (an l.Error's own, else CALLBACK) and
  /// message. C applies the attribute to the lanes fn wrote (p# rebuilds
  /// them into a new vector); one that does not hold raises, and the lanes
  /// go with the value C hands back. A buffer made from the view that
  /// outlives fn fails fn with CALLBACK, before C applies the attribute:
  /// the value C hands back then keeps the lanes, and no caller gets it.
  #[pyo3(signature = (r#type, len, attr, r#fn))]                                // attr has no default: the caller must decide
  fn fill(&self, py: Python<'_>, r#type: u32, len: usize, attr: u32, r#fn:      // r#: fn is a word of Rust
    &Bound<'_, PyAny>) -> PyResult<Py<Val>> {                                   // the one way to fill L's memory without a copy
    let ctx = self.core.enter(py)?;                                             // fn may use the context, but cannot stop it
    let format = lane(r#type).map_or(c"B", |(_, format)| format);               // fn is never called for a type without lanes
    let (mut cause, mut held) = (None, None);                                   // fn's exception, and a buffer that lives on
    let result = ctx.fill_raw(r#type, len, attr, |data, len| {                  // C calls the closure once, on this thread
      let size = lane(r#type).map_or(1, |(width, _)| width) * len;              // in bytes; C has made room for them, so it can't wrap
      let mut run = || -> PyResult<bool> {                                      // true: a buffer still reads or writes the lanes
        // L frees a fire's lanes when the callback returns, and nothing
        // can wait for a buffer there: fn gets Python's memory, L a copy.
        let own = self.core.fire.then(|| PyByteArray::new_with(py, size, |_|    // zeroed, as L's lanes are
          Ok(()))).transpose()?;                                                // MemoryError
        let lent = own.as_ref().map_or(data.cast(), |own| own.data());          // what fn writes to
        let span = l_slice { r#type, len, data: lent.cast() };                  // no lane is set but to zero
        let keep = own.clone().map(|own| own.into_any().unbind());              // a buffer that lives on keeps it
        let span = Span::new(span, format, true, ptr::null(), keep);            // writable only here
        let object = lanes::object(py, span)?;                                  // the memoryview takes its lanes from it
        let view = PyMemoryView::from(&object)?;                                // a view can be released while others hold it
        let called = run(r#fn, (&view,));                                       // its return value has no meaning
        if let Err(error) = &called {                                           // the lanes must be let go on this path too
          // fn's finished frames still hold the view: clear them.
          // Their failure is reported, never a reason to skip the
          // release below while a buffer may still read the lanes.
          let trace = error.traceback(py);                                      // its frames are what may hold the view
          if let Err(failed) = py.import("traceback").and_then(|tb| {           // a function of the standard library
            method(&tb, "clear_frames", (trace,)) }) {                          // a running frame, such as our caller's, is kept
            failed.write_unraisable(py, Some(&view));                           // told on stderr, as from a finalizer
          }                                                                     // the failure of fn is still the one to raise
        }                                                                       // the frames have let go, if they could
        // The view ends with fn, kept or not; only a buffer made
        // from it (a NumPy array, a slice) can still hold the lanes.
        let _ = method(&view, "release", ());                                   // it fails while a NumPy array still uses the view
        lanes::close(&object);                                                  // even a hidden exporter gives no new view
        if lanes::exports(&object) == 0 {                                       // the usual end
          if own.is_some() { unsafe { ptr::copy_nonoverlapping(lent,            // SAFETY: both have size bytes, and nobody else has them
            data.cast(), size) } }                                              // C looks at its own lanes next
          return called.map(|_| false);                                         // with fn's own error if any
        }                                                                       // else something still reads or writes them
        if own.is_none() { held = Some(object); }                               // L's lanes must live on with it; Python's do by themselves
        cause = called.err();                                                   // fn may have failed as well
        Ok(true)                                                                // the call fails, but nothing is freed
      };                                                                        // every way out of fn has been looked at
      match run() {                                                             // back to a status for C
        Ok(false) => Ok(()),                                                    // C applies the attribute next
        Ok(true) => Err(l::Error::new(L_CALLBACK,                               // it could write into a value that is published
          "a buffer made from the fill view outlived fn")),                     // the name of the argument tells the user where
        Err(error) => {                                                         // fn raised, or no view could be made
          let status = callback_error(py, &error);                              // its text goes through C and back
          cause = Some(error);                                                  // kept as an object, with its traceback
          Err(status)                                                           // C now skips the attribute
        }                                                                       // C gets the status of l.Error, or CALLBACK
      }                                                                         // C goes on from here
    });                                                                         // C has called fn, or refused before that
    let (error, kept) = match result {                                          // kept: the value that C hands back on failure
      Ok(val) => return self.val(py, val),                                      // all went well
      Err(failed) => failed,                                                    // a value may come with the error
    };                                                                          // the rest is for failures
    // C hands the lanes back: a held buffer keeps them, else they go.
    // With no Val to keep them (MemoryError) they leak, unfreed under
    // the buffer until the context stops.
    if let (Some(object), Some(val)) = (&held, kept) {                          // else the value drops by itself, on the owner
      let (val, core) = (ManuallyDrop::new(val), self.core.clone());            // if an allocation fails, it must not be freed
      let empty = Val { val: None, core, spans: Arc::default(), dropped:        // an empty shell first: making it can fail
        false };                                                                // the shell counts as live
      let holder = Py::new(py, empty)?;                                         // on failure val leaks, as described
      holder.borrow_mut(py).val = Some(ManuallyDrop::into_inner(val));          // from here on Python frees it
      lanes::keep(object, &self.core, holder.bind(py));                         // the buffer now holds the value it wrote to
    }                                                                           // nothing else has the lanes
    Err(callback_raise(py, error, cause))                                       // fn's exception, or a new l.Error
  }                                                                             // the caller never sees a half made value
  /// l_pfor: fn(begin, end) once per grain-sized range, on pool threads.
  /// Each call holds the GIL, so Python code runs one range at a time; a
  /// callback that releases the GIL (a NumPy kernel) runs in parallel. The
  /// first failure stops scheduling and is raised.
  #[pyo3(signature = (len, grain, r#fn))]                                       // grain: the most rows that one call gets
  fn pfor(&self, py: Python<'_>, len: usize, grain: usize, r#fn: Py<PyAny>)     // for numpy kernels, which let go of the GIL
    -> PyResult<()> {                                                           // fn returns nothing: it writes to shared memory
    let ctx = self.core.enter(py)?; let first = Mutex::new(None::<PyErr>);      // the first exception of any thread
    let work = |range: Range<usize>| Python::attach(|py| {                      // on a pool thread, or on this one
      let args = (range.start, range.end);                                      // fn's two arguments
      run(r#fn.bind(py), args).map(drop).map_err(|error| {                      // a result other than None is ignored
        let status = callback_error(py, &error);                                // C needs a number at once
        first.lock().unwrap_or_else(PoisonError::into_inner)                    // other workers may fail at the same time
          .get_or_insert(error);                                                // later exceptions are dropped
        status                                                                  // C stops handing out ranges
      })                                                                        // no exception: the range is done
    });                                                                         // the same closure on every thread
    let result = unlocked(py, self.core.owner(), || ctx.pfor(len, grain, work));// the workers need the GIL that we hold
    let cause = first.into_inner().unwrap_or_else(PoisonError::into_inner);     // all workers have returned
    result.map_err(|error| callback_raise(py, error, cause))                    // with the traceback from the worker
  }                                                                             // on success every range ran once
}                                                                               // the module functions make contexts
/// A connection of a context. Values it returns outlive it.
#[pyclass(module = "l")]                                                        // one socket, or the L in this process
pub struct Conn {                                                               // made by Ctx.open only
  conn: Option<l::Conn<'static>>, core: Arc<Core>, watch: bool,                 // watch: no socket, and recv has another meaning
}                                                                               // conn is None once it was closed
// SAFETY: calls pass the raw handle to the provider, which checks the
// owner; close and drop run on the owner or queue for it.
unsafe impl Send for Conn {}                                                    // pyo3 wants it, though most calls stay on one thread
unsafe impl Sync for Conn {}                                                    // a second thread is refused by C, not here
impl Conn {                                                                     // shared by the calls below
  fn raw(&self, py: Python<'_>) -> PyResult<(Entered<'_>, Sendable<*mut         // the guard and the pointer travel together
    l_conn>)> {                                                                 // Sendable, to cross into the region without the GIL
    let ctx = self.core.enter(py)?;                                             // a stopped context closed its connections
    match &self.conn {                                                          // closed by hand, or not
      Some(conn) => Ok((ctx, Sendable(conn.raw()))),                            // the server may still have gone away
      None => fail(py, L_CLOSED, "IPC connection closed"),                      // the same class as for a lost peer
    }                                                                           // C may call this an error of its own later
  }                                                                             // the pointer is good while self is borrowed
  fn args(&self, py: Python<'_>, args: &Bound<'_, PyTuple>) -> PyResult<Vec<    // for call and send
    l_val>> {                                                                   // raw handles: args keeps the values alive
    let ctx = self.core.ctx();                                                  // counted already by the caller's guard
    args.iter().map(|arg| {                                                     // in the order that q's function takes them
      let arg = arg.cast::<Val>()?.borrow();                                    // plain Python objects are for query to convert
      native(py, ctx.require(arg.get(py)?))                                     // a value must be of the connection's context
    }).collect()                                                                // stops at the first bad one
  }                                                                             // none of them is consumed
  /// A reply wait ended by a signal closes the connection (INTERRUPT);
  /// Python's handler then runs, so Ctrl-C raises KeyboardInterrupt.
  fn reply(&self, py: Python<'_>, result: l::Result<Lv>) -> PyResult<Py<Val>> { // the last step of eval, call and recv
    match result {                                                              // the server's own errors are L_REMOTE
      Ok(val) => adopt(py, &self.core, val),                                    // it lies in memory of this context
      Err(error) => {                                                           // which exception should the user see
        // Run Python's handler before any Python code builds the
        // error, so a Ctrl-C surfaces here and not inside it.
        let signal = (error.status == l::Status::CLOSED)                        // a signal closes the wait, and so does a lost peer
          .then(|| py.check_signals().err()).flatten();                         // None if no handler raised
        let error = raise(py, error);                                           // l.Closed, l.RemoteError or another
        match signal {                                                          // Ctrl-C matters more than the lost connection
          Some(signal) => {                                                     // KeyboardInterrupt, as a rule
            signal.set_cause(py, Some(error));                                  // the traceback shows both
            Err(signal)                                                         // the connection stays closed
          }                                                                     // no handler raised, or no signal came
          None => Err(error),                                                   // the provider's status and text
        }                                                                       // no more than one exception
      }                                                                         // the reply is lost in any case
    }                                                                           // one reply for one request
  }                                                                             // the caller returns it as it is
}                                                                               // private: not seen from Python
#[pymethods]                                                                    // the calls on one connection
impl Conn {                                                                     // none may be used from two threads at once
  /// l_eval: counted source (str or bytes).
  fn eval(&self, py: Python<'_>, source: &Bound<'_, PyAny>) -> PyResult<Py<     // q source; its value comes back
    Val>> {                                                                     // not converted: see query
    let (ctx, conn) = self.raw(py)?; let source = blob(source)?;                // str goes out as UTF-8
    let text = Sendable(bytes(source.as_bytes()));                              // the source lives in this frame
    let result = unlocked(py, self.core.owner(), || unsafe {                    // the server may work for minutes
      let (conn, text) = (conn, text);                                          // take both wrappers whole, as their fields are not Send
      ctx.create(|out, err| l_eval(conn.0, text.0, out, err))                   // a reply that fails to load is an error
    });                                                                         // back with the GIL
    self.reply(py, result)                                                      // a value, or the exception that fits
  }                                                                             // q's :: comes back as a value too
  /// l_call: target is a name (str or bytes) or a callable Val.
  #[pyo3(signature = (target, *args))]                                          // no keywords: q has none
  fn call(&self, py: Python<'_>, target: &Bound<'_, PyAny>, args: &Bound<       // the arguments cross as values, not as text
    '_, PyTuple>) -> PyResult<Py<Val>> {                                        // the function's result
    let (ctx, conn) = self.raw(py)?;                                            // checked before any argument is
    let (name, function) = match target.cast::<Val>() {                         // text: the server looks the name up
      Ok(function) => (None, native(py, ctx.require(function.borrow()           // a lambda or projection held here, for l.HOST only
        .get(py)?))?),                                                          // C reads it while the borrow lives
      Err(_) => (Some(blob(target)?), 0),                                       // 0 is no value, so C takes the text
    };                                                                          // one of the two is always empty
    let target = Sendable(l_target { text: bytes(name.as_ref().map_or(          // the empty text beside a function
      &[][..], |name| name.as_bytes())), r#fn: function });                     // name owns the bytes until the call returns
    let args = self.args(py, args)?;                                            // checked before the server sees anything
    let result = unlocked(py, self.core.owner(), || unsafe {                    // the same wait as in eval
      let (conn, target) = (conn, target);                                      // whole wrappers again, not their fields
      ctx.create(|out, err| l_call(conn.0, target.0, args.as_ptr(), args        // a whole frame over IPC, or a plain call inside L
        .len(), out, err))                                                      // at most eight, else L_RANGE
    });                                                                         // args may be dropped by others only now
    self.reply(py, result)                                                      // the server's error keeps its text
  }                                                                             // one reply, however many arguments
  /// l_send: an async call of name; returns once written.
  #[pyo3(signature = (name, *args))]                                            // a lambda cannot be sent, only named
  fn send(&self, py: Python<'_>, name: &Bound<'_, PyAny>, args: &Bound<'_,      // for an update that needs no answer
    PyTuple>) -> PyResult<()> {                                                 // success says nothing about the far side
    let (_call, conn) = self.raw(py)?; let name = blob(name)?;                  // a stopped context or closed connection ends here
    let text = Sendable(bytes(name.as_bytes()));                                // name keeps the bytes until C has written them
    let args = self.args(py, args)?;                                            // the server gets values, as in call
    native(py, unlocked(py, self.core.owner(), || {                             // a full socket blocks until the peer reads
      let (conn, text) = (conn, text);                                          // the closure takes both by value
      l::status(|err| unsafe { l_send(conn.0, text.0, args.as_ptr(), args       // written to the socket before it returns
        .len(), err) })                                                         // there is no reply to wait for
    }))                                                                         // a failed write closes the connection
  }                                                                             // an error in the function shows on the server
  /// l_recv: one async message. ms: None, 0 or WAIT_FOREVER wait forever,
  /// NO_WAIT polls (l.Again), > 0 is a deadline (l.Timeout). A signal
  /// runs Python's handler and the wait resumes. On a WATCH it is the pump,
  /// one pass of L's fd loop: True if anything fired, False at TIMEOUT or
  /// AGAIN (BUSY inside a fire).
  #[pyo3(signature = (ms=None))]                                                // waits for good, as a feed handler does
  fn recv(&self, py: Python<'_>, ms: Option<i32>) -> PyResult<Py<PyAny>> {      // a value on a connection, True or False on a watch
    let (ctx, conn) = self.raw(py)?; let ms = ms.unwrap_or(L_WAIT_FOREVER);     // None is the same as WAIT_FOREVER
    let begun = Instant::now();                                                 // ms counts from here, over all passes
    if self.watch {                                                             // made by l.WATCH: there is nothing to receive
      // Passes of 1 s at most, as below, and Python's handlers between them.
      let mut wait = if matches!(ms, 0 | L_WAIT_FOREVER) { 1000 } else {        // no bound: pass after pass
        ms.min(1000) };                                                         // NO_WAIT is below 0 and stays as it is
      let fired = loop {                                                        // passes until something fires or time is up
        let (mut out, conn) = (0, Sendable(conn.0));                            // out stays 0: a watch gives no value
        let fired = unlocked(py, self.core.owner(), || l::status(|err| {        // other threads run while L waits
          let conn = conn;                                                      // the wrapper moves in, not the bare pointer
          unsafe { l_recv(conn.0, wait, &mut out, err) }                        // runs the callbacks inside, which take the GIL
        }));                                                                    // the callbacks have returned
        py.check_signals()?;                                                    // KeyboardInterrupt ends the pump, not the watch
        match fired {                                                           // did anything happen in this pass
          Err(e) if matches!(e.status.as_raw(), L_TIMEOUT | L_AGAIN) => {       // the end of a pass, or a signal: no failure
            if ms > 0 { wait = (ms as u128).saturating_sub(                     // what is left of ms, however often signals come
              begun.elapsed().as_millis()).min(1000) as i32; }                  // 0: all of it is over
            if wait == 0 || ms == L_NO_WAIT { break false }                     // nothing fired in the caller's own limit
          }                                                                     // else another pass
          fired => break native(py, fired).map(|()| true)?,                     // a failed callback ends its own watch only: the pass counts as fired
        }                                                                       // a pass of ours ended: go on
      };                                                                        // true or false for the caller
      return Ok(PyBool::new(py, fired).to_owned().into_any().unbind());         // the shared True or False
    }                                                                           // below, a message is expected
    loop {                                                                      // left only with a message, an error or a timeout
      // Passes of 1 s at most: a signal that another thread takes, or that
      // lands just before the wait, ends none, and its handler runs between.
      let left = if ms <= 0 { 1000 } else {                                     // no deadline: pass after pass
        (ms as u128).saturating_sub(begun.elapsed().as_millis())                // what is left, however often signals come
      };                                                                        // without a deadline this never reaches zero
      if left == 0 {                                                            // the deadline has passed
        return fail(py, L_TIMEOUT, "no message within ms");                     // it may still come: call again
      }                                                                         // at least one more pass is due
      let left = if ms < L_WAIT_FOREVER { ms } else { left.min(1000) as i32 };  // one poll, or a value the provider refuses
      let conn = Sendable(conn.0);                                              // a new wrapper for each pass
      let result = unlocked(py, self.core.owner(), || unsafe {                  // a pass sleeps in the kernel
        let conn = conn;                                                        // only the wrapper is Send
        ctx.create(|out, err| l_recv(conn.0, left, out, err))                   // one message, already taken from the socket
      });                                                                       // nothing, a message or a failure
      match result {                                                            // only the first of them goes on
        Err(error) if matches!(error.status.as_raw(), L_AGAIN | L_TIMEOUT)      // a signal, or the end of this pass
          && ms != L_NO_WAIT => py.check_signals()?,                            // another pass, unless a handler raised
        result => return self.reply(py, result).map(Py::into_any),              // the message as the peer sent it
      }                                                                         // a poll never comes back here
    }                                                                           // every way out is above
  }                                                                             // messages keep their order
  /// recv on a WATCH under the name feed loops read; UNSUPPORTED elsewhere.
  #[pyo3(signature = (ms=L_WAIT_FOREVER))]                                      // without an end, as a loop wants it
  fn pump(&self, py: Python<'_>, ms: i32) -> PyResult<Py<PyAny>> {              // may run callbacks before it returns
    if !self.watch {                                                            // a mistaken pump would swallow a message
      return fail(py, L_UNSUPPORTED, "pump is recv on a watch");                // names the call to use instead
    }                                                                           // a real watch
    self.recv(py, Some(ms))                                                     // the same waits and results
  }                                                                             // while c.pump() is a whole feed loop
  /// Layer 2: eval src, or call it with args (each through l.from_py), and
  /// convert the reply with l.to_py(reply, format). format is checked first.
  #[pyo3(signature = (src, *args, format=None))]                                // only values and names come before the star
  fn query<'py>(slf: &Bound<'py, Self>, src: &Bound<'py, PyAny>, args: &Bound<  // what most programs use instead of eval and call
    'py, PyTuple>, format: Option<&Bound<'py, PyAny>>) -> PyResult<Bound<       // numpy, arrow and so on; None is plain Python
    'py, PyAny>> {                                                              // whatever the format makes
    let py = slf.py(); let Ok(this) = slf.try_borrow() else {                   // fails while a close is running
      return held(py, None);                                                    // close holds it, and its owner is asking
    };                                                                          // the borrow must not last: _query uses slf again
    let ctx = Py::new(py, Ctx { core: this.core.clone() })?;                    // the conversion needs the context itself
    drop(this);                                                                 // from here on nothing of ours is locked
    run(&py.import("l")?.getattr("_query")?, (slf, ctx, src, args, format))     // written in Python, since it handles Python types
  }                                                                             // the raw reply is dropped inside
  /// l_sock: the descriptor, lent for readiness only.
  fn sock(&self, py: Python<'_>) -> PyResult<c_int> {                           // for a program that waits on many sockets
    let (_call, conn) = self.raw(py)?; let mut fd: c_int = -1;                  // -1 is no descriptor, should C ever fail to set it
    native(py, l::status(|err| unsafe { l_sock(conn.0, &mut fd, err) }))?;      // owner only, as the other calls
    Ok(fd)                                                                      // never read from it, and never close it
  }                                                                             // it dies with the connection
  /// sock under the name select and selectors look for.
  fn fileno(&self, py: Python<'_>) -> PyResult<c_int> { self.sock(py) }         // so a Conn can be handed to select directly
  /// l_close. Values the connection returned stay valid. While a call
  /// on it runs, another thread's close is l.WrongThread, the owner's
  /// l.Busy.
  fn close(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<()> {             // owner only; twice is fine
    let Ok(mut this) = slf.try_borrow_mut() else {                              // a query is running, on this thread or another
      return held(py, slf.try_borrow().ok().as_ref().map(|this| &*this.core));  // the second borrow only finds the owner
    };                                                                          // no call is using the connection, and none can begin before the end
    let Some(conn) = this.conn.as_ref() else { return Ok(()); };                // the second close, or a with block after one
    if this.core.stopped() {                                                    // stop has closed it already
      mem::forget(this.conn.take());                                            // its drop would call l_close on freed memory
      return Ok(());                                                            // as quiet as a second close
    }                                                                           // the socket is still open
    let core = this.core.clone(); let _call = core.enter(py)?;                  // a watch's end can run Python, which must not stop L now
    checked(py, unsafe { l_close(conn.raw()) })?;                               // on L_THREAD the connection stays open
    mem::forget(this.conn.take());                                              // C has freed it: forget our half
    Ok(())                                                                      // every later call raises l.Closed
  }                                                                             // the peer sees the end of the stream
  fn __enter__(slf: Py<Self>) -> Py<Self> { slf }                               // with ctx.open(...) as conn
  fn __exit__(slf: &Bound<'_, Self>, py: Python<'_>, _kind: &Bound<'_, PyAny>,  // what ended the block does not matter here
    _error: &Bound<'_, PyAny>, _trace: &Bound<'_, PyAny>,) -> PyResult<()> {    // None, so an exception in the block goes on
    Self::close(slf, py)                                                        // after the last query, or after an error
  }                                                                             // a server slot is free again
}                                                                               // no fields are visible in Python
impl Drop for Conn {                                                            // the last reference to a connection went
  fn drop(&mut self) {                                                          // an open one is closed, but by the owner
    self.core.retire(self.conn.take().map(Pending::Conn));                      // None after close; closed now, or at the owner's next call
  }                                                                             // core is dropped after it, and may be the last
}                                                                               // leaving out close is not a leak
/// An l_writer: fixed writes from any thread, stream appends on the owner.
#[pyclass(module = "l")]                                                        // not frozen: seal takes the writer out
pub struct Writer {                                                             // one vector under construction
  writer: Option<l::Writer<'static>>, core: Arc<Core>, r#type: u32,             // type is kept to convert Python values
}                                                                               // None once sealed or aborted
// SAFETY: as Conn; the provider checks threads for writes, seal and abort.
unsafe impl Send for Writer {}                                                  // workers write their own ranges of a fixed one
unsafe impl Sync for Writer {}                                                  // two writes may run at once, C sees overlaps
impl Writer {                                                                   // what write and nulls have in common
  // After seal or abort the provider judges a NULL writer itself.
  // The entered call borrows core, so seal and abort pass their own Arc.
  fn raw<'a>(&self, core: &'a Core, py: Python<'_>) -> PyResult<(Entered<       // core comes from outside, see above
    'a>, *mut l_writer)> {                                                      // null after seal: C answers for us
    let ctx = core.enter(py)?;                                                  // a stopped context has freed the writer
    Ok((ctx, self.writer.as_ref().map_or(ptr::null_mut(), |writer| writer       // borrowed, for C clears it itself in seal
      .raw())))                                                                 // good for this one call
  }                                                                             // the guard must outlive the pointer
  fn put(&self, py: Python<'_>, off: usize, lanes: l_slice) -> PyResult<()> {   // a null pointer in lanes means nulls
    let (_call, writer) = self.raw(&self.core, py)?;                            // the GIL stays held: only a copy is made
    native(py, l::status(|err| unsafe { l_write(writer, off, lanes, err) }))    // L_OVERLAP for a range that was written before
  }                                                                             // a refused write leaves the writer usable
  // seal and abort consume the writer exactly when C clears the handle.
  fn consumed(&mut self, raw: *mut l_writer) {                                  // raw is the copy whose address C was given
    if raw.is_null() { mem::forget(self.writer.take()); }                       // ours would free it a second time
  }                                                                             // not cleared: the writer can be used again
}                                                                               // the methods add only the conversion
#[pymethods]                                                                    // made by ctx.build, not by l.Writer()
impl Writer {                                                                   // fill it, then seal or abort
  /// Lanes a fixed writer takes per write, except at the tail; 0: stream.
  #[getter]                                                                     // a plain attribute, as in the C struct
  fn grain(&self) -> usize { self.writer.as_ref().map_or(0, l::Writer::grain) } // 0 too after seal, when there is none
  /// The writer's lane type.
  #[getter]                                                                     // not asked of C: it has no such call
  fn r#type(&self) -> u32 { self.r#type }                                       // a number, as in l.Meta
  /// l_write: data (a buffer or a sequence) at element offset off.
  fn write(&self, py: Python<'_>, off: usize, data: &Bound<'_, PyAny>) ->       // one numpy array for one range, say
    PyResult<()> {                                                              // False as a result would be easy to miss
    with_lanes(py, self.r#type, data, |lanes| self.put(py, off, lanes))         // a list is converted, a buffer read in place
  }                                                                             // data belongs to the caller again
  /// l_nulls: a run of len nulls at off.
  fn nulls(&self, py: Python<'_>, off: usize, len: usize) -> PyResult<()> {     // faster than a Python list of None
    self.put(py, off, l_slice { r#type: self.r#type, len, data: ptr::null()     // no data: C writes the type's own null
      })                                                                        // off and len follow the rules of write
  }                                                                             // a zeroed lane would not do, 0 is a value
  /// l_seal: the finished vector. While a write runs (a converter in its
  /// data), another thread's seal is l.WrongThread, the owner's l.Busy.
  fn seal(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<Py<Val>> {         // owner only; the missing lanes are an error
    let Ok(mut this) = slf.try_borrow_mut() else {                              // a write is still running somewhere
      return held(py, slf.try_borrow().ok().as_ref().map(|this| &*this.core));  // which of the two errors is right
    };                                                                          // nobody else can start a write now
    let core = this.core.clone(); let (ctx, mut raw) = this.raw(&core, py)?;    // this must stay free for consumed below
    let result = unsafe { ctx.create(|out, err| l_seal(&mut raw, out, err))     // C may clear raw even when it fails
      };                                                                        // no value on an error, not a partial one
    this.consumed(raw);                                                         // before the error can be raised
    adopt(py, &core, native(py, result)?)                                       // the writer is gone, its memory is the vector's
  }                                                                             // a second seal is l.ArgError
  /// l_abort: discard the writer; while a write runs, as seal.
  fn abort(slf: &Bound<'_, Self>, py: Python<'_>) -> PyResult<()> {             // owner only, as seal
    let Ok(mut this) = slf.try_borrow_mut() else {                              // its worker must finish first
      return held(py, slf.try_borrow().ok().as_ref().map(|this| &*this.core));  // L_THREAD or L_BUSY, as C would say
    };                                                                          // the only borrow, so no write runs
    let core = this.core.clone(); let (_call, mut raw) = this.raw(&core, py)?;  // an own Arc: this is borrowed as mutable
    let status = unsafe { l_abort(&mut raw) };                                  // frees the lanes written so far
    this.consumed(raw);                                                         // only if C has taken it
    checked(py, status)                                                         // L_ARG after a seal: there is no writer
  }                                                                             // nothing of it reached the user
}                                                                               // a client's writer may compress on seal
impl Drop for Writer {                                                          // neither sealed nor aborted: an exception, perhaps
  fn drop(&mut self) {                                                          // its memory can be large, so do not wait for stop
    self.core.retire(self.writer.take().map(Pending::Writer));                  // None after seal or abort; l_abort, on the owner
  }                                                                             // no error can be reported here
}                                                                               // with blocks are not needed for writers
/// The lanes behind a borrowed span, a lease or a fill buffer.
pub(crate) struct Span {                                                        // one block of lanes that Python may look at
  data: *mut u8, count: isize, bytes: isize, width: isize, unit: isize,         // lanes, bytes in all, bytes for one; unit is 1
  format: &'static CStr, writable: bool, lease: *const l_lease,                 // the type's code; lease is null unless we own one
  keep: Option<Py<PyAny>>, spans: Option<Arc<AtomicUsize>>,                     // what must live for a loan: the Val, and its count
  core: Option<Arc<Core>>, exports: usize, released: bool,                      // exports: open views; released: no new ones
}                                                                               // at a fixed address, for views point to its fields
impl Span {                                                                     // the three kinds differ only in what they keep
  fn new(span: l_slice, format: &'static CStr, writable: bool,                  // writable for a fill alone
    lease: *const l_lease, keep: Option<Py<PyAny>>,) -> Self {                  // at most one of the two is given
    let width = lane(span.r#type).map_or(1, |(width, _)| width);                // 1 for a type whose lanes are plain bytes
    Self {                                                                      // the boxed copy is the one that is used
      data: span.data.cast_mut().cast(), count: span.len as isize,              // a pointer may come as null for no lanes
      bytes: (span.len * width) as isize, width: width as isize, unit: 1,       // a view of bytes steps by unit
      format, writable, lease, keep,                                            // format is a constant, never freed
      spans: None, core: None, exports: 0, released: false,                     // set later by those that need them
    }                                                                           // nothing is counted yet
  }                                                                             // no Python call, so it cannot fail
  /// Keep the context's lanes until this buffer ends.
  fn pin(&mut self, core: &Arc<Core>) {                                         // for views of memory that stop would free
    core.pin();                                                                 // a stop from now on waits
    self.core = Some(core.clone());                                             // to count down, and to be there for it
  }                                                                             // a lease needs none: it survives stop
  // l_release_fn: once, from any thread.
  fn free(&mut self) {                                                          // also called from drop, where it does nothing
    self.released = true;                                                       // get refuses from now on
    self.data = ptr::null_mut();                                                // a late reader crashes at 0, not on other data
    let lease = mem::replace(&mut self.lease, ptr::null());                     // taken out first: once only
    if !lease.is_null() {                                                       // a loan has nothing to release
      // SAFETY: the provider's lease, released exactly once here.
      unsafe { if let Some(release) = (*lease).release { release(lease); } }    // the provider says how it is freed
    }                                                                           // the memory is L's again
  }                                                                             // the fields stay, the object may live on
}                                                                               // every end goes through drop
// A span ends: its lease goes, its value may be dropped again, and a stop
// that waited for it may run. Spans end with the GIL held.
impl Drop for Span {                                                            // the exporter's memory is about to go
  fn drop(&mut self) {                                                          // the order matters: lanes, value, context
    self.free();                                                                // a lease not released by hand
    if let Some(spans) = self.spans.take() {                                    // a loan of a value
      spans.fetch_sub(1, Ordering::AcqRel);                                     // it may be dropped or transferred again
    }                                                                           // a fill that nobody kept
    if let Some(keep) = self.keep.take() {                                      // the Val, or the holder of a fill
      // A raw decref: the GIL is held here, finalization included.
      unsafe { ffi::Py_DECREF(keep.into_ptr()) };                               // Py's own drop could queue it, for much too late
    }                                                                           // the value may be freed by this
    if let Some(core) = self.core.take() { core.unpin(); }                      // last: a waiting stop runs in here
  }                                                                             // no lane is reachable any more
}                                                                               // one drop for one exporter
/// The buffer exporter type behind spans, leases and fill buffers. CPython
/// takes its buffer slots from PyType_FromSpec since 3.9 (the limited API
/// names them from 3.11; the layout is the same on 3.10).
pub(crate) mod lanes {                                                          // pyo3's own buffer support needs a newer limited API
  use super::*;                                                                 // Span and the names above
  #[repr(C)]                                                                    // C reads base at offset 0
  struct Object { base: ffi::PyObject, span: *mut Span, }                       // the header of every object, then our box
  const WRITABLE: c_int = 0x1;                                                  // the numbers of PyBUF_WRITABLE and its fellows
  const FORMAT: c_int = 0x4;                                                    // asks for the element type as well
  const ND: c_int = 0x8;                                                        // asks for the number of elements
  const STRIDES: c_int = 0x18;                                                  // STRIDES includes ND, so compare all its bits
  unsafe fn span<'a>(object: *mut ffi::PyObject) -> &'a mut Span {              // the caller has made sure of the type
    // SAFETY: every Lease object carries the Span it was created with.
    unsafe { &mut *(*object.cast::<Object>()).span }                            // a box, so it does not move
  }                                                                             // the GIL keeps out a second one
  unsafe extern "C" fn get(object: *mut ffi::PyObject,                          // Python wants a view: 0 for yes, -1 for no
    view: *mut view_buffer::Buffer, flags: c_int,) -> c_int {                   // view is ours to fill in
    let span = unsafe { span(object) }; let refuse = if span.released {         // every refusal is a BufferError
      c"the lanes were released"                                                // by release(), or since the callback returned
    } else if flags & WRITABLE != 0 && !span.writable {                         // numpy asks this way first, then for reading only
      c"the lanes are read-only"                                                // values are shared: a write would change them all
    } else {                                                                    // it can be granted
      let typed = flags & FORMAT != 0; let view = unsafe { &mut *view };        // view was made by the caller, so it is valid
      view.data = span.data.cast();                                             // the first lane
      view.owner = object;                                                      // the view holds the exporter
      unsafe { ffi::Py_INCREF(object) };                                        // owner counts as a reference
      view.len = span.bytes;                                                    // in bytes, whatever the element is
      view.item_size = if typed { span.width } else { 1 };                      // without a format it is a row of bytes
      view.readonly = c_int::from(!span.writable);                              // told even when the caller did not ask
      view.ndim = 1;                                                            // L has no other than flat vectors
      view.format = if typed { span.format.as_ptr().cast_mut() } else {         // null means B
        ptr::null_mut() };                                                      // only then are the elements typed
      view.shape = if flags & ND == 0 { ptr::null_mut() } else if typed {       // a caller that wants none reads len bytes
        &mut span.count } else { &mut span.bytes };                             // a pointer to our field, thus the fixed address
      view.strides = if flags & STRIDES != STRIDES { ptr::null_mut() }          // null means close together
        else if typed { &mut span.width } else { &mut span.unit };              // always one element, there are no gaps
      view.suboffsets = ptr::null_mut();                                        // no pointers inside the data
      view.internal = ptr::null_mut();                                          // release needs no note
      span.exports += 1;                                                        // the exporter must not go before it is 0
      return 0;                                                                 // Python has its view
    };                                                                          // only refusals go on
    let kind = unsafe { ffi::PyExc_BufferError };                               // what the protocol asks for
    unsafe { ffi::PyErr_SetString(kind, refuse.as_ptr()) };                     // the text is copied
    -1                                                                          // with the error set
  }                                                                             // the caller releases each success once
  unsafe extern "C" fn release(object: *mut ffi::PyObject, _view: *mut          // one view is done with
    view_buffer::Buffer) {                                                      // its fields need no cleaning
    let span = unsafe { span(object) };                                         // the same span as in get
    span.exports -= 1;                                                          // Python never calls it twice for a view
    if span.released && span.exports == 0 { span.free(); }                      // release() came first and has waited for this
  }                                                                             // else the lanes stay until the exporter goes
  unsafe extern "C" fn dealloc(object: *mut ffi::PyObject) {                    // no view and no reference is left
    let cell = unsafe { (*object.cast::<Object>()).span };                      // null if the box could not be stored
    if !cell.is_null() { drop(unsafe { Box::from_raw(cell) }); }                // drop does the rest
    unsafe {                                                                    // as CPython asks it of a type made at run time
      let kind = ffi::Py_TYPE(object);                                          // needed after the object is gone
      let free = ffi::PyType_GetSlot(kind, ffi::Py_tp_free);                    // the free function that fits the allocator
      mem::transmute::<*mut c_void, ffi::freefunc>(free)(object.cast());        // the slot has no type of its own
      ffi::Py_DECREF(kind.cast());                                              // each instance holds its type since 3.8
    }                                                                           // object is not valid from here on
  }                                                                             // it cannot fail
  /// Lease.release(): the lanes go once the last view of them ends.
  unsafe extern "C" fn release_now(object: *mut ffi::PyObject, _args: *mut      // for a big lease, when waiting for Python is too long
    ffi::PyObject) -> *mut ffi::PyObject {                                      // a method without arguments
    let span = unsafe { span(object) };                                         // self is the object
    span.released = true;                                                       // no new view, whatever happens
    if span.exports == 0 { span.free(); }                                       // an open numpy array still reads them
    unsafe {                                                                    // None is an object with a count, too
      ffi::Py_INCREF(ffi::Py_None());                                           // the caller will drop one
      ffi::Py_None()                                                            // not a null, which would mean an error
    }                                                                           // calling it again does no harm
  }                                                                             // the last view frees them, see release
  static KIND: PyOnceLock<Py<PyAny>> = PyOnceLock::new();                       // one type for the life of the process
  pub(super) fn kind(py: Python<'_>) -> PyResult<&Py<PyAny>> {                  // made at the import of the package
    KIND.get_or_try_init(py, || {                                               // an error leaves it empty, for another try
      static mut METHODS: [ffi::PyMethodDef; 2] = [ffi::PyMethodDef {           // CPython keeps the pointer: it must be static
          ml_name: c"release".as_ptr(),                                         // the only method
          ml_meth: ffi::PyMethodDefPointer { PyCFunction:                       // a C function, not a Rust one
            release_now },                                                      // self and an unused argument
          ml_flags: ffi::METH_NOARGS,                                           // so Python checks that none is given
          ml_doc: c"Release the lanes once no view uses them.".as_ptr(),        // for help(l.Lease)
        },                                                                      // one method
        ffi::PyMethodDef::zeroed(),];                                           // a zeroed entry ends the table
      let mut slots = [                                                         // what makes it a type with a buffer
        ffi::PyType_Slot { slot: ffi::Py_bf_getbuffer, pfunc: get as            // memoryview and numpy call this
          *mut c_void },                                                        // as an address, C knows the signature
        ffi::PyType_Slot { slot: ffi::Py_bf_releasebuffer, pfunc:               // and this when they are done
          release as *mut c_void },                                             // the function above, not release_now
        ffi::PyType_Slot { slot: ffi::Py_tp_dealloc, pfunc: dealloc as          // the exporter frees its own box
          *mut c_void },                                                        // else the lanes would leak
        ffi::PyType_Slot { slot: ffi::Py_tp_methods, pfunc:                     // Lease.release
          ptr::addr_of_mut!(METHODS).cast() },                                  // the address alone: no reference to a static mut
        ffi::PyType_Slot { slot: ffi::Py_tp_doc, pfunc:                         // the text that help() shows first
  c"Lanes the caller owns (l_lease): a buffer, released at GC or by release()." // both ways lead to l_release_fn
      .as_ptr().cast_mut().cast() }, ffi::PyType_Slot::default(),];             // a slot of 0 ends the list
      let mut spec = ffi::PyType_Spec {                                         // read once, by the call below
        name: c"l.Lease".as_ptr(), basicsize: mem::size_of::<Object>() as c_int,// the module's name comes before the dot
        itemsize: 0, flags: (ffi::Py_TPFLAGS_DEFAULT |                          // every object has the same size
          ffi::Py_TPFLAGS_DISALLOW_INSTANTIATION) as _,                         // l.Lease() would have no lanes
        slots: slots.as_mut_ptr(),                                              // may go away after the call
      };                                                                        // all of the type is described
      unsafe { Bound::from_owned_ptr_or_err(py, ffi::PyType_FromSpec(&mut       // a new type object, or Python's error
        spec)) }.map(Bound::unbind)                                             // kept without the GIL's lifetime
    })                                                                          // the static has it now
  }                                                                             // the same type for loans and fills
  /// A new exporter owning span.
  pub(crate) fn object<'py>(py: Python<'py>, span: Span) -> PyResult<Bound<     // the box is freed if anything here fails
    'py, PyAny>> {                                                              // it has the buffer protocol, and no public name
    let span = Box::new(span); let kind = kind(py)?.as_ptr().cast();            // made outside, since C gives no room for it
    let object = unsafe { ffi::PyType_GenericAlloc(kind, 0) };                  // zeroed, so that dealloc can tell
    let object = unsafe { Bound::from_owned_ptr_or_err(py, object) }?;          // MemoryError
    let cell = object.as_ptr().cast::<Object>();                                // our layout of the same object
    unsafe { (*cell).span = Box::into_raw(span) };                              // dealloc turns it into a box again
    Ok(object)                                                                  // the only reference, for now
  }                                                                             // a view of it can be made at once
  /// Views of span still open.
  pub(crate) fn exports(object: &Bound<'_, PyAny>) -> usize {                   // object must be one of ours
    unsafe { span(object.as_ptr()) }.exports                                    // numpy arrays count, copies do not
  }                                                                             // 0: nothing reads the lanes
  /// A fill view kept past its callback: the value it filled lives as
  /// long as the view does.
  pub(crate) fn keep(object: &Bound<'_, PyAny>, core: &Arc<Core>, val:          // for a buffer that outlived the callback
    &Bound<'_, Val>) {                                                          // val holds the lanes that object shows
    let span = unsafe { span(object.as_ptr()) };                                // the exporter made by fill
    let spans = val.borrow().spans.clone();                                     // shared with the value itself
    spans.fetch_add(1, Ordering::AcqRel);                                       // ctx.drop waits for the buffer as well
    span.spans = Some(spans);                                                   // drop counts it down again
    span.keep = Some(val.clone().into_any().unbind());                          // the value goes no earlier than the buffer
    span.pin(core);                                                             // and the context no earlier than the value
  }                                                                             // the user keeps a buffer that stays valid
  /// End a fill buffer: later views are refused.
  pub(crate) fn close(object: &Bound<'_, PyAny>) {                              // the lanes become L's when fn returns
    let span = unsafe { span(object.as_ptr()) };                                // nobody else has the object in hand
    span.released = true;                                                       // a stored exporter cannot be opened again
    span.data = ptr::null_mut();                                                // open views have their own pointer
  }                                                                             // no lease here: there is nothing to free
}                                                                               // the rest of the file sees only five functions
/// A watch's fn. Dropping it is the watch's release: one Py_DECREF, under
/// the GIL, on L's thread.
struct Watcher(ManuallyDrop<Py<PyAny>>);                                        // by hand, as L may end it without the GIL
impl Drop for Watcher {                                                         // the watch closed, or its peer did
  fn drop(&mut self) {                                                          // L calls it from the loop
    // SAFETY: the one take, as the watcher goes.
    let watch = unsafe { ManuallyDrop::take(&mut self.0) };                     // self.0 is not touched again
    Python::attach(|_| guarded(|| unsafe {                                      // SAFETY: the GIL is held, the reference is ours
      unwinds!(ffi::Py_DecRef: Obj => ())(watch.into_ptr()) }));                // the last one may run a destructor
  }                                                                             // the callable is gone before L goes on
}                                                                               // pyo3 would only queue a drop without the GIL
impl Watcher {                                                                  // the code between L's loop and the user's function
  /// One fire: fn(ctx, host, fd) under the GIL. ctx and host are copies
  /// of the fire's handles that nothing frees: fn runs entered, so its
  /// ctx.stop() is l.Busy and never reaches L; once fn returns the context
  /// is stopped, so what fn kept raises l.Closed and its frees are
  /// forgotten, and L disposes the fire's context and values.
  fn fire(&self, ctx: &l::Ctx, host: &mut l::Conn<'_>, fd: RawFd) -> l::        // host is the L that watches, for queries
    Result<l::Flow> {                                                           // Keep, or an error that ends the watch
    Python::attach(|py| {                                                       // L has the GIL let go while it waits
      // SAFETY: neither copy is dropped (see above).
      let core = Core::new(unsafe { ptr::read(ctx) }, true, true);              // a Core of its own, with fire set
      let stop = Fired(core.clone());                                           // on every way out, a panic as well
      let host = unsafe { mem::transmute::<_, l::Conn<'static>>(ptr::read(      // the lifetime ends with stop, below
        host)) };                                                               // a copy of the handle, not of the connection
      let host = Conn { conn: Some(host), core: core.clone(), watch:            // watch false: it takes queries
        false };                                                                // as any other l.HOST connection
      // args holds ctx and host until the stop: no free runs on them.
      let args = (Ctx { core: core.clone() }, host, fd).into_pyobject(py);      // three plain arguments
      let done = args.as_ref().map_err(|error| error.clone_ref(py))             // MemoryError, if at all
        .and_then(|args| {                                                      // without arguments nothing is called
          let _call = core.enter(py)?;                                          // its stop() is refused for as long
          let got = run(self.0.bind(py), args.clone())?;                        // what fn answers
          got.extract::<Option<i32>>()                                          // None, or a number such as l.Status.CLOSED
        });                                                                     // what fn raised is in done
      drop(stop);                                                               // now everything fn kept is dead
      drop(args);                                                               // so their drops touch no L
      match done {                                                              // what becomes of the watch
        Ok(None | Some(L_OK)) => Ok(l::Flow::Keep),                             // wait for the next time it is readable
        Ok(Some(status)) => Err(l::Error::new(status, "")),                     // the safe layer reads AGAIN as keep, CLOSED as an end
        Err(error) => Err(match callback_error(py, &error) {                    // L prints the text, as nobody can catch it
          l::Error { status: l::Status::AGAIN | l::Status::CLOSED, message }    // raised by another connection, say: no verdict of fn
            => l::Error::new(L_CALLBACK, message),                              // so the watch ends, and not in silence
          error => error,                                                       // any other status ends it as it is
        }),                                                                     // returning l.CLOSED is the quiet way
      }                                                                         // a wrong type of result is an error as well
    })                                                                          // the GIL goes back
  }                                                                             // L waits again, or closes the descriptor
}                                                                               // one of them for one watch
/// A watch fire's Core, stopped when this goes (on every exit, an unwind
/// too): what fn kept raises l.Closed and its queued frees are forgotten.
struct Fired(Arc<Core>);                                                        // a field of its own type, so that a panic is covered
impl Drop for Fired {                                                           // at the end of one call
  fn drop(&mut self) {                                                          // no C call: L disposes of the fire itself
    self.0.stopped.store(true, Ordering::Release);                              // as after a stop: what is queued will be forgotten
  }                                                                             // fn may have kept ctx, but it is of no use
}                                                                               // the watch itself lives on
/// An entered call: Python code it runs (a callback, __index__, a signal
/// handler) may call stop, which is L_BUSY until every entered call ends,
/// so the C context outlives the call.
pub(crate) struct Entered<'a> { core: &'a Core, ctx: &'static l::Ctx, }         // made by Core::enter only
impl Deref for Entered<'_> {                                                    // so that call.item(..) reads as ctx.item(..)
  type Target = &'static l::Ctx;                                                // the context, as the methods want it
  fn deref(&self) -> &Self::Target { &self.ctx }                                // it lives at least as long as the guard
}                                                                               // nothing else of the guard is of interest
impl Drop for Entered<'_> {                                                     // by any way out, a raise too
  fn drop(&mut self) {                                                          // calls nest, so count, do not clear
    let calls = &self.core.calls;                                               // the GIL is held here as well
    calls.store(calls.load(Ordering::Relaxed) - 1, Ordering::Relaxed);          // the counterpart of enter
  }                                                                             // at 0 a stop may run
}                                                                               // the shortest guard that does it
/// An l.Error for a callback's exception: an l.Error keeps its status and
/// message; anything else is L_CALLBACK "Kind: text".
fn callback_error(py: Python<'_>, error: &PyErr) -> l::Error {                  // a status is all that passes through C
  let value = error.value(py);                                                  // the exception object
  if let Some(class) = ERROR.get(py) {                                          // unset only without the package
    if value.is_instance(class.bind(py)).unwrap_or(false) {                     // l.Error or one of its subclasses
      let status = value.getattr("status").and_then(|status| status             // a user's subclass may have broken it
        .extract::<i32>());                                                     // as a plain number
      let message = value.getattr("message_bytes").and_then(|m| m               // not str(error), which has the status in it
        .extract::<Vec<u8>>());                                                 // the raw text, as from the provider
      if let (Ok(status), Ok(message)) = (status, message) {                    // both are as l.Error makes them
        return l::Error::new(status, message);                                  // so an error of a nested call goes through unchanged
      }                                                                         // an odd one is treated as any exception
    }                                                                           // not ours: a ValueError, say
  }                                                                             // the general way
  let kind = value.get_type().qualname().map(|name| name.to_string())           // the class name, as a traceback ends
    .unwrap_or_default();                                                       // no name is better than a second error
  l::Error::new(L_CALLBACK, format!("{kind}: {value}"))                         // for a log on the other side; no traceback
}                                                                               // the PyErr itself is kept by fill and pfor
/// What a failed callback call raises: the provider's status and message,
/// caused by the callback's exception (a BaseException such as
/// KeyboardInterrupt propagates as it is).
fn callback_raise(py: Python<'_>, error: l::Error, cause: Option<PyErr>) ->     // for fill and pfor, whose callbacks are Python
  PyErr {                                                                       // always something to raise
  let raised = raise(py, error);                                                // what the call itself reports
  match cause {                                                                 // did Python code cause it
    Some(cause) if !cause.is_instance_of::<PyException>(py) => cause,           // KeyboardInterrupt and SystemExit must not be hidden
    Some(cause) => {                                                            // any ordinary exception
      raised.set_cause(py, Some(cause));                                        // the traceback shows it first
      raised                                                                    // except l.CallbackError catches it
    }                                                                           // both are in the log
    None => raised,                                                             // L itself failed, or refused
  }                                                                             // one exception in any case
}                                                                               // the caller raises it
/// The mirror as l._l.mirror, which the l package re-exports.
pub(crate) fn register(parent: &Bound<'_, PyModule>) -> PyResult<()> {          // called once, when _l is loaded
  let module = PyModule::new(parent.py(), "mirror")?; let module = &module;     // a module of its own, so that _l stays small
  module.add("Lease", lanes::kind(module.py())?)?;                              // for isinstance(x, l.Lease)
  module.add_function(wrap_pyfunction!(_constants, module)?)?;                  // private; used by the package
  module.add_function(wrap_pyfunction!(status_name, module)?)?;                 // the package shows it as l.status_name
  module.add_function(wrap_pyfunction!(_bind, module)?)?;                       // private as well: takes over l.Error during the import
  module.add_function(wrap_pyfunction!(start, module)?)?;                       // l.start, the way in
  module.add_class::<Ctx>()?;                                                   // no constructor: l.start makes them
  module.add_class::<Conn>()?;                                                  // likewise from Ctx.open
  module.add_class::<Val>()?;                                                   // for annotations and isinstance
  module.add_class::<Writer>()?;                                                // from Ctx.build
  module.add_class::<Meta>()?;                                                  // from Ctx.info
  parent.add_submodule(module)                                                  // import l._l.mirror does not work, l._l is no package
}                                                                               // a missing name here is an AttributeError in l
