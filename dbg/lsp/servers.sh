#!/bin/sh
# servers.sh: name the language servers of the plugin that are not on the PATH.
# Claude Code runs it when a session starts. It reads the PATH and nothing else,
# writes no file, and prints nothing if all of them are there.
no=                                                                             # the missing ones
for s in l clangd rust-analyzer pyright-langserver; do                          # as in .claude-plugin/plugin.json
  command -v "$s" > /dev/null 2>&1 || no="$no, $s"                              # only looks, starts nothing
done                                                                            # all four
[ -n "$no" ] || exit 0                                                          # nothing to say
no="Language servers of the L plugin not on the PATH: ${no#, }"                 # one line that names them
ask='"hookEventName":"SessionStart","additionalContext":'                       # this way the assistant knows it too
echo "{\"systemMessage\":\"$no\",\"hookSpecificOutput\":{$ask\"$no\"}}"         # and this way the user reads it
