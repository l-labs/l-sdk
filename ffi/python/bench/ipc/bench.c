#define _GNU_SOURCE                                                             // glibc: dladdr and Dl_info
#define _DARWIN_C_SOURCE                                                        // macOS: dladdr, clock_gettime_nsec_np
#define _POSIX_C_SOURCE 200809L                                                 // POSIX 2008: clock_gettime, strtoull, getrusage
#include <dlfcn.h>                                                              // dlsym, dladdr: name the libl that loaded
#include <inttypes.h>                                                           // PRIu64/SCNu64 for the report lines
#include <stdbool.h>                                                            // bool for the client flags
#include <stdio.h>                                                              // printf, fopen, sscanf
#include <stdlib.h>                                                             // malloc, strtoull, getenv, abort
#include <string.h>                                                             // strcmp, strstr, memcpy
#include <sys/resource.h>                                                       // getrusage: peak RSS off Linux
#include <time.h>                                                               // clock_gettime, struct timespec
static uint64_t now(void)                                                       // now: monotonic ns, shared by both halves of this file
{                                                                               // one clock per platform
#ifdef __APPLE__                                                                // macOS has a direct ns read
    return clock_gettime_nsec_np(CLOCK_UPTIME_RAW);                             // UPTIME_RAW: no NTP slew, no sleep time
#else                                                                           // elsewhere, POSIX monotonic
    struct timespec clock;                                                      // seconds + nanoseconds
    if (clock_gettime(CLOCK_MONOTONIC, &clock)) abort();                        // a monotonic read cannot fail; if it does, no timing holds
    return (uint64_t)clock.tv_sec * 1000000000u + (uint64_t)clock.tv_nsec;      // seconds to ns, plus the sub-second part
#endif                                                                          // end platform split
}                                                                               // the zero point is arbitrary: only differences count
#ifdef L_BENCH_SCANNER                                                          // one scan kernel for all three clients
#if defined(L_BENCH_SERVER_DATA) || defined(L_BENCH_REQUIRE_MAPPED)             // the scanner reports only under server data or mapped checks
static void report(const char *tag, size_t n, const uint64_t *values)           // report: one tagged line of u64s for the harness to parse
{                                                                               // one line per call
    fputs(tag, stdout);                                                         // the tag names the line
    for (size_t i = 0; i < n; ++i) printf(" %" PRIu64, values[i]);              // each value, space-separated
    putchar('\n');                                                              // the harness reads whole lines
    fflush(stdout);                                                             // the harness reads lines as they come: do not buffer
}                                                                               // the harness knows the count from the tag
#endif                                                                          // end report guard
#ifdef L_BENCH_REQUIRE_MAPPED                                                   // mapped mode: prove the columns sit in the reply memfd
static void mappings(const int64_t *const *data, size_t n, size_t bytes)        // mappings: the memfd inode behind each column pointer
{                                                                               // walks /proc/self/maps
    FILE *maps = fopen("/proc/self/maps", "r");                                 // Linux only: the maps file lists every mapping
    if (!maps) {                                                                // no maps file: the mapped claim cannot be checked
        perror("/proc/self/maps");                                              // name the path that failed
        exit(1);                                                                // an unchecked mapped claim is a failed run
    }                                                                           // elsewhere than Linux this check cannot be made
    char line[1024];                                                            // one maps line; the reply memfd's line is far shorter
    uint64_t files[8] = {0};                                                    // inode per column, 0 = not in the reply memfd
    while (fgets(line, sizeof line, maps)) {                                    // each mapping
        uintptr_t lo, hi;                                                       // the mapping's [lo,hi)
        uint64_t inode;                                                         // the mapping's file inode
        if (!strstr(line, "/memfd:l-reply (deleted)")) continue;                // only L's reply memfd counts
        if (sscanf(line, "%" SCNxPTR "-%" SCNxPTR " %*s %*s %*s %" SCNu64,      // lo-hi, skip perms/offset/dev, then inode
                   &lo, &hi, &inode) != 3) continue;                            // a short parse is not a mapping we can use
        for (size_t i = 0; i < n; ++i) {                                        // each column pointer
            uintptr_t p = (uintptr_t)data[i];                                   // the column's start address
            if (lo <= p && p < hi && bytes <= hi - p) files[i] = inode;         // the whole column inside this mapping: take its inode
        }                                                                       // a column outside this mapping may be in the next
    }                                                                           // a column found in no mapping keeps its 0
    fclose(maps);                                                               // done with the maps file
    report("MAPPED", n, files);                                                 // MAPPED: one inode per column for the harness
}                                                                               // a 0 among them tells the harness that a column was copied
#endif                                                                          // end mapped guard
uint64_t bench_scan(const int64_t *const *data, size_t columns, size_t rows,    // bench_scan: sum every column, time only the sum
    uint64_t *checksum)                                                         // checksum out: keeps the scan from being dead code
{                                                                               // the timed region is the sum loop alone
    if (columns > 8 || rows > SIZE_MAX / sizeof(int64_t)) abort();              // 8 columns max; rows*8 must not overflow size_t
    uint64_t sums[8], total = 0, begin = now();                                 // per-column sums, grand total, clock start
    for (size_t i = 0; i < columns; ++i) {                                      // one after the other, as a query would
        uint64_t sum = 0;                                                       // this column's sum
        for (size_t j = 0; j < rows; ++j) sum += (uint64_t)data[i][j];          // the scan: a linear read of every row
        sums[i] = sum;                                                          // keep it for COLUMNS
        total += sum;                                                           // into the grand total
    }                                                                           // the clock is still running: nothing but sums in the loop
    *checksum = total;                                                          // payload prints it; the harness checks it against the seed
    uint64_t elapsed = now() - begin;                                           // the scan's wall time
#ifdef L_BENCH_SERVER_DATA                                                      // server data: report per-column sums to check
    report("COLUMNS", columns, sums);                                           // COLUMNS: the harness compares these with the server's
#else                                                                           // no server data: sums are not reported
    (void)sums;                                                                 // silence the unused-variable warning
#endif                                                                          // end server-data split
#ifdef L_BENCH_REQUIRE_MAPPED                                                   // mapped mode: name each column's memfd
    mappings(data, columns, rows * sizeof(int64_t));                            // a column is rows*8 bytes
#endif                                                                          // in any other build the inodes do not matter
    return elapsed;                                                             // the scan time, without the reporting
}                                                                               // linked into C and Rust, loaded by Python
#else                                                                           // not the scanner: the client binary
#include <l.h>                                                                  // the L client SDK
enum { SMALL = 128, TABLE_COLUMNS = 8 };                                        // 128 lanes in the small cells; 8 columns in the table
enum operation { EVAL_ONE, CALL_ONE, EVAL_SMALL, CALL_SMALL, EVAL_BULK,         // the benchmark cells, in run order
    CALL_BULK_IN, EVAL_TABLE };                                                 // the bulk cells come last: i >= EVAL_BULK picks bulk counts
static const char *names[] = {                                                  // cell names, indexed by enum operation
    "eval-scalar", "call-scalar", "eval-vector", "call-vector", "eval-bulk",    // the four small cells and eval-bulk
        "call-bulk-in",                                                         // the send-side bulk cell
    "eval-table"                                                                // the table cell
};                                                                              // one for each value of the enum, in its order
typedef struct {                                                                // client: one connection and its buffers
    l_ctx *ctx;                                                                 // the client context
    l_conn *conn;                                                               // the server connection
    l_err err;                                                                  // the error slot every SDK call fills
    size_t lanes;                                                               // rows in a bulk column
    const int64_t *source;                                                      // the bulk payload sent by call-bulk-in and seed
    int64_t *result;                                                            // the copy target when not borrowing a span
    int64_t sum;                                                                // sum of source: call-bulk-in's expected answer
    bool span;                                                                  // true: borrow via l_span; false: copy via l_read
} client;                                                                       // lives in main, for the whole run
static void require(client *c, l_status status)                                 // require: die on any non-L_OK SDK status
{                                                                               // an L_OK status falls through
    if (status != L_OK) {                                                       // an SDK error: print status and message, quit
        fprintf(stderr, "L status %d: %.*s\n", status, (int)c->err.len, (const  // err.message is not NUL-terminated: print len bytes
            char *)c->err.message);                                             // %.*s wants char*; message is uint8_t[]
        exit(1);                                                                // a failed call leaves no number to report
    }                                                                           // the caller may use what the call gave it
}                                                                               // the message was read before anything else could fail
#ifdef L_BENCH_SERVER_DATA                                                      // server data: lanes match the server's own generator
static uint64_t table_word(size_t row, size_t column)                           // table_word: the server's value at (row, column)
{                                                                               // generate the same fixture bytes as the server
    uint64_t j = row + 1 + column * L_BENCH_SERVER_DATA;                        // j from 1; column c starts STRIDE*c on: disjoint j ranges
    return UINT64_C(6364136223846793005) * j * (2 * j + 1);                     // sdk_words in L: odd multiplier times j(2j+1), mod 2^64
}                                                                               // run.py has the same formula in q
static int64_t lane(size_t i)                                                   // lane: a bulk lane is column 0 of the table
{                                                                               // server data: the client mirrors the server's sdk_words
    return (int64_t)table_word(i, 0);                                           // same values the server generates
}                                                                               // so the bulk vector needs no second formula
#else                                                                           // client data: lanes mirror sdk_ipc_vector; tables are seeded
static int64_t lane(size_t i)                                                   // lane: a bulk lane, deterministic in i
{                                                                               // client data: the server makes the same lanes
    return INT64_C(3000000000) + (int64_t)((i * i % 65521u) * 8191u + i % 29u); // 3e9 base: every lane needs 64 bits
}                                                                               // the last term makes neighbours differ
static uint64_t table_word(size_t row, size_t column)                           // table_word: splitmix64 of (row, column)
{                                                                               // every bit of row and column reaches the output
    uint64_t word = row + (column + UINT64_C(1)) * UINT64_C(0x9e3779b97f4a7c15);// a golden-ratio step per column
    word = (word ^ (word >> 30)) * UINT64_C(0xbf58476d1ce4e5b9);                // splitmix64 mix 1
    word = (word ^ (word >> 27)) * UINT64_C(0x94d049bb133111eb);                // splitmix64 mix 2
    return word ^ (word >> 31);                                                 // splitmix64 final xor-shift
}                                                                               // unsigned throughout, so overflow is defined
#endif                                                                          // end server-data split
static int64_t scalar(client *c, l_val value)                                   // scalar: unbox one i64 and release the value
{                                                                               // the reply must be an i64 atom
    int64_t result;                                                             // the unboxed answer
    require(c, l_unbox(c->ctx, value, L_I64, &result, &c->err));                // any other type is a failed cell
    l_drop(c->ctx, value);                                                      // the value is consumed
    return result;                                                              // the i64
}                                                                               // the drop is part of the timed cell
static l_val evaluate(client *c, l_bytes source)                                // evaluate: run L text on the server
{                                                                               // one blocking round trip
    l_val value;                                                                // the reply
    require(c, l_eval(c->conn, source, &value, &c->err));                       // a remote error ends the run
    return value;                                                               // the caller owns the reply
}                                                                               // its lanes are not read here
static l_val call_int(client *c, l_bytes name, int64_t argument)                // call_int: call a named server function on one i64
{                                                                               // one blocking round trip, one argument
    l_val arg, value;                                                           // the boxed argument, the reply
    require(c, l_atom(c->ctx, L_I64, &argument, &arg, &c->err));                // box the i64
    l_target target = {.text = name};                                           // call by name
    require(c, l_call(c->conn, target, &arg, 1, &value, &c->err));              // one argument, reply into value
    l_drop(c->ctx, arg);                                                        // the argument is no longer needed
    return value;                                                               // the caller owns the reply
}                                                                               // the answer is not checked here
static void check_value(int64_t value, int64_t expected)                        // check_value: die on a wrong answer
{                                                                               // a wrong answer must never be timed
    if (value != expected) {                                                    // a wrong answer invalidates the timing
        fprintf(stderr, "Expected %" PRId64 ", got %" PRId64 "\n", expected,    // name both values
            value);                                                             // the value we got
        exit(1);                                                                // a bench with a wrong answer reports nothing
    }                                                                           // equal: the timing may go on
}                                                                               // both sides are signed 64 bit
static void seed(client *c, int64_t *source, bool table)                        // seed: load the bulk column or table onto the server
{                                                                               // runs once; untimed but in scan mode
    size_t columns = table ? TABLE_COLUMNS : 1;                                 // a table takes 8 columns, a bulk vector 1
#ifdef L_BENCH_SCAN                                                             // scan mode times the seed and checksums it
    uint64_t checksum = 0, elapsed = 0;                                         // checksum of all rows, seed wall time
#endif                                                                          // other builds skip both figures
    l_slice input = {.type = L_I64, .len = c->lanes, .data = source};           // the source, as an i64 slice
    l_target target = {                                                         // the server function to send each column to
        .text = table ? L_STR("sdk_ipc_add_column") : L_STR("sdk_ipc_seed")     // a table appends columns; a vector replaces one
    };                                                                          // the names are functions that run.py defines
    for (size_t column = 0; column < columns; ++column) {                       // each column
        if (table) {                                                            // a table fills source column by column
            for (size_t i = 0; i < c->lanes; ++i) {                             // word by word, as L made its columns
                uint64_t word = table_word(i, column);                          // the table value at (i, column)
                memcpy(source + i, &word, sizeof word);                         // memcpy: u64 bits into an i64 slot
            }                                                                   // the column is ready to send
        }                                                                       // a vector is sent from the array that main filled
#ifdef L_BENCH_SCAN                                                             // scan mode: checksum the rows, time the send
        for (size_t i = 0; i < c->lanes; ++i) checksum += (uint64_t)source[i];  // the checksum the scanner must match
        uint64_t begin = now();                                                 // time only the send
#endif                                                                          // filling the column is not part of it
        l_val argument, value;                                                  // the array sent, the server's reply
        require(c, l_array(c->ctx, input, L_NONE, &argument, &c->err));         // copy the slice into an L array
        require(c, l_call(c->conn, target, &argument, 1, &value, &c->err));     // send it
        l_drop(c->ctx, argument);                                               // the argument is spent
        check_value(scalar(c, value), (int64_t)c->lanes);                       // the server answers with its row count
        if (table && column + 1 == columns) {                                   // the last column: the server builds the table
            l_val rows = evaluate(c, L_STR("sdk_ipc_finish_table[]"));          // the server joins the columns into a table
            check_value(scalar(c, rows), (int64_t)c->lanes);                    // the table has every row
        }                                                                       // the server times nothing here: the clients still have to ask
#ifdef L_BENCH_SCAN                                                             // scan mode: close the send timer
        elapsed += now() - begin;                                               // the send's wall time
#endif                                                                          // the copy into L and the server's answer are in it, the filling is not
    }                                                                           // the source is overwritten by the next one
#ifdef L_BENCH_SCAN                                                             // scan mode reports what was seeded
    printf("CHECKSUM %" PRIu64 "\n", checksum);                                 // the scanner's checksums must match this
    printf("SEED_NS %" PRIu64 "\n", elapsed);                                   // total seed wall time
#endif                                                                          // the caller prints SEEDED next
}                                                                               // from now on the server can serve any client
static const int64_t *read_rows(client *c, l_val value, size_t count)           // read_rows: point at count i64 rows of value
{                                                                               // the access mode under test: borrow or copy
    if (c->span) {                                                              // span: borrow L's buffer, no copy
        l_slice span;                                                           // the borrowed view
        require(c, l_span(c->ctx, value, L_I64, &span, NULL, &c->err));         // borrow the rows in place
        check_value((int64_t)span.len, (int64_t)count);                         // the span must hold every row
        return span.data;                                                       // valid while value lives
    }                                                                           // the next one copies into our own buffer
    require(c, l_read(c->ctx, value, 0, L_I64, count, c->result, &c->err));     // copy: read every row into the result buffer
    return c->result;                                                           // the copied rows
}                                                                               // result is reused: read it before the next call
#ifdef L_BENCH_SCAN                                                             // scan mode: the payload cell
extern uint64_t bench_scan(const int64_t *const *, size_t, size_t, uint64_t *); // the scanner, linked from the scanner build of this file
static void payload(client *c, bool table, size_t warm, size_t count)           // payload: time acquire (fetch+view) apart from scan
{                                                                               // scan mode: the reply is read by the scanner
    static const uint8_t fields[] = "abcdefgh";                                 // the table's column names, one letter each
    const int64_t *data[TABLE_COLUMNS];                                         // one pointer per column
    l_val values[TABLE_COLUMNS];                                                // one L value per table column
    size_t n = table ? TABLE_COLUMNS : 1;                                       // 8 columns for a table, 1 for bulk
    l_bytes query = table ? L_STR("sdk_ipc_table") : L_STR("sdk_ipc_bulk");     // the query that returns the payload
    for (size_t sample = 0; sample <= warm + count; ++sample) {                 // sample 0 cold, then warm, then count timed: warm+count+1
        uint64_t checksum, begin = now();                                       // checksum out, clock start
        l_val result = evaluate(c, query);                                      // fetch the payload
        for (size_t i = 0; i < n; ++i) {                                        // eight views, or one
            if (table) require(c, l_field(c->ctx, result,                       // a table: take the column by name
                (l_bytes){fields + i, 1}, &values[i], &c->err));                // column i's one-letter name
            data[i] = read_rows(c, table ? values[i] : result, c->lanes);       // the column's rows, borrowed or copied
        }                                                                       // the scan needs all of them at once
        uint64_t acquire = now() - begin;                                       // acquire: fetch plus view
        uint64_t scan = bench_scan(data, n, c->lanes, &checksum);               // scan: sum the rows
        if (table) for (size_t i = 0; i < n; ++i) l_drop(c->ctx, values[i]);    // release table columns
        l_drop(c->ctx, result);                                                 // release the reply
        if (!sample || sample > warm)                                           // report sample 0 (cold) and the timed ones
            printf("PAYLOAD %" PRIu64 " %" PRIu64 " %" PRIu64 "\n",             // PAYLOAD: acquire ns, scan ns, checksum
                acquire, scan, checksum);                                       // harness matches it to the seed's CHECKSUM or server sums
    }                                                                           // nothing is kept for the next one, so each is fresh
}                                                                               // no line for the warm samples
#endif                                                                          // end scan mode
static void check_table_word(const int64_t *rows, size_t row, size_t column)    // check_table_word: die if a table cell is wrong
{                                                                               // called on every row (full) or the two ends
    if ((uint64_t)rows[row] != table_word(row, column)) {                       // compare with the generator
        fprintf(stderr, "table column %zu row %zu differs\n", column, row);     // name the cell
        exit(1);                                                                // a wrong table invalidates the timing
    }                                                                           // this cell is as the seeder made it
}                                                                               // cheap enough for the ends in a timed run
static void run_table(client *c, bool full)                                     // run_table: fetch the table, check every column
{                                                                               // the table cell's fetch and check
    static const uint8_t fields[] = "abcdefgh";                                 // the column names, one letter each
    l_val table = evaluate(c, L_STR("sdk_ipc_table"));                          // fetch the table
    if (full) {                                                                 // full: check the shape and every cell
        l_meta meta;                                                            // kind and length
        l_val names, columns;                                                   // the key names, the column values
        l_bytes field_names[TABLE_COLUMNS];                                     // the names, read out
        require(c, l_info(c->ctx, table, &meta, &c->err));                      // shape of the table
        check_value(meta.kind, L_TABLE);                                        // must be a table
        check_value((int64_t)meta.len, (int64_t)c->lanes);                      // every row came back
        require(c, l_parts(c->ctx, table, &names, &columns, &c->err));          // split the table into names and columns
        require(c, l_info(c->ctx, names, &meta, &c->err));                      // the name vector's shape
        check_value((int64_t)meta.len, TABLE_COLUMNS);                          // 8 columns
        require(c, l_read(c->ctx, names, 0, L_SYM, TABLE_COLUMNS, field_names,  // read all 8 names
            &c->err));                                                          // L_SYM: out is l_bytes[8], each borrowing a name
        for (size_t i = 0; i < TABLE_COLUMNS; ++i) {                            // each name
            check_value((int64_t)field_names[i].len, 1);                        // one letter
            check_value(field_names[i].data[0], fields[i]);                     // the expected letter
        }                                                                       // in the right order, too
        l_drop(c->ctx, columns);                                                // release the column list
        l_drop(c->ctx, names);                                                  // release the names
    }                                                                           // from here on both modes read the lanes
    for (size_t i = 0; i < TABLE_COLUMNS; ++i) {                                // in the order of the names just checked
        l_val value;                                                            // column i's value, owned until dropped
        require(c, l_field(c->ctx, table, (l_bytes){fields + i, 1}, &value,     // take column i by name
            &c->err));                                                          // a missing column fails require: the run dies
        const int64_t *rows = read_rows(c, value, c->lanes);                    // the column's rows
        if (full) {                                                             // full: check every cell
            for (size_t row = 0; row < c->lanes; ++row) check_table_word(rows,  // one wrong lane anywhere ends the run
                row, i);                                                        // column i: table_word's second key
        } else {                                                                // not full: the ends only
            check_table_word(rows, 0, i);                                       // the first row
            check_table_word(rows, c->lanes - 1, i);                            // the last row
        }                                                                       // either way the last row has arrived
        l_drop(c->ctx, value);                                                  // release the column
    }                                                                           // the next one may reuse the result buffer
    l_drop(c->ctx, table);                                                      // release the table
}                                                                               // in a timed round the checks are on the clock too
static void run(client *c, enum operation op, bool full)                        // run: one cell, checked
{                                                                               // one call per invocation: the timed unit
    l_val value;                                                                // the vector reply (small or bulk), read below
    size_t count;                                                               // rows to read and check
    switch (op) {                                                               // by cell
    case EVAL_ONE:                                                              // eval-scalar: one eval, one atom back
        check_value(scalar(c, evaluate(c, L_STR("42"))), 42);                   // 42: the cheapest round trip
        return;                                                                 // the atom was checked; no rows to read
    case CALL_ONE:                                                              // call-scalar: one call, one atom each way
        check_value(scalar(c, call_int(c, L_STR("sdk_ipc_inc"), 41)), 42);      // inc 41 is 42
        return;                                                                 // the atom was checked; no rows to read
    case EVAL_SMALL:                                                            // eval-vector: 128 i64 back
        value = evaluate(c, L_STR("sdk_ipc_small"));                            // the small vector
        count = SMALL;                                                          // 128 rows
        break;                                                                  // its lanes are checked after the switch
    case CALL_SMALL:                                                            // call-vector: a call that returns 128 i64
        value = call_int(c, L_STR("sdk_ipc_return"), SMALL);                    // the server returns 128 lanes
        count = SMALL;                                                          // 128 rows
        break;                                                                  // from here on it is read like the vector of eval-vector
    case EVAL_BULK:                                                             // eval-bulk: the whole bulk column back
        value = evaluate(c, L_STR("sdk_ipc_bulk"));                             // the bulk vector
        count = c->lanes;                                                       // every lane
        break;                                                                  // how it is read depends on the access mode
    case EVAL_TABLE:                                                            // eval-table: the whole table back
        run_table(c, full);                                                     // checks its own columns
        return;                                                                 // nothing more to read
    case CALL_BULK_IN: {                                                        // call-bulk-in: send the bulk column
        l_val argument;                                                         // the array sent
        l_slice input = {.type = L_I64, .len = c->lanes, .data = c->source};    // the source, as an i64 slice
        l_target target = {.text = L_STR("sum")};                               // L's sum
        require(c, l_array(c->ctx, input, L_NONE, &argument, &c->err));         // copy the slice into an L array
        require(c, l_call(c->conn, target, &argument, 1, &value, &c->err));     // the server sums it
        l_drop(c->ctx, argument);                                               // the argument is spent
        check_value(scalar(c, value), c->sum);                                  // the server's sum must equal ours
        return;                                                                 // the reply was an atom
    }                                                                           // the only cell whose request is large, not its reply
    default:                                                                    // no other cells
        abort();                                                                // an unknown cell is a harness bug
    }                                                                           // only the three vector cells come here
    const int64_t *rows = read_rows(c, value, count);                           // the vector rows
    if (full) {                                                                 // full: every row
        for (size_t i = 0; i < count; ++i) check_value(rows[i], lane(i));       // each row against its generator
    } else {                                                                    // not full: the ends only
        check_value(rows[0], lane(0));                                          // the first row
        check_value(rows[count - 1], lane(count - 1));                          // the last row
    }                                                                           // a reply that is too long would pass here, if it is copied
    l_drop(c->ctx, value);                                                      // release the reply
}                                                                               // the caller's clock includes the check of the ends
static void benchmark(client *c, enum operation op, size_t warm, size_t n,      // benchmark: warm, time a block, then time each call
    uint64_t *samples)                                                          // samples: per-call latencies out
{                                                                               // a full check first, so timed runs check ends only
    run(c, op, true);                                                           // the first run checks every row
    for (size_t i = 0; i < warm; ++i) run(c, op, false);                        // warm-up runs
    uint64_t start = now();                                                     // block start
    for (size_t i = 0; i < n; ++i) run(c, op, false);                           // n back-to-back runs: throughput
    uint64_t elapsed = now() - start;                                           // the block's wall time
    for (size_t i = 0; i < n; ++i) {                                            // again, one at a time: latency
        start = now();                                                          // a clock for this run alone
        run(c, op, false);                                                      // one run
        samples[i] = now() - start;                                             // its latency
    }                                                                           // stored after the clock was read, so storing costs the sample nothing
    printf("CASE %s %zu %" PRIu64 "\n", names[op], n, elapsed);                 // CASE: name, runs, block ns
    fputs("LATENCY", stdout);                                                   // LATENCY: one ns per run
    for (size_t i = 0; i < n; ++i) printf(" %" PRIu64, samples[i]);             // each sample
    putchar('\n');                                                              // the last sample ends the line
}                                                                               // the harness computes median and tail
static uint64_t peak_rss(void)                                                  // peak_rss: the process's high-water RSS in bytes
{                                                                               // read once, after the last cell
#ifdef __linux__                                                                // Linux: VmHWM is the high-water mark
    FILE *status = fopen("/proc/self/status", "r");                             // one line per field
    if (!status) return 0;                                                      // no status file: report 0
    char line[256];                                                             // one status line
    uint64_t kib = 0;                                                           // the HWM in KiB
    while (fgets(line, sizeof line, status)) {                                  // each line
        if (sscanf(line, "VmHWM: %" SCNu64, &kib) == 1) break;                  // the HWM line; others do not parse
    }                                                                           // without the line kib stays 0
    fclose(status);                                                             // it is read only once
    return kib * 1024;                                                          // KiB to bytes
#else                                                                           // elsewhere: getrusage
    struct rusage usage;                                                        // the usage record
    return getrusage(RUSAGE_SELF, &usage) ? 0 : (uint64_t)usage.ru_maxrss;      // ru_maxrss: bytes on macOS, the non-Linux target
#endif                                                                          // end platform split
}                                                                               // the harness wants the same unit on both systems
int main(int argc, char **argv)                                                 // main: port mode n warm bulk_n bulk_warm lanes
{                                                                               // exit 2 usage, 1 bad link or failed check, 77 wrong transport
    puts("BOOT");                                                               // BOOT stops the harness's launch clock (run.py run_client)
    fflush(stdout);                                                             // send it now
    if (argc != 8) return 2;                                                    // 7 arguments or a usage error
    uint16_t port = (uint16_t)strtoul(argv[1], NULL, 10);                       // the server's port
    const char *mode = argv[2];                                                 // tcp, uds or local
    size_t n = strtoull(argv[3], NULL, 10);                                     // timed runs per small cell
    size_t warm = strtoull(argv[4], NULL, 10);                                  // warm runs per small cell
    size_t bulk_n = strtoull(argv[5], NULL, 10);                                // timed runs per bulk cell
    size_t bulk_warm = strtoull(argv[6], NULL, 10);                             // warm runs per bulk cell
    size_t lanes = strtoull(argv[7], NULL, 10);                                 // rows in a bulk column
    if (lanes < SMALL || !n || !bulk_n) return 2;                               // the small cells need 128 lanes; zero runs is a bad call
    int want = !strcmp(mode, "tcp") ? 0 : !strcmp(mode, "uds") ? 1 : 2;         // tcp 0, uds 1, anything else local 2
    l_conn_opts opts = L_TCP_OPTS(L_STR("127.0.0.1"), port);                    // tcp to loopback by default
    opts.wire = L_V4;                                                           // the v4 wire
    opts.connect_ms = 5000;                                                     // 5 s to connect
    opts.io_ms = 30000;                                                         // 30 s per read or write
    if (want != 0) {                                                            // not tcp: a local endpoint
        opts.endpoint = want == 1 ? L_UDS_PORT : L_LOCAL;                       // uds on the port, else the local transport
#ifdef L_BENCH_MAPPED                                                           // mapped build: local means the shm transport
        if (want == 2) opts.endpoint = L_SHM;                                   // local becomes shared memory
#endif                                                                          // without it L may fall back to a socket
        opts.address = (l_bytes){0};                                            // local endpoints take no host
    }                                                                           // opts has all that open needs
    Dl_info library;                                                            // the loaded libl
    void *entry = dlsym(RTLD_DEFAULT, "l_start");                               // any SDK symbol names its library
    if (!entry || !dladdr(entry, &library)) return 1;                           // no symbol or no library: wrong link
    printf("LIB %s\n", library.dli_fname);                                      // LIB: which libl this run measured
    const char *workflow = getenv("L_IPC_BENCH_RECEIVE_ONLY");                  // L_IPC_BENCH_RECEIVE_ONLY=1: eval-bulk only
    int receive_only = workflow && !strcmp(workflow, "1");                      // only "1" turns receive-only on
    const char *table_mode = getenv("L_IPC_BENCH_TABLE");                       // L_IPC_BENCH_TABLE=1: the table cell only
    bool table = table_mode && !strcmp(table_mode, "1");                        // only "1" turns table mode on
    bool seeding = getenv("L_IPC_BENCH_SEED") != NULL;                          // L_IPC_BENCH_SEED: seed the server and exit
    const char *access = getenv("L_IPC_BENCH_ACCESS");                          // L_IPC_BENCH_ACCESS=span: borrow, do not copy
    bool borrow = access && !strcmp(access, "span");                            // only "span" borrows; anything else copies
    bool need_source = !receive_only || seeding;                                // sends need the source: all but receive-only, and seeding always
    int64_t *source = need_source ? malloc(lanes * sizeof *source) : NULL;      // the bulk payload, sent by seed and call-bulk-in
    int64_t *result = borrow ? NULL : malloc(lanes * sizeof *result);           // the copy target, unless borrowing
    uint64_t *samples = malloc((n > bulk_n ? n : bulk_n) * sizeof *samples);    // room for the larger sample count
    if ((need_source && !source) || (!borrow && !result) || !samples) abort();  // any allocation failed
    client c = {.lanes = lanes, .source = source, .result = result, .span =     // the client and its buffers
        borrow};                                                                // span when borrowing
    if (source && !table) {                                                     // a vector payload: fill it and its sum
        for (size_t i = 0; i < lanes; ++i) c.sum += source[i] = lane(i);        // each lane, summed for call-bulk-in
    }                                                                           // the sum is what the server must answer
    const l_opts context = L_CLIENT_OPTS;                                       // client options
    uint64_t begin = now();                                                     // start-up clock
    require(&c, l_start(&context, &c.ctx, &c.err));                             // boot the client
    uint64_t started = now();                                                   // boot done
    require(&c, l_open(c.ctx, &opts, &c.conn, &c.err));                         // open the connection to the server
    uint64_t opened = now();                                                    // connect done
    if (seeding) {                                                              // seed mode: load the server, then exit
        int64_t actual = scalar(&c, evaluate(&c, L_STR("sdk_ipc_tag[]")));      // which transport the server saw
        printf("TRANSPORT %" PRId64 "\n", actual);                              // the harness checks the transport
        check_value(actual, 0);                                                 // the seeder must use tcp
        seed(&c, source, table);                                                // send the bulk column or the table
        l_close(c.conn);                                                        // the server sees the disconnect
        l_stop(c.ctx);                                                          // free the client context
        free(samples);                                                          // release the samples
        free(result);                                                           // release the copy target
        free(source);                                                           // release the source
        puts("SEEDED");                                                         // the harness waits for SEEDED
        return 0;                                                               // seed mode ends here: no cells run
    }                                                                           // from here on this process is a client under test
    run(&c, EVAL_ONE, false);                                                   // the first call: START's first-call ns is open to here
    uint64_t first = now();                                                     // first call done
    int64_t actual = scalar(&c, evaluate(&c, L_STR("sdk_ipc_tag[]")));          // which transport the server saw
    printf("TRANSPORT %" PRId64 "\n", actual);                                  // TRANSPORT: the harness checks the mode it asked for
    if (want != actual) return 77;                                              // 77: the asked-for transport did not take
    printf("START 0 %" PRIu64 " %" PRIu64 " %" PRIu64 "\n",                     // START: boot ns, boot+connect ns, first-call ns
           started - begin, opened - begin, first - opened);                    // both from begin; first call from opened
#ifdef L_BENCH_SCAN                                                             // scan mode: the acquire/scan split first
    payload(&c, table, bulk_warm, bulk_n);                                      // the payload cell
#endif                                                                          // only this build has the kernel
    int first_op = table ? EVAL_TABLE : receive_only ? EVAL_BULK : EVAL_ONE;    // first cell: table, eval-bulk or eval-scalar
    int last_op = table ? EVAL_TABLE : receive_only ? EVAL_BULK : CALL_BULK_IN; // last cell: table, eval-bulk or call-bulk-in
    for (int i = first_op; i <= last_op; ++i) {                                 // each cell
        int bulk = i >= EVAL_BULK;                                              // bulk cells take the bulk counts
        benchmark(&c, (enum operation)i, bulk ? bulk_warm : warm, bulk ? bulk_n // warm, then n timed runs
            : n, samples);                                                      // the samples buffer
    }                                                                           // each has printed its two lines
    begin = now();                                                              // disconnecting and stopping count together
    l_close(c.conn);                                                            // the server sees the disconnect
    l_stop(c.ctx);                                                              // free the client context
    printf("CLOSE %" PRIu64 "\n", now() - begin);                               // CLOSE: teardown ns
    printf("PEAK_RSS %" PRIu64 "\n", peak_rss());                               // PEAK_RSS: high-water bytes
    free(samples);                                                              // release the samples
    free(result);                                                               // release the copy target
    free(source);                                                               // release the source
    return 0;                                                                   // 0: every cell passed its checks
}                                                                               // any failure has left earlier with its own code
#endif                                                                          // L_BENCH_SCANNER
