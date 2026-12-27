# Set up the SDK for C

Get the library, compile a first program and run it. You need a C99 compiler.
[README.md](README.md) then lists the examples.

## Contents

- [1. Get the SDK](#1-get-the-sdk)
- [2. Make a value](#2-make-a-value)
- [3. Compile and run](#3-compile-and-run)
- [When something is wrong](#when-something-is-wrong)

## 1. Get the SDK

Do [Set up](../../README.md#set-up) in the main README, on Linux or macOS,
and stay in its shell: the commands below use its `L_SDK` and `L_LIB_DIR`.
It goes on to a first query to a server. See
[Install](../../docs/SDK.md#install) for the supported platforms. The
[C guide](../../docs/guides/C.md) then runs L inside your process with
`libembedl`.

## 2. Make a value

Save this as `example.c`. It needs neither a server nor an interpreter.

<!-- sdk-doc main: return run(); -->
```c
#include <l.h>                                     // the C SDK: types, calls and statuses

int run(void)                                      // 0 when the round trip works
{                                                                               // Start a local atom round trip
    l_opts opts = L_CLIENT_OPTS;                   // a client: no interpreter in this process
    l_ctx *ctx;                                    // the context: owns every value
    l_val v;                                       // an owned handle, once l_atom returns
    int64_t x = 42, y;                             // boxed into L, then copied back out
    l_err err;                                     // the message, when a call fails
    l_status s = l_start(&opts, &ctx, &err);       // start; this thread becomes the owner
    if (s) return s;                               // start failed: nothing to stop
    s = l_atom(ctx, L_I64, &x, &v, &err);          // box x as a long atom; v is ours to drop
    if (!s) s = l_unbox(ctx, v, L_I64, &y, &err);  // copy it back; the type must match exactly
    return l_stop(ctx) || s || y != x;             // stop frees v; nonzero on any failure
}                                                                               // Report success only after checking the copied integer
```

## 3. Compile and run

```sh
{ cat example.c; printf '\nint main(void) { return run(); }\n'; } > main.c      # Wrap the sample in a standalone entry point
# Compile against the SDK header and client library
cc -O3 -std=c99 -I"$L_SDK/include" main.c -L"$L_LIB_DIR" -ll \
  -pthread -Wl,-rpath,"$L_LIB_DIR" -o example                                   # Set the runtime search path and link thread support
./example                                                                       # Run the round trip
```

Success exits with status zero. For embedding, link `-lembedl` and start
with `L_EMBED_OPTS`.
`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

C needs two folders of the SDK archive, `include/` and `lib/`. Beside them are
`rust/`, `c/` with a plugin to copy, `examples/` with the client programs,
`LICENSE` and a `README`.

## When something is wrong

| What you see | Why, and what to do |
| --- | --- |
| `l.h: No such file or directory`, or `'l.h' file not found` | `L_SDK` isn't set in this shell: do [Set up](../../README.md#set-up) again |
| ``undefined reference to `l_start'`` | `-L"$L_LIB_DIR"` is missing, or `L_LIB_DIR` isn't set: `-ll` found another library of that name |
| `error while loading shared libraries: libl.so.5`, or `Library not loaded` on macOS | The program can't find the library: link with `-Wl,-rpath,"$L_LIB_DIR"` |
| `L_UNSUPPORTED` from `l_start` | `L_EMBED_OPTS` needs `-lembedl` |
| `L_IO` from `l_open` | No server listens on that port |
| `this 30-day evaluation term is invalid or expired`, exit status 3 | A release starts for 30 days: take a newer one |
| Exit status 4 and what the processor lacks | Take [the archive for your processor](../../README.md#choose-your-setup) |
