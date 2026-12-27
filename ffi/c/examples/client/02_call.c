                                                                                // 02_call: call a named function with arguments and read the table it returns.
                                                                                // Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
                                                                                // ./02_call [port [host]]
#include <l.h>                                                                  // L types and operations. L_OK is zero, so !s means success.
#include <stdio.h>                                                              // printf prints results. fprintf reports failures on stderr.
#include <stdlib.h>                                                             // getenv and atoi read the port and host settings.
#include <string.h>                                                             // strlen counts the host's bytes for L_BYTES.
#define FAIL(s, e) fprintf(stderr, "%s: %.*s\n", l_status_name(s), L_ERR_ARG(e))// Print the status name and the message, which is e.len bytes with no trailing NUL.
static const char setup[] =                                                     // L source to create the sample table and filter on the server.
    "trades:([]sym:`IBM`MSFT`IBM`AAPL`IBM;px:101.5 250.25 102 190.75 99.5;"     // ([] starts a table. Backticks introduce symbol names, and px holds five prices.
    "qty:100 200 300 400 500);"                                                 // Add one signed 64-bit quantity per trade and finish the table.
    "pick:{[s;lo] select from trades where sym=s, qty>=lo}";                    // Define pick to keep trades with symbol s and quantity at least lo.
int main(int argc, char **argv) {                                               // Exit 0 on success and 1 on any failure.
    const char *port = argc > 1 ? argv[1] : getenv("L_PORT");                   // Use the first argument or L_PORT. NULL selects port 5010 below.
    const char *host = argc > 2 ? argv[2] : getenv("L_HOST");                   // Use the second argument or L_HOST. NULL selects the local machine below.
    if (!host) host = "127.0.0.1";                                              // Default to the local machine's numeric address to avoid a DNS lookup.
    l_opts o = L_CLIENT_OPTS;                                                   // Build values locally and run queries on the server.
    l_conn_opts co = L_TCP_OPTS(L_BYTES(host, strlen(host)),                    // Keep the host bytes alive through l_open. TCP defaults to a 10 s connect/login deadline.
        (uint16_t)(port ? atoi(port) : 5010));                                  // Default to port 5010. Supply a decimal port from 1 through 65535.
    l_ctx *ctx;                                                                 // Values and connections belong to ctx. Release them individually or together with l_stop.
    l_conn *c;                                                                  // A connection for sending queries to the server. Release it with l_close or l_stop.
    l_val ok, arg[2], t, names, cols, col[3];                                   // We own each returned handle and let l_stop release them together.
    l_bytes ibm = L_STR("IBM");                                                 // A symbol name is a pointer and a byte count. No trailing NUL is needed.
    int64_t lo = 200;                                                           // Include trades of at least 200 shares.
    l_meta m, nm;                                                               // m describes the table. nm describes its vector of column names.
    l_err e;                                                                    // Receives the message of a failing call, for FAIL to print.
    l_status s = l_start(&o, &ctx, &e);                                         // Create ctx. Only this thread may open connections, run queries or stop ctx.
    if (s) return FAIL(s, e), 1;                                                // Report startup failure. There is no context to stop.
    s = l_open(ctx, &co, &c, &e);                                               // Connect and log in. Refusal gives L_IO, rejected login L_REMOTE and deadline expiry L_TIMEOUT.
    if (!s) s = l_eval(c, L_BYTES(setup, strlen(setup)), &ok, &e);              // Define trades and pick on the server. Keep the unused reply until l_stop.
    if (!s) s = l_atom(ctx, L_SYM, &ibm, &arg[0], &e);                          // Make an owned symbol value from IBM's bytes. L_ARG rejects embedded NULs.
    if (!s) s = l_atom(ctx, L_I64, &lo, &arg[1], &e);                           // Copy the minimum quantity into one owned L integer.
    if (!s) s = l_call(c, L_NAME("pick"), arg, 2, &t, &e);                      // Lend both arguments and wait for the matching trades. We own t. Server errors give L_REMOTE.
    if (!s) s = l_info(ctx, t, &m, &e);                                         // Read t's metadata. m.len is the row count.
    if (!s && m.kind != L_TABLE) s = L_TYPE;                                    // Require a plain table. A keyed table splits into two tables instead of names and columns.
    if (!s) s = l_parts(ctx, t, &names, &cols, &e);                             // Get two owned handles, one for the names and one for the list of columns. Keep t.
    if (!s) s = l_info(ctx, names, &nm, &e);                                    // Read the metadata of names. nm.len is the column count.
    for (size_t j = 0; !s && j < nm.len; j++) {                                 // Print the header one column name at a time.
        l_bytes b;                                                              // One name as a byte range borrowed from names.
        s = l_read(ctx, names, j, L_SYM, 1, &b, &e);                            // Read name j as a byte range borrowed from names. Symbol vectors cannot use l_span.
        if (!s) printf("%-8.*s", (int)b.len, (const char *)b.data);             // Print the counted bytes with %.*s, padded to eight columns.
    }                                                                           // Finish the header before looking up the columns by name.
    if (!s) s = l_field(ctx, t, L_STR("sym"), &col[0], &e);                     // Get an owned handle to the symbol column. L_MISSING means the name was absent.
    if (!s) s = l_field(ctx, t, L_STR("px"), &col[1], &e);                      // Get an owned handle to the price column. L_MISSING means no such column.
    if (!s) s = l_field(ctx, t, L_STR("qty"), &col[2], &e);                     // Get an owned handle to the quantity column. Its type is checked when read.
    for (size_t i = 0; !s && i < m.len; i++) {                                  // Print one line per row.
        l_bytes sym; double px; int64_t qty;                                    // One cell from each column of the current row.
        s = l_read(ctx, col[0], i, L_SYM, 1, &sym, &e);                         // Read the symbol at row i. Its bytes borrow col[0]. A type mismatch gives L_TYPE.
        if (!s) s = l_read(ctx, col[1], i, L_F64, 1, &px, &e);                  // Copy one price into a double. L_TYPE means the column is not L_F64.
        if (!s) s = l_read(ctx, col[2], i, L_I64, 1, &qty, &e);                 // Copy one 64-bit quantity. L_TYPE means the column has another type.
        if (!s) printf("\n%-8.*s%-8.2f%lld", (int)sym.len,                      // Expect IBM 102.00 300 and then IBM 99.50 500.
            (const char *)sym.data, px, (long long)qty);                        // Print the borrowed name before releasing its column.
    }                                                                           // Both rows are IBM trades of at least 200 shares.
    if (!s) printf("\n%llu rows\n", (unsigned long long)m.len);                 // Expect two rows after filtering for IBM and quantities of at least 200.
    if (s) FAIL(s, e);                                                          // Report the first unhandled failure before releasing the context.
    return l_stop(ctx) || s;                                                    // Release every handle and the connection together. Exit 0 only if every step succeeded.
}                                                                               // Never reuse handles after a successful l_stop.
