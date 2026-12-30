---
name: l-c
description: Write C or C++ programs against L, the in-memory column database, with the SDK header l.h. Use it to connect to an L server from C, send queries, call functions with arguments, read and build tables, borrow columns without a copy, send and receive async messages, use several threads, run L inside a C program (libembedl), or write a plugin in C that L loads with 2:. Load it for "l.h", "libl", "libembedl", "l_eval", "l_span", "L_COPY", "L_PLUGIN". Not for Rust (l-rust), Python (l-python, l-lpy), SQL on L tables (l-sql), or Parquet and ClickHouse files (l-parquet, l-clickhouse).
---

# L from C

`l.h` is one header with 32 calls. Link **one** library: `-ll` is a client of an L
server, `-lembedl` runs L inside your program and is a client too. A plugin links neither. The examples here are C.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.
C++ needs a cast where a `void *` becomes another pointer or a `const` is dropped, and its `goto` can't jump over a
declaration that sets a value.

## Set up

Put two files of one [release](https://github.com/l-labs/l-sdk/releases) into an empty
folder: the L executable, saved as `l`, and the archive `l-sdk-*.tar.gz` for your processor.
```sh setup
chmod u+x ./l                                                                   # The L executable of the release
mkdir sdk && tar -xzf l-sdk-*.tar.gz -C sdk --strip-components=1                # Gives sdk/include and sdk/lib
export L_LIB_DIR="$PWD/sdk/lib"                                                 # Where run.sh links from
./l -q -p 127.0.0.1:5010 < /dev/null > l.log 2>&1 &                             # A server for this machine only; stop it with kill $!
```

Save these two files. With them, each task below is a complete `task.c`, and
`sh run.sh task.c` compiles and runs it. To check the set-up run task 1.
```c frame.h
#include <l.h>                                                                  // The SDK
#include <stdio.h>                                                              // printf
#include <string.h>                                                             // memcpy, in the tasks
#define TRY(x) do { l_status s_ = (x); if (s_) return s_; } while (0)           // Leave run() with the first failure
static l_status run(l_ctx *ctx, l_conn *c, l_err *e);                           // Each task defines this
int main(void) {                                                                // Connect, run the task, report, clean up
    l_opts o = L_CLIENT_OPTS;                                                   // No interpreter in this process
    l_conn_opts to = L_TCP_OPTS(L_STR("127.0.0.1"), 5010);                      // L_LOCAL_OPTS(5010) is faster on one machine
    l_ctx *ctx; l_conn *c; l_err e = {0};                                       // The context owns every value
    l_status s = l_start(&o, &ctx, &e);                                         // This thread is now its owner
    int started = !s;                                                           // Only then is there something to stop
    if (!s) s = l_open(ctx, &to, &c, &e);                                       // L_IO when no server listens
    if (!s) s = run(ctx, c, &e);                                                // The task
    if (s) fprintf(stderr, "%s: %.*s\n", l_status_name(s), L_ERR_ARG(e));       // The text has a length and no final NUL
    if (started) l_stop(ctx);                                                   // Frees all values and closes c, once
    return s != 0; }                                                            // The same frame fits a real program
```
```sh run.sh
cc -O3 -std=c99 -Wall -Isdk/include "$1" -L"$L_LIB_DIR" -l"${L_PROVIDER:-l}" \
  -pthread -Wl,-rpath,"$L_LIB_DIR" -o "${1%.c}" && "./${1%.c}"                  # L_PROVIDER=embedl links libembedl
```

## Tasks

**1. Run a query, call a function with arguments.** Never paste values into source text:
`l_call` takes up to eight, borrows them, and names a function of the server. `l_unbox` and
`l_read` never convert: the C type must be the value's own (`L_I64` long, `L_F64` float).
```c example
#include "frame.h"                                                              // main() is there
static l_status run(l_ctx *ctx, l_conn *c, l_err *e) {                          // Called with an open connection
    l_val v, a[2]; l_meta m; char text[64]; double px; int64_t n, least = 20;   // l_val is a handle, not a pointer
    l_bytes ibm = L_STR("IBM");                                                 // A symbol; for a text at run time L_BYTES(p, n)
    TRY(l_eval(c, L_STR("sum til 10"), &v, e));                                 // L source in, an owned value out
    TRY(l_unbox(ctx, v, L_I64, &n, e)); TRY(l_drop(ctx, v));                    // Copy the long, free v; l_stop frees the rest
    TRY(l_eval(c, L_STR("trades:([]sym:`IBM`AMD`IBM;px:10 20 30f;qty:5 50 40);" // A table on the server
        "best:{[s;q]exec max px from trades where sym=s,qty>=q};"               // And a function of two arguments
        "\"L is \",string 6*7"), &v, e));                                       // The last one is the answer, a text
    TRY(l_info(ctx, v, &m, e)); if (m.len > sizeof text) return L_RANGE;        // m: kind, type and length
    TRY(l_read(ctx, v, 0, L_CHAR, m.len, text, e));                             // From item 0, all of them
    TRY(l_atom(ctx, L_SYM, &ibm, &a[0], e));                                    // The arguments stay ours
    TRY(l_atom(ctx, L_I64, &least, &a[1], e));                                  // In a loop l_drop them each time
    TRY(l_call(c, L_NAME("best"), a, 2, &v, e));                                // best[`IBM;20]
    TRY(l_unbox(ctx, v, L_F64, &px, e));                                        // px is a float column
    return printf("%lld %.*s %g\n", (long long)n, (int)m.len, text, px) < 0; }  // A text has no NUL at its end
```
```text
45 L is 42 30
```

**2. Read a table, columns without a copy.** `l_span` lends L's own memory. It
answers `L_COPY` for a column that is stored compressed, and always for symbols:
then `l_read` copies. Write both ways, as `col` does.
```c example
#include "frame.h"                                                              // main() is there
#include <stdlib.h>                                                             // malloc
static l_status col(l_ctx *ctx, l_val t, l_bytes name, l_type ty, size_t w,     // w: bytes of one item
                    l_slice *s, void **own, l_err *e) {                         // Free *own when done; it can be NULL
    l_val v; l_meta m; *own = NULL;                                             // The column's handle and facts
    TRY(l_field(ctx, t, name, &v, e));                                          // L_MISSING for a wrong name
    TRY(l_info(ctx, v, &m, e));                                                 // m.type tells the type if you don't know it
    l_status r = ty == L_SYM ? L_COPY : l_span(ctx, v, ty, s, NULL, e);         // A borrow, good until v is dropped
    if (r != L_COPY) return r;                                                  // Lent, or a real error such as L_TYPE
    if (!(*own = malloc(m.len * w + 1))) return L_LIMIT;                        // Room for a copy
    *s = L_SLICE(ty, *own, m.len);                                              // The same view, over the copy
    return l_read(ctx, v, 0, ty, m.len, *own, e); }                             // v stays alive: symbols point into it
static l_status run(l_ctx *ctx, l_conn *c, l_err *e) {                          // Called with an open connection
    l_val t; l_slice sym, px; void *a = NULL, *b = NULL; double sum = 0;        // A view and an owner for each column
    TRY(l_eval(c, L_STR("([]sym:`IBM`AMD`IBM;px:10 20 30f)"), &t, e));          // 0! first if it could be keyed
    l_status r = col(ctx, t, L_STR("sym"), L_SYM, sizeof(l_bytes), &sym, &a, e);// One l_bytes for each symbol
    if (!r) r = col(ctx, t, L_STR("px"), L_F64, sizeof(double), &px, &b, e);    // Eight bytes for each float
    if (r) { free(a); free(b); return r; }                                      // The first copy may be there already
    const l_bytes *s = sym.data; const double *p = px.data;                     // Read only
    for (size_t i = 0; i < px.len; i++) sum += p[i];                            // A null is NaN
    printf("%.*s %g\n", (int)s[1].len, (const char *)s[1].data, sum);           // A name has a length too
    free(a); free(b);                                                           // Not the memory of L
    return L_OK; }                                                              // l_parts gives all names and columns
```
```text
AMD 60
```

**A list of strings, or of anything.** `l_read` with `L_ANY` fills an `l_elem` for each
item, with no handle to drop: `kind`, `type`, `len`, and in `as` an atom's value or, for
a symbol's name and a vector's items, `as.data`. The pointers are good until the list is
dropped. Look at `kind` first: `as.data` is a pointer only for a vector or a symbol. Take
`l_item` for a vector whose `as.data` is NULL (compressed, or of symbols), a GUID atom and
what nests. `L_COPY` for the whole call means a list on disk, and `L_TYPE` for a list
means an older L: then take `l_item` for each. [`08_items.c`](examples/08_items.c) does it all.

**3. Send a table.** Build vectors, name them, and insert. `l_table`'s third number
is how many leading columns are keys. `set` in place of `insert` makes a new table.
```c example
#include "frame.h"                                                              // main() is there
static l_status run(l_ctx *ctx, l_conn *c, l_err *e) {                          // Called with an open connection
    l_bytes name = L_STR("deals"), sym[] = {L_STR("IBM"), L_STR("AMD")};        // Symbols
    int32_t day[] = {9497, L_NULL_DATE}; double px[] = {10.5, 20.25};           // Days since 2000.01.01 and a null; floats
    l_column f[] = {{L_STR("day"), 0}, {L_STR("sym"), 0}, {L_STR("px"), 0}};    // Name and value of each column
    l_val a[2], v; int64_t n;                                                   // insert takes a name and a table
    TRY(l_eval(c, L_STR("deals:([]day:0#0Nd;sym:0#`;px:0#0n)"), &v, e));        // Empty, with types
    TRY(l_array(ctx, L_SLICE(L_DATE, day, 2), L_NONE, &f[0].col, e));           // Copies two dates
    TRY(l_array(ctx, L_SLICE(L_SYM, sym, 2), L_NONE, &f[1].col, e));            // And two symbols
    TRY(l_array(ctx, L_SLICE(L_F64, px, 2), L_NONE, &f[2].col, e));             // And two floats
    TRY(l_table(ctx, f, 3, 0, &a[1], e));                                       // Three columns, no key
    TRY(l_atom(ctx, L_SYM, &name, &a[0], e));                                   // The table to add to
    TRY(l_call(c, L_NAME("insert"), a, 2, &v, e));                              // insert[`deals;table]
    TRY(l_eval(c, L_STR("exec count i from deals where null day"), &v, e));     // Ask for the null
    TRY(l_unbox(ctx, v, L_I64, &n, e));                                         // One row has it
    return printf("%lld\n", (long long)n) < 0; }                                // The arrays above were only read
```
```text
1
```

**4. Handle errors, set deadlines.** An error of L is `L_REMOTE` with L's text, and
the connection goes on. A missed `io_ms` is `L_TIMEOUT` and **closes** it; without
`io_ms` a reply may take for ever. After `L_TIMEOUT`, `L_CLOSED` or `L_IO` open a new
connection, and repeat only what may run twice: the server may have done it. While the server
works on a query, even one that you gave up, a login waits: at most `connect_ms`, 10 s if you
don't set it, then it is `L_TIMEOUT` too.
```c example
#include "frame.h"                                                              // main() is there
static l_status run(l_ctx *ctx, l_conn *c, l_err *e) {                          // Called with an open connection
    l_conn_opts to = L_TCP_OPTS(L_STR("127.0.0.1"), 5010);                      // A second connection, with deadlines
    to.connect_ms = 2000; to.io_ms = 300;                                       // For the login, and for each reply
    l_conn *d; l_val v; l_status s;                                             // v is only set on success
    s = l_eval(c, L_STR("1+`a"), &v, e);                                        // A wrong type in L
    printf("%s: %.*s\n", l_status_name(s), L_ERR_ARG(*e));                      // L's own text
    TRY(l_eval(c, L_STR("1+1"), &v, e));                                        // c still works
    TRY(l_open(ctx, &to, &d, e));                                               // to.user and to.pass are for a login
    s = l_eval(d, L_STR("{t:.z.p+0D00:00:01;while[.z.p<t]}[]"), &v, e);         // Takes a second
    printf("%s\n", l_status_name(s));                                           // The reply came too late
    s = l_eval(d, L_STR("1"), &v, e);                                           // d is closed now
    printf("%s\n", l_status_name(s));                                           // Open a new connection
    return l_close(d); }                                                        // The slow query goes on in the server and blocks all others
```
```text
L_REMOTE: type
L_TIMEOUT
L_CLOSED
```

**5. Async messages.** `l_send` doesn't wait for the server. `l_recv` takes what the
server sends to this connection; its timeout (`L_TIMEOUT`) does not close anything. A reply to
`l_eval` on the same connection means that the server has done all sent before it.
```c example
#include "frame.h"                                                              // main() is there
static l_status run(l_ctx *ctx, l_conn *c, l_err *e) {                          // Called with an open connection
    l_val v, x; int64_t i, n, sum = 0; l_status s;                              // x is one message
    TRY(l_eval(c, L_STR("twice:{(neg .z.w)2*x;}"), &v, e));                     // Answers with a message of its own
    for (i = 1; i <= 3; i++) {                                                  // Three requests without a wait
        TRY(l_atom(ctx, L_I64, &i, &x, e));                                     // The argument
        TRY(l_send(c, L_STR("twice"), &x, 1, e));                               // L_STR here, not L_NAME
        TRY(l_drop(ctx, x)); }                                                  // It is written: free it. An error in twice shows on the server only
    for (i = 0; i < 3; i++) {                                                   // Three answers
        TRY(l_recv(c, 5000, &x, e));                                            // Up to 5 s; 0 would wait for ever
        TRY(l_unbox(ctx, x, L_I64, &n, e));                                     // In the order of sending
        TRY(l_drop(ctx, x)); sum += n; }                                        // Each message is ours to free
    s = l_recv(c, L_NO_WAIT, &x, e);                                            // Look, don't wait
    printf("%lld %s\n", (long long)sum, l_status_name(s));                      // L_AGAIN: nothing there
    return L_OK; }                                                              // To wait in poll(), take the descriptor from l_sock, after such a look
```
```text
12 L_AGAIN
```

**6. Several threads.** One context and one connection for each thread. Another
thread's context answers `L_THREAD`, and a lock doesn't change that.
```c example
#include "frame.h"                                                              // main() connects too, which does no harm
#include <pthread.h>                                                            // Threads
static void *work(void *arg) {                                                  // A whole client
    int64_t *n = arg; l_err e; l_val v; l_ctx *ctx; l_conn *c;                  // n: where the answer goes
    l_opts o = L_CLIENT_OPTS;                                                   // Its own context
    l_conn_opts to = L_TCP_OPTS(L_STR("127.0.0.1"), 5010);                      // And connection
    if (l_start(&o, &ctx, &e)) return "no start";                               // This thread is the owner
    l_status s = l_open(ctx, &to, &c, &e);                                      // Report e as main() does
    if (!s) s = l_eval(c, L_STR("sum til 1000"), &v, &e);                       // All threads at once
    if (!s) s = l_unbox(ctx, v, L_I64, n, &e);                                  // Out of L's hands
    return l_stop(ctx) || s ? "failed" : NULL; }                                // Stopped by the thread that started it
static l_status run(l_ctx *ctx, l_conn *c, l_err *e) {                          // Four clients
    pthread_t t[4]; int64_t n[4] = {0}, sum = 0; void *bad[4];                  // A place for each answer
    for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, work, &n[i]);       // Start
    for (int i = 0; i < 4; i++) pthread_join(t[i], &bad[i]), sum += n[i];       // Wait for each
    for (int i = 0; i < 4; i++) if (bad[i]) return L_IO;                        // One of them failed
    return printf("%lld\n", (long long)sum) < 0; }                              // 4 times 499500
```
```text
1998000
```

**7. Run L in your program.** Link `libembedl`: `L_PROVIDER=embedl sh run.sh task.c`.
A second start is `L_BUSY`, one after a stop `L_CLOSED`: a stop is final. A start that
failed says why, and can be tried again.
```c example embedl
#include <l.h>                                                                  // The same header
#include <stdio.h>                                                              // printf
int main(void) {                                                                // No server is needed
    l_opts o = L_EMBED_OPTS; o.workers = 2;                                     // 0 would take one worker for each core, at most 48
    l_conn_opts host = L_HOST_OPTS;                                             // The L in this process
    l_ctx *ctx; l_conn *c; l_val f, x, v; l_err e = {0}; double r = 0;          // f will be a function
    int64_t n[] = {1, 2, 3, 4};                                                 // Data of this program
    l_status s = l_start(&o, &ctx, &e);                                         // Stay on this thread from here on
    if (s) return fprintf(stderr, "%.*s\n", L_ERR_ARG(e)), 1;                   // No context: nothing to stop
    s = l_open(ctx, &host, &c, &e);                                             // Eval and call work as with a server
    if (!s) s = l_eval(c, L_STR("{avg x*x}"), &f, &e);                          // A function is a value
    if (!s) s = l_array(ctx, L_SLICE(L_I64, n, 4), L_NONE, &x, &e);             // Its argument
    if (!s) s = l_call(c, L_FN(f), &x, 1, &v, &e);                              // L_FN works here, not over a network
    if (!s) s = l_unbox(ctx, v, L_F64, &r, &e);                                 // avg gives a float
    printf("%s %g\n", l_status_name(s), r);                                     // An error of L is L_ENGINE here
    return l_stop(ctx) || s; }                                                  // L_HOST has no l_send and l_recv
```
```text
L_OK 7.5
```

**8. Write a plugin**, a function for L in C. Its arguments are lent: don't drop
them. `*out` must be a value that you made. A text in `err` becomes L's error. If L has
a function of that name already, such as `ema`, bind yours as `.my.ema:`.
```c clip.c
#include <l.h>                                                                  // No library to link: L supplies the calls
#include <string.h>                                                             // memcpy
typedef struct { l_ctx *ctx; l_val x; double top; } job;                        // What the filler needs
static l_status fail(l_err *err, const char *text) {                            // Less than 256 bytes
    return memcpy(err->message, text, err->len = strlen(text)), L_TYPE; }       // The status is any but L_OK
static l_status fill(void *data, size_t n, void *user, l_err *err) {            // Writes the result in L's memory
    job *j = user; double *o = data;                                            // n zeroed floats
    l_status s = l_read(j->ctx, j->x, 0, L_F64, n, o, err);                     // Copies, and unpacks if need be
    for (size_t i = 0; !s && i < n; i++) if (o[i] > j->top) o[i] = j->top;      // The work
    return s; }                                                                 // Keep no pointer to data
L_ABI()                                                                         // Once in each plugin
L_PLUGIN(clip) {                                                                // Has ctx, args, len, out and err
    job j = {ctx, args[1], 0}; l_meta m; l_status s;                            // clip[top;x]
    if ((s = l_unbox(ctx, args[0], L_F64, &j.top, err)) ||                      // L_TYPE unless it is a float
        (s = l_info(ctx, j.x, &m, err))) return s;                              // Look before you read
    if (m.kind != L_VECTOR || m.type != L_F64)                                  // Refuse what you can't do
        return fail(err, "clip: x must be a float vector");                     // An empty one is fine
    s = l_fill(ctx, L_F64, m.len, L_NONE, fill, &j, out, err);                  // Makes a vector through fill
    if (s && *out) l_drop(ctx, *out), *out = 0;                                 // l_fill can leave one behind
    return s; }                                                                 // With peach, several threads run this at once
```
```sh example
cc -O3 -fPIC -shared -fvisibility=hidden -Isdk/include clip.c -o clip.so        # On macOS add -undefined dynamic_lookup
cat > clip.q <<'Q'                                                              # Load it, on macOS from clip.so as well
clip:`:./clip 2:(`clip;2)                                                       / The path has no .so; 2 is the number of arguments
show clip[2.5;1 2 3 4f]                                                         / Call it like any function
show .[clip;(2.5;`a`b);{"error ",x}]                                            / The text from err
Q
./l clip.q -q < /dev/null                                                       # L runs the script and ends
```
```text
1 2 2.5 2.5
"error clip: x must be a float vector"
```

**9. Watch a socket or pipe** from L's loop (a feed handler), split work over L's threads
(`l_pfor`), fill a vector in parts (`l_build`): start from
[06_feed.c](https://github.com/l-labs/l-sdk/blob/main/ffi/c/examples/06_feed.c),
[04_fuse.c](https://github.com/l-labs/l-sdk/blob/main/ffi/c/examples/04_fuse.c)
and [05_build.c](https://github.com/l-labs/l-sdk/blob/main/ffi/c/examples/05_build.c).

## Rules that people break

- Every value that a call gives you is yours: `l_drop` it in a loop. Inputs stay yours.
- `L_NAME("f")` and `L_STR("f")` take literals only. At run time use
  `L_BYTES(p, n)`, and `(l_target){L_BYTES(p, n), 0}` for `l_call`.
- A span ends when its value is dropped. The bytes of a symbol belong to the vector,
  and everything in an `l_elem` to the list.
- The thread that called `l_start` makes, drops, queries and stops. Other threads may
  only `l_info`, `l_unbox`, `l_span` (a borrow), `l_read` and `l_write`.
- `l_stop` and `l_close` once each. Values outlive the connection, not the context.
- After `fork` start a new client context in the child. If the parent had an embedded L,
  a new embedded one gives `L_CLOSED` there.
- Dates count days, timestamps nanoseconds, from 2000.01.01. Unix time is
  10957 days, or 946684800 seconds, more. Nulls: `L_NULL_` and the type; a float's is
  NaN, and `L_NULL_F64` needs `#include <math.h>`.

## Types

`l_info` gives `kind`, `type` and `len`. The kinds: `L_ATOM` (read it with `l_unbox`; its
`len` is 1), `L_VECTOR` (`l_span`, `l_read`), `L_LIST` (`l_read` with `L_ANY`, `l_item`), `L_DICT`, `L_TABLE`, `L_KEYED` (a table with a
key) and `L_OTHER` (functions, for example). Kind `L_ATOM` with type 0 means no value.

| L | `type` | C |
|---|---|---|
| boolean, char | `L_BOOL`, `L_CHAR` | `uint8_t` |
| short, int, long | `L_I16`, `L_I32`, `L_I64` | `int16_t`, `int32_t`, `int64_t` |
| real, float | `L_F32`, `L_F64` | `float`, `double` |
| symbol | `L_SYM` | `l_bytes` |
| timestamp, timespan | `L_TIMESTAMP`, `L_TIMESPAN` | `int64_t` |
| date, month, minute, second, time | `L_DATE`, `L_MONTH`, `L_MINUTE`, .. | `int32_t` |

## Errors

| You see | Cure |
|---|---|
| `L_IO: IPC socket or framing failure` at the start | No server on that port, or no such host: start L with `-p`. `l.log` tells whether the port was taken |
| `L_TYPE` from `l_unbox`, `l_span`, `l_read` | Ask `l_info` for the kind and type; cast in L (`"f"$x`) |
| `L_COPY` | Not lendable: `l_read`; from `l_read` with `L_ANY`: `l_item` |
| `L_REMOTE: NAME` | L doesn't know that name, or you assign to one of L's own, such as `ema` |
| `L_REMOTE: assign` | You assign to one of L's own names, such as `fills`: take another or `.my.fills` |
| `L_UNSUPPORTED: the value is or holds a function: IPC carries data only` | The answer is a function, or the source isn't complete (`1+`). End the source with `;` if you need no answer |
| `L_THREAD` | Wrong thread: a context for each thread |
| `L_CLOSED` | A deadline or the server closed the connection: open a new one. From `l_start`: L was stopped in this process before |
| `L_UNSUPPORTED` from `l_start` | `L_EMBED_OPTS` needs `-lembedl` |
| ``undefined reference to `l_start'`` | `-L"$L_LIB_DIR"` is missing: `-ll` found another library |
| `error while loading shared libraries: libl.so.5` | Link with the `-rpath` of `run.sh` |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | Take a newer release |
| `ffi:abi-version` | The plugin was compiled with an older `l.h`: compile it again |
| `upgrade`, from `2:` | The plugin was compiled with a newer `l.h`: take a newer L |

## Limits

Eight arguments a call. An error's text is cut at 256 bytes. Functions don't cross a
network. A plugin in the L executable can't open a connection to another process.

## Probes

`libl`, `libembedl` and L have probes that a tracer can watch in a running program.
On Linux x86-64, with root and [ltrace](https://github.com/l-labs/ltrace) 0.4.1 or newer,
`sudo ./ltrace PID calls.bt 10` times each SDK call and `sudo ./ltrace PID leak 10`
finds large values that are never dropped. `calls.bt` and how to read the tables:
[tracing guide](https://github.com/l-labs/l-sdk/blob/main/docs/guides/Tracing.md).

## More

[Every call, with an example](https://github.com/l-labs/l-sdk/blob/main/docs/SDK.md#api-every-call-and-every-name) ·
[`l.h`](https://github.com/l-labs/l-sdk/blob/main/ffi/c/l.h) ·
[examples](https://github.com/l-labs/l-sdk/tree/main/ffi/c/examples)
