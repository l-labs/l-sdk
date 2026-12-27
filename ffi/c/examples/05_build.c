// 05_build.c: make vectors in parts, with L in this process.
//
// l_array copies a vector that you have already. A writer makes one while you
// produce it: a fixed writer has a length and takes blocks from several
// threads, a stream grows at its end. An enum column holds small codes in place
// of names. The checks below follow one table from its parts to a query.
//
//   BUILD (macOS and Linux alike; L_SDK is the unpacked SDK archive)
//     cc -O3 -std=c99 -I $L_SDK/include -o 05_build 05_build.c
//        -L $L_SDK/lib -lembedl -pthread -Wl,-rpath,$L_SDK/lib
//   RUN
//     ./05_build
#include <l.h>                                                                  // the SDK: contexts, writers, values
#include <stdio.h>                                                              // one line per check
#define TRY(x) do { if ((s = (x))) goto failed; } while (0)                     // leave run with the first error
enum { ROWS = 100000, MOST = 4096 };                                            // the table's rows; the largest grain that block has room for
static int fails;                                                               // checks that failed

static void check(int ok, const char *what)                                     // one line per check, ok or FAIL
{                                                                               // a failure is counted, and the run goes on
    printf("  %s %s\n", ok ? "ok  " : "FAIL", what);                            // the verdict beside its description
    fails += !ok;                                                               // fails becomes the exit status
}                                                                               // what holds here, the run's log shows

// block: the prices of rows begin to end. l_pfor can call it on many threads.
static l_status block(size_t begin, size_t end, void *user, l_err *err)         // user is the writer
{                                                                               // no two calls get the same rows
    double px[MOST];                                                            // room for one grain, as run checks
    for (size_t i = begin; i < end; i++) px[i - begin] = (double)(i % 100);     // 0 to 99, again and again
    return l_write(user, begin, L_SLICE(L_F64, px, end - begin), err);          // row begin and on; a failure ends l_pfor
}                                                                               // px was copied

static int run(l_ctx *ctx)                                                      // main stops ctx, which frees what is left
{                                                                               // nonzero on the first SDK error
    l_conn_opts here = L_HOST_OPTS; l_conn *c; l_err err; l_status s;           // a connection to L in this process
    l_build_out b = { NULL, 0 }; l_val v, again, f, t; double sum; int64_t n;   // the writer and its grain; values; answers
    l_column col[2] = { { L_STR("side"), 0 }, { L_STR("px"), 0 } };             // the table's two columns
    static int32_t code[ROWS]; int64_t some[] = { 1, 2, 3 };                    // positions in the list of names; three longs
    TRY(l_open(ctx, &here, &c, &err));                                          // stay on the thread that started L

    // A fixed writer: the length is known, and threads can fill it.
    l_spec fixed = { L_F64, L_NONE, L_FIXED, ROWS };                            // type, attribute, mode, length
    TRY(l_build(ctx, fixed, &b, &err));                                         // b.writer is ours until seal or abort
    check(b.grain > 0 && b.grain <= MOST, "a block holds one grain");           // every write covers whole grains
    if (b.grain > MOST) return l_abort(&b.writer), 1;                           // a newer L may have larger ones
    TRY(l_pfor(ctx, ROWS, b.grain, block, b.writer, &err));                     // returns when every block is written
    check(l_write(b.writer, 0, L_SLICE(L_F64, &sum, 0), &err) == L_OK,          // nothing to write
        "an empty write is allowed");                                           // also when all is written
    TRY(l_seal(&b.writer, &col[1].col, &err));                                  // the finished column; the writer has ended
    check(b.writer == NULL, "l_seal ends the writer");                          // and clears our pointer

    // A stream: the length isn't known. l_nulls writes a gap.
    l_spec stream = { L_I64, L_NONE, L_STREAM, 0 };                             // its length is 0 at first
    TRY(l_build(ctx, stream, &b, &err));                                        // b.grain is 0: any length will do
    TRY(l_write(b.writer, 0, L_SLICE(L_I64, some, 3), &err));                   // 1 2 3; the offset of a stream is always 0
    TRY(l_nulls(b.writer, 0, L_I64, 2, &err));                                  // and two nulls
    TRY(l_seal(&b.writer, &v, &err));                                           // 1 2 3 0N 0N
    TRY(l_eval(c, L_STR("{(count x)+10*sum null x}"), &f, &err));               // five rows, two of them null
    TRY(l_call(c, L_FN(f), &v, 1, &t, &err));                                   // v is only lent
    TRY(l_unbox(ctx, t, L_I64, &n, &err));                                      // 5+10*2
    check(n == 25, "a stream of three longs and two nulls");                    // all five came
    TRY(l_build(ctx, stream, &b, &err));                                        // another writer
    TRY(l_write(b.writer, 0, L_SLICE(L_I64, some, 3), &err));                   // with rows in it
    check(l_abort(&b.writer) == L_OK && !b.writer, "l_abort discards one");     // they are gone, and no value was made

    // Two handles to one value: each is dropped by itself.
    TRY(l_keep(ctx, v, &again, &err));                                          // nothing is copied
    TRY(l_drop(ctx, v));                                                        // give the first back
    TRY(l_read(ctx, again, 2, L_I64, 1, &n, &err));                             // the second still holds the vector
    check(n == 3, "a value lives until its last handle is dropped");            // the third item
    TRY(l_drop(ctx, again));                                                    // now L can reuse its memory

    // An enum column: codes into a list of names that is a global of L.
    TRY(l_eval(c, L_STR("side:`buy`sell"), &v, &err));                          // the list, called side
    for (int i = 0; i < ROWS; i++) code[i] = i % 4 == 0;                        // 0 is buy, 1 is sell: every fourth row
    TRY(l_enums(ctx, L_STR("side"), code, ROWS, L_NONE, &col[0].col, &err));    // four bytes a row; the list must stay
    code[0] = 2;                                                                // there is no third name
    s = l_enums(ctx, L_STR("side"), code, ROWS, L_NONE, &v, &err);              // refused, and v keeps its value
    check(s == L_RANGE, "a code past the list gives L_RANGE");                  // checked at once, not when it is read

    // The table, and a query that uses the names.
    TRY(l_table(ctx, col, 2, 0, &t, &err));                                     // two columns, no key
    TRY(l_eval(c, L_STR("{exec sum px from x where side=`sell}"), &f, &err));   // names in the query, codes in the column
    TRY(l_call(c, L_FN(f), &t, 1, &v, &err));                                   // t is only lent
    TRY(l_unbox(ctx, v, L_F64, &sum, &err));                                    // a sum of floats is a float
    check(sum == 1200000, "sum px where side=`sell");                           // 1,000 times 0+4+8 to 96
    return 0;                                                                   // main stops ctx
failed:                                                                         // an SDK call said no
    fprintf(stderr, "  %s: %.*s\n", l_status_name(s), L_ERR_ARG(err));          // which status, and why
    return 1;                                                                   // an unfinished writer ends with ctx
}                                                                               // all handles belong to ctx

int main(void)                                                                  // one embedded L per process
{                                                                               // the exit status is 0 only if all checks passed
    l_opts opts = L_EMBED_OPTS; l_ctx *ctx; l_err err;                          // L with one worker for each core, at most 48
    puts("05_build: writers and enums");                                        // the example's name
    if (l_start(&opts, &ctx, &err))                                             // this thread is the owner from here on
        return fprintf(stderr, "  FATAL %.*s\n", L_ERR_ARG(err)), 1;            // nothing to stop
    int bad = run(ctx);                                                         // all values are made in there
    bad = l_stop(ctx) || bad || fails;                                          // frees every value, connection and writer
    puts(bad ? "05_build: FAIL" : "05_build: PASS");                            // run_all.sh reads the status, a person this line
    return bad;                                                                 // 0 or 1
}                                                                               // L can't start again in this process
