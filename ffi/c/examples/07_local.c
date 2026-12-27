// 07_local.c: reach a server on the same machine, without TCP.
//
// L listens on a TCP port and, for programs of the same user, on a Unix socket
// that goes by the same number. L_LOCAL takes the fastest way that both sides
// have and falls back to TCP. The other two insist on one way, and say so if it
// isn't there.
//
//   BUILD (macOS and Linux alike; L_SDK is the unpacked SDK archive)
//     cc -O3 -std=c99 -I $L_SDK/include -o 07_local 07_local.c
//        -L $L_SDK/lib -ll -pthread -Wl,-rpath,$L_SDK/lib
//   RUN
//     l -p 5010 -q &                    # a server on this machine
//     ./07_local 5010                   # its port
#include <l.h>                                                                  // the SDK: contexts, connections, values
#include <stdio.h>                                                              // one line for each endpoint
#include <stdlib.h>                                                             // atoi, for the port

// ask: open one endpoint, run a query over it and close it.
static int ask(l_ctx *ctx, const char *name, l_conn_opts to)                    // 1 if the answer is right
{                                                                               // to is a copy: the waits are set here
    l_conn *c; l_val v; int64_t n = 0; l_err err;                               // the connection, the answer, the error's text
    to.connect_ms = 2000; to.io_ms = 5000;                                      // don't wait for ever for a server that is busy
    l_status s = l_open(ctx, &to, &c, &err);                                    // L_IO if nobody listens there
    if (s == L_UNSUPPORTED) {                                                   // shared memory needs Linux, on both sides
        printf("  --   %-11s %.*s\n", name, L_ERR_ARG(err));                    // not a failure: another endpoint does it
        return 1;                                                               // there is no connection to close
    }                                                                           // any other error is one
    if (!s) {                                                                   // connected
        s = l_eval(c, L_STR("sum til 100"), &v, &err);                          // the same calls, whatever the endpoint is
        if (!s) s = l_unbox(ctx, v, L_I64, &n, &err);                           // a long
        if (!s) l_drop(ctx, v);                                                 // ours, so give it back
        l_close(c);                                                             // also after an error
    }                                                                           // s has the first failure
    if (s) printf("  FAIL %-11s %s: %.*s\n", name, l_status_name(s),            // which endpoint
        L_ERR_ARG(err));                                                        // and why
    else printf("  %s %-11s %lld\n", n == 4950 ? "ok  " : "FAIL", name,         // 0+1+ to 99
        (long long)n);                                                          // printf has no int64_t
    return !s && n == 4950;                                                     // the endpoint works
}                                                                               // nothing is left open

int main(int argc, char **argv)                                                 // the server's port
{                                                                               // a client of a server on this machine
    uint16_t port = (uint16_t)(argc > 1 ? atoi(argv[1]) : 5010);                // 5010, as in all examples
    l_opts opts = L_CLIENT_OPTS; l_ctx *ctx; l_err err;                         // no interpreter in this process
    puts("07_local: a server on this machine");                                 // the example's name
    if (l_start(&opts, &ctx, &err))                                             // this thread owns ctx
        return fprintf(stderr, "  FATAL %.*s\n", L_ERR_ARG(err)), 1;            // nothing to stop
    int ok = ask(ctx, "L_LOCAL", (l_conn_opts)L_LOCAL_OPTS(port));              // the best way there is; take this one
    ok &= ask(ctx, "L_UDS_PORT", (l_conn_opts)L_UDS_PORT_OPTS(port));           // the Unix socket or nothing
    ok &= ask(ctx, "L_SHM", (l_conn_opts)L_SHM_OPTS(port));                     // shared memory or nothing
    ok &= l_stop(ctx) == L_OK;                                                  // frees the rest
    puts(ok ? "07_local: PASS" : "07_local: FAIL");                             // run_all.sh reads the status, a person this line
    return !ok;                                                                 // 0 when each endpoint worked or isn't on this system
}                                                                               // the server goes on
