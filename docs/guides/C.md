# Run L from C

Do [Set up](../../README.md#set-up) first and stay in its shell, at the LSDk
root. [Query a server](../../README.md#c) runs the first client with `libl`.
It uses `L_CLIENT_OPTS` and `L_TCP_OPTS`. This guide goes on with
`libembedl`. You need a C99 compiler.

## Contents

- [Run L in this process](#run-l-in-this-process)
- [Where to go on](#where-to-go-on)

## Run L in this process

`libembedl`, in the SDK archive or in the `l_native` wheel without lPy, is for
customers with an Enterprise licence from L Labs PBC only. lPy is for everyone.

This example needs only the SDK. Link one provider per executable.
Use `L_EMBED_OPTS` with `L_HOST_OPTS` for an in-process connection.
Start on the thread that will use the interpreter. After shutdown,
start a new process for a new interpreter.

```sh
# Build the embedded example against libembedl
cc -O3 -std=c99 -Iffi/c ffi/c/examples/02_embed.c -L"$L_LIB_DIR" -lembedl \
  -pthread -Wl,-rpath,"$L_LIB_DIR" -o "$work/embed"                             # Link thread support and set the runtime path
"$work/embed"                                                                   # Run L in the example process
```

Expect `sum til 100 == 4950`, an IBM price sum of `40f` and
`02_embed: PASS`. The example deliberately triggers a type error and
checks that L refuses a second start.

## Where to go on

- The [C README](../../ffi/c/README.md#examples) lists the other examples and
  the command that runs them all.
- [Every call, with an example](../SDK.md#api-every-call-and-every-name).
- [What an embedded start and stop do to the process](../SDK.md#what-an-embedded-start-and-stop-do-to-the-process):
  signals, threads, open ports.
- [USDT probes](../SDK.md#usdt-probes): watch the calls of a running program
  with a tracer.
