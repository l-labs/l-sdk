#ifndef L_SDK_H                                                                 // Include guard: l.h is read once per translation unit
#define L_SDK_H                                                                 // Marks l.h as included; the guard closes at the file's end
// L SDK for C. Link libl for IPC or libembedl to run L here.
// In a plugin use L_ABI() once and L_PLUGIN(name) for each entry.
// A context owns handles. Its owner is the thread that called l_start
// or the one running a plugin or watch callback. A lane is one element.
// A grain counts lanes in a writer or elements in an l_pfor range.
// L computes in its own floating-point mode and gives the caller's back as it
// was on entry, so fetestexcept can't show an overflow inside L. Callbacks,
// plugin functions and releases must return. One that leaves by longjmp or a C++
// exception keeps the context busy for good: l_stop gives L_BUSY from then on.
#include <stddef.h>                                                             // size_t (lane counts, offsets, byte lengths) and NULL
#include <stdint.h>                                                             // Fixed-width types keep record layouts equal on every compiler
#if defined(__GNUC__) || defined(__clang__)                                     // GCC and clang: their attributes work in every language mode
#define L_EXPORT __attribute__((visibility("default")))                         // Exports SDK calls and plugin entries from a shared library
#define L_ALIGN(n) __attribute__((aligned(n)))                                  // On l_meta's first field: the whole record is 16-byte aligned
#else                                                                           // Other compilers: no export attribute; find an alignment form
#define L_EXPORT                                                                // Symbols keep the platform's default visibility
#if defined(__cplusplus) && __cplusplus >= 201103L                              // C++11 or later: use the standard alignas
#define L_ALIGN(n) alignas(n)                                                   // alignas on l_meta's first field aligns the whole record
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L                  // C11 or later: use the standard _Alignas
#define L_ALIGN(n) _Alignas(n)                                                  // _Alignas on that field: the same effect in C11
#elif defined(_MSC_VER)                                                         // MSVC without C11: use Microsoft's alignment attribute
#define L_ALIGN(n) __declspec(align(n))                                         // MSVC's spelling; the record takes the field's alignment
#else                                                                           // No known way to align a field on this compiler
#error "l.h needs alignas, _Alignas, GCC, clang or MSVC for l_meta"             // Stops the build rather than lay l_meta out misaligned
#endif                                                                          // End of the alignment choice for other compilers
#endif                                                                          // End of the compiler choice for L_EXPORT and L_ALIGN
#ifdef __cplusplus                                                              // Compiled as C++: every SDK call below gets C linkage
extern "C" {                                                                    // C linkage, so C++ code links to the C symbols; closes later
#endif                                                                          // C needs no wrapper: the declarations below are plain C
// ---- ABI, handles and statuses ----
enum { L_ABI_VERSION = 5, L_ERR_CAP = 256 };                                    // abi value for l_opts and l_conn_opts; l_err message capacity
typedef struct l_ctx l_ctx;                                                     // From l_start, ended by l_stop; L ends callback contexts
typedef struct l_conn l_conn;                                                   // From l_open; l_close or l_stop frees it; a callback's is lent
typedef struct l_writer l_writer;                                               // From l_build; ends at l_seal, l_abort or l_stop
typedef uint64_t l_val;                                                         // Value handle: drop owned ones in their context; 0 = none
typedef int32_t l_status;                                                       // Result: 0 (L_OK) is success; nonzero names the failure
// With L_COPY try l_read. A refused transfer may still allow a borrow.
// Retry L_AGAIN after an idle poll or a signal during recv.
// L_BUSY leaves state intact for an active interpreter, a watched fd or
// a call forbidden inside a callback. L_LIMIT covers size or count limits,
// SDK allocation failure and L's 'limit. L's 'wsfull gives L_ENGINE.
// L_CALLBACK covers failures without a status. l_fill and l_pfor pass
// callback codes through.
enum {                                                                          // The codes; log any, unknown ones too, with l_status_name
    L_OK = 0, L_ARG = 1, L_TYPE = 2, L_RANGE = 3, L_MISSING = 4,                // ok; bad argument; wrong type; out of bounds; no such column
    L_UNSUPPORTED = 5, L_COPY = 6, L_AGAIN = 7, L_TIMEOUT = 8,                  // unavailable here; can't lend (use l_read); not ready; timeout
    L_CLOSED = 9, L_THREAD = 10, L_BUSY = 11, L_IO = 12,                        // closed; wrong thread; busy (above); I/O or framing error
    L_REMOTE = 13, L_ENGINE = 14, L_LIMIT = 15, L_CALLBACK = 16,                // peer error or refused login; local L error; limit; callback
    L_OVERLAP = 17, L_INCOMPLETE = 18                                           // grain already written; seal failed: unwritten grains remain
};                                                                              // Newer libraries may add codes: treat unknown ones as failures
typedef struct { const uint8_t *data; size_t len; } l_bytes;                    // Counted bytes, no terminator; text inputs must hold no NUL
typedef struct { size_t len; uint8_t message[L_ERR_CAP]; } l_err;               // Error text: use len bytes (<= 256); never rely on a NUL
// Use 64-bit Unix layouts. Unless stated, inputs need only live through
// the call. Empty arrays may be NULL. Success sets all outputs. Drop each
// owned value with l_drop in its context. Owner-only calls on other threads
// give L_THREAD unless an earlier argument check fails.
// err is optional. Success clears err->len. Failure writes 0..L_ERR_CAP
// bytes without a terminator. Use fwrite for embedded NULs in callback text.
// Failure preserves outputs except l_read scratch, l_seal's writer, l_fill's
// value after the callback and an embedded watch pump's cleared *out.
// l_read writes only whole, valid symbol records.

// Get the name of a status, such as "L_TYPE". Never free it. Any thread.
static inline const char *l_status_name(l_status s) {                           // Return a static status name without a context or allocation
    static const char *const names[] = {                                        // Names in code order; static strings, never free them
        "L_OK", "L_ARG", "L_TYPE", "L_RANGE", "L_MISSING", "L_UNSUPPORTED",     // Codes 0-5: success, input errors, unsupported
        "L_COPY", "L_AGAIN", "L_TIMEOUT", "L_CLOSED", "L_THREAD", "L_BUSY",     // Codes 6-11: copy, retry, timeout, closed, thread, busy
        "L_IO", "L_REMOTE", "L_ENGINE", "L_LIMIT", "L_CALLBACK", "L_OVERLAP",   // Codes 12-17: I/O, peer, engine, limit, callback, overlap
        "L_INCOMPLETE" };                                                       // The last entry names status 18
    return s >= L_OK && s <= L_INCOMPLETE ? names[s] : "L_UNKNOWN"; }           // Unknown codes, including negative ones, always have a name
#define L_ERR_ARG(e) (int)(e).len, (const char *)(e).message                    // printf("%.*s", L_ERR_ARG(e)); stops at a NUL; e read twice
// ---- Contexts: l_start options ----
typedef uint32_t l_mode;                                                        // Selects whether l_start boots an interpreter
enum { L_CLIENT = 0, L_EMBED = 1 };                                             // CLIENT: IPC and local values; EMBED: also runs L in-process
// L_READ_ONLY refuses remote IPC writes like -b. L_SIGNALS replaces the
// process SIGINT and SIGALRM handlers to stop a query or raise a \T timeout.
// Without it \T N is an error for N above 0. Such a limit holds for requests of
// clients, not for l_eval or l_call, and each of them takes the process's timer:
// one that the host set with alarm or setitimer is lost. With any flags an
// embedded L ignores SIGPIPE in the whole process.
// If SIGSEGV still has its default action, L also reports crashes on SIGSEGV
// and on SIGBUS if that too has its default action. L_CONSOLE uses LINES
// and COLUMNS on terminal stdin and edits lines when TERM permits.
enum { L_READ_ONLY = 1u << 0, L_SIGNALS = 1u << 1, L_CONSOLE = 1u << 2 };       // Embedded l_opts.flags, OR them together; client: must be 0
typedef struct { uint32_t size; uint32_t abi;                                   // Initialize size and abi with L_CLIENT_OPTS or L_EMBED_OPTS
    l_mode mode;                                                                // L_CLIENT or L_EMBED; any other value is L_ARG
    uint32_t workers; uint32_t flags;                                           // Worker cap at CPU count, 0 uses L_NW or the physical cores (at most 48), >32767 gives L_RANGE
    l_bytes home;                                                               // Embedded home dir; else LHOME, $HOME/l/ or the working folder
} l_opts;                                                                       // A client leaves workers, flags and home.len 0, else L_ARG
// ---- Connections: l_open options ----
typedef uint32_t l_endpoint;                                                    // Selects in-process L, an IPC transport or an fd watch
enum {                                                                          // The endpoint decides which l_conn_opts fields apply
    L_HOST = 0, L_TCP = 1, L_LOCAL = 2, L_UDS_PORT = 3, L_UDS_PATH = 4,         // this process; TCP; local, else TCP; Unix by port; by path
    L_SHM = 5, L_WATCH = 6                                                      // Linux shared memory; your fd's readiness, on L's loop
};                                                                              // L_HOST and L_WATCH take no IPC field (all must be 0)
typedef uint32_t l_wire;                                                        // IPC frame format, for l_conn_opts.wire and l_dumps
enum { L_AUTO = 0, L_CLASSIC = 1, L_V4 = 2 };                                   // AUTO negotiates (l_dumps: classic); V4: peer must have it
// connect_ms covers connect, login and negotiation together. DNS can overrun.
// io_ms limits each reply wait and each send stall. Progress restarts the
// stall clock. Missing either deadline closes the connection with L_TIMEOUT.
// A peer request during recv or a reply wait gets an error reply on the
// stall clock. Missing that deadline closes the connection with L_CLOSED.
// Both options accept 0 for defaults and L_WAIT_FOREVER for no deadline.
// Other negative values including L_NO_WAIT give L_ARG.
// With L_INTERRUPT a signal during a reply poll closes with L_CLOSED even
// under SA_RESTART. Signals between polls go unseen. Without it polls retry.
// Setup and sends always retry signals. l_recv returns L_AGAIN either way.
enum { L_WAIT_FOREVER = -1, L_NO_WAIT = -2 };                                   // FOREVER: no bound; NO_WAIT polls, in l_recv only
enum { L_INTERRUPT = 1u << 0, L_KEEP_FD = 1u << 1 };                            // INTERRUPT: a signal ends reply waits; KEEP_FD: fd stays open
typedef l_status (*l_watch_fn)(l_ctx *ctx, l_conn *host, int fd, void *arg,     // L_WATCH callback, run on L's thread when fd is readable:
    l_err *err);                                                                // read it; ctx, host lent; OK, AGAIN keep; CLOSED ends quietly
typedef void (*l_free_fn)(void *arg);                                           // Once at the watch's end (after open succeeded): free arg
typedef struct { uint32_t size; uint32_t abi;                                   // Set size and abi with the endpoint initializer (88 bytes minimum)
    l_endpoint endpoint;                                                        // L_HOST, an IPC endpoint or L_WATCH; other values: L_ARG
    l_bytes address;                                                            // TCP host/IP (empty: 127.0.0.1); L_UDS_PATH's path, required
    l_bytes user, pass;                                                         // Login: user + pass <= 254 bytes, no NUL, no ':' in user
    int32_t connect_ms; int32_t io_ms;                                          // Defaults allow 10 s for setup, unlimited reply time and 30 s per send stall
    l_wire wire; uint16_t port;                                                 // Nonzero port except L_UDS_PATH, L_HOST and L_WATCH, which take 0
    uint32_t flags;                                                             // IPC: L_INTERRUPT; watch: L_KEEP_FD; L_HOST: 0; else L_ARG
    uint32_t reserved;                                                          // Must be 0 (else L_ARG), so no future field hides in padding
    l_watch_fn watch; void *arg;                                                // Watch callback and state, which must live through release
    l_free_fn release;                                                          // Optional; once, after the last callback, even if none ran
    int32_t fd; uint32_t reserved2;                                             // Watch fd 3..1009, reserved2 zero from size 120 on
} l_conn_opts;                                                                  // End of l_conn_opts: 88 bytes through reserved, 120 in all
// Use the initializers to set size and abi. NULL or size below 40 for l_opts
// or 88 for l_conn_opts gives L_ARG. Then abi other than L_ABI_VERSION
// (including 0) gives L_UNSUPPORTED. ABI 5 reads only known fields whose
// offsetof + sizeof fits. Missing fields take defaults. L_WATCH needs all
// 120 bytes. Nonzero reserved, reserved2 at size >= 120 or unknown flags
// give L_ARG. Text (home, address, credentials, source, symbols and names)
// allows at most INT_MAX bytes without NUL, else L_ARG. Frames may hold
// any byte.
// ---- Context and connection lifetimes ----
// Values outlive connections and pass between connections in one context.
// Start on any thread. The caller owns *out. L_EMBED needs libembedl
// (L_UNSUPPORTED otherwise). A live interpreter gives L_BUSY. A start that
// fails says why, with L_ENGINE or L_LIMIT and L's text, and you can start
// again. Only a stop is final: an embedded start after it gives L_CLOSED.
// Before stop join all reads, borrows and writes. Stop frees every handle,
// connection and writer. Leases survive. NULL gives L_ARG. Never stop twice.
// Stopping a plugin or watch callback's context gives L_THREAD. Stop during
// l_eval, l_call, l_fill, l_pfor or l_close of the context gives L_BUSY, as
// does an embedded stop in a watch callback or pump. Inside L itself stop
// gives L_UNSUPPORTED. A release that stop runs may use the context, but stop,
// recv on a watch and open of a watch give L_BUSY there. Stop before the
// thread ends, or symbol columns that it has read stay with the process.
// Open L_HOST from an embedded or plugin context. Clients get L_UNSUPPORTED.
// Host eval and call require the interpreter thread, else L_THREAD even on
// peach workers. L_LOCAL tries a same-user Unix socket and negotiates shared
// memory and mapped replies when possible. Before login it falls back to
// loopback TCP for a missing socket, unreadable owner or another user's socket.
// L_UDS_PORT and L_UDS_PATH require the socket and refuse other users' sockets
// with L_REMOTE. L_SHM requires Linux, a same-user socket and mapped replies,
// else L_UNSUPPORTED. Small or ineligible replies still travel in the ring.
// IPC open reports lookup, socket and protocol failures as L_IO, expired
// connect_ms as L_TIMEOUT, refused or cut login as L_REMOTE, long paths as
// L_RANGE, memory limits as L_LIMIT and missing wire or transport support
// as L_UNSUPPORTED. Close once even after IPC failure. NULL gives L_ARG.
// Off-owner close gives L_THREAD and frees nothing. A second close or
// close after stop is undefined.
// A connection belongs to the process that opened it. In a forked child every
// call on it gives L_CLOSED: close it there and open a new one. The parent's
// stays as it was. An embedded L does not cross a fork: a call that asks it
// for work gives L_CLOSED in the child. l_close, l_stop, l_drop and l_abort do
// nothing there and give L_OK. Values made before the fork can still be read
// there, on one thread.
// ---- L_WATCH and fd ownership ----
// Open L_WATCH on the interpreter thread (else L_THREAD) in an embedded
// or plugin context. Clients get L_UNSUPPORTED. Short records, missing
// callbacks, closed fds, fd < 3, L_INTERRUPT or IPC fields give L_ARG.
// fd >= 1010 gives L_RANGE, an fd already read by L gives L_BUSY and memory
// failure gives L_LIMIT. Failed open leaves fd, its flags and arg with you
// without calling release. Success gives L control and sets O_NONBLOCK.
// On readability L calls watch(ctx, host, fd, arg, err) with a fresh context
// and L_HOST connection. Both and their handles expire on return. Keep state
// in arg. Read what is ready. Readiness is level-triggered, so end the watch
// if you cannot read. eval and call run locally. send gives L_UNSUPPORTED.
// The callback has the program's rights (.z.w is 0). Under -b, L_READ_ONLY
// or -u a watch opened in a remote client's query keeps that client's limits.
// The limits of reval end with its call: the callback doesn't have them.
// In its callback .z.w is the watch's descriptor. release has the same rights
// as the callback, whoever ends the watch; for a client's watch .z.w is 0N in
// it, .z.u empty and .z.a 0i.
// Return L_OK or L_AGAIN to continue, L_CLOSED to end quietly (including EOF).
// Other codes end the watch and raise err text or the status name in L.
// Closing the active watch inside its callback gives L_BUSY. In libembedl
// so do recv on any watch and stop on the embedding context.
// Callback return, close, L's hclose or embedded stop can end the watch.
// Teardown waits for the active callback, closes fd unless L_KEEP_FD leaves
// it open and nonblocking, and calls release(arg) once on the interpreter
// thread. Never rewatch fd in release, as L may still close it afterwards.
// Don't close a watched fd yourself: close the connection. If you do, L says
// so on stderr and ends the watch when it next looks at it.
// Once ended, sock and recv give L_CLOSED. Close the remaining handle once.
// A plugin's return frees the handle and leaves the watch with L. Process
// exit neither ends watches nor calls release.

// Start a context. The calling thread owns it, until l_stop.
L_EXPORT l_status l_start(const l_opts *opts, l_ctx **out, l_err *err);         // Create a context this thread owns; *out yours until l_stop
// End a context: frees its handles, connections and writers. Owner only.
L_EXPORT l_status l_stop(l_ctx *ctx);                                           // Owner only; join readers first; frees all; an error frees none
// Open a connection: to L in this process, over IPC, or a watch on an fd.
L_EXPORT l_status l_open(l_ctx *ctx, const l_conn_opts *opts, l_conn **out,     // Owner only: open a connection; *out yours until close/stop
    l_err *err);                                                                // L_ARG options; L_IO no server; L_TIMEOUT; L_REMOTE bad login
// Close a connection, once. Values that came over it stay. Owner only.
L_EXPORT l_status l_close(l_conn *conn);                                        // Owner only; close once, even after IPC failed; values stay
// Start with one initializer, then edit fields. IPC defaults to no login,
// L_AUTO, 10 s to connect, no reply deadline and 30 s send stalls.
// Keep L_STR or L_BYTES inputs live until l_start or l_open returns.
#define L_CLIENT_OPTS { sizeof(l_opts), L_ABI_VERSION,                          /* A client context: IPC and local values, no interpreter */ \
    L_CLIENT, 0, 0, { NULL, 0 } }                                               // Leave workers, flags and home empty, else l_start: L_ARG
#define L_EMBED_OPTS { sizeof(l_opts), L_ABI_VERSION,                           /* Run L in this process; needs libembedl */ \
    L_EMBED, 0, 0, { NULL, 0 } }                                                // Default workers and home; flags are opt-in
#define L_HOST_OPTS { sizeof(l_conn_opts), L_ABI_VERSION,                       /* l_open options for in-process queries (embedded or plugin) */ \
    L_HOST, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0,                        /* No address or login: a host connection takes no IPC field */ \
    L_AUTO, 0, 0, 0, NULL, NULL, NULL, 0, 0 }                                   // IPC fields and flags stay 0, else l_open gives L_ARG
#define L_TCP_OPTS(host, port) { sizeof(l_conn_opts), L_ABI_VERSION,            /* l_open options for TCP; host is an l_bytes (L_STR/L_BYTES) */ \
    L_TCP, (host), { NULL, 0 }, { NULL, 0 }, 0, 0,                              /* address is host (empty: 127.0.0.1); no user or password */ \
    L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }                              // A nonzero port; set .user and .pass after it for a login
#define L_LOCAL_OPTS(port) { sizeof(l_conn_opts), L_ABI_VERSION,                /* This host by port: Unix socket; TCP if absent or not yours */ \
    L_LOCAL, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0,                       /* Port alone names the server; address must stay empty */ \
    L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }                              // Shared memory when both sides can; L_CLASSIC turns it off
#define L_UDS_PORT_OPTS(port) { sizeof(l_conn_opts), L_ABI_VERSION,             /* A Unix socket by port, no TCP fallback */ \
    L_UDS_PORT, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0,                    /* Abstract l.PORT on Linux, /tmp/l.PORT elsewhere */ \
    L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }                              // Leave address empty; port must be nonzero
#define L_UDS_PATH_OPTS(path) { sizeof(l_conn_opts), L_ABI_VERSION,             /* A Unix socket at path, a nonempty l_bytes */ \
    L_UDS_PATH, (path), { NULL, 0 }, { NULL, 0 }, 0, 0,                         /* address is the path; a nonzero port is L_ARG */ \
    L_AUTO, 0, 0, 0, NULL, NULL, NULL, 0, 0 }                                   // A path as long as sun_path (104-108 bytes) is L_RANGE
#define L_SHM_OPTS(port) { sizeof(l_conn_opts), L_ABI_VERSION,                  /* Linux shared memory with mapped replies, same-user server */ \
    L_SHM, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0,                         /* Not Linux, or no mapped-reply channel: L_UNSUPPORTED */ \
    L_AUTO, (port), 0, 0, NULL, NULL, NULL, 0, 0 }                              // wire L_AUTO (L_CLASSIC is L_ARG here); default waits
#define L_WATCH_OPTS(fd, fn, arg, release) { sizeof(l_conn_opts), L_ABI_VERSION,/* fd joins L's loop on success; fn runs when it is readable */ \
    L_WATCH, { NULL, 0 }, { NULL, 0 }, { NULL, 0 }, 0, 0,                       /* No address, login, port or waits: IPC fields are L_ARG */ \
    L_AUTO, 0, 0, 0, (fn), (arg), (release), (fd), 0 }                          // Keep arg valid until the watch ends, release included
// ---- Types and metadata ----
typedef uint32_t l_type;                                                        // Atom or vector lane type; L_ANY when no lane type applies
enum {                                                                          // Lane types; TIMESTAMP, MONTH, DATE, DATETIME: 2000-01-01 epoch
    L_ANY = 0, L_BOOL = 1, L_GUID = 2, L_BYTE = 4, L_I16 = 5, L_I32 = 6,        // no lane type; uint8 0/1; 16 bytes; uint8; int16; int32
    L_I64 = 7, L_F32 = 8, L_F64 = 9, L_CHAR = 10, L_SYM = 11,                   // int64; float; double; one char byte; SYM: an l_bytes name
    L_TIMESTAMP = 12, L_MONTH = 13, L_DATE = 14, L_DATETIME = 15,               // In order: int64 ns, int32 months, int32 days, double days
    L_TIMESPAN = 16, L_MINUTE = 17, L_SECOND = 18, L_TIME = 19, L_ENUM = 20     // int64 ns span; int32 min/s/ms from midnight; int32 enum codes
};                                                                              // Ends the lane types; code 3 is unused
#define L_NULL_BOOL ((uint8_t)0)                                                // Null fill is false, also an ordinary value
#define L_NULL_GUID {0}                                                         // Initializer for a uint8_t[16]
#define L_NULL_BYTE ((uint8_t)0)                                                // Null fill is zero, also an ordinary value
#define L_NULL_I16 ((int16_t)INT16_MIN)                                         // 0Nh
#define L_NULL_I32 INT32_MIN                                                    // 0Ni
#define L_NULL_I64 INT64_MIN                                                    // 0N
#define L_NULL_F32 (-NAN)                                                       // 0Ne; NAN, isnan: include <math.h> to use it
#define L_NULL_F64 (-(double)NAN)                                               // 0n; NAN, isnan: include <math.h> to use it
#define L_NULL_CHAR ((uint8_t)' ')                                              // Space
#define L_NULL_SYM L_STR("")                                                    // Empty name, test len == 0
#define L_NULL_TIMESTAMP L_NULL_I64                                             // 0Np
#define L_NULL_MONTH L_NULL_I32                                                 // 0Nm
#define L_NULL_DATE L_NULL_I32                                                  // 0Nd
#define L_NULL_DATETIME L_NULL_F64                                              // 0Nz
#define L_NULL_TIMESPAN L_NULL_I64                                              // 0Nn
#define L_NULL_MINUTE L_NULL_I32                                                // 0Nu
#define L_NULL_SECOND L_NULL_I32                                                // 0Nv
#define L_NULL_TIME L_NULL_I32                                                  // 0Nt
#define L_NULL_ENUM L_NULL_I32                                                  // Null domain index
// The generic null (::) is an L_ANY atom. l_unbox returns L_TYPE for it.
typedef uint32_t l_kind;                                                        // Shape from l_info: check it before l_read, l_item, l_parts
enum { L_ATOM = 1, L_VECTOR = 2, L_LIST = 3, L_DICT = 4, L_TABLE = 5,           // ATOM one item; VECTOR typed lanes; LIST any items; DICT; TABLE
    L_KEYED = 6, L_OTHER = 7 };                                                 // KEYED: key table to value table; OTHER: functions, non-data
typedef uint32_t l_attr;                                                        // Vector attribute: requested when building, reported by l_info
enum { L_NONE = 0, L_SORTED = 1, L_UNIQUE = 2, L_PARTED = 3, L_GROUPED = 4 };   // None; ascending; all distinct; equal items adjacent; grouped
// l_info reports facts fixed at publication without scanning. Use l_read
// for L_STORED vectors. L_NO_NULLS marks only empty or known null-free
// I16 through F64 vectors. A clear bit gives no guarantee. Bindings must
// match both the size and alignment of l_meta. l_info sets all 32 bytes.
// The lane type defaults to L_ANY and the attribute to L_NONE where
// inapplicable.
enum { L_STORED = 1u << 0, L_NO_NULLS = 1u << 1 };                              // l_meta.flags: STORED needs l_read; NO_NULLS skips null checks
typedef struct { L_ALIGN(16) l_kind kind;                                       // The first field aligns the whole record to 16 bytes
    l_type type; l_attr attr; uint32_t flags;                                   // Lane type, vector attribute and facts cached by the provider
    uint64_t len; uint64_t reserved;                                            // Count items, keys or rows (atom 1, OTHER 0). reserved is zero
} l_meta;                                                                       // Ends l_meta: bindings use a 32-byte stride, 16-byte alignment
#if defined(__cplusplus) && __cplusplus >= 201103L                              // C++11: check l_meta's size and alignment at compile time
static_assert(sizeof(l_meta) == 32 && alignof(l_meta) == 16, "l_meta 32/16");   // A bad layout fails here, not as l_info overrunning *out
#elif defined(__STDC_VERSION__) && __STDC_VERSION__ >= 201112L                  // C11: the same check with _Static_assert
_Static_assert(sizeof(l_meta) == 32 && _Alignof(l_meta) == 16, "l_meta 32/16"); // The same check in C11: a bad layout fails the build here
#elif defined(__GNUC__) || defined(__clang__)                                   // Older C or C++ on GCC or clang: an array-size check
typedef char l_meta_is_32[sizeof(l_meta) == 32 && __alignof__(l_meta) == 16 ?   // A negative array size breaks the build if l_meta is wrong
    1 : -1];                                                                    // checking both its 32-byte size and 16-byte alignment
#else                                                                           // Other compilers (MSVC before C11): size check only
typedef char l_meta_is_32[sizeof(l_meta) == 32 ? 1 : -1];                       // Size only here: check alignof(l_meta) == 16 yourself
#endif                                                                          // Ends the l_meta layout checks
// ---- Values: make, read and release ----
// l_unbox and l_read copy one l_bytes per symbol. Its bytes borrow the
// value until drop. Use len. Enum codes use int32_t, booleans uint8_t
// 0 or 1, GUIDs 16 bytes and other lanes the types above.
typedef struct { l_type type; size_t len; const void *data; } l_slice;          // type, len lanes at data: a view; L never frees data
// l_read with L_ANY gives one l_elem for each item of a general list. kind,
// type and len are l_info's, but a symbol atom's len counts its bytes and a
// table on disk has SIZE_MAX: not counted. What as holds follows from them:
// - A symbol atom: as.data, its name. No NUL counts: use len.
// - Another atom: its value, in the member of its type. The time types use
//   their integer or double, L_BOOL, L_BYTE and L_CHAR u8.
// - A vector: as.data, its lanes, borrowed as with l_span.
// Test a vector's as.data: it is NULL for a vector that is L_STORED or of
// symbols, misaligned lanes and booleans other than 0/1. Use l_item for those,
// and for a GUID atom, ::, a list, dictionary, table or function. A vector of
// booleans is looked through at each read, to be sure that it holds 0/1.
typedef union { const void *data; int64_t i64; double f64;                      // data: a name or lanes, borrowed from the list, or NULL
    int32_t i32; float f32; int16_t i16; uint8_t u8; } l_cell;                  // The rest: an atom's value, copied; read the one of its type
typedef struct { l_kind kind; l_type type; size_t len; l_cell as; } l_elem;     // One item of a general list: kind and type say which member of as holds
typedef l_status (*l_fill_fn)(void *data, size_t len, void *user, l_err *err);  // l_fill's callback: write len lanes now; err may be NULL
typedef struct l_lease l_lease;                                                 // A vector's lanes handed over by l_span with owned set
typedef void (*l_release_fn)(const l_lease *lease);                             // Frees a lease: once, any thread, after all readers finish
struct l_lease { l_slice span; l_release_fn release; };                         // span: read-only lanes, valid until release(lease)
// Published values are immutable. Containers retain inputs, so drop yours
// when ready. Finish reads and borrows before drop, transfer or context end.
// Callback handles expire on return. Dropping a stale handle or borrowed
// plugin argument on the owner does nothing and returns L_OK. A nonzero
// handle with NULL context gives L_ARG.
// info, unbox, borrowing span and read allow any thread while the value lives.
// Parted and splayed tables are counted at publication. A failed count fails
// publication with that error and no output. item resolves enum codes to
// symbols. item and parts give L_TYPE for a missing or non-symbol domain.

// Make a second handle to a value. Drop both. Owner only.
L_EXPORT l_status l_keep(l_ctx *ctx, l_val val, l_val *out, l_err *err);        // Owner only: a second handle to val, to drop; stale: L_ARG
// Give a handle back. A stale one or 0 does nothing. Owner only.
L_EXPORT l_status l_drop(l_ctx *ctx, l_val val);                                // Owner only (0: L_OK anywhere); stale is L_OK; THREAD keeps
// Read a value's kind, type, attribute and length. Any thread.
L_EXPORT l_status l_info(const l_ctx *ctx, l_val val, l_meta *out, l_err *err); // Any thread: val's cached shape into *out; bad handle: L_ARG
// Take the item at index, from 0, as a new handle. Owner only.
L_EXPORT l_status l_item(l_ctx *ctx, l_val seq, size_t index, l_val *out,       // Owner only: the item at zero-based index, *out yours;
    l_err *err);                                                                // L_TYPE not a sequence, L_RANGE past the end, L_ARG bad val
// Make an atom from one C value at data. Owner only.
L_EXPORT l_status l_atom(l_ctx *ctx, l_type type, const void *data, l_val *out, // Owner only: copy one lane at data into a new atom, *out yours
    l_err *err);                                                                // L_TYPE: L_ANY, L_ENUM; L_ARG: NULL, bool not 0/1, bad sym
// Copy an atom to out. A symbol's bytes stay in the atom. Any thread.
L_EXPORT l_status l_unbox(const l_ctx *ctx, l_val atom, l_type type, void *out, // Any thread: copy the atom to out; a symbol's bytes borrow it
    l_err *err);                                                                // Exact type, else L_TYPE (:: and enum atoms too); bad: L_ARG
// Make a vector from a copy of data. Owner only.
L_EXPORT l_status l_array(l_ctx *ctx, l_slice data, l_attr attr, l_val *out,    // Owner only: copy data's lanes into a new vector, *out yours
    l_err *err);                                                                // L_TYPE type; L_ARG lanes, attr id; L_LIMIT size; L_ENGINE attr
// Before the callback, failure preserves *out. Even at len 0 the owner calls
// fill synchronously with exclusive aligned POD lanes. Keep no pointer.
// Applying attr can replace the lanes (L_PARTED rebuilds). err may be NULL.
// Owner calls are allowed but stop gives L_BUSY. After fill runs, drop *out
// even on failure. Failure normalizes booleans to 0/1 and skips attr.
// The callback status takes precedence over L_ARG for invalid booleans.
// A valid attribute that cannot be applied gives L_ENGINE or L_LIMIT.

// Make a vector that fill writes. Once fill ran, drop *out. Owner only.
L_EXPORT l_status l_fill(l_ctx *ctx, l_type type, size_t len, l_attr attr,      // Owner only: lend len zeroed lanes to fill, once;
    l_fill_fn fill, void *user, l_val *out, l_err *err);                        // L_SYM: L_TYPE; once fill has run, *out is yours even on error
// With owned NULL the borrow ends at drop, transfer or context end.
// An empty span may have NULL data. For transfer finish all borrows first.
// libl and libembedl need an owned, unshared vector with detachable storage
// and L_NONE or L_SORTED. Enum codes allow borrowing only.
// L_OK on transfer consumes vec and gives you *owned. A non-NULL out receives
// a copy of its span. After all readers finish, call lease->release(lease)
// once on any thread. Never free the lanes. Leases survive close and stop.
// Failure preserves vec and both outputs.
// Check the status: on failure *out is not written. A plugin's first borrow of
// a compressed column decompresses it.
// Symbols, stored data, misalignment, noncanonical booleans or ineligible
// transfers give L_COPY. A wrong kind or type gives L_TYPE.

// Lend a vector's lanes until its drop (any thread). With owned set, take
// them (owner only): call lease->release(lease) once.
L_EXPORT l_status l_span(l_ctx *ctx, l_val vec, l_type type, l_slice *out,      // owned NULL: borrow lanes (any thread); else take
    const l_lease **owned, l_err *err);                                         // them (owner only); L_COPY: use l_read; L_TYPE: type differs
// Provide room for len lanes of the exact type. Each l_bytes borrows vec.
// At len 0, out may be NULL and off may equal the vector length.
// L_ANY reads a general list: out takes len l_elem, and what they point to
// lives as long as vec. Nothing is decoded and there is nothing to drop. A
// list that isn't in memory as items, such as a nested column on disk, gives
// L_COPY: use l_item. An older L gives L_TYPE for every list: so too there.

// Copy len lanes from off to out, stored ones too. Any thread.
L_EXPORT l_status l_read(const l_ctx *ctx, l_val vec, size_t off, l_type type,  // Any thread: copy or decode len lanes from off into out
    size_t len, void *out, l_err *err);                                         // L_TYPE wrong type, L_RANGE past end, L_ARG bad handle or out
typedef struct { l_bytes name; l_val col; } l_column;                           // A column: nonempty name, borrowed vector or list handle
// Make a list of any values. Yours stay yours. Owner only.
L_EXPORT l_status l_list(l_ctx *ctx, const l_val *items, size_t len,            // Owner only: a general list holding len items; *out yours
    l_val *out, l_err *err);                                                    // Items stay yours (the list holds its own); stale item: L_ARG
// Two tables on disk are counted when l_dict reads them: L_RANGE if their
// lengths differ then, or a table has columns of different lengths.

// Make a dictionary from keys and values. Owner only.
L_EXPORT l_status l_dict(l_ctx *ctx, l_val keys, l_val vals, l_val *out,        // Owner only: dict of keys to vals, *out yours; inputs stay yours
    l_err *err);                                                                // Two sequences or unparted tables, else L_TYPE; L_RANGE lengths
// parts gives dictionary keys and values, key and value tables, plain table
// names and columns, or an enum's symbol domain and int32 codes. A symbol
// column with L_STORED gives its names, in order and each once, and an int32
// code for each row. L may hold it another way: then it is L_TYPE, as in a
// client context. Use l_read there.

// Split a dictionary, table or enum into its two parts. Owner only.
L_EXPORT l_status l_parts(l_ctx *ctx, l_val value, l_val *first, l_val *second, // Owner only: split a dict, table or enum into two owned values
    l_err *err);                                                                // first != second (else L_ARG); L_TYPE when it has no parts
// Use len > keys and nonempty names. A repeated a becomes a1, then a2.
// Columns must be equal-length vectors or lists.
// Table or keyed-table columns give L_ARG "type", unequal lengths L_ARG
// "length", other non-sequences L_TYPE. On in-memory tables field returns
// the first match, checking key columns first.

// Make a table. The first keys columns become its key. Owner only.
L_EXPORT l_status l_table(l_ctx *ctx, const l_column *fields, size_t len,       // Owner only: len named columns, the first keys of them keyed;
    size_t keys, l_val *out, l_err *err);                                       // keys >= len gives L_ARG. Use zero for a plain table. Drop *out in ctx
// Get the column called name from a table. Owner only.
L_EXPORT l_status l_field(l_ctx *ctx, l_val table, l_bytes name, l_val *out,    // Owner only: the column called name, of a table or keyed table;
    l_err *err);                                                                // *out yours; L_ARG bad name, L_TYPE not a table, L_MISSING
// Enums share the type of their named global symbol domain, as in `name$.
// Use l_call name syntax. Invalid, undefined or non-symbol domains give L_ARG.
// Codes start at zero with INT32_MIN for null. The domain stays global.
// A table on disk can hold the codes alone: save the domain too, or make the
// column symbols before you save it.
// L_UNIQUE and L_PARTED require a `u# domain and reject null beside an empty
// name. L_SORTED requires `s# but a null code drops the claim with L_OK.
// Invalid claims give L_ARG. L_NONE and L_GROUPED accept any domain.

// Make an enum vector: codes into the global list name. Owner only.
L_EXPORT l_status l_enums(l_ctx *ctx, l_bytes name, const int32_t *codes,       // Owner only: an enum vector of len codes over global name;
    size_t len, l_attr attr, l_val *out, l_err *err);                           // *out yours to drop; L_RANGE bad code; client: L_UNSUPPORTED
// dumps uses classic for L_AUTO or L_CLASSIC and V4 for L_V4. Other formats
// give L_ARG. loads borrows one complete frame. Bad framing or payload gives
// L_ARG, an L error frame gives L_REMOTE and a frame over the memory limit
// before or after expansion gives L_LIMIT. Equal values can have different
// frames, as a frame says which columns L knows to be ascending: never compare
// or hash frames.

// Encode a value as one IPC frame, a byte vector. Owner only.
L_EXPORT l_status l_dumps(l_ctx *ctx, l_val val, l_wire wire, l_val *out,       // Owner only: encode val as one IPC frame, an owned byte vector
    l_err *err);                                                                // L_TYPE: a function anywhere inside; unknown wire: L_ARG
// Decode one whole IPC frame into a value. Owner only.
L_EXPORT l_status l_loads(l_ctx *ctx, l_bytes bytes, l_val *out, l_err *err);   // Owner only: decode one whole frame; *out yours; bad: L_ARG
// ---- Writers: build a vector in parts ----
typedef uint32_t l_build_mode;                                                  // Writer kind: indexed grain writes or ordered appends
enum { L_FIXED = 0, L_STREAM = 1 };                                             // FIXED: known length, any thread; STREAM: appends, owner only
typedef struct { l_type type; l_attr attr;                                      // Writer lane type and the attribute to apply at seal
    l_build_mode mode; size_t len; } l_spec;                                    // Fixed lane count or zero for a stream (else L_ARG)
typedef struct { l_writer *writer; size_t grain; } l_build_out;                 // l_build's answer: your writer; grain in lanes, 0 for a stream
// Read the fixed writer's positive grain from l_build. Disjoint writes
// may run concurrently. Use whole grains except for a short final tail.
// Empty writes allow off through len. Streams append with off 0 (else L_ARG).
// A NULL data pointer with positive length writes nulls. Invalid booleans
// or symbols give L_ARG. Rejection commits no lane but may intern names
// before a bad one. Fixed writes claim grains then fill them unlocked.
// Join all writes before seal, abort or stop. l_pfor joins on return.
// seal rejects NULL writer or *writer with L_ARG. L_THREAD consumes nothing.
// Otherwise seal consumes and clears *writer even with NULL out or missing
// grains. A client may compress the result (L_STORED). abort rejects NULL
// writer with L_ARG and leaves both pointers intact on L_THREAD.

// Start a writer: a vector made in parts. End it with l_seal or l_abort.
L_EXPORT l_status l_build(l_ctx *ctx, l_spec spec, l_build_out *out,            // Owner only: start a writer; seal or abort it; out gets
    l_err *err);                                                                // writer and grain; L_TYPE type; L_ARG mode, attr, stream len
// Write lanes through a writer. A fixed one takes them from any thread.
L_EXPORT l_status l_write(l_writer *writer, size_t off, l_slice data,           // Write at lane off. Fixed: any thread, whole grains, short tail;
    l_err *err);                                                                // L_RANGE bounds, L_OVERLAP taken; stream: owner, off 0; L_TYPE
// Finish a writer. Except on L_THREAD it ends; on an error its rows go.
L_EXPORT l_status l_seal(l_writer **writer, l_val *out, l_err *err);            // Owner only: *out yours; a live writer is consumed even on error
// Discard a writer and what it wrote. Owner only.
L_EXPORT l_status l_abort(l_writer **writer);                                   // Owner only: discard; *writer cleared; NULL *writer is L_OK
// Write len nulls through a writer, by the rules of l_write.
static inline l_status l_nulls(l_writer *writer, size_t off, l_type type,       // Write len null lanes at lane off, under l_write's rules;
    size_t len, l_err *err) {                                                   // Use the writer's lane type, else L_TYPE
    l_slice data = { type, len, NULL };                                         // NULL data: the type's null in each lane (symbols: empty)
    return l_write(writer, off, data, err); }                                   // Delegate bounds, thread and overlap checks to l_write
// ---- Queries and parallel work ----
typedef struct { l_bytes text; l_val fn; } l_target;                            // l_call's target: set exactly one; build with L_NAME or L_FN
// Owner only. Inputs are borrowed for the call. Drop owned outputs.
// eval runs counted source. eval and call report L errors as L_ENGINE
// (in-process 'limit gives L_LIMIT) or L_REMOTE over IPC.
// For call choose exactly one of text and fn. Names have an optional leading
// dot and dot-separated parts of letters, digits and underscores. No part
// starts with a digit. Invalid targets give L_ARG. fn requires L_HOST or
// a watch (else L_UNSUPPORTED). Non-callable handles and non-data IPC
// arguments give L_TYPE. call and send accept up to eight arguments.
// IPC eval and call queue incoming async messages during the io_ms wait.
// A reply that is or holds a function gives L_UNSUPPORTED, a damaged one L_IO
// and one nested too deep or too large L_LIMIT. Once such a reply is read
// whole, the connection stays open.
// Reply timeouts close the connection. Signals retry unless L_INTERRUPT.
// send, recv and sock require IPC, except watch recv and sock. L_HOST gives
// L_UNSUPPORTED. send waits for the write. A failed or timed-out write
// closes the connection. Rejected inputs and oversized sends leave it open.
// In a plugin inside L, start, stop, send, recv and sock give L_UNSUPPORTED
// before argument checks, except sock on a watch. libembedl and libl check
// arguments first.
// For recv, 0 and L_WAIT_FOREVER wait indefinitely. L_NO_WAIT polls once,
// giving L_AGAIN without a full message. A positive ms deadline can expire
// with L_TIMEOUT. Other negatives give L_ARG. Signals give L_AGAIN
// ("interrupted by a signal"). Polls, timeouts and signals preserve partial
// messages and the connection. Retry recv. Even a poll may wait to send an
// error to a requesting peer. Missing that stall deadline gives L_CLOSED.
// After a failure closed the connection, recv first gives the whole messages
// L had already received, then L_CLOSED. Every other call but close gives
// L_CLOSED at once.
// Unexpected replies (L_IO) and oversized frames (L_LIMIT) close the link.
// Exceeding the size limit only on expansion gives L_LIMIT and keeps it open.
// On a watch, embedded recv clears *out and pumps every descriptor L reads,
// including L handles but excluding timers. Any readiness gives L_OK.
// Idle polls give L_AGAIN and expired waits L_TIMEOUT. A signal gives L_AGAIN
// here too, also with L_WAIT_FOREVER, unless something was ready. The SIGALRM
// of L's own clock doesn't. Retry with what is left of ms; if that is 0,
// stop, as 0 waits without end. With L_SIGNALS a SIGINT gives L_ENGINE and
// "stop". Inside a watch callback recv gives L_BUSY, on an ended watch
// L_CLOSED, in a plugin or under another call of its context (a C function a
// query calls, a callback of l_fill or l_pfor, a release under l_close)
// L_UNSUPPORTED. These refusals preserve *out.
// Before waiting on sock, poll recv with L_NO_WAIT for buffered messages.
// Close, stop and connection failures close the descriptor.

// Run L source and wait for its value. Owner only.
L_EXPORT l_status l_eval(l_conn *conn, l_bytes source, l_val *out, l_err *err); // Owner only: run source (no NUL); L error ENGINE/LIMIT/REMOTE
// Apply an L function to at most eight values and wait. Owner only.
L_EXPORT l_status l_call(l_conn *conn, l_target target, const l_val *args,      // Apply target to len borrowed args; owner only; *out yours;
    size_t len, l_val *out, l_err *err);                                        // Over eight args gives L_RANGE. Handle targets over IPC give L_UNSUPPORTED
// Call a function on the server; no answer comes. Owner only.
L_EXPORT l_status l_send(l_conn *conn, l_bytes name, const l_val *args,         // Owner only: call name(args) over IPC; waits for the write only
    size_t len, l_err *err);                                                    // no reply; L_HOST: L_UNSUPPORTED; a failed write closes conn
// Wait for a message, or serve a watch. ms 0 has no limit. Owner only.
L_EXPORT l_status l_recv(l_conn *conn, int32_t ms, l_val *out, l_err *err);     // Owner only: one owned async message, or a watch pump (*out 0)
// Get the connection's descriptor, only to poll it. Owner only.
L_EXPORT l_status l_sock(l_conn *conn, int *out, l_err *err);                   // Owner only: lend the IPC or watch fd, for readiness only
typedef l_status (*l_pfor_fn)(size_t begin, size_t end, void *user, l_err *err);// Process [begin, end); runs concurrently: guard user's state
// NULL work or zero grain gives L_ARG. Zero len runs nothing. Each range
// gets its own non-NULL err. Work runs on the caller or pool threads and
// must avoid owner-only calls, except l_pfor with the same context: while the
// outer call uses the pool, inner ranges run one after another on the thread
// that asks. During pfor, stop gives L_BUSY on the owner, L_THREAD elsewhere.
// The first recorded failure stops new ranges. L joins active ranges and
// returns that failure's status and text regardless of index.

// Run work on ranges of 0 to len, in parallel. Returns when all ended.
L_EXPORT l_status l_pfor(l_ctx *ctx, size_t len, size_t grain, l_pfor_fn work,  // Owner, or a callback of ctx's l_pfor: work over [0, len) by grain;
    void *user, l_err *err);                                                    // returns once all callbacks joined, with the first failure
// ---- Plugins: functions L loads ----
typedef l_status (*l_plugin_fn)(l_ctx *ctx, const l_val *args, size_t len,      // Plugin entry: ctx and len (<= 8) args lent until it returns;
    l_val *out, l_err *err);                                                    // *out must be owned (l_keep an arg); non-L_OK raises err text
#ifdef __cplusplus                                                              // C++: end C linkage; the helpers use T{...} initializers
}                                                                               // Ends the extern "C" block of the SDK declarations
#define L_LINKAGE extern "C"                                                    // C++: plugin entry points get C linkage so L can find them
#define L_STR(s) l_bytes{ (const uint8_t *)("" s), sizeof("" s) - 1 }           // A string literal as l_bytes; len excludes only the final NUL
#define L_BYTES(p, n) l_bytes{ (const uint8_t *)(p), (size_t)(n) }              // n bytes at p as l_bytes; keep p live through the call using it
#define L_SLICE(t, p, n) l_slice{ (l_type)(t), (size_t)(n), (p) }               // n lanes of type t at p; NULL p is a null run in l_write only
#define L_NAME(s) l_target{ L_STR(s), 0 }                                       // l_call target by literal name, local or over IPC
#define L_FN(v) l_target{ { NULL, 0 }, (v) }                                    // l_call target from callable handle v; L_HOST or L_WATCH only
#else                                                                           // C: the same helpers, using compound literals
#define L_LINKAGE                                                               // C: entry points need no linkage prefix
#define L_STR(s) ((l_bytes){ (const uint8_t *)("" s), sizeof("" s) - 1 })       // A string literal as l_bytes; len excludes only the final NUL
#define L_BYTES(p, n) ((l_bytes){ (const uint8_t *)(p), (size_t)(n) })          // n bytes at p as l_bytes; keep p live through the call using it
#define L_SLICE(t, p, n) ((l_slice){ (l_type)(t), (size_t)(n), (p) })           // n lanes of type t at p; NULL p is a null run in l_write only
#define L_NAME(s) ((l_target){ L_STR(s), 0 })                                   // l_call target by literal name, local or over IPC
#define L_FN(v) ((l_target){ { NULL, 0 }, (v) })                                // l_call target from callable handle v; L_HOST or L_WATCH only
#endif                                                                          // Ends the C or C++ choice of helper macros
// Use L_ABI() once per library, then L_PLUGIN(name) and a body per entry.
// Taking l_start's address forces provider resolution at load. L checks
// l_abi before binding entries. L_OK requires an owned *out or L raises
// "sdk: callback must return an owned value". On failure L raises err text
// with NUL shown as '?' or "sdk: callback failed" for empty err.
#define L_ABI() L_LINKAGE L_EXPORT int l_abi(void) {                            /* Export one ABI witness with C linkage */ \
    l_status (*volatile provider)(const l_opts *, l_ctx **, l_err *) = l_start; /* Keep a load-time dependency on the provider */ \
    (void)provider; return L_ABI_VERSION; }                                     // L rejects an ABI mismatch before binding any entry
#define L_PLUGIN(name) L_LINKAGE L_EXPORT l_status l_plugin_##name(             /* L looks up l_plugin_<name> by its C symbol */ \
    l_ctx *ctx, const l_val *args, size_t len, l_val *out, l_err *err)          // Follow with the body: set *out on L_OK, err on failure
#endif                                                                          // End of the L_SDK_H include guard
