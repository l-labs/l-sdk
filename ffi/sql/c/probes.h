#ifndef LSQL_PROBES_H                                                           // guard: probes.c includes this once
#define LSQL_PROBES_H                                                           // a second inclusion is empty

#include <stdint.h>                                                             // int64_t for probe payload words

enum {                                                                          // probe ids: index lsql_probe_sem and name each site
    LP_query__start, LP_query__done,                                            // query entry and exit
    LP_parse__start, LP_parse__done,                                            // SQL lex, parse, and dialect rewrite
    LP_plan__start, LP_plan__done,                                              // logical + physical query planning
    LP_pushdown__start, LP_pushdown__done,                                      // native L filter and column pushdown
    LP_bridge__col,                                                             // per-column L-to-Arrow crossing mode
    LP_exec__start, LP_exec__done,                                              // vectorized physical plan execution
    LP_materialize__start, LP_materialize__done,                                // Arrow-to-L result materialization
    LP_error,                                                                   // structured SQL failure with phase and span
    LP_COUNT                                                                    // not a probe: how many there are
};                                                                              // the numbers index the 16 semaphores, so 16 is the most

#define LSQL_HID __attribute__((visibility("hidden")))                          // keep every helper out of .dynsym

#if defined(__linux__) && defined(__x86_64__)                                   // Linux x86-64: ELF stapsdt notes + .probes semaphores
extern LSQL_HID volatile unsigned short lsql_probe_sem[16];                     // tracer-bumped counts, 64B cache-line aligned
#define LSQL_ON(n) __builtin_expect(lsql_probe_sem[LP_##n] != 0, 0)             // skip arg prep while no tracer holds probe n
#define LSQL_P5(n,a,b,c,d,e) __asm__ volatile(                                  /* LSQL_P5: 1-byte nop + stapsdt note, 5 args */ \
    ".Lsp%=:nop\n"                                                              /* 0x90 nop site for kernel uprobe emulation */ \
    ".pushsection .note.stapsdt,\"o\",\"note\",.Lsp%=\n.balign 4\n"             /* note linked to site section */ \
    ".4byte 2f-1f,4f-3f,3\n1:.asciz \"stapsdt\"\n2:.balign 4\n"                 /* ELF note header: type 3, stapsdt */ \
    "3:.8byte .Lsp%=,_.stapsdt.base,lsql_probe_sem+2*%c5\n"                     /* pc, base anchor, semaphore slot */ \
    ".asciz \"lsql\"\n.asciz \"" #n "\"\n"                                      /* provider lsql and probe name */ \
    ".asciz \"-8@%0 -8@%1 -8@%2 -8@%3 -8@%4\"\n4:.balign 4\n.popsection\n"      /* five signed 64-bit word args */ \
    ".ifndef _.stapsdt.base\n.pushsection .stapsdt.base,\"aG\",\"progbits\","   /* one base anchor per object */ \
    ".stapsdt.base,comdat\n.weak _.stapsdt.base\n.hidden _.stapsdt.base\n"      /* comdat weak hidden anchor */ \
    "_.stapsdt.base:.space 1\n.size _.stapsdt.base,1\n.popsection\n.endif\n"    /* 1-byte anchor for prelink math */ \
    :: "nr"((int64_t)(a)), "nr"((int64_t)(b)), "nr"((int64_t)(c)),              /* args 0..2 in reg or imm */ \
       "nr"((int64_t)(d)), "nr"((int64_t)(e)), "n"(LP_##n))                     // args 3..4 and constant slot id
#elif defined(__APPLE__) && defined(__aarch64__)                                // macOS arm64: ld64 rewrites calls into __dof_lsql
#define LSQL_META                                                               /* LSQL_META: ld64 DOF stability metadata */ \
    ".reference ___dtrace_stability$lsql$v1$"                                   /* stability triples */ \
    "1_1_0_1_1_0_1_1_0_1_1_0_1_1_0\n"                                           /* all 1_1_0 */ \
    ".reference ___dtrace_typedefs$lsql$v2"                                     // provider typedefs anchor
#define LSQL_ON(n) __builtin_expect(({                                          /* LSQL_ON: ld64 turns bl into mov x0,#0 */ \
    register int64_t en_ __asm__("x0");                                         /* answer returned in x0 */ \
    __asm__ volatile("bl ___dtrace_isenabled$lsql$" #n "$v1\n"                  /* is-enabled stub patched by DTrace */ \
                     LSQL_META : "=r"(en_) : "n"(LP_##n));                      /* check name against LP_ enum */ \
    en_ != 0;                                                                   /* nonzero when tracer is attached */ \
}), 0)                                                                          // cold branch when untraced
#define LSQL_P5(n,a,b,c,d,e) do {                                               /* LSQL_P5: five args in x0..x4, ld64 nops bl */ \
    int64_t a_=(a), b_=(b), c_=(c), d_=(d), e_=(e);                             /* evaluate before pinning regs */ \
    register int64_t r0_ __asm__("x0")=a_, r1_ __asm__("x1")=b_;                /* pinned to the registers of the first two arguments */ \
    register int64_t r2_ __asm__("x2")=c_, r3_ __asm__("x3")=d_;                /* the third and fourth */ \
    register int64_t r4_ __asm__("x4")=e_;                                      /* and the last: no stack is used */ \
    __asm__ volatile("bl ___dtrace_probe$lsql$" #n "$v1\n" LSQL_META            /* probe call rewritten to nop by ld64 */ \
                     :: "r"(r0_), "r"(r1_), "r"(r2_), "r"(r3_), "r"(r4_),       /* the empty output list, then what the call reads */ \
                        "n"(LP_##n));                                           /* compile-time id check */ \
} while (0)                                                                     // so a macro call ends in a semicolon like a function
#else                                                                           // other targets: type-checked no-op
#define LSQL_ON(n) 0                                                            // never armed
#define LSQL_P5(n,a,b,c,d,e) ((void)sizeof((a)+(b)+(c)+(d)+(e)+LP_##n))         // args checked, never evaluated
#endif                                                                          // every platform now has both macros

#endif                                                                          // the guard that line 1 opened
