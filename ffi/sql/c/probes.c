#include "probes.h"                                                             // provider lsql USDT definitions

#if defined(__linux__) && defined(__x86_64__)                                   // Linux x86-64 semaphore storage
__attribute__((used, section(".probes"), aligned(64), visibility("hidden")))    // writable PROGBITS cache line, outside .dynsym
volatile unsigned short lsql_probe_sem[16];                                     // zero-initialized per-probe attach counters
#endif                                                                          // other systems have no semaphores

#define LSQL_DEF(n)                                                             /* emit hidden fire + isenabled helpers */ \
LSQL_HID void lsql_fire_##n(int64_t a, int64_t b, int64_t c, int64_t d,         /* fire probe n with 5 words */ \
                            int64_t e) {                                        /* hidden linkage for Rust FFI */ \
    LSQL_P5(n, a, b, c, d, e);                                                  /* emit USDT site */ \
}                                                                               /* a tracer that is not attached costs one nop here */ \
LSQL_HID int lsql_on_##n(void) {                                                /* query whether probe n is armed */ \
    return LSQL_ON(n) ? 1 : 0;                                                  /* 1 if traced, 0 otherwise */ \
}                                                                               // one pair of functions for each probe

LSQL_DEF(query__start)                                                          // a statement arrives
LSQL_DEF(query__done)                                                           // it is answered, or has failed
LSQL_DEF(parse__start)                                                          // the text goes to the parser
LSQL_DEF(parse__done)                                                           // the parser accepts or refuses it
LSQL_DEF(plan__start)                                                           // names are known, the planner starts
LSQL_DEF(plan__done)                                                            // the operators are chosen
LSQL_DEF(pushdown__start)                                                       // L starts to filter or aggregate a table
LSQL_DEF(pushdown__done)                                                        // L is done with that table
LSQL_DEF(bridge__col)                                                           // one column goes from L to Arrow
LSQL_DEF(exec__start)                                                           // the operators start
LSQL_DEF(exec__done)                                                            // the last batch is there
LSQL_DEF(materialize__start)                                                    // the answer is turned into an L table
LSQL_DEF(materialize__done)                                                     // that table is whole
LSQL_DEF(error)                                                                 // a failure, with its phase and message

#undef LSQL_DEF                                                                 // the names it needs do not exist outside this file
