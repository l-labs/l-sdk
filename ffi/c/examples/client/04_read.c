                                                                                // 04_read: read a large vector in place (l_span), or copy it out (l_read) when
                                                                                // the status says the storage cannot be lent; then keep one past l_stop.
                                                                                // Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
                                                                                // ./04_read [port [host]]
#include <l.h>                                                                  // L types and operations. L_OK is zero, so !s means success.
#include <stdio.h>                                                              // printf prints results. fprintf reports failures on stderr.
#include <stdlib.h>                                                             // getenv and atoi read the port and host settings.
#include <string.h>                                                             // strlen counts the host's bytes for L_BYTES.
#define FAIL(s, e) fprintf(stderr, "%s: %.*s\n", l_status_name(s), L_ERR_ARG(e))// Print the status name and the message, which is e.len bytes with no trailing NUL.
static l_status sum(l_ctx *ctx, l_val v, const char *q, int64_t *out,           // Borrow an integer vector from ctx and use its query text q as the output label.
                    l_err *e) {                                                 // On L_OK *out receives the sum. e receives the message of a failing call.
    l_meta m; l_slice sp; int64_t buf[8192], t = 0; size_t i, o = 0, n;         // Keep metadata, a borrowed view, an 8192-element buffer, a running sum and block positions.
    const char *how = "span";                                                   // Label the result as an in-place read unless copying becomes necessary.
    l_status s = l_info(ctx, v, &m, e);                                         // Get the element count for the block-reading loop.
    if (!s) s = l_span(ctx, v, L_I64, &sp, NULL, e);                            // Borrow a read-only view while v lives. L_COPY requires a copying read.
    if (!s) for (i = 0; i < sp.len; i++) t += ((const int64_t *)sp.data)[i];    // Sum the elements in place, from L's own memory, without copying.
    if (s == L_COPY) for (s = L_OK, how = "read"; !s && o < m.len; o += n) {    // Compressed or misaligned data needs copying. Clear L_COPY and read successive blocks.
        n = m.len - o < 8192 ? m.len - o : 8192;                                // Read at most 8192 elements, shortening the final block as needed.
        s = l_read(ctx, v, o, L_I64, n, buf, e);                                // Copy or decode n integers starting at offset o. An invalid range gives L_RANGE.
        for (i = 0; !s && i < n; i++) t += buf[i];                              // Add only a successfully read block, ignoring unused buffer entries.
    }                                                                           // Propagate other errors, including L_TYPE for anything except a vector of signed 64-bit integers.
    if (!s) printf("%-14s %llu lanes by %s, sum %lld\n", q,                     // Print the query, the element count (l.h calls an element a lane), the read method and the sum.
        (unsigned long long)m.len, how, (long long)(*out = t));                 // Save the sum for the caller as well as printing it.
    return s;                                                                   // Return L_OK or the status of the call that failed.
}                                                                               // The caller still owns v. This function releases nothing.
int main(int argc, char **argv) {                                               // Exit 0 on success and 1 on any failure.
    const char *port = argc > 1 ? argv[1] : getenv("L_PORT");                   // Use the first argument or L_PORT. NULL selects port 5010 below.
    const char *host = argc > 2 ? argv[2] : getenv("L_HOST");                   // Use the second argument or L_HOST. NULL selects the local machine below.
    if (!host) host = "127.0.0.1";                                              // Default to the local machine's numeric address to avoid a DNS lookup.
    l_opts o = L_CLIENT_OPTS;                                                   // Build values locally and run queries on the server.
    l_conn_opts co = L_TCP_OPTS(L_BYTES(host, strlen(host)),                    // Keep the host bytes alive through l_open. TCP defaults to a 10 s connect/login deadline.
        (uint16_t)(port ? atoi(port) : 5010));                                  // Default to port 5010. Supply a decimal port from 1 through 65535.
    l_ctx *ctx;                                                                 // Values and connections belong to ctx. Release them individually or together with l_stop.
    l_conn *c;                                                                  // A connection for sending queries to the server. Release it with l_close or l_stop.
    l_val rnd, seq, sym;                                                        // Handles for random integers, consecutive integers and three symbol names.
    int64_t a, b;                                                               // Receive the two sums.
    l_bytes nm[3];                                                              // Three symbol names as byte ranges borrowed from sym.
    const l_lease *ls = NULL;                                                   // A lease owns storage independently of ctx. NULL means no transfer has succeeded.
    l_err e;                                                                    // Receives the message of a failing call, for FAIL to print.
    l_status s = l_start(&o, &ctx, &e);                                         // Create ctx. Only this thread may open connections, run queries or stop ctx.
    if (s) return FAIL(s, e), 1;                                                // Report startup failure. There is no context to stop.
    s = l_open(ctx, &co, &c, &e);                                               // Connect and log in. Refusal gives L_IO, rejected login L_REMOTE and deadline expiry L_TIMEOUT.
    if (!s) s = l_eval(c, L_STR("1000000?1000"), &rnd, &e);                     // Ask for one million random integers from 0 through 999, eight bytes each.
    if (!s) s = l_eval(c, L_STR("til 1000000"), &seq, &e);                      // Ask for 0 through 999999. This sequence may arrive compressed.
    if (!s) s = sum(ctx, rnd, "1000000?1000", &a, &e);                          // Sum the random integers, borrowing their storage when possible.
    if (!s) s = sum(ctx, seq, "til 1000000", &b, &e);                           // Sum the sequence, reading in blocks if l_span returns L_COPY.
    if (!s && b != 499999500000) s = L_RANGE;                                   // Report L_RANGE if the sum of 0 through 999999 is wrong.
    if (!s) s = l_eval(c, L_STR("`IBM`MSFT`AAPL"), &sym, &e);                   // Each backtick begins a symbol name. The reply contains three names.
    if (!s) s = l_read(ctx, sym, 0, L_SYM, 3, nm, &e);                          // Read three borrowed name ranges. Symbol vectors always give L_COPY from l_span.
    if (!s) printf("symbols        %.*s %.*s %.*s\n", (int)nm[0].len,           // Each name is a counted byte range without a trailing NUL.
        (const char *)nm[0].data, (int)nm[1].len, (const char *)nm[1].data,     // The names borrow sym, so print them while sym is valid.
        (int)nm[2].len, (const char *)nm[2].data);                              // Expect IBM MSFT AAPL.
    if (!s) s = l_span(ctx, rnd, L_I64, NULL, &ls, &e);                         // After all borrows end, request exclusive storage. L_OK invalidates rnd and gives us a lease.
    if (s == L_COPY) puts("lease          not transferable here"), s = L_OK;    // L_COPY leaves rnd valid and ls unchanged. Skipping the optional transfer is success here.
    if (s) FAIL(s, e);                                                          // Report the first unhandled failure before releasing the context.
    s = l_stop(ctx) || s;                                                       // Release all remaining context handles and reduce the exit status to 0 or 1. A lease survives.
    if (ls) printf("lease          %llu lanes after l_stop, first %lld\n",      // The lease keeps the elements valid after l_stop.
        (unsigned long long)ls->span.len,                                       // The lease retains the original number of elements after shutdown.
        (long long)((const int64_t *)ls->span.data)[0]);                        // Any thread may read the leased elements.
    if (ls) ls->release(ls);                                                    // After the last reader finishes, release the lease exactly once from any thread.
    return s;                                                                   // Return 0 if all required steps succeeded, even when a lease was unavailable.
}                                                                               // On success every handle and any lease created here has been released.
