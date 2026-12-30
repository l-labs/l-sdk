// 08_items.c: walk a general list without a handle for each item.
//
// l_read with L_ANY fills one l_elem for each item: its kind, type and length,
// and its value or a pointer into the list. There is nothing to drop but the
// list. What L can't lend, such as a compressed vector or a dictionary, has a
// NULL pointer: l_item gives a handle to that one item. The whole call gives
// L_COPY if the items aren't in memory, and an older L gives L_TYPE.
//
//   BUILD (macOS and Linux alike; L_SDK is the unpacked SDK archive)
//     cc -O3 -std=c99 -I $L_SDK/include -o 08_items 08_items.c
//        -L $L_SDK/lib -ll -pthread -Wl,-rpath,$L_SDK/lib
//   RUN
//     l -p 5010 -q &                    # a server on this machine
//     ./08_items 5010                   # its port
#include <l.h>                                                                  // the SDK: contexts, connections, values
#include <stdio.h>                                                              // one line for each part
#include <stdlib.h>                                                             // atoi, for the port
enum { N = 256 };                                                               // items for each call: 6 KB on the stack

// slow: the bytes of item i, by a handle of its own.
static l_status slow(l_ctx *ctx, l_val list, size_t i, size_t *bytes, l_err *e) // works for every string, and with every L
{                                                                               // four calls where a lent item needs none
    l_val v; l_meta m;                                                          // the item and its facts
    l_status s = l_item(ctx, list, i, &v, e);                                   // ours: drop it
    if (s) return s;                                                            // nothing to drop
    s = l_info(ctx, v, &m, e);                                                  // m.len: how many bytes
    if (!s) *bytes += m.len;                                                    // l_read(ctx, v, 0, L_CHAR, ...) would copy the text
    l_drop(ctx, v);                                                             // also after an error
    return s;                                                                   // the first failure
}                                                                               // the list still holds the item

// total: the bytes of all strings of a list, and how many took a handle.
static l_status total(l_ctx *ctx, l_val list, size_t *bytes, size_t *handles,   // any list of strings
    l_err *e)                                                                   // the first error's text
{                                                                               // a window at a time
    l_elem it[N]; l_meta m;                                                     // the items of one window; the list's length
    *bytes = *handles = 0;                                                      // nothing yet
    l_status s = l_info(ctx, list, &m, e);                                      // L_LIST, and how many
    for (size_t at = 0; !s && at < m.len; at += N) {                            // from the first to the last
        size_t n = m.len - at < N ? m.len - at : N;                             // the last window is shorter
        s = l_read(ctx, list, at, L_ANY, n, it, e);                             // one call for all of them
        int lent = !s;                                                          // else no item of this list can be
        if (s == L_COPY || s == L_TYPE) s = L_OK;                               // on disk, or an older L: by handles
        for (size_t i = 0; !s && i < n; ++i) {                                  // each item
            if (lent && it[i].kind == L_VECTOR && it[i].as.data) {              // L's own bytes, not ended by a NUL
                *bytes += it[i].len;                                            // ((const char *)it[i].as.data)[0 .. len)
            } else {                                                            // this one can't be lent
                s = slow(ctx, list, at + i, bytes, e);                          // so take a handle
                ++*handles;                                                     // and count it
            }                                                                   // either way it is in the sum
        }                                                                       // the pointers stay good until list is dropped
    }                                                                           // the next window, unless something failed
    return s;                                                                   // the first failure
}                                                                               // no item to drop

// show: a list of anything. kind and type say which member of as holds.
static l_status show(l_ctx *ctx, l_val list, l_err *e)                          // up to N items
{                                                                               // one line for each
    l_elem it[N]; l_meta m;                                                     // the items, the count
    l_status s = l_info(ctx, list, &m, e);                                      // how many
    if (!s) s = l_read(ctx, list, 0, L_ANY, m.len < N ? m.len : N, it, e);      // the first N at most
    if (s == L_COPY || s == L_TYPE)                                             // as in total: on disk, or an older L
        return puts("  no items lent here: take each with l_item"), L_OK;       // slow shows how
    for (size_t i = 0; !s && i < m.len && i < N; ++i) {                         // each
        const l_elem *x = it + i;                                               // this one
        printf("  item %zu  ", i);                                              // its place
        if (x->kind == L_ATOM && x->type == L_I64)                              // an atom: its value is here
            printf("long    %lld\n", (long long)x->as.i64);                     // in the member of its type
        else if (x->kind == L_ATOM && x->type == L_F64)                         // a float
            printf("float   %g\n", x->as.f64);                                  // no pointer to follow
        else if (x->kind == L_ATOM && x->type == L_SYM)                         // a symbol: its name
            printf("symbol  %.*s\n", (int)x->len, (const char *)x->as.data);    // len bytes, never NULL
        else if (x->kind == L_VECTOR && x->type == L_CHAR && x->as.data)        // a string
            printf("string  %.*s\n", (int)x->len, (const char *)x->as.data);    // len bytes
        else if (x->kind == L_VECTOR && x->type == L_I64 && x->len &&           // longs, lent as l_span lends them
            x->as.data)                                                         // unless they are stored
            printf("longs   %zu, the first %lld\n", x->len,                     // the vector's length
                (long long)*(const int64_t *)x->as.data);                       // and its lanes
        else printf("kind %u, length %zu: l_item\n", x->kind, x->len);          // a dictionary, a table, a list and the like
    }                                                                           // nothing to drop
    return s;                                                                   // the list's own handle is the caller's
}                                                                               // a longer list needs the windows of total

int main(int argc, char **argv)                                                 // the server's port
{                                                                               // a client of a server on this machine
    l_conn_opts to = L_LOCAL_OPTS((uint16_t)(argc > 1 ? atoi(argv[1]) : 5010)); // 5010, as in all examples
    l_opts opts = L_CLIENT_OPTS; l_ctx *ctx; l_conn *c; l_err e;                // no interpreter in this process
    l_val v; size_t bytes = 0, handles = 0;                                     // the answers
    puts("08_items: the items of a list");                                      // the example's name
    if (l_start(&opts, &ctx, &e))                                               // this thread owns ctx
        return fprintf(stderr, "  FATAL %.*s\n", L_ERR_ARG(e)), 1;              // nothing to stop
    l_status s = l_open(ctx, &to, &c, &e);                                      // the server
    if (!s) s = l_eval(c, L_STR("string til 100000"), &v, &e);                  // a list of 100,000 strings
    if (!s) {                                                                   // arrived
        s = total(ctx, v, &bytes, &handles, &e);                                // walk it
        l_drop(ctx, v);                                                         // ends every pointer into it
        if (!s) printf("  %zu bytes in 100000 strings, %zu by a handle\n",      // 488890, 0
            bytes, handles);                                                    // with an older L all of them
    }                                                                           // s has the first failure
    if (!s) s = l_eval(c, L_STR("(42;2.5;`IBM;\"text\";1 2 3;`a`b!1 2)"), &v,   // one of each
        &e);                                                                    // a list of six
    if (!s) s = show(ctx, v, &e), l_drop(ctx, v);                               // its items
    if (s) printf("  FAIL %s: %.*s\n", l_status_name(s), L_ERR_ARG(e));         // what went wrong
    int ok = !s && bytes == 488890;                                             // the digits of 0 to 99999
    ok &= l_stop(ctx) == L_OK;                                                  // closes the connection and frees the rest
    puts(ok ? "08_items: PASS" : "08_items: FAIL");                             // run_all.sh reads the status, a person this line
    return !ok;                                                                 // 0 when the walk was right
}                                                                               // the server goes on
