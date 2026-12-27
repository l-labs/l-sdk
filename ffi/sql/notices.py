# fmt: off
# black and ruff would move the comments that stand in column 81.
"""Print every crate linked into a plugin, its licence and the texts that must travel with it.

After a change of a Cargo.lock, in ffi/sql:
    python3 notices.py > THIRD_PARTY.txt
and in fdi/parquet, whose NOTICE begins with our own two lines:
    t=$(mktemp); (head -2 NOTICE; echo; python3 ../../ffi/sql/notices.py) > "$t"
    cat "$t" > NOTICE; rm "$t"
"""
import glob, json, os, subprocess, sys                                          # standard library only

TARGETS = ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu",             # what is released
           "aarch64-apple-darwin"]                                              # each may link crates that the others do not
crates = {}                                                                     # name and version -> package
for t in TARGETS:                                                               # a crate may be linked on one of them only
    out = subprocess.run(["cargo", "metadata", "--locked",                      # the lock file decides the versions
                          "--format-version=1", "--filter-platform", t],        # 1 is the only format there is
                         check=True, capture_output=True).stdout                # the resolved graph
    m = json.loads(out)                                                         # one object with packages and edges
    pkg = {p["id"]: p for p in m["packages"]}                                   # the edges name packages by id
    dep = {n["id"]: n["deps"] for n in m["resolve"]["nodes"]}                   # the edges
    todo, seen = [m["resolve"]["root"]], set()                                  # from the plugin down
    while todo:                                                                 # until every crate it reaches was met
        i = todo.pop()                                                          # the order does not matter, the list is sorted later
        if i in seen:                                                           # many crates share a dependency
            continue                                                            # its own dependencies are queued already
        seen.add(i)                                                             # before its dependencies, so a cycle ends
        p = pkg[i]                                                              # where its licence and source are named
        if any("proc-macro" in x["kind"] for x in p["targets"]):                # runs in the compiler
            continue                                                            # and is not linked, nor is what it uses
        if p["source"]:                                                         # somebody else's: ours are folders of this repository
            crates[p["name"], p["version"]] = p                                 # two versions of a crate are two entries
        todo += [d["pkg"] for d in dep[i]                                       # what it needs in turn
                 if any(k["kind"] is None for k in d["dep_kinds"])]             # normal dependencies, not those of builds and tests
own = pkg[m["resolve"]["root"]]                                                 # the plugin itself
lib = "lib" + next(x["name"] for x in own["targets"]                            # the heading names the file that is shipped
                   if "cdylib" in x["kind"])                                    # the target that L loads
texts, missing = {}, []                                                         # text -> (file name, crates); crates without one
for (name, ver), p in sorted(crates.items()):                                   # so that two runs print the same
    d = os.path.dirname(p["manifest_path"])                                     # the unpacked source
    fs = sorted({f for g in ("LICEN[CS]E*", "COPYING*", "COPYRIGHT*",           # the usual names
                             "NOTICE*", "UNLICENSE*")                           # Apache-2.0 asks for the NOTICE as well
                 for f in glob.glob(d + "/**/" + g, recursive=True)             # also beside a part of the source
                 if os.path.isfile(f) and "/assets/" not in f})                 # a logo is not linked
    if p.get("license_file"):                                                   # a name of its own
        fs = sorted({*fs, os.path.join(d, p["license_file"])})                  # counts as well
    if not fs:                                                                  # none was published
        missing.append(f"{name} {ver}")                                         # said below
    for f in fs:                                                                # a crate may have one file for each licence
        if os.path.basename(f) == "COPYING" and name == "zstd-sys":             # the GPL half of "BSD OR GPLv2"
            continue                                                            # the BSD licence is the one taken, its text is LICENSE
        s = "\n".join(x.rstrip() for x in                                       # texts that differ in blanks only are one
                      open(f, encoding="utf-8", errors="replace")               # old files are not always UTF-8
                      .read().strip().splitlines())                             # any line ending will do
        texts.setdefault(s, (os.path.basename(f), []))[1].append(               # each text once, however many crates share it
            f"{name} {ver}")                                                    # the crates stand above their text
if any("GNU GENERAL PUBLIC LICENSE" in s.upper()[:400] for s in texts):         # none is linked under it
    sys.exit("a GPL text among the licences: " + str([                          # no list is better than one that is wrong
        v for s, v in texts.items()                                             # which files, and of which crates
        if "GNU GENERAL PUBLIC LICENSE" in s.upper()[:400]]))                   # the title only: other licences mention the GPL further down
line = "=" * 80                                                                 # between two parts
print(f"Third-party software in {lib}\n")                                       # the title of the file
print("The plugin statically links the crates below. "                          # static linking is why the texts must travel along
      "Where a licence reads \"A OR B\", either may be chosen.")                # as SPDX defines it
print("zstd is offered under BSD or GPLv2: the BSD licence is taken.")          # a choice that has to be stated
print("The texts after the list are copied from the crates' published "         # where they come from
      "sources; a shared text is printed once.\n")                              # and why there are fewer texts than crates
for (name, ver), p in sorted(crates.items()):                                   # the list, before the long texts
    print(f"{name} {ver}  {p.get('license') or 'see its file'}  "               # some crates name a file instead of a licence
          f"{p.get('repository') or ''}".rstrip())                              # no blanks at the end when there is no address
print("\nThe Rust standard library is linked too: MIT OR Apache-2.0, "          # cargo does not list it
      "https://github.com/rust-lang/rust, "                                     # where its texts are
      "copyright the Rust Project contributors.")                               # the notice that both licences ask for
if missing:                                                                     # the licence is named above, the text is not in the source
    print("\nPublished without a licence file; the licence named in the "       # so nobody looks for a text
          "list applies: " + ", ".join(missing) + ".")                          # the crates it is true of
for s, (f, cs) in texts.items():                                                # in the order they were met, which is that of the crates
    print(f"\n{line}\n{f}: {', '.join(cs)}\n{line}\n\n{s}")                     # file name and crates as a heading
print(f"{len(crates)} crates, {len(texts)} texts, "                             # for whoever runs it
      f"without a file: {missing}", file=sys.stderr)                            # not into the file that is written
