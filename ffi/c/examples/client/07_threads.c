                                                                                // 07_threads: one context and one connection per thread, all at once.
                                                                                // A context and its connections belong to the thread that started it, so each
                                                                                // worker starts its own; nothing L made is shared or locked.
                                                                                // Run against `l -p 5010`, with port and host from argv or L_PORT, L_HOST:
                                                                                // ./07_threads [port [host]]
#include <l.h>                                                                  // L types and operations. L_OK is zero, so !s means success.
#include <pthread.h>                                                            // pthread_create and pthread_join. Link with -pthread.
#include <stdio.h>                                                              // printf prints results. fprintf reports failures on stderr.
#include <stdlib.h>                                                             // getenv and atoi read the port and host settings.
#include <string.h>                                                             // strlen counts the host's bytes for L_BYTES.
#define N 4                                                                     // The number of worker threads. Each has its own context and connection.
typedef struct { l_conn_opts co; int id; l_status s; } job;                     // Each worker receives its settings and number and returns its status here.
static void *work(void *arg) {                                                  // A worker starts a context, opens a connection, runs one query and stops.
    job *j = arg;                                                               // This worker's slot. Main fills it before the thread starts and reads it after joining.
    l_opts o = L_CLIENT_OPTS;                                                   // Options for a client context that belongs to this thread alone.
    l_ctx *ctx = NULL; l_conn *c; l_val v; l_err e;                             // All four belong to this thread alone. ctx stays NULL if l_start fails.
    int64_t want = 100000LL * (j->id + 1), n = 0;                               // Choose a different upper bound per worker and reserve n for the server's answer.
    char q[32];                                                                 // Reserve space for this worker's query, including its terminating NUL.
    int len = snprintf(q, sizeof q, "sum til %lld", (long long)want);           // Ask L to sum integers from zero up to, but excluding, want. len excludes the final NUL.
    want = want * (want - 1) / 2;                                               // Replace the upper bound with the expected sum of the integers below it.
    j->s = l_start(&o, &ctx, &e);                                               // Create this worker's client context. On failure ctx stays NULL and there is nothing to stop.
    if (!j->s) j->s = l_open(ctx, &j->co, &c, &e);                              // Open a private connection. Refusal gives L_IO and leaves cleanup to this worker.
    if (!j->s) j->s = l_eval(c, L_BYTES(q, len), &v, &e);                       // Wait for this worker's own result. Other workers may be querying at the same time.
    if (!j->s) j->s = l_unbox(ctx, v, L_I64, &n, &e);                           // Copy the integer reply into n. Any thread may do this while v lives. A mismatch gives L_TYPE.
    if (!j->s) printf("thread %d: %s = %lld\n", j->id, q, (long long)n);        // Print the result. Lines from different workers may appear in any order.
    if (j->s) fprintf(stderr, "thread %d: %s: %.*s\n", j->id,                   // Report this worker's failure with its status name.
        l_status_name(j->s), L_ERR_ARG(e));                                     // e belongs to this thread, so no other worker can overwrite the message.
    if ((ctx && l_stop(ctx)) || (!j->s && n != want)) j->s = L_RANGE;           // Stop on the owner thread. Record L_RANGE locally if shutdown fails or a successful query gives the wrong sum.
    return NULL;                                                                // The worker's result is in j->s.
}                                                                               // ctx, c and v have been released. Nothing outlives the worker.
int main(int argc, char **argv) {                                               // Exit 0 only if every worker started and succeeded.
    const char *port = argc > 1 ? argv[1] : getenv("L_PORT");                   // Use the first argument or L_PORT. NULL selects port 5010 below.
    const char *host = argc > 2 ? argv[2] : getenv("L_HOST");                   // Use the second argument or L_HOST. NULL selects the local machine below.
    if (!host) host = "127.0.0.1";                                              // Default to the local machine's numeric address to avoid a DNS lookup.
    l_conn_opts co = L_TCP_OPTS(L_BYTES(host, strlen(host)),                    // Copy these settings to each worker. The copies borrow the same host string.
        (uint16_t)(port ? atoi(port) : 5010));                                  // Default to port 5010. Supply a decimal port from 1 through 65535.
    job js[N]; pthread_t th[N]; int n = 0, ok = 0;                              // Worker slots and threads. n counts workers started and ok counts successes.
    for (; n < N; n++) {                                                        // Start every worker before joining any.
        js[n] = (job){co, n, L_OK};                                             // Give worker n its settings and number. The host bytes outlive every join.
        if (pthread_create(&th[n], NULL, work, &js[n])) break;                  // If a thread cannot start, stop here and join only those already started.
    }                                                                           // n counts the workers started. Some may already have finished.
    for (int i = 0; i < n; i++) pthread_join(th[i], NULL), ok += !js[i].s;      // Wait for each started worker and count the successes.
    printf("%d of %d threads ok\n", ok, N);                                     // Compare successful workers with the number requested, including any that failed to start.
    return ok != N;                                                             // Exit 0 only if all N workers started and succeeded.
}                                                                               // This thread never created a context.
