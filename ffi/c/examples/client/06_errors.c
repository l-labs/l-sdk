                                                                                // 06_errors: trigger common failures and check their statuses and messages.
                                                                                // Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
                                                                                // ./06_errors [port [host]]
#include <l.h>                                                                  // L types and operations. L_OK is zero, so !s means success.
#include <stdio.h>                                                              // printf prints results. fprintf reports failures on stderr.
#include <stdlib.h>                                                             // getenv and atoi read the port and host settings.
#include <string.h>                                                             // strlen counts the host's bytes for L_BYTES.
#define FAIL(s, e) fprintf(stderr, "%s: %.*s\n", l_status_name(s), L_ERR_ARG(e))// Print the setup status and up to e.len diagnostic bytes to stderr.
static int bad;                                                                 // Counts the cases whose status differed from the expected one.
static void expect(const char *what, l_status got, l_status want, l_err *e) {   // Print one case and count it if its status is not the expected one.
    printf("%-26s %-10s %.*s\n", what, l_status_name(got), L_ERR_ARG(*e));      // Print the case, actual status name and length-limited diagnostic.
    bad += got != want, e->len = 0;                                             // Count mismatches and clear the message for calls such as l_close that supply none.
}                                                                               // The next case starts with an empty message.
int main(int argc, char **argv) {                                               // Exit 0 on success and 1 on any failure.
    const char *port = argc > 1 ? argv[1] : getenv("L_PORT");                   // Use the first argument or L_PORT. NULL selects port 5010 below.
    const char *host = argc > 2 ? argv[2] : getenv("L_HOST");                   // Use the second argument or L_HOST. NULL selects the local machine below.
    if (!host) host = "127.0.0.1";                                              // Default to the local machine's numeric address to avoid a DNS lookup.
    l_bytes h = L_BYTES(host, strlen(host));                                    // Borrow the host string for both connection configurations.
    uint16_t pn = (uint16_t)(port ? atoi(port) : 5010);                         // Default to port 5010. Supply a decimal port from 1 through 65535.
    l_opts o = L_CLIENT_OPTS;                                                   // Build values locally and run queries on the server.
    l_conn_opts co = L_TCP_OPTS(h, pn);                                         // Use the normal TCP defaults for the first connection.
    l_conn_opts nobody = L_TCP_OPTS(L_STR("127.0.0.1"), 1);                     // Assume local port 1 is unused so the connection will be refused.
    l_conn_opts brief = L_TCP_OPTS(h, pn);                                      // Give the timeout test its own connection so it cannot close c.
    brief.io_ms = 200;                                                          // Limit replies and write stalls to 200 ms. Either timeout closes this connection.
    l_ctx *ctx;                                                                 // Values and connections belong to ctx. Release them individually or together with l_stop.
    l_conn *c, *x, *d;                                                          // c runs ordinary checks, x receives any unexpected connection, and d tests reply timeouts.
    l_val v, a, t, out;                                                         // Handles for an integer vector, its first item, a table and each case's discarded result.
    double f;                                                                   // Destination for a deliberately mismatched floating-point read.
    l_err e;                                                                    // Receives the message of the call that just failed.
    l_status s = l_start(&o, &ctx, &e);                                         // Create ctx. Only this thread may open connections, run queries or stop ctx.
    if (s) return FAIL(s, e), 1;                                                // Report startup failure. There is no context to stop.
    s = l_open(ctx, &co, &c, &e);                                               // Open the main connection. A refused TCP connection gives L_IO before any test runs.
    if (!s) s = l_eval(c, L_STR("1 2 3"), &v, &e);                              // Get three signed 64-bit integers for the type and index checks.
    if (!s) s = l_item(ctx, v, 0, &a, &e);                                      // Get the first integer as a separately owned value. Indexes start at zero.
    if (!s) s = l_eval(c, L_STR("([]a:1 2)"), &t, &e);                          // Create a two-row table whose only column is a, for the missing-column test.
    if (!s) s = l_open(ctx, &brief, &d, &e);                                    // Open a separate connection with a 200 ms reply deadline. Login still uses its own deadline.
    if (s) return FAIL(s, e), l_stop(ctx), 1;                                   // Report setup failure, release everything created so far and exit 1.
    expect("refused connect", l_open(ctx, &nobody, &x, &e), L_IO, &e);          // A refused connection gives L_IO and leaves x unset.
    expect("remote error", l_eval(c, L_STR("1+`a"), &out, &e), L_REMOTE, &e);   // Adding an integer to a symbol fails on the server. L_REMOTE carries its type error.
    expect("same conn after it", l_eval(c, L_STR("1+1"), &out, &e), L_OK, &e);  // A server evaluation error leaves c open. Verify that the next query succeeds.
    expect("recv deadline", l_recv(c, 50, &out, &e), L_TIMEOUT, &e);            // Expect L_TIMEOUT after 50 ms without a complete message. Keep c and any partial data.
    expect("bad call name", l_call(c, L_NAME("9lives"), NULL, 0, &out, &e),     // Each part of a dotted name must start with an ASCII letter or underscore.
        L_ARG, &e);                                                             // L_ARG is returned before anything is sent.
    expect("unbox a long as F64", l_unbox(ctx, a, L_F64, &f, &e), L_TYPE, &e);  // Reading an integer as a double is refused with L_TYPE. Nothing is converted.
    expect("item 5 of 1 2 3", l_item(ctx, v, 5, &out, &e), L_RANGE, &e);        // Valid indexes run from 0 to the length minus 1, so index 5 gives L_RANGE.
    expect("field `b of ([]a)", l_field(ctx, t, L_STR("b"), &out, &e),          // The table has no column named b.
        L_MISSING, &e);                                                         // L_MISSING reports the absent column. Names are matched byte for byte.
    expect("reply past io_ms", l_eval(d,                                        // Run a deliberately slow query on the disposable connection.
        L_STR("{t:.z.p+0D00:00:01;while[.z.p<t];1}[]"), &out, &e),              // Loop until the server clock advances one second, exceeding the 200 ms reply deadline.
        L_TIMEOUT, &e);                                                         // L_TIMEOUT closes the socket but leaves d allocated for l_close.
    expect("eval after that", l_eval(d, L_STR("1"), &out, &e), L_CLOSED, &e);   // The socket is closed, so another query returns L_CLOSED. The handle still needs l_close or l_stop.
    expect("close the dead conn", l_close(d), L_OK, &e);                        // Release d. c is unaffected. l_close takes no l_err, so no message is printed.
    printf("%d unexpected\n", bad);                                             // Zero means every actual status matched its expected status.
    return l_stop(ctx) || bad;                                                  // Release every value and c. Exit 0 only if every case matched and l_stop succeeded.
}                                                                               // Never reuse handles after a successful l_stop.
