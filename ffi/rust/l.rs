//! L's native SDK for Rust: the safe face of `ffi/c/l.h`, ABI 5.
//!
//! L is a database with its own language. This crate makes L values in
//! Rust, sends queries to an L process, runs L inside your program, and
//! writes functions that L can load.
//!
//! The words of the reference:
//!
//! - Provider: the library that does the work. `libl` speaks to L processes
//!   over IPC; `libembedl` does that too and holds the interpreter.
//! - Lane: one element of a vector. The lane type is its type, e.g. `i64`.
//! - Attribute: a promise about a vector that L uses to search faster:
//!   sorted, unique, parted or grouped. [`Attr`] claims one.
//! - Stored: compressed. Stored lanes can be read but not lent.
//! - Grain: the unit in which a fixed [`Writer`] takes its lanes.
//! - Seal: finish a writer. The vector is a value from then on.
//! - Domain: the list of symbols that the codes of an enum point into.
//! - Lease: the lanes of a vector, taken out of its context.
//! - Watch: a file descriptor that L reads for you. It fires when there is
//!   something to read: L calls your closure.
//! - Lent: valid during the call or while its owner lives. Yours: you drop it.
//!
//! The examples that connect need an L server on port 5010, started with
//! `l echo.q -q -p 127.0.0.1:5010`, where the file `echo.q` holds
//! ``sdk_echo:{[x](neg .z.w)x;::}``: it sends its argument back.
//!
//! Two layers. [`sys`] mirrors l.h exactly (types, constants, records and
//! the 32 calls) for code that needs the raw ABI. Everything else wraps it:
//! a [`Ctx`] owns values ([`Val`]), connections ([`Conn`]) and writers
//! ([`Writer`]), and each of those borrows its context, so the compiler
//! refuses a value used after its context stops. Passing a value to another
//! context fails at run time with ARG.
//! Most fallible wrappers return [`Result`]; an [`Error`] carries the l.h
//! status and the diagnostic bytes. A failed transfer also hands the value
//! back.
//!
//! Cargo links the IPC client (`libl`) by default. Build with
//! `L_PROVIDER=embedl` to link `libembedl`, which runs the interpreter in
//! this process (embedded sessions) and speaks IPC from the same process.
//! `L_LIB_DIR` names the directory the provider is linked from.
//!
//! Threads: a context belongs to the thread that started it, its owner.
//! `Ctx`, `Val`, `Conn` and `Writer` cannot move to another thread, so the
//! owner-only calls stay on it. [`ValRef`] (info, unbox, span, read) and a
//! shared `&Writer` (fixed writes) may cross threads, as l.h allows. An
//! [`OwnedSpan`] (lanes leased out of a context) is `Send` and `Sync`.
//!
//! Fork: an embedded L doesn't cross one. In the child a call that asks it
//! for work is CLOSED, and so is a new embedded start. A client context
//! works there: start one and open its connections anew.
//!
//! Plugins: [`abi!`] and [`plugin!`] export a [`Plugin`] handler to an L
//! process. Build those with `default-features = false`: the host supplies
//! the provider's symbols.
//!
//! ```no_run
//! fn run() -> l::Result<()> {
//!     let ctx = l::Ctx::start(l::Start::Client)?; // owned by this thread
//!     let v = ctx.array(&[10i64, 20, 12], l::Attr::None)?; // copied in
//!     assert_eq!(v.span::<i64>()?.iter().sum::<i64>(), 42); // zero copy
//!     Ok(()) // v drops, then ctx stops
//! }
//! ```
#![deny(missing_docs, unsafe_op_in_unsafe_fn)]                                  // every public item is documented, every unsafe step explicit
// sys's table macros. The records, typedefs and calls stay spelt out, as l.h
// has them; the constants and opaque tags come from tables.
macro_rules! consts {                                                           // documented `pub const` items of one type, one per row
    ($of:ident, $t:ty: $($(#[$m:meta])* $n:ident = $v:expr => $d:literal),+     // whose example, then: /// lines, NAME = value => "summary"
        $(,)?) => {                                                             // a comma may end the list
        $(#[doc = $d] $(#[$m])* #[doc = concat!("\n- Example: [`",              // the summary first, then the detail lines
            stringify!($of), "`].\n- Since: ABI 5.")]                           // and the two facts that every row shares
            pub const $n: $t = $v;)+                                            // the constant itself
    }; }                                                                        // Emit one constant per row
macro_rules! opaque {                                                           // opaque C types, used only through pointers
    ($($(#[$m:meta])* $n:ident),+ $(,)?) => {$(                                 // docs, then the C struct tag
        $(#[$m])* #[repr(C)] pub struct $n { _opaque: [u8; 0] }                 // zero-sized, private field: never built in Rust
    )+}; }                                                                      // Repeat for each handle tag
macro_rules! records {                                                          // l.h's plain records: Copy copies pointers, never what they own
    ($($(#[$m:meta])* pub struct $n:ident {                                     // each record's docs and name
        $($(#[$fm:meta])* pub $f:ident: $t:ty,)+                                // its fields, in l.h's order, every one public
    })+) => {$(                                                                 // one expansion per record
        $(#[$m])* #[repr(C)] #[derive(Copy, Clone)]                             // C field order and padding; plain old data
        pub struct $n { $($(#[$fm])* pub $f: $t,)+ }                            // the record, fields exactly as written
    )+}; }                                                                      // Keep the C field order in each expansion
/// The exact C ABI of `ffi/c/l.h` (ABI 5, 64-bit Unix): one Rust item per
/// C type, constant and call, for what the safe layer does not cover.
/// Every function here is `unsafe`: follow each call's ownership and thread
/// rules. Inputs normally live through the call; a watch keeps its
/// callbacks and `arg`. Drop owned value outputs. A failure leaves outputs
/// as they were, except read scratch, a seal's writer handle, a late fill
/// result and an embedded watch pump's `*out`.
///
/// Every callback, plugin function and release returns: one that leaves by
/// `longjmp` or by ending its thread keeps the context busy for good. L
/// computes in a floating-point mode of its own and gives the caller's back
/// when a call ends; callbacks run in the caller's.
///
/// The examples of the calls stand in this frame. `ctx` is a context from
/// [`l_start`], `host` a connection to L in this process
/// ([`L_HOST`]), `link` one to the server on port 5010
/// ([`L_TCP`]), and `err` is NULL: no error text is wanted.
///
/// - Since: ABI 5.
///
/// ```no_run
/// use l::sys::*;
/// use std::{ffi::*, ptr::*}; // c_void, c_int, null, null_mut
/// fn ok(status: l_status) { assert_eq!(status, L_OK) }
/// fn text(s: &[u8]) -> l_bytes {
///     l_bytes { data: s.as_ptr(), len: s.len() }
/// }
/// # fn main() {
/// assert_eq!(text(b"til 4").len, 5);
/// ok(unsafe { l_drop(null_mut(), 0) }); // 0 is no value
/// # }
/// ```
#[allow(non_camel_case_types)]                                                  // C spellings: l_val, l_ctx, ...
pub mod sys {                                                                   // one item for each name of l.h
    use std::ffi::{c_int, c_void};                                              // C's int and void, for callbacks and opaque data
    /// A value handle: an opaque token naming a value in one context. 0 is
    /// never a valid value. A process never uses a token twice; when none is
    /// left for a new value, the call gives L_LIMIT.
    ///
    /// - Example: [`l_atom`].
    /// - Since: ABI 5.
    pub type l_val = u64;                                                       // l.h: typedef uint64_t l_val
    /// A call's result: [`L_OK`] or one of the error codes below.
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn main() -> l::Result<()> {
    /// let codes = [L_OK, L_ARG, L_TYPE, L_RANGE, L_MISSING, L_UNSUPPORTED,
    ///     L_COPY, L_AGAIN, L_TIMEOUT, L_CLOSED, L_THREAD, L_BUSY, L_IO,
    ///     L_REMOTE, L_ENGINE, L_LIMIT, L_CALLBACK, L_OVERLAP, L_INCOMPLETE];
    /// assert!(codes.into_iter().eq(0..19)); // 0 to 18, without a gap
    /// let code: l_status = unsafe { l_drop(null_mut(), 1) }; // no context
    /// assert_eq!(code, L_ARG);
    /// assert_eq!((L_ABI_VERSION, L_ERR_CAP), (5, 256));
    /// # Ok(()) }
    /// ```
    pub type l_status = i32;                                                    // l.h: int32_t; later providers may add codes
    /// [`L_CLIENT`] or [`L_EMBED`]: how [`l_start`] runs the context.
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn text(s: &[u8]) -> l_bytes {
    /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
    /// # fn main() -> l::Result<()> {
    /// let mode: l_mode = L_EMBED;
    /// let mut opts = l_opts { size: size_of::<l_opts>() as u32,
    ///     abi: L_ABI_VERSION, mode, workers: 2,
    ///     flags: L_READ_ONLY | L_SIGNALS | L_CONSOLE, home: text(b"") };
    /// let (mut ctx, mut other) = (null_mut(), null_mut());
    /// unsafe {
    ///     ok(l_start(&opts, &mut ctx, null_mut()));
    ///     opts.mode = L_CLIENT; // which takes no workers and no flags
    ///     let bad = l_start(&opts, &mut other, null_mut());
    ///     assert_eq!(bad, L_ARG);
    ///     ok(l_stop(ctx));
    /// }
    /// # Ok(()) }
    /// ```
    pub type l_mode = u32;                                                      // l_opts.mode
    /// Where [`l_open`] connects: [`L_HOST`] .. [`L_WATCH`].
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn text(s: &[u8]) -> l_bytes {
    /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
    /// # let here = safe.open(l::Open::Host)?;
    /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
    /// let ways: [(l_endpoint, &[u8], u16, l_status); 7] = [
    ///     (L_HOST, b"", 0, L_OK), (L_TCP, b"127.0.0.1", 5010, L_OK),
    ///     (L_LOCAL, b"", 5010, L_OK), (L_UDS_PORT, b"", 5010, L_OK),
    ///     (L_SHM, b"", 5010, L_OK), // on Linux only
    ///     (L_UDS_PATH, b"/tmp/no-such.sock", 0, L_IO), // nobody listens
    ///     (L_WATCH, b"", 0, L_ARG)]; // it needs a function and an fd
    /// let mut to: l_conn_opts = unsafe { std::mem::zeroed() };
    /// (to.size, to.abi) = (size_of::<l_conn_opts>() as u32, L_ABI_VERSION);
    /// for (endpoint, address, port, status) in ways {
    ///     let mut conn = null_mut();
    ///     (to.endpoint, to.address) = (endpoint, text(address));
    ///     to.port = port;
    ///     unsafe {
    ///         assert_eq!(l_open(ctx, &to, &mut conn, err), status);
    ///         if status == L_OK { ok(l_close(conn)) }
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub type l_endpoint = u32;                                                  // l_conn_opts.endpoint
    /// The IPC wire format: [`L_AUTO`], [`L_CLASSIC`] or [`L_V4`].
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn text(s: &[u8]) -> l_bytes {
    /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
    /// # let here = safe.open(l::Open::Host)?;
    /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
    /// let wires: [l_wire; 3] = [L_AUTO, L_CLASSIC, L_V4];
    /// let (mut v, mut frame) = (0, 0);
    /// unsafe {
    ///     ok(l_eval(host, text(b"til 3"), &mut v, err));
    ///     for wire in wires { // l_loads reads each of them
    ///         ok(l_dumps(ctx, v, wire, &mut frame, err));
    ///         ok(l_drop(ctx, frame));
    ///     }
    ///     assert_eq!(l_dumps(ctx, v, 3, &mut frame, err), L_ARG);
    /// }
    /// # Ok(()) }
    /// ```
    pub type l_wire = u32;                                                      // l_conn_opts.wire and l_dumps's format
    /// A lane type: [`L_ANY`] .. [`L_ENUM`].
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn text(s: &[u8]) -> l_bytes {
    /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
    /// # let here = safe.open(l::Open::Host)?;
    /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
    /// let texts: [(l_type, &str); 19] = [(L_ANY, "(::)"), (L_BOOL, "1b"),
    ///     (L_GUID, "0Ng"), (L_BYTE, "0x01"), (L_I16, "1h"), (L_I32, "1i"),
    ///     (L_I64, "1"), (L_F32, "1e"), (L_F64, "1f"), (L_CHAR, "\"a\""),
    ///     (L_SYM, "`a"), (L_TIMESTAMP, "2000.01.01D"), (L_MONTH, "2000.01m"),
    ///     (L_DATE, "2000.01.01"), (L_DATETIME, "2000.01.01T00:00:00"),
    ///     (L_TIMESPAN, "0D"), (L_MINUTE, "00:00"), (L_SECOND, "00:00:00"),
    ///     (L_TIME, "00:00:00.000")];
    /// for (lane, source) in texts { // each type, as L writes a value of it
    ///     let (mut v, mut m) = (0, l_meta::default());
    ///     unsafe {
    ///         ok(l_eval(host, text(source.as_bytes()), &mut v, err));
    ///         ok(l_info(ctx, v, &mut m, err));
    ///     }
    ///     assert_eq!((m.kind, m.r#type), (L_ATOM, lane), "{source}");
    /// }
    /// let (mut v, mut m) = (0, l_meta::default());
    /// unsafe { // l_eval gives an enumeration as symbols; l_enums makes one
    ///     ok(l_eval(host, text(b"side:`buy`sell"), &mut v, err));
    ///     ok(l_drop(ctx, v));
    ///     ok(l_enums(ctx, text(b"side"), [1, 0].as_ptr(), 2, L_NONE,
    ///         &mut v, err));
    ///     ok(l_info(ctx, v, &mut m, err));
    /// }
    /// assert_eq!((m.kind, m.r#type), (L_VECTOR, L_ENUM));
    /// # Ok(()) }
    /// ```
    pub type l_type = u32;                                                      // element type of an atom or vector
    /// A value's shape: [`L_ATOM`] .. [`L_OTHER`].
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn text(s: &[u8]) -> l_bytes {
    /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
    /// # let here = safe.open(l::Open::Host)?;
    /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
    /// let texts: [(l_kind, &str); 7] = [(L_ATOM, "1"), (L_VECTOR, "1 2"),
    ///     (L_LIST, "(1;`a)"), (L_DICT, "`a`b!1 2"), (L_TABLE, "([]a:1 2)"),
    ///     (L_KEYED, "([a:1 2]b:3 4)"), (L_OTHER, "{x+1}")];
    /// for (kind, source) in texts {
    ///     let (mut v, mut m) = (0, l_meta::default());
    ///     unsafe {
    ///         ok(l_eval(host, text(source.as_bytes()), &mut v, err));
    ///         ok(l_info(ctx, v, &mut m, err));
    ///     }
    ///     assert_eq!(m.kind, kind, "{source}");
    /// }
    /// # Ok(()) }
    /// ```
    pub type l_kind = u32;                                                      // l_meta.kind
    /// A vector attribute: [`L_NONE`] .. [`L_GROUPED`].
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn text(s: &[u8]) -> l_bytes {
    /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
    /// # let here = safe.open(l::Open::Host)?;
    /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
    /// let texts: [(l_attr, &str); 5] = [(L_NONE, "1 2"),
    ///     (L_SORTED, "`s#1 2"), (L_UNIQUE, "`u#1 2"),
    ///     (L_PARTED, "`p#1 1 2"), (L_GROUPED, "`g#1 2 1")];
    /// for (attr, source) in texts {
    ///     let (mut v, mut m) = (0, l_meta::default());
    ///     unsafe {
    ///         ok(l_eval(host, text(source.as_bytes()), &mut v, err));
    ///         ok(l_info(ctx, v, &mut m, err));
    ///     }
    ///     assert_eq!(m.attr, attr, "{source}");
    /// }
    /// # Ok(()) }
    /// ```
    pub type l_attr = u32;                                                      // sorted, unique, parted, grouped or none
    /// [`L_FIXED`] or [`L_STREAM`]: how an [`l_build`] writer fills.
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Client)?;
    /// # let (ctx, err) = (safe.raw(), null_mut());
    /// let modes: [(l_build_mode, usize); 2] = [(L_FIXED, 9), (L_STREAM, 0)];
    /// for (mode, len) in modes { // a stream has no length yet
    ///     let spec = l_spec { r#type: L_I64, attr: L_NONE, mode, len };
    ///     let mut out = l_build_out { writer: null_mut(), grain: 0 };
    ///     unsafe {
    ///         ok(l_build(ctx, spec, &mut out, err));
    ///         assert_eq!(out.grain > 0, mode == L_FIXED);
    ///         ok(l_abort(&mut out.writer));
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub type l_build_mode = u32;                                                // l_spec.mode
    opaque!(                                                                    // the three handle types; the provider owns their memory
        /// A context: owns values, connections, writers and an owner thread.
        ///
        /// - Example: [`l_start`].
        /// - Since: ABI 5.
        l_ctx,                                                                  // from l_start, freed by l_stop
        /// A connection: where queries go (in-process host or an L peer).
        ///
        /// - Example: [`l_open`].
        /// - Since: ABI 5.
        l_conn,                                                                 // from l_open, freed by l_close or l_stop
        /// A vector writer: fills a new vector, then seals or aborts.
        ///
        /// - Example: [`l_build`].
        /// - Since: ABI 5.
        l_writer,                                                               // from l_build, consumed by l_seal or l_abort
    );                                                                          // no fields and no size here: Rust can only point at them
    consts!(l_status, u32:                                                      // the ABI's two sizes
        L_ABI_VERSION = 5 => "The ABI this crate speaks: every record's `abi`.",// 0 is refused (L_UNSUPPORTED), another value too
        L_ERR_CAP = 256 => "Bytes an [`l_err`] message can hold.",              // longer diagnostics are cut
    );                                                                          // both also size or fill the records below
    consts!(l_status, i32:                                                      // l_status codes; their names come from l_status_name
        L_OK = 0 => "Success: every output is set and `err.len` is 0.",         // the only success code
        L_ARG = 1 => "A malformed call: NULL, a short size, an unknown flag.",  // also bad names, options and foreign handles
        L_TYPE = 2 => "Wrong type or kind for the call.",                       // a lane mismatch, or a field lookup on a non-table
        L_RANGE = 3 => "Outside the valid range.",                              // item index, read window, partial grain, fd 1010+
        L_MISSING = 4 => "A looked-up name is not there.",                      // l_field with no such column
        L_UNSUPPORTED = 5 => "Not available here: provider, ABI or platform.",  // e.g. L_HOST in a client, a function as an IPC reply
        /// Borrowing needs contiguous, aligned lanes and canonical booleans;
        /// stored and symbol vectors need a copying read; a lease also
        /// needs eligible, exclusive storage. The value stays live.
        L_COPY = 6 => "The lanes cannot be lent or moved: use read.",           // a stored or symbol vector; the value is left as it was
        /// recv keeps the connection; from a watch callback, keep the watch.
        L_AGAIN = 7 => "Nothing yet: poll again (NO_WAIT, a signal).",          // recv; the connection stays open
        /// recv keeps the connection; a reply or send deadline closes it.
        L_TIMEOUT = 8 => "A wait passed its deadline.",                         // recv keeps the connection; eval/call close it
        /// From a watch callback: end the watch quietly.
        L_CLOSED = 9 => "The connection, watch or context is closed.",          // a watch callback returns it to end quietly
        L_THREAD = 10 => "The wrong thread; nothing was done.",                 // off the owner; host calls also need the interpreter thread
        /// A second embedded start, stop inside another call of the context
        /// or a watch fire, or a descriptor L already reads.
        L_BUSY = 11 => "Something is already active; nothing was done.",        // second embedded start, stop inside a call, watched fd
        L_IO = 12 => "An I/O or IPC framing failure.",                          // socket errors and bad frames
        L_REMOTE = 13 => "Peer error, refused login or wrong peer identity.",   // the provider may supply the text
        /// An L error in eval or call on a host connection, a failed
        /// decode of stored lanes, or this crate's check of a provider.
        L_ENGINE = 14 => "A local engine or provider operation failed.",        // includes bad provider outputs caught in Rust
        L_LIMIT = 15 => "A size or resource limit, 'limit in-process included.",// refused allocation, value or frame too large
        /// A caught Rust panic, or an error that carried a success status.
        /// L also refuses a plugin's success without an owned result.
        L_CALLBACK = 16 => "A callback failed without a status of its own.",    // fill, pfor, plugin and watch callbacks
        L_OVERLAP = 17 => "A fixed write overlapped; nothing committed.",       // l_write
        L_INCOMPLETE = 18 => "Unwritten grains prevented sealing.",             // writer consumed without a result
    );                                                                          // a later provider may return more, so match with a default
    consts!(l_mode, u32:                                                        // l_opts.mode and l_opts.flags
        L_CLIENT = 0 => "Mode: a client; queries go to an L process over IPC.", // takes no workers, flags or home
        L_EMBED = 1 => "Mode: embedded; the interpreter runs in this process.", // libembedl only; once per process
        L_READ_ONLY = 1 << 0 => "Embedded: refuse remote IPC writes.",          // as the -b command-line flag
        /// A request under `\T N` takes the process's one ITIMER_REAL. Without
        /// this flag `\T N`, N above 0, is the error `T needs L_SIGNALS`.
        L_SIGNALS = 1 << 1 => "Embedded: install L's SIGINT/SIGALRM handlers.", // also crash handlers where defaults remain
        L_CONSOLE = 1 << 2 => "Embedded: size and set up a terminal stdin.",    // rows/columns from LINES/COLUMNS, editing if TERM allows; runs no console
    );                                                                          // an embedded start may OR the three flags together
    consts!(l_endpoint, u32:                                                    // l_conn_opts.endpoint
        L_HOST = 0 => "In this process: an embedded or plugin context.",        // a client gets L_UNSUPPORTED
        L_TCP = 1 => "TCP to `address`:`port`.",                                // address is the host name
        L_LOCAL = 2 => "Prefer a same-user Unix socket, else loopback TCP.",    // shared memory when both sides support it
        L_UDS_PORT = 3 => "The Unix socket L names after `port`.",              // no fallback
        L_UDS_PATH = 4 => "A Unix socket at the filesystem path `address`.",    // no port
        L_SHM = 5 => "Linux shared memory with mapped replies; else refused.",  // L_UNSUPPORTED elsewhere
        L_WATCH = 6 => "Lend L's event loop a readable fd ([`l_watch_fn`]).",   // needs size 120 and the watch, arg, release and fd fields
    );                                                                          // where l_open connects
    consts!(l_wire, u32:                                                        // l_conn_opts.wire
        L_AUTO = 0 => "Wire: classic for a standalone dump, else negotiated.",  // the peer's version decides which frame a connection uses
        L_CLASSIC = 1 => "Wire: the classic IPC frame.",                        // loads reads both frames
        L_V4 = 2 => "Wire: the V4 frame, which can carry stored values.",       // coded (compressed) vectors travel as they are
    );                                                                          // l_dumps and l_open share these numbers
    consts!(l_recv, i32:                                                        // waits in milliseconds; 0 is each wait's default
        L_WAIT_FOREVER = -1 => "A wait with no bound.",                         // recv's ms, connect_ms and io_ms all take it
        L_NO_WAIT = -2 => "recv polls: L_AGAIN until a whole message is ready.",// a reverse reply can still wait the send deadline
    );                                                                          // any other negative wait is L_ARG
    consts!(l_conn_opts, u32:                                                   // l_conn_opts.flags
        L_INTERRUPT = 1 << 0 => "A signal in a reply poll closes (L_CLOSED).",  // between polls unseen; connect, login ignore it
        L_KEEP_FD = 1 << 1 => "Watch: every end leaves the fd open.",           // watch only, otherwise teardown closes the fd
    );                                                                          // every other bit is refused with L_ARG
    consts!(l_type, u32:                                                        // l_type: lane types
        L_ANY = 0 => "No lane type: a general list or the generic null.",       // the generic null is an L_ATOM of L_ANY
        L_BOOL = 1 => "Boolean lanes: one byte, 0 or 1.",                       // Rust: Bool
        L_GUID = 2 => "GUID lanes: 16 bytes.",                                  // Rust: Guid
        L_BYTE = 4 => "Byte lanes.",                                            // Rust: u8
        L_I16 = 5 => "16-bit integer lanes.",                                   // Rust: i16
        L_I32 = 6 => "32-bit integer lanes.",                                   // Rust: i32
        L_I64 = 7 => "64-bit integer lanes.",                                   // Rust: i64
        L_F32 = 8 => "32-bit float lanes.",                                     // Rust: f32
        L_F64 = 9 => "64-bit float lanes.",                                     // Rust: f64
        L_CHAR = 10 => "Character lanes: one byte.",                            // Rust: Char
        L_SYM = 11 => "Symbol lanes: l_bytes records borrowing the value.",     // Rust: Sym; read them, span gives L_COPY
        L_TIMESTAMP = 12 => "Timestamp lanes: i64 ns since 2000-01-01.",        // Rust: Timestamp
        L_MONTH = 13 => "Month lanes: i32 months since 2000-01.",               // Rust: Month
        L_DATE = 14 => "Date lanes: i32 days since 2000-01-01.",                // Rust: Date
        L_DATETIME = 15 => "Datetime lanes: f64 days since 2000-01-01.",        // Rust: Datetime
        L_TIMESPAN = 16 => "Timespan lanes: i64 nanoseconds.",                  // Rust: Timespan
        L_MINUTE = 17 => "Minute lanes: i32 minutes from midnight.",            // Rust: Minute
        L_SECOND = 18 => "Second lanes: i32 seconds from midnight.",            // Rust: Second
        L_TIME = 19 => "Time lanes: i32 ms from midnight.",                     // Rust: Time
        L_ENUM = 20 => "Enum lanes: i32 codes into a symbol domain.",           // Rust: EnumCode; read-only lanes
    );                                                                          // 3 is unused; a type tag is never negative here
    consts!(l_kind, u32:                                                        // l_kind: what l_info reports
        L_ATOM = 1 => "Kind: one scalar.",                                      // unbox reads it
        L_VECTOR = 2 => "Kind: a typed vector.",                                // span or read reads it
        L_LIST = 3 => "Kind: a general list.",                                  // item reads it
        L_DICT = 4 => "Kind: a dictionary.",                                    // parts splits it
        L_TABLE = 5 => "Kind: a table; `len` counts rows.",                     // field reads a column
        L_KEYED = 6 => "Kind: a keyed table.",                                  // parts gives key and value tables
        L_OTHER = 7 => "Kind: anything else, functions included.",              // call can apply a function
    );                                                                          // new kinds will take new numbers, so expect unknown ones
    consts!(l_attr, u32:                                                        // l_attr: what a vector claims
        L_NONE = 0 => "Attribute: none.",                                       // what a vector gets without a claim
        L_SORTED = 1 => "Attribute: sorted ascending.",                         // `s#
        L_UNIQUE = 2 => "Attribute: every item distinct.",                      // `u#
        L_PARTED = 3 => "Attribute: equal items are adjacent.",                 // `p#
        L_GROUPED = 4 => "Attribute: grouped, with an index.",                  // `g#
    );                                                                          // L verifies a claim when the vector is made
    consts!(l_meta, u32:                                                        // l_meta.flags: known facts; a clear flag says nothing
        L_STORED = 1 << 0 => "The vector is stored (compressed): no span.",     // use read instead
        L_NO_NULLS = 1 << 1 => "The value is known to hold no nulls.",          // empty or scanned null-free I16 through F64 vectors
    );                                                                          // all other bits are reserved
    consts!(l_build_mode, u32:                                                  // l_spec.mode
        L_FIXED = 0 => "Writer of a known length, filled by offset.",           // grain > 0; any thread
        L_STREAM = 1 => "Writer that appends on the owner thread.",             // grain 0; off is always 0
    );                                                                          // the mode is fixed for the writer's life
    records! {                                                                  // the header's records, field for field and in its order
        /// Counted bytes, not NUL-terminated. Inputs live through the
        /// call; symbol outputs borrow their source value. An empty run
        /// may have a NULL `data`. `Copy` copies the pointer, not the bytes.
        ///
        /// - Example: [`l_loads`].
        /// - Since: ABI 5.
        pub struct l_bytes {                                                    // l.h: typedef struct { ... } l_bytes
            /// The first byte of the borrowed range.
            pub data: *const u8,                                                // NULL is allowed when len is 0
            /// The byte count.
            pub len: usize,                                                     // bytes, not characters
        }                                                                       // a view: whoever made it keeps the bytes alive
        /// A diagnostic: `len` bytes of `message`, at most [`L_ERR_CAP`],
        /// not NUL-terminated. Success sets `len` to 0.
        ///
        /// - Example: [`l_eval`].
        /// - Since: ABI 5.
        pub struct l_err {                                                      // l.h: typedef struct { ... } l_err
            /// Bytes written; the bytes past it are unspecified.
            pub len: usize,                                                     // read exactly this many
            /// The text, which may hold NUL bytes.
            pub message: [u8; L_ERR_CAP as usize],                              // not NUL-terminated
        }                                                                       // 264 bytes, so callers may keep it on the stack
        /// [`l_start`]'s options. `size` is `size_of::<l_opts>()` (40 or
        /// more) and `abi` is [`L_ABI_VERSION`]; anything else is refused.
        ///
        /// - Example: [`l_mode`].
        /// - Since: ABI 5.
        pub struct l_opts {                                                     // l.h: typedef struct { ... } l_opts
            /// `size_of::<l_opts>()`: the provider reads only what fits.
            pub size: u32,                                                      // 40 or more; smaller is L_ARG
            /// [`L_ABI_VERSION`]; 0 or another ABI is L_UNSUPPORTED.
            pub abi: u32,                                                       // L_ABI_VERSION; 0 refused
            /// [`L_CLIENT`] or [`L_EMBED`].
            pub mode: l_mode,                                                   // a client takes no workers, flags or home
            /// Embedded worker threads; 0 takes the environment variable
            /// `L_NW`, or else one for each physical core, at most 48.
            pub workers: u32,                                                   // embedded only
            /// [`L_READ_ONLY`] | [`L_SIGNALS`] | [`L_CONSOLE`]; embedded only.
            pub flags: u32,                                                     // L_ARG for a client
            /// Embedded home directory; empty takes the environment
            /// variable `LHOME`, or else `$HOME/l/`, or else the working
            /// folder.
            pub home: l_bytes,                                                  // empty: LHOME, then $HOME/l/
        }                                                                       // `size` lets a newer caller talk to an older provider
        /// [`l_open`]'s options: `size` 88 or more (120 for [`L_WATCH`]),
        /// `abi` [`L_ABI_VERSION`], `reserved` and `reserved2` 0.
        ///
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// use std::os::fd::AsRawFd;
        /// unsafe extern "C" fn quiet(_: *mut l_ctx, _: *mut l_conn, _: c_int,
        ///     _: *mut c_void, _: *mut l_err) -> l_status { L_OK } // go on
        /// let tcp = l_conn_opts { size: size_of::<l_conn_opts>() as u32,
        ///     abi: L_ABI_VERSION, endpoint: L_TCP,
        ///     address: text(b"127.0.0.1"), user: text(b"me"),
        ///     pass: text(b"secret"), connect_ms: 2000, io_ms: 5000,
        ///     wire: L_AUTO, port: 5010, flags: L_INTERRUPT, reserved: 0,
        ///     watch: None, arg: null_mut(), release: None, fd: 0,
        ///     reserved2: 0 };
        /// let (reader, _writer) = std::io::pipe().unwrap();
        /// let none = text(b"");
        /// let pipe = l_conn_opts { endpoint: L_WATCH, address: none,
        ///     user: none, pass: none, connect_ms: 0, io_ms: 0, port: 0,
        ///     flags: L_KEEP_FD, watch: Some(quiet), fd: reader.as_raw_fd(),
        ///     ..tcp };
        /// for to in [tcp, pipe] {
        ///     let mut conn = null_mut();
        ///     unsafe {
        ///         ok(l_open(ctx, &to, &mut conn, err));
        ///         ok(l_close(conn)); // L_KEEP_FD: the pipe stays open
        ///     }
        /// }
        /// # Ok(()) }
        /// ```
        pub struct l_conn_opts {                                                // l.h: typedef struct { ... } l_conn_opts
            /// `size_of::<l_conn_opts>()`: 88 or more, 120 for [`L_WATCH`].
            pub size: u32,                                                      // the provider reads only what fits
            /// [`L_ABI_VERSION`]; 0 or another ABI is L_UNSUPPORTED.
            pub abi: u32,                                                       // L_ABI_VERSION; 0 refused
            /// [`L_HOST`] .. [`L_WATCH`].
            pub endpoint: l_endpoint,                                           // where the connection goes
            /// The TCP host or the socket path; empty for the others.
            pub address: l_bytes,                                               // host name, or socket path; empty for the port endpoints
            /// Login user; empty for none.
            pub user: l_bytes,                                                  // login name; empty: none is sent
            /// Login password; empty for none.
            pub pass: l_bytes,                                                  // sent as given, so mind plain TCP
            /// Bound on connect and login in ms; 0 is 10 s.
            pub connect_ms: i32,                                                // connect and login bound in ms; 0: 10 s, -1: none
            /// Bound on reply waits and send stalls in ms; 0 is none and 30 s.
            pub io_ms: i32,                                                     // reply and send-stall bound in ms; 0: none and 30 s
            /// [`L_AUTO`], [`L_CLASSIC`] or [`L_V4`].
            pub wire: l_wire,                                                   // L_SHM with L_CLASSIC is L_ARG
            /// The TCP port, or the port that names the Unix socket.
            pub port: u16,                                                      // must be 0 for L_UDS_PATH and L_WATCH
            /// [`L_INTERRUPT`], or [`L_KEEP_FD`] on a watch; others are L_ARG.
            pub flags: u32,                                                     // L_INTERRUPT, or L_KEEP_FD on a watch; other bits are L_ARG
            /// Must be 0, else L_ARG.
            pub reserved: u32,                                                  // must be 0 (L_ARG): the tail word, so new fields start at 88
            /// [`L_WATCH`]: called each time `fd` is readable.
            pub watch: l_watch_fn,                                              // @88 L_WATCH's callback; None for every other endpoint
            /// [`L_WATCH`]: passed to `watch` and `release`.
            pub arg: *mut c_void,                                               // @96 kept only by a successful watch open
            /// [`L_WATCH`]: called once after the last fire, or `None`.
            pub release: l_free_fn,                                             // @104 optional teardown on the interpreter thread
            /// [`L_WATCH`]: the descriptor L reads, 3 .. 1009.
            pub fd: i32,                                                        // @112 an open fd, 3 through 1009, not one L reads
            /// Must be 0, else L_ARG.
            pub reserved2: u32,                                                 // @116 must be 0 (L_ARG): the tail word past the watch fields
        }                                                                       // zero is a valid default for every field from connect_ms on
        /// A run of lanes: `len` lanes of `type` at `data`. A NULL `data`
        /// with `len > 0` in a write is a run of nulls.
        ///
        /// - Example: [`l_array`].
        /// - Since: ABI 5.
        pub struct l_slice {                                                    // l.h: typedef struct { ... } l_slice
            /// The lane type; it must match the vector's.
            pub r#type: l_type,                                                 // L_TYPE otherwise
            /// The lane count, not bytes.
            pub len: usize,                                                     // lanes of r#type
            /// The first lane; may be NULL when `len` is 0.
            pub data: *const c_void,                                            // NULL with len > 0 in a write: nulls
        }                                                                       // type and length travel together, so L can check both
        /// One item of a general list, as [`l_read`] with [`L_ANY`] gives it.
        /// `kind`, `type` and `len` are [`l_info`]'s, but a symbol atom's `len`
        /// counts its bytes and a table on disk has `usize::MAX`: not counted.
        ///
        /// - Example: below.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let mut v = 0;
        /// let none = l_elem { kind: 0, r#type: L_ANY, len: 0,
        ///     r#as: l_cell { data: null() } };
        /// let mut two = [none; 2];
        /// let out = two.as_mut_ptr().cast();
        /// unsafe {
        ///     ok(l_eval(host, text(b"(42;\"abc\")"), &mut v, err));
        ///     ok(l_read(ctx, v, 0, L_ANY, 2, out, err)); // both items
        ///     assert_eq!((two[0].kind, two[0].r#as.i64), (L_ATOM, 42));
        ///     assert_eq!(*two[1].r#as.data.cast::<[u8; 3]>(), *b"abc");
        /// }
        /// # Ok(()) }
        /// ```
        pub struct l_elem {                                                     // l.h: typedef struct { ... } l_elem
            /// Its shape: L_ATOM, L_VECTOR, L_LIST and so on.
            pub kind: l_kind,                                                   // this and type say which member of as holds
            /// Its lane type, or [`L_ANY`].
            pub r#type: l_type,                                                 // L_ANY where none applies
            /// Its length; a symbol atom's bytes.
            pub len: usize,                                                     // usize::MAX: a table on disk, not counted
            /// Its value or a pointer to it.
            pub r#as: l_cell,                                                   // data NULL: l_item gives it
        }                                                                       // copying it copies the pointer, not what it points to
        /// One [`l_table`] column: its name and its vector or list.
        ///
        /// - Example: [`l_table`].
        /// - Since: ABI 5.
        pub struct l_column {                                                   // l.h: typedef struct { ... } l_column
            /// The column name, borrowed for the call.
            pub name: l_bytes,                                                  // a repeated name gets a number (a, a1)
            /// The column's vector or list; it stays the caller's.
            pub col: l_val,                                                     // the table retains its columns
        }                                                                       // one per column, in the order of the table
        /// [`l_build`]'s request: lane type, attribute, mode, length.
        ///
        /// - Example: [`l_write`].
        /// - Since: ABI 5.
        pub struct l_spec {                                                     // l.h: typedef struct { ... } l_spec
            /// The lane type of the new vector.
            pub r#type: l_type,                                                 // every write must use it
            /// The attribute the sealed vector claims.
            pub attr: l_attr,                                                   // applied at seal
            /// [`L_FIXED`] or [`L_STREAM`].
            pub mode: l_build_mode,                                             // fixed: by offset; stream: appends
            /// Fixed: the length; stream: 0.
            pub len: usize,                                                     // lanes
        }                                                                       // passed by value to l_build
        /// [`l_build`]'s answer: the writer and its grain.
        ///
        /// - Example: [`l_write`].
        /// - Since: ABI 5.
        pub struct l_build_out {                                                // l.h: typedef struct { ... } l_build_out
            /// The writer, the caller's until seal or abort.
            pub writer: *mut l_writer,                                          // l_stop destroys it too
            /// Lanes per write unit: positive for fixed writers, 0 for streams.
            pub grain: usize,                                                   // fixed writes take whole grains but the tail
        }                                                                       // writer must reach l_seal or l_abort
        /// [`l_call`]'s target: exactly one of a name or a function value.
        ///
        /// - Example: [`l_call`].
        /// - Since: ABI 5.
        pub struct l_target {                                                   // l.h: typedef struct { ... } l_target
            /// A global's name; empty for a function value.
            pub text: l_bytes,                                                  // name of the function when r#fn is 0
            /// A callable value (host connections only); 0 for a name.
            pub r#fn: l_val,                                                    // over IPC: L_UNSUPPORTED
        }                                                                       // set one field and leave the other zero
    }                                                                           // l_meta and l_lease follow by hand: one is aligned, one not Copy
    /// [`l_info`]'s answer: kind, type, attribute, fact flags and length
    /// (rows for a table). 32 bytes, 16-aligned, every byte defined.
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
    /// # fn text(s: &[u8]) -> l_bytes {
    /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
    /// # let here = safe.open(l::Open::Host)?;
    /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
    /// # let other = l::Ctx::start(l::Start::Client)?;
    /// # let client = other.raw(); // a client context
    /// let (mut v, mut m, n) = (0, l_meta::default(), 1 << 20);
    /// let spec = l_spec { r#type: L_I64, attr: L_NONE, mode: L_FIXED,
    ///     len: n };
    /// let mut out = l_build_out { writer: null_mut(), grain: 0 };
    /// let nulls = l_slice { r#type: L_I64, len: n, data: null() };
    /// unsafe {
    ///     ok(l_eval(host, text(b"0#0"), &mut v, err));
    ///     ok(l_info(ctx, v, &mut m, err));
    ///     assert_eq!((m.kind, m.r#type, m.attr), (L_VECTOR, L_I64, L_NONE));
    ///     assert_eq!((m.len, m.flags, m.reserved), (0, L_NO_NULLS, 0));
    ///     ok(l_build(client, spec, &mut out, err));
    ///     ok(l_write(out.writer, 0, nulls, err));
    ///     ok(l_seal(&mut out.writer, &mut v, err)); // which compresses it
    ///     ok(l_info(client, v, &mut m, err));
    ///     assert_eq!(m.flags, L_STORED); // so l_span would give L_COPY
    /// }
    /// # Ok(()) }
    /// ```
    #[repr(C, align(16))]                                                       // l_meta's L_ALIGN(16)
    #[derive(Copy, Clone, Debug, Default)]                                      // Debug, and Default zeroes every field, reserved included
    pub struct l_meta {                                                         // l.h's l_meta, and the safe layer's Meta
        /// The shape: [`L_ATOM`] .. [`L_OTHER`].
        pub kind: l_kind,                                                       // what the value is
        /// The lane type of an atom or vector; [`L_ANY`] when there is none.
        pub r#type: l_type,                                                     // unbox, span and read need exactly this
        /// The vector's attribute: [`L_NONE`] .. [`L_GROUPED`].
        pub attr: l_attr,                                                       // what the vector claims
        /// Facts: [`L_STORED`], [`L_NO_NULLS`]; a clear bit says nothing.
        pub flags: u32,                                                         // facts, never counts
        /// Items, or rows for a table.
        pub len: u64,                                                           // a table's row count
        /// Always 0, so that no byte of the record is padding.
        pub reserved: u64,                                                      // l_info writes 0
    }                                                                           // 16-byte aligned, as l.h demands
    /// What an [`l_elem`] holds: a symbol atom's name or a vector's lanes at
    /// `data`, borrowed from the list, or another atom's value in the member
    /// of its type. `data` is NULL for what can't be lent: a GUID atom, `::`,
    /// a symbol or stored vector, misaligned lanes, booleans other than 0 and
    /// 1, and any list, dictionary, table or function.
    ///
    /// - Example: [`l_elem`].
    /// - Since: ABI 5.
    #[repr(C)] #[derive(Copy, Clone)]                                           // eight bytes, whichever member it is
    pub union l_cell {                                                          // l.h: typedef union { ... } l_cell
        /// A name or lanes, borrowed from the list, or NULL.
        pub data: *const c_void,                                                // valid while the list lives
        /// A long, timestamp or timespan.
        pub i64: i64,                                                           // L_I64, L_TIMESTAMP, L_TIMESPAN
        /// A float or datetime.
        pub f64: f64,                                                           // L_F64, L_DATETIME
        /// An int, month, date, minute, second or time.
        pub i32: i32,                                                           // L_I32 and the 4-byte times
        /// A real.
        pub f32: f32,                                                           // L_F32
        /// A short.
        pub i16: i16,                                                           // L_I16
        /// A boolean, byte or char.
        pub u8: u8,                                                             // L_BOOL, L_BYTE, L_CHAR
    }                                                                           // kind and type of the l_elem say which
    /// A lease's release: call it exactly once, from any thread.
    ///
    /// - Example: [`l_fill`].
    /// - Since: ABI 5.
    pub type l_release_fn = Option<unsafe extern "C" fn(lease: *const l_lease)>;// frees the lease and its lanes
    /// Vector lanes moved out of a context by [`l_span`] with `owned` set.
    /// `span` is valid until `release(lease)` runs, even after close or stop.
    ///
    /// - Example: [`l_fill`].
    /// - Since: ABI 5.
    #[repr(C)]                                                                  // C layout; not Copy: one owner releases it
    pub struct l_lease {                                                        // owned lanes plus the function that frees them
        /// The leased lanes: immutable, valid until `release` runs.
        pub span: l_slice,                                                      // the lanes and their type
        /// Frees the lanes and this lease: call it once, with this lease.
        pub release: l_release_fn,                                              // any thread
    }                                                                           // release takes the lease's own address
    /// [`l_fill`]'s callback: called once, synchronously on the calling
    /// thread, with exclusive, aligned, zeroed lanes. Keep no pointer to
    /// them after it returns: applying an attribute may replace them.
    ///
    /// - Example: [`l_fill`].
    /// - Since: ABI 5.
    pub type l_fill_fn = Option<unsafe extern "C" fn(data: *mut c_void,         // the lanes, lent for this call only
        len: usize, user: *mut c_void, err: *mut l_err) -> l_status>;           // count, your pointer, your error out
    /// [`l_pfor`]'s callback: process `begin..end` on the caller or a pool
    /// thread; calls may overlap. Never make an owner-only call from it,
    /// even when it runs on the owner.
    ///
    /// - Example: [`l_pfor`].
    /// - Since: ABI 5.
    pub type l_pfor_fn = Option<unsafe extern "C" fn(begin: usize, end: usize,  // one grain-sized range
        user: *mut c_void, err: *mut l_err) -> l_status>;                       // your pointer and your error out
    /// A plugin entry point, as [`plugin!`](crate::plugin) exports it. The
    /// context and arguments are lent for the call; on L_OK `out` must hold
    /// one owned value of that context (`l_keep` an argument to return it).
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn main() -> l::Result<()> {
    /// # let safe = l::Ctx::start(l::Start::Client)?;
    /// # let ctx = safe.raw();
    /// unsafe extern "C" fn first(ctx: *mut l_ctx, args: *const l_val,
    ///     len: usize, out: *mut l_val, err: *mut l_err) -> l_status {
    ///     if len == 0 { return L_ARG; }
    ///     unsafe { l_keep(ctx, *args, out, err) } // an argument is lent
    /// }
    /// let entry: l_plugin_fn = Some(first);
    /// let (n, mut v, mut out) = (1i64, 0, 0);
    /// unsafe {
    ///     assert_eq!(l_atom(ctx, L_I64, (&raw const n).cast(), &mut v,
    ///         null_mut()), L_OK);
    ///     assert_eq!(entry.unwrap()(ctx, &v, 1, &mut out, null_mut()), L_OK);
    /// }
    /// # Ok(()) }
    /// ```
    pub type l_plugin_fn = Option<unsafe extern "C" fn(ctx: *mut l_ctx,         // the call's context, lent
        args: *const l_val, len: usize, out: *mut l_val,                        // borrowed arguments, the result out
        err: *mut l_err) -> l_status>;                                          // and the error out
    /// [`L_WATCH`]'s release: once, on the interpreter thread, when the
    /// watch ends, after any running callback returns and before L closes
    /// the fd. It must not open a watch on that fd, or wait for its other end.
    ///
    /// - Example: [`l_watch_fn`].
    /// - Since: ABI 5.
    pub type l_free_fn = Option<unsafe extern "C" fn(arg: *mut c_void)>;        // gets l_conn_opts.arg; never called if the open fails
    /// [`L_WATCH`]'s callback: `fd` is readable. `ctx`, `host` and the fd
    /// are lent for this call; keep state in `arg`. L_OK or L_AGAIN keeps
    /// the watch, L_CLOSED ends it quietly, any other status is reported
    /// and ends it. Readiness is level-triggered: a watch that cannot read
    /// must end. Never close or pump this watch from its own callback.
    ///
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::sys::*; use std::{ffi::*, ptr::*};
    /// # fn main() -> l::Result<()> {
    /// unsafe extern "C" fn fire(_ctx: *mut l_ctx, _host: *mut l_conn,
    ///     _fd: c_int, arg: *mut c_void, _err: *mut l_err) -> l_status {
    ///     unsafe { *arg.cast::<u32>() += 1 };
    ///     L_CLOSED // end the watch
    /// }
    /// unsafe extern "C" fn ended(arg: *mut c_void) {
    ///     unsafe { *arg.cast::<u32>() += 10 };
    /// }
    /// use std::os::fd::IntoRawFd;
    /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
    /// # let ctx = safe.raw();
    /// let (reader, writer) = std::io::pipe().unwrap();
    /// drop(writer); // the end of a stream is readable
    /// let (mut count, mut conn, mut none) = (0u32, null_mut(), 0);
    /// let watch: l_watch_fn = Some(fire);
    /// let release: l_free_fn = Some(ended);
    /// let mut opts: l_conn_opts = unsafe { std::mem::zeroed() };
    /// opts.size = size_of::<l_conn_opts>() as u32;
    /// opts.abi = L_ABI_VERSION;
    /// (opts.endpoint, opts.watch, opts.release) = (L_WATCH, watch, release);
    /// (opts.fd, opts.arg) = (reader.into_raw_fd(), (&raw mut count).cast());
    /// unsafe {
    ///     assert_eq!(l_open(ctx, &opts, &mut conn, null_mut()), L_OK);
    ///     assert_eq!(l_recv(conn, 1000, &mut none, null_mut()), L_OK);
    ///     assert_eq!(l_close(conn), L_OK); // L has closed the reader
    /// }
    /// assert_eq!(count, 11); // one call, one release
    /// # Ok(()) }
    /// ```
    pub type l_watch_fn = Option<unsafe extern "C" fn(ctx: *mut l_ctx,          // a fresh context for this fire
        host: *mut l_conn, fd: c_int, arg: *mut c_void,                         // its L_HOST conn, the fd, your arg
        err: *mut l_err) -> l_status>;                                          // and the error out
    unsafe extern "C" {                                                         // the 32 exported calls; libl or libembedl defines them
        /// Start a context on this thread, its owner; `*out` is the
        /// caller's until [`l_stop`]. A second embedded start is L_BUSY. A
        /// start that fails can be tried again. Stop the context before its
        /// thread ends: no other thread can.
        ///
        /// - Owner: `*out` is yours until [`l_stop`].
        /// - Errors: L_ARG for options that don't fit, L_UNSUPPORTED for
        ///   another ABI or an embedded start with libl, L_RANGE for too many
        ///   workers, L_BUSY, L_CLOSED after an embedded stop, L_ENGINE or
        ///   L_LIMIT if L can't start.
        /// - Thread: any, which becomes the owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn main() -> l::Result<()> {
        /// unsafe { // start, open, eval, call, read, close, stop
        ///     let none = l_bytes { data: null(), len: 0 };
        ///     let text = |s: &[u8]| l_bytes { data: s.as_ptr(),
        ///         len: s.len() };
        ///     let opts = l_opts { size: size_of::<l_opts>() as u32,
        ///         abi: L_ABI_VERSION, mode: L_EMBED, workers: 0, flags: 0,
        ///         home: none };
        ///     let mut ctx = null_mut::<l_ctx>();
        ///     let mut conn = null_mut::<l_conn>();
        ///     let mut err = l_err { len: 0, message: [0; 256] };
        ///     assert_eq!(l_start(&opts, &mut ctx, &mut err), L_OK);
        ///     let here = l_conn_opts { size: size_of::<l_conn_opts>() as u32,
        ///         abi: L_ABI_VERSION, endpoint: L_HOST, address: none,
        ///         user: none, pass: none, connect_ms: 0, io_ms: 0,
        ///         wire: L_AUTO, port: 0, flags: 0, reserved: 0,
        ///         watch: None, arg: null_mut(),
        ///         release: None, fd: 0, reserved2: 0 };
        ///     assert_eq!(l_open(ctx, &here, &mut conn, &mut err), L_OK);
        ///     let (mut v, mut sum, mut twin): (l_val, u64, u64) = (0, 0, 0);
        ///     let source = text(b"til 4");
        ///     assert_eq!(l_eval(conn, source, &mut v, &mut err), L_OK);
        ///     let target = l_target { text: text(b"sum"), r#fn: 0 };
        ///     let done = l_call(conn, target, &v, 1, &mut sum, &mut err);
        ///     assert_eq!(done, L_OK);
        ///     assert_eq!(l_keep(ctx, sum, &mut twin, &mut err), L_OK);
        ///     let (mut n, mut two) = (0i64, [0i64; 2]);
        ///     let mut m = l_meta::default();
        ///     let out = (&raw mut n).cast();
        ///     assert_eq!(l_unbox(ctx, twin, L_I64, out, &mut err), L_OK);
        ///     let out = two.as_mut_ptr().cast();
        ///     assert_eq!(l_read(ctx, v, 2, L_I64, 2, out, &mut err), L_OK);
        ///     assert_eq!(l_info(ctx, v, &mut m, &mut err), L_OK);
        ///     assert_eq!((n, two), (6, [2, 3]));
        ///     assert_eq!((m.kind, m.r#type), (L_VECTOR, L_I64));
        ///     assert_eq!((m.attr, m.len, m.reserved), (L_NONE, 4, 0));
        ///     assert_eq!(m.flags & L_STORED, 0); // its lanes can be lent
        ///     let mut side = 0; // an enum needs a domain in L
        ///     let source = text(b"side:`a`b");
        ///     assert_eq!(l_eval(conn, source, &mut side, &mut err), L_OK);
        ///     let mut e = 0; // `side$`b`a
        ///     let (name, codes) = (text(b"side"), [1, 0]);
        ///     assert_eq!(l_enums(ctx, name, codes.as_ptr(), 2, L_NONE, &mut e,
        ///         &mut err), L_OK);
        ///     let source = text(b"'oops");
        ///     assert_eq!(l_eval(conn, source, &mut v, &mut err), L_ENGINE);
        ///     assert_eq!(&err.message[..err.len], b"oops"); // v is as it was
        ///     for value in [v, sum, twin, side, e] {
        ///         assert_eq!(l_drop(ctx, value), L_OK);
        ///     }
        ///     assert_eq!((l_close(conn), l_stop(ctx)), (L_OK, L_OK));
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_start(opts: *const l_opts, out: *mut *mut l_ctx,               // options in, the context out
            err: *mut l_err) -> l_status;                                       // L_ARG on a bad record or client extras
        /// Stop a started context on its owner thread: frees every value,
        /// connection and writer (leases survive); never stop it again. An
        /// embedded stop is final. L_THREAD (off the owner, or a callback's
        /// context) and L_BUSY (while an eval, call, close, fill or pfor of
        /// this context runs, and in an embedded watch fire or pump) leave
        /// the context live.
        ///
        /// - Owner: ends `ctx` and all it holds.
        /// - Errors: L_ARG for NULL, L_THREAD, L_BUSY, L_UNSUPPORTED in a
        ///   plugin.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// let opts = l_opts { size: size_of::<l_opts>() as u32,
        ///     abi: L_ABI_VERSION, mode: L_CLIENT, workers: 0, flags: 0,
        ///     home: text(b"") };
        /// let mut mine = null_mut();
        /// unsafe {
        ///     ok(l_start(&opts, &mut mine, null_mut()));
        ///     ok(l_stop(mine)); // every value of it ends too
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_stop(ctx: *mut l_ctx) -> l_status;                             // THREAD/BUSY: did nothing
        /// Open a connection; `*out` is the caller's until [`l_close`] or
        /// [`l_stop`]. Owner only.
        ///
        /// - Owner: `*out` is yours; `opts` is lent.
        /// - Errors: L_ARG, L_UNSUPPORTED, L_IO if nobody listens, L_TIMEOUT,
        ///   L_REMOTE for a refused login, L_RANGE for a long path or a large
        ///   descriptor, L_BUSY for a descriptor that L reads.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let mut to: l_conn_opts = unsafe { std::mem::zeroed() };
        /// to.size = size_of::<l_conn_opts>() as u32;
        /// to.abi = L_ABI_VERSION; // a 0 elsewhere is the default
        /// to.endpoint = L_TCP;
        /// to.address = text(b"127.0.0.1");
        /// to.port = 5010;
        /// let mut conn = null_mut::<l_conn>();
        /// unsafe {
        ///     ok(l_open(ctx, &to, &mut conn, err));
        ///     ok(l_close(conn));
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_open(ctx: *mut l_ctx, opts: *const l_conn_opts,                // the context and the options
            out: *mut *mut l_conn, err: *mut l_err) -> l_status;                // the connection out; L_UNSUPPORTED, L_IO, ...
        /// Free a connection handle, once, even after its socket or watch
        /// ended; values it returned stay valid. L_THREAD, and L_BUSY in the
        /// watch's own callback, leave the handle live.
        ///
        /// - Owner: ends `conn`.
        /// - Errors: L_ARG for NULL, L_THREAD, L_BUSY.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let mut to: l_conn_opts = unsafe { std::mem::zeroed() };
        /// to.size = size_of::<l_conn_opts>() as u32;
        /// to.abi = L_ABI_VERSION; // endpoint 0 is L_HOST
        /// let (mut conn, mut v, mut n) = (null_mut(), 0, 0i64);
        /// unsafe {
        ///     ok(l_open(ctx, &to, &mut conn, err));
        ///     ok(l_eval(conn, text(b"6*7"), &mut v, err));
        ///     ok(l_close(conn)); // v belongs to ctx, so it stays
        ///     ok(l_unbox(ctx, v, L_I64, (&raw mut n).cast(), err));
        /// }
        /// assert_eq!(n, 42);
        /// # Ok(()) }
        /// ```
        pub fn l_close(conn: *mut l_conn) -> l_status;                          // THREAD/BUSY: did nothing
        /// A new owned handle to `val`; the ownership of `val` is unchanged.
        ///
        /// - Owner: `*out` is yours, apart from `val`.
        /// - Errors: L_ARG for a stale handle, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let (n, mut v, mut twin, mut back) = (7i64, 0, 0, 0i64);
        /// unsafe {
        ///     ok(l_atom(ctx, L_I64, (&raw const n).cast(), &mut v, err));
        ///     ok(l_keep(ctx, v, &mut twin, err));
        ///     ok(l_drop(ctx, v)); // twin still holds the 7
        ///     ok(l_unbox(ctx, twin, L_I64, (&raw mut back).cast(), err));
        ///     ok(l_drop(ctx, twin)); // now it goes
        /// }
        /// assert_eq!(back, 7);
        /// # Ok(()) }
        /// ```
        pub fn l_keep(ctx: *mut l_ctx, val: l_val, out: *mut l_val,             // the value, the new handle out
            err: *mut l_err) -> l_status;                                       // owner only; a stale handle is L_ARG
        /// Release a value handle. 0 is L_OK anywhere; for any other handle
        /// a NULL ctx is L_ARG and another thread L_THREAD (kept). On the
        /// owner, a stale handle or a borrowed plugin argument is an L_OK
        /// no-op.
        ///
        /// - Owner: ends the handle.
        /// - Errors: L_ARG, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let (n, mut v, mut m) = (7i64, 0, l_meta::default());
        /// unsafe {
        ///     ok(l_atom(ctx, L_I64, (&raw const n).cast(), &mut v, err));
        ///     ok(l_drop(ctx, v));
        ///     assert_eq!(l_info(ctx, v, &mut m, err), L_ARG); // it is gone
        ///     ok(l_drop(ctx, 0)); // 0 is no value: nothing to do
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_drop(ctx: *mut l_ctx, val: l_val) -> l_status;                 // THREAD: kept
        /// Describe a value: kind, type, attribute, facts, length.
        ///
        /// - Owner: `*out` is a copy.
        /// - Errors: L_ARG for a stale handle.
        /// - Thread: any.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut v, mut m) = (0, l_meta::default());
        /// unsafe {
        ///     ok(l_eval(host, text(b"`s#1 2 3"), &mut v, err));
        ///     ok(l_info(ctx, v, &mut m, err));
        /// }
        /// assert_eq!((m.kind, m.r#type), (L_VECTOR, L_I64));
        /// assert_eq!((m.attr, m.len), (L_SORTED, 3));
        /// # Ok(()) }
        /// ```
        pub fn l_info(ctx: *const l_ctx, val: l_val, out: *mut l_meta,          // any thread while val lives
            err: *mut l_err) -> l_status;                                       // facts cached at publication; a bad handle is L_ARG
        /// The element at `index` of a vector or list, as a new value. An
        /// enum's resolves to its domain's symbol; L_TYPE if that is gone.
        ///
        /// - Owner: `*out` is yours.
        /// - Errors: L_TYPE for a value without items, L_RANGE past the end,
        ///   L_ARG, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut v, mut one, mut n) = (0, 0, 0i64);
        /// unsafe {
        ///     ok(l_eval(host, text(b"10 20"), &mut v, err));
        ///     ok(l_item(ctx, v, 1, &mut one, err));
        ///     ok(l_unbox(ctx, one, L_I64, (&raw mut n).cast(), err));
        ///     assert_eq!(l_item(ctx, v, 2, &mut one, err), L_RANGE);
        /// }
        /// assert_eq!(n, 20);
        /// # Ok(()) }
        /// ```
        pub fn l_item(ctx: *mut l_ctx, seq: l_val, index: usize,                // a vector or a list, not a table
            out: *mut l_val, err: *mut l_err) -> l_status;                      // L_RANGE past the end
        /// A new atom of `type` copied from `data`.
        ///
        /// - Owner: `*out` is yours; `data` is lent.
        /// - Errors: L_TYPE for L_ANY and L_ENUM, L_ARG for NULL, a bad boolean
        ///   or a NUL in a symbol, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let day = 9497i32; // days since 2000-01-01
        /// let name: l_bytes = text(b"IBM"); // a symbol comes from an l_bytes
        /// let (mut date, mut sym): (l_val, l_val) = (0, 0);
        /// unsafe {
        ///     let from = (&raw const day).cast();
        ///     ok(l_atom(ctx, L_DATE, from, &mut date, err));
        ///     let from = (&raw const name).cast();
        ///     ok(l_atom(ctx, L_SYM, from, &mut sym, err));
        ///     ok(l_drop(ctx, date)); // both are ours
        ///     ok(l_drop(ctx, sym));
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_atom(ctx: *mut l_ctx, r#type: l_type, data: *const c_void,     // one lane of type at data
            out: *mut l_val, err: *mut l_err) -> l_status;                      // the lane is copied, so data may go away
        /// Copy one atom of exactly `type` into `out`; nothing converts. For
        /// L_SYM `out` gets an `l_bytes` whose bytes borrow the atom.
        ///
        /// - Owner: `*out` is a copy.
        /// - Errors: L_TYPE for another type or a non-atom, L_ARG.
        /// - Thread: any.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let (x, mut v, mut back, mut n) = (2.5f64, 0, 0f64, 0i64);
        /// unsafe {
        ///     ok(l_atom(ctx, L_F64, (&raw const x).cast(), &mut v, err));
        ///     ok(l_unbox(ctx, v, L_F64, (&raw mut back).cast(), err));
        ///     let out = (&raw mut n).cast(); // a float isn't made a long
        ///     assert_eq!(l_unbox(ctx, v, L_I64, out, err), L_TYPE);
        /// }
        /// assert_eq!(back, 2.5);
        /// # Ok(()) }
        /// ```
        pub fn l_unbox(ctx: *const l_ctx, atom: l_val, r#type: l_type,          // any thread while atom lives
            out: *mut c_void, err: *mut l_err) -> l_status;                     // L_TYPE on any other type
        /// A new vector copied from `data`'s lanes, with `attr`.
        ///
        /// - Owner: `*out` is yours; `data` is lent.
        /// - Errors: L_TYPE for L_ANY and L_ENUM, L_ARG, L_ENGINE for an
        ///   attribute that doesn't hold, L_LIMIT, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let lanes = [1.5f64, 2.5, 5.0];
        /// let data = l_slice { r#type: L_F64, len: lanes.len(),
        ///     data: lanes.as_ptr().cast() };
        /// let mut v = 0;
        /// unsafe {
        ///     ok(l_array(ctx, data, L_SORTED, &mut v, err)); // a copy
        ///     ok(l_drop(ctx, v));
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_array(ctx: *mut l_ctx, data: l_slice, attr: l_attr,            // lanes borrowed for the call
            out: *mut l_val, err: *mut l_err) -> l_status;                      // the lanes are copied; attr is checked against them
        /// A new vector of `len` zeroed lanes that `fill` writes once. A
        /// failure before the callback leaves `*out`; after it, `*out` is an
        /// owned vector without the attribute, booleans as 0/1, to drop.
        ///
        /// - Owner: `*out` is yours.
        /// - Errors: the callback's status, L_TYPE for L_SYM, L_ANY and L_ENUM,
        ///   L_ARG for a bad boolean, L_ENGINE for an attribute that doesn't
        ///   hold, L_THREAD.
        /// - Thread: owner; `fill` runs on it.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let ctx = safe.raw();
        /// unsafe extern "C" fn count(data: *mut c_void, len: usize,
        ///     _user: *mut c_void, _err: *mut l_err) -> l_status {
        ///     let lanes = data.cast::<i64>(); // len zeroed lanes, lent
        ///     for i in 0..len { unsafe { lanes.add(i).write(i as i64) }; }
        ///     L_OK // another status fails the call
        /// }
        /// let fill: l_fill_fn = Some(count);
        /// let (mut v, mut lease) = (0, null::<l_lease>());
        /// unsafe {
        ///     assert_eq!(l_fill(ctx, L_I64, 1 << 20, L_NONE, fill, null_mut(),
        ///         &mut v, null_mut()), L_OK);
        ///     let taken = l_span(ctx, v, L_I64, null_mut(), &mut lease,
        ///         null_mut());
        ///     assert_eq!(taken, L_OK); // v has ended, the lanes are ours
        ///     let span = (*lease).span;
        ///     let last = span.data.cast::<i64>().add(span.len - 1);
        ///     assert_eq!(*last, (1 << 20) - 1);
        ///     let release: l_release_fn = (*lease).release;
        ///     release.unwrap()(lease); // once
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_fill(ctx: *mut l_ctx, r#type: l_type, len: usize,              // lane type and count
            attr: l_attr, fill: l_fill_fn, user: *mut c_void,                   // attribute, callback, its pointer
            out: *mut l_val, err: *mut l_err) -> l_status;                      // L_CALLBACK when fill fails without a status
        /// `owned` NULL: any thread borrows the lanes until `vec` is
        /// released. `owned` set: the owner moves an exclusive vector out
        /// once its borrows end; L_OK retires `vec`, `*owned` is the
        /// caller's to release once from any thread, and a non-NULL `out`
        /// gets the same span. A failure keeps `vec` and both outputs.
        /// L_COPY: use [`l_read`].
        ///
        /// - Owner: borrowed lanes stay the value's, a lease is yours.
        /// - Errors: L_TYPE for another type or a non-vector, L_COPY, L_ARG,
        ///   L_THREAD.
        /// - Thread: any to borrow, owner to take.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let mut v = 0;
        /// let mut span = l_slice { r#type: L_ANY, len: 0, data: null() };
        /// unsafe {
        ///     ok(l_eval(host, text(b"1 2 3"), &mut v, err));
        ///     ok(l_span(ctx, v, L_I64, &mut span, null_mut(), err)); // lent
        ///     let lanes = span.data.cast::<i64>();
        ///     assert_eq!((span.len, *lanes.add(2)), (3, 3));
        ///     ok(l_drop(ctx, v)); // the lanes end here
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_span(ctx: *mut l_ctx, vec: l_val, r#type: l_type,              // type must equal the vector's
            out: *mut l_slice, owned: *mut *const l_lease,                      // borrowed span, or the lease out
            err: *mut l_err) -> l_status;                                       // failure leaves vec and outputs as they were
        /// Copy or decode `len` lanes from `off` into `out` (NULL when `len`
        /// is 0). A failure may change `out`; symbol records written are
        /// whole `l_bytes` that borrow the value. [`L_ANY`] reads a general
        /// list instead: `len` [`l_elem`], borrowing the list.
        ///
        /// - Owner: the lanes at `out` are copies.
        /// - Errors: L_TYPE for another type or a non-vector, L_RANGE past the
        ///   end, L_ARG. For a list L_COPY if its items aren't in memory (a
        ///   nested column on disk), and L_TYPE from an older L: use l_item.
        /// - Thread: any.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut v, mut two) = (0, [0i64; 2]);
        /// let out = two.as_mut_ptr().cast();
        /// unsafe {
        ///     ok(l_eval(host, text(b"10 20 30 40"), &mut v, err));
        ///     ok(l_read(ctx, v, 2, L_I64, 2, out, err)); // lanes 2 and 3
        ///     assert_eq!(l_read(ctx, v, 3, L_I64, 2, out, err), L_RANGE);
        /// }
        /// assert_eq!(two, [30, 40]);
        /// # Ok(()) }
        /// ```
        pub fn l_read(ctx: *const l_ctx, vec: l_val, off: usize,                // any thread while vec lives
            r#type: l_type, len: usize, out: *mut c_void,                       // type must equal the vector's
            err: *mut l_err) -> l_status;                                       // L_RANGE past the end
        /// A general list of `items`; the inputs stay the caller's.
        ///
        /// - Owner: `*out` is yours.
        /// - Errors: L_ARG for a stale item, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let (n, c, mut a, mut b, mut list) = (1i64, b'x', 0, 0, 0);
        /// let mut m = l_meta::default();
        /// unsafe {
        ///     ok(l_atom(ctx, L_I64, (&raw const n).cast(), &mut a, err));
        ///     ok(l_atom(ctx, L_CHAR, (&raw const c).cast(), &mut b, err));
        ///     ok(l_list(ctx, [a, b].as_ptr(), 2, &mut list, err)); // (1;"x")
        ///     ok(l_info(ctx, list, &mut m, err));
        /// }
        /// assert_eq!((m.kind, m.len), (L_LIST, 2));
        /// # Ok(()) }
        /// ```
        pub fn l_list(ctx: *mut l_ctx, items: *const l_val, len: usize,         // borrowed items
            out: *mut l_val, err: *mut l_err) -> l_status;                      // *out holds its own references
        /// A dictionary of two equal-length sequences, or a keyed table of
        /// two unparted tables. Other shapes: L_TYPE. Unequal lengths, also
        /// among the columns of one table: L_RANGE.
        ///
        /// - Owner: `*out` is yours, so are the inputs.
        /// - Errors: L_TYPE, L_RANGE, L_ARG, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut keys, mut vals, mut d) = (0, 0, 0);
        /// let mut m = l_meta::default();
        /// unsafe {
        ///     ok(l_eval(host, text(b"`a`b"), &mut keys, err));
        ///     ok(l_eval(host, text(b"10 20"), &mut vals, err));
        ///     ok(l_dict(ctx, keys, vals, &mut d, err)); // `a`b!10 20
        ///     ok(l_info(ctx, d, &mut m, err));
        ///     for v in [keys, vals, d] { ok(l_drop(ctx, v)); } // all ours
        /// }
        /// assert_eq!((m.kind, m.len), (L_DICT, 2));
        /// # Ok(()) }
        /// ```
        pub fn l_dict(ctx: *mut l_ctx, keys: l_val, vals: l_val,                // inputs stay the caller's
            out: *mut l_val, err: *mut l_err) -> l_status;                      // a new reference to both, not a copy
        /// Split a dictionary, table, keyed table or enum vector into two
        /// owned values at distinct, non-NULL outputs; a failure writes
        /// neither. An enum gives its domain and L_I32 codes (L_TYPE if
        /// the domain is gone). So does a symbol vector that is stored with a
        /// dictionary, its names and codes, but not in a client context.
        ///
        /// - Owner: both outputs are yours.
        /// - Errors: L_TYPE for a value without halves, L_ARG for equal or NULL
        ///   outputs, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut d, mut keys, mut vals) = (0, 0, 0);
        /// let mut two = [0i64; 2];
        /// let out = two.as_mut_ptr().cast();
        /// unsafe {
        ///     ok(l_eval(host, text(b"`a`b!10 20"), &mut d, err));
        ///     ok(l_parts(ctx, d, &mut keys, &mut vals, err));
        ///     ok(l_read(ctx, vals, 0, L_I64, 2, out, err));
        ///     for v in [d, keys, vals] { ok(l_drop(ctx, v)); } // all ours
        /// }
        /// assert_eq!(two, [10, 20]);
        /// # Ok(()) }
        /// ```
        pub fn l_parts(ctx: *mut l_ctx, value: l_val, first: *mut l_val,        // keys/names/key table/domain
            second: *mut l_val, err: *mut l_err) -> l_status;                   // values/columns/value table/codes
        /// A table of `len` columns, the first `keys` of them keys.
        ///
        /// - Owner: `*out` is yours; `fields` is lent. A name that repeats gets
        ///   a number: `a`, `a1`, `a2`.
        /// - Errors: L_ARG for no columns, keys not below `len`, an empty name,
        ///   a table as a column or unequal lengths, L_TYPE for a column that
        ///   isn't a sequence, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut v, mut t, mut m) = (0, 0, l_meta::default());
        /// unsafe {
        ///     ok(l_eval(host, text(b"10 20 30"), &mut v, err));
        ///     let column = l_column { name: text(b"qty"), col: v };
        ///     ok(l_table(ctx, &column, 1, 0, &mut t, err));
        ///     ok(l_info(ctx, t, &mut m, err));
        /// }
        /// assert_eq!((m.kind, m.len), (L_TABLE, 3)); // ([]qty:10 20 30)
        /// # Ok(()) }
        /// ```
        pub fn l_table(ctx: *mut l_ctx, fields: *const l_column, len: usize,    // len > 0 columns
            keys: usize, out: *mut l_val, err: *mut l_err) -> l_status;         // keys < len; unequal or table: L_ARG; atom: L_TYPE
        /// A table's column by name, the first match, keys first. An empty
        /// or NUL-holding name is L_ARG; a non-table L_TYPE.
        ///
        /// - Owner: `*out` is yours.
        /// - Errors: L_MISSING, L_TYPE, L_ARG, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut t, mut v, mut two) = (0, 0, [0i64; 2]);
        /// unsafe {
        ///     ok(l_eval(host, text(b"([]qty:10 20)"), &mut t, err));
        ///     ok(l_field(ctx, t, text(b"qty"), &mut v, err));
        ///     ok(l_read(ctx, v, 0, L_I64, 2, two.as_mut_ptr().cast(), err));
        ///     let none = l_field(ctx, t, text(b"px"), &mut v, err);
        ///     assert_eq!(none, L_MISSING);
        /// }
        /// assert_eq!(two, [10, 20]);
        /// # Ok(()) }
        /// ```
        pub fn l_field(ctx: *mut l_ctx, table: l_val, name: l_bytes,            // name borrowed for the call
            out: *mut l_val, err: *mut l_err) -> l_status;                      // L_MISSING if absent
        /// An enum vector of `codes` over the global symbol list `name`,
        /// which stays a shared global. Codes are zero-based, INT32_MIN
        /// null; a code past the domain is L_RANGE. L_UNIQUE and L_PARTED
        /// need a `u#` domain, L_SORTED an `s#` one (a null code drops the
        /// claim, L_OK). Interpreter only: a client is L_UNSUPPORTED.
        ///
        /// - Owner: `*out` is yours; `codes` is lent.
        /// - Errors: L_ARG for a missing domain or a claim that doesn't hold,
        ///   L_RANGE, L_UNSUPPORTED, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut v, mut m, codes) = (0, l_meta::default(), [1, 0, 1]);
        /// let name = text(b"side"); // the domain is a global of L
        /// unsafe {
        ///     ok(l_eval(host, text(b"side:`buy`sell"), &mut v, err));
        ///     ok(l_enums(ctx, name, codes.as_ptr(), 3, L_NONE, &mut v, err));
        ///     ok(l_info(ctx, v, &mut m, err)); // `side$`sell`buy`sell
        /// }
        /// assert_eq!((m.r#type, m.len), (L_ENUM, 3));
        /// # Ok(()) }
        /// ```
        pub fn l_enums(ctx: *mut l_ctx, name: l_bytes, codes: *const i32,       // the domain global's name, not a handle
            len: usize, attr: l_attr, out: *mut l_val,                          // codes zero-based, INT32_MIN null
            err: *mut l_err) -> l_status;                                       // interpreter only
        /// Serialize a value to an IPC wire frame (a byte vector). Equal
        /// values can have different frames, as a frame also says which
        /// vectors are known to ascend: don't compare or hash frames.
        ///
        /// - Owner: `*out` is yours.
        /// - Errors: L_TYPE for a function, L_ARG for another `wire`, L_LIMIT,
        ///   L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let (n, mut v, mut frame) = (1i64, 0, 0);
        /// let mut m = l_meta::default();
        /// unsafe {
        ///     ok(l_atom(ctx, L_I64, (&raw const n).cast(), &mut v, err));
        ///     ok(l_dumps(ctx, v, L_CLASSIC, &mut frame, err));
        ///     ok(l_info(ctx, frame, &mut m, err));
        /// }
        /// assert_eq!((m.r#type, m.len), (L_BYTE, 17)); // 9, and 8 of data
        /// # Ok(()) }
        /// ```
        pub fn l_dumps(ctx: *mut l_ctx, val: l_val, wire: l_wire,               // the value and the format
            out: *mut l_val, err: *mut l_err) -> l_status;                      // a byte vector: the message as it would travel
        /// Decode one IPC wire frame into a value.
        ///
        /// - Owner: `*out` is yours; `bytes` is lent.
        /// - Errors: L_ARG for anything but one whole frame, L_REMOTE for an
        ///   error frame, L_LIMIT, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut v, mut frame, mut twin, mut n) = (0, 0, 0, 0i64);
        /// let mut span = l_slice { r#type: L_BYTE, len: 0, data: null() };
        /// unsafe {
        ///     ok(l_eval(host, text(b"7"), &mut v, err));
        ///     ok(l_dumps(ctx, v, L_AUTO, &mut frame, err));
        ///     ok(l_span(ctx, frame, L_BYTE, &mut span, null_mut(), err));
        ///     let bytes = l_bytes { data: span.data.cast(), len: span.len };
        ///     ok(l_loads(ctx, bytes, &mut twin, err)); // or a file's bytes
        ///     ok(l_unbox(ctx, twin, L_I64, (&raw mut n).cast(), err));
        /// }
        /// assert_eq!(n, 7);
        /// # Ok(()) }
        /// ```
        pub fn l_loads(ctx: *mut l_ctx, bytes: l_bytes, out: *mut l_val,        // bytes borrowed for the call
            err: *mut l_err) -> l_status;                                       // L_ARG on a damaged or cut frame
        /// Open a writer for a new vector; the caller's until seal/abort.
        ///
        /// - Owner: `out.writer` is yours.
        /// - Errors: L_TYPE for L_ANY and L_ENUM, L_ARG for a bad mode or
        ///   attribute or a stream with a length, L_LIMIT, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let ctx = safe.raw();
        /// unsafe extern "C" fn piece(begin: usize, end: usize,
        ///     user: *mut c_void, err: *mut l_err) -> l_status {
        ///     let lanes: Vec<i64> = (begin..end).map(|i| i as i64).collect();
        ///     let data = l_slice { r#type: L_I64, len: lanes.len(),
        ///         data: lanes.as_ptr().cast() };
        ///     unsafe { l_write(user.cast(), begin, data, err) } // any thread
        /// }
        /// let work: l_pfor_fn = Some(piece);
        /// let spec = l_spec { r#type: L_I64, attr: L_NONE, mode: L_FIXED,
        ///     len: 100_000 };
        /// let writer = null_mut::<l_writer>();
        /// let mut out = l_build_out { writer, grain: 0 };
        /// let mut v = 0;
        /// unsafe {
        ///     assert_eq!(l_build(ctx, spec, &mut out, null_mut()), L_OK);
        ///     let (n, user) = (spec.len, out.writer.cast());
        ///     let ran = l_pfor(ctx, n, out.grain, work, user, null_mut());
        ///     assert_eq!(ran, L_OK);
        ///     assert_eq!(l_seal(&mut out.writer, &mut v, null_mut()), L_OK);
        ///     assert!(out.writer.is_null()); // the writer has ended
        ///     let other = l_spec { mode: L_STREAM, len: 0, ..spec };
        ///     assert_eq!(l_build(ctx, other, &mut out, null_mut()), L_OK);
        ///     assert_eq!(l_abort(&mut out.writer), L_OK); // changed our mind
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_build(ctx: *mut l_ctx, spec: l_spec, out: *mut l_build_out,    // the length must be known unless spec asks for a stream
            err: *mut l_err) -> l_status;                                       // the writer and grain out
        /// Write lanes at `off`: fixed writes run on any thread at once on
        /// disjoint whole grains (the tail aside); a stream appends on the
        /// owner with `off` 0. NULL `data.data` writes nulls. A rejected
        /// write commits no lanes (symbol names before a bad one may stay
        /// interned). Join every write before seal or abort.
        ///
        /// - Owner: `data` is lent.
        /// - Errors: L_TYPE, L_RANGE for a part of a grain or lanes past the
        ///   end, L_OVERLAP for a grain that is written, L_ARG, L_THREAD.
        /// - Thread: any for a fixed writer, owner for a stream.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let spec = l_spec { r#type: L_I64, attr: L_NONE,
        ///     mode: L_STREAM, len: 0 };
        /// let mut out = l_build_out { writer: null_mut(), grain: 0 };
        /// let lanes = [1i64, 2];
        /// let data = l_slice { r#type: L_I64, len: 2,
        ///     data: lanes.as_ptr().cast() };
        /// let (mut v, mut m) = (0, l_meta::default());
        /// unsafe {
        ///     ok(l_build(ctx, spec, &mut out, err));
        ///     ok(l_write(out.writer, 0, data, err));
        ///     let nulls = l_slice { data: null(), ..data }; // two null longs
        ///     ok(l_write(out.writer, 0, nulls, err)); // a stream appends
        ///     ok(l_seal(&mut out.writer, &mut v, err));
        ///     ok(l_info(ctx, v, &mut m, err));
        /// }
        /// assert_eq!(m.len, 4);
        /// # Ok(()) }
        /// ```
        pub fn l_write(writer: *mut l_writer, off: usize, data: l_slice,        // not const: fixed writes fill claimed grains outside the lock
            err: *mut l_err) -> l_status;                                       // L_OVERLAP, L_RANGE, L_THREAD
        /// Owner only, after every write returns. Consumes and clears a live
        /// writer even on failure (a NULL `out` included); L_THREAD keeps
        /// it; a NULL `writer` or `*writer` is L_ARG.
        ///
        /// - Owner: `*out` is yours; the writer ends.
        /// - Errors: L_INCOMPLETE for unwritten grains, L_ENGINE or L_LIMIT for
        ///   an attribute that doesn't hold, L_ARG for NULL, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let spec = l_spec { r#type: L_I64, attr: L_NONE,
        ///     mode: L_FIXED, len: 2 };
        /// let mut out = l_build_out { writer: null_mut(), grain: 0 };
        /// let (mut v, lanes) = (0, [1i64, 2]);
        /// let data = l_slice { r#type: L_I64, len: 2,
        ///     data: lanes.as_ptr().cast() };
        /// unsafe {
        ///     ok(l_build(ctx, spec, &mut out, err));
        ///     let hole = l_seal(&mut out.writer, &mut v, err);
        ///     assert_eq!(hole, L_INCOMPLETE); // nothing was written
        ///     assert!(out.writer.is_null()); // the writer has ended, though
        ///     ok(l_build(ctx, spec, &mut out, err));
        ///     ok(l_write(out.writer, 0, data, err));
        ///     ok(l_seal(&mut out.writer, &mut v, err)); // v is 1 2
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_seal(writer: *mut *mut l_writer, out: *mut l_val,              // sets *writer to NULL, on a failure too; only L_THREAD keeps it
            err: *mut l_err) -> l_status;                                       // L_INCOMPLETE if lanes are missing
        /// Owner only, after every write returns: discard and clear the
        /// writer. NULL `writer` is L_ARG, NULL `*writer` L_OK; L_THREAD
        /// keeps it.
        ///
        /// - Owner: the writer ends.
        /// - Errors: L_ARG, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// let spec = l_spec { r#type: L_I64, attr: L_NONE,
        ///     mode: L_FIXED, len: 9 };
        /// let mut out = l_build_out { writer: null_mut(), grain: 0 };
        /// unsafe {
        ///     ok(l_build(ctx, spec, &mut out, err));
        ///     ok(l_abort(&mut out.writer)); // sets out.writer to NULL
        ///     ok(l_abort(&mut out.writer)); // so this does nothing
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_abort(writer: *mut *mut l_writer) -> l_status;                 // THREAD keeps *writer
        /// Evaluate counted source on a connection. L errors are L_ENGINE
        /// in-process ('limit: L_LIMIT) and L_REMOTE over IPC.
        ///
        /// - Owner: `*out` is yours; `source` is lent.
        /// - Errors: L_ENGINE or L_REMOTE with L's text, L_LIMIT, L_ARG for a
        ///   NUL, L_TIMEOUT, L_CLOSED or L_IO for a lost connection, L_THREAD.
        /// - Thread: owner; on L_HOST that must be L's own thread.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host) = (safe.raw(), here.raw());
        /// let (mut v, mut n) = (0, 0i64);
        /// let mut why = l_err { len: 0, message: [0; L_ERR_CAP as usize] };
        /// unsafe {
        ///     ok(l_eval(host, text(b"sum til 5"), &mut v, &mut why));
        ///     ok(l_unbox(ctx, v, L_I64, (&raw mut n).cast(), &mut why));
        ///     let bad = l_eval(host, text(b"'oops"), &mut v, &mut why);
        ///     assert_eq!(bad, L_ENGINE); // L_REMOTE from another process
        /// }
        /// assert_eq!((n, &why.message[..why.len]), (10, &b"oops"[..]));
        /// # Ok(()) }
        /// ```
        pub fn l_eval(conn: *mut l_conn, source: l_bytes, out: *mut l_val,      // source text, run as if typed at the peer
            err: *mut l_err) -> l_status;                                       // over IPC: waits under io_ms
        /// Apply a target (a name or an L_HOST function) to `args`.
        ///
        /// - Owner: `*out` is yours; the target and `args` are lent.
        /// - Errors: those of [`l_eval`], L_ARG for a bad target, L_RANGE for
        ///   more than eight arguments, L_TYPE for a target that can't be
        ///   applied, L_UNSUPPORTED for a function value over IPC.
        /// - Thread: as [`l_eval`].
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Embed(Default::default()))?;
        /// # let here = safe.open(l::Open::Host)?;
        /// # let (ctx, host, err) = (safe.raw(), here.raw(), null_mut());
        /// let (mut v, mut f, mut r, mut n) = (0, 0, 0, 0i64);
        /// unsafe {
        ///     ok(l_eval(host, text(b"1 2 3"), &mut v, err));
        ///     let sum = l_target { text: text(b"sum"), r#fn: 0 }; // a name
        ///     ok(l_call(host, sum, &v, 1, &mut r, err));
        ///     ok(l_unbox(ctx, r, L_I64, (&raw mut n).cast(), err));
        ///     ok(l_eval(host, text(b"{x*x}"), &mut f, err));
        ///     let square = l_target { text: text(b""), r#fn: f }; // a value
        ///     ok(l_call(host, square, &v, 1, &mut r, err));
        /// }
        /// assert_eq!(n, 6);
        /// # Ok(()) }
        /// ```
        pub fn l_call(conn: *mut l_conn, target: l_target, args: *const l_val,  // borrowed args
            len: usize, out: *mut l_val, err: *mut l_err) -> l_status;          // both target fields set: L_ARG
        /// Send an async call by name; returns once written. IPC only.
        ///
        /// - Owner: `args` are lent.
        /// - Errors: L_UNSUPPORTED on L_HOST, a watch and in a plugin, L_ARG,
        ///   L_RANGE, L_TYPE, L_LIMIT, and L_TIMEOUT, L_IO or L_CLOSED, which
        ///   close the connection.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let far = safe.open(l::Open::tcp(b"127.0.0.1", 5010))?;
        /// # let (ctx, link, err) = (safe.raw(), far.raw(), null_mut());
        /// let (n, mut v) = (7i64, 0);
        /// unsafe {
        ///     ok(l_atom(ctx, L_I64, (&raw const n).cast(), &mut v, err));
        ///     ok(l_send(link, text(b"sdk_echo"), &v, 1, err)); // doesn't wait
        /// }
        /// # Ok(()) }
        /// ```
        pub fn l_send(conn: *mut l_conn, name: l_bytes, args: *const l_val,     // the function and its args
            len: usize, err: *mut l_err) -> l_status;                           // a failed send closes it; an argument refusal does not
        /// Receive one owned async message, waiting up to `ms`. On an
        /// embedded watch, pump L's loop instead: no value, and once the
        /// pump starts `*out` is 0, even on L_TIMEOUT or L_AGAIN.
        ///
        /// - Owner: `*out` is yours.
        /// - Errors: L_AGAIN and L_TIMEOUT, which keep the connection, L_ARG
        ///   for another negative `ms`, L_LIMIT, L_CLOSED, L_IO, L_UNSUPPORTED
        ///   on L_HOST, L_BUSY in a watch callback.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn text(s: &[u8]) -> l_bytes {
        /// #     l_bytes { data: s.as_ptr(), len: s.len() } }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let far = safe.open(l::Open::tcp(b"127.0.0.1", 5010))?;
        /// # let (ctx, link, err) = (safe.raw(), far.raw(), null_mut());
        /// let (n, mut v, mut back, mut got) = (7i64, 0, 0, 0i64);
        /// unsafe {
        ///     assert_eq!(l_recv(link, L_NO_WAIT, &mut back, err), L_AGAIN);
        ///     ok(l_atom(ctx, L_I64, (&raw const n).cast(), &mut v, err));
        ///     ok(l_send(link, text(b"sdk_echo"), &v, 1, err));
        ///     ok(l_recv(link, L_WAIT_FOREVER, &mut back, err));
        ///     ok(l_unbox(ctx, back, L_I64, (&raw mut got).cast(), err));
        /// }
        /// assert_eq!(got, 7); // the server has sent it back
        /// # Ok(()) }
        /// ```
        pub fn l_recv(conn: *mut l_conn, ms: i32, out: *mut l_val,              // 0/-1 forever, -2 poll, > 0 deadline
            err: *mut l_err) -> l_status;                                       // L_AGAIN, L_TIMEOUT keep the connection
        /// Lend the connection's descriptor, for readiness only.
        ///
        /// - Owner: `*out` is lent: don't read, write or close it.
        /// - Errors: L_UNSUPPORTED on L_HOST, L_CLOSED, L_THREAD.
        /// - Thread: owner.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let far = safe.open(l::Open::tcp(b"127.0.0.1", 5010))?;
        /// # let (ctx, link, err) = (safe.raw(), far.raw(), null_mut());
        /// let mut fd: c_int = -1;
        /// unsafe { ok(l_sock(link, &mut fd, err)) };
        /// assert!(fd > 2); // poll it: readable when a message comes
        /// # Ok(()) }
        /// ```
        pub fn l_sock(conn: *mut l_conn, out: *mut c_int,                       // owner only; its lifetime depends on the endpoint
            err: *mut l_err) -> l_status;                                       // L_CLOSED once a watch ended
        /// Run `work` over `0..len` in `grain`-sized ranges and wait for them
        /// all. They run in parallel only on L's interpreter thread, in a
        /// client context on that thread too. A call on another thread, and any
        /// through `libl`, runs them one after another on that thread. The
        /// first failure stops new ranges. `work` makes no owner-only call but
        /// l_pfor of this context, whose ranges may run one after another.
        ///
        /// - Owner: `user` is lent to every piece.
        /// - Errors: the first failure of `work`, L_ARG for a grain of 0 or no
        ///   `work`, L_THREAD.
        /// - Thread: owner; `work` may run on several, as above.
        /// - Since: ABI 5.
        ///
        /// ```no_run
        /// # use l::sys::*; use std::{ffi::*, ptr::*};
        /// # fn ok(status: l_status) { assert_eq!(status, L_OK) }
        /// # fn main() -> l::Result<()> {
        /// # let safe = l::Ctx::start(l::Start::Client)?;
        /// # let (ctx, err) = (safe.raw(), null_mut());
        /// use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        /// unsafe extern "C" fn add(begin: usize, end: usize,
        ///     user: *mut c_void, _err: *mut l_err) -> l_status {
        ///     let sum = unsafe { &*user.cast::<AtomicUsize>() }; // shared
        ///     sum.fetch_add((begin..end).sum(), Relaxed);
        ///     L_OK // another status stops the ranges that haven't begun
        /// }
        /// let (work, sum): (l_pfor_fn, _) = (Some(add), AtomicUsize::new(0));
        /// let user = (&raw const sum).cast_mut().cast();
        /// unsafe { ok(l_pfor(ctx, 1000, 100, work, user, err)) }; // 10 pieces
        /// assert_eq!(sum.into_inner(), 499_500);
        /// # Ok(()) }
        /// ```
        pub fn l_pfor(ctx: *mut l_ctx, len: usize, grain: usize,                // owner only; grain positive
            work: l_pfor_fn, user: *mut c_void, err: *mut l_err) -> l_status;   // callbacks may run at once
    }                                                                           // the safe layer below calls nothing outside this list
}                                                                               // from here on the safe wrapper: raw names stay reachable as l::sys
use std::ffi::{c_int, c_void};                                                  // C int and void for callbacks
use std::fmt;                                                                   // Format provider errors
use std::os::fd::{AsRawFd, BorrowedFd, IntoRawFd, OwnedFd, RawFd};              // descriptors for watches and sock
use std::marker::PhantomData;                                                   // tie opaque handles to their owners
use std::mem::{self, MaybeUninit};                                              // forget, size_of, uninit outputs
use std::ops::Range;                                                            // pfor's ranges
use std::panic::{catch_unwind, AssertUnwindSafe};                               // no panic crosses into C
use std::ptr::{self, NonNull};                                                  // raw pointers and non-null handles
use std::slice;                                                                 // slices over provider buffers
use std::time::Instant;                                                         // a watch's deadline
use sys::*;                                                                     // the safe layer speaks the raw names
/// The usual result of a fallible call: the value, or an [`Error`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*;
/// fn double(host: &mut Conn, n: i64) -> l::Result<i64> {
///     host.eval(&format!("2*{n}"))?.unbox() // ? hands an Error on
/// }
/// # fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// assert_eq!(double(&mut host, 21)?, 42);
/// # Ok(()) }
/// ```
pub type Result<T> = std::result::Result<T, Error>;                             // Err carries status and text
/// A value's description from [`Val::info`]: kind, type, attribute, facts
/// and length. The same record as [`sys::l_meta`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let v = host.eval("`s#1 2 3")?; // a sorted long vector
/// let m: Meta = v.info()?; // copied out, no lifetime
/// assert_eq!((m.kind, m.r#type), (sys::L_VECTOR, sys::L_I64));
/// assert_eq!((m.attr, m.len), (Attr::Sorted as u32, 3));
/// # Ok(()) }
/// ```
pub type Meta = l_meta;                                                         // fields: kind, r#type, attr, flags, len
/// A stable ABI status code. Retains codes introduced by later providers.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// let known = Status::OVERLAP;
/// assert_eq!((known.as_raw(), known.name()), (17, "L_OVERLAP"));
/// let newer = Status::from(99); // from a later library: kept as it is
/// assert_eq!((newer.as_raw(), newer.name()), (99, "L_UNKNOWN"));
/// let all = [Status::OK, Status::ARG, Status::TYPE, Status::RANGE,
///     Status::MISSING, Status::UNSUPPORTED, Status::COPY, Status::AGAIN,
///     Status::TIMEOUT, Status::CLOSED, Status::THREAD, Status::BUSY,
///     Status::IO, Status::REMOTE, Status::ENGINE, Status::LIMIT,
///     Status::CALLBACK, Status::OVERLAP, Status::INCOMPLETE];
/// assert!(all.iter().zip(0..).all(|(status, code)| status.as_raw() == code));
/// # Ok(()) }
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)]                                    // compare with Status::X
#[repr(transparent)]                                                            // the same bits as l_status
pub struct Status(l_status);                                                    // the raw code; From<l_status> builds one
macro_rules! statuses {                                                         // one table: consts and name()
    ($($(#[$m:meta])* $n:ident = $c:ident => $d:literal),+ $(,)?) => {          // both names spelt out: no token pasting
        impl Status {                                                           // inherent consts and methods
            $(#[doc = $d] $(#[$m])* pub const $n: Self = Self($c);)+            // Status::NAME holds the same code as sys::L_NAME
            /// The raw l.h code, for C or for codes this crate does not name.
            ///
            /// - Owner: a number.
            /// - Errors: none.
            /// - Thread: any.
            /// - Since: ABI 5.
            ///
            /// ```no_run
            /// # use l::*; fn main() -> l::Result<()> {
            /// assert_eq!(Status::COPY.as_raw(), sys::L_COPY);
            /// # Ok(()) }
            /// ```
            pub const fn as_raw(self) -> l_status { self.0 }                    // raw ABI status code
            /// The C spelling, as l_status_name gives it.
            ///
            /// - Owner: a static string, `"L_UNKNOWN"` for a code of a later
            ///   library.
            /// - Errors: none.
            /// - Thread: any.
            /// - Since: ABI 5.
            ///
            /// ```no_run
            /// # use l::*; fn main() -> l::Result<()> {
            /// assert_eq!(Status::COPY.name(), "L_COPY");
            /// # Ok(()) }
            /// ```
            pub const fn name(self) -> &'static str {                           // "L_UNKNOWN" for a later code
                match self.0 { $($c => stringify!($c),)+ _ => "L_UNKNOWN" }     // matched by value: no ordered name table
            } }                                                                 // Preserve a name for codes unknown to this crate
    };                                                                          // the table below adds a status to both lists at once
}                                                                               // used once: it keeps constants and names from drifting apart
statuses!(                                                                      // every ABI 5 status code, with what it means here
    OK = L_OK => "Success: every output is set.",                               // never inside an Error from this crate
    ARG = L_ARG => "A malformed call, or a value from another context.",        // bad names and options, foreign handles
    TYPE = L_TYPE => "Wrong type or kind for the call.",                        // e.g. unbox::<i64> on a float
    RANGE = L_RANGE => "Outside the valid range.",                              // item index, read window, partial grain
    MISSING = L_MISSING => "A looked-up name is not there.",                    // field with no such column
    UNSUPPORTED = L_UNSUPPORTED => "Not available with this provider or here.", // e.g. Open::Host in a client, a function as an IPC reply
    /// Borrowing needs contiguous, aligned lanes and canonical booleans;
    /// stored and symbol vectors need a copying read; into_span also needs
    /// eligible, exclusive storage. The value stays live.
    COPY = L_COPY => "The lanes cannot be lent or moved: use read.",            // span, into_span
    /// recv keeps the connection; from a watch callback, keep the watch.
    AGAIN = L_AGAIN => "Nothing yet; try again.",                               // recv polls, signals
    /// recv keeps the connection; a reply or send deadline closes it.
    TIMEOUT = L_TIMEOUT => "A wait passed its deadline.",                       // also a connect past connect_ms
    /// From a watch callback: end the watch quietly.
    CLOSED = L_CLOSED => "The connection, watch or context is closed.",         // the peer left, or an earlier failure closed it
    THREAD = L_THREAD => "The wrong thread; nothing was done.",                 // host calls also need the interpreter thread
    /// A second embedded start, stop inside fill, pfor or a watch fire,
    /// or a descriptor L already reads.
    BUSY = L_BUSY => "Something is already active; nothing was done.",          // e.g. Watch::recv in its callback
    IO = L_IO => "An I/O or IPC framing failure.",                              // socket errors and bad frames
    REMOTE = L_REMOTE => "Peer error, refused login or wrong peer identity.",   // the provider may supply the text
    /// An L error in eval or call on a host connection, a failed decode of
    /// stored lanes, or this crate's check of what a provider hands back.
    ENGINE = L_ENGINE => "A local engine or provider operation failed.",        // includes bad provider outputs caught in Rust
    LIMIT = L_LIMIT => "A size or resource limit.",                             // 'limit in-process, a frame too large
    /// A caught Rust panic, or an error that carried a success status. L
    /// also refuses a plugin's success without an owned result.
    CALLBACK = L_CALLBACK => "A callback failed without a status, or panicked.",// fill, pfor, plugin, watch
    OVERLAP = L_OVERLAP => "A fixed write overlapped; nothing committed.",      // Writer::write
    INCOMPLETE = L_INCOMPLETE => "Unwritten grains prevented sealing.",         // writer consumed without a result
);                                                                              // a code that is not listed prints as L_UNKNOWN
impl From<l_status> for Status { fn from(raw: l_status) -> Self { Self(raw) } } // Keep unknown codes from newer providers
/// A wait with no bound: [`Conn::recv`]'s `ms` (0 means the same there),
/// [`Ipc::connect_ms`] or [`Ipc::io_ms`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// # let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
/// let mut ipc = Ipc::new(Endpoint::Local(5010));
/// ipc.connect_ms = WAIT_FOREVER; // however long the login takes
/// let mut slow = ctx.open(Open::Ipc(ipc))?;
/// assert_eq!(slow.eval("1+1")?.unbox::<i64>()?, 2);
/// # Ok(()) }
/// ```
pub const WAIT_FOREVER: i32 = L_WAIT_FOREVER;                                   // -1; the same value as sys::L_WAIT_FOREVER
/// [`Conn::recv`]'s poll: AGAIN until a whole message is ready. Refusing a
/// peer's request can still wait on the send deadline. ARG as a connect or
/// io wait.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// # let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
/// let none = conn.recv(NO_WAIT).err().unwrap(); // nobody sent anything
/// assert_eq!(none.status, Status::AGAIN); // and the connection stays
/// # Ok(()) }
/// ```
pub const NO_WAIT: i32 = L_NO_WAIT;                                             // -2; the same value as sys::L_NO_WAIT
impl Meta {                                                                     // helpers over the raw record
    /// The value is known to hold no nulls. A false answer says nothing.
    ///
    /// - Owner: a plain answer, nothing to release.
    /// - Errors: none.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// assert!(host.eval("0#0")?.info()?.no_nulls()); // empty: surely none
    /// assert!(!host.eval("1 0N")?.info()?.no_nulls());
    /// # Ok(()) }
    /// ```
    pub fn no_nulls(&self) -> bool { self.flags & L_NO_NULLS != 0 }             // from l_info's flags; a fact, never a count
}                                                                               // kind, type and the other facts are read as plain fields
/// A failed call: the l.h status and diagnostic bytes, not necessarily
/// UTF-8 (at most 256 from the ABI; [`Error::new`] takes longer ones).
/// Display and Debug print the status name and any message, lossily as UTF-8,
/// so `fn main() -> l::Result<()>` reports a readable failure.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let error: Error = host.eval("1+`a").err().unwrap(); // L refuses the sum
/// assert_eq!(error.status, Status::ENGINE);
/// assert_eq!(error.message, b"type"); // L's own text
/// assert_eq!(error.to_string(), "L_ENGINE: type");
/// # Ok(()) }
/// ```
#[derive(Clone, PartialEq, Eq)]                                                 // comparable in tests
pub struct Error {                                                              // returned in every Err of this crate
    /// What failed, as l.h codes it.
    pub status: Status,                                                         // never Status::OK from a call
    /// The diagnostic; may be empty.
    pub message: Vec<u8>,                                                       // raw bytes: may hold NUL or non-UTF-8
}                                                                               // owns its text, so it outlives the call and the context
impl Error {                                                                    // building errors, e.g. in callbacks
    /// An error with a status and message; a callback returns one to fail
    /// with that status (an OK status becomes CALLBACK).
    ///
    /// - Owner: the error holds its own copy of the message.
    /// - Errors: none.
    /// - Thread: any. An `Error` is `Send` and `Sync`.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// let error = Error::new(Status::MISSING, "no such file");
    /// assert_eq!(error.to_string(), "L_MISSING: no such file");
    /// # Ok(()) }
    /// ```
    pub fn new(status: impl Into<Status>, message: impl AsRef<[u8]>) -> Self {  // a Status or raw l_status, any bytes
        Self { status: status.into(), message: message.as_ref().to_vec() }      // copies the message
    }                                                                           // kept as bytes: the text comes from another process
}                                                                               // callbacks use new to choose the status that C sees
impl fmt::Display for Error {                                                   // `L_ARG: text`, or `L_ARG` alone
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {                  // used by {} and to_string
        f.write_str(self.status.name())?;                                       // the name first; a later code shows as L_UNKNOWN
        if !self.message.is_empty() {                                           // a provider may leave it empty
            write!(f, ": {}", String::from_utf8_lossy(&self.message))?;         // then the text
        }                                                                       // without text the status name stands alone
        Ok(())                                                                  // formatted
    } }                                                                         // Formatting also succeeds for an empty diagnostic
impl fmt::Debug for Error {                                                     // no byte array: the Display text
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {                  // used by {:?}, unwrap and main
        fmt::Display::fmt(self, f)                                              // the same text
    } }                                                                         // One spelling of a failure everywhere
impl std::error::Error for Error {}                                             // works with ? and Box<dyn Error>
const EMPTY_BYTES: l_bytes = l_bytes { data: ptr::null(), len: 0 };             // an absent string: NULL, 0
fn bytes(input: &[u8]) -> l_bytes {                                             // borrow a slice as l_bytes for one call
    l_bytes { data: input.as_ptr(), len: input.len() }                          // the caller keeps input alive
}                                                                               // not NUL-terminated: C reads exactly len bytes
/// Run a raw call with `err.len` set to 0 and turn its status into a
/// Result. On failure the call must have written the message prefix it
/// counts in `err.len`; at most [`sys::L_ERR_CAP`] bytes are copied.
#[doc(hidden)]                                                                  // for the crate's own bindings (lPy)
pub fn status(call: impl FnOnce(*mut l_err) -> l_status) -> Result<()> {        // call gets the err pointer
    let mut error = MaybeUninit::<l_err>::uninit();                             // 264 bytes, left uninitialized
    let error = error.as_mut_ptr();                                             // the pointer the provider writes
    // A provider may leave the message empty. Bytes past len are unspecified.
    unsafe { ptr::addr_of_mut!((*error).len).write(0) };                        // SAFETY: sets len in live stack storage
    let code = call(error);                                                     // the raw call
    if code == L_OK { return Ok(()); }                                          // success: there is no message to read
    let message = unsafe {                                                      // SAFETY: len is 0 or the provider's; it wrote that prefix
        let len = ptr::addr_of!((*error).len).read().min(L_ERR_CAP as usize);   // never past the buffer
        slice::from_raw_parts(ptr::addr_of!((*error).message).cast(), len)      // the written prefix
    };                                                                          // the raw record is not read again after this
    Err(Error::new(code, message))                                              // copy it into an owned Error
}                                                                               // every C call that can fail reports through here
// Contract: call must initialize out whenever it returns L_OK.
unsafe fn output<T>(call: impl FnOnce(*mut T, *mut l_err) -> l_status) ->       // a call with one output
    Result<T> {                                                                 // the output on L_OK
    let mut value = MaybeUninit::uninit();                                      // storage for the output
    status(|error| call(value.as_mut_ptr(), error))?;                           // run it; a failure returns here
    Ok(unsafe { value.assume_init() })                                          // SAFETY: L_OK guarantees an initialized output
}                                                                               // value is dropped unread when the call failed
// make! passes the receiver's raw context or connection as argument one.
// The receiver or its ctx field owns the fresh handle on L_OK.
// A call that can return a value on failure (l_fill) needs its own path.
// `get!(l_x(args))`: return l_x's output, which L_OK must initialize; a
// failure discards it. Both expand to an `unsafe` block: each use must
// meet its C call's pointer, lifetime, ownership and thread rules.
macro_rules! make {                                                             // Own the result in the caller's context
    ($s:ident $(.$c:ident)? => $f:ident($($a:expr),*)) => {                     // self for Ctx, self.ctx for Conn
        unsafe { $s$(.$c)?.create(|out, err|                                    // SAFETY: each caller meets the provider's input contract
            $f($s.raw.as_ptr(), $($a,)* out, err)) }                            // L_OK writes one owned handle and clears err
    }; }                                                                        // The context keeps ownership even for connection calls
macro_rules! get {                                                              // the shape of every one-output call
    ($f:ident($($a:expr),*)) => {                                               // the call without out, err
        unsafe { output(|out, err| $f($($a,)* out, err)) }                      // SAFETY: the caller meets the C inputs; L_OK sets the output
    }; }                                                                        // Return an initialized output or the provider error
fn check_buffer<T>(data: *const T, len: usize) -> Result<()> {                  // refuse a bad provider buffer
    if len != 0                                                                 // an empty buffer may be anything
        && (data.is_null() || !data.is_aligned() || len > isize::MAX as usize / // NULL, misaligned, or
            mem::size_of::<T>())                                                // too long for a Rust slice
    { return Err(Error::new(L_ENGINE, "invalid provider buffer")); }            // Reject invalid storage before forming a slice
    Ok(())                                                                      // the shape fits a slice; liveness is the caller's contract
}                                                                               // borrowed_slice and fill may now build a slice
// Contract: a nonempty range lies in one allocation and holds initialized
// T values, readable and immutable for all of 'a.
unsafe fn borrowed_slice<'a, T>(data: *const T, len: usize) -> Result<&'a [T]> {// view provider lanes
    check_buffer(data, len)?;                                                   // shape first
    if len == 0 { return Ok(&[]); }                                             // empty: NULL is allowed and never read
    Ok(unsafe { slice::from_raw_parts(data, len) })                             // SAFETY: shape checked; the caller vouches for 'a
}                                                                               // the caller chose 'a: the compiler cannot check it
fn callback<T>(body: impl FnOnce() -> Result<T>) -> Result<T> {                 // run user code called from C
    match catch_unwind(AssertUnwindSafe(body)) {                                // a panic must not unwind into C
        Ok(result) => result,                                                   // the closure's own answer
        Err(payload) => {                                                       // it panicked
            // Its drop may panic too: caught, and only that payload leaks.
            mem::forget(catch_unwind(AssertUnwindSafe(|| drop(payload))));      // free what it threw
            Err(Error::new(L_CALLBACK, "Rust callback panicked"))               // C sees L_CALLBACK
        }                                                                       // the panic ends here; the caller sees an ordinary error
    } }                                                                         // Keep unwinding inside Rust
// Contract: error is NULL or a live output record from the provider.
unsafe fn callback_status(result: Result<()>, error: *mut l_err) -> l_status {  // a Result back into C
    match result {                                                              // success or failure
        Ok(()) => {                                                             // success
            // Only len needs a value: the caller reads exactly len bytes.
            if !error.is_null() {                                               // the provider may pass no error record
                unsafe { ptr::addr_of_mut!((*error).len).write(0) };            // SAFETY: non-null, and C's own record: one field written
            }                                                                   // no record: the status alone tells of success
            L_OK                                                                // success code
        }                                                                       // the plugin or callback worked: err stays without text
        Err(err) => {                                                           // failure
            let code = if err.status == Status::OK {                            // OK is no failure code
                L_CALLBACK                                                      // so an Err(OK) reads as a callback failure
            } else {                                                            // a real code
                err.status.as_raw()                                             // passed through as given
            };                                                                  // so C never takes a failure for a success
            if !error.is_null() {                                               // copy the message if there is a record
                let len = err.message.len().min(L_ERR_CAP as usize);            // cut at 256 bytes
                unsafe {                                                        // SAFETY: non-null; a bounded copy into C's own error record
                    ptr::addr_of_mut!((*error).len).write(len);                 // the length first
                    ptr::copy_nonoverlapping(err.message.as_ptr(),              // NUL and non-UTF-8 bytes kept as they are
                        ptr::addr_of_mut!((*error).message).cast(), len);       // only the prefix that fits the ABI record
                }                                                               // a cut message is still valid: len says how much is there
            }                                                                   // without a record the text is lost, the code is not
            code                                                                // the status C returns
        }                                                                       // failure code and text agree
    } }                                                                         // Return the callback status to C
/// The attribute a new vector claims. A claim that cannot hold fails the
/// call, except that [`Ctx::enums`] drops Sorted when a code is null.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let data = [1i64, 2]; // satisfies every claim
/// for attr in [Attr::None, Attr::Sorted, Attr::Unique, Attr::Parted,
///     Attr::Grouped] {
///     assert_eq!(ctx.array(&data, attr)?.info()?.attr, attr as u32);
/// }
/// assert!(ctx.array(&[2i64, 1], Attr::Sorted).is_err()); // not ascending
/// # Ok(()) }
/// ```
#[derive(Copy, Clone, Debug, Default)] #[repr(u32)]                             // `attr as u32` is l.h's l_attr
pub enum Attr {                                                                 // None is Attr::default()
    /// No attribute.
    #[default] None = L_NONE,                                                   // the default: no claim
    /// Sorted ascending (`s#`).
    Sorted = L_SORTED,                                                          // enums: needs an `s# domain, else ARG
    /// Every item distinct (`u#`).
    Unique = L_UNIQUE,                                                          // enums: needs a `u# domain, else ARG
    /// Equal items adjacent (`p#`); fill may rebuild the vector.
    Parted = L_PARTED,                                                          // enums: needs a `u# domain, else ARG
    /// Grouped, with an index (`g#`).
    Grouped = L_GROUPED,                                                        // enums: any domain
}                                                                               // L checks each claim against the data when it builds the vector
/// The IPC wire format for a connection or [`Ctx::dumps`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let v = ctx.array(&[1i64, 2], Attr::None)?;
/// for wire in [Wire::Auto, Wire::Classic, Wire::V4] {
///     let frame = ctx.dumps(v.as_ref(), wire)?; // a byte vector
///     let mut bytes = vec![0u8; frame.info()?.len as usize];
///     frame.read(0, &mut bytes)?;
///     assert_eq!(ctx.loads(&bytes)?.info()?.len, 2); // any format decodes
/// }
/// # Ok(()) }
/// ```
#[derive(Copy, Clone, Debug, Default)] #[repr(u32)]                             // `wire as u32` is l.h's l_wire
pub enum Wire {                                                                 // Auto is Wire::default()
    /// Classic for a standalone dump; negotiated on a connection.
    #[default] Auto = L_AUTO,                                                   // the server's version decides
    /// The classic IPC frame.
    Classic = L_CLASSIC,                                                        // Endpoint::Shm refuses it (ARG)
    /// The V4 frame, which can carry stored (coded) values.
    V4 = L_V4,                                                                  // stored vectors travel as they are
}                                                                               // numbers are l.h's; `wire as u32` needs them equal
mod sealed {                                                                    // no Lane or Opens implementations outside this crate
    pub trait Lane {}                                                           // seals Lane
    pub trait Opens {}                                                          // seals Opens
}                                                                               // private, so a wrong lane tag cannot come from outside
/// A Rust type with an L lane layout: atoms, vectors and writers use it.
/// Sealed: the crate's numeric types, [`Bool`], [`Guid`], [`Char`], [`Sym`]
/// and the temporal newtypes.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// fn bytes<T: Lane>(rows: usize) -> usize { rows * size_of::<T>() }
/// assert_eq!(bytes::<Time>(10), 40); // what a column of T takes
/// assert_eq!((f64::TYPE, Date::TYPE), (sys::L_F64, sys::L_DATE));
/// let types = [Guid::TYPE, Char::TYPE, Timestamp::TYPE, Month::TYPE,
///     Date::TYPE, Datetime::TYPE, Timespan::TYPE, Minute::TYPE,
///     Second::TYPE, Time::TYPE, EnumCode::TYPE]; // numbers of sys::l_type
/// assert_eq!(types, [2, 10, 12, 13, 14, 15, 16, 17, 18, 19, 20]);
/// let day = Date(9497); // each wraps its Rust type
/// assert_eq!((day.0, Guid([0; 16]).0.len()), (9497, 16));
/// # Ok(()) }
/// ```
pub trait Lane: Copy + sealed::Lane {                                           // implemented only here
    /// The l.h lane type this Rust type mirrors.
    const TYPE: l_type;                                                         // e.g. L_I64 for i64
}                                                                               // no methods: the tag is checked by L at each call
/// A lane the provider accepts as input (atoms, arrays, writes). Not
/// [`EnumCode`]: build enums with [`Ctx::enums`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// fn twice<'c, T: InputLane>(ctx: &'c Ctx, x: T) -> Result<Val<'c>> {
///     ctx.array(&[x, x], Attr::None) // any lane that L takes from Rust
/// }
/// assert_eq!(twice(&ctx, 1.5f64)?.info()?.len, 2);
/// assert_eq!(twice(&ctx, Sym::new(b"a"))?.info()?.len, 2);
/// # Ok(()) }
/// ```
pub trait InputLane: Lane {}                                                    // excludes EnumCode and MaybeUninit<T>
/// A plain-old-data lane: any bit pattern is a value, so fill, leases and
/// raw copies may use it. Not [`Sym`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// fn copy<'a, T: Pod + ReadLane<'a> + 'a>(v: &'a Val<'_>) -> Result<Vec<T>> {
///     Ok(v.span::<T>()?.to_vec()) // plain data: a slice can be cloned
/// }
/// assert_eq!(copy::<i64>(&host.eval("til 3")?)?, [0, 1, 2]);
/// let days = ctx.array(&[Month(1), Month(2)], Attr::None)?; // and 2000-02
/// assert_eq!(copy::<Month>(&days)?, [Month(1), Month(2)]);
/// assert_eq!((Guid([0; 16]), Bool::from(true)), (Guid([0; 16]), true.into()));
/// let types = [Timestamp::TYPE, Datetime::TYPE, Timespan::TYPE,
///     Minute::TYPE, Second::TYPE, Time::TYPE, Date::TYPE, Char::TYPE];
/// assert!(types.iter().all(|t| *t != i64::TYPE)); // none is a plain long
/// # Ok(()) }
/// ```
pub trait Pod: InputLane {}                                                     // fixed-width input lanes, not Sym
/// A lane readable from a value that lives for `'owner`; a [`Sym`] read
/// borrows the value, so it cannot outlive it.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// fn first<'a, T: ReadLane<'a>>(v: &'a Val<'_>, mut one: T) -> Result<T> {
///     v.read(0, std::slice::from_mut(&mut one))?; // decodes stored lanes too
///     Ok(one) // a Sym still borrows v
/// }
/// let v = host.eval("`IBM`MSFT")?;
/// assert_eq!(first(&v, Sym::new(b""))?.as_bytes()?, b"IBM");
/// # Ok(()) }
/// ```
pub trait ReadLane<'owner>: Lane {}                                             // the lifetime ties Sym to its value
impl<T: Pod> sealed::Lane for MaybeUninit<T> {}                                 // uninit lanes, e.g. read into scratch
impl<T: Pod> Lane for MaybeUninit<T> { const TYPE: l_type = T::TYPE; }          // Uninitialized output slots keep the lane tag
impl<'owner, T: Pod + ReadLane<'owner>> ReadLane<'owner> for MaybeUninit<T> {}  // readable like T
macro_rules! lanes {                                                            // grants every POD lane trait: the type must match its tag's layout
    ($($ty:ty => $tag:ident),+ $(,)?) => {$(                                    // Rust type => l.h tag
        impl sealed::Lane for $ty {}                                            // admitted to Lane
        impl Lane for $ty { const TYPE: l_type = $tag; }                        // its tag
        impl InputLane for $ty {}                                               // accepted as input
        impl Pod for $ty {}                                                     // plain data
        impl ReadLane<'_> for $ty {}                                            // readable for any lifetime: copied out
    )+}; }                                                                      // Repeat the trait bundle for each POD lane
macro_rules! lane_types {                                                       // newtypes only: no lane trait, so EnumCode stays read-only
    ($($name:ident($repr:ty) => $d:literal),+ $(,)?) => {$(                     // Name(repr) => "doc"
        #[doc = $d]                                                             // what the lane holds
        #[doc = "\n- Example: [`Lane`].\n- Since: ABI 5."]                      // the same two facts for every row
        #[derive(Copy, Clone, Debug, PartialEq)] #[repr(transparent)]           // Preserve the layout of the documented lane
        pub struct $name(pub $repr);                                            // the raw lane is public
    )+}; }                                                                      // Repeat for each transparent wrapper
lane_types!(                                                                    // l.h's typed lanes, with their raw Rust layout
    Guid([u8; 16]) => "A GUID lane: 16 bytes.",                                 // L_GUID
    Char(u8) => "A character lane: one byte.",                                  // L_CHAR
    Timestamp(i64) => "A timestamp lane: nanoseconds since 2000-01-01.",        // L_TIMESTAMP
    Month(i32) => "A month lane: months since 2000-01.",                        // L_MONTH
    Date(i32) => "A date lane: days since 2000-01-01.",                         // L_DATE
    Datetime(f64) => "A datetime lane: fractional days since 2000-01-01.",      // L_DATETIME
    Timespan(i64) => "A timespan lane: nanoseconds.",                           // L_TIMESPAN
    Minute(i32) => "A minute lane: minutes from midnight.",                     // L_MINUTE
    Second(i32) => "A second lane: seconds from midnight.",                     // L_SECOND
    Time(i32) => "A time lane: milliseconds from midnight.",                    // L_TIME
    EnumCode(i32) => "An enum lane's code into its domain; read-only.",         // L_ENUM; null is i32::MIN
);                                                                              // Bool stands apart: not every byte is a valid one
/// An L boolean lane: one byte. This crate builds only 0 or 1, and copying
/// reads give L's booleans as 0 or 1, which is why it is not a `u8`.
/// Convert with `Bool::from(true)` and `bool::from(b)`.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let v = ctx.array(&[Bool::from(true), Bool::from(false)], Attr::None)?;
/// assert_eq!(host.call("sum", &[v.as_ref()])?.unbox::<i64>()?, 1);
/// assert!(bool::from(host.eval("1<2")?.unbox::<Bool>()?));
/// # Ok(()) }
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)] #[repr(transparent)]               // Keep the one-byte layout and equality on boolean lanes
pub struct Bool(u8);                                                            // private: only 0 or 1 is built here
impl From<bool> for Bool {                                                      // Rust bool into a lane
    fn from(value: bool) -> Self { Self(u8::from(value)) }                      // false 0, true 1
}                                                                               // the only way to make a Bool, so its byte is 0 or 1
impl From<Bool> for bool { fn from(value: Bool) -> Self { value.0 != 0 } }      // Interpret any nonzero byte as true
lanes!(                                                                         // every POD lane type and its l.h tag
    Bool => L_BOOL, Guid => L_GUID, u8 => L_BYTE, i16 => L_I16,                 // bool, guid, byte, short
    i32 => L_I32, i64 => L_I64, f32 => L_F32, f64 => L_F64,                     // int, long, real, float
    Char => L_CHAR, Timestamp => L_TIMESTAMP, Month => L_MONTH,                 // char and temporals
    Date => L_DATE, Datetime => L_DATETIME, Timespan => L_TIMESPAN,             // more temporals
    Minute => L_MINUTE, Second => L_SECOND, Time => L_TIME,                     // the last temporals
);                                                                              // Sym and EnumCode get their traits by hand below
impl sealed::Lane for EnumCode {}                                               // a lane, but not an input
impl Lane for EnumCode { const TYPE: l_type = L_ENUM; }                         // read-only lanes
impl ReadLane<'_> for EnumCode {}                                               // span and read give codes
/// A length-delimited symbol name, with the same layout as a C l_bytes.
/// Built from Rust bytes with [`Sym::new`], or read from a value, whose
/// lifetime `'a` it then borrows.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let names = [Sym::new(b"IBM"), Sym::new(b"MSFT")]; // borrow the literals
/// let v = ctx.array(&names, Attr::None)?; // L copies the names
/// let mut back = [Sym::new(b""); 2];
/// v.read(0, &mut back)?; // these borrow v
/// assert_eq!(back[1].as_bytes()?, b"MSFT");
/// # Ok(()) }
/// ```
#[derive(Copy, Clone)]                                                          // a borrowed view
#[repr(transparent)]                                                            // exactly an l_bytes
pub struct Sym<'a>(l_bytes, PhantomData<&'a [u8]>);                             // pointer and length, tied to 'a
impl<'a> Sym<'a> {                                                              // symbol lanes
    /// A symbol naming `name`, borrowed for `'a`.
    ///
    /// - Owner: the symbol borrows `name`.
    /// - Errors: none here. A name with a NUL is ARG where it is used.
    /// - Thread: any, but a `Sym` stays on its thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let v = ctx.atom(Sym::new(b"IBM"))?;
    /// assert_eq!(v.unbox::<Sym>()?.as_bytes()?, b"IBM");
    /// # Ok(()) }
    /// ```
    pub fn new(name: &'a [u8]) -> Self { Self(bytes(name), PhantomData) }       // no copy
    /// The symbol's bytes. ENGINE for a NULL pointer with a nonzero length
    /// or a length past `isize::MAX`; a dangling pointer is not detected.
    ///
    /// - Owner: the bytes belong to the text or the value the symbol came from.
    /// - Errors: ENGINE, as above.
    /// - Thread: any, but a `Sym` stays on its thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// assert_eq!(Sym::new(b"IBM").as_bytes()?, b"IBM");
    /// # Ok(()) }
    /// ```
    pub fn as_bytes(self) -> Result<&'a [u8]> {                                 // not NUL-terminated
        unsafe { borrowed_slice(self.0.data, self.0.len) }                      // SAFETY: the source bytes stay immutable for 'a
    }                                                                           // a damaged record is an ENGINE error, not a wild pointer
}                                                                               // equality is on as_bytes, as Sym itself has none
impl sealed::Lane for Sym<'_> {}                                                // it can be read, so MaybeUninit and spans may name it
impl Lane for Sym<'_> { const TYPE: l_type = L_SYM; }                           // l_bytes records
impl InputLane for Sym<'_> {}                                                   // an input, but not Pod
impl<'owner: 'a, 'a> ReadLane<'owner> for Sym<'a> {}                            // a read Sym cannot outlive its value
/// One item of a general list, from [`Val::items`] or read as a lane of the
/// list. It borrows the list, so it cannot outlive it, and needs no drop.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let list = host.eval("(1.5;`IBM;\"text\";1 2 3)")?;
/// let mut two = [Item::default(); 2];
/// list.read(2, &mut two)?; // items 2 and 3
/// assert_eq!(two[0].span::<Char>()?, b"text".map(Char));
/// assert_eq!(two[1].span::<i64>()?, [1, 2, 3]);
/// # Ok(()) }
/// ```
#[derive(Copy, Clone)]                                                          // a borrowed view
#[repr(transparent)]                                                            // exactly an l_elem
pub struct Item<'a>(l_elem, PhantomData<&'a [u8]>);                             // private: only a read makes one
impl Default for Item<'_> {                                                     // for the buffer that a read fills
    fn default() -> Self { Self(l_elem { kind: 0, r#type: L_ANY, len: 0,        // of no kind
        r#as: l_cell { data: ptr::null() } }, PhantomData) }                    // and without lanes
}                                                                               // every call on it gives TYPE
impl<'a> Item<'a> {                                                             // reading an item
    /// Its kind, such as [`sys::L_VECTOR`].
    ///
    /// - Owner: a number.
    /// - Errors: none.
    /// - Thread: any, but an `Item` stays on its thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(42;1 2 3)")?;
    /// let kinds: Vec<_> = list.items()?.map(Item::kind).collect();
    /// assert_eq!(kinds, [sys::L_ATOM, sys::L_VECTOR]);
    /// # Ok(()) }
    /// ```
    pub fn kind(self) -> l_kind { self.0.kind }                                 // as info has it
    /// Its lane type, such as [`sys::L_I64`]; [`sys::L_ANY`] for a list, a
    /// table and the like.
    ///
    /// - Owner: a number.
    /// - Errors: none.
    /// - Thread: any, but an `Item` stays on its thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(42;\"text\";::)")?;
    /// let lanes: Vec<_> = list.items()?.map(Item::lane).collect();
    /// assert_eq!(lanes, [sys::L_I64, sys::L_CHAR, sys::L_ANY]);
    /// # Ok(()) }
    /// ```
    pub fn lane(self) -> l_type { self.0.r#type }                               // what unbox and span need
    /// Its number of items, keys or rows, as [`Val::info`] has it, but a
    /// symbol atom's bytes. None for a table on disk: it isn't counted.
    ///
    /// - Owner: a number.
    /// - Errors: none.
    /// - Thread: any, but an `Item` stays on its thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(42;\"text\";`IBM;([]a:1 2))")?;
    /// let counts: Vec<_> = list.items()?.map(Item::count).collect();
    /// assert_eq!(counts, [Some(1), Some(4), Some(3), Some(2)]);
    /// # Ok(()) }
    /// ```
    pub fn count(self) -> Option<usize> {                                       // not len: that promises is_empty
        Some(self.0.len).filter(|len| *len != usize::MAX)                       // l.h's SIZE_MAX
    }                                                                           // Ctx::item and info count such a table
    /// Copy an atom of exactly type `T` out. A `Sym` borrows the list.
    ///
    /// - Owner: the lane is a copy; a [`Sym`] borrows the list.
    /// - Errors: TYPE for another type and a non-atom, COPY for a [`Guid`]:
    ///   use [`Ctx::item`].
    /// - Thread: any, but an `Item` stays on its thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(1.5;`IBM)")?;
    /// let mut both = [Item::default(); 2];
    /// list.read(0, &mut both)?;
    /// assert_eq!(both[0].unbox::<f64>()?, 1.5);
    /// assert_eq!(both[1].unbox::<Sym>()?.as_bytes()?, b"IBM");
    /// # Ok(()) }
    /// ```
    pub fn unbox<T: InputLane + ReadLane<'a>>(self) -> Result<T> {              // T's tag must match
        self.of(L_ATOM, T::TYPE, "atom type mismatch")?;                        // never converted
        if T::TYPE == L_GUID {                                                  // L keeps it in two parts
            return Err(Error::new(L_COPY, "a GUID atom needs Ctx::item"));      // so there is no lane to copy
        }                                                                       // every other type is here
        let name = l_bytes { data: unsafe { self.0.r#as.data }.cast(), len:     // SAFETY: eight plain bytes; only used for a symbol
            self.0.len };                                                       // whose lane is this record
        let lane: *const T = if T::TYPE == L_SYM { (&raw const name).cast() }   // Sym is an l_bytes
            else { (&raw const self.0.r#as).cast() };                           // the others start at the first byte
        Ok(unsafe { lane.read() })                                              // SAFETY: a T of T::TYPE; at most 8 aligned bytes, or the record
    }                                                                           // a Sym lives as long as the list
    /// Borrow a vector's lanes for as long as the list lives.
    ///
    /// - Owner: the lanes stay the list's and are read-only.
    /// - Errors: TYPE for a non-vector or another lane type; COPY for what
    ///   [`Val::span`] can't lend either: use [`Ctx::item`] and read.
    /// - Thread: any, but an `Item` stays on its thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(\"abc\";\"de\")")?;
    /// let mut bytes = 0;
    /// for item in list.items()? { bytes += item.span::<Char>()?.len(); }
    /// assert_eq!(bytes, 5);
    /// # Ok(()) }
    /// ```
    pub fn span<T: ReadLane<'a>>(self) -> Result<&'a [T]> {                     // no copy
        self.of(L_VECTOR, T::TYPE, "vector type mismatch")?;                    // never converted
        let data = unsafe { self.0.r#as.data };                                 // SAFETY: a vector's member
        if data.is_null() {                                                     // symbols, stored or misaligned lanes
            return Err(Error::new(L_COPY, "the item needs Ctx::item and read"));// as Val::span refuses them
        }                                                                       // lent
        unsafe { borrowed_slice(data.cast(), self.0.len) }                      // SAFETY: immutable T lanes, alive with the list for 'a
    }                                                                           // an empty vector has a place too
    fn of(self, kind: l_kind, lane: l_type, text: &str) -> Result<()> {         // the check of both
        if (self.0.kind, self.0.r#type) == (kind, lane) { Ok(()) }              // exactly
        else { Err(Error::new(L_TYPE, text)) }                                  // the text of C
    }                                                                           // L_ANY is no T of either
}                                                                               // what nests goes through Ctx::item
impl sealed::Lane for Item<'_> {}                                               // it can be read
impl Lane for Item<'_> { const TYPE: l_type = L_ANY; }                          // l_elem records
impl<'owner: 'a, 'a> ReadLane<'owner> for Item<'a> {}                           // an Item cannot outlive its list
/// The items of a general list, in order: [`Val::items`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let list = host.eval("(\"abc\";\"de\")")?;
/// let mut items: Items = list.items()?;
/// assert_eq!(items.len(), 2); // known before the first
/// assert_eq!(items.next().unwrap().span::<Char>()?.len(), 3);
/// assert_eq!(items.len(), 1); // what is left
/// # Ok(()) }
/// ```
pub struct Items<'a> {                                                          // reads a window at a time
    list: ValRef<'a>, at: usize, len: usize,                                    // the next item, and all of them
    window: [Item<'a>; 64],                                                     // 1.5 KB: what one call of l_read gives
}                                                                               // no handle: nothing to drop
impl<'a> Iterator for Items<'a> {                                               // for item in list.items()?
    type Item = Item<'a>;                                                       // borrows the list, not the iterator
    fn next(&mut self) -> Option<Item<'a>> {                                    // one item
        if self.at == self.len { return None; }                                 // the end
        let at = self.at % self.window.len();                                   // its place
        if at == 0 && self.at > 0 {                                             // the first window came with items()
            self.fill().expect("the list lives");                               // and it could be read, so all of it can
        }                                                                       // the window holds this one
        self.at += 1;                                                           // on
        Some(self.window[at])                                                   // a copy of the record
    }                                                                           // the window goes on being used
    fn size_hint(&self) -> (usize, Option<usize>) {                             // so that collect makes room once
        (self.len - self.at, Some(self.len - self.at))                          // exact
    }                                                                           // by count
}                                                                               // the order of the list
impl ExactSizeIterator for Items<'_> {}                                         // len() is known
impl Items<'_> {                                                                // its one step
    fn fill(&mut self) -> Result<()> {                                          // the window that begins at self.at
        let n = self.window.len().min(self.len - self.at);                      // the last one is shorter
        self.list.read(self.at, &mut self.window[..n])                          // l_read with L_ANY
    }                                                                           // no lane is copied
}                                                                               // sixty-four at a time
fn slice<T: InputLane>(data: &[T]) -> l_slice {                                 // a Rust slice as l_slice, borrowed
    l_slice { r#type: T::TYPE, len: data.len(), data: data.as_ptr().cast() }    // tag, count, lanes
}                                                                               // l_slice carries no lifetime: use it within the caller's borrow
/// Options for an embedded start ([`Start::Embed`]); `Default` is the
/// provider's defaults.
///
/// The start also loads the script that the environment variable `QINIT`
/// names, or else `q.q` in the current folder, if there is one. A stop leaves
/// L's open port, its handles and the handlers of `signals` as they are: close
/// the port with `system"p 0"` before it.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// let options = Embed { workers: 2, home: b"/tmp", read_only: true,
///     signals: false, console: false }; // Embed::default() is all zero
/// let ctx = Ctx::start(Start::Embed(options))?;
/// let mut host = ctx.open(Open::Host)?;
/// assert_eq!(host.eval("system\"s\"")?.info()?.kind, sys::L_ATOM);
/// # Ok(()) }
/// ```
#[derive(Copy, Clone, Default)]                                                 // plain options
pub struct Embed<'a> {                                                          // fields map to l_opts
    /// Worker threads; 0 takes the number in the environment variable
    /// `L_NW`, or else one for each physical core, at most 48.
    pub workers: u32,                                                           // l_opts.workers
    /// L's home directory; empty takes the environment variable `LHOME`,
    /// or else `$HOME/l/`, or else the working folder.
    pub home: &'a [u8],                                                         // l_opts.home, borrowed for start
    /// Refuse writes from remote IPC clients (as `-b`).
    pub read_only: bool,                                                        // L_READ_ONLY
    /// Replace the process's SIGINT and SIGALRM handlers with L's, and add
    /// SIGSEGV and SIGBUS crash handlers where the defaults remain. With
    /// this `\T N` ends a request to L (of an IPC client or to handle 0, but
    /// not a [`Conn::eval`]) after N seconds. It takes the process's one
    /// ITIMER_REAL: such a request cancels a timer that the program set with
    /// `alarm` or `setitimer`. Without `signals` `\T N`, N above 0, is the
    /// error `T needs L_SIGNALS`.
    pub signals: bool,                                                          // L_SIGNALS
    /// If stdin is a terminal, size L's output by LINES and COLUMNS and
    /// edit lines when TERM allows. This runs no console.
    pub console: bool,                                                          // L_CONSOLE
}                                                                               // Default gives L's own choice for every field
/// How [`Ctx::start`] runs the context.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// let client = Ctx::start(Start::Client)?; // needs no interpreter
/// let l = Ctx::start(Start::Embed(Embed::default()))?; // is one
/// assert!(client.open(Open::Host).is_err()); // no L in a client
/// assert!(l.open(Open::Host).is_ok());
/// # Ok(()) }
/// ```
#[derive(Copy, Clone, Default)]                                                 // Client is the default
pub enum Start<'a> {                                                            // l_opts.mode
    /// A client: every query goes over IPC (libl or libembedl).
    #[default]                                                                  // Start::default()
    Client,                                                                     // L_CLIENT
    /// Embedded: the interpreter runs in this process (libembedl, once).
    Embed(Embed<'a>),                                                           // L_EMBED and its options
}                                                                               // what a start needs beyond the mode sits in Embed
/// A value context owned by its opening thread.
///
/// Values, connections and writers borrow it, so they are gone before it
/// goes. Dropping a context this crate started stops it (`l_stop`); L ends
/// a plugin's or a watch fire's context itself. Not `Send`: it stays on the
/// thread that started it. See [`Ctx::stop`] for the one stop that fails.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// let ctx = Ctx::start(Start::Client)?; // this thread is its owner
/// let v = ctx.atom(42i64)?; // v borrows ctx
/// assert_eq!(v.unbox::<i64>()?, 42);
/// drop(v); // or let both go at the end of the block
/// ctx.stop();
/// # Ok(()) }
/// ```
pub struct Ctx {                                                                // the safe l_ctx
    raw: NonNull<l_ctx>,                                                        // the provider's handle
    owned: bool,                                                                // false: lent to a callback; L disposes of it
}                                                                               // NonNull keeps it on the thread that started it
impl Ctx {                                                                      // making values
    /// Start a context on this thread, its owner (`l_start`). A client takes
    /// no options; a second embedded start is BUSY, one after a stop CLOSED.
    /// A start that fails can be tried again.
    ///
    /// - Owner: the context is yours; dropping it stops it.
    /// - Errors: UNSUPPORTED for an embedded start with `libl` or in a plugin,
    ///   RANGE for more than 32767 workers, ENGINE or LIMIT if L can't start.
    /// - Thread: any; the caller becomes the owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// let again = Ctx::start(Start::Embed(Embed::default())).err().unwrap();
    /// assert_eq!(again.status, Status::BUSY); // one interpreter a process
    /// drop(ctx);
    /// let late = Ctx::start(Start::Embed(Embed::default())).err().unwrap();
    /// assert_eq!(late.status, Status::CLOSED); // and one start
    /// # Ok(()) }
    /// ```
    pub fn start(mode: Start<'_>) -> Result<Self> {                             // l_start
        let (mode, embed) = match mode {                                        // the mode and its options
            Start::Client => (L_CLIENT, Embed::default()),                      // no options
            Start::Embed(embed) => (L_EMBED, embed),                            // the caller's
        };                                                                      // a client start leaves workers, home and flags at zero
        let opts = l_opts {                                                     // the record l_start reads
            size: mem::size_of::<l_opts>() as u32, abi: L_ABI_VERSION, mode,    // Record size and ABI precede the start mode
            workers: embed.workers,                                             // 0: default
            flags: (u32::from(embed.read_only) * L_READ_ONLY)                   // each bool sets its bit
                | (u32::from(embed.signals) * L_SIGNALS)                        // L's handlers replace the program's own
                | (u32::from(embed.console) * L_CONSOLE),                       // L sets up the terminal on stdin
            home: if embed.home.is_empty() { EMPTY_BYTES                        // An empty home selects the provider default
            } else { bytes(embed.home) },                                       // Borrow the directory for l_start
        };                                                                      // opts lives in this frame; l_start copies what it keeps
        Self::start_raw(&opts)                                                  // the shared tail
    }                                                                           // a client and an embedded context differ only in opts
    /// Start from a raw record. A nonempty `home` must point at readable
    /// bytes for the call: the provider checks shape, not pointers.
    #[doc(hidden)]                                                              // for tests of l_start's checks
    pub fn start_raw(opts: &l_opts) -> Result<Self> {                           // l_start as given
        let raw = get!(l_start(opts))?;                                         // the new context, or its error
        Self::from_handle(raw, true)                                            // owned: drop stops it
    }                                                                           // the caller now holds the only owner of raw
    #[doc(hidden)]                                                              // binding authors only: raw calls bypass the checks here
    pub fn raw(&self) -> *mut l_ctx { self.raw.as_ptr() }                       // self still stops it; do not pass it to l_stop
    /// Stop the context (`l_stop`); the same as dropping it. The status is
    /// discarded: dropping a context inside one of its own calls (eval, call,
    /// close, fill or pfor), or an embedded one inside a watch callback or
    /// pump, is BUSY and leaves it running, its handle leaked.
    ///
    /// - Owner: takes the context. Its values and connections are gone before,
    ///   because they borrow it. An [`OwnedSpan`] stays.
    /// - Errors: none are reported, as above.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// let ctx = Ctx::start(Start::Client)?;
    /// ctx.stop();
    /// let next = Ctx::start(Start::Client)?; // a client can start again
    /// next.stop();
    /// # Ok(()) }
    /// ```
    pub fn stop(self) { drop(self); }                                           // consumes self
    fn from_handle(raw: *mut l_ctx, owned: bool) -> Result<Self> {              // wrap a handle
        let raw = NonNull::new(raw).ok_or_else(|| Error::new(Status::ENGINE,    // NULL is a provider fault
            "missing context"))?;                                               // l_start gave L_OK and NULL, or L lent a NULL context
        Ok(Self { raw, owned })                                                 // wrapped
    }                                                                           // dropping an owned one stops the context
    /// The raw handle of `val`, refusing a value of another context (ARG).
    #[doc(hidden)]                                                              // Python's binding checks its values with it
    pub fn require(&self, val: ValRef<'_>) -> Result<l_val> {                   // the context check
        if self.raw != val.ctx {                                                // another context's value
            return Err(Error::new(Status::ARG,                                  // refused before C sees it
                "value belongs to another context"));                           // caught here: the handle never reaches the other context
        }                                                                       // same context, so the handle may cross into C
        Ok(val.raw)                                                             // lent: val still releases it
    }                                                                           // refused here, so the error names the cause
    fn with_handles<R>(&self, vals: &[ValRef<'_>],                              // check many values, then
        work: impl FnOnce(&[l_val]) -> Result<R>) -> Result<R> {                // hand their raw handles to work
        let mut stack = [0; 8];                                                 // a short argument list needs no heap allocation
        if let Some(handles) = stack.get_mut(..vals.len()) {                    // only the slots this call needs
            for (handle, val) in handles.iter_mut().zip(vals) {                 // in argument order
                *handle = self.require(*val)?;                                  // a foreign handle is refused before C sees it
            }                                                                   // all belong to this context
            work(handles)                                                       // the stack array lives through work
        } else {                                                                // more than 8
            let handles = vals.iter().map(|val| self.require(*val))             // checked
                .collect::<Result<Vec<_>>>()?;                                  // on the heap
            work(&handles)                                                      // borrowed from the Vec
        }                                                                       // both ways give work the same slice of raw handles
    }                                                                           // the handles are lent to work and stay the callers'
    /// # Safety
    /// On L_OK the call writes to `out` a fresh owned handle of this
    /// context, which passes to the wrapper; on failure it writes the
    /// message bytes it counts in `err.len`.
    #[doc(hidden)]                                                              // unsafe contract above: call must write a fresh handle
    pub unsafe fn create(&self,                                                 // run a value-making call
        call: impl FnOnce(*mut l_val, *mut l_err) -> l_status,                  // it writes out and err
    ) -> Result<Val<'_>> { Val::new(self, unsafe { output(call) }?) }           // SAFETY: create requires a fresh output on success
    /// An owned handle to `val` (`l_keep`); ARG for another context's.
    ///
    /// - Owner: both handles are yours. The data is shared, not copied.
    /// - Errors: ARG.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let v = ctx.array(&[1i64, 2], Attr::None)?;
    /// let twin = ctx.keep(v.as_ref())?;
    /// drop(v); // the value lives while one handle does
    /// assert_eq!(twin.span::<i64>()?, [1, 2]);
    /// # Ok(()) }
    /// ```
    pub fn keep(&self, val: ValRef<'_>) -> Result<Val<'_>> {                    // how a borrowed plugin argument is kept
        let val = self.require(val)?;                                           // a foreign value would be counted in the wrong context
        make!(self => l_keep(val))                                              // the new handle
    }                                                                           // both handles must be dropped; the value lives until the last
    /// The element at `index` of a vector or list (`l_item`); RANGE past
    /// the end, TYPE for an atom, dictionary or table. An enum's code
    /// resolves to its symbol, the null one included; TYPE if the domain
    /// is gone.
    ///
    /// - Owner: the item is yours, `seq` stays yours.
    /// - Errors: RANGE, TYPE and ARG, as above.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(1 2 3;`a)")?; // items of two kinds
    /// assert_eq!(ctx.item(list.as_ref(), 0)?.info()?.len, 3);
    /// let past = ctx.item(list.as_ref(), 2).err().unwrap();
    /// assert_eq!(past.status, Status::RANGE);
    /// # Ok(()) }
    /// ```
    pub fn item(&self, seq: ValRef<'_>, index: usize) -> Result<Val<'_>> {      // a new owned value
        let seq = self.require(seq)?;                                           // seq is only read, and stays the caller's
        make!(self => l_item(seq, index))                                       // the element
    }                                                                           // one element, or L's own item of a list
    /// A new atom holding `val` (`l_atom`).
    ///
    /// - Owner: the atom is yours.
    /// - Errors: ARG for a symbol with a NUL in it.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let day = ctx.atom(Date(9497))?; // days since 2000-01-01
    /// let year = host.call("string", &[day.as_ref()])?;
    /// assert_eq!(year.span::<Char>()?[..4], *b"2026".map(Char).as_slice());
    /// # Ok(()) }
    /// ```
    pub fn atom<T: InputLane>(&self, val: T) -> Result<Val<'_>> {               // any input lane
        let data = ptr::from_ref(&val).cast();                                  // one lane, borrowed for the call
        make!(self => l_atom(T::TYPE, data))                                    // tagged with T's type
    }                                                                           // L copies the lane, so val may go away
    /// A new vector copied from `data` with `attr` (`l_array`); the data
    /// stays yours. A claim the provider cannot apply fails the call.
    ///
    /// - Owner: the vector is yours.
    /// - Errors: ENGINE for a claim that doesn't hold, ARG for a symbol with a
    ///   NUL in it, LIMIT for too many lanes.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let px = ctx.array(&[1.5f64, 2.5, 5.0], Attr::Sorted)?;
    /// assert_eq!(px.info()?.len, 3);
    /// # Ok(()) }
    /// ```
    pub fn array<T: InputLane>(&self, data: &[T], attr: Attr) ->                // copies the lanes
        Result<Val<'_>> { make!(self => l_array(slice(data), attr as u32)) }    // the slice lends initialized lanes for this call
    /// A new vector of `len` zeroed lanes that `fill` writes in place, once
    /// (`l_fill`). The slice is lent for the call only; owner calls may run
    /// inside it, but stopping is BUSY. fill's error (or a panic,
    /// CALLBACK) fails the call; the half-built vector is dropped.
    ///
    /// - Owner: the vector is yours.
    /// - Errors: those of `fill`, CALLBACK for a panic, ENGINE for a claim that
    ///   doesn't hold, LIMIT for too many lanes.
    /// - Thread: owner; `fill` runs on it before the call returns.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let squares = ctx.fill(4, Attr::None, |lanes: &mut [i64]| {
    ///     for (lane, i) in lanes.iter_mut().zip(0..) { *lane = i * i; }
    ///     Ok(()) // an error here fails the call
    /// })?;
    /// assert_eq!(squares.span::<i64>()?, [0, 1, 4, 9]);
    /// # Ok(()) }
    /// ```
    pub fn fill<T: Pod, F: FnOnce(&mut [T]) -> Result<()>>(&self, len: usize,   // lane type, count
        attr: Attr, fill: F) -> Result<Val<'_>> {                               // attribute and the writer closure
        self.fill_raw(T::TYPE, len, attr as u32, |data, len| {                  // fill through the raw form
            let data = data.cast::<T>();                                        // the lanes as T
            check_buffer(data, len)?;                                           // reject NULL, misalignment or an oversized length
            let lanes = if len == 0 {                                           // nothing to fill
                &mut []                                                         // an empty slice
            } else {                                                            // the provider's lanes
                unsafe { slice::from_raw_parts_mut(data, len) }                 // SAFETY: exclusive, aligned, zeroed lanes for this call
            };                                                                  // a zero-length vector needs no lanes to write
            fill(lanes)                                                         // the caller's closure
        }).map_err(|(error, _)| error)                                          // drop any half-built vector
    }                                                                           // a failing closure leaves no vector behind
    /// fill with a raw lane tag: work gets the lanes' address and count
    /// once, valid only while it runs. On failure, `Some` holds the vector
    /// (without its attribute) if work ran; a failure before gives `None`.
    #[doc(hidden)]                                                              // bindings use it to hand back the half-filled vector
    pub fn fill_raw<F: FnOnce(*mut c_void, usize) -> Result<()>>(&self,         // raw lanes callback
        r#type: l_type, len: usize, attr: l_attr, fill: F)                      // tag, count, attribute
        -> std::result::Result<Val<'_>, (Error, Option<Val<'_>>)> {             // the value, or error and leftovers
        unsafe extern "C" fn run<F: FnOnce(*mut c_void, usize) -> Result<()>>(  // C trampoline
            data: *mut c_void, len: usize, user: *mut c_void,                   // the lanes and our closure
            err: *mut l_err) -> l_status {                                      // the error out
            let result = callback(|| {                                          // a panic in the user's fill becomes L_CALLBACK
                let work = unsafe { &mut *user.cast::<Option<F>>() }            // SAFETY: one synchronous call with the live Option<F>
                    .take()                                                     // FnOnce: take it out
                    .ok_or_else(|| Error::new(Status::ENGINE,                   // a second call is a provider fault
                        "fill called twice"))?;                                 // l.h promises one call; a second finds the Option empty
                work(data, len)                                                 // run the closure
            });                                                                 // fill has run once and is dropped by now
            unsafe { callback_status(result, err) }                             // SAFETY: err is C's own pointer: NULL or writable
        }                                                                       // l_fill reads the status to keep or refuse the vector
        let (mut fill, mut out) = (Some(fill), 0);                              // the closure and the output slot
        match status(|err| unsafe {                                             // SAFETY: a live closure and its matching trampoline
            l_fill(self.raw.as_ptr(), r#type, len, attr, Some(run::<F>),        // l_fill alone can return a value with a failure (l.h)
                ptr::from_mut(&mut fill).cast(), &mut out, err)                 // user: &mut Option<F>; out: set even on a late failure
        }) {                                                                    // the status
            Ok(()) => Val::new(self, out).map_err(|error| (error, None)),       // the new vector
            Err(error) => Err((error, Val::new(self, out).ok())),               // the error, and any vector C returned
        }                                                                       // every handle that C wrote has an owner
    }                                                                           // plain fill drops the leftover; Python's binding returns it
    /// A general list of `items` (`l_list`); the items stay yours.
    ///
    /// - Owner: the list is yours and holds its own references.
    /// - Errors: ARG for a value of another context.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let (n, name) = (ctx.atom(1i64)?, ctx.atom(Sym::new(b"a"))?);
    /// let list = ctx.list(&[n.as_ref(), name.as_ref()])?; // (1;`a)
    /// assert_eq!(list.info()?.kind, sys::L_LIST);
    /// # Ok(()) }
    /// ```
    pub fn list(&self, items: &[ValRef<'_>]) -> Result<Val<'_>> {               // ARG for another context's
        self.with_handles(items, |items| make!(self => l_list(                  // the checked handles
            items.as_ptr(), items.len())))                                      // l_list keeps its own reference to each item
    }                                                                           // the list holds its own references
    /// A dictionary of two equal-length sequences, or a keyed table of two
    /// unparted tables (`l_dict`). Other shapes are TYPE; unequal lengths
    /// RANGE.
    ///
    /// - Owner: the result is yours, so are the inputs.
    /// - Errors: TYPE, RANGE and ARG.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let keys = ctx.array(&[Sym::new(b"a"), Sym::new(b"b")], Attr::None)?;
    /// let vals = ctx.array(&[10i64, 20], Attr::None)?;
    /// let d = ctx.dict(keys.as_ref(), vals.as_ref())?; // `a`b!10 20
    /// assert_eq!(host.call("sum", &[d.as_ref()])?.unbox::<i64>()?, 30);
    /// # Ok(()) }
    /// ```
    pub fn dict(&self, keys: ValRef<'_>, vals: ValRef<'_>) -> Result<Val<'_>> { // inputs stay yours
        let (keys, vals) = (self.require(keys)?, self.require(vals)?);          // both are checked before L sees either
        make!(self => l_dict(keys, vals))                                       // the new dictionary
    }                                                                           // unequal lengths are a RANGE error
    /// Split a value in two (`l_parts`): (keys, values) of a dictionary,
    /// (key, value) tables of a keyed table, (names, columns) of a table, or
    /// (symbol domain, `i32` codes) of an enum vector; TYPE if the domain
    /// is gone. A symbol vector that is stored with a dictionary gives its
    /// names and `i32` codes too, but not in a client context (TYPE).
    ///
    /// - Owner: both halves are yours.
    /// - Errors: TYPE for a value without halves, ARG for another context's.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let table = host.eval("([]a:1 2;b:3 4)")?;
    /// let (names, columns) = ctx.parts(table.as_ref())?;
    /// assert_eq!((names.info()?.len, columns.info()?.len), (2, 2));
    /// # Ok(()) }
    /// ```
    pub fn parts(&self, value: ValRef<'_>) -> Result<(Val<'_>, Val<'_>)> {      // both are yours
        let value = self.require(value)?;                                       // a dictionary, a table, a keyed table or an enum
        let (mut first, mut second) = (0, 0);                                   // the two outputs
        status(|err| unsafe { l_parts(self.raw.as_ptr(), value, &mut first,     // SAFETY: two live outs; a failure writes neither
            &mut second, err) })?;                                              // a failure sets neither; both are owned only together
        let (first, second) = (Val::new(self, first), Val::new(self, second));  // own both
        Ok((first?, second?))                                                   // ENGINE if either is 0
    }                                                                           // the inverse of dict
    /// A table from named, equal-length vectors or lists (`l_table`); the
    /// first `keys` columns are keys (0: a plain table). Needs a column
    /// past the keys; names nonempty and NUL-free; a name that repeats
    /// gets a number: a, a1, a2.
    /// Unequal lengths or a table column are ARG, any other non-sequence
    /// TYPE.
    ///
    /// - Owner: the table is yours, the columns stay yours.
    /// - Errors: ARG, with the text `type` or `length` for a bad column, and
    ///   TYPE, as above.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let a = ctx.array(&[1i64, 2], Attr::None)?;
    /// let field: (&[u8], ValRef) = (b"a", a.as_ref());
    /// let table = ctx.table(&[field, field], 0)?; // the same name twice
    /// assert_eq!(ctx.field(table.as_ref(), "a1")?.span::<i64>()?, [1, 2]);
    /// # Ok(()) }
    /// ```
    pub fn table(&self, fields: &[(&[u8], ValRef<'_>)], keys: usize) ->         // (name, column) pairs
        Result<Val<'_>> {                                                       // the new table
        let fields = fields.iter().map(|(name, val)| {                          // each column
            Ok(l_column { name: bytes(name), col: self.require(*val)? })        // checked
        }).collect::<Result<Vec<_>>>()?;                                        // as l_column records
        make!(self => l_table(fields.as_ptr(), fields.len(), keys))             // Borrow all columns with the key columns first
    }                                                                           // unequal column lengths are L_ARG
    /// A table's column by name (`l_field`): the first match, key columns
    /// first. MISSING if absent; ARG for an empty or NUL-holding name;
    /// TYPE for a non-table.
    ///
    /// - Owner: the column is yours.
    /// - Errors: MISSING, ARG and TYPE, as above.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let trades = host.eval("([]sym:`a`b;qty:10 20)")?;
    /// let qty = ctx.field(trades.as_ref(), "qty")?;
    /// assert_eq!(qty.span::<i64>()?, [10, 20]);
    /// let none = ctx.field(trades.as_ref(), "px").err().unwrap();
    /// assert_eq!(none.status, Status::MISSING);
    /// # Ok(()) }
    /// ```
    pub fn field(&self, table: ValRef<'_>, name: impl AsRef<[u8]>) ->           // counted bytes, at most INT_MAX
        Result<Val<'_>> {                                                       // the column
        let table = self.require(table)?;                                       // MISSING if no column has that name
        make!(self => l_field(table, bytes(name.as_ref())))                     // name borrowed for the call
    }                                                                           // the column stays valid after the table is dropped
    /// An enum vector of `codes` into the global symbol list `name`, as
    /// `` `name$ `` does (`l_enums`). Codes are zero-based, `i32::MIN` null.
    /// The name must hold a symbol list (else ARG); a code past it is
    /// RANGE. Unique and Parted need a `u#` domain, Sorted an `s#` one
    /// (a null code then drops the claim, L_OK), else ARG. Interpreter
    /// only: a client is UNSUPPORTED.
    ///
    /// - Owner: the vector is yours; the domain stays L's global.
    /// - Errors: ARG, RANGE and UNSUPPORTED, as above.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// host.eval("side:`buy`sell")?; // the domain
    /// let v = ctx.enums("side", &[1, 0, 1], Attr::None)?;
    /// let (domain, codes) = ctx.parts(v.as_ref())?;
    /// assert_eq!(domain.info()?.len, 2);
    /// assert_eq!(codes.span::<i32>()?, [1, 0, 1]);
    /// assert_eq!(v.span::<EnumCode>()?[0], EnumCode(1)); // or without parts
    /// # Ok(()) }
    /// ```
    pub fn enums(&self, name: impl AsRef<[u8]>, codes: &[i32], attr: Attr) ->   // name: a global symbol list, as `d$
        Result<Val<'_>> {                                                       // the enum vector
        make!(self => l_enums(bytes(name.as_ref()),                             // the name's bytes, borrowed for the call
            codes.as_ptr(), codes.len(), attr as u32))                          // the codes and the claim
    }                                                                           // a code outside the domain is refused
    /// Serialize `val` to an IPC frame, a byte vector (`l_dumps`). Equal
    /// values can have different frames, as a frame also says which vectors
    /// are known to ascend: don't compare or hash frames.
    ///
    /// - Owner: the frame, a byte vector, is yours.
    /// - Errors: TYPE for a value that is or holds a function, LIMIT for a
    ///   frame that is too large.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let one = ctx.atom(1i64)?;
    /// let frame = ctx.dumps(one.as_ref(), Wire::Classic)?;
    /// assert_eq!(frame.info()?.len, 17); // 8 of header, 1 of type, 8 of data
    /// # Ok(()) }
    /// ```
    pub fn dumps(&self, val: ValRef<'_>, wire: Wire) -> Result<Val<'_>> {       // in the given format
        let val = self.require(val)?;                                           // encoding reads it in place
        make!(self => l_dumps(val, wire as u32))                                // the bytes as a value
    }                                                                           // loads takes them back, in this process or another
    /// Decode one IPC frame (`l_loads`); the bytes are borrowed.
    ///
    /// - Owner: the value is yours and keeps nothing of `input`.
    /// - Errors: ARG for anything but one whole frame, REMOTE for a frame that
    ///   carries an error, LIMIT for one above the memory limit.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let one = ctx.atom(1i64)?;
    /// let frame = ctx.dumps(one.as_ref(), Wire::Auto)?;
    /// let bytes = frame.span::<u8>()?;
    /// assert_eq!(ctx.loads(bytes)?.unbox::<i64>()?, 1);
    /// assert_eq!(ctx.loads(&bytes[1..]).err().unwrap().status, Status::ARG);
    /// # Ok(()) }
    /// ```
    pub fn loads(&self, input: &[u8]) -> Result<Val<'_>> {                      // a new value
        make!(self => l_loads(bytes(input)))                                    // decode
    } }                                                                         // Finish value construction on Ctx
impl Drop for Ctx {                                                             // stop an owned context
    fn drop(&mut self) {                                                        // last use of the context
        if self.owned {                                                         // a lent context is L's to free
            // A Ctx is not Send, and fill and pfor borrow it: no THREAD and no
            // BUSY there. An embedded stop inside a watch fire is BUSY: a leak.
            let _ = unsafe { l_stop(self.raw.as_ptr()) };                       // SAFETY: our live handle; BUSY and THREAD free nothing
        } }                                                                     // Callback contexts stay with the provider
}                                                                               // every Val, Conn and Writer borrowed it, so none is left
/// An owned value of a context: dropping it releases it (`l_drop`). It
/// borrows its [`Ctx`], so it cannot outlive it; it stays on the owner
/// thread. Lend it with [`Val::as_ref`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let v: Val = host.eval("10 20 30")?; // owned: dropped at the block's end
/// assert_eq!(v.info()?.len, 3);
/// let sum = host.call("sum", &[v.as_ref()])?; // lent for the call
/// assert_eq!(sum.unbox::<i64>()?, 60);
/// # Ok(()) }
/// ```
pub struct Val<'ctx> {                                                          // the safe l_val
    ctx: &'ctx Ctx,                                                             // it must outlive the value: l_drop needs it
    raw: l_val,                                                                 // the handle, never 0
}                                                                               // not Clone: Ctx::keep makes a second handle
/// Immutable vector lanes independent of the source context.
///
/// From [`Val::into_span`]: the lanes outlive the value, its connection and
/// its context; dropping this releases them, on any thread.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let v = ctx.fill(1 << 20, Attr::None, |_: &mut [i64]| Ok(()))?; // zeros
/// let lanes: OwnedSpan<i64> = v.into_span().map_err(|(_, error)| error)?;
/// ctx.stop(); // the lanes stay
/// let sum = std::thread::spawn(move || lanes.as_slice().iter().sum::<i64>());
/// assert_eq!(sum.join().unwrap(), 0); // released on that thread
/// # Ok(()) }
/// ```
pub struct OwnedSpan<T: Pod> {                                                  // an l_lease as a typed slice
    lease: NonNull<l_lease>,                                                    // the provider's lease
    lane: PhantomData<T>,                                                       // the lane type it holds
}                                                                               // no borrow of a context: it may outlive all of them
// SAFETY: leased POD lanes stay immutable until release, and the ABI allows
// both reads and the release on any thread.
unsafe impl<T: Pod> Send for OwnedSpan<T> {}                                    // movable across threads
unsafe impl<T: Pod> Sync for OwnedSpan<T> {}                                    // and shareable
impl<T: Pod> OwnedSpan<T> {                                                     // reading and handing off a lease
    /// The leased lanes. Panics only if the provider broke the lease.
    ///
    /// - Owner: the lanes belong to the span and end with it.
    /// - Errors: none.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let v = ctx.fill(1 << 20, Attr::None, |_: &mut [i64]| Ok(()))?;
    /// let lanes = v.into_span::<i64>().map_err(|(_, error)| error)?;
    /// assert_eq!(lanes.as_slice().len(), 1 << 20);
    /// # Ok(()) }
    /// ```
    pub fn as_slice(&self) -> &[T] {                                            // valid while self lives
        let span = unsafe { self.lease.as_ref().span };                         // SAFETY: borrowing self keeps the lease alive
        unsafe { borrowed_slice(span.data.cast(), span.len) }.expect(           // SAFETY: l_span checked T and leased immutable lanes
            "provider lease payload")                                           // a broken lease is a provider bug
    }                                                                           // no lanes were copied
    /// Give up the lease as its raw descriptor: the caller must call
    /// `(*lease).release` with it exactly once, from any thread, after the
    /// last read of `(*lease).span`.
    ///
    /// - Owner: the lease is yours, for `release`.
    /// - Errors: none.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let v = ctx.fill(1 << 20, Attr::None, |_: &mut [i64]| Ok(()))?;
    /// let span = v.into_span::<i64>().map_err(|(_, error)| error)?;
    /// let lease = span.into_raw(); // for C code, say
    /// unsafe {
    ///     assert_eq!((*lease).span.len, 1 << 20);
    ///     (*lease).release.unwrap()(lease); // exactly once
    /// }
    /// # Ok(()) }
    /// ```
    pub fn into_raw(self) -> *const l_lease {                                   // call (*lease).release once
        let lease = self.lease.as_ptr();                                        // taken first: forget moves self away
        mem::forget(self);                                                      // no release here
        lease                                                                   // now the caller's
    }                                                                           // without that call the vector leaks
}                                                                               // whoever keeps the span needs no context to read it
impl<T: Pod> Drop for OwnedSpan<T> {                                            // release the lease
    fn drop(&mut self) {                                                        // exactly once
        let lease = self.lease.as_ptr();                                        // its address is what release takes
        let release = unsafe { self.lease.as_ref().release }.expect(            // SAFETY: this owner holds the unreleased lease
            "provider lease release");                                          // a NULL release is a provider bug
        unsafe { release(lease) };                                              // SAFETY: the one release; frees the lanes and the lease
    }                                                                           // may run on any thread, after the context has stopped
}                                                                               // into_raw forgets self, so this never follows it
impl<'ctx> Val<'ctx> {                                                          // reading a value
    fn new(ctx: &'ctx Ctx, raw: l_val) -> Result<Self> {                        // own a fresh handle
        if raw == 0 {                                                           // l.h: zero is never a value
            return Err(Error::new(Status::ENGINE, "missing value"));            // provider fault
        }                                                                       // the provider reported success without a value
        Ok(Self { ctx, raw })                                                   // dropped with l_drop
    }                                                                           // raw has exactly this owner
    /// A borrowed view of this value, for calls that take inputs.
    ///
    /// - Owner: the view is lent and ends before the value does.
    /// - Errors: none.
    /// - Thread: owner, but the view may go to other threads.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let v = ctx.array(&[1i64, 2, 3], Attr::None)?;
    /// let view = v.as_ref();
    /// let sum = std::thread::scope(|scope| { // v outlives the scope
    ///     let work = move || view.span::<i64>().unwrap().iter().sum::<i64>();
    ///     scope.spawn(work).join().unwrap()
    /// });
    /// assert_eq!(sum, 6);
    /// # Ok(()) }
    /// ```
    pub fn as_ref(&self) -> ValRef<'_> {                                        // lives no longer than self
        ValRef { ctx: self.ctx.raw, raw: self.raw, borrow: PhantomData }        // same context and handle
    }                                                                           // the borrow of self keeps the handle alive
    /// Describe the value: kind, type, attribute, facts, length.
    ///
    /// - Owner: the record is a copy.
    /// - Errors: ARG for a value that is gone, which safe code can't have.
    /// - Thread: owner; [`ValRef::info`] runs on any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let m = ctx.array(&[1i64, 2], Attr::Unique)?.info()?;
    /// assert_eq!((m.kind, m.len), (sys::L_VECTOR, 2));
    /// # Ok(()) }
    /// ```
    pub fn info(&self) -> Result<Meta> { self.as_ref().info() }                 // see ValRef::info
    /// Copy an atom of exactly type `T` out (TYPE otherwise).
    ///
    /// - Owner: the lane is a copy; a [`Sym`] borrows the value.
    /// - Errors: TYPE for another type, a non-atom, `::` and an enum atom.
    /// - Thread: owner; [`ValRef::unbox`] runs on any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let v = host.eval("6*7")?;
    /// assert_eq!(v.unbox::<i64>()?, 42);
    /// assert_eq!(v.unbox::<f64>().err().unwrap().status, Status::TYPE);
    /// # Ok(()) }
    /// ```
    pub fn unbox<'a, T: InputLane + ReadLane<'a>>(&'a self) -> Result<T> {      // a Sym borrows self
        self.as_ref().unbox()                                                   // see ValRef::unbox
    }                                                                           // atoms only; a vector is a TYPE error
    /// Borrow the vector's lanes; on COPY (stored, symbol, misaligned or
    /// unchecked boolean lanes) use read.
    ///
    /// - Owner: the lanes stay the value's and are read-only.
    /// - Errors: TYPE for another type or a non-vector, COPY as above.
    /// - Thread: owner; [`ValRef::span`] runs on any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let v = host.eval("3 4 5")?;
    /// assert_eq!(v.span::<i64>()?[2], 5); // no copy
    /// let names = host.eval("`a`b")?; // symbols can't be lent
    /// assert_eq!(names.span::<Sym>().err().unwrap().status, Status::COPY);
    /// # Ok(()) }
    /// ```
    pub fn span<'a, T: ReadLane<'a>>(&'a self) -> Result<&'a [T]> {             // valid while self lives
        self.as_ref().span()                                                    // see ValRef::span
    }                                                                           // no lane is copied; a stored vector is a COPY error
    /// Move an exclusive POD vector's lanes out of this context (`l_span`
    /// with a lease). TYPE unless `T` is its lane type; COPY when the
    /// storage cannot move (under 1 MiB, stored, shared or misaligned
    /// lanes, an attribute other than None and Sorted, a borrowed plugin
    /// argument, and every vector inside the L executable, which leases
    /// nothing). A failure returns the value,
    /// untouched, with the error. Panics only on a provider fault.
    ///
    /// - Owner: the lanes are yours; dropping the span releases them.
    /// - Errors: TYPE and COPY, with the value, as above.
    /// - Thread: owner; the span may go anywhere.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let small = ctx.array(&[1i64, 2], Attr::None)?; // under 1 MiB
    /// let (small, error) = small.into_span::<i64>().err().unwrap();
    /// assert_eq!(error.status, Status::COPY);
    /// assert_eq!(small.span::<i64>()?, [1, 2]); // the value came back
    /// # Ok(()) }
    /// ```
    pub fn into_span<T: Pod>(self) -> std::result::Result<OwnedSpan<T>, (Self,  // T must be the vector's lane
        Error)> {                                                               // or the value back, untouched
        let result = get!(l_span(self.ctx.raw.as_ptr(), self.raw, T::TYPE,      // lease T lanes
            ptr::null_mut()));                                                  // no borrowed span wanted
        match result {                                                          // leased or not
            Ok(raw) => {                                                        // the value is retired
                mem::forget(self);                                              // L_OK already retired the handle: no l_drop
                Ok(OwnedSpan {                                                  // l_span leased T::TYPE lanes, so no recheck here
                    lease: NonNull::new(raw.cast_mut()).expect(                 // the lease descriptor, non-null on L_OK
                        "provider lease descriptor"),                           // NULL is a provider bug
                    lane: PhantomData,                                          // typed as T
                })                                                              // it releases the vector's memory when dropped
            }                                                                   // the vector outlives its context through the lease
            Err(error) => Err((self, error)),                                   // the value stays the caller's
        }                                                                       // the caller loses nothing by a refusal
    }                                                                           // the way to pass a result to another thread
    /// Copy `dst.len()` lanes from `off` into `dst`; see [`ValRef::read`].
    ///
    /// - Owner: the lanes are copies in `dst`; a [`Sym`] borrows the value.
    /// - Errors: RANGE past the end, TYPE for another type.
    /// - Thread: owner; [`ValRef::read`] runs on any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let v = host.eval("10 20 30 40")?;
    /// let mut two = [0i64; 2];
    /// v.read(1, &mut two)?; // lanes 1 and 2
    /// assert_eq!(two, [20, 30]);
    /// # Ok(()) }
    /// ```
    pub fn read<'a, T: ReadLane<'a>>(&'a self, off: usize, dst: &mut [T]) ->    // Syms borrow self
        Result<()> { self.as_ref().read(off, dst) }                             // Keep the borrow tied to self for symbol outputs
    /// The items of a general list; see [`ValRef::items`].
    ///
    /// - Owner: each [`Item`] borrows the list; there is nothing to drop.
    /// - Errors: TYPE for another kind, COPY for a list on disk.
    /// - Thread: owner; [`ValRef::items`] runs on any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(42;\"abc\";1 2!3 4)")?;
    /// let kinds: Vec<_> = list.items()?.map(|i| i.kind()).collect();
    /// assert_eq!(kinds, [sys::L_ATOM, sys::L_VECTOR, sys::L_DICT]);
    /// let first = list.items()?.next().unwrap();
    /// assert_eq!((first.lane(), first.count()), (sys::L_I64, Some(1)));
    /// assert_eq!(first.unbox::<i64>()?, 42);
    /// # Ok(()) }
    /// ```
    pub fn items(&self) -> Result<Items<'_>> { self.as_ref().items() }          // the borrow is self's
    fn into_raw(self) -> l_val {                                                // give the handle away (plugin results)
        let raw = self.raw;                                                     // read before forget takes self
        mem::forget(self);                                                      // the plugin loader takes this handle: no l_drop
        raw                                                                     // now the receiver's
    }                                                                           // whoever receives it must drop it
}                                                                               // nothing here changes a value: L's values are immutable
impl Drop for Val<'_> {                                                         // release the handle
    fn drop(&mut self) {                                                        // on the owner thread: Val is not Send
        let _ = unsafe { l_drop(self.ctx.raw.as_ptr(), self.raw) };             // SAFETY: our owned handle, released on its owner
    }                                                                           // errors are ignored: a destructor has no one to tell
}                                                                               // into_span and into_raw skip this, as the handle is gone
/// A borrowed view of a value, from [`Val::as_ref`] or a plugin argument.
/// `Copy`, and `Send`/`Sync`: info, unbox, span and read run on any thread
/// while the value lives.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let names = host.eval("`IBM`MSFT")?;
/// let total = host.eval("7")?;
/// std::thread::scope(|scope| {
///     let names: ValRef = names.as_ref(); // Copy and Send
///     let total: ValRef = total.as_ref();
///     scope.spawn(move || { // the four calls that any thread may make
///         assert_eq!(names.info().unwrap().len, 2);
///         assert!(names.span::<Sym>().is_err()); // so read them
///         let mut one = [Sym::new(b"")];
///         names.read(1, &mut one).unwrap();
///         assert_eq!(one[0].as_bytes().unwrap(), b"MSFT");
///         assert_eq!(total.unbox::<i64>().unwrap(), 7);
///     });
/// });
/// # Ok(()) }
/// ```
#[derive(Copy, Clone)]                                                          // a view, freely copied
pub struct ValRef<'a> {                                                         // the handle without ownership
    ctx: NonNull<l_ctx>,                                                        // its context, for the ownership check
    raw: l_val,                                                                 // valid while the owning Val is borrowed
    borrow: PhantomData<&'a ()>,                                                // the borrow of the value
}                                                                               // Copy, so it can go to many workers at once
// SAFETY: l.h allows info, unbox, span and read on any thread while it lives.
unsafe impl Send for ValRef<'_> {}                                              // any thread
unsafe impl Sync for ValRef<'_> {}                                              // shared too
impl<'a> ValRef<'a> {                                                           // the any-thread reads
    /// Describe the value (`l_info`): every field set; a table's `len` is
    /// its row count.
    ///
    /// - Owner: the record is a copy.
    /// - Errors: ARG for a value that is gone, which safe code can't have.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let table = host.eval("([]a:1 2 3)")?;
    /// let m = table.as_ref().info()?;
    /// assert_eq!((m.kind, m.len), (sys::L_TABLE, 3)); // three rows
    /// # Ok(()) }
    /// ```
    pub fn info(self) -> Result<Meta> {                                         // any thread; the row count was cached at publication
        get!(l_info(self.ctx.as_ptr(), self.raw))                               // into a fresh l_meta
    }                                                                           // type, length and attribute, without touching the lanes
    /// Copy an atom of exactly type `T` out (`l_unbox`); TYPE otherwise,
    /// nothing converts. A `Sym` borrows the value.
    ///
    /// - Owner: the lane is a copy; a [`Sym`] borrows the value.
    /// - Errors: TYPE for another type, a non-atom, `::` and an enum atom.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let day = host.eval("2026.01.01")?;
    /// assert_eq!(day.as_ref().unbox::<Date>()?, Date(9497)); // since 2000
    /// # Ok(()) }
    /// ```
    pub fn unbox<T: InputLane + ReadLane<'a>>(self) -> Result<T> {              // T's tag must match
        unsafe { output(|out: *mut T, err| {                                    // SAFETY: L_OK initializes T and symbol bytes live for 'a
                l_unbox(self.ctx.as_ptr(), self.raw, T::TYPE, out.cast(), err)  // copies one lane
            }) }                                                                // Return the typed lane or propagate the provider error
    }                                                                           // a wrong T is refused by tag, never converted
    /// Borrow the vector's lanes for `'a` (`l_span`, no lease). TYPE for a
    /// non-vector or another lane type; COPY for stored, symbol, misaligned
    /// or unchecked boolean lanes: use read.
    ///
    /// - Owner: the lanes stay the value's and are read-only.
    /// - Errors: TYPE and COPY, as above.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let v = host.eval("1.5 2.5")?;
    /// let view = v.as_ref();
    /// std::thread::scope(|scope| { // v lives until the thread has ended
    ///     scope.spawn(move || view.span::<f64>().unwrap()[1] == 2.5);
    /// });
    /// # Ok(()) }
    /// ```
    pub fn span<T: ReadLane<'a>>(self) -> Result<&'a [T]> {                     // the lanes where the list has them
        let span = unsafe {                                                     // SAFETY: a live output, borrowing mode
            output(|out, err| l_span(self.ctx.as_ptr(), self.raw, T::TYPE, out, // borrow, don't lease
                ptr::null_mut(), err))                                          // no lease
        }?;                                                                     // success confirms the lanes are T's
        unsafe { borrowed_slice(span.data.cast(), span.len) }                   // SAFETY: immutable T lanes live for all of 'a
    }                                                                           // L_COPY when the lanes are not in memory as T
    /// Copy or decode `dst.len()` lanes from `off` into `dst` (`l_read`);
    /// works on stored vectors too. RANGE past the end, TYPE on a mismatch.
    /// A failure may have changed `dst`: only Ok means every lane was
    /// written. Symbols borrow the value.
    ///
    /// - Owner: the lanes are copies in `dst`.
    /// - Errors: RANGE and TYPE, as above.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let names = host.eval("`IBM`MSFT")?; // symbols can only be read
    /// let mut one = [Sym::new(b"")];
    /// names.as_ref().read(1, &mut one)?;
    /// assert_eq!(one[0].as_bytes()?, b"MSFT");
    /// # Ok(()) }
    /// ```
    pub fn read<T: ReadLane<'a>>(self, off: usize, dst: &mut [T])               // symbols borrow the value
        -> Result<()> {                                                         // the lanes are in dst
        status(|err| unsafe { l_read(self.ctx.as_ptr(), self.raw, off,          // SAFETY: dst is the writable range asked for
            T::TYPE, dst.len(), dst.as_mut_ptr().cast(), err) })                // dst.len() lanes of T
    }                                                                           // decodes a stored vector as it copies
    /// The items of a general list (`l_read` with [`sys::L_ANY`]), read 64 at
    /// a time. An item that can't be lent says COPY itself: use
    /// [`Ctx::item`].
    ///
    /// - Owner: each [`Item`] borrows the list; there is nothing to drop.
    /// - Errors: TYPE for another kind, and from an older L; COPY for a list
    ///   whose items aren't in memory, such as a nested column on disk.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let list = host.eval("(\"abc\";\"de\")")?;
    /// let view = list.as_ref();
    /// std::thread::scope(|scope| { // list lives until the thread has ended
    ///     scope.spawn(move || assert_eq!(view.items().unwrap().len(), 2));
    /// });
    /// # Ok(()) }
    /// ```
    pub fn items(self) -> Result<Items<'a>> {                                   // checked here, so that the loop needs no check
        let len = self.info()?.len as usize;                                    // of anything; read refuses all but a list
        let mut items = Items { list: self, at: 0, len, window: [Item::         // from the first
            default(); 64] };                                                   // filled below
        items.fill()?;                                                          // also for an empty list: TYPE and COPY come now
        Ok(items)                                                               // next reads the other windows
    }                                                                           // random access: read into a slice of Item
}                                                                               // calls that need the owner thread are on Ctx instead
/// A writer's mode for [`Ctx::build`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let fixed = ctx.build::<i64>(Build::Fixed(100), Attr::None)?;
/// let stream = ctx.build::<i64>(Build::Stream, Attr::None)?;
/// assert!(fixed.grain() > 0 && stream.grain() == 0);
/// # Ok(()) }
/// ```
#[derive(Copy, Clone)]                                                          // plain choice
pub enum Build {                                                                // l_spec.mode and len
    /// A vector of this many lanes, written by offset, from any thread.
    Fixed(usize),                                                               // L_FIXED
    /// A vector that grows by appends on the owner thread.
    Stream,                                                                     // L_STREAM
}                                                                               // a stream suits a length that is not known before the end
/// A vector under construction, from [`Ctx::build`]. Write lanes, then
/// [`seal`](Writer::seal) it into a value; dropping it aborts (`l_abort`).
/// A shared `&Writer` may write from several threads (fixed mode).
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let n = 1_000_000;
/// let w: Writer = ctx.build::<i64>(Build::Fixed(n), Attr::None)?;
/// ctx.pfor(n, w.grain(), |piece| { // each piece is one grain
///     let lanes: Vec<i64> = piece.clone().map(|i| i as i64).collect();
///     w.write(piece.start, &lanes) // from any thread
/// })?;
/// let mut last = [0i64];
/// w.seal()?.read(n - 1, &mut last)?;
/// assert_eq!(last, [999_999]);
/// # Ok(()) }
/// ```
pub struct Writer<'ctx> {                                                       // the safe l_writer
    ctx: &'ctx Ctx,                                                             // it receives the sealed vector
    raw: *mut l_writer,                                                         // the handle; NULL once sealed or aborted
    lane: l_type,                                                               // its lane type, for nulls
    grain: usize,                                                               // write granularity; 0 for a stream
}                                                                               // one lane type for all writes, fixed by build
// SAFETY: l_write takes a fixed write on any thread and refuses a stream's
// append off the owner (THREAD). A Writer itself cannot move across threads.
unsafe impl Sync for Writer<'_> {}                                              // &Writer across threads
impl Ctx {                                                                      // writers
    /// Open a writer for a vector of `T` (`l_build`). It is yours until
    /// seal or abort (dropping it aborts); it borrows the context, so it
    /// is gone before the context stops.
    ///
    /// - Owner: the writer is yours.
    /// - Errors: LIMIT for too many lanes.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let w = ctx.build::<f64>(Build::Stream, Attr::None)?; // unknown length
    /// w.write(0, &[1.5, 2.5])?;
    /// w.write(0, &[3.5])?; // appends
    /// assert_eq!(w.seal()?.info()?.len, 3);
    /// # Ok(()) }
    /// ```
    pub fn build<T: InputLane>(&self, mode: Build, attr: Attr) ->               // fixed or stream, and its attribute
        Result<Writer<'_>> {                                                    // dropped without seal, it leaves nothing behind
        let (mode, len) = match mode {                                          // mode and length
            Build::Fixed(len) => (L_FIXED, len),                                // a known length
            Build::Stream => (L_STREAM, 0),                                     // grows by appends
        };                                                                      // the length is a promise only for a fixed writer
        let spec = l_spec { r#type: T::TYPE, attr: attr as u32, mode, len };    // the request
        self.build_raw(spec)                                                    // the shared tail
    }                                                                           // T is fixed here; every write is checked against it
    /// build from a raw record: the provider judges every field (it holds
    /// no pointers).
    #[doc(hidden)]                                                              // for lane types known only at run time
    pub fn build_raw(&self, spec: l_spec) -> Result<Writer<'_>> {               // l_build as given
        let out = get!(l_build(self.raw.as_ptr(), spec))?;                      // the writer and grain
        let writer = Writer { ctx: self, raw: out.writer, lane: spec.r#type,    // wrap first: a refusal below drops it, which aborts
            grain: out.grain };                                                 // its grain: 0 for a stream
        if writer.raw.is_null() || (out.grain == 0) != (spec.mode == L_STREAM) {// grain 0 iff stream
            return Err(Error::new(Status::ENGINE, "invalid writer descriptor"));// provider fault
        }                                                                       // with grain 0 no thread could tell what to claim
        Ok(writer)                                                              // yours
    }                                                                           // dropped unsealed, it aborts and nothing is published
}                                                                               // seal gives the vector back to this same context
impl<'ctx> Writer<'ctx> {                                                       // writing lanes
    /// Lanes per write unit: fixed writes take whole grains except the final
    /// tail. 0 for a stream.
    ///
    /// - Owner: a number.
    /// - Errors: none.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let w = ctx.build::<i64>(Build::Fixed(10), Attr::None)?;
    /// assert!(w.grain() >= 10); // so one write has to cover it all
    /// # Ok(()) }
    /// ```
    pub fn grain(&self) -> usize { self.grain }                                 // from l_build
    #[doc(hidden)]                                                              // for C calls that this file does not wrap
    pub fn raw(&self) -> *mut l_writer { self.raw }                             // NULL only after seal took the writer
    /// Write `input` at lane `off` (`l_write`); `T` must be the writer's
    /// lane (TYPE). Fixed: any thread, whole grains except the final tail
    /// (RANGE), disjoint writes at once, an overlap is OVERLAP. Stream:
    /// owner thread (THREAD), `off` 0 (ARG), appends. A rejected write
    /// commits no lanes (symbol names before a bad one may stay interned).
    ///
    /// - Owner: `input` is copied.
    /// - Errors: TYPE, RANGE, OVERLAP, THREAD and ARG, as above. ARG also for a
    ///   symbol with a NUL in it.
    /// - Thread: any for a fixed writer, owner for a stream.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let w = ctx.build::<i64>(Build::Fixed(2), Attr::None)?;
    /// w.write(0, &[1i64, 2])?;
    /// let twice = w.write(0, &[1i64, 2]).err().unwrap();
    /// assert_eq!(twice.status, Status::OVERLAP);
    /// # Ok(()) }
    /// ```
    pub fn write<T: InputLane>(&self, off: usize, input: &[T]) -> Result<()> {  // T must be the writer's lane
        self.put(off, slice(input))                                             // borrowed for the call; the lanes are copied in
    }                                                                           // fixed writes may overlap no other thread's grain
    /// Write `len` nulls at `off`, as [`write`](Writer::write) does.
    ///
    /// - Owner: nothing to release.
    /// - Errors: those of [`write`](Writer::write).
    /// - Thread: as [`write`](Writer::write).
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let w = ctx.build::<i64>(Build::Stream, Attr::None)?;
    /// w.write(0, &[5i64])?;
    /// w.nulls(0, 1)?; // L's null long is the smallest i64
    /// let mut lanes = [0i64; 2];
    /// w.seal()?.read(0, &mut lanes)?;
    /// assert_eq!(lanes, [5, i64::MIN]);
    /// # Ok(()) }
    /// ```
    pub fn nulls(&self, off: usize, len: usize) -> Result<()> {                 // the lane type's null
        self.put(off, l_slice { r#type: self.lane, len, data: ptr::null() })    // NULL data: a null run
    }                                                                           // cheaper than filling a buffer with nulls
    fn put(&self, off: usize, data: l_slice) -> Result<()> {                    // l_write
        status(|err| unsafe { l_write(self.raw, off, data, err) })              // SAFETY: raw is open until seal or abort, which take self
    }                                                                           // a sealed writer cannot reach here
    /// Finish into a value (`l_seal`); the writer is consumed either way.
    /// INCOMPLETE if grains were left unwritten. A client's result is the
    /// coded wire form (span may be COPY: read it); an interpreter's has
    /// raw lanes. Taking `self` means every `&Writer` write has returned.
    ///
    /// - Owner: takes the writer; the vector is yours.
    /// - Errors: INCOMPLETE, and ENGINE or LIMIT for a claim that doesn't
    ///   hold.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let w = ctx.build::<i64>(Build::Fixed(2), Attr::None)?;
    /// let hole = w.seal().err().unwrap(); // nothing was written
    /// assert_eq!(hole.status, Status::INCOMPLETE);
    /// # Ok(()) }
    /// ```
    pub fn seal(mut self) -> Result<Val<'ctx>> {                                // the new vector
        let raw = get!(l_seal(&mut self.raw))?;                                 // clears self.raw (l.h)
        Val::new(self.ctx, raw)                                                 // owned by the context
    }                                                                           // unwritten fixed lanes are INCOMPLETE and stay unpublished
    /// Discard the writer (`l_abort`); the same as dropping it.
    ///
    /// - Owner: takes the writer.
    /// - Errors: none are reported.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let w = ctx.build::<i64>(Build::Fixed(1000), Attr::None)?;
    /// w.abort(); // its memory goes back
    /// # Ok(()) }
    /// ```
    pub fn abort(self) { drop(self); }                                          // consumes self
}                                                                               // write and nulls take &self, so threads can share a fixed one
impl Drop for Writer<'_> {                                                      // abort an unsealed writer
    fn drop(&mut self) {                                                        // seal leaves raw NULL
        if !self.raw.is_null() { let _ = unsafe { l_abort(&mut self.raw) }; }   // SAFETY: only a live writer still has a non-null pointer
    }                                                                           // the partly written lanes are freed
}                                                                               // after seal there is nothing left to abort
/// Where an IPC connection goes.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let all = [Endpoint::Tcp { host: b"127.0.0.1", port: 5010 },
///     Endpoint::Local(5010), Endpoint::UdsPort(5010), Endpoint::Shm(5010)];
/// for endpoint in all { // Shm is for Linux
///     let mut conn = ctx.open(Open::Ipc(Ipc::new(endpoint)))?;
///     assert_eq!(conn.eval("1+1")?.unbox::<i64>()?, 2);
/// }
/// let path = Endpoint::UdsPath(b"/tmp/no-such.sock"); // nobody listens there
/// let error = ctx.open(Open::Ipc(Ipc::new(path))).err().unwrap();
/// assert_eq!(error.status, Status::IO);
/// # Ok(()) }
/// ```
#[derive(Copy, Clone)]                                                          // borrowed addresses
pub enum Endpoint<'a> {                                                         // l_conn_opts.endpoint, address, port
    /// TCP to `host`:`port`.
    Tcp {                                                                       // L_TCP
        /// The host name or address, not NUL-terminated.
        host: &'a [u8],                                                         // l_conn_opts.address
        /// The TCP port.
        port: u16,                                                              // l_conn_opts.port
    },                                                                          // the only endpoint that names another host
    /// Prefer a same-user Unix socket, negotiating shared memory and mapped
    /// replies when supported; loopback TCP if that socket is unavailable,
    /// unreadable or another user's.
    Local(u16),                                                                 // L_LOCAL
    /// Use the port's Unix socket directly.
    UdsPort(u16),                                                               // L_UDS_PORT
    /// Use a Unix-domain socket at the given filesystem path.
    UdsPath(&'a [u8]),                                                          // L_UDS_PATH
    /// Require a same-user Linux socket and a peer with mapped replies
    /// (small or ineligible replies still use the ring). Classic wire is
    /// ARG; other platforms and peers UNSUPPORTED.
    Shm(u16),                                                                   // L_SHM; UNSUPPORTED elsewhere
}                                                                               // a watch is no endpoint here: it opens through WatchOpts
/// Options for an IPC connection ([`Open::Ipc`]); [`Ipc::new`] gives the
/// defaults. Waits are in ms. `connect_ms`: 0 is 10 s, WAIT_FOREVER no
/// bound, > 0 the bound. `io_ms`: 0 sets no reply deadline and a 30 s
/// send stall, WAIT_FOREVER no deadline on either, > 0 bounds both (a
/// send's bound restarts on any progress). NO_WAIT is ARG for both. A
/// reply or send deadline passed closes the connection (TIMEOUT); missing
/// the send deadline of an error reply to a peer's request closes it
/// CLOSED; with `interrupt`, so does a signal in a reply wait.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let options = Ipc { endpoint: Endpoint::Local(5010),
///     credentials: Some((b"me", b"secret")), // the login
///     connect_ms: 2000, io_ms: 5000, // milliseconds
///     wire: Wire::Auto, interrupt: false };
/// let mut conn = ctx.open(Open::Ipc(options))?;
/// assert_eq!(conn.eval("1+1")?.unbox::<i64>()?, 2);
/// # Ok(()) }
/// ```
pub struct Ipc<'a> {                                                            // IPC options; Ipc::new gives the defaults
    /// Where to connect.
    pub endpoint: Endpoint<'a>,                                                 // see Endpoint
    /// Login (user, password); None logs in with none. The user must hold
    /// no colon, and both together at most 254 bytes (else ARG).
    pub credentials: Option<(&'a [u8], &'a [u8])>,                              // borrowed for open
    /// Bound on connect and login, in ms.
    pub connect_ms: i32,                                                        // 0: 10 s
    /// Bound on reply waits and send stalls, in ms.
    pub io_ms: i32,                                                             // 0: no reply bound, 30 s stall
    /// The wire format.
    pub wire: Wire,                                                             // Auto by default
    /// A signal that interrupts a reply poll closes the connection
    /// (CLOSED); one between polls goes unseen; connect and login ignore it.
    pub interrupt: bool,                                                        // L_INTERRUPT
}                                                                               // the caller's byte slices must live until open returns
impl<'a> Ipc<'a> {                                                              // building IPC options
    /// Defaults for `endpoint`: no login, default waits, Auto wire.
    ///
    /// - Owner: borrows the host or path in `endpoint`.
    /// - Errors: none here. [`Ctx::open`] checks the options.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// let options = Ipc { io_ms: 5000, ..Ipc::new(Endpoint::Local(5010)) };
    /// assert!(options.credentials.is_none() && options.connect_ms == 0);
    /// # Ok(()) }
    /// ```
    pub fn new(endpoint: Endpoint<'a>) -> Self {                                // change fields after
        Self { endpoint, credentials: None, connect_ms: 0, io_ms: 0,            // no login, default waits
            wire: Wire::Auto, interrupt: false }                                // signals retry
    }                                                                           // so a caller names only what differs
    fn raw(&self) -> l_conn_opts {                                              // the l_conn_opts this describes
        let (endpoint, address, port) = match self.endpoint {                   // each endpoint's fields
            Endpoint::Tcp { host, port } => (L_TCP, bytes(host), port),         // host and port
            Endpoint::Local(port) => (L_LOCAL, EMPTY_BYTES, port),              // L finds the socket from the port alone
            Endpoint::UdsPort(port) => (L_UDS_PORT, EMPTY_BYTES, port),         // the abstract or /tmp name comes from the port
            Endpoint::UdsPath(path) => (L_UDS_PATH, bytes(path), 0),            // path only
            Endpoint::Shm(port) => (L_SHM, EMPTY_BYTES, port),                  // the mapped channel is found by the server's port
        };                                                                      // fields that an endpoint does not use must be empty (l.h)
        let (user, pass) = self.credentials                                     // the login, if any
            .map_or((EMPTY_BYTES, EMPTY_BYTES), |(u, p)| (bytes(u), bytes(p))); // empty: none
        l_conn_opts {                                                           // every field set
            size: mem::size_of::<l_conn_opts>() as u32, abi: L_ABI_VERSION,     // Include the watch tail in the ABI record size
            endpoint, address, user, pass,                                      // where and who
            connect_ms: self.connect_ms, io_ms: self.io_ms,                     // waits
            wire: self.wire as u32, port,                                       // format and port
            flags: u32::from(self.interrupt) * L_INTERRUPT, reserved: 0,        // Set only the IPC interrupt bit and clear reserved storage
            watch: None, arg: ptr::null_mut(), release: None, fd: 0,            // IPC needs no watch callback or argument
            reserved2: 0,                                                       // must be 0
        }                                                                       // the byte strings are lent: self must outlive the call
    }                                                                           // used by open, and by Host and watches for the defaults
}                                                                               // port 0 or a bad login is L's to refuse, not checked here
/// What [`Ctx::open`] connects to: this process's interpreter or an IPC peer.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// let mut here = ctx.open(Open::Host)?;
/// let mut far = ctx.open(Open::Ipc(Ipc::new(Endpoint::Local(5010))))?;
/// let v = here.eval("til 3")?; // made here
/// let sum = far.call("sum", &[v.as_ref()])?; // added up there
/// assert_eq!(sum.unbox::<i64>()?, 3);
/// # Ok(()) }
/// ```
pub enum Open<'a> {                                                             // the plain opener; WatchOpts is the other
    /// In this process (`L_HOST`): an embedded or plugin context; a client
    /// gets UNSUPPORTED. Its eval and call need L's interpreter thread
    /// (THREAD elsewhere, a peach worker included).
    Host,                                                                       // L_HOST
    /// An L process over IPC.
    Ipc(Ipc<'a>),                                                               // the options
}                                                                               // Ipc::new starts from the defaults, Host has none to set
impl<'a> Open<'a> {                                                             // shortcuts
    /// TCP to `host`:`port` with the default options.
    ///
    /// - Owner: borrows `host`.
    /// - Errors: none here. [`Ctx::open`] connects.
    /// - Thread: any.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
    /// assert_eq!(conn.eval("1+1")?.unbox::<i64>()?, 2);
    /// # Ok(()) }
    /// ```
    pub fn tcp(host: &'a [u8], port: u16) -> Self {                             // Ipc::new defaults
        Self::Ipc(Ipc::new(Endpoint::Tcp { host, port }))                       // L_TCP
    }                                                                           // for a login or limits, build an Ipc
    /// Watch fd: see [`WatchOpts::new`]. open gives a [`Watch`].
    ///
    /// - Owner: takes the descriptor and the closure.
    /// - Errors: none here. [`Ctx::open`] checks the descriptor.
    /// - Thread: any; the closure runs on L's thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// use std::io::{pipe, Read, Write};
    /// use std::sync::atomic::{AtomicUsize, Ordering};
    /// static SEEN: AtomicUsize = AtomicUsize::new(0);
    /// let (mut reader, mut writer) = pipe().unwrap();
    /// let fd = reader.try_clone().unwrap().into(); // L gets this descriptor
    /// let watch = Open::watch(fd, move |_ctx, _host, _fd| {
    ///     let mut bytes = [0; 64];
    ///     SEEN.fetch_add(reader.read(&mut bytes).unwrap(), Ordering::Relaxed);
    ///     Ok(Flow::Keep)
    /// });
    /// let mut watch = ctx.open(watch)?;
    /// writer.write_all(b"abc").unwrap();
    /// assert!(watch.recv(1000)?); // one pass of L's loop
    /// assert_eq!(SEEN.load(Ordering::Relaxed), 3);
    /// # Ok(()) }
    /// ```
    pub fn watch<F: WatchFn>(fd: OwnedFd, f: F) -> WatchOpts {                  // L owns fd once open succeeds
        WatchOpts::new(fd, f)                                                   // Open::watch(fd, f) reads better inside ctx.open(..)
    }                                                                           // when the watch ends, L closes the fd
    fn raw(&self) -> l_conn_opts {                                              // the l_conn_opts this describes
        match self {                                                            // host or IPC
            Self::Host => l_conn_opts {                                         // no Endpoint::Host: Endpoint lists only IPC peers
                endpoint: L_HOST, port: 0, ..Ipc::new(Endpoint::Local(0)).raw() // size and abi kept, every IPC option cleared
            },                                                                  // so a login or a wait cannot slip into a host connection
            Self::Ipc(ipc) => ipc.raw(),                                        // the IPC record
        }                                                                       // l_open reads a single record for all endpoints
    }                                                                           // private: the record borrows self's strings
}                                                                               // tcp and watch are the short forms; the rest needs Ipc
/// What a watch callback wants next.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// let (reader, writer) = std::io::pipe().unwrap();
/// drop(writer); // the end of the stream is readable too
/// let options = WatchOpts::new(reader.into(), |_, _, _| Ok(Flow::Close));
/// let mut watch = ctx.open(options)?;
/// assert!(watch.recv(1000)?); // the closure ran and ended the watch
/// let ended = watch.recv(0).err().unwrap();
/// assert_eq!(ended.status, Status::CLOSED);
/// assert_ne!(Flow::Close, Flow::Keep); // Keep goes on
/// # Ok(()) }
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)]                                    // compared by tests
pub enum Flow {                                                                 // the callback's verdict
    /// Keep watching (L_OK).
    Keep,                                                                       // L_OK
    /// End the watch quietly (L_CLOSED): L unwatches, closes an owned fd and
    /// drops the closure.
    Close,                                                                      // L_CLOSED
}                                                                               // a failure is neither: the closure returns Err
/// A watch callback. Each fire runs on L's interpreter thread with a fresh
/// context and its host connection; both, and every value handle of that
/// context, end when it returns. The fd is lent for I/O only. Keep state
/// in the closure; return `Flow::Close` to end the watch.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// use std::os::fd::RawFd;
/// fn quiet(_: &Ctx, _: &mut Conn<'_>, _: RawFd) -> Result<Flow> {
///     Ok(Flow::Close)
/// }
/// fn accepts<F: WatchFn>(_: F) {} // a function will do as well as a closure
/// accepts(quiet);
/// # Ok(()) }
/// ```
pub trait WatchFn:                                                              // any matching closure
    for<'c> FnMut(&'c Ctx, &mut Conn<'c>, RawFd) -> Result<Flow> + 'static {}   // owns its state: 'static
impl<F> WatchFn for F where                                                     // blanket: every such closure is one
    F: for<'c> FnMut(&'c Ctx, &mut Conn<'c>, RawFd) -> Result<Flow> + 'static,  // the same bound
{}                                                                              // no methods
/// An fd for L's event loop to watch (L_WATCH): L calls the closure each
/// time the fd is readable. [`Ctx::open`] gives a [`Watch`]: a [`Conn`]
/// that evaluates in-process like `Open::Host`, lends the fd through `sock`
/// and runs L's loop with [`Watch::recv`] (embedded only: in the L binary
/// L's own loop fires it). The closure's result decides:
/// `Ok(Flow::Keep)` (or an AGAIN error) keeps the watch; `Ok(Flow::Close)` (or
/// a CLOSED error) ends it quietly; any other error, or a panic (CALLBACK),
/// ends it and L prints the message as `'msg`. Every end (that, dropping
/// the Watch, L's `hclose fd`, stopping the context) unwatches, closes an
/// owned fd and drops the closure exactly once, on L's thread, after any
/// running callback returns. Process exit skips this cleanup. A failed
/// open drops the closure and closes an owned fd at once, unless L already
/// reads it (BUSY): then it stays open for the watch that has it. Open
/// refuses an fd below 3 (ARG), 1010 or above (RANGE), one L already reads
/// (BUSY), a client context (UNSUPPORTED) and other threads (THREAD). End
/// the watch before you close a kept fd: L knows it by its number, and
/// would watch the next descriptor that gets it.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// let (reader, _writer) = std::io::pipe().unwrap();
/// let options = WatchOpts::new(reader.into(), |_, _, _| Ok(Flow::Keep));
/// let mut watch = ctx.open(options)?;
/// assert!(!watch.recv(NO_WAIT)?); // nothing to read yet
/// # Ok(()) }
/// ```
pub struct WatchOpts {                                                          // a watch request
    fd: RawFd,                                                                  // kept beside own, which open_in gives away
    own: Option<OwnedFd>,                                                       // closed here if the open fails
    keep: bool,                                                                 // L_KEEP_FD: L never closes it
    f: Box<dyn WatchFn>,                                                        // the callback, boxed for C
}                                                                               // dropping it unopened frees the closure and an owned fd
impl WatchOpts {                                                                // building a watch
    /// L owns fd once the open succeeds and makes it nonblocking.
    ///
    /// - Owner: takes the descriptor and the closure.
    /// - Errors: none here. [`Ctx::open`] checks the descriptor.
    /// - Thread: any; the closure runs on L's thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// let (reader, _writer) = std::io::pipe().unwrap();
    /// let watch = WatchOpts::new(reader.into(), |ctx, host, _fd| {
    ///     let v = host.eval("1+1")?; // host is L, for this call only
    ///     assert_eq!(ctx.keep(v.as_ref())?.unbox::<i64>()?, 2);
    ///     Ok(Flow::Close)
    /// });
    /// drop(ctx.open(watch)?); // ends the watch and closes the reader
    /// # Ok(()) }
    /// ```
    pub fn new<F: WatchFn>(fd: OwnedFd, f: F) -> Self {                         // closes fd at the end
        Self { fd: fd.as_raw_fd(), own: Some(fd), keep: false, f: Box::new(f) } // fd is ours until open
    }                                                                           // nothing is watched until open
    /// L_KEEP_FD: L adds O_NONBLOCK to fd and watches it, but every end
    /// only unwatches; the fd stays open and someone else's, its flags not
    /// restored.
    ///
    /// - Owner: takes the closure; the descriptor stays yours.
    /// - Errors: none here. [`Ctx::open`] checks the descriptor.
    /// - Thread: any; the closure runs on L's thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// use std::os::fd::{AsFd, AsRawFd, BorrowedFd};
    /// let (reader, _writer) = std::io::pipe().unwrap();
    /// // SAFETY: reader lives until the end, after the watch.
    /// let fd = unsafe { BorrowedFd::borrow_raw(reader.as_raw_fd()) };
    /// let options = WatchOpts::keep_fd(fd, |_, _, _| Ok(Flow::Keep));
    /// drop(ctx.open(options)?); // ends the watch only
    /// assert!(reader.as_fd().try_clone_to_owned().is_ok()); // still open
    /// # Ok(()) }
    /// ```
    pub fn keep_fd<F: WatchFn>(fd: BorrowedFd<'static>, f: F) -> Self {         // never closed by L
        Self { fd: fd.as_raw_fd(), own: None, keep: true, f: Box::new(f) }      // borrowed for good
    }                                                                           // 'static: the fd must outlive the unknown end of the watch
    /// As in C: L takes fd if the open succeeds, a failed one leaves it.
    ///
    /// # Safety
    /// fd is the caller's to give, and nobody else closes it afterwards.
    #[doc(hidden)]                                                              // not for programs in Rust, which have OwnedFd
    pub unsafe fn give_fd<F: WatchFn>(fd: RawFd, f: F) -> Self {                // for the Python package, whose fd is a plain number
        Self { fd, own: None, keep: false, f: Box::new(f) }                     // so a failure has nothing to close
    }                                                                           // no OwnedFd: its drop could close the fd of a live watch
}                                                                               // opening is left to Ctx::open, as for every connection
/// What [`Ctx::open`] takes: an [`Open`] gives a [`Conn`], a [`WatchOpts`]
/// a [`Watch`].
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// fn open<'c, O: Opens>(ctx: &'c Ctx, options: O) -> Result<O::Conn<'c>> {
///     ctx.open(options) // a Conn or a Watch, by the type of the options
/// }
/// assert_eq!(open(&ctx, Open::Host)?.eval("2+2")?.unbox::<i64>()?, 4);
/// # Ok(()) }
/// ```
pub trait Opens: sealed::Opens {                                                // sealed: only Open and WatchOpts
    /// The handle open returns.
    type Conn<'c>;                                                              // Conn or Watch
    #[doc(hidden)]                                                              // the open itself
    fn open_in(self, ctx: &Ctx) -> Result<Self::Conn<'_>>;                      // called by Ctx::open
}                                                                               // Conn<'c> ties the result to the context that opened it
impl sealed::Opens for Open<'_> {}                                              // an opener
impl Opens for Open<'_> {                                                       // host or IPC
    type Conn<'c> = Conn<'c>;                                                   // a plain connection
    fn open_in(self, ctx: &Ctx) -> Result<Conn<'_>> {                           // connects and logs in, within connect_ms
        ctx.open_raw(&self.raw())                                               // the record
    }                                                                           // the context outlives the connection
}                                                                               // options are only read, so a failure leaves nothing to undo
impl sealed::Opens for WatchOpts {}                                             // an opener
impl Opens for WatchOpts {                                                      // an fd watch
    type Conn<'c> = Watch<'c>;                                                  // a watch handle
    fn open_in(self, ctx: &Ctx) -> Result<Watch<'_>> {                          // l_open with L_WATCH
        let arg = Box::into_raw(Box::new(self.f));                              // thin pointer for C
        let opts = l_conn_opts {                                                // a host conn that lends an fd
            endpoint: L_WATCH,                                                  // marks the record as a watch, not a query connection
            flags: u32::from(self.keep) * L_KEEP_FD,                            // borrowed fd: L leaves it open
            watch: Some(fire), arg: arg.cast(), release: Some(release),         // the trampolines and the closure
            fd: self.fd, ..Open::Host.raw()                                     // Start from host defaults with the watched descriptor
        };                                                                      // the fields that a watch does not use are zero (l.h)
        match ctx.open_raw(&opts) {                                             // L takes fd and closure only if this succeeds
            Ok(conn) => {                                                       // success: the watch is live
                _ = self.own.map(IntoRawFd::into_raw_fd);                       // hand L the fd without running OwnedFd's drop
                Ok(Watch(conn))                                                 // dropping it stops the watch
            }                                                                   // from here release frees the closure
            Err(e) => {                                                         // nothing was taken
                if e.status == Status::BUSY {                                   // another watch in L reads this descriptor
                    _ = self.own.map(IntoRawFd::into_raw_fd);                   // closing it here would cut that watch off
                }                                                               // any other refusal closes it with self.own
                drop(unsafe { Box::from_raw(arg) });                            // SAFETY: a failed open kept nothing (l.h)
                Err(e)                                                          // the open's error
            }                                                                   // nothing of this watch is left in the process
        }                                                                       // on both paths the closure and the fd have one owner
    }                                                                           // a refused open closes the fd with self.own, except a busy one
}                                                                               // with success the closure is freed by release alone
/// An open watch: a [`Conn`] (eval, call, sock) whose recv runs L's loop.
/// Drop closes it (l_close).
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// let (reader, _writer) = std::io::pipe().unwrap();
/// let options = Open::watch(reader.into(), |_, _, _| Ok(Flow::Keep));
/// let mut watch: Watch = ctx.open(options)?;
/// assert_eq!(watch.eval("6*7")?.unbox::<i64>()?, 42); // it is a Conn too
/// assert!(watch.sock().is_ok()); // the reader
/// # Ok(()) }
/// ```
pub struct Watch<'ctx>(Conn<'ctx>);                                             // the host connection that lends the fd
impl<'ctx> std::ops::Deref for Watch<'ctx> {                                    // use it as a Conn
    type Target = Conn<'ctx>;                                                   // eval, call, sock
    fn deref(&self) -> &Conn<'ctx> { &self.0 }                                  // the inner Conn
}                                                                               // shared access: enough for sock
impl<'ctx> std::ops::DerefMut for Watch<'ctx> {                                 // mutable Conn calls
    fn deref_mut(&mut self) -> &mut Conn<'ctx> { &mut self.0 }                  // the inner Conn
}                                                                               // but recv is Watch's own: it pumps and gives a bool
impl Watch<'_> {                                                                // the pump and detach
    /// l_recv on a watch, the embedded pump: L's fd loop (every watch and
    /// handle, no timers) for up to ms; 0 and WAIT_FOREVER repeat passes
    /// until something is ready. true if any descriptor was ready (maybe
    /// another watch or a handle), false once ms is over or a poll found
    /// nothing. A signal does not end the wait: to stop on one, set a flag
    /// in its handler and wait with a limit. Other errors
    /// pass through: BUSY inside a watch callback, UNSUPPORTED in the L
    /// binary (its own loop runs) and while another call of the context
    /// runs, CLOSED once the watch has ended.
    ///
    /// - Owner: nothing to release.
    /// - Errors: BUSY, UNSUPPORTED and CLOSED, as above, and ARG for a negative
    ///   `ms` other than WAIT_FOREVER and NO_WAIT.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// use std::io::Write;
    /// let (reader, mut writer) = std::io::pipe().unwrap();
    /// let options = Open::watch(reader.into(), |_, _, _| Ok(Flow::Close));
    /// let mut watch = ctx.open(options)?;
    /// assert!(!watch.recv(NO_WAIT)?); // nothing was ready
    /// writer.write_all(b"x").unwrap();
    /// assert!(watch.recv(WAIT_FOREVER)?); // the closure has run
    /// # Ok(()) }
    /// ```
    pub fn recv(&mut self, ms: i32) -> Result<bool> {                           // true: something fired
        let (mut out, mut left) = (0, ms);                                      // l.h: *out is 0; left: of ms
        let begun = Instant::now();                                             // ms counts from here, over all passes
        loop {                                                                  // a signal cuts a pass short
            match status(|err| unsafe { l_recv(self.raw(), left, &mut out,      // SAFETY: a live handle and a writable output
                err) }) {                                                       // one wait
                Ok(()) => return Ok(true),                                      // something fired
                Err(e) if e.status == Status::TIMEOUT => return Ok(false),      // the deadline
                Err(e) if e.status == Status::AGAIN => {                        // an empty poll, or a signal
                    if ms > 0 { left = (ms as u128).saturating_sub(             // what is left of ms,
                        begun.elapsed().as_millis()) as i32; }                  //   however often signals come
                    if ms == NO_WAIT || (ms > 0 && left == 0) {                 // a poll is one pass; or all of ms is over:
                        return Ok(false)                                        //   never a wait of 0, which has no end
                    }                                                           // 0 and WAIT_FOREVER: again
                }                                                               // else the rest of ms
                Err(e) => return Err(e),                                        // BUSY, UNSUPPORTED, CLOSED, ...
            }                                                                   // idle is an answer here, not an error
        }                                                                       // every way out is above
    }                                                                           // inside a plugin L pumps by itself: UNSUPPORTED
    /// Give the handle up without closing it: the watch lives on, L's, until
    /// it ends. A plugin's watch outlives the plugin call this way.
    ///
    /// - Owner: gives the watch to L. The context frees the handle.
    /// - Errors: none.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// let (reader, _writer) = std::io::pipe().unwrap();
    /// let options = Open::watch(reader.into(), |_, _, _| Ok(Flow::Keep));
    /// ctx.open(options)?.detach(); // L goes on watching
    /// ctx.stop(); // which ends it
    /// # Ok(()) }
    /// ```
    pub fn detach(self) { mem::forget(self); }                                  // no l_close
}                                                                               // dropping a Watch closes it through the Conn inside
// L's watch trampoline: arg is the Box<dyn WatchFn> that open_in leaked.
unsafe extern "C" fn fire(ctx: *mut l_ctx, host: *mut l_conn, fd: c_int,        // the lent context and host conn
    arg: *mut c_void, err: *mut l_err) -> l_status {                            // our closure and the error out
    let result = callback(|| {                                                  // L's loop is C: a panic stops here
        let f = unsafe { &mut *arg.cast::<Box<dyn WatchFn>>() };                // SAFETY: open_in's Box; L never re-enters a busy watch
        let ctx = Ctx::from_handle(ctx, false)?;                                // the fire's: L disposes it
        let raw = NonNull::new(host).ok_or_else(|| Error::new(Status::ENGINE,   // NULL host: provider fault
            "missing connection"))?;                                            // L lends one with every fire; NULL is its fault
        let mut host = mem::ManuallyDrop::new(Conn { ctx: &ctx, raw });         // L owns the fire's host connection: never l_close it
        f(&ctx, &mut host, fd)                                                  // the closure's verdict
    });                                                                         // f may be called again unless it ends the watch
    match result {                                                              // verdict into a status
        Ok(Flow::Close) => unsafe {                                             // SAFETY: err is C's own pointer; CLOSED ends the watch quietly
            callback_status(Err(Error::new(L_CLOSED, "")), err)                 // quiet teardown
        },                                                                      // CLOSED needs no text: L ends the watch in silence
        result => unsafe { callback_status(result.map(drop), err) },            // SAFETY: as above; Keep is L_OK, an Err its own status
    }                                                                           // Close, Keep and errors have three different ends
}                                                                               // L reads the status: keep, close or report
// Once, on L's thread, after the last fire: drop the closure.
unsafe extern "C" fn release(arg: *mut c_void) {                                // L_WATCH's release
    let f = unsafe { Box::from_raw(arg.cast::<Box<dyn WatchFn>>()) };           // SAFETY: take back the leaked Box, exactly once
    let _ = callback(|| { drop(f); Ok(()) });                                   // no unwind into C
}                                                                               // the fd is L's to close, or the caller's under KEEP_FD
/// What [`Conn::call`] applies: a global's name, or a function value of
/// this context (host and watch connections; UNSUPPORTED over IPC).
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// let v = host.eval("1 2 3")?;
/// let square = host.eval("{x*x}")?; // a function is a value
/// let sum = host.call(Target::Name(b"sum"), &[v.as_ref()])?; // or "sum"
/// let squares = host.call(Target::Handle(square.as_ref()), &[v.as_ref()])?;
/// assert_eq!(sum.unbox::<i64>()?, 6);
/// assert_eq!(squares.span::<i64>()?, [1, 4, 9]);
/// # Ok(()) }
/// ```
pub enum Target<'a> {                                                           // l_target
    /// A global function's name.
    Name(&'a [u8]),                                                             // l_target.text
    /// A function value of this context.
    Handle(ValRef<'a>),                                                         // l_target.fn
}                                                                               // a handle works only on a host or a watch connection
impl<'a> From<&'a str> for Target<'a> {                                         // conn.call("f", ..)
    fn from(name: &'a str) -> Self { Self::Name(name.as_bytes()) }              // looked up by L at each call
}                                                                               // a handle has no such shortcut: Target::Handle(f.as_ref())
/// A connection, from [`Ctx::open`]: where eval, call, send and recv go.
/// Values it returns belong to the context and outlive the connection;
/// dropping it closes it (`l_close`). Owner thread only.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Client)?;
/// let mut conn: Conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
/// let v = conn.eval("til 5")?; // runs on the server
/// conn.close();
/// assert_eq!(v.info()?.len, 5); // the answer stays
/// # Ok(()) }
/// ```
pub struct Conn<'ctx> {                                                         // the safe l_conn
    ctx: &'ctx Ctx,                                                             // results are created in it
    raw: NonNull<l_conn>,                                                       // one connection of that context, closed on drop
}                                                                               // eval, call and recv take &mut self: one request at a time
impl Ctx {                                                                      // connections and parallel work
    /// Connect ([`Open`]) or watch an fd ([`WatchOpts`]). UNSUPPORTED for a
    /// host connection from a client, an endpoint this platform lacks, or
    /// an IPC connection from a plugin inside the L executable, whose text
    /// is `connections from a plugin need libl`.
    ///
    /// - Owner: the connection or watch is yours; dropping it closes it.
    /// - Errors: IO if nobody listens, TIMEOUT after `connect_ms`, REMOTE for a
    ///   refused login, ARG for options that don't fit, UNSUPPORTED as above. A
    ///   watch: see [`WatchOpts`].
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// # let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
    /// let mut second = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
    /// assert_eq!(second.eval("1+1")?.unbox::<i64>()?, 2);
    /// # Ok(()) }
    /// ```
    pub fn open<O: Opens>(&self, options: O) -> Result<O::Conn<'_>> {           // a Conn or a Watch
        options.open_in(self)                                                   // per opener
    }                                                                           // options are consumed, whether or not it opens
    /// Open from a raw record. Its byte ranges must be readable for the
    /// call, and a watch keeps its callbacks and `arg` until it ends: the
    /// provider cannot check those lifetimes.
    #[doc(hidden)]                                                              // bindings build the C record themselves
    pub fn open_raw(&self, opts: &l_conn_opts) -> Result<Conn<'_>> {            // l_open as given
        let raw = get!(l_open(self.raw.as_ptr(), opts))?;                       // connected and logged in, if it succeeds
        let raw = NonNull::new(raw).ok_or_else(|| Error::new(Status::ENGINE,    // NULL: provider fault
            "missing connection"))?;                                            // l_open gave L_OK and a NULL handle
        Ok(Conn { ctx: self, raw })                                             // closed on drop
    }                                                                           // the connection cannot outlive its context
    /// Run `work` over `0..len` in ranges of up to `grain` (`l_pfor`);
    /// returns once every range has finished. The ranges run in parallel
    /// only on L's interpreter thread, in a client context there too. A call
    /// on another thread, and any through `libl`, runs them one after
    /// another on that thread. A grain of 0 is ARG. `work` may read
    /// through `ValRef` and write a fixed `&Writer`, but makes no
    /// owner-only call (a `&Ctx` is not `Sync`). The first error (or panic,
    /// CALLBACK) stops new ranges and is returned.
    ///
    /// - Owner: nothing to release.
    /// - Errors: those of `work`, CALLBACK for a panic, ARG for a grain of 0.
    /// - Thread: owner; `work` may run on several at once, as above.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// use std::sync::atomic::{AtomicUsize, Ordering};
    /// let sum = AtomicUsize::new(0);
    /// ctx.pfor(1000, 100, |piece| { // ten pieces
    ///     sum.fetch_add(piece.sum(), Ordering::Relaxed);
    ///     Ok(())
    /// })?;
    /// assert_eq!(sum.into_inner(), 499_500);
    /// # Ok(()) }
    /// ```
    pub fn pfor<F>(&self, len: usize, grain: usize, work: F) -> Result<()>      // grain positive
    where                                                                       // work is shared across pool threads
        F: Fn(Range<usize>) -> Result<()> + Sync,                               // so Fn + Sync
    {                                                                           // the body
        unsafe extern "C" fn run<F: Fn(Range<usize>) -> Result<()> + Sync>(     // C trampoline
            begin: usize, end: usize, user: *mut c_void, err: *mut l_err,       // one range, our closure
        ) -> l_status {                                                         // per range
            let work = unsafe { &*user.cast::<F>() };                           // SAFETY: a shared Sync closure that lives through the join
            let result = callback(|| work(begin..end));                         // a panic on a worker must not kill the pool
            unsafe { callback_status(result, err) }                             // SAFETY: err is C's own pointer: NULL or writable
        }                                                                       // the first error stops new grains
        status(|err| unsafe { l_pfor(self.raw.as_ptr(), len, grain,             // SAFETY: l_pfor joins before work expires
            Some(run::<F>), ptr::from_ref(&work).cast_mut().cast(), err) })     // the trampoline and work
    }                                                                           // on return no thread still uses work
}                                                                               // both borrow the context, so stop has to wait for them
impl<'ctx> Conn<'ctx> {                                                         // queries
    /// Close the connection (`l_close`); the same as dropping it. The
    /// status is discarded: a watch in its own callback refuses (BUSY).
    ///
    /// - Owner: takes the connection. Its values stay.
    /// - Errors: none are reported, as above.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// # let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
    /// let v = conn.eval("42")?;
    /// conn.close();
    /// assert_eq!(v.unbox::<i64>()?, 42);
    /// # Ok(()) }
    /// ```
    pub fn close(self) { drop(self); }                                          // values it returned stay valid
    #[doc(hidden)]                                                              // what eval, call and recv take in C
    pub fn raw(&self) -> *mut l_conn { self.raw.as_ptr() }                      // self closes it; do not pass it to l_close
    /// Evaluate source text (`l_eval`). An L error is ENGINE in-process
    /// (LIMIT for 'limit) and REMOTE over IPC; a reply timeout closes the
    /// connection (TIMEOUT).
    ///
    /// - Owner: the value is yours.
    /// - Errors: ENGINE, LIMIT, REMOTE and TIMEOUT, as above, ARG for a NUL in
    ///   the source, CLOSED or IO for a lost connection.
    /// - Thread: owner. For `Open::Host` that must be L's own thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// assert_eq!(host.eval("sum til 5")?.unbox::<i64>()?, 10);
    /// let error = host.eval("'oops").err().unwrap();
    /// assert_eq!(error.message, b"oops");
    /// # Ok(()) }
    /// ```
    pub fn eval(&mut self, source: impl AsRef<[u8]>) -> Result<Val<'ctx>> {     // the result, the context's
        make!(self.ctx => l_eval(bytes(source.as_ref())))                       // source borrowed for the call
    }                                                                           // an error in the source text is a REMOTE or ENGINE status
    /// Apply a target to `args` and wait for the result (`l_call`). A
    /// function value needs a host or watch connection (UNSUPPORTED over
    /// IPC); more than 8 arguments is RANGE; errors as [`eval`](Conn::eval).
    ///
    /// - Owner: the result is yours, the arguments stay yours.
    /// - Errors: UNSUPPORTED and RANGE, as above, ARG for a name such as `+`,
    ///   TYPE for a target that can't be applied and, over IPC, for an
    ///   argument that is or holds a function, and those of `eval`.
    /// - Thread: owner. For `Open::Host` that must be L's own thread.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
    /// # let mut host = ctx.open(Open::Host)?;
    /// let (a, b) = (ctx.atom(17i64)?, ctx.atom(5i64)?);
    /// let rest = host.call("mod", &[a.as_ref(), b.as_ref()])?;
    /// assert_eq!(rest.unbox::<i64>()?, 2);
    /// # Ok(()) }
    /// ```
    pub fn call<'a>(&mut self, target: impl Into<Target<'a>>,                   // a name or a function value
        args: &[ValRef<'_>]) -> Result<Val<'ctx>> {                             // arguments stay yours
        let target = match target.into() {                                      // the raw target
            Target::Name(name) => l_target { text: bytes(name), r#fn: 0 },      // L finds the function, also over IPC
            Target::Handle(function) => l_target {                              // by value
                text: bytes(b""), r#fn: self.ctx.require(function)?,            // another context's function cannot run here
            },                                                                  // text is empty, so L takes the handle
        };                                                                      // exactly one of the two fields is set (l.h)
        self.ctx.with_handles(args, |args| make!(self.ctx => l_call(            // checked arguments
            target, args.as_ptr(), args.len())))                                // up to 8 handles sit on the stack
    }                                                                           // waits for the result
    /// Send an async call by name (`l_send`); returns once written. IPC
    /// only: UNSUPPORTED on a host or watch connection. Checks and
    /// serialization failures leave the connection open; a failed send on
    /// the socket closes it.
    ///
    /// - Owner: the arguments stay yours.
    /// - Errors: UNSUPPORTED as above, ARG for a bad name, RANGE for more than
    ///   8 arguments, TYPE for an argument that is or holds a function,
    ///   TIMEOUT, IO or CLOSED for a failed write.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// # let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
    /// let (name, n) = (ctx.atom(Sym::new(b"sent"))?, ctx.atom(42i64)?);
    /// conn.send("set", &[name.as_ref(), n.as_ref()])?; // no reply
    /// assert_eq!(conn.eval("sent")?.unbox::<i64>()?, 42); // arrived before
    /// # Ok(()) }
    /// ```
    pub fn send(&mut self, name: impl AsRef<[u8]>, args: &[ValRef<'_>]) ->      // a function name and arguments
        Result<()> {                                                            // no reply
        self.ctx.with_handles(args, |args| {                                    // checked arguments
            status(|err| unsafe { l_send(self.raw.as_ptr(),                     // SAFETY: checked handles and live input slices
                bytes(name.as_ref()), args.as_ptr(), args.len(), err) })        // name and arguments, borrowed
        })                                                                      // written to the socket, not yet run
    }                                                                           // an error on the far side is never reported
    /// Receive one async message (`l_recv`); IPC only (UNSUPPORTED on a
    /// host connection; a watch pumps with [`Watch::recv`]: called on a
    /// watch that was passed as a `Conn`, this runs the pump once and then
    /// is an error, for no message can come of it). ms: 0 and
    /// WAIT_FOREVER wait forever; NO_WAIT polls (AGAIN until a whole
    /// message is ready); > 0 is a deadline (TIMEOUT); other negatives
    /// are ARG. A signal returns AGAIN. A timeout, a poll and a signal
    /// all keep the connection and any partial message. Even a poll may
    /// wait to refuse a peer's request; missing that send deadline closes
    /// the connection (CLOSED).
    ///
    /// - Owner: the message is yours.
    /// - Errors: AGAIN, TIMEOUT, ARG, UNSUPPORTED and CLOSED, as above, IO for
    ///   a lost connection, LIMIT for a message that is too large.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// # let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
    /// let seven = ctx.atom(7i64)?;
    /// conn.send("sdk_echo", &[seven.as_ref()])?; // the server sends it back
    /// assert_eq!(conn.recv(5000)?.unbox::<i64>()?, 7);
    /// # Ok(()) }
    /// ```
    pub fn recv(&mut self, ms: i32) -> Result<Val<'ctx>> {                      // one async message
        make!(self.ctx => l_recv(ms))                                           // the message, the context's
    }                                                                           // AGAIN or TIMEOUT when none came within ms
    /// Lend the connection's descriptor for readiness only (`l_sock`): an
    /// IPC connection's socket, which closes with it (CLOSED once it has),
    /// or a watch's fd (CLOSED once the watch has ended). UNSUPPORTED on
    /// a host connection.
    ///
    /// Warning: a watch can end while this borrow lives (another watch's
    /// pump, or L's `hclose` run through another connection), and its fd
    /// closes then; the `BorrowedFd` loses its lifetime guarantee.
    ///
    /// - Owner: the descriptor is lent: don't read, write or close it.
    /// - Errors: CLOSED and UNSUPPORTED, as above.
    /// - Thread: owner.
    /// - Since: ABI 5.
    ///
    /// ```no_run
    /// # use l::*; fn main() -> l::Result<()> {
    /// # let ctx = Ctx::start(Start::Client)?;
    /// # let mut conn = ctx.open(Open::tcp(b"127.0.0.1", 5010))?;
    /// use std::os::fd::AsRawFd;
    /// assert!(conn.sock()?.as_raw_fd() > 2); // for poll, epoll or kqueue
    /// # Ok(()) }
    /// ```
    pub fn sock(&self) -> Result<std::os::fd::BorrowedFd<'_>> {                 // valid while self lives, but for a watch's end
        let fd: c_int = get!(l_sock(self.raw.as_ptr()))?;                       // for poll or epoll in the caller's own loop
        if fd < 0 {                                                             // a provider fault
            return Err(Error::new(Status::ENGINE,                               // refused
                "invalid connection descriptor"));                              // l_sock gave L_OK and a negative fd
        }                                                                       // -1 would break BorrowedFd's niche
        Ok(unsafe { BorrowedFd::borrow_raw(fd) })                               // a watch may close fd during this borrow: see the warning above
    }                                                                           // wait on it only; reading it steals L's bytes
}                                                                               // a value it returned does not borrow it
impl Drop for Conn<'_> {                                                        // the server sees the end of the stream
    fn drop(&mut self) { let _ = unsafe { l_close(self.raw.as_ptr()) }; }       // SAFETY: close our connection once on its owner
}                                                                               // the results it gave stay valid until the context stops
/// A plugin handler for [`plugin!`]: the call's context and its borrowed
/// arguments in, a value of that context out.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// fn count<'c>(ctx: &'c Ctx, args: &[ValRef<'c>]) -> Result<Val<'c>> {
///     ctx.atom(args.len() as i64)
/// }
/// let handler: Plugin = count; // what plugin! exports
/// let v = host.eval("1 2")?;
/// assert_eq!(handler(&ctx, &[v.as_ref()])?.unbox::<i64>()?, 1);
/// # Ok(()) }
/// ```
pub type Plugin = for<'ctx> fn(&'ctx Ctx, &[ValRef<'ctx>]) -> Result<Val<'ctx>>;// the safe signature
/// # Safety
/// Call on the owner of a live callback context. `args` must hold `len`
/// initialized handles of that context (NULL when empty), unchanged for
/// the call; `out` and `err` writable or NULL, disjoint from the inputs.
#[doc(hidden)]                                                                  // called by plugin!'s export
pub unsafe fn invoke(plugin: Plugin, ctx: *mut l_ctx, args: *const l_val,       // the handler and C's inputs
    len: usize, out: *mut l_val, err: *mut l_err) -> l_status {                 // argument count and outputs
    let result = callback(|| {                                                  // a panicking handler is an L error, not a crash
        if out.is_null() {                                                      // nowhere to put the result
            return Err(Error::new(Status::ARG, "missing plugin output"));       // the loader passed out == NULL
        }                                                                       // checked before the handler has side effects
        let ctx = Ctx::from_handle(ctx, false)?;                                // lent: L stops it
        let args = unsafe { borrowed_slice(args, len) }?;                       // SAFETY: invoke's contract: args is len handles, or empty
        let args = args.iter().map(|&raw| {                                     // each handle
            if raw == 0 {                                                       // never a value
                return Err(Error::new(Status::ARG, "invalid plugin argument")); // handle 0 is never a value (l.h)
            }                                                                   // checked for every argument
            Ok(ValRef { ctx: ctx.raw, raw, borrow: PhantomData })               // L keeps ownership, so no l_drop
        }).collect::<Result<Vec<_>>>()?;                                        // all or nothing
        let val = plugin(&ctx, &args)?;                                         // the handler
        ctx.require(val.as_ref())?;                                             // its result must be this context's
        unsafe { out.write(val.into_raw()) };                                   // SAFETY: out is non-NULL, and writable by the loader's contract
        Ok(())                                                                  // L_OK
    });                                                                         // val and the argument list are gone
    unsafe { callback_status(result, err) }                                     // SAFETY: err is the loader's pointer: NULL or writable
}                                                                               // out is set only with L_OK
/// Define `l_abi`, the witness L calls first when it loads a plugin: it
/// returns the ABI this crate was built for. L refuses a plugin made for an
/// earlier ABI with `ffi:abi-version` and one made for a later ABI with
/// `upgrade`. Once per plugin crate, at its root.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// l::abi!(); // once, at the root of the plugin's crate
/// assert_eq!(l_abi(), 5);
/// # Ok(()) }
/// ```
#[macro_export]                                                                 // $crate paths: usable from any crate
macro_rules! abi {                                                              // `l::abi!();` at a plugin's root
    () => {                                                                     // no arguments
        #[unsafe(no_mangle)]                                                    // the host finds l_abi by name
        pub extern "C" fn l_abi() -> std::ffi::c_int {                          // the witness the host checks first
            std::hint::black_box($crate::sys::l_start as *const ());            // force the linker to resolve l_start
            $crate::sys::L_ABI_VERSION as std::ffi::c_int                       // the ABI compiled in
        }                                                                       // another ABI number makes 2: refuse the library
    };                                                                          // one per library, however many entries it has
}                                                                               // without it L refuses the library at 2:
/// Export `handler`, a [`Plugin`], as the C entry point `l_plugin_<name>`,
/// which L binds with `` `:lib 2:(`name;argc) ``. The wrapper checks the
/// arguments, turns a panic into CALLBACK and hands the result to L. It
/// defines a function called `name` in the calling module, so the handler
/// needs another name. Call [`abi!`] once in the same crate.
///
/// L passes at most 8 arguments. They are lent for the call: return one
/// with [`Ctx::keep`]. With a positive `argc` L decompresses an argument
/// before the call; with a negative one a compressed vector arrives as it
/// is, and [`ValRef::read`] decodes it. An `Err`'s message becomes the L
/// error, `'message`; an empty one gives `sdk: callback failed`.
///
/// - Since: ABI 5.
///
/// ```no_run
/// # use l::*; fn main() -> l::Result<()> {
/// # let ctx = Ctx::start(Start::Embed(Embed::default()))?;
/// # let mut host = ctx.open(Open::Host)?;
/// fn double<'c>(ctx: &'c Ctx, args: &[ValRef<'c>]) -> Result<Val<'c>> {
///     ctx.atom(2 * args[0].unbox::<i64>()?) // the result goes to L
/// }
/// l::plugin!(twice, double); // exports l_plugin_twice
/// // in L: twice:`:./libplugin 2:(`twice;1), and twice 21 is 42
/// # let (n, mut out) = (ctx.atom(21i64)?, 0);
/// # let args = [ctx.require(n.as_ref())?];
/// # let status = unsafe { // as L calls it
/// #     twice(ctx.raw(), args.as_ptr(), 1, &mut out, std::ptr::null_mut())
/// # };
/// # assert_eq!((status, out != 0), (sys::L_OK, true));
/// # Ok(()) }
/// ```
#[macro_export]                                                                 // $crate paths: usable from any crate
macro_rules! plugin {                                                           // `l::plugin!(name, handler);` per entry
    ($name:ident, $handler:path) => {                                           // the L-side name and a Plugin fn
        #[unsafe(export_name = concat!("l_plugin_", stringify!($name)))]        // the symbol 2: binds
        unsafe extern "C" fn $name(                                             // the C entry point
            ctx: *mut $crate::sys::l_ctx,                                       // the call's context
            args: *const $crate::sys::l_val, len: usize,                        // Borrow len argument handles for the call
            out: *mut $crate::sys::l_val, err: *mut $crate::sys::l_err,         // Return the owned value or the failure detail
        ) -> $crate::sys::l_status {                                            // L_OK or the failure
            unsafe { $crate::invoke($handler, ctx, args, len, out, err) }       // SAFETY: L, the loader, keeps invoke's contract; invoke checks handles and the result
        }                                                                       // no panic leaves this function: invoke catches it
    };                                                                          // exported under this name; in Rust it is called $name
}                                                                               // the handler itself stays an ordinary Rust function
