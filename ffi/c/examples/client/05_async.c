                                                                                // 05_async: send three requests, receive their echoes and poll between reads.
                                                                                // Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
                                                                                // ./05_async [port [host]]
#include <l.h>                                                                  // L types and operations. L_OK is zero, so !s means success.
#include <poll.h>                                                               // poll waits on the socket that l_sock lends.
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
    co.io_ms = 5000;                                                            // Allow 5 s for a reply or 5 s without write progress. Either timeout closes the connection.
    l_ctx *ctx;                                                                 // Values and connections belong to ctx. Release them individually or together with l_stop.
    l_conn *c;                                                                  // A connection for sending queries to the server. Release it with l_close or l_stop.
    l_val ok, arg, msg;                                                         // Handles for eval's reply, the argument to send and each received message.
    int64_t x = 42, got = 0, k;                                                 // x is the value sent, got sums the echoes and k receives one echo.
    struct pollfd p = {-1, POLLIN, 0};                                          // Ask poll to watch for incoming data once l_sock supplies the socket number.
    l_err e;                                                                    // Receives the message of a failing call, for FAIL to print.
    l_status s = l_start(&o, &ctx, &e);                                         // Create ctx. Only this thread may open connections, run queries or stop ctx.
    if (s) return FAIL(s, e), 1;                                                // Report startup failure. There is no context to stop.
    s = l_open(ctx, &co, &c, &e);                                               // Connect and log in. Refusal gives L_IO, rejected login L_REMOTE and deadline expiry L_TIMEOUT.
    if (!s) s = l_eval(c, L_STR("echo:{(neg .z.w) x;}"), &ok, &e);              // Define echo on the server. .z.w identifies the caller and neg sends x back as a separate message.
    if (!s && (s = l_recv(c, 100, &msg, &e)) == L_TIMEOUT) s = L_OK,            // Wait up to 100 ms for a message. None was requested, so expect L_TIMEOUT, which keeps c open.
        printf("recv 100 ms: L_TIMEOUT: %.*s\n", L_ERR_ARG(e));                 // Print the diagnostic of the timed-out receive, which e still holds.
    else if (!s) s = L_ARG;                                                     // A message that did arrive is unexpected. Report it as L_ARG, this example's choice.
    if (!s) s = l_sock(c, &p.fd, &e);                                           // Borrow the open socket for polling only. Never read or close it yourself.
    if (!s) s = l_atom(ctx, L_I64, &x, &arg, &e);                               // Copy 42 into an owned L integer that all three sends can reuse.
    for (int i = 0; !s && i < 3; i++)                                           // Send three times without waiting for a reply in between.
        s = l_send(c, L_STR("echo"), &arg, 1, &e);                              // Lend arg to echo and wait only for the write. A transport failure closes c.
    for (int n = 0; !s && n < 3;) {                                             // Count complete echoes only. Retries leave n unchanged.
        s = l_recv(c, L_NO_WAIT, &msg, &e);                                     // Poll for one whole message, which we then own. L_AGAIN means none is complete yet.
        if (!s) s = l_unbox(ctx, msg, L_I64, &k, &e);                           // Copy the echo into k. L_TYPE means it was not one signed 64-bit integer.
        if (!s) got += k, n++, s = l_drop(ctx, msg);                            // Count the echo and release its handle before receiving another.
        if (s != L_AGAIN) continue;                                             // Retry recv after success. Any other failure ends the loop without polling.
        int r = poll(&p, 1, 5000);                                              // No whole message yet. Wait up to 5 s for the socket to become readable.
        s = r < 0 ? L_IO : r == 0 ? L_TIMEOUT : L_OK;                           // Map a poll failure to L_IO and a poll timeout to L_TIMEOUT. Readable data leads to another recv.
    }                                                                           // All three echoes have arrived, or s holds the failure.
    if (!s) printf("%d messages, sum %lld\n", 3, (long long)got);               // Expect 3 messages, sum 126.
    if (s) FAIL(s, e);                                                          // Print the failure status. Locally assigned statuses may have no matching SDK message.
    return l_stop(ctx) || s || got != 3 * x;                                    // Release the connection and values, then fail on an error or a sum other than 126.
}                                                                               // l_stop also closed the socket that l_sock lent.
