// 03_plugin.c: a NEW VERB written in C, which L loads.
//
// The direction is the opposite of 01 and 02: L is the host and your
// library is the guest.  `2:` binds an entry at a POSITIVE arity, and at a
// positive arity a compressed column arrives as a plain vector that you can
// copy out with l_read.
//
//   BUILD (macOS)
//     cc -O3 -fPIC -shared -fvisibility=hidden -I .. 03_plugin.c -o 03_plugin.so
//        -undefined dynamic_lookup
//   BUILD (Linux: the same line without the -undefined flag)
//     cc -O3 -fPIC -shared -fvisibility=hidden -I .. 03_plugin.c -o 03_plugin.so
//   In a release's SDK folder l.h is elsewhere: -I ../../include there.
//
// -fvisibility=hidden keeps the names of your own functions inside: without it,
// a function of yours that has the name of one of L's own is replaced by L's.
// L_PLUGIN and L_ABI make visible what L has to find.
//
// NO LINK FLAGS.  The host supplies the SDK symbols: a plugin resolves l.h's
// calls out of the L that loads it, and L_ABI() checks that at load time.
// The file must be named 03_plugin.so and loaded WITHOUT the extension:
// `` `:./03_plugin ``.
//
//   RUN
//     l -q < 03_plugin.q
//
// WHY THIS EXAMPLE AND NOT 04
//   ema is a RECURRENCE: s[i] depends on s[i-1].  It cannot be tiled or split
//   across pool workers, so it gains nothing from l_pfor.  Reach for the
//   fusion kernel (04_fuse.c) when the work IS data-parallel; reach for a
//   plugin like this when the work is serial, stateful, or calls a library
//   that wants a flat array.
//
// THE CONTRACT (l.h, "Plugins")
//   L_ABI() once per library, then L_PLUGIN(name) and a body per entry.
//   args are LENT until the entry returns: never drop one.
//   On L_OK, *out must be a value the entry owns (l_fill makes one).
//   On failure, return the status and put the text in err: L raises that
//   text, so L_TYPE with "type" arrives in L as 'type.
#include "l.h"                                                                  // the SDK: plugin entry, values and errors
#include <math.h>                                                               // isnan
#include <string.h>                                                             // memcpy, strlen

L_ABI()                                                                         // once per library: L checks the ABI first

// fail: return status s with text t in err, which L raises.
static l_status fail(l_err *err, l_status s, const char *t)                     // L raises the text, not the status
{                                                                               // one place for all refusals of this file
    if (err) {                                                                  // err may be NULL in an l_fill callback
        err->len = strlen(t);                                                   // a short literal, well under L_ERR_CAP
        memcpy(err->message, t, err->len);                                      // no terminator: L reads len bytes
    }                                                                           // l_info and l_read fill err themselves
    return s;                                                                   // preserve the original failure status
}                                                                               // so that a caller can write return fail(..)

// alpha_of: the smoothing factor, as a double, from any numeric ATOM.
// l_unbox copies an atom only at its own type, so read it at that type
// and widen in C.  A null (a NaN, or the minimum of an integer type)
// lands outside (0,1] and the domain test refuses it.
static l_status alpha_of(l_ctx *ctx, l_val x, double *a, l_err *err)            // read a numeric weight into double precision
{                                                                               // *a is set only with L_OK
    union { uint8_t g; int16_t h; int32_t i; int64_t j; float e; double f; } u; // one slot per lane width
    l_meta m;                                                                   // x's shape and type
    l_status s = l_info(ctx, x, &m, err);                                       // L_ARG here would be a bug of L's, not of the caller
    if (s) return s;                                                            // l_info has set err
    if (m.kind != L_ATOM) return fail(err, L_TYPE, "type");                     // a vector or list is not an alpha
    switch (m.type) {                                                           // the numeric atoms; anything else is type
    case L_BOOL: case L_BYTE: case L_I16: case L_I32:                           // widths that a double holds exactly
    case L_I64: case L_F32: case L_F64: break;                                  // a long beyond 2^53 is rounded, far outside (0,1]
    default: return fail(err, L_TYPE, "type");                                  // a symbol, char, temporal, guid or ::
    }                                                                           // u can hold every type that is left
    s = l_unbox(ctx, x, m.type, &u, err);                                       // exact type, as l_info reported it
    if (s) return s;                                                            // avoid reading the union on failure
    switch (m.type) {                                                           // widen each width to double
    case L_BOOL: case L_BYTE: *a = u.g; break;                                  // uint8
    case L_I16: *a = u.h; break;                                                // the null -32768 stays negative, so domain refuses it
    case L_I32: *a = u.i; break;                                                // its null is negative as well
    case L_I64: *a = (double)u.j; break;                                        // a long may round; a weight never comes near that
    case L_F32: *a = u.e; break;                                                // a real 0.1 becomes a double near 0.1, not 0.1
    default: *a = u.f; break;                                                   // L_F64
    }                                                                           // a null weight is still possible
    return L_OK;                                                                // the entry tests 0 < a <= 1 for all types at once
}                                                                               // one test there, not one for each type

// One call of ema: what the l_fill callback needs.
typedef struct { l_ctx *ctx; l_val xs; double a; } ema_job;                     // lives on ema's stack while l_fill runs

// run: l_fill lends the output lanes; copy xs into them with l_read
// (it works for stored columns too), then run the recurrence in place:
//     s[i] = alpha*x[i] + (1-alpha)*s[i-1]
// seeded on the first non-null.  A null input passes THROUGH: the output
// is null there and the state is untouched, so a gap poisons nothing.
static l_status run(void *data, size_t n, void *user, l_err *err)               // called once, on L's thread
{                                                                               // no second buffer: o is input first, output later
    ema_job *j = (ema_job *)user;                                               // C++ needs the casts; C accepts them
    double *o = (double *)data, a = j->a, b = 1.0 - a, st = NAN;                // st: NaN is "no observation yet"
    l_status s = l_read(j->ctx, j->xs, 0, L_F64, n, o, err);                    // every lane of xs, into the output
    if (s) return s;                                                            // ema below drops the vector that is not filled
    for (size_t i = 0; i < n; i++) {                                            // in order: each value needs the last one
        double v = o[i];                                                        // o[i] is about to be overwritten
        if (isnan(v)) continue;                                                 // a float null is a NaN: pass it through
        if (isnan(st)) st = v;                                                  // seed on the first observation
        else {                                                                  // every later price
            double fresh = a * v;                                               // two named products, then the add:
            double carry = b * st;                                              // the same rounding as 03_plugin.q's
            st = fresh + carry;                                                 // L definition, bit for bit
        }                                                                       // st is never NaN again
        o[i] = st;                                                              // no later step reads this price
    }                                                                           // a column of nulls comes back unchanged
    return L_OK;                                                                // l_fill makes the vector immutable
}                                                                               // st dies here: calls share nothing

// ema[alpha; xs]: the exponential moving average of a float vector.
// alpha is any numeric ATOM in (0,1]; xs is a float VECTOR.
L_PLUGIN(ema)                                                                   // L binds it with `:./03_plugin 2:(`ema;2)
{                                                                               // args are lent: nothing here drops them
    ema_job j = { ctx, args[1], 0 };                                            // args[1] is xs, lent for this call
    l_meta m;                                                                   // its length is the length of the result
    l_status s;                                                                 // returned as it came, with err filled
    *out = 0;                                                                   // so a failure before l_fill leaves nothing to drop
    if (len < 2) return fail(err, L_ARG, "rank");                               // bound at arity 2, so never in practice
    s = alpha_of(ctx, args[0], &j.a, err);                                      // any numeric atom will do
    if (s) return s;                                                            // "type", or l_info's own error
    s = l_info(ctx, j.xs, &m, err);                                             // before the range of alpha is looked at: 'type comes before 'domain
    if (s) return s;                                                            // err has the text already
    if (m.kind != L_VECTOR || m.type != L_F64) return fail(err, L_TYPE, "type");// a long vector is refused: this verb converts nothing
    if (!(j.a > 0.0 && j.a <= 1.0)) return fail(err, L_ARG, "domain");          // NaN fails this test too
    s = l_fill(ctx, L_F64, m.len, L_NONE, run, &j, out, err);                   // one owned float vector, filled once
    if (s && *out) { l_drop(ctx, *out); *out = 0; }                             // filled but failed: it is ours to drop
    return s;                                                                   // on L_OK, *out is owned: L takes it
}                                                                               // the average is as long as xs, null for null
