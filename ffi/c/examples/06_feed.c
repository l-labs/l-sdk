                                                                                // Build with cc -O3 -fPIC -shared -fvisibility=hidden -I .. 06_feed.c -o 06_feed.so
                                                                                // On macOS add -undefined dynamic_lookup. Run l 06_feed.q -q
                                                                                // The watch survives the plugin call. Each firing borrows a fresh context.
                                                                                // Keep partial lines in arg. L releases it once when the watch ends.
#include <l.h>                                                                  // the SDK: l_ctx, l_val, l_open, L_WATCH_OPTS
#include <errno.h>                                                              // errno: EAGAIN and EINTR after read
#include <signal.h>                                                             // kill ends a writer that nobody reads any more
#include <stdio.h>                                                              // snprintf, which writes the exchange's tape
#include <stdlib.h>                                                             // malloc, calloc, free, strtod, strtoll
#include <string.h>                                                             // memchr frames lines, memmove keeps the tail
#include <sys/socket.h>                                                         // socketpair: the feed's two ends
#include <sys/wait.h>                                                           // waitpid reaps the forked writer
#include <unistd.h>                                                             // read, write, close, fork, _exit
L_ABI()                                                                         // once per plugin: exports l_abi, the ABI this was built for
enum { CAP = 4096, ROWS = 256 };                                                // CAP: buffer bytes; ROWS: most rows in one upd call
typedef struct {                                                                // the watch's state: lives in arg across calls
    pid_t writer;                                                               // the forked exchange, reaped in release
    size_t len;                                                                 // bytes of a partial line kept in buf
    char buf[CAP];                                                              // bytes not yet framed; a line may span reads
} feed;                                                                         // calloc'd in feed[], freed in release
                                                                                // One batch: up to ROWS whole lines of "SYM PRICE SIZE\n" from buf, as
                                                                                // three columns, into L's upd.  Returns the bytes consumed.
static size_t frame(feed *f, l_ctx *ctx, l_conn *host, l_status *status,        // frame: buf's whole lines into one upd call
                    l_err *err)                                                 //   err carries the message of a failing status
{                                                                               // the batch's columns live on this stack frame
    l_bytes sym[ROWS];                                                          // symbols point into buf: copied by l_array
    double price[ROWS];                                                         // the price column
    int64_t size[ROWS];                                                         // the size column
    size_t n = 0, used = 0;                                                     // n rows framed, used bytes consumed
    char *end;                                                                  // the newline that ends the current line
    while (n < ROWS && (end = memchr(f->buf + used, '\n', f->len - used))) {    // stop at ROWS, or when no whole line is left
        char *line = f->buf + used, *cut = memchr(line, ' ', end - line);       // line starts at used; cut is the space after SYM
        if (!cut) cut = end;                                                    // no space: the whole line is the symbol
        sym[n] = L_BYTES(line, cut - line);                                     // SYM: the bytes before the first space
        price[n] = strtod(cut, &cut);                                           // PRICE: strtod skips the space, cut moves past it
        size[n] = strtoll(cut, NULL, 10);                                       // SIZE: the rest of the line
        used = end + 1 - f->buf, ++n;                                           // step past the newline; one more row
    }                                                                           // ROWS lines are taken, or what is left has no newline
    if (!n) return 0;                                                           // no whole line yet: wait for more bytes
    l_val cols[3];                                                              // sym, price, size: the three columns upd takes
    *status = l_array(ctx, L_SLICE(L_SYM, sym, n), L_NONE, &cols[0], err);      // the symbols, as an L symbol vector
    if (*status == L_OK)                                                        // each step runs only while all is well
        *status = l_array(ctx, L_SLICE(L_F64, price, n), L_NONE, &cols[1], err);// the prices, as an L float vector
    if (*status == L_OK)                                                        // again only if all is well so far
        *status = l_array(ctx, L_SLICE(L_I64, size, n), L_NONE, &cols[2], err); // the sizes, as an L long vector
    l_val done;                                                                 // upd's answer: unused, freed with ctx
    if (*status == L_OK)                                                        // call upd only if all three columns were made
        *status = l_call(host, L_NAME("upd"), cols, 3, &done, err);             // upd[sym;price;size], in-process on the host conn
    return used;                                                                // the values die with ctx at return
}                                                                               // zero tells on_ready to wait for more
static l_status on_ready(l_ctx *ctx, l_conn *host, int fd, void *arg,           // on_ready: L's loop calls it when fd is readable
                         l_err *err)                                            //   err carries the message of a failing status
{                                                                               // runs on the interpreter thread: no locks needed
    feed *f = arg;                                                              // the state given to L_WATCH_OPTS
    if (f->len == CAP) return L_LIMIT;                                          // a line longer than buf: read would say 0, as at the end
    ssize_t got = read(fd, f->buf + f->len, CAP - f->len);                      // append after any partial line already held
    if (got < 0) return errno == EAGAIN || errno == EINTR ? L_AGAIN : L_IO;     // nothing to read yet keeps the watch; else end it
    if (got == 0) {                                                             // the writer hung up: tell L, then end
        l_val done;                                                             // fin's answer: unused
        l_status status = l_call(host, L_NAME("fin"), NULL, 0, &done, err);     // fin[] checks the table and prints the verdict
        return status == L_OK ? L_CLOSED : status;                              // L_CLOSED: L closes fd and calls release
    }                                                                           // got > 0 from here on
    f->len += (size_t)got;                                                      // the new bytes join the held ones
    l_status status = L_OK;                                                     // stays L_OK when no whole line has arrived
    for (size_t used; status == L_OK && (used = frame(f, ctx, host, &status,    // frame batches until none is left or one fails
                                                      err));) {                 //   frame returns 0 when no whole line remains
        f->len -= used;                                                         // drop the consumed bytes
        memmove(f->buf, f->buf + used, f->len);                                 // slide the partial line to the front of buf
    }                                                                           // next batch
    return status;                                                              // an upd error ends the feed, printed
}                                                                               // L_OK keeps the watch for the next bytes
static void release(void *arg)                                                  // once, after the last on_ready
{                                                                               // L calls it on the interpreter thread
    feed *f = arg;                                                              // the state given to L_WATCH_OPTS
    kill(f->writer, SIGKILL);                                                   // after an early end it may still write: do not wait for that
    waitpid(f->writer, NULL, 0);                                                // reap the exchange so it leaves no zombie
    free(f);                                                                    // the state's last use
}                                                                               // L may still close the descriptor after this
                                                                                // feed[n]: start an exchange that writes n trades, and watch it.
L_PLUGIN(feed)                                                                  // L loads it with `:./06_feed 2:(`feed;1)
{                                                                               // ctx, args, len, out and err come from L_PLUGIN
    (void)len;                                                                  // one argument, as the 2: call declares
    int64_t n;                                                                  // how many trades to write
    l_status status = l_unbox(ctx, args[0], L_I64, &n, err);                    // n from L's long atom, else an error
    if (status != L_OK) return status;                                          // not a long: the error goes back to L
                                                                                // The exchange's tape, made before the fork: the child only writes.
    static const char *const syms[] = {"AAPL", "MSFT", "IBM"};                  // the symbols the trades cycle through
    size_t cap = (size_t)(n > 0 ? n : 0) * 32 + 1, at = 0;                      // 32 bytes a line is ample; +1 for snprintf's nul
    char *tape = malloc(cap);                                                   // the whole tape in one buffer
    feed *f = calloc(1, sizeof *f);                                             // zeroed: len 0, no partial line yet
    int pair[2];                                                                // [0] L watches, [1] the exchange writes
    if (!tape || !f || socketpair(AF_UNIX, SOCK_STREAM, 0, pair)) {             // any failure: free what was made, report it
        free(tape), free(f);                                                    // free(NULL) is harmless
        return L_IO;                                                            // an I/O error to L
    }                                                                           // both ends of the pair are open, tape and f are ours
    for (int64_t i = 0; i < n; ++i)                                             // one line per trade
        at += (size_t)snprintf(tape + at, cap - at, "%s %.2f %lld\n",           // "SYM PRICE SIZE\n" appended at at
                               syms[i % 3], 100 + (i % 7) * 0.25,               //   sym cycles; price steps 0.25, repeats every 7
                               (long long)(i + 1));                             //   size counts 1..n, so L can check the order
                                                                                // The exchange writes in 1000-byte pieces, so lines arrive split.
    if (!(f->writer = fork())) {                                                // child: the exchange; the parent gets its pid
        close(pair[0]);                                                         // the child only writes: drop L's end
        for (size_t off = 0; off < at; off += 1000)                             // 1000 bytes a write
            if (write(pair[1], tape + off, at - off < 1000 ? at - off : 1000)   // the last piece may be shorter
                < 0) _exit(1);                                                  //   a failed write ends the child with 1
        _exit(0);                                                               // exit closes pair[1]: L reads end of stream
    }                                                                           // only the parent goes on
    free(tape);                                                                 // the parent never needs the tape
    if (f->writer < 0) {                                                        // fork failed
        close(pair[0]), close(pair[1]), free(f);                                // nothing is watched yet: close both ends
        return L_IO;                                                            // report it to L
    }                                                                           // from here on a child is writing to pair[1]
    close(pair[1]);                                                             // the parent only reads: drop the writer's end
    l_conn_opts watch = L_WATCH_OPTS(pair[0], on_ready, f, release);            // watch pair[0]: on_ready reads it, f is its arg
    l_conn *conn;                                                               // the watch's handle, freed when this call returns
    status = l_open(ctx, &watch, &conn, err);                                   // on success L owns fd and f
    if (status != L_OK) {                                                       // fd and f are still ours
        close(pair[0]);                                                         // close the fd ourselves
        release(f);                                                             // reap the writer and free f
        return status;                                                          // the failure goes to L
    }                                                                           // L owns pair[0] and f now; release will free them
    int64_t fd = pair[0];                                                       // l_atom wants an int64
    return l_atom(ctx, L_I64, &fd, out, err);                                   // L gets the watched fd back, as a long
}                                                                               // the watch goes on after this return, in L's own loop
