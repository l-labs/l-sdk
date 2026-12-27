                                                                                // 03_build: build a vector, a dict and a table here; store them on the server.
                                                                                // Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
                                                                                // ./03_build [port [host]]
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
    l_bytes sym[] = {L_STR("NVDA"), L_STR("AMD"), L_STR("INTC")};               // Each symbol name is a pointer and byte count, excluding the final NUL.
    double px[] = {131.25, 160.5, 21.75};                                       // One 64-bit price per symbol, in the same order.
    int64_t qty[] = {300, 200, 100};                                            // One signed 64-bit quantity per order.
    l_bytes name[] = {L_STR("price"), L_STR("orders")};                         // Names of the server variables that will hold the dictionary and table.
    l_ctx *ctx;                                                                 // Values and connections belong to ctx. Release them individually or together with l_stop.
    l_conn *c;                                                                  // A connection for sending queries to the server. Release it with l_close or l_stop.
    l_val vs, vp, vq, price[2], orders[2];                                      // Keep three vector handles and two pairs of arguments for the server's set function.
    l_val ack, cnt, val;                                                        // Handles for the three replies. Each is a new value that we own.
    int64_t rows;                                                               // Receives the server's row count for orders.
    double amd;                                                                 // The price associated with AMD in the server's dictionary.
    l_err e;                                                                    // Receives the message of a failing call, for FAIL to print.
    l_status s = l_start(&o, &ctx, &e);                                         // Create ctx. Only this thread may open connections, run queries or stop ctx.
    if (s) return FAIL(s, e), 1;                                                // Report startup failure. There is no context to stop.
    s = l_open(ctx, &co, &c, &e);                                               // Connect and log in. Refusal gives L_IO, rejected login L_REMOTE and deadline expiry L_TIMEOUT.
    if (!s) s = l_array(ctx, L_SLICE(L_SYM, sym, 3), L_NONE, &vs, &e);          // Copy the three names into an owned symbol vector. L_NONE requests no special properties.
    if (!s) s = l_array(ctx, L_SLICE(L_F64, px, 3), L_NONE, &vp, &e);           // Copy the three prices into an owned vector of 64-bit numbers.
    if (!s) s = l_array(ctx, L_SLICE(L_I64, qty, 3), L_NONE, &vq, &e);          // Copy the quantities into an owned integer vector. The input array can now be reused.
    if (!s) s = l_dict(ctx, vs, vp, &price[1], &e);                             // Map symbols to prices. The dictionary retains both vectors. Unequal lengths give L_RANGE.
    if (!s) {                                                                   // Use temporary column descriptions only while building the table.
        l_column f[] = {{L_STR("sym"), vs}, {L_STR("px"), vp},                  // Pair each column name with its vector. l_table borrows this array.
                        {L_STR("qty"), vq}};                                    // All columns must have the same length.
        s = l_table(ctx, f, 3, 0, &orders[1], &e);                              // Build an owned table without key columns. Unequal column lengths give L_ARG.
    }                                                                           // The table retains the columns after f goes out of scope.
    if (!s) s = l_atom(ctx, L_SYM, &name[0], &price[0], &e);                    // Make a symbol naming the server variable where set will store the dictionary.
    if (!s) s = l_atom(ctx, L_SYM, &name[1], &orders[0], &e);                   // Make the symbol naming the server variable for the table.
    if (!s) s = l_send(c, L_STR("set"), price, 2, &e);                          // Lend the name and dictionary to set. Wait for the write only. Success does not confirm storage.
    if (!s) s = l_call(c, L_NAME("set"), orders, 2, &ack, &e);                  // Lend the name and table to set. Wait for the returned symbol orders in ack.
    if (!s) s = l_eval(c, L_STR("count orders"), &cnt, &e);                     // Ask the server for the number of rows in orders. We own the reply.
    if (!s) s = l_unbox(ctx, cnt, L_I64, &rows, &e);                            // Copy the row count into rows. L_TYPE means the reply is not one signed 64-bit integer.
    if (!s) s = l_eval(c, L_STR("price`AMD"), &val, &e);                        // Look up AMD in price. A connection runs its requests in order, so the earlier send has been applied.
    if (!s) s = l_unbox(ctx, val, L_F64, &amd, &e);                             // Copy the price into amd. L_TYPE means the reply is not one 64-bit floating-point value.
    if (!s) printf("orders has %lld rows; price`AMD is %.2f\n",                 // Expect 3 rows and 160.50.
        (long long)rows, amd);                                                  // Both values were read back from the server.
    if (s) FAIL(s, e);                                                          // Report the first unhandled failure before releasing the context.
    return l_stop(ctx) || s || rows != 3;                                       // Release the context and fail on an SDK error or a row count other than three.
}                                                                               // Never reuse handles after a successful l_stop.
