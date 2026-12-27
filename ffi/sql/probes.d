#!/usr/sbin/dtrace -s
/*
 * ffi/sql/probes.d — macOS Arm64 DTrace USDT telemetry for libl_sql.so.
 *
 * Usage:
 *   sudo dtrace -s ffi/sql/probes.d -p PID
 */

#pragma D option quiet

lsql$target:::query-start {                                                     /* $target: the process given by -p */
    self->sql = copyinstr(arg1);                                                /* for clauses of your own: nothing below reads it */
    @queries[arg2 == 1 ? "clickhouse" : "postgres"] = count();                  /* arg2: how the text was read, 1 for ClickHouse */
}                                                                               /* a statement that fails is counted as well */

lsql$target:::parse-done {                                                      /* the text was read, or refused */
    @parse_us = quantize(arg1 / 1000);                                          /* nanoseconds to microseconds, as in every clause */
}                                                                               /* one histogram for all statements */

lsql$target:::pushdown-done {                                                   /* L has filtered, grouped or lent a table */
    @pushdown_us[copyinstr(arg1)] = quantize(arg2 / 1000);                      /* arg1: the table's name */
    @rows_in[copyinstr(arg1)] = sum(arg3);                                      /* rows of the table */
    @rows_out[copyinstr(arg1)] = sum(arg4);                                     /* rows left for the engine; far fewer is good */
}                                                                               /* a table read twice in a statement counts twice */

lsql$target:::bridge-col {                                                      /* one column has crossed from L to the engine */
    @bridge_mode[arg4] = count();                                               /* the way it took; the numbers are explained at the end */
}                                                                               /* columns are counted, not rows */

lsql$target:::plan-done {                                                       /* ready to run */
    @plan_us = quantize(arg1 / 1000);                                           /* the engine's rules and operators, without the text's own plan */
}                                                                               /* what L itself did for the scans is in pushdown_us */

lsql$target:::exec-done {                                                       /* the operators are done */
    @exec_us = quantize(arg1 / 1000);                                           /* until the last batch was there */
}                                                                               /* the answer is not in L yet */

lsql$target:::materialize-done {                                                /* the answer is an L table */
    @mat_us = quantize(arg1 / 1000);                                            /* copying it, column by column */
}                                                                               /* a write of rows passes here too */

lsql$target:::query-done {                                                      /* answer or error, the statement is over */
    @total_us = quantize(arg1 / 1000);                                          /* the whole call */
}                                                                               /* the thread's text stays until the next statement */

lsql$target:::error {                                                           /* a statement has failed */
    printf("SQL_ERROR qid=%d phase=%d %d:%d %s\n",                              /* at once, for it may be the one looked for */
           arg0, arg1, arg3, arg4, copyinstr(arg2));                            /* line and column are 0 when no place is known */
}                                                                               /* its query-done follows */

END {                                                                           /* Ctrl-C, or the process has ended */
    printf("\n=== Queries by dialect ===\n");                                   /* headings, as printa prints none */
    printa(@queries);                                                           /* how many statements in each */
    printf(                                                                     /* the format string has a line of its own */
"\n=== Bridge modes (0=zero_copy 1=bitmap 2=epoch 3=dict 4=decode) ===\n");     /* the names behind the numbers of the probe */
    printa(@bridge_mode);                                                       /* kind 4: every compressed column that had to be unpacked */
    printf("\n=== Total latency (us) ===\n");                                   /* named here, so that it comes before the other histograms */
    printa(@total_us);                                                          /* buckets are powers of two */
}                                                                               /* dtrace itself prints the aggregations that are not named here */
