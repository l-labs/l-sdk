#!/bin/sh
# install.sh: put L, its libraries, its plugins and its Python into one folder.
#
#   ./install.sh                  ask, show what will change, ask once more
#   ./install.sh --yes            ask nothing and take the defaults
#   ./install.sh --help           every option
#
# The folder is ~/l, where L itself looks when nothing is set. Nothing outside
# it is written, except one block in the shell file that you name, and, after a
# yes, the plugin's entry in the settings of Claude Code, by claude itself. No
# sudo, no system package, and nothing is deleted that this script didn't write.
# It is POSIX sh: dash runs it, and so does the bash 3.2 of a Mac.
#
# An update is unpacked beside the old release, in PLACE/.new, and tried there.
# Once .new/READY exists, the next start of this script goes on to the end.
# Before that the next start throws .new away, and nothing has changed.
#
# Exit status: 0 done, 1 failed, 2 wrong use, 3 and 4 as L itself gives them.

set -u                                                                          # a name that is not set is a mistake here
umask 022                                                                       # others may read the place, not write to it
REPO=l-labs/l-sdk                                                               # where the releases are
UV_FROM=https://astral.sh/uv/install.sh                                         # uv's own installer, run only after a yes
PARTS="parquet clickhouse sql python vscode"                                    # what --without can leave out
VARS="PATH LHOME PKG_CONFIG_PATH LD_LIBRARY_PATH"                               # what --set and --no-set can name
VALUED="--dir --from --release --cpu --without --python --venv"                 # the options that take a value...
VALUED="$VALUED --python-program --set --no-set --shell-file"                   # ...and the rest of them
MODULES="numpy pandas polars pyarrow"                                           # what l can convert to and from
ITEMS="bin lib include q rust wheels examples agent vscode l64 m64"             # the folders that belong to a release...
ITEMS="$ITEMS sql.q p.q env.sh env.fish install.sh"                             # ...and its files beside them
BEGIN='# >>> L >>>' END='# <<< L <<<'                                           # around the block in the shell file
MARK='made by install.sh of LSDk'                                               # in .new and .installed: only such a folder is ours
NL=$(printf '\n.') NL=${NL%.}                                                   # a line break, to look for in names
unset PYTHONHOME PYTHONPATH LHOME QINIT L_PQ_LIB L_CH_LIB L_SQL_LIB CDPATH      # the user's settings would hide a fault

say() { printf '%s\n' "$*"; }                                                   # one line for the reader
die() { printf 'install.sh: %s\n' "$1" >&2; exit "${2:-1}"; }                   # one line on standard error, and the end
full() { die "can't write to $new: is the disk full? Nothing was changed"; }    # any failed copy before the swap
lnk() { ln -s "$1" "$2" || full; }                                              # lnk TARGET PATH: a missing link would show only later
have() { command -v "$1" > /dev/null 2>&1; }                                    # is there such a program
in_list() { case " $2 " in *" $1 "*) return 0 ;; esac; return 1; }              # is word 1 in list 2
with() { [ "$1$no_py" != python1 ] && ! in_list "$1" "$without"; }              # is this piece wanted, and possible
there() { [ -e "$1" ] || [ -h "$1" ]; }                                         # a file, a folder, or a link to nothing

usage() {                                                                       # the answer to --help
  say "usage: install.sh [OPTION..]   (--name VALUE or --name=VALUE)"           # both forms are common
  say "  --yes             ask nothing, take the defaults"                      # needed where there is no terminal
  say "  --dir DIR         the place, ~/l by default; no blanks in its path"    # a rule of L and its tools
  say "  --from DIR        the downloaded files; no network is used"            # with their SHA256SUMS.txt
  say "  --release TAG     the release to download"                             # else this checkout's, else the newest
  say "  --cpu BUILD       lin-avx2, lin-avx512, oxi-avx512 or mac-arm64"       # else the one for this processor
  say "  --without A,B     leave out: $PARTS"                                   # any of these names
  say "  --python HOW      uv, pip or none: what makes L's own environment"     # none is --without python
  say "  --venv DIR        use this environment of yours, and make none"        # never the system's Python
  say "  --python-program PROGRAM   the Python to make it from"                 # else python3, or a newer name
  say "  --python-packages also $MODULES, from pypi.org"                        # never without this option or a yes
  say "  --set NAME        one of $VARS"                                        # may be given several times
  say "  --no-set NAME     leave that variable alone"                           # also several times
  say "  --claude          switch on the plugin for Claude Code"                # never without this option or a typed yes
  say "  --shell-file FILE where the variables go, or none"                     # else the file of your shell
  say "  --dry-run         show what would happen, and stop"                    # nothing is written
  say "  --update          a newer release, with the answers of the last time"  # from the notes in the place
  say "  --check           run the tests of every language on the place"        # tests/installed.sh
  say "  --check-all       the same with the long tests, many minutes"          # all of ClickHouse's
  say "  --uninstall       remove what this script wrote, and nothing else"     # it names what is left
}                                                                               # the caller decides the exit status

# ── questions ───────────────────────────────────────────────────────────────
ask() {                                                                         # ask VAR QUESTION DEFAULT
  ans=                                                                          # nothing typed so far
  if [ ! "$yes" ]; then                                                         # else the default stands
    printf '%s [%s] ' "$2" "$3"                                                 # the default in brackets
    IFS= read -r ans || { echo; die "no answer: nothing was changed"; }         # the terminal was closed
  fi                                                                            # an empty line is the default too
  eval "$1=\${ans:-\$3}"                                                        # into the variable that was named
}                                                                               # the value is checked by the caller

sure() {                                                                        # sure QUESTION y|n: is the answer yes
  while :; do                                                                   # until it is one of the two
    if [ "$2" = y ]; then ask ok "$1" Y/n; else ask ok "$1" y/N; fi             # capitals show the default
    case $ok in                                                                 # an empty line gives the whole text
      Y/n | y | Y | yes) return 0 ;;                                            # agreed
      y/N | n | N | no) return 1 ;;                                             # refused
    esac                                                                        # anything else is asked again
    say "Please type y or n."                                                   # not taken for either
  done                                                                          # the loop ends by an answer
}                                                                               # the status is the answer

whole() {                                                                       # whole PATH: from the root, without a / at its end
  w=$1                                                                          # as it was typed
  case $w in "~" | "~/"*) w=$HOME${w#"~"} ;; /*) ;; *) w=$PWD/$w ;; esac        # no shell has read an answer
  while [ "$w" != "${w%/}" ]; do w=${w%/}; done                                 # more than one can be typed
  printf '%s' "$w"                                                              # empty for /
}                                                                               # no link is followed

# ── the machine ─────────────────────────────────────────────────────────────
machine() {                                                                     # sets os, arch, plat, best and wheel
  sys=$(uname -s):$(uname -m) cpu=                                              # as the system names itself
  [ ! -r /proc/cpuinfo ] || cpu=$(cat /proc/cpuinfo)                            # Linux only
  if [ "$sys" = Darwin:x86_64 ] &&                                              # perhaps a translated shell...
    [ "$(sysctl -n sysctl.proc_translated 2> /dev/null)" = 1 ]; then            # ...on Apple silicon
    sys=Darwin:arm64                                                            # which runs L's build
  fi                                                                            # an Intel Mac stays what it is
  case $sys in                                                                  # the builds that exist
    Darwin:arm64) os=mac arch=m64 best=mac-arm64 plat=mac-arm64                 # one for all of them
      wheel='*macosx*arm64' ;;                                                  # the end of a wheel's name
    Linux:x86_64) os=lin arch=l64 best=lin-avx2 plat=lin-x86_64                 # this build runs on all three kinds
      wheel='*linux*x86_64'                                                     # manylinux, or linux for a local build
      case $cpu in                                                              # a better one for some
        *"model name"*Oxide*) best=oxi-avx512 ;;                                # an Oxide server
        *avx512_bitalg*avx512_vpopcntdq*) best=lin-avx512 ;;                    # Ice Lake, Zen 4 and later
        *avx2*) ;;                                                              # the common one
        *) die "L needs a processor with AVX2" ;;                               # older than all of these
      esac ;;                                                                   # the processor is known
    *) die "there is no build of L for this machine ($sys)" ;;                  # ARM Linux, an Intel Mac
  esac                                                                          # arch is L's own name for the system
}                                                                               # nothing was changed

fits() {                                                                        # sets build: is it one for this system
  build=${cpu_wish:-$best}                                                      # the user's word counts more
  case $os:$build in                                                            # L refuses a processor that lacks something
    lin:lin-avx2 | lin:lin-avx512 | lin:oxi-avx512 | mac:mac-arm64) ;;          # the four that can be
    *) die "--cpu $build is no build for this machine: $best is" 2 ;;           # a wrong word, or another system
  esac                                                                          # build stands
}                                                                               # after the last answers are read

apple_tools() {                                                                 # may cc, git and python3 be started here
  [ "$os" = lin ] || xcode-select -p > /dev/null 2>&1                           # without the tools they open a window
}                                                                               # always yes on Linux

# ── which Python ────────────────────────────────────────────────────────────
try_venv() {                                                                    # try_venv PYTHON: make a small one, and start it
  rm -rf "${tmp:?}/v"                                                           # of the last try
  "$1" -Im venv --without-pip "$tmp/v" && "$tmp/v/bin/python" -Ic ''            # a tenth of a second
} > /dev/null 2>&1                                                              # the caller says it in one line

can_python() {                                                                  # can_python PROGRAM: sets py and minor, or why
  have "$1" || return 1                                                         # not there: the last reason stands
  p=$(command -v "$1")                                                          # by its path from here on
  if [ "$p" = /usr/bin/python3 ] && ! apple_tools; then                         # a Mac's stand-in
    why="Apple's command line tools aren't here: xcode-select --install"        # what makes it a Python
    return 1                                                                    # not started
  fi                                                                            # it can be started
  m=$("$p" -Ic "$PYVER" 2> /dev/null) ||                                        # its version
    { why="$p doesn't run"; return 1; }                                         # a broken one
  case $m in 3.1[0-4]) ;; *) why="$p is $m, and lPy needs 3.10 to 3.14"         # those have a wheel
    return 1 ;; esac                                                            # too old or too new
  g='import sysconfig as s;exit(s.get_config_var("Py_GIL_DISABLED") or 0)'      # 1 for the free-threaded kind
  "$p" -Ic "$g" || { why="$p is free-threaded: lPy has no wheel"; return 1; }   # another binary interface
  if [ "$pytool" = pip ] && [ ! -d "$env" ] &&                                  # uv needs neither, nor does one that is made
    ! "$p" -Ic 'import venv, ensurepip' 2> /dev/null; then                      # Debian and Ubuntu pack them apart
    why="$p has no venv: sudo apt install python$m-venv"; return 1              # the package's name
  fi                                                                            # it has what is needed
  if [ "$pytool" = pip ] && [ ! -d "$env" ]; then                               # does an environment from it run
    q='import os, sys; print(os.path.realpath(sys.executable))'                 # some do only by their real path
    try_venv "$p" || { p=$("$p" -Ic "$q") && try_venv "$p"; } ||                # such as a link to one that uv brought
      { why="$p makes an environment that doesn't run"; return 1; }             # then the next one
  fi                                                                            # now it is known
  py=$p minor=$m                                                                # this one
}                                                                               # status 0

find_python() {                                                                 # choose one, or leave the piece out and say why
  why="no python3 here: sudo apt install python3 python3-venv"                  # if there is none at all
  [ "$os" = lin ] || why="no python3 here: xcode-select --install"              # on a Mac
  if [ "$venv" ]; then set -- "$venv/bin/python"                                # the user's own environment
  elif [ "$program" ]; then set -- "$program"                                   # the user named it
  else                                                                          # those that systems have
    set -- "$env/bin/python" python3 python3.14 python3.13 python3.12           # first the one that an update finds
    set -- "$@" python3.11 python3.10                                           # lPy's oldest
  fi                                                                            # in this order
  for c; do ! can_python "$c" || return 0; done                                 # the first that will do
  [ ! "$venv$program" ] || die "$why" 2                                         # a named one has to work
  if [ "$pytool" = uv ] && [ ! "$yes" ]; then                                   # uv can bring one: only on a typed yes
    say "$why"                                                                  # the cause of the question
    if sure "Let uv download Python 3.13 into the place?" n; then               # from uv's own builds
      minor=3.13 fetch=1; return 0                                              # it is there later
    fi                                                                          # then without
  fi                                                                            # and never by --yes
  no_py=1 lack="python     for l and lPy: $why"                                 # an update tries again
}                                                                               # L and the rest go on

own_env() {                                                                     # is $venv an environment that we may use
  [ -x "$venv/bin/python" ] || { bad="no environment in $venv"; return 1; }     # it has to be there
  "$venv/bin/python" -Ic 'import sys;exit(sys.prefix==sys.base_prefix)' ||      # a system's Python is not for us
    { bad="$venv is a Python itself, no environment"; return 1; }               # no --break-system-packages either
  i='from importlib.metadata import version as v;v("l-client")'                 # raises where it is absent
  ! "$venv/bin/python" -Ic "$i" 2> /dev/null ||                                 # both packages have a module l
    { bad="$venv has l-client: it can't share a place with lPy"; return 1; }    # the user has to choose
  ok_path "$venv"                                                               # L has to load a file from there
}                                                                               # sets bad

how_python() {                                                                  # sets pytool and venv
  uv=$(command -v uv) || uv=$place/uv/uv                                        # the user's, or one of an earlier install
  if [ -x "$uv" ]; then d=uv; else d=pip; fi                                    # uv is the default where it is
  if [ ! "$pytool$venv$yes" ]; then                                             # no option, and no answer of the last time
    if [ "$d" = uv ]; then say "Python for L: uv is here ($uv)."                # its line comes first
      say "  uv    makes an environment in the place"                           # apart from all others
      say "  pip   the same with python3 -m venv and pip"                       # if the user prefers it
    else say "Python for L: there is no uv here."                               # then pip's line comes first
      say "  pip   makes an environment in the place, with python3 -m venv"     # needs nothing new
      say "  uv    first gets uv from $UV_FROM"                                 # asked once more
    fi                                                                          # both are offered either way
    say "  none  leaves Python out"                                             # L is whole without it
    say "  PATH  uses an environment of yours that is there"                    # it gets the package l-native
    ask pytool "uv, pip, none or a path?" "$d"                                  # a word, or a folder
  fi                                                                            # now one of the four
  case $pytool in                                                               # what was said
    uv | pip | none) ;;                                                         # a way
    "") pytool=$d ;;                                                            # --yes, or --venv alone
    *) venv=$(whole "$pytool") pytool=$d ;;                                     # an environment
  esac                                                                          # pytool is one of the three
  if [ "$pytool" = none ]; then without="$without python"; return; fi           # just as --without python
  if [ "$venv" ]; then env=$venv; own_env || die "$bad" 2; fi                   # never made here
  if [ "$pytool" = uv ] && [ ! -x "$uv" ]; then                                 # it has to come from somewhere
    [ "$yes" ] || ! sure "Download uv and run its installer? $UV_FROM" n ||     # no option stands for this yes
      get_uv=1                                                                  # after the plan
    [ "$get_uv" ] || die "no uv here: install it first, or use --python=pip" 2  # --yes isn't enough
  fi                                                                            # uv is there, or will be
  find_python                                                                   # or it is left out, and said
}                                                                               # nothing was downloaded yet

# ── the files of a release ──────────────────────────────────────────────────
web() {                                                                         # web URL FILE: 1 if GitHub answers that there is no such page
  if have curl; then curl -fsSL --connect-timeout 20 -D - -o "$2" "$1"          # said has the headers, and any error
  elif have wget; then wget -S -t 2 -T 20 -O "$2" "$1"                          # this one prints both by itself
  else return 1; fi > "$tmp/said" 2>&1 && return                                # with neither of them gh is the way
  ! grep -q '^ *HTTP/[0-9.]* 404' "$tmp/said" || return 1                       # an answer, not a fault of the network
  why=$(grep . "$tmp/said" | tail -n 1)                                         # the program's own words
  die "can't load $1: $why. Nothing was changed. Try again. $or"                # no network, or it broke off
}                                                                               # without any sign-in

load() {                                                                        # load NAME DIR: one file of the release, 1 if there is none
  if [ ! "$gh" ]; then web "$at/download/$tag/$1" "$2/$1"; return; fi           # as anybody may
  gh release download "$tag" -R $REPO -D "$2" -p "$1" ||                        # it says itself what is wrong
    die "gh didn't get $1 of $tag, see above. Nothing was changed. $or"         # the network, or a wrong tag
}                                                                               # verify() looks at the bytes, whichever way

names_net() {                                                                   # the list of a release's files, from GitHub
  or="Or download the files yourself and use --from DIR"                        # the other way, in every message
  at=https://github.com/$REPO/releases gh=''                                    # gh only where it needs a sign-in
  [ "$tag" ] || ! apple_tools ||                                                # --release; git is a stand-in there too
    tag=$(cd "$here" && git describe --tags --exact-match 2> /dev/null)         # this checkout's own
  if web "$at/latest" "$tmp/page"; then                                         # it leads to the newest
    [ "$tag" ] || tag=$(tr -d '\r' < "$tmp/said" |                              # whose tag ends the address
      sed -n 's|^ *[Ll]ocation: .*/releases/tag/\([^ ]*\).*|\1|p' | tail -n 1)  # wget says it twice
  elif gh auth status > /dev/null 2>&1; then gh=1                               # the user has signed in
    [ "$tag" ] || tag=$(gh release view -R $REPO --json tagName -q .tagName)    # the newest
  else why="curl or wget can't read the releases of $REPO here"                 # not there, or not without a sign-in
    die "$why. Sign in with gh (https://cli.github.com): gh auth login. $or"    # every way is named
  fi                                                                            # tag is set, if there is a release
  [ "$tag" ] || die "there is no release in $REPO. $or"                         # none was published
  load SHA256SUMS.txt "$tmp" || die "no release $tag in $REPO. $or"             # a wrong tag
  awk '{ sub("^[*]", "", $2); print $2 }' "$tmp/SHA256SUMS.txt" > "$tmp/names"  # a star marks a binary file
}                                                                               # only names so far

get_net() {                                                                     # download the chosen files into .new/get
  mkdir "$new/get" || full                                                      # in the place, and gone at the end
  for f in $chosen SHA256SUMS.txt; do say "  download $f"                       # some take a while; .new goes if one fails
    load "$f" "$new/get" || die "$f isn't in $tag: nothing was changed"         # its list names it
  done; from=$new/get                                                           # as if the user had brought them
}                                                                               # they are checked next

names_dir() {                                                                   # the same list for a folder
  from=$(whole "$from")                                                         # it may have blanks
  [ -d "$from" ] || die "there is no folder $from" 2                            # a typing mistake
  (cd "$from" && for f in *; do                                                 # files only
    [ ! -f "$f" ] || say "$f"; done) > "$tmp/names"                             # a name each, as from GitHub
}                                                                               # the user's folder is only read

match() {                                                                       # match PATTERN: the names that fit
  while read -r f; do case $f in $1) say "$f" ;; esac; done < "$tmp/names"      # a name each
}                                                                               # no name at all is no error

pick() {                                                                        # pick PART PATTERN: the one file that fits, into got
  got=$(match "$2")                                                             # none, one or several lines
  case $got in                                                                  # which of these
    "") say "missing: $2" >&2; lost="$lost $1" ;;                               # all are named before the end
    *"$NL"*) die "keep the files of one release only. These fit:$NL$got" ;;     # never guess
    *) chosen="$chosen $got" ;;                                                 # names of a release have no blanks
  esac                                                                          # got is one name, or empty
}                                                                               # the caller looks at lost

choose() {                                                                      # which files this machine needs
  chosen='' lost='' lpy=''                                                      # nothing yet
  pick sdk "l-sdk-*-$build.tar.gz"; sdk=$got                                    # libl, libembedl, l.h, the crate
  version=${sdk#l-sdk-} version=${version%-"$build".tar.gz}                     # every archive has it in its name
  jit=l-$version-$build.tar.gz prog=''                                          # L together with its JIT library
  if [ "$(match "$jit")" ]; then chosen="$chosen $jit"                          # Linux, in the newer releases
  else jit=''; pick L "*-eval-$build"; prog=$got; fi                            # or L alone
  kapi=$(match "kdbcapi-$plat.so")                                              # L loads plugins written for k.h through it
  if [ "$kapi" ]; then chosen="$chosen $kapi"                                   # it has to be of L's own release
  else say "  NOTE     this release lacks kdbcapi-$plat.so:"                    # an old release, or a file not downloaded
    say "           plugins written for k.h won't load"; fi                     # all else works
  for x in parquet clickhouse sql; do                                           # the plugins
    with $x || continue                                                         # not wanted
    pick $x "l-$x-*-$plat.tar.gz"                                               # one build a system
    case $sdk:$got in :* | *: | *":l-$x-$version-$plat.tar.gz") ;; *)           # the same release as the SDK
      die "$got and $sdk are of two releases" ;; esac                           # they would refuse each other later
  done                                                                          # names are enough to see it
  if with python; then                                                          # the wheels
    pick python "l_native-*-1lpy-cp3${minor#3.}-$wheel.whl"; lpy=$got           # for the Python that was found
    pick python "l_native-*-cp310-abi3-$wheel.whl"                              # for environments of the user
    pick python "l_client-*-cp310-abi3-$wheel.whl"                              # the client, which needs no L
  fi                                                                            # no Python, no wheels
  if with vscode; then pick vscode "l-debug-*.vsix"; fi                         # the debugger's extension
  [ "$lost" ] || return 0                                                       # nothing is missing
  case " $lost " in *" L "* | *" sdk "*)                                        # nothing works without these
    got="a release needs L and the SDK for $build: nothing was changed"         # perhaps the files of another build
    [ "$build" = lin-avx2 ] || [ ! "$(match "l-sdk-*-lin-avx2.tar.gz")" ] ||    # the one for every Linux machine...
      [ "$os" = mac ] || got="$got. For those of lin-avx2 add --cpu lin-avx2"   # ...is there: name the way out
    die "$got" ;; esac                                                          # got is no file name any more
  lost=$(printf '%s\n' $lost | sort -u | tr '\n' ,)                             # each once
  die "get them, or use --without ${lost%,}. Nothing was changed"               # ready to type
}                                                                               # chosen has every name

pick_of() { for f in $chosen; do case $f in $1) say "$f" ;; esac; done; }       # the chosen file that fits

sum_of() {                                                                      # sha256 and name of each file named
  if have sha256sum; then sha256sum "$@"; else shasum -a 256 "$@"; fi           # Linux, or a Mac
}                                                                               # both print the same form

verify() {                                                                      # every chosen file against the release's list
  list=$from/SHA256SUMS.txt                                                     # published with the files
  [ -r "$list" ] || die "no SHA256SUMS.txt in $from: nothing was changed"       # then nothing can be checked
  for f in $chosen; do                                                          # the others don't matter
    want=$(awk -v f="$f" '$2==f || $2=="*" f {print $1}' "$list")               # a star marks a binary file
    [ "$want" ] || die "$f isn't in SHA256SUMS.txt: nothing was changed"        # a file of another release
    is=$(sum_of "$from/$f") || die "can't read $from/$f"                        # of what is here
    [ "${is%% *}" = "$want" ] ||                                                # cut short, or another file by that name
      die "$f is damaged, its checksum is wrong: nothing was changed"           # never go on after this
  done                                                                          # they are as published
}                                                                               # this proves the bytes, not who made them

# ── the list of what was written ────────────────────────────────────────────
# A line is a sum, two blanks and a path; for a link, link:TARGET is the sum.
sums() (                                                                        # sums DIR ITEM..: a line for each file and link
  cd "$1" || exit 1                                                             # paths begin below it
  shift                                                                         # the items are left
  for i; do shift; ! there "$i" || set -- "$@" "$i"; done                       # those that exist
  [ $# -gt 0 ] || exit 0                                                        # find would take the whole folder
  if have sha256sum; then sum=sha256sum; else sum='shasum -a 256'; fi           # find starts it, so no function
  find "$@" -type f -exec $sum {} +                                             # many files at a time
  p='for f; do printf "link:%s  %s\n" "$(readlink "$f")" "$f"; done'            # links by what they name
  find "$@" -type l -exec sh -c "$p" sh {} +                                    # also many at once
)                                                                               # a shell of its own, for the cd

PYVER='import sys;print("%d.%d" % sys.version_info[:2])'                        # a Python's answer is like 3.12
SPLIT='{ i = index($0, "  "); s = substr($0, 1, i - 1)'                         # awk: s is the sum of a line...
SPLIT="$SPLIT"'; f = substr($0, i + 2) }'                                       # ...and f its path
sort_out() {                                                                    # sort_out LIST NOW ours|theirs: paths of NOW
  p='FILENAME == ARGV[1] { list[f] = s; next }'                                 # what this script wrote
  p="$p"' { ours = (f in list) && list[f] == s }'                               # and nobody changed
  p="$p"' f ~ "/__pycache__/[^/]*[.]pyc$" { o = f; sub("__pycache__/", "", o)'  # or what Python compiled from it
  p="$p"' sub("[.][^/]*$", ".py", o); if (o in list) ours = 1 }'                # x.cpython-312.pyc is of x.py
  p="$p"' ours == (want == "ours") { print f }'                                 # the rest is the user's
  awk -v want="$3" "$SPLIT $p" "$1" "$2"                                        # both files have to exist
}                                                                               # one path a line

remove() { (cd "${1:?}" && tr '\n' '\0' | xargs -0 rm -f); }                    # remove DIR < PATHS: by name, never a folder
empty() { find "${1:?}" -depth -type d -exec rmdir {} \; 2> /dev/null; }        # folders that hold nothing

free_name() {                                                                   # a name beside $1 that nothing has yet
  n=$1.yours i=2                                                                # the user's version of it
  while there "$n" || there "$old${n#"$place"}"; do n=$1.yours$i                # an earlier one stays, also one that is still in .old
    i=$((i + 1)); done                                                          # the next number
  printf '%s' "$n"                                                              # for a mv
}                                                                               # nothing of the user's is overwritten

keep() {                                                                        # bring the user's files back out of .old
  sums "$old" $ITEMS > "$tmp/now"                                               # what the old folders hold
  sort_out "$notes/files" "$tmp/now" theirs > "$tmp/theirs"                     # added or changed by the user
  while IFS= read -r f; do                                                      # also names with blanks
    d=${f%/*}; [ "$d" = "$f" ] || mkdir -p "$place/$d"                          # the new release may lack its folder
    to=$place/$f; ! there "$to" || to=$(free_name "$to")                        # or have a file of that name
    ! mv "$old/$f" "$to" || say "  kept     ${to#"$place"/}"                    # said, not hidden
  done < "$tmp/theirs"                                                          # after a break the next start finds the others
  sort_out "$notes/files" "$tmp/now" ours | remove "$old"                       # the old release
  empty "$old"                                                                  # and its folders
  [ ! -d "$old" ] || mv "$old" "$(free_name "$place/old")"                      # a name that awk can't read: left to the user
}                                                                               # .old is gone

# ── the swap ────────────────────────────────────────────────────────────────
forward() {                                                                     # from READY to the end; each step can be repeated
  trap '' HUP INT TERM                                                          # a few renames: no stop between them
  mkdir -p "$old" "$notes"                                                      # both may be there after a break
  [ -e "$notes/files" ] || : > "$notes/files"                                   # a first install has no old list
  while read -r what i; do                                                      # new ITEM, or gone ITEM
    if [ "$what" = gone ]; then ! there "$old/$i" || continue                   # moved before the break
    else there "$new/$i" || continue; fi                                        # in its place before the break
    if there "$place/$i"; then                                                  # the old one
      ! there "$old/$i" || die "$old/$i is in the way of $place/$i"             # somebody else put it there
      mv "$place/$i" "$old/$i" || die "can't move $place/$i: start me again"    # a rename, so it is done or not
    fi                                                                          # out of the way
    [ "$what" = gone ] || mv "$new/$i" "$place/$i" ||                           # the new one to its place
      die "can't move $new/$i: start me again"                                  # the next start goes on here
  done < "$new/READY"                                                           # written when all was unpacked and tried
  keep                                                                          # by the old list
  for f in answers version files mark; do                                       # now the notes of the new release, and our mark last
    [ ! -e "$new/$f" ] || mv "$new/$f" "$notes/$f"                              # the list only after keep
  done                                                                          # the old list isn't needed any more
  drop_new                                                                      # this script's alone
  trap 'exit 130' HUP INT TERM                                                  # what follows can be stopped
}                                                                               # the place is whole

ours() {                                                                        # is $place an L of this script
  [ ! -h "$notes" ] && [ ! -h "$notes/mark" ] &&                                # a link is somebody else's
    [ "$(cat "$notes/mark" 2> /dev/null)" = "$MARK" ]                           # by what it wrote there, not by a name
}                                                                               # read each time it matters

begun() {                                                                       # is .new of a run of this script
  [ ! -h "$new" ] && grep -qx "[0-9]* $MARK" "$new/pid" 2> /dev/null            # its first file
}                                                                               # the number is that run's

foreign() {                                                                     # foreign PATH: is something there
  there "$1" && { [ -h "$1" ] || [ ! -d "$1" ] || [ "$(ls -A "$1")" ]; }        # an empty folder is nobody's
}                                                                               # a run can be stopped before it writes its mark

drop_new() {                                                                    # remove .new, which begun has said is ours
  find "$new" -mindepth 1 -maxdepth 1 ! -name pid -exec rm -rf {} +             # all but the mark
  rm -f "${new:?}/pid"; rmdir "$new"                                            # the mark last, so a break here can be repeated
}                                                                               # nothing of it was in use

recover() {                                                                     # what an earlier run left behind
  if ! foreign "$new"; then rmdir "$new" 2> /dev/null                           # nothing, or stopped at its first step
  elif ! begun; then die "$new isn't from this script: move it away" 2          # never removed
  else                                                                          # of a run that didn't come to its end
    p=$(cat "$new/pid") p=${p%% *}                                              # its number
    if [ "$p" != $$ ] && kill -0 "$p" 2> /dev/null; then                        # still at work
      die "another install.sh works on $place: process $p, says $new/pid"       # two would spoil each other's files
    fi                                                                          # it is gone
    if [ ! -e "$new/READY" ]; then drop_new                                     # the place wasn't touched yet
    else say "An earlier run was broken off. Finishing it first."               # this can't be put off
      forward; fi                                                               # to the end of that release
  fi                                                                            # now .old is gone too
  ! foreign "$old" || die "$old isn't from this script: move it away" 2         # else its files would be taken for old ones of ours
}                                                                               # then the job that was asked for

clean() {                                                                       # at every end of this script
  [ ! "$tmp" ] || rm -rf "${tmp:?}"                                             # small notes
  if [ "$mine" ] && [ ! -e "$new/READY" ]; then drop_new; fi                    # only what this run began
  if [ "$made" ]; then rmdir "$place" 2> /dev/null; fi                          # and an empty place that it made
}                                                                               # the exit status stays

# ── what goes into the place ────────────────────────────────────────────────
unpack() {                                                                      # unpack FILE: into .new/x; top is its one folder
  mkdir -p "$new/x" || full                                                     # empty: the last one was removed
  tar -xzof "$from/$1" -C "$new/x" || full                                      # o: the files belong to who installs
  set -- "$new/x"/*                                                             # what is in it
  [ $# = 1 ] && [ -d "$1" ] || die "an archive has no single top folder"        # not one of ours
  top=$1 r=$(cat "$1/RELEASE" 2> /dev/null)                                     # where its files are, and its tag
  case $r in "" | "${release:=$r}") ;; *)                                       # the first one sets it
    die "$sdk is of $release, and another file of $r: nothing was changed" ;;   # names alone can lie
  esac                                                                          # older archives don't say it
}                                                                               # the caller moves them out

put() { mv "$@" || full; }                                                      # within one file system
into() { cat > "$new/$1" || full; }                                             # into FILE, at the end of a pipe: || exit 1

agent() {                                                                       # the plugin for Claude Code, with every skill
  set -- .claude-plugin/plugin.json .claude-plugin/marketplace.json             # what it reads first
  for f in lsp.q names.txt servers.sh README.md SKILL.md; do                    # q in any editor
    set -- "$@" "dbg/lsp/$f"; done                                              # its tests stay in the checkout
  for f in "$here"/f[fd]i/*/SKILL.md "$here"/ffi/python/lpy/SKILL.md; do        # beside each language
    set -- "$@" "${f#"$here"/}"; done                                           # all of them: the plugin names each
  for f; do mkdir -p "$new/agent/${f%/*}" || full                               # the folders of the checkout
    cp "$here/$f" "$new/agent/$f" || full; done                                 # so that plugin.json fits both
  cp "$new/include/l.h" "$new/agent/ffi/c/" || full                             # for clangd: the one of this release
}                                                                               # nothing is written there later

pc() {                                                                          # pc NAME: what pkg-config tells about libNAME
  say 'prefix=${pcfiledir}/../..'                                               # relative, so no path to keep right
  say 'libdir=${prefix}/lib'                                                    # where the library is
  say "Name: lib$1"; say "Description: L"; say "Version: 5"                     # the version of the interface
  say 'Cflags: -I${prefix}/include'                                             # l.h
  say "Libs: -L\${libdir} -l$1 -pthread -Wl,-rpath,\${libdir}"                  # the program remembers the path
}                                                                               # for lib/pkgconfig

loader() {                                                                      # loader PATH: a q file that loads another one
  say "/ Written by install.sh: loads $1"                                       # L finds this file from any folder
  case $1 in /*) say "system\"l $1\""; return ;; esac                           # outside the place
  say '{h:getenv`LHOME;h:$[count h;h;getenv[`HOME],"/l"];'                      # as L finds its home
  say " system\"l \",h,\"/$1\"}[]"                                              # by its whole path, so it knows its folder
}                                                                               # for the top of the place

env_sh() {                                                                      # the variables, for sh, bash and zsh
  say "# Written by install.sh, which writes it anew at each update."           # so no edits here
  for v in $set; do case $v in                                                  # those that the user wants
    LHOME) say "export LHOME=$place" ;;                                         # the place needs no quotes: see ok_path
    PATH) sh_line PATH bin ;;                                                   # for l
    PKG_CONFIG_PATH) sh_line $v lib/pkgconfig ;;                                # for C builds
    LD_LIBRARY_PATH) sh_line $v lib ;;                                          # for programs without a path of their own
  esac; done                                                                    # in the order of VARS
}                                                                               # for env.sh

sh_line() {                                                                     # sh_line VAR FOLDER: put it first, once
  say "case \":\${$1:-}:\" in *\":$place/$2:\"*) ;; *)"                         # it is there already
  say "  export $1=\"$place/$2\${$1:+:\$$1}\" ;; esac"                          # an empty variable gives no empty entry
}                                                                               # two lines of sh

env_fish() {                                                                    # the variables, for fish
  say "# Written by install.sh, which writes it anew at each update."           # like env.sh
  for v in $set; do case $v in                                                  # the same choice
    LHOME) say "set -gx LHOME $place" ;;                                        # global and exported
    PATH) say "contains $place/bin \$PATH; or set -gxp PATH $place/bin" ;;      # a list in fish
    PKG_CONFIG_PATH) fish_line $v lib/pkgconfig ;;                              # a text with colons
    LD_LIBRARY_PATH) fish_line $v lib ;;                                        # a text or a list, by the version of fish
  esac; done                                                                    # fish has no case of sh
}                                                                               # for env.fish

fish_line() {                                                                   # fish_line VAR FOLDER: put it first, once
  say "contains $place/$2 (string split : -- \$$1)"                             # a text becomes a list here
  say "or set -gx $1 (string join : -- $place/$2 \$$1)"                         # joined, for programs that read it
}                                                                               # two lines of fish

copy() {                                                                        # copy FROM TO: a folder of this checkout
  mkdir -p "$new/$2" && cp -R "$here/$1/." "$new/$2/" || full                   # all that is in it
}                                                                               # a fresh checkout has nothing built

plugin() {                                                                      # plugin NAME SOURCE: library, q files, licence
  unpack "$(pick_of "l-$1-*")"                                                  # sets top
  put "$top/libl_$1.so" "$new/lib/"; put "$top"/*.q "$new/q/"                   # plan.q comes twice, the same bytes
  mkdir -p "$new/lib/licences/$1" || full                                       # they have to go with the library
  for f in LICENSE NOTICE THIRD_PARTY.txt; do                                   # not each has all three
    [ ! -e "$top/$f" ] || put "$top/$f" "$new/lib/licences/$1/"                 # as they are
  done                                                                          # the rest of the archive isn't needed
  rm -rf "${new:?}/x"; lnk "../lib/libl_$1.so" "$new/$arch/"                    # a bare name in L finds it there
  copy "$2/examples" "examples/$1"                                              # from the checkout, of the same release
}                                                                               # no build, no network

feeds() {                                                                       # the feedhandlers, with the programs around them
  set -- "$here"/examples/feed/*.[mpq]* "$here"/examples/feed/*/*.[cpqrt]*      # by their endings: a build or a log may lie there too
  for f in "$@" "$here/examples/feed/rust/src/main.rs"; do                      # C, Rust, Python and lPy
    f=${f#"$here"/}; mkdir -p "$new/${f%/*}" || full                            # the folders of the checkout
    cp "$here/$f" "$new/$f" || full; done                                       # README.md says how to start them
  f=examples/feed/rust/Cargo.toml                                               # it names the crate's folder...
  sed 's|/ffi/rust"|/rust"|' "$here/$f" | into "$f" || exit 1                   # ...which is rust/ here
}                                                                               # with L's Python or without

lay_out() {                                                                     # the whole release in .new
  for d in bin lib q examples "$arch"; do                                       # those that aren't moved as a whole
    mkdir -p "$new/$d" || full; done                                            # the first write of any size
  if [ "$jit" ]; then unpack "$jit"; d=$new/lib/licences/l                      # L and its JIT library
    put "$top/l" "$top/libl_jit.so" "$new/bin/"                                 # in one folder: L looks beside its own file
    mkdir -p "$d" && put "$top"/LICENSE* "$d/"; rm -rf "${new:?}/x"             # the JIT's licence has to go with it
  else cp "$from/$prog" "$new/bin/l" || full; fi                                # the program alone
  chmod 755 "$new/bin/l" || full                                                # a download can't be started yet
  unpack "$sdk"                                                                 # the libraries, l.h, the crate
  put "$top"/lib/* "$new/lib/"; put "$top/include" "$top/rust" "$new/"          # links stay links
  rm -rf "${new:?}/x"                                                           # its other examples are a part of ours
  [ ! "$kapi" ] || cp "$from/$kapi" "$new/$arch/kdbcapi.so" || full             # where L looks, by this name
  for n in l embedl; do                                                         # one for each library
    [ ! -e "$new/lib/pkgconfig/lib$n.pc" ] || continue                          # the archive had it
    mkdir -p "$new/lib/pkgconfig" || full                                       # older releases have none
    pc $n | into "lib/pkgconfig/lib$n.pc" || exit 1; done                       # the pipe has said why
  lnk ../lib "$new/q/$os"                                                       # where a q file looks for its library
  lnk ../include/l.h "$new/examples/l.h"                                        # C's examples include ../l.h
  for d in examples tests; do [ -d "$new/rust/$d" ] ||                          # the crate names them
    copy ffi/rust/$d rust/$d; done                                              # so it can't be without
  copy ffi/c/examples examples/c; feeds; agent                                  # C; whole programs; and help for editors and assistants
  if with parquet; then plugin parquet fdi/parquet                              # L loads pq.q by itself
    lnk ../q/pq.q "$new/$arch/"; lnk ../q/pq.q "$new/examples/"; fi             # from its folder for the system; its examples load ../pq.q
  if with clickhouse; then plugin clickhouse fdi/clickhouse                     # and ch.q likewise
    lnk ../q/ch.q "$new/$arch/"; lnk ../q/ch.q "$new/examples/"; fi             # its examples load ../ch.q
  if with sql; then plugin sql ffi/sql                                          # loaded by the user
    loader q/sql.q | into sql.q || exit 1                                       # for \l sql.q
    lnk ../q/sql.q "$new/examples/"; fi                                         # its examples load ../sql.q
  if with python; then                                                          # l and lPy
    f=lib/python$minor/site-packages/lpy/_lib/p.q                               # in every environment
    if [ "$venv" ]; then f=$venv/$f; else f=python/$f; fi                       # whose it is
    loader "$f" | into p.q || exit 1                                            # for \l p.q
    lnk ../p.q "$new/examples/"                                                 # lPy's examples load ../p.q
    copy ffi/python/examples examples/python                                    # those of l
    copy ffi/python/lpy/examples examples/lpy                                   # those of lPy
    mkdir "$new/wheels" || full                                                 # also for environments of the user
    for f in $(pick_of '*.whl'); do cp "$from/$f" "$new/wheels/" || full; done  # all three
  fi                                                                            # the environment is made later
  if with vscode; then mkdir "$new/vscode" || full                              # the user hands it to VS Code
    cp "$from/$(pick_of '*.vsix')" "$new/vscode/" || full; fi                   # this script doesn't
  env_sh | into env.sh && env_fish | into env.fish || exit 1                    # also when no shell file reads them
  cp "$here/install.sh" "$new/install.sh" || full                               # for --uninstall
  chmod 755 "$new/install.sh"                                                   # to be started
}                                                                               # next: does it run

try() {                                                                         # start the new L where it lies
  t=$new/try n=0 code=0                                                         # its folder; how many answers; L's status
  mkdir "$t" || full                                                            # files of the trial
  { say 't:([]a:til 100);r:0'; say "p:{\`\$\":$t/\",x}"                         # a table, and where to write it
    if with parquet; then n=$((n + 1)); say '.pq.write[t;p"a"];'                # L finds the plugin by itself
      say 'r+:4950=exec sum a from .pq.read p"a";'; fi                          # 1 if it is right
    if with clickhouse; then n=$((n + 1)); say '.ch.write[t;p"b"];'             # the other format
      say 'r+:4950=exec sum a from .ch.read p"b";'; fi                          # and its sum
    if with sql; then n=$((n + 1)); say "system\"l $new/q/sql.q\";"             # by its whole path
      say 'r+:4950=first value first .sql.q[`pg;"select sum(a) from t"];'; fi   # from L's own table
    [ ! "$jit" ] || say 'if[`jit in key`.dbg;-1"jit ",.dbg.jit[]];'             # it loads the library, and says how that went; not each L can say it
    say '-1"answers ",string r;exit 0'; } > "$t/try.q"                          # an error ends the script before this
  set -- env -i PATH=/usr/bin:/bin HOME="$t" LHOME="$new" "$new/bin/l"          # nothing of the user's settings
  said=$("$@" "$t/try.q" -q 2>&1 < /dev/null) || code=$?                        # L reads standard input
  case $code in 3 | 4)                                                          # over its 30 days, or not for this machine
    die "L doesn't start here. ${said:-It gave no text}" "$code" ;; esac        # L says it itself
  [ "${said##*"$NL"}" = "answers $n" ] ||                                       # the last line: every plugin was right
    die "the new L doesn't work here, nothing was changed. It said:$NL$said"    # all that is known
  case $NL$said in *"$NL"jit\ off* | *"$NL"jit:*)                               # L runs without it, only slower
    say "  NOTE     L can't use its JIT library here:"                          # so this is no reason to stop
    say "$said" | sed -n 's/^jit/           jit/p' ;; esac                      # what L says about it
  rm -rf "${t:?}"                                                               # no part of the release
}                                                                               # this release runs on this machine

# ── Python ──────────────────────────────────────────────────────────────────
run_uv() {                                                                      # uv, writing nothing outside the place
  set -- UV_NO_CACHE=1 UV_PYTHON_DOWNLOADS=manual "$uv" "$@"                    # a Python only when it is asked for
  env UV_PYTHON_INSTALL_DIR="$place/uv/python" "$@"                             # and then into the place
}                                                                               # the status of uv

pip_in() {                                                                      # pip_in ARG..: install into $env
  if [ "$pytool" = uv ]; then run_uv pip install -q --python "$run" "$@"        # uv needs no pip there
  else set -- --no-cache-dir --disable-pip-version-check "$@"                   # nothing goes to ~/.cache
    "$run" -Im pip install -q "$@"; fi                                          # the environment's own
}                                                                               # the status of either

make_env() {                                                                    # a new environment, in its last place
  if [ "$pytool" = uv ]; then run_uv venv -q --python "$py" "$env"              # from the Python that was found
  else "$py" -Im venv "$env"; fi > "$tmp/venv" 2>&1 && return                   # it can't be moved later
  cat "$tmp/venv" >&2; rm -rf "${env:?}"                                        # it wasn't there before, and half is no use
  rm -f "${notes:?}/making"; return 1                                           # so one that the user makes there isn't taken for ours
}                                                                               # it holds nothing of the user's yet

fetch_uv() {                                                                    # uv's own installer, into the place
  mkdir -p "$place/uv" || return 1                                              # nothing goes to ~/.local
  if have curl; then curl -LsSf $UV_FROM                                        # one of the two is on most systems
  else wget -qO- $UV_FROM; fi > "$tmp/uv.sh" || return 1                        # whole before it is run
  UV_UNMANAGED_INSTALL=$place/uv sh "$tmp/uv.sh"                                # it changes no shell file then
}                                                                               # the status of that installer

make_python() {                                                                 # an environment with l and lPy
  run=$env/bin/python list=$notes/python                                        # its Python; what we wrote in it
  : > "$tmp/was"; [ -e "$list" ] || : > "$list"                                 # what was there; what is ours
  if [ "$get_uv" ]; then uv=$place/uv/uv; fetch_uv || return 1; fi              # after a typed yes
  if [ "$fetch" ]; then run_uv python install -q --no-bin $minor || return 1    # also after one
    py=$(run_uv python find $minor) || return 1; fi                             # where it is now
  if [ ! "$venv" ] && [ -e "$notes/making" ]; then rm -rf "${env:?}"; fi        # half a one, of a run that was broken off
  if [ ! "$venv" ] && [ -d "$env" ]; then                                       # of an earlier install
    m=$("$run" -Ic "$PYVER")                                                    # empty if its Python went away
    if [ "$m" != "$minor" ]; then n=$(free_name "$env"); mv "$env" "$n"         # it may hold packages of the user
      say "  kept     ${n#"$place"/}, and a new environment beside it"          # the user can remove it
      : > "$list"; fi                                                           # nothing in the new one is known
  fi                                                                            # now there is a good one, or none
  if [ -d "$env" ]; then [ "$venv" ] || sums "$place" python > "$tmp/was"       # ours and the user's
  else : > "$notes/making"; make_env || return 1; fi                            # until our list of it is written
  [ "$pytool" = uv ] || "$run" -Ic 'import pip' 2> /dev/null ||                 # one that uv made has no pip
    "$run" -Im ensurepip > /dev/null || return 1                                # Python brings its own
  re=--force-reinstall; [ "$pytool" = pip ] || re=--reinstall                   # even if the version is the same
  pip_in --no-index --no-deps $re "$place/wheels/$lpy" || return 1              # the old one goes by pip's own list
  [ ! "$modules" ] || pip_in $MODULES ||                                        # from pypi.org, after a yes
    lack="packages   the download of $MODULES failed: start this again"         # L's Python works without them
  if [ "$venv" ]; then say "$venv" > "$notes/venv"                              # pip knows what is ours there
  else rm -f "${notes:?}/venv"; sums "$place" python > "$tmp/is"                # after pip
    for f in "$env"/lib/python*/site-packages/l_native-*/RECORD; do             # pip's own list of the package
      sed "s|,.*||; s|^|x  python/lib/python$minor/site-packages/|" "$f"        # in the form of our lists
    done > "$tmp/record"                                                        # also right after a broken run
    p='FILENAME == ARGV[1] { ours[f] = s; next }'                               # the notes of the last time
    p="$p"' FILENAME == ARGV[3] { pip[f]; next }'                               # files of l-native
    p="$p"' FILENAME == ARGV[2] { was[f] = s; next }'                           # before pip
    p="$p"' !(f in was) || was[f] != s || (f in pip) { print; next }'           # new, or written by pip
    p="$p"' f in ours { print ours[f] "  " f }'                                 # ours before; a change of the user shows
    set -- "$list" "$tmp/was" "$tmp/record" "$tmp/is"                           # in this order
    awk "$SPLIT $p" "$@" > "$tmp/python"                                        # packages that the user added aren't in it
    [ ! -d "$place/uv" ] || sums "$place" uv >> "$tmp/python"                   # uv and its Python, if they came here
    mv "$tmp/python" "$list"; rm -f "${notes:?}/making"; fi                     # for the next update and the uninstall
  "$run" -Ic 'import l, lpy'                                                    # both load
}                                                                               # p.q names this Python by its own path
from_l() {                                                                      # can L open that Python as well: \l p.q
  { loader p.q; say 'exit 0'; } > "$tmp/open.q"                                 # the way of a user
  set -- env -i PATH=/usr/bin:/bin HOME="$tmp" LHOME="$place" "$place/bin/l"    # as in try
  p=$("$@" "$tmp/open.q" -q 2>&1 < /dev/null | sed -n 's/.*python: //p')        # what L says about a Python that it can't use
  [ ! "$p" ] || no_lib="\\l p.q     $(say "$p" | sed q)"                        # Debian and Ubuntu pack its shared library apart
}                                                                               # Python itself can load L all the same

# ── the shell file ──────────────────────────────────────────────────────────
shell_file() {                                                                  # the file that new shells of the user read
  case ${SHELL:-sh}:$os in                                                      # the user's shell, not this one
    *zsh:*) say "${ZDOTDIR:-$HOME}/.zshrc" ;;                                   # the usual one of a Mac
    *bash:mac) for f in .bash_profile .bash_login .profile .bash_profile; do    # a Mac starts login shells: they read only the first one
        [ ! -e "$HOME/$f" ] || break; done; say "$HOME/$f" ;;                   # making the first would switch off the others
    *bash:*) say "$HOME/.bashrc" ;;                                             # Linux doesn't
    *fish:*) say "${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/l.fish" ;;      # a file of its own
    *) say "$HOME/.profile" ;;                                                  # sh and its like
  esac                                                                          # a proposal: the user can name another
}                                                                               # it needn't exist

block() {                                                                       # block FILE [LINE]: replace our block, or take it out
  : > "$tmp/rc" || return 1                                                     # the new text
  if [ -e "$1" ]; then                                                          # else it is made
    p='$0 == b || $0 == e { if (!n++) at = NR; z = NR; l = l $0 }'              # our marks: the first one's line, the last one's, all of them
    p="$p"' n == 1 && NR == at + 1 { m = $0 }'                                  # what stands between
    p="$p"' END { if (!n) print 0                                               # none: nothing of ours is in it
      else if (l == b e && z == at + 2 && m ~ /\/env[.](sh|fish)/) print at     # both, in order, once, around the one line that we write
      else print "line " at }'                                                  # anything else isn't what this script wrote
    at=$(awk -v b="$BEGIN" -v e="$END" "$p" "$1") || return 1                   # only read
    case $at in line*) return 2 ;; esac                                         # not touched: the caller names it
    awk -v a="$at" '!a || NR < a || NR > a + 2' "$1" > "$tmp/rc" || return 1    # an open last line gets its end
  fi                                                                            # all but the block
  if [ "${2:-}" ]; then say "$BEGIN$NL$2$NL$END" >> "$tmp/rc"; fi               # always at the end
  if [ -e "$1" ] && cmp -s "$1" "$tmp/rc"; then return 0; fi                    # nothing to do
  f=$(readlink -f "$1" 2> /dev/null); f=${f:-$1}                                # through a link; none if there is no file
  mkdir -p "$(dirname "$f")" || return 1                                        # fish may have no folder yet
  n=$(mktemp "$f.l-XXXXXX") || return 1                                         # a draft beside it, by a name that nobody has
  if [ -e "$f" ]; then cp -p "$f" "$n"; else chmod 644 "$n"; fi &&              # for its mode
    cat "$tmp/rc" > "$n" && mv -f "$n" "$f" && return                           # a rename: the file is never half written
  rm -f "$n"; return 1                                                          # no draft stays
}                                                                               # 1 if it can't be written, 2 if the marks in it are odd

no_block() {                                                                    # no_block FILE STATUS: why block left FILE as it is
  fail=1                                                                        # this script ends with 1
  if [ "$2" = 2 ]; then                                                         # there are marks, but not as we write them
    n=$(grep -nxF -e "$BEGIN" -e "$END" "$1" | sed 's/:.*//;q')                 # the first of them
    say "  NOTE     $1 has a block of L that was changed, at line $n."          # edited by hand, or half of one
    say "           Nothing in it was touched: take that block out yourself."   # only the user knows what is his
  else say "  NOTE     can't write $1"; fi                                      # perhaps it is read-only
}                                                                               # what the user can do comes next

write_shell() {                                                                 # make new shells find L
  was=$(cat "$notes/shell-file" 2> /dev/null)                                   # perhaps another file the last time
  if [ "$was" ] && [ "$was" != "$rc" ] && [ -e "$was" ]; then                   # no block in two files
    (block "$was") 2> /dev/null || no_block "$was" $?; fi                       # its line does no harm
  if [ "$rc" = none ]; then rm -f "${notes:?}/shell-file"; return; fi           # the user does it himself
  b=$notes/shell-file.before                                                    # for the user, not for this script
  if [ -e "$rc" ] && [ ! "$was" ] && [ ! -e "$b" ]; then cp "$rc" "$b"; fi      # the oldest one: a run may have broken off
  l="[ -r $place/env.sh ] && . $place/env.sh"                                   # no word if the place is gone
  case $rc in *.fish) l="test -r $place/env.fish; and source $place/env.fish"   # fish has another language
    ;; esac                                                                     # the block is alike
  if (block "$rc" "$l") 2> /dev/null; then say "$rc" > "$notes/shell-file"      # for the uninstall
  else no_block "$rc" $?                                                        # and says why
    say "           Put this line into it instead:"                             # it does the same
    say "           $l"; fi                                                     # the place itself is whole
}                                                                               # the variables are in env.sh

# ── Claude Code ─────────────────────────────────────────────────────────────
known() {                                                                       # known WHAT: has its list this name, or this folder
  f=${CLAUDE_CONFIG_DIR:-$HOME/.claude}/plugins                                 # where it keeps the list
  f=${CLAUDE_CODE_PLUGIN_CACHE_DIR:-$f}/known_marketplaces.json                 # both can be moved by the user
  grep -qF "\"$1\"" "$f" 2> /dev/null                                           # only read; claude itself writes it
}                                                                               # no such file: it knows nothing

claude_do() {                                                                   # claude_do WORD..: claude plugin WORD.., in silence
  (cd / && exec claude plugin "$@") > "$tmp/said" 2>&1 < /dev/null              # no project's settings count there
}                                                                               # its status; said has its words

claude_on() {                                                                   # make the plugin known, and switch it on
  if known l-labs && ! known "$place/agent"; then                               # a checkout of the user, perhaps
    say "it has l-labs from another folder. First:" > "$tmp/said"               # claude would replace it without a word
    say "claude plugin marketplace remove l-labs" >> "$tmp/said"; return 1; fi  # the user decides
  claude_do marketplace add --scope user "$place/agent" || return 1             # read in place: an update swaps the folder
  claude_do enable --scope user l@l-labs ||                                     # for sessions that start later
    grep -q "already enabled" "$tmp/said"                                       # which is what we want
}                                                                               # the reason is in said

# ── the answers ─────────────────────────────────────────────────────────────
read_answers() {                                                                # of the last time, unless an option was given
  [ -r "$notes/answers" ] || return 0                                           # a first install
  while IFS='=' read -r k v; do case $k in                                      # read, never run
    without) [ "$given_without" ] || for x in $v; do                            # pieces
      [ "$x$given_tool" = python1 ] || without="$without $x"; done ;;           # --python=uv wants it again
    build) cpu_wish=${cpu_wish:-$v} ;;                                          # a build that the user chose
    pytool) pytool=${pytool:-$v} ;;                                             # uv, pip or none
    venv) [ "$given_tool" ] || venv=$v ;;                                       # an environment of the user
    program) program=${program:-$v} ;;                                          # a Python that the user chose
    set) old_set=" $v" ;;                                                       # variables; a blank for none
    shell) rc=${rc:-$v} ;;                                                      # the shell file
  esac; done < "$notes/answers"                                                 # a name and a value in each line
}                                                                               # they are the defaults now

default_of() {                                                                  # default_of VAR: y or n
  if [ "$old_set" ]; then in_list "$1" "$old_set" && say y || say n; return; fi # as the last time
  [ "$1" = LD_LIBRARY_PATH ] && say n || say y                                  # that one would act on every program
}                                                                               # for sure

why_var() {                                                                     # why_var VAR: a question of one line
  case $1 in                                                                    # what it is good for
    PATH) w="so that you can type l" ;;                                         # a shell looks there
    LHOME) w="keeps the console's history in the place" ;;                      # L finds ~/l without it
    PKG_CONFIG_PATH) w="so that C builds find l.h and the libraries" ;;         # cc $(pkg-config ...)
    *) w="only for programs built without a library path" ;;                    # LD_LIBRARY_PATH
  esac                                                                          # nothing else is asked
  printf '  %-16s %s?' "$1" "$w"                                                # in columns
}                                                                               # sure adds the default

variables() {                                                                   # which to set, into set
  set=                                                                          # none so far
  [ "$yes" ] || say "New shells need to find L. Set for each of them:"          # the heading of the questions
  for v in $VARS; do                                                            # one after the other
    [ "$v:$os" != LD_LIBRARY_PATH:mac ] || continue                             # a Mac's own programs drop its like
    if in_list "+$v" "$wish"; then set="$set $v"; continue; fi                  # --set
    if in_list "-$v" "$wish"; then continue; fi                                 # --no-set
    if [ "$v" = LHOME ] && [ "$place" != "$HOME/l" ]; then set="$set $v"        # L would look in ~/l
      [ "$yes" ] || say "  LHOME            yes: the place isn't ~/l"           # there is no choice
    elif sure "$(why_var "$v")" "$(default_of "$v")"; then set="$set $v"; fi    # asked
  done                                                                          # every one is answered
}                                                                               # they go into env.sh

ok_path() {                                                                     # ok_path PATH: a path that L and its tools can use
  bad="the path $1 can't have"                                                  # the message begins
  case $1 in                                                                    # rules, not faults of the machine
    *[[:space:]]*) bad="$bad a blank. That is a rule of this installer"         # L's load command ends a path there
      return 1 ;;                                                               # and many a build script
    *[],:\;\&\|\<\>\(\)\{\}\$\`\\\"\'*?\[#!]*)                                  # a shell, PATH or a linker reads these
      bad="$bad a sign that a shell or a linker reads, like , : ; & \$ or a"    # the user sees it in the path
      bad="$bad quote or bracket"; return 1 ;;                                  # letters of every language are fine
  esac                                                                          # now its length
  [ ${#1} -le 200 ] || { bad="the path $1 is over 200 bytes"; return 1; }       # L keeps 256 for its home
}                                                                               # sets bad, or returns 0

by_hand() {                                                                     # by_hand ITEM: L's folder with nothing but the library for k.h
  [ "$1" = "$arch" ] && [ -d "$place/$1" ] && [ ! -h "$place/$1" ] &&           # a folder of the place itself
    [ "$(ls -A "$place/$1")" = kdbcapi.so ]                                     # the manual has it copied there
}                                                                               # keep() brings it back as kdbcapi.so.yours

good_place() {                                                                  # can L live at $place
  place=$(whole "$place") env=$place/python                                     # from the root
  new=$place/.new old=$place/.old notes=$place/.installed                       # on one file system with the release
  bad="the place $place has a .. in it: name it without"                        # x/.. can be followed only when there is an x
  case $place/ in */../*) return 1 ;; esac                                      # so the checks below could be passed by
  bad="the place must be a folder of its own"                                   # not / and not ~
  ! [ "$place/." -ef /. ] && ! [ "$place/." -ef "$HOME/." ] || return 1         # by any of their names
  ok_path "$place" || return 1                                                  # the message is in bad
  if ours || begun; then return 0; fi                                           # it carries our mark
  [ "$job" = install ] || return 0                                              # the other jobs look for the mark themselves
  for i in .new .old .installed; do if foreign "$place/$i"; then                # the names of our own folders prove nothing
    bad="$place has a $i that isn't from here: choose another place"            # never touch it
    return 1; fi; done                                                          # an empty one can stay
  for i in $ITEMS python uv; do                                                 # names that this script would write
    ! by_hand "$i" || continue                                                  # that one file gets out of the way
    if there "$place/$i"; then bad="$place has a $i that isn't from here"       # somebody else's
      bad="$bad: choose another place"; return 1; fi                            # never touch it
  done                                                                          # other files there don't matter
}                                                                               # no folder at all is fine

running() {                                                                     # the numbers of the Ls that run from the place
  if [ "$os" = mac ]; then ps -axo pid=,comm= |                                 # comm is a whole path there
    awk -v p="$place/bin/l" '$2 == p { print $1 }'; return; fi                  # the place has no blanks
  for e in /proc/[0-9]*/exe; do                                                 # each process that we may look at
    case $(readlink "$e" 2> /dev/null) in "$place/bin/"*) e=${e%/exe}           # its program
      say "${e#/proc/}" ;; esac                                                 # its number
  done                                                                          # one that unpacks itself doesn't show here
}                                                                               # so an empty answer proves nothing

lacking() {                                                                     # what the user may want to add, by name
  say 'int main(void){return 0;}' > "$tmp/c.c"                                  # the smallest program
  if ! apple_tools || ! cc -o "$tmp/c" "$tmp/c.c" > /dev/null 2>&1; then        # a cc that is there can still not work
    p="sudo apt install gcc make pkg-config"                                    # with the headers that it needs
    [ "$os" = lin ] || p="xcode-select --install"                               # Apple's tools have all of it
    say "  cc         doesn't work here; C, plugins and Rust need it: $p"       # L itself needs none
  fi                                                                            # it works
  c=${RUSTUP_HOME:-$HOME/.rustup}                                               # asked without it, rustup would make it
  if have rustup && [ ! -d "$c" ] ||                                            # cargo can be there without a toolchain
    ! (cd / && cargo --version) > /dev/null 2>&1; then                          # no project's settings count there
    say "  cargo      for Rust, 1.89 or later: https://rustup.rs"; fi           # it is another installer
  [ ! "$no_lib" ] || say "  $no_lib"                                            # it names the package
  [ ! "$lack" ] || say "  $lack"                                                # Python, or its packages
}                                                                               # nothing is installed for him

# ── install and update ──────────────────────────────────────────────────────
no_l() { die "no L of this script in $place" 2; }                               # --dir names the place

questions() {                                                                   # every answer, before anything is written
  if [ ! "$given_place" ] && [ "$job" != update ]; then                         # an update asks nothing it knows
    ask place "Where should L go?" "$place"; fi                                 # ~/l
  until good_place; do                                                          # why not is in bad
    [ ! "$yes" ] && [ ! "$given_place" ] || die "$bad" 2                        # nobody to ask again
    say "$bad."; ask place "Where should L go?" "$HOME/l"                       # once more
  done                                                                          # a place that can work
  [ "$job" != update ] || ours || begun || no_l                                 # nothing to go on from
  [ "$dry" ] || recover                                                         # an earlier run first
  [ "$job" != update ] || [ "$dry" ] || ours || no_l                            # that one never came to its end
  before=$(cat "$notes/version" 2> /dev/null)                                   # empty for a first install
  read_answers; fits                                                            # now the build is known
  if [ ! "$from$tag$yes" ]; then                                                # where from
    ask from "Folder with the release's files, or download them?" download      # from GitHub
    [ "$from" != download ] || from=; fi                                        # --yes without --from downloads
  if [ "$from" ]; then names_dir; else names_net; fi                            # the names
  if [ ! "$given_without" ] && [ "$job" != update ] && with sql &&              # the one large piece
    ! sure "Include SQL? It is most of the size." y; then                       # 192 of 218 MB
    without="$without sql"; fi                                                  # the others are small
  if with python; then how_python; fi                                           # uv, pip, a path or none
  if with python && [ "$job" != update ] && [ ! "$modules$yes" ] &&             # only by a typed yes, or the option
    sure "Add $MODULES to it, from pypi.org (500 MB)?" n; then                  # not needed by L's Python
    modules=1; fi                                                               # downloaded by pip or uv
  choose; variables                                                             # which files; which variables
  [ "$rc" ] || { rc=$(shell_file)                                               # the usual one
    [ "$job" = update ] || ask rc "Shell file for them, or none?" "$rc"; }      # any file will do
  [ "$rc" = none ] || rc=$(whole "$rc")                                         # none is a word, not a file
  if [ "$claude" ]; then have claude || die "--claude: no claude on the PATH" 2 # before anything is written
  elif have claude && [ ! "$yes" ] && [ "$job" != update ] &&                   # it changes the settings of another program
    ! known l-labs && sure "Switch on the plugin for Claude Code?" n            # so only by a typed yes
  then claude=1; fi                                                             # an update leaves it as it is
}                                                                               # up to here only questions

plan() {                                                                        # show it, and ask for the last word
  need=0                                                                        # how much the files become
  if [ "$from" ]; then for f in $chosen; do                                     # gzip knows
    case $f in *.gz) k=$(gzip -l "$from/$f" 2> /dev/null |                      # a damaged one is found later
      awk 'NR == 2 { print $2 }') ;;                                            # the size unpacked
      *) k=$(wc -c < "$from/$f") ;; esac; need=$((need + ${k:-0})); done        # the others stay as they are
    need=$((need / 1048576 + 30))                                               # in MB, with room for Python
  elif with sql; then need=350; else need=100; fi                               # measured: 218 MB, 26 of them without SQL
  say ""; say "This will happen:"                                               # every change
  if [ "$before" ]; then say "  replace  L $before by $version in $place"       # also by the same one
    say "           files that you added or changed there stay"                 # see keep
  else say "  create   $place: L $version, $build, about $need MB"; fi          # a first install
  [ "$from" ] || say "  download $tag from github.com/$REPO"                    # its files are named as they come
  [ ! "$get_uv" ] || say "  download uv from $UV_FROM into $place/uv"           # the user said yes
  [ ! "$fetch" ] || say "  download Python $minor with uv into $place/uv"       # the user said yes to that too
  [ ! "$modules" ] || say "  download $MODULES from pypi.org"                   # after a yes, or the option
  if with python; then if [ "$venv" ]; then                                     # whose environment
    say "  add      the package l-native to $venv"                              # the user's
    else say "  make     L's own Python $minor in $env, with $pytool"; fi; fi   # in the place
  set -- $without ${no_py:+python}                                              # also a Python that can't be
  [ $# = 0 ] || say "  leave out $*"                                            # the reason comes at the end
  if [ "$rc" = none ]; then say "  no shell file is changed"                    # what to do instead comes at the end
  else say "  write    a block of 3 lines to $rc, for$set"; fi                  # the block names env.sh
  [ ! "$claude" ] || say "  add      the plugin in $place/agent to Claude Code" # it writes that to its own settings
  say "  Nothing else is changed."                                              # and it isn't
  r=$(running | tr '\n' ' ')                                                    # they keep the old files
  [ ! "$r" ] || say "  NOTE     L runs from there: stop process ${r}first"      # a plugin loaded later wouldn't fit
  if [ "$dry" ]; then say "Files for --from: SHA256SUMS.txt$chosen"; exit 0; fi # for a machine without a network
  [ "$yes" ] || sure "Go on?" n || { say "Nothing was changed."; exit 0; }      # --yes has said it
}                                                                               # now it begins

install() {                                                                     # first install, update, or the same again
  [ -d "$here/ffi" ] ||                                                         # examples, skills and the q server lie there
    die "to install or update, start ./install.sh in a checkout of LSDk" 2      # the copy in the place would lose them
  questions; plan                                                               # no change before these two
  if [ ! -d "$place" ]; then mkdir -p "$place" 2> /dev/null ||                  # read-only, or somebody else's
    die "can't make $place: may you write there?"; made=1; fi                   # made: an empty one goes again
  mkdir "$new" 2> /dev/null || die "can't write to $place: may you?"            # also the lock against a second run
  mine=1; say "$$ $MARK" > "$new/pid" || full                                   # from here on clean() removes it
  room=$(df -Pk "$place" | awk 'NR == 2 { print int($4 / 1024) }')              # free, in MB
  [ "${room:-$need}" -ge "$need" ] ||                                           # old and new are there for a while
    die "$place has $room MB free and needs $need: nothing was changed"         # before anything large is written
  [ "$from" ] || get_net                                                        # into .new/get
  verify; say "  checked  the files are those of the release"                   # by their sums
  if [ "$os" = mac ]; then for f in $chosen; do                                 # a browser marks what it downloads
    ! xattr -p com.apple.quarantine "$from/$f" > /dev/null 2>&1 || marked=1     # macOS would refuse such a program
  done; fi                                                                      # curl, wget and gh set no mark
  if [ "$marked" ]; then                                                        # only the user may decide that
    sure "Take the browser's download mark off the copies?" y ||                # --yes takes it off
    die "macOS doesn't start marked files: nothing was changed"; fi             # .new goes again
  lay_out                                                                       # all of it, in .new
  [ ! "$marked" ] || xattr -dr com.apple.quarantine "$new"                      # the originals keep theirs
  try; say "  checked  L starts here, and its plugins answer"                   # else the script has ended
  { say "without=$without"; say "set=$set"; say "shell=$rc"                     # for the next update
    say "build=$cpu_wish"; say "program=$program"; say "venv=$venv"             # what the user chose
    say "pytool=$pytool"; } > "$new/answers" || full                            # and what he was shown
  say "${release:-$version}" > "$new/version" || full                           # for the plan of the next update
  say "$MARK" > "$new/mark" || full; rm -rf "${new:?}/get"                      # nobody needs the archives now
  sums "$new" $ITEMS > "$new/files" || full                                     # the list for update and uninstall
  for i in $ITEMS; do                                                           # what the swap has to do
    if there "$new/$i"; then say "new $i"                                       # comes
    elif there "$place/$i"; then say "gone $i"; fi                              # was in the last release only
  done > "$new/READY.part" || full                                              # not yet by its name
  say "  saving   to disk"                                                      # a slow disk needs a while
  find "$new" \( -type f -o -type d \) -exec sync {} + 2> /dev/null || sync     # these files; else every program's, which can take minutes
  mv "$new/READY.part" "$new/READY" || full                                     # a rename, so never half a file
  mine='' made=''; forward                                                      # from here on only forward
  if with python && ! make_python; then fail=1                                  # L is whole without it
    say "  NOTE     L's own Python failed, see above. All else works."          # named where it happens
    say "           Try again with --python-program PROGRAM or --python=uv,"    # the same Python would fail again
    say "           or go without it: --without python"; fi                     # L doesn't need it
  if [ -x "$env/bin/python" ] && with python; then from_l; fi                   # the other way round
  write_shell                                                                   # last: L is there when a shell looks for it
  if [ "$claude" ] && ! claude_on; then fail=1                                  # all else is in place
    say "  NOTE     Claude Code didn't take the plugin:"                        # and why
    sed "s/^/           /" "$tmp/said"; fi                                      # in its own words
  say "  done     $place"                                                       # nothing moves after this
  l=$(lacking)                                                                  # now a look at the machine
  if [ "$l" ]; then say ""                                                      # nothing of it stops L
    say "Not here, and needed only for what is named:"; say "$l"; fi            # steps for the user
  say ""; say "Open a new shell, or run:  . $place/env.sh"                      # a script can't change its parent
  say "Then type:  l"                                                           # the first thing to do
  say "To test everything:  $here/install.sh --check"                           # the tests are in the checkout
  ! with vscode || for f in "$place"/vscode/*.vsix; do                          # one
    say "For VS Code:  code --install-extension $f"; done                       # that writes outside the place
  if known "$place/agent"; then                                                 # now, or since an earlier install
    say "Claude Code has the plugin in $place/agent (see /plugin there)"        # the user may have switched it off
  else say "For Claude Code:  claude plugin marketplace add $place/agent"       # the same by hand
    say "                  claude plugin enable l@l-labs"; fi                   # both are needed
  say "For q in Neovim and other editors:  $place/agent/dbg/lsp/README.md"      # they need a few lines each
  say "For another assistant:  the pages SKILL.md in $place/agent"              # it has a folder of its own for them
  exit "$fail"                                                                  # 1 if Python failed
}                                                                               # not reached

# ── uninstall and check ─────────────────────────────────────────────────────
uninstall() {                                                                   # remove what is on the lists
  good_place || die "$bad" 2                                                    # also sets new, old and notes
  ours || begun || no_l                                                         # nothing is known about the rest
  [ "$dry" ] || recover                                                         # an update that was broken off
  if [ ! -e "$notes/files" ]; then                                              # a first install that broke off, or an uninstall
    if [ ! "$dry" ]; then rm -f "${notes:?}/mark"                               # that had only its mark left
      rmdir "$notes" "$place"; fi 2> /dev/null                                  # if nothing else is there
    say "Nothing is installed here now."; exit 0; fi                            # and nothing is left of it
  rc=$(cat "$notes/shell-file" 2> /dev/null)                                    # the file with our block
  venv=$(cat "$notes/venv" 2> /dev/null)                                        # the environment with our package
  say "This will happen:"                                                       # the plan
  say "  remove   L $(cat "$notes/version") from $place"                        # by the lists
  say "           files that you added or changed there stay"                   # and are named
  [ ! "$venv" ] || say "  remove   the package l-native from $venv"             # nothing else of it
  [ ! "$rc" ] || say "  remove   the block of 3 lines from $rc"                 # no other line
  ! known "$place/agent" || say "  remove   its plugin from Claude Code"        # also if the user made it known
  [ ! "$dry" ] || exit 0                                                        # --dry-run
  [ "$yes" ] || sure "Go on?" n || { say "Nothing was changed."; exit 0; }      # as for the install
  if known "$place/agent"; then                                                 # before the folder goes
    claude_do disable --scope user l@l-labs                                     # 1 if it was off
    claude_do marketplace remove l-labs; fi                                     # so it forgets the place
  if known "$place/agent"; then                                                 # claude may be gone
    say "  NOTE     Claude Code still looks for the plugin. Take it out:"       # it does no harm
    say "           claude plugin disable l@l-labs"                             # both, in this order
    say "           claude plugin marketplace remove l-labs"; fi                # the user can do it later
  if [ -e "$rc" ]; then (block "$rc") 2> /dev/null || no_block "$rc" $?; fi     # first, so no shell looks for the rest
  if [ -f "$rc" ] && [ ! -s "$rc" ] && [ ! -e "$notes/shell-file.before" ]      # empty, and it wasn't there before
  then rm -f "${rc:?}"; fi                                                      # so this script made it
  if [ -x "$venv/bin/python" ]; then set -- pip uninstall -q l-native           # by the list of pip itself
    if have uv; then uv "$@" --python "$venv/bin/python"                        # it needs no pip in there
    else "$venv/bin/python" -Im "$@" -y; fi ||                                  # -y: asked above
      say "  NOTE     l-native is still in $venv"; fi                           # the user can do it
  cat "$notes/files" "$notes/python" 2> /dev/null > "$tmp/list"                 # the release, and L's Python
  sums "$place" $ITEMS python uv > "$tmp/now"                                   # what is there
  sort_out "$tmp/list" "$tmp/now" ours | remove "$place"                        # as this script wrote it
  for i in $ITEMS python uv; do                                                 # empty now, or with the user's files
    if [ -d "$place/$i" ] && [ ! -h "$place/$i" ]; then empty "$place/$i"; fi   # only empty folders go
  done                                                                          # whatever is left is the user's
  set -- python making version answers venv shell-file shell-file.before        # our notes...
  set -- "$@" files mark                                                        # ...the list and the mark last:
  for f; do rm -f "${notes:?}/${f:?}"; done; rmdir "$notes" 2> /dev/null        # so a break can be repeated
  if rmdir "$place" 2> /dev/null; then                                          # only if it is empty
    say "  done     nothing is left"; exit "$fail"; fi                          # the usual end
  say "  done     this is left in $place, for it isn't from here:"              # the user decides
  (cd "$place" && for f in .[!.]* *; do ! there "$f" ||                         # hidden ones too
    say "           $f ($(($(find "$f" ! -type d | wc -l))) files)"; done)      # how many are in each
  exit "$fail"                                                                  # 1 if the shell file still has a block
}                                                                               # this script has nothing there now

check() {                                                                       # the tests of every language
  [ -r "$here/tests/installed.sh" ] ||                                          # the copy in the place has no tests
    die "the tests are in the checkout of LSDk: start its install.sh" 2         # it is the same script
  exec sh "$here/tests/installed.sh" "$(whole "$place")" $long                  # its status is ours
}                                                                               # exec doesn't come back

# ── the options ─────────────────────────────────────────────────────────────
main() {                                                                        # the file is read whole before this runs
  yes='' from='' tag='' cpu_wish='' without='' modules='' wish='' rc='' dry=''  # nothing chosen yet
  pytool='' venv='' program='' given_tool='' get_uv='' fetch='' minor=''        # about Python
  given_place='' given_without='' old_set='' lack='' no_py='' job=install       # about earlier answers
  long='' claude='' release='' jit='' no_lib=''                                 # about the release, and what its Python lacks
  tmp='' mine='' made='' new='' marked='' fail=0                                # what clean() needs to know
  : "${HOME:?install.sh needs HOME}"                                            # L does too
  place=$HOME/l here=$(cd "$(dirname "$0")" && pwd)                             # the default, and this checkout
  while [ $# -gt 0 ]; do                                                        # each option
    case $1 in --*=*) o=$1; shift; set -- "${o%%=*}" "${o#*=}" "$@" ;; esac     # --name=VALUE
    if in_list "$1" "$VALUED"; then                                             # those with a value
      [ $# -gt 1 ] && [ "$2" ] || die "$1 needs a value" 2; fi                  # the next word
    case $1 in                                                                  # what it is
      --yes) yes=1 ;;                                                           # no questions
      --dir) given_place=1 place=$2; shift ;;                                   # the place
      --from) from=$2; shift ;;                                                 # files that are here
      --release) tag=$2; shift ;;                                               # files that are on GitHub
      --cpu) cpu_wish=$2; shift ;;                                              # a build
      --without) given_without=1                                                # in place of the last answer
        without="$without $(printf %s "$2" | tr , ' ')"; shift ;;               # checked below
      --python) given_tool=1 pytool=$2; shift                                   # how to make the environment
        case $pytool in uv | pip | none) ;; *)                                  # no program and no path
          die "--python=$pytool: one of uv, pip, none" 2 ;; esac ;;             # those have options of their own
      --venv) given_tool=1 venv=$(whole "$2"); shift ;;                         # an environment that is there
      --python-program) program=$2; shift ;;                                    # from which to make ours
      --python-packages) modules=1 ;;                                           # a yes to pypi.org
      --set | --no-set) in_list "$2" "$VARS" || die "$1 $2: one of $VARS" 2     # no other variable
        [ "$1" = --set ] && wish="$wish +$2" || wish="$wish -$2"; shift ;;      # + and - say which
      --claude) claude=1 ;;                                                     # a yes to the plugin
      --shell-file) rc=$2; shift ;;                                             # or none
      --dry-run) dry=1 ;;                                                       # show only
      --update | --check | --uninstall) job=${1#--} ;;                          # another job
      --check-all) job=check long=all ;;                                        # the whole ClickHouse suite as well
      --help | -h) usage; exit 0 ;;                                             # the list of options
      *) usage >&2; die "unknown option $1" 2 ;;                                # a typing mistake must not install
    esac; shift                                                                 # the next one
  done                                                                          # no word is left
  for x in $without; do in_list "$x" "$PARTS" ||                                # a misspelt piece would be installed
    die "--without $x: one of $PARTS" 2; done                                   # so it is an error
  [ "$job" != check ] || check                                                  # it asks nothing
  if [ ! "$yes" ] && [ ! -t 0 ]; then                                           # nobody could answer
    [ "$dry" ] || die "no terminal to ask at: use --yes, or see --help" 2       # rather than guess
    yes=1; fi                                                                   # to show the defaults needs no answer
  trap clean EXIT; trap 'exit 130' HUP INT TERM                                 # clean up on every way out
  tmp=$(mktemp -d) || die "can't make a temporary folder"                       # for lists and drafts
  machine                                                                       # or the end, if there is no build
  if [ "$job" = uninstall ]; then uninstall; else install; fi                   # an update is an install with answers
}                                                                               # nothing runs before this line is read

main "$@"                                                                       # now every function is known
