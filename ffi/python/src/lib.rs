//! The l package's extension module l._l: the base mirror of l.h (mirror.rs)
//! and Layer 2's native helpers (layer2.rs).
use pyo3::prelude::*;                                                           // the module type and the attribute macros
mod layer2;                                                                     // the helpers that l/_convert.py calls
mod mirror;                                                                     // the classes and calls of l.h
/// The address of a function that this interpreter may lack; null then.
pub(crate) fn find(name: &std::ffi::CStr) -> *mut std::ffi::c_void {            // for calls outside of the 3.10 stable ABI
  use std::ffi::{c_char, c_void};                                               // C's types for dlsym
  #[cfg(target_os = "linux")]                                                   // its dlfcn.h defines the value as 0
  const RTLD_DEFAULT: *mut c_void = std::ptr::null_mut();                       // all libraries of the process, in load order
  #[cfg(target_os = "macos")]                                                   // the same name has another value there
  const RTLD_DEFAULT: *mut c_void = -2_isize as *mut c_void;                    // the address -2, as Apple's header has it
  #[cfg_attr(target_os = "linux", link(name = "dl"))]                           // older glibc keeps dlsym in libdl
  extern "C" {                                                                  // no crate is needed for one function
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;        // null if no library has the symbol
  }                                                                             // found in libdl or in the C library
  unsafe { dlsym(RTLD_DEFAULT, name.as_ptr()) }                                 // SAFETY: a C string; the GIL isn't needed
}                                                                               // python itself never unloads them
// CPython 3.11 made the Py_buffer layout and these functions public
// Stable ABI; 3.10 has them with the same layout. Resolve them at run time,
// as an abi3-py310 extension cannot import them.
pub(crate) mod view_buffer {                                                    // lends Python memory to C, for both of them
  use std::ffi::{c_char, c_int, c_void};                                        // the types of the C structure below
  use std::sync::OnceLock;                                                      // the two functions are looked up once
  use pyo3::ffi;                                                                // object pointers, the error state and slot numbers
  use pyo3::prelude::*;                                                         // the GIL token and bound objects
  #[repr(C)]                                                                    // CPython fills it in, so the order is fixed
  pub(crate) struct Buffer {                                                    // the public layout of Py_buffer
    pub(crate) data: *mut c_void, pub(crate) owner: *mut ffi::PyObject,         // the first byte, and the object that must be released
    pub(crate) len: isize, pub(crate) item_size: isize,                         // the whole size in bytes, and that of one element
    pub(crate) readonly: c_int, pub(crate) ndim: c_int,                         // 1 if writing is forbidden; 0 dimensions is a scalar
    pub(crate) format: *mut c_char, pub(crate) shape: *mut isize,               // a struct code, and the lengths, one for each dimension
    pub(crate) strides: *mut isize, pub(crate) suboffsets: *mut isize,          // the steps in bytes; suboffsets mean pointers inside
    pub(crate) internal: *mut c_void,                                           // the exporter's own, never touched here
  }                                                                             // any other order would read wild pointers
  type Get = unsafe extern "C" fn(*mut ffi::PyObject, *mut Buffer, c_int) ->    // PyObject_GetBuffer: object, structure, what is wanted
    c_int;                                                                      // 0, or -1 with Python's error set
  type Release = unsafe extern "C" fn(*mut Buffer);                             // PyBuffer_Release never fails
  struct Api { get: Get, release: Release, }                                    // only ever used as a pair
  static API: OnceLock<Option<Api>> = OnceLock::new();                          // None inside: this Python has no such functions
  fn load() -> Option<Api> {                                                    // at the first loan only
    // No direct imports of these symbols appear in the extension.
    let get = crate::find(c"PyObject_GetBuffer");                               // the GIL is needed to call it, not to find it
    let release = crate::find(c"PyBuffer_Release");                             // a loan that cannot end must not begin
    if get.is_null() || release.is_null() { return None; }                      // an unusual interpreter: every lend is refused
    Some(Api {                                                                  // both exist in CPython since 3.0
      get: unsafe { std::mem::transmute::<*mut c_void, Get>(get) },             // the signature is that of the C API's manual
      release: unsafe { std::mem::transmute::<*mut c_void, Release>(release) }, // dlsym gives a bare address, too
    })                                                                          // kept until the process ends
  }                                                                             // python itself never unloads them
  struct Loan<'a, 'py> {                                                        // ends the loan on every way out
    buffer: &'a mut Buffer, release: Release, _py: Python<'py>,                 // the token proves that the GIL is held
  }                                                                             // the structure itself stays in lend
  impl Drop for Loan<'_, '_> {                                                  // so a callback may return early or panic
    fn drop(&mut self) {                                                        // at the end of lend
      // Only loans successfully obtained with the GIL reach here.
      unsafe { (self.release)(self.buffer) };                                   // a bytearray can be resized again
    }                                                                           // owner is null now
  }                                                                             // one release for one successful get
  /// Why obj gave no C-contiguous loan (CPython's error pending): Ok is no
  /// buffer at all, for the sequence path; Err is raised. Cold, and one
  /// copy for every lend.
  #[cold]                                                                       // lists of values are the slow path anyway
  #[inline(never)]                                                              // and none of it in each caller's code
  fn refused(py: Python<'_>, obj: &Bound<'_, PyAny>) -> Result<PyErr, PyErr> {  // which of the two it is depends on the type only
    let error = PyErr::fetch(py);                                               // taken, so that no error stays pending
    // Only a type without the buffer protocol is no buffer; an
    // exporter's refusal (its own exception, a layout) is raised.
    let kind = obj.get_type().as_type_ptr();                                    // the instance cannot add the protocol
    if unsafe { ffi::PyType_GetSlot(kind, ffi::Py_bf_getbuffer) }.is_null() {   // does the type offer buffers at all
      return Ok(error);                                                         // the caller may iterate over the object instead
    }                                                                           // it does, and said no this time
    Err(error)                                                                  // a closed mmap, or a read-only one asked for writing
  }                                                                             // the caller sees one type of error in both
  /// SDK status for a buffer whose layout C cannot read.
  #[cold]                                                                       // numpy slices with a step end here
  #[inline(never)]                                                              // the message is built out of line
  fn not_c_order(py: Python<'_>) -> PyErr {                                     // numpy.ascontiguousarray is what the user needs
    unsafe { ffi::PyErr_SetString(ffi::PyExc_BufferError,                       // the standard class for it, as memoryview raises
      c"buffer is not C-contiguous".as_ptr()) };                                // the words that memoryview uses, too
    PyErr::fetch(py)                                                            // taken back at once, as a value for Rust
  }                                                                             // the loan ends in the caller
  /// Whether a loan's bytes lie in C order, with no indirection. Its own
  /// test, so an exporter is asked once (memoryview's request) and a
  /// layout C cannot read is refused here, as BufferError.
  #[inline(never)]                                                              // one copy, shared by all kinds of lend
  fn c_order(buffer: &Buffer) -> bool {                                         // a transposed array has the bytes, but not the order
    let n = usize::try_from(buffer.ndim).unwrap_or(0);                          // a negative count would be the exporter's bug
    if !buffer.suboffsets.is_null() || buffer.strides.is_null() || n == 0 {     // the cases without steps to look at
      return buffer.suboffsets.is_null();                                       // one piece, unless it holds pointers
    }                                                                           // at least one dimension with steps
    // SAFETY: an export with STRIDES carries ndim shapes and strides.
    let (shape, strides) = unsafe { (std::slice::from_raw_parts(                // one length and one step for each dimension
      buffer.shape, n), std::slice::from_raw_parts(buffer.strides, n)) };       // they live in the exporter until the release
    let mut step = buffer.item_size;                                            // the last dimension lies closest together
    for (size, stride) in shape.iter().zip(strides).rev() {                     // from the last dimension to the first
      if *size > 1 && *stride != step { return shape.contains(&0); }            // an empty array has no wrong order
      step *= size;                                                             // the step of the next outer dimension
    }                                                                           // a length of 1 may have any step: it is never taken
    true                                                                        // every step is what C expects
  }                                                                             // now len bytes from data are the elements
  /// Lend obj's C-contiguous bytes (writable on request) to work with the
  /// byte count, item size and format. Ok(Err) is obj's type having no
  /// buffer protocol, with CPython's refusal: the caller raises it or takes
  /// obj as a sequence.
  pub(crate) fn lend<R>(py: Python<'_>, obj: &Bound<'_, PyAny>, writable: bool, // the GIL is held until it returns
    work: impl FnOnce(*mut u8, usize, usize, &[u8]) -> PyResult<R>,             // gets the address, bytes, element size and format
  ) -> PyResult<PyResult<R>> {                                                  // outer: a refusal; inner: no buffer at all
    let Some(api) = API.get_or_init(load).as_ref() else {                       // looked up now, if nobody did before
      return crate::mirror::fail(py, l::sys::L_UNSUPPORTED,                     // as a status, for the caller has no other word for it
        "lending a buffer needs CPython's API");                                // cannot happen with CPython 3.10 or later
    };                                                                          // both functions are there
    // The descriptor consists solely of integers and raw pointers.
    let mut buffer = unsafe { std::mem::zeroed::<Buffer>() };                   // filled in by the exporter
    // memoryview's own request (FULL_RO), plus WRITABLE on request: one
    // ask, its layout judged by c_order.
    let flags = 0x11c | c_int::from(writable);                                  // 0x11c: strides, format and even pointers; 1: writable
    if unsafe { (api.get)(obj.as_ptr(), &mut buffer, flags) } != 0 {            // runs the exporter's code, perhaps Python's
      return refused(py, obj).map(Err);                                         // no loan was made, so none is released
    }                                                                           // buffer is filled in, and must be released once
    let loan = Loan { buffer: &mut buffer, release: api.release, _py: py, };    // from here on it is released, whatever happens
    if !c_order(loan.buffer) { return Err(not_c_order(py)); }                   // released by loan's drop, then raised
    let size = usize::try_from(loan.buffer.len).unwrap_or(0);                   // never negative
    let item = usize::try_from(loan.buffer.item_size).unwrap_or(1);             // 0 is possible, for an empty structure
    // FORMAT was requested, so format is set; NULL would mean bytes.
    let format = loan.buffer.format;                                            // lives as long as the loan
    let format = if format.is_null() { &b"B"[..] } else { unsafe {              // what the protocol says of a missing one
      std::ffi::CStr::from_ptr(format).to_bytes() } };                          // without the closing NUL
    work(loan.buffer.data.cast(), size, item, format).map(Ok)                   // in Ok, since there was a buffer
  }                                                                             // the loan is over when the caller sees the result
}                                                                               // no unsafe is needed to use it
#[pymodule(gil_used = true)]                                                    // the name must match the wheel's module-name
#[pyo3(name = "_l")]                                                            // l._l: the package itself is written in Python
fn l_native(module: &Bound<'_, PyModule>) -> PyResult<()> {                     // runs at the import of l
  module.add("PROVIDER", env!("L_PROVIDER_KIND"))?;                             // client or embed; l.PROVIDER shows it
  mirror::register(module)?;                                                    // as a submodule, mirror
  layer2::register(module)                                                      // as functions of _l itself
}                                                                               // an error here is the import's error
