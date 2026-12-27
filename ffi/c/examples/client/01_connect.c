                                                                                // 01_connect: open a connection, evaluate source, read the answer, close.
                                                                                // Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
                                                                                // ./01_connect [port [host]]
#include <l.h>                                                                  // L types and operations. L_OK is zero, so !s means success.
#include <stdio.h>                                                              // printf prints results. fprintf reports failures on stderr.
#include <stdlib.h>                                                             // getenv and atoi read the port and host settings.
#include <string.h>                                                             // strlen counts the host's bytes for L_BYTES.
#define FAIL(s, e) fprintf(stderr, "%s: %.*s\n", l_status_name(s), L_ERR_ARG(e))// Print the status name and the message, which is e.len bytes with no trailing NUL.
int main(int argc, char **argv) {                                               // Exit 0 on success and 1 on any failure.
    const char *port = argc > 1 ? argv[1] : getenv("L_PORT");                   // Use the first argument or L_PORT. NULL selects port 5010 below.
    const char *host = argc > 2 ? argv[2] : getenv("L_HOST");                   // Use the second argument or L_HOST. NULL selects the local machine below.
    if (!host) host = "127.0.0.1";                                              // Default to the local machine's numeric address to avoid a DNS lookup.
    l_opts o = L_CLIENT_OPTS;                                                   // Build values locally and run queries on the server.
    l_conn_opts co = L_TCP_OPTS(L_BYTES(host, strlen(host)),                    // Keep the host bytes alive through l_open. TCP defaults to a 10 s connect/login deadline.
        (uint16_t)(port ? atoi(port) : 5010));                                  // Default to port 5010. Supply a decimal port from 1 through 65535.
    l_ctx *ctx;                                                                 // Values and connections belong to ctx. Release them individually or together with l_stop.
    l_conn *c;                                                                  // A connection for sending queries to the server. Release it with l_close or l_stop.
    l_val v;                                                                    // A 64-bit identifier for an L value. Zero is invalid.
    l_meta m;                                                                   // Metadata describing whether v is a single value or collection, its type and its length.
    int64_t n;                                                                  // Receives the answer copied out of v.
    l_err e;                                                                    // Receives the message of a failing call, for FAIL to print.
    l_status s = l_start(&o, &ctx, &e);                                         // Create ctx. Only this thread may open connections, run queries or stop ctx.
    if (s) return FAIL(s, e), 1;                                                // Report startup failure. There is no context to stop.
    s = l_open(ctx, &co, &c, &e);                                               // Connect and log in. Refusal gives L_IO, rejected login L_REMOTE and deadline expiry L_TIMEOUT.
    if (!s) s = l_eval(c, L_STR("sum til 10"), &v, &e);                         // Ask the server to sum 0 through 9. We own v on success. L_REMOTE reports a server error.
    if (!s) s = l_close(c);                                                     // Release c and its socket. Never use c again. v stays valid until dropped or ctx stops.
    if (!s) s = l_info(ctx, v, &m, &e);                                         // Copy v's kind, type and length into m without consuming v.
    if (!s) s = l_unbox(ctx, v, L_I64, &n, &e);                                 // Copy one signed 64-bit integer into n. L_TYPE rejects a different type or a collection.
    if (!s) printf("sum til 10 = %lld (kind %u, type %u)\n", (long long)n,      // Expect 45 as a single signed 64-bit integer.
        m.kind, m.type);                                                        // Kind 1 means one value. Type 7 means a signed 64-bit integer.
    if (s) FAIL(s, e);                                                          // Report the first unhandled failure before releasing the context.
    return l_stop(ctx) || s;                                                    // Release v and anything still open. Exit 0 only if every step and l_stop succeeded.
}                                                                               // Never reuse handles after a successful l_stop.
