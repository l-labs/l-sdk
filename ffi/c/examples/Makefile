# Makefile — ffi/c/examples.  Fourteen examples, three build lines, no CMake.
#
#     make            build every example
#     make run        build them and run ./run_all.sh
#     make clean      remove the binaries and the .so files
#
# Overridable:
#     make L_LIB_DIR=/path/to/sdk/lib     # libl (01, 07, client/), libembedl (02, 05)
#     make CC=gcc
#     make STRICT="-Wall -Wextra -Werror"   # every example (run_all.sh sets it)
#     make run L_BIN=/path/to/l          # run_all.sh uses this executable
#
# These lines are deliberately plain: copy one into your own build and it
# works, because nothing here depends on CMake.

# Detect macOS for loader options
UNAME_S := $(shell uname -s)
# Allow callers to choose a C compiler
CC      ?= cc
# Leave warning policy to the caller
STRICT  ?=

# The SDK's shared libraries: unpack a release's lib/ here, or pass
# L_LIB_DIR (or LCLIENT and LIBL, one file each).
# Default to the unpacked SDK library directory
L_LIB_DIR ?= ../../../lib
# Select the platform shared library suffix
SO        := $(if $(filter Darwin,$(UNAME_S)),dylib,so)

# ── Examples 01, 07 and client/: IPC clients, on libl ─────────────────────────
# Locate the IPC provider
LCLIENT ?= $(L_LIB_DIR)/libl.$(SO)
# Compile a program against the SDK header
APP_CFLAGS := -O3 -std=c99 -I ..
# Link the client and thread support with a runtime path
IPC_LIBS = $(LCLIENT) -pthread -Wl,-rpath,$(dir $(abspath $(LCLIENT)))

# ── Examples 02 and 05: L in your process, on libembedl ───────────────────────
# Locate the embedded provider
LIBL ?= $(L_LIB_DIR)/libembedl.$(SO)
# Link the engine and thread support with a runtime path
EMBED_LIBS = $(LIBL) -pthread -Wl,-rpath,$(dir $(abspath $(LIBL)))

# ── Examples 03, 04, 06: shared objects L dlopens ─────────────────────────────
# No link flags at all: a `2:` plugin resolves l.h's symbols out of the L
# process that loads it.  macOS needs -undefined dynamic_lookup to allow that
# at link time; on Linux undefined symbols in a .so are already fine.
# Position-independent. Without -fvisibility=hidden a function of a plugin that
# has the name of one of L's own is replaced by L's.
PLUGIN_CFLAGS := -O3 -fPIC -shared -fvisibility=hidden -I ..

ifeq ($(UNAME_S),Darwin)                                                        # Handle the macOS dynamic linker
  # Resolve plugin references from the loading process
  PLUGIN_LDFLAGS = -undefined dynamic_lookup
endif                                                                           # Use the default linker policy elsewhere

# One program per topic, each run against a server
CLIENTS := 07_local 08_items $(basename $(wildcard client/*.c))
# The programs that run L inside
EMBED := 02_embed 05_build
# List outputs shared by the build and cleanup rules
TARGETS := 01_ipc_client $(CLIENTS) $(EMBED) 03_plugin.so 04_fuse.so 06_feed.so

.PHONY: all run clean                                                           # Run these actions even if matching files exist
all: $(TARGETS)                                                                 # Build every example by default

01_ipc_client $(CLIENTS): %: %.c ../l.h $(LCLIENT)                              # Rebuild when the client source, header or library changes
# Link a standalone IPC client
	$(CC) $(APP_CFLAGS) $(STRICT) $(LDFLAGS) -o $@ $< $(IPC_LIBS)

$(EMBED): %: %.c ../l.h $(LIBL)                                                 # Track the embedding source, header and provider
# Build the in-process example
	$(CC) $(APP_CFLAGS) $(STRICT) $(LDFLAGS) -o $@ $< $(EMBED_LIBS)

%.so: %.c ../l.h                                                                # Track the plugin source and the header
# Build a plugin L loads
	$(CC) $(PLUGIN_CFLAGS) $(STRICT) $(PLUGIN_LDFLAGS) -o $@ $<

run: all                                                                        # Prepare every binary before testing
# Exercise the examples with the selected host
	./run_all.sh

clean:                                                                          # Define cleanup independently of the build
# Discard example binaries and debug bundles
	rm -rf $(TARGETS) *.dSYM
