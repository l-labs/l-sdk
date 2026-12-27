// A feedhandler in C: from source.py to tick.q.
//   cc -O3 -std=c99 -I ../../../ffi/c feed.c -L"$L_LIB_DIR" -ll -pthread
//      -Wl,-rpath,"$L_LIB_DIR" -o feed
//   ./feed [SOURCE [TICK [BATCH]]]     ./feed 127.0.0.1:6000 127.0.0.1:5010
// It sends batches of at most BATCH rows (10000), as columns, and goes on by
// itself when either side comes back. SIGINT or SIGTERM ends it: it then sends
// what it has, waits for the tickerplant's answer and exits with status 0.
// ../README.md describes the record and says what is promised.
#define _POSIX_C_SOURCE 200809L                                                 // poll, getaddrinfo and clock_gettime, beside C99
#include <l.h>                                                                  // the L SDK
#include <errno.h>                                                              // EINTR, EAGAIN, EINPROGRESS
#include <fcntl.h>                                                              // a socket that never waits by itself
#include <netdb.h>                                                              // getaddrinfo, for names and numbers
#include <poll.h>                                                               // waits for the source, with a limit
#include <signal.h>                                                             // sigaction
#include <stdarg.h>                                                             // for say
#include <stdio.h>                                                              // output
#include <stdlib.h>                                                             // atoi
#include <string.h>                                                             // memcpy, memmove, strrchr
#include <sys/socket.h>                                                         // the source speaks plain TCP
#include <time.h>                                                               // the clock for pauses and the rate
#include <unistd.h>                                                             // read, write, close
enum { MOST = 65536, REC = 48, BYTES = 1 << 18 };                               // largest BATCH, bytes of a record, read buffer
#define WAIT 0.010                                                              // seconds that a row may wait for its batch to fill
#define ACK 0.250                                                               // seconds between two questions to the tickerplant
#define SILENCE 5.0                                                             // the source sends something every second
#define TRY(call) do { l_status s_ = call; if (s_) return s_; } while (0)       // leave a function with the call's error
typedef enum { STOP, SOURCE, TICK, FATAL } end;                                 // why a part of the work ended
typedef struct {                                                                // the rows of one table that wait to be sent
    const char *name;                                                           // trade or quote
    size_t len;                                                                 // rows in it
    int64_t seq[MOST], time[MOST], m[MOST], n[MOST];                            // number, nanoseconds, first and second size
    double p[MOST], q[MOST];                                                    // first and second price
    char text[MOST][8];                                                         // the symbols' letters
    l_bytes sym[MOST];                                                          // each points into text
} table;                                                                        // as columns, because L wants them so
static table trade = {.name = "trade"}, quote = {.name = "quote"};              // static: too large for the stack
static unsigned char buf[BYTES];                                                // what was read; the last record may be cut
static size_t have;                                                             // bytes in buf
static size_t most = 10000;                                                     // rows in a batch, both tables together
static int64_t taken, sent, acked, rows;                                        // last number framed, sent, acknowledged; rows of this run
static double pause_s = 0.1, asked, shown;                                      // next pause; time of the last question and line
static volatile sig_atomic_t stop;                                              // set by a signal, looked at between two steps
static char why[400];                                                           // the reason for the latest trouble
static l_err err;                                                               // L's own text for it

static void on_signal(int sig) {                                                // SIGINT and SIGTERM
    (void)sig;                                                                  // both mean the same here
    stop = 1;                                                                   // the loops end when their present step is done
}                                                                               // nothing else is safe in a signal handler

static double now(void) {                                                       // seconds on a clock that never jumps
    struct timespec t;                                                          // seconds and nanoseconds
    clock_gettime(CLOCK_MONOTONIC, &t);                                         // can't fail with this clock
    return t.tv_sec + t.tv_nsec * 1e-9;                                         // as one number
}                                                                               // only differences mean anything

static void say(const char *fmt, ...) {                                         // one line of output, at once
    va_list a;                                                                  // printf's arguments
    fputs("feed: ", stdout);                                                    // tells it from the other programs
    va_start(a, fmt), vprintf(fmt, a), va_end(a);                               // the text itself
    putchar('\n'), fflush(stdout);                                              // also when stdout is a file
}                                                                               // used for the log as well as for the rate

static void nap(const char *side) {                                             // between two attempts to connect
    if (stop) return;                                                           // no further attempt
    say("%s: %s; again in %.1f s", side, why, pause_s);                         // one line for each attempt
    for (double end = now() + pause_s; !stop && now() < end;)                   // a signal ends it early
        poll(NULL, 0, 20);                                                      // in small steps
    pause_s = pause_s < 2.5 ? 2 * pause_s : 5;                                  // twice as long next time, at most five seconds
}                                                                               // ack makes it short again

static l_status lost(l_status s) {                                              // keep L's text, as nap prints it
    snprintf(why, sizeof why, "%s: %.*s", l_status_name(s), L_ERR_ARG(err));    // the name and the message
    return s;                                                                   // so that a caller can return it
}                                                                               // err is overwritten by the next call

static int split(const char *address, char host[256]) {                         // HOST:PORT into its parts
    const char *colon = strrchr(address, ':');                                  // the last one, so ::1:6000 works too
    size_t n = colon ? (size_t)(colon - address) : 256;                         // length of the host
    if (n > 255) return 0;                                                      // no port, or no such host
    memcpy(host, address, n), host[n] = 0;                                      // as a C string
    return atoi(colon + 1);                                                     // 0 is refused by both users
}                                                                               // the port is the result

static int dial(const char *address) {                                          // connect to the source and ask for rows
    char host[256];                                                             // for getaddrinfo
    struct addrinfo hint = {.ai_socktype = SOCK_STREAM}, *to;                   // TCP, any family
    split(address, host);                                                       // main has checked it
    int bad = getaddrinfo(host, strrchr(address, ':') + 1, &hint, &to);         // numbers need no lookup
    if (bad) return snprintf(why, sizeof why, "%s", gai_strerror(bad)), -1;     // perhaps the name server is away
    int fd = -1, e = EHOSTUNREACH;                                              // e: the latest attempt's error
    for (struct addrinfo *a = to; e && a && !stop; a = a->ai_next) {            // localhost may be ::1 and 127.0.0.1: try each
        if (fd >= 0) close(fd);                                                 // of the address before
        fd = socket(a->ai_family, a->ai_socktype, 0), e = 0;                    // no error so far
        if (fd < 0) { e = errno; continue; }                                    // this machine may not know the family
        socklen_t n = sizeof e;                                                 // for getsockopt
        struct pollfd p = {fd, POLLOUT, 0};                                     // writable means decided
        fcntl(fd, F_SETFL, O_NONBLOCK);                                         // connect and read return at once
        if (connect(fd, a->ai_addr, a->ai_addrlen)) e = errno;                  // usually under way now
        if (e == EINPROGRESS && poll(&p, 1, 2000) < 1) e = ETIMEDOUT;           // two seconds are enough
        else if (e == EINPROGRESS)                                              // decided
            getsockopt(fd, SOL_SOCKET, SO_ERROR, &e, &n);                       // 0 if connected
    }                                                                           // e is 0 at the first address that answers
    freeaddrinfo(to);                                                           // its last use
    int64_t ask = sent + 1;                                                     // the first row that the tickerplant lacks
    if (!e && write(fd, &ask, 8) != 8) e = errno;                               // little-endian, as this machine is
    if (!e) return have = 0, taken = sent, fd;                                  // a new stream: forget the old one's bytes
    snprintf(why, sizeof why, "%s", strerror(e));                               // for nap
    if (fd >= 0) close(fd);                                                     // of the last address
    return -1;                                                                  // the caller tries again
}                                                                               // rows come as fast as they are read
static l_status send_table(l_ctx *ctx, l_conn *conn, table *t) {                // one table's part of a batch
    size_t n = t->len;                                                          // rows
    int two = t == &quote;                                                      // a quote has two prices and two sizes
    l_slice col[7] = {L_SLICE(L_I64, t->seq, n),                                // the order of tick.q's schemas
                      L_SLICE(L_TIMESTAMP, t->time, n),                         // nanoseconds since 2000-01-01, as L keeps them
                      L_SLICE(L_SYM, t->sym, n),                                // names; L keeps each one once
                      L_SLICE(L_F64, t->p, n)};                                 // price, or bid
    int k = 4;                                                                  // columns so far
    if (two) col[k++] = L_SLICE(L_F64, t->q, n);                                // ask
    col[k++] = L_SLICE(L_I64, t->m, n);                                         // size, or size at the bid
    if (two) col[k++] = L_SLICE(L_I64, t->n, n);                                // size at the ask
    l_val v[7] = {0}, arg[2] = {0};                                             // 0: not made; l_drop accepts it
    l_bytes name = L_BYTES(t->name, strlen(t->name));                           // the table's name
    l_status s = l_atom(ctx, L_SYM, &name, &arg[0], &err);                      // as a symbol
    for (int i = 0; !s && i < k; i++)                                           // each column
        s = l_array(ctx, col[i], L_NONE, &v[i], &err);                          // copied into L's own memory
    if (!s) s = l_list(ctx, v, k, &arg[1], &err);                               // one list of columns
    if (!s) s = l_send(conn, L_STR(".u.upd"), arg, 2, &err);                    // no answer; waits only while the socket is full
    for (int i = 0; i < k; i++) l_drop(ctx, v[i]);                              // this program runs for days: free everything
    l_drop(ctx, arg[0]), l_drop(ctx, arg[1]);                                   // the message has left
    t->len = 0;                                                                 // room for the next batch
    return s ? lost(s) : L_OK;                                                  // an error means that the connection has gone
}                                                                               // t's arrays are free again

static l_status flush(l_ctx *ctx, l_conn *conn) {                               // send the batch
    if (trade.len) TRY(send_table(ctx, conn, &trade));                          // an empty message helps nobody
    if (quote.len) TRY(send_table(ctx, conn, &quote));                          // the tickerplant cares only for order within a table
    sent = taken;                                                               // both parts are on their way
    return L_OK;                                                                // not yet proof of arrival: that is ack's part
}                                                                               // on an error sent stays, and the rows are asked for again

static l_status ack(l_ctx *ctx, l_conn *conn, int64_t upto) {                   // ask what has arrived; upto 0 changes nothing
    l_val n, v;                                                                 // the question and the answer
    int64_t last = 0;                                                           // a row number
    l_status s = l_atom(ctx, L_I64, &upto, &n, &err);                           // as a long
    if (s) return lost(s);                                                      // out of memory
    s = l_call(conn, L_NAME(".u.ack"), &n, 1, &v, &err);                        // it is behind every batch, so it answers for them
    l_drop(ctx, n);                                                             // sent or not
    if (s) return lost(s);                                                      // L_REMOTE: a batch was refused
    s = l_unbox(ctx, v, L_I64, &last, &err);                                    // the number that a restart would go on from
    l_drop(ctx, v);                                                             // read
    if (s) return lost(s);                                                      // not this tickerplant
    if (upto) rows += last - acked;                                             // at the start it only tells where to begin
    acked = last, asked = now(), pause_s = 0.1;                                 // both sides work: the next pause is short
    return L_OK;                                                                // nothing up to acked is ever sent again
}                                                                               // every ACK seconds while rows flow

static void report(void) {                                                      // once a second
    static int64_t base;                                                        // rows at the last line
    double t = now() - shown;                                                   // seconds since then
    if (t < 1) return;                                                          // not after every batch
    say("%lld rows, %.0f rows/s, last acknowledged %lld", (long long)rows,      // rows of this run
        (rows - base) / t, (long long)acked);                                   // and the pace since the last line
    base = rows, shown = now();                                                 // for the next line
}                                                                               // acknowledged rows only

static end frame(l_ctx *ctx, l_conn *conn, int *fresh) {                        // records in buf into the tables
    size_t at = 0;                                                              // bytes done
    end done = STOP;                                                            // here: no trouble
    for (; !done && have - at >= REC; at += REC) {                              // whole records only
        const unsigned char *r = buf + at;                                      // kind, symbol, number, time, prices, sizes
        int64_t seq;                                                            // the record's number
        int32_t size[2];                                                        // 32 bits each on the wire
        int beat = r[0] == 'H';                                                 // a heartbeat repeats the last row's number
        memcpy(&seq, r + 8, 8);                                                 // r may be unaligned
        if (!beat && r[0] != 'T' && r[0] != 'Q') {                              // never guess what it means
            snprintf(why, sizeof why, "row %lld is of unknown kind 0x%02x",     // it may be no letter at all
                     (long long)taken + 1, r[0]);                               // the row that must come here
            done = SOURCE;                                                      // ask for this row again
            break;                                                              // what came before it is good
        }                                                                       // a trade, a quote or a heartbeat
        if (seq != taken + !beat) {                                             // a row is missing, or comes twice
            done = *fresh && seq > taken ? FATAL : SOURCE;                      // at the start: the source has lost rows for good
            snprintf(why, sizeof why, done == FATAL                             // no use in asking for them again
                     ? "the source has no row %lld any more"                    // a person has to know
                     : "the numbers jump after row %lld",                       // asking again helps
                     (long long)(done == FATAL ? taken + 1 : taken));           // the row that lacks, or the last good one
            break;                                                              // what came before it is good
        }                                                                       // the numbers fit
        *fresh = 0;                                                             // this connection has given what was asked for
        if (beat) continue;                                                     // it carries no row
        table *t = r[0] == 'T' ? &trade : &quote;                               // one of the two, as checked above
        size_t i = t->len++;                                                    // the next free place
        t->seq[i] = taken = seq;                                                // one column after the other
        memcpy(&t->time[i], r + 16, 8);                                         // nanoseconds
        memcpy(&t->p[i], r + 24, 8);                                            // price or bid
        memcpy(&t->q[i], r + 32, 8);                                            // ask; 0 in a trade
        memcpy(size, r + 40, 8);                                                // both at once
        t->m[i] = size[0], t->n[i] = size[1];                                   // the tables hold longs
        memcpy(t->text[i], r + 1, 7);                                           // filled up with zero bytes; the eighth is always 0
        t->sym[i] = L_BYTES(t->text[i], strlen(t->text[i]));                    // L wants the length
        if (trade.len + quote.len == most)                                      // the batch is full
            if (flush(ctx, conn)) done = TICK;                                  // nothing is read while this waits
    }                                                                           // at counts whole records
    memmove(buf, buf + at, have -= at);                                         // the cut record moves to the front
    return done;                                                                // STOP: read on
}                                                                               // whole batches have left; a rest waits in the tables

static end pump(l_ctx *ctx, l_conn *conn, int fd) {                             // move rows until something ends
    double heard = now(), first = 0;                                            // last bytes from the source; the batch's first row
    int fresh = 1;                                                              // no row has come on this connection
    end done = STOP;                                                            // the reason to end
    while (!stop && !done) {                                                    // the normal end is a signal
        struct pollfd p = {fd, POLLIN, 0};                                      // the only descriptor to wait for
        size_t held = trade.len + quote.len;                                    // rows that wait
        ssize_t got = -1;                                                       // nothing read yet
        errno = EAGAIN;                                                         // as a read says when nothing is there
        if (poll(&p, 1, held ? 2 : 50) > 0)                                     // shorter while rows wait
            got = read(fd, buf + have, sizeof buf - have);                      // never 0 bytes of room: frame leaves less than one record
        if (got > 0) {                                                          // rows, or a heartbeat
            have += got, heard = now();                                         // the source lives
            done = frame(ctx, conn, &fresh);                                    // sends each full batch
        } else if (!got) {                                                      // an orderly end
            done = SOURCE, strcpy(why, "closed the connection");                // connect again
        } else if (errno != EAGAIN && errno != EINTR) {                         // a broken line
            done = SOURCE, snprintf(why, sizeof why, "%s", strerror(errno));    // connect again
        } else if (now() - heard > SILENCE) {                                   // not even a heartbeat
            done = SOURCE, strcpy(why, "silent");                               // a dead line looks like this
        }                                                                       // whatever it was, the rows in the tables are good
        if (!held) first = now();                                               // the clock runs from a batch's first row
        if (done != TICK && trade.len + quote.len &&                            // rows wait
            (done || stop || now() - first > WAIT))                             // and it is time
            if (flush(ctx, conn)) done = TICK;                                  // a small batch
        if (done != TICK && sent > acked && now() - asked > ACK)                // there is something to ask about
            if (ack(ctx, conn, sent) != L_OK) done = TICK;                      // at most this much is sent twice after a failure
        report();                                                               // also when nothing came
    }                                                                           // stop or trouble
    if (stop && !done && flush(ctx, conn)) done = TICK;                         // a signal: send the rest
    return done;                                                                // STOP after a signal
}                                                                               // fd belongs to the caller

static end session(l_ctx *ctx, l_conn *conn, const char *source) {              // as long as this tickerplant connection works
    trade.len = quote.len = 0;                                                  // rows from before are asked for again
    if (ack(ctx, conn, 0)) return TICK;                                         // it knows best what it has
    sent = acked;                                                               // go on after that row
    say("the tickerplant has rows up to %lld", (long long)acked);               // after a restart too
    while (!stop) {                                                             // one turn for each connection to the source
        int fd = dial(source);                                                  // asks for row sent+1
        end done = fd < 0 ? SOURCE : pump(ctx, conn, fd);                       // most of the time is spent here
        if (fd >= 0) close(fd);                                                 // bytes on their way are lost, and asked for again
        if (done == TICK || done == FATAL) return done;                         // main sees to it
        if (done == SOURCE) nap("source");                                      // this side stays connected
    }                                                                           // a signal came
    return ack(ctx, conn, sent) ? TICK : STOP;                                  // STOP: everything that was sent has arrived
}                                                                               // the caller closes conn

int main(int argc, char **argv) {                                               // feed [SOURCE [TICK [BATCH]]]
    const char *source = argc > 1 ? argv[1] : "127.0.0.1:6000";                 // where source.py listens
    const char *tick = argc > 2 ? argv[2] : "127.0.0.1:5010";                   // where tick.q listens
    char host[256];                                                             // the tickerplant's
    if (argc > 3) most = strtoul(argv[3], NULL, 10);                            // rows in a batch
    int port = split(source, host) ? split(tick, host) : 0;                     // 0 if either is wrong
    if (port < 1 || port > 65535 || !most || most > MOST)                       // all options in one test
        return fprintf(stderr, "use: feed [SOURCE [TICK [BATCH]]]\n"), 2;       // nothing was started
    struct sigaction act = {.sa_handler = on_signal};                           // without SA_RESTART: a wait ends early
    sigaction(SIGINT, &act, NULL), sigaction(SIGTERM, &act, NULL);              // Ctrl-C and kill
    signal(SIGPIPE, SIG_IGN);                                                   // a write to a closed socket is an error, not the end
    l_opts opts = L_CLIENT_OPTS;                                                // no interpreter in this process
    l_conn_opts to = L_TCP_OPTS(L_BYTES(host, strlen(host)), (uint16_t)port);   // L's own protocol
    to.connect_ms = 2000, to.io_ms = 5000;                                      // don't wait long for a machine that is gone or hangs
    l_ctx *ctx;                                                                 // one for all connections
    l_status s = l_start(&opts, &ctx, &err);                                    // can fail if libl's term is over
    if (s) return lost(s), say("%s", why), 1;                                   // nothing to stop yet
    end done = TICK;                                                            // no connection yet
    shown = now();                                                              // the first line comes in a second
    while (!stop && done == TICK) {                                             // one turn for each connection to the tickerplant
        l_conn *conn;                                                           // closed at the end of the turn
        s = l_open(ctx, &to, &conn, &err);                                      // connects and logs in
        if (!s) {                                                               // it is there
            done = session(ctx, conn, source);                                  // until a signal or an error
            l_close(conn);                                                      // frees the handle, also of a broken connection
        } else lost(s);                                                         // for nap
        if (done == TICK && !strncmp(why, "L_REMOTE:", 9))                      // a refused batch or login
            done = FATAL;                                                       // the next try would be the same
        if (done == TICK) nap("tickerplant");                                   // then ask it what it has
    }                                                                           // STOP, FATAL, or a signal while it was away
    l_stop(ctx);                                                                // frees everything of L's
    if (done == FATAL) return say("%s", why), 1;                                // a person is needed
    if (done == STOP)                                                           // the usual end
        return say("stopped; rows up to %lld have arrived, %lld in this run",   // nothing is left behind
                   (long long)acked, (long long)rows), 0;                       // for the log
    say("stopped without an answer; rows after %lld are sent again at the next" // the tickerplant is away
        " start", (long long)acked);                                            // its log decides
    return sent > acked;                                                        // 1 if some rows are in doubt
}                                                                               // the status is for a supervisor
