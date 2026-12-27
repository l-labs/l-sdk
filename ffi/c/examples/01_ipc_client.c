// 01_ipc_client.c: your process talks to a REMOTE L server.
//
// This is the socket example.  L runs somewhere else (another process, another
// machine); you open a connection, send L source or call a function, and
// get values back.  Nothing here runs L in your process: see 02_embed.c.
// The client/ directory has one small program per topic; this one walks
// them all and checks each answer.
//
//   BUILD (macOS and Linux alike; L_SDK is the unpacked SDK archive)
//     cc -O3 -I $L_SDK/include -o 01_ipc_client 01_ipc_client.c
//        -L $L_SDK/lib -ll -Wl,-rpath,$L_SDK/lib
//
//   RUN
//     l -p 5559 -q &                    # a server must already be listening
//     ./01_ipc_client 5559              # or set L_PORT
//
// Exit status is 0 only if every check below passed; run_all.sh depends on it.
//
// THE THREE RULES THIS FILE IS REALLY ABOUT
//   1. Every call answers an l_status: 0 (L_OK) or a code that names the
//      failure, with its text in the l_err you passed.
//   2. Arguments are BORROWED: l_call and l_send never take what you pass,
//      so you drop your own values.  Every value a call hands back in *out
//      is yours to drop, on every path; l_stop drops whatever is left.
//   3. Check the shape before you read: l_info says the kind (atom, vector,
//      table ...) and the lane type, and l_unbox and l_read refuse a type
//      that is not the value's own (L_TYPE), so nothing reads raw bits.
#include <l.h>                                                                  // the SDK: contexts, connections, values
#include <stdio.h>                                                              // one line per check, and why a start failed
#include <stdlib.h>                                                             // the port, from the arguments or the environment
#include <string.h>                                                             // names from L are counted, those in C end in a NUL

static int fails;                                                               // checks that failed

static void check(int ok, const char *what)                                     // one line per check, ok or FAIL
{                                                                               // a failure is counted, and the run goes on
    printf("  %s %s\n", ok ? "ok  " : "FAIL", what);                            // show the verdict beside its description
    fails += !ok;                                                               // fails becomes the exit status
}                                                                               // what holds here, the run's log shows

// i64: a long atom's value, or INT64_MIN when v is not a long atom.
static int64_t i64(l_ctx *ctx, l_val v)                                         // for the replies below, which are all counts and sums
{                                                                               // INT64_MIN is L's null, so it equals no expected answer
    int64_t n;                                                                  // set only when l_unbox succeeds
    return l_unbox(ctx, v, L_I64, &n, NULL) ? INT64_MIN : n;                    // L_TYPE unless v is a long atom
}                                                                               // the caller drops v

// eq: do counted bytes b spell the C string s?
static int eq(l_bytes b, const char *s)                                         // compare a counted name with a C string
{                                                                               // lengths first, so memcmp stays inside both
    return b.len == strlen(s) && !memcmp(b.data, s, b.len);                     // symbols carry no terminator
}                                                                               // true only for the same name, not for a prefix of it

// The server side: a table and three functions to call by name.
static const char setup[] =                                                     // one message, so the server has all four or none
    "trade:([]sym:`IBM`MSFT`IBM`AAPL;px:10 20 30 40f);"                         // four rows
    "nsym:{count select from trade where sym=x};"                               // rows of one symbol
    "keep:{extra::x; count x};"                                                 // keep a table, count its rows
    "ins:{`trade insert x; count trade}";                                       // append one row

int main(int argc, char **argv)                                                 // run all IPC checks on one connection
{                                                                               // one connection serves every section below
    const char *pe = argc > 1 ? argv[1] : getenv("L_PORT");                     // the port: argv, then L_PORT
    uint16_t port = (uint16_t)(pe ? atoi(pe) : 5559);                           // use port 5559 when no port was supplied
    l_opts o = L_CLIENT_OPTS;                                                   // a client context: IPC, no interpreter
    l_conn_opts co = L_TCP_OPTS(L_STR("127.0.0.1"), port);                      // connect over loopback TCP
    l_ctx *ctx;                                                                 // every value below lives in it until l_stop
    l_conn *c;                                                                  // the server answers its requests in order
    l_val v, a[2], t, names, cols, px;                                          // v holds the reply of the moment; t a table
    l_meta m;                                                                   // filled anew before each look at a value
    l_slice sp;                                                                 // a view into px, not a copy
    l_bytes b[2];                                                               // the two column names, borrowed from names
    l_err e;                                                                    // L_ERR_ARG prints it
    l_status s;                                                                 // zero until a step fails; then the section's rest is skipped
    printf("01_ipc_client: IPC, port %u\n", port);                              // identify the chosen server in the log
    if (l_start(&o, &ctx, &e) || l_open(ctx, &co, &c, &e)) {                    // the first failure stops the ||
        fprintf(stderr, "  FATAL %.*s\n", L_ERR_ARG(e));                        // run_all.sh looks for FATAL and tries again
        return 1;                                                               // skip checks without a connection
    }                                                                           // ctx and c are both open from here on

    // A SCALAR QUERY.  A bare integer literal is a long, so "2+3" answers
    // a long ATOM: kind L_ATOM, lane type L_I64.
    s = l_eval(c, L_STR("2+3"), &v, &e);                                        // evaluate a literal expression remotely
    check(!s, "l_eval(\"2+3\") succeeded");                                     // a parse error would show here
    check(!s && !l_info(ctx, v, &m, &e) && m.kind == L_ATOM &&                  // l_info only when there is a value to ask about
          m.type == L_I64, "\"2+3\" is a long atom");                           // check its signed long representation
    check(!s && i64(ctx, v) == 5, "\"2+3\" == 5");                              // verify the copied payload
    l_drop(ctx, v);                                                             // ours: drop it (0 after a failure is fine)
    v = 0;                                                                      // so the next l_drop cannot see an old handle

    s = l_eval(c, L_BYTES(setup, strlen(setup)), &v, &e);                       // send exactly the setup bytes
    check(!s, "define trade and the functions");                                // later sections need all four definitions
    l_drop(ctx, v);                                                             // the setup's reply has no use here

    // A CALL WITH AN ARGUMENT.  a[0] stays ours: l_call borrows it.
    b[0] = L_STR("IBM");                                                        // two of the four trades are IBM's
    s = l_atom(ctx, L_SYM, &b[0], &a[0], &e);                                   // the symbol `IBM
    if (!s) s = l_call(c, L_NAME("nsym"), a, 1, &v, &e);                        // pass the symbol as one borrowed argument
    check(!s && i64(ctx, v) == 2, "nsym[`IBM] is two rows");                    // verify the server counted both occurrences
    l_drop(ctx, a[0]);                                                          // still ours after the call
    l_drop(ctx, v);                                                             // the count is in C by now

    // WALKING A TABLE.  l_parts splits it into names and columns, both
    // ours; l_field takes one column by name.
    s = l_eval(c, L_STR("select from trade"), &t, &e);                          // request all trade rows
    check(!s && !l_info(ctx, t, &m, &e) && m.kind == L_TABLE && m.len == 4,     // check table kind and expected row count
          "select from trade is a four-row table");                             // four trades were set up
    if (!s) s = l_parts(ctx, t, &names, &cols, &e);                             // obtain the name vector and column list
    if (!s) s = l_read(ctx, names, 0, L_SYM, 2, b, &e);                         // both names; their bytes borrow names
    check(!s && eq(b[0], "sym") && eq(b[1], "px"), "columns sym and px");       // check both names in order
    if (!s) s = l_field(ctx, t, L_STR("px"), &px, &e);                          // look up the price column by name
    check(!s && !l_info(ctx, px, &m, &e) && m.kind == L_VECTOR &&               // require a vector before borrowing lanes
          m.type == L_F64, "px is a float vector");                             // check for double precision prices
    if (!s) s = l_span(ctx, px, L_F64, &sp, NULL, &e);                          // borrow the lanes; L_COPY: use l_read
    check(!s, "px is lent");                                                    // no lanes, no sum: a failed borrow is a FAIL
    if (!s) {                                                                   // use the span only after a successful borrow
        const double *d = sp.data;                                              // valid until px is dropped
        double sum = 0;                                                         // the prices are 10, 20, 30 and 40
        for (size_t i = 0; i < sp.len; i++) sum += d[i];                        // visit each borrowed price once
        check(sum == 100.0 && d[0] == 10.0 && d[3] == 40.0,                     // check the aggregate and both endpoints
              "px sums to 100, read in place");                                 // report the in-place read
        l_drop(ctx, px);                                                        // ends the borrow too
    }                                                                           // sp and d are dangling after the drop
    if (!s) l_drop(ctx, names), l_drop(ctx, cols);                              // t keeps its own columns
    l_drop(ctx, t);                                                             // the last handle on this reply

    // BUILD A TABLE ON THE CLIENT AND SEND IT.  Every input stays ours.
    {                                                                           // sy and pv may go once L has copied them
        l_bytes sy[] = { L_STR("NVDA"), L_STR("AMD") };                         // L_STR takes the length at compile time
        double pv[] = { 50.0, 60.0 };                                           // pair each stock with a price
        l_column f[2] = { { L_STR("sym"), 0 }, { L_STR("px"), 0 } };            // col is filled by the two calls below
        s = l_array(ctx, L_SLICE(L_SYM, sy, 2), L_NONE, &f[0].col, &e);         // copy symbols into the first vector
        if (!s) s = l_array(ctx, L_SLICE(L_F64, pv, 2), L_NONE, &f[1].col, &e); // copy prices into the second vector
        if (!s) s = l_table(ctx, f, 2, 0, &t, &e);                              // a plain table: no key columns
        if (!s) s = l_call(c, L_NAME("keep"), &t, 1, &v, &e);                   // keep stores it as extra
        check(!s && i64(ctx, v) == 2, "the server sees two rows");              // check the returned row count
        l_drop(ctx, v);                                                         // v is reused for the row count below

        // INSERT ONE ROW: a general list of a symbol and a float.
        s = l_atom(ctx, L_SYM, &sy[1], &a[0], &e);                              // AMD again, sent as one row
        if (!s) s = l_atom(ctx, L_F64, &pv[1], &a[1], &e);                      // its price, 60
        if (!s) s = l_list(ctx, a, 2, &v, &e);                                  // the list holds its own a[0], a[1]
        if (!s) l_drop(ctx, a[0]), l_drop(ctx, a[1]), a[0] = v;                 // drop the atoms and pass the row list instead
        if (!s) s = l_call(c, L_NAME("ins"), a, 1, &v, &e);                     // ins appends to trade, not to extra
        check(!s && i64(ctx, v) == 5, "five rows after the insert");            // the four of the setup, and this one
        l_drop(ctx, a[0]);                                                      // a[0] is the row list now
        l_drop(ctx, v);                                                         // release the updated count
        l_drop(ctx, t);                                                         // extra on the server is another copy
        l_drop(ctx, f[0].col);                                                  // the table held its own reference
        l_drop(ctx, f[1].col);                                                  // the same for the prices
    }                                                                           // sy, pv and f end here

    // ASYNCHRONOUS SEND.  l_send waits for the write only: no answer comes
    // back.  The next call on the same connection is ordered behind it, so
    // it sees the write.
    {                                                                           // the same three steps as a call, without a reply
        l_bytes nm = L_STR("async_landed");                                     // no such name exists on the server yet
        int64_t xs[] = { 1, 2, 3 };                                             // their count is what comes back later
        s = l_atom(ctx, L_SYM, &nm, &a[0], &e);                                 // set wants the name as a symbol
        if (!s) s = l_array(ctx, L_SLICE(L_I64, xs, 3), L_NONE, &a[1], &e);     // copy the payload into a long vector
        if (!s) s = l_send(c, L_STR("set"), a, 2, &e);                          // set[`async_landed; 1 2 3]
        check(!s, "l_send set");                                                // written to the socket; nothing more is known yet
        if (!s) s = l_eval(c, L_STR("count async_landed"), &v, &e);             // a round trip behind the send
        check(!s && i64(ctx, v) == 3, "the async write landed");                // the server had run the set first
        l_drop(ctx, a[0]);                                                      // release the destination symbol
        l_drop(ctx, a[1]);                                                      // release the sent vector
        l_drop(ctx, v);                                                         // release the count reply
    }                                                                           // l_send took nothing, so three drops

    // ERRORS.  An L error on the server is L_REMOTE with its text in e;
    // the connection stays usable.  A refused connect is L_IO.
    v = 0;                                                                      // a failed call must leave it at zero
    s = l_eval(c, L_STR("1+`a"), &v, &e);                                       // try adding a symbol to a number
    check(s == L_REMOTE && !v, "1+`a is L_REMOTE, with no value");              // an error of L's, not of the connection
    if (s) printf("       server said: %.*s\n", L_ERR_ARG(e));                  // the server's word for it: type
    s = l_eval(c, L_STR("1+1"), &v, &e);                                        // an L error must not cost the connection
    check(!s && i64(ctx, v) == 2, "the connection still works");                // verify recovery without reconnecting
    l_drop(ctx, v);                                                             // the last value of this run

    l_close(c);                                                                 // the server sees an orderly end
    l_stop(ctx);                                                                // drops anything left, and ends the context
    if (fails) printf("01_ipc_client: %d FAILURE(S)\n", fails);                 // run_all.sh prints its own FAIL as well
    else printf("01_ipc_client: PASS\n");                                       // run_all.sh reads the status, a person this line
    return fails ? 1 : 0;                                                       // translate the check count to process status
}                                                                               // the lines above show every check by name
