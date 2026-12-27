#!/usr/bin/env python3
# fmt: off
# black and ruff would move the comments that stand in column 81.
# The gate of the function reference in ffi/sql/README.md.
#
#     functions.py --l L --lib LIB   run every example of the reference
#     functions.py --text            only compare its names with the source
#
# L is the L program and LIB the built libl_sql.so. The gate fails
#
# - if a function that src/udfs.rs registers, a name that src/dialect.rs accepts
#   for the dialect `ch`, or one that SHOW FUNCTIONS lists has no entry;
# - if an example doesn't give what the page says, in each dialect that its
#   entry names, and under each other name of the function;
# - if a null argument gives something else than a null, and the entry doesn't
#   mention nulls;
# - if a block marked `q example` in the README prints something else than the
#   `text` block behind it;
# - if an example is still marked `<!-- not run -->`: its answer was written
#   from the source, and nobody has seen it yet.
#
# Exit status: 0 if nothing is wrong, else 1.
import argparse                                                                 # the options above
import os                                                                       # paths, for a process in another folder
import pathlib                                                                  # the plugin's folder
import re                                                                       # the page and the source are read by patterns
import shutil                                                                   # copies of what a user has in one folder
import subprocess                                                               # L
import sys                                                                      # the exit status
import tempfile                                                                 # where L runs

SQL = pathlib.Path(__file__).resolve().parents[1]                               # ffi/sql
PAGE = SQL / "README.md"                                                        # the reference is a part of it
HEAD = "## Reference: every function\n"                                         # where that part begins
FENCE = re.compile(r"^```([^\n]*)\n(.*?)^```$", re.M | re.S)                    # kind and content of a block
PAIR = re.compile(r"(?:`(pg|ch)`: )?`([^`]+)` → `([^`]+)`")                     # an example, perhaps for one dialect only
UNSEEN = "<!-- not run -->"                                                     # stands behind an example, or before a block
QUERY = re.compile(r"(SELECT|WITH|VALUES)\b")                                   # an example that is a whole statement


class Entry:                                                                    # one row of a table
    def __init__(self, cells):                                                  # its cells
        names, *_, self.said, where, examples = cells                           # a function has a type of answer behind the names
        self.call = len(cells) == 5                                             # an operator, a type or a part of a query has four
        first, _, late = names.partition("in `pg` also")                        # behind these words: names that `ch` refuses
        self.dialects = [d for d in ("pg", "ch")                                # both, or the one that the cell names
                         if where in ("both", f"`{d}`")]                        # as in the column's heading
        spans = re.findall(r"`([^`]+)`", first)                                 # the signature, then other names
        self.sign = spans[0]                                                    # such as `abs(x)`
        self.name = re.match(r"\w*", self.sign)[0]                              # what is before the bracket
        self.names = {self.name: self.dialects}                                 # name -> dialects in which it works
        self.names.update({n: self.dialects for n in spans[1:]                  # the same as the first name
                           if self.call})                                       # operators have an example of one
        self.names.update({n: ["pg"] for n in re.findall("`([^`]+)`", late)})   # the engine's own second names
        self.pairs = PAIR.findall(examples)                                     # (dialect or nothing, code, answer)


def entries(text):                                                              # the rows of all tables of the reference
    part = re.split(r"^## ", text.partition(HEAD)[2], flags=re.M)[0]            # up to the next heading of its level
    rows = []                                                                   # in the order of the page
    for line in part.split("\n"):                                               # a row is one line
        cells = [c.strip().replace(r"\|", "|") for c in                         # a bar inside a cell is written \|
                 re.split(r"(?<!\\)\|", line)[1:-1]]                            # the line begins and ends with a bar
        if len(cells) in (4, 5) and cells[0].startswith("`"):                   # no heading, and no line of dashes
            rows.append(Entry(cells))                                           # an entry
    return rows                                                                 # for all checks


def cut(text, start, end):                                                      # the source between two marks
    return text[text.index(start):text.index(end, text.index(start))]           # a missing mark is an error


def code(name):                                                                 # a source file without its remarks
    lines = (SQL / "src" / name).read_text().split("\n")                        # the code ends at column 80
    return "\n".join(line[:80].rstrip() for line in lines)                      # a remark could hold a quoted word


def of_source():                                                                # the plugin's functions, and all names of `ch`
    made = cut(code("udfs.rs"), "fn build_registry", "\npub fn call(")          # where all are registered
    own = re.findall(r'(?:scalar_udf|Udaf::new|make_quantile)\("(\w+)"', made)  # one by one
    own += re.findall(r'with_aliases\(\["(\w+)"\]', made)                       # second names that the plugin adds
    for many in re.findall(r"for \(?name.*? in \[(.*?)\] \{", made, re.S):      # a list of names in a loop
        own += re.findall(r'(?:\(|^|, )"(\w+)"', many)                          # the first word of each item
    text = code("dialect.rs")                                                   # what `ch` accepts, in four places
    same = cut(text, "const CH_SAME", ";").partition('"')[2]                    # names with one meaning in both
    names = set(re.findall(r"\w+", same))                                       # one text of many words
    names |= set(re.findall(r'\("(\w+)", ', cut(text, "const CH_AS", "];")))    # names that stand for another
    names |= set(re.findall(r'\("(\w+)", ', cut(text, "const CH_FORM", "];")))  # and those that stand for an expression
    names |= set(re.findall(r'"(\w+)"', cut(text, "let part =", "unread(")))    # aggregates that have forms
    made_if = cut(text, "fn rewrite_ch_function", "\nfn ")                      # the forms with a condition
    names |= set(re.findall(r'"(\w+if)"', made_if))                             # all but those of the quantiles
    names |= {n + "if" for n in names if n.startswith("quantile")}              # which are made by a rule
    names.add("tostartofinterval")                                              # has a function of its own there
    own = {n.lower() for n in own}                                              # SQL knows no case here
    late = {"every": "bool_and", "variance": "var", "sign": "signum"}           # a second name counts in `pg` only
    first = {late.get(n, n) for n in own}                                       # and the function's own name in `ch`
    return own, names | first                                                   # of the plugin itself, and all that ch accepts


def statement(text):                                                            # an example as a statement
    return text if QUERY.match(text) else f"SELECT {text} AS x"                 # most are one expression


def with_nulls(entry):                                                          # the first example with each argument null
    text = entry.pairs[0][1] if entry.call else ""                              # a call such as f(a, b)
    call = re.fullmatch(rf"{entry.name}\((.*)\)", text)                         # and nothing around it
    if not call or " IN " in text or " PLACING " in text:                       # words between the arguments
        return                                                                  # cannot be taken apart
    items, depth, quoted = [""], 0, False                                       # arguments, brackets that are open, inside a text
    for c in call[1]:                                                           # letter by letter
        quoted ^= c == "'"                                                      # a comma in a text is no end
        depth += 0 if quoted else (c in "([") - (c in ")]")                     # nor one inside brackets
        if c == "," and not depth and not quoted:                               # the end of an argument
            items.append("")                                                    # the next one begins
        else:                                                                   # a part of this one
            items[-1] += c                                                      # as it is
    items = [item.strip() for item in items if item]                            # none for f()
    for i, item in enumerate(items):                                            # one null at a time
        null = items[:i] + [f"CASE WHEN 1=0 THEN {item} END"] + items[i + 1:]   # null, and still of its type
        yield f"SELECT ({entry.name}({', '.join(null)})) IS NULL AS x"          # a null boolean of L reads 0b


def jobs(rows):                                                                 # all statements: what, dialect, text, answer
    for e in rows:                                                              # by entry
        for i, (only, text, answer) in enumerate(e.pairs):                      # a prefix chooses one dialect
            for name, where in e.names.items():                                 # the first example under every name
                if i and name != e.name:                                        # the others under the first name
                    continue                                                    # that is enough
                call = text if name == e.name else re.sub(                      # an operator has one name
                    rf"\b{e.name}\b", name, text)                               # the same call with another name
                for d in where:                                                 # in each dialect
                    if only in ("", d):                                         # that the example is for
                        yield f"{e.sign}: {name}", d, statement(call), answer   # the answer that the page shows
        if e.pairs and not re.search(r"\bnulls?\b", e.said, re.I):              # the general rule holds
            for text in with_nulls(e):                                          # for every argument
                yield f"{e.sign} of a null", e.dialects[0], text, "1b"          # null, or an error


def run(l, lib, work, script):                                                  # a script of L in a folder like a user's
    shutil.copy(SQL / "sql.q", work)                                            # the plugin's q file
    shutil.copy(lib, work / "libl_sql.so")                                      # and the library beside it
    env = {k: v for k, v in os.environ.items() if not k.startswith("L_")}       # no setting of ours
    done = subprocess.run([l, script, "-q"], cwd=work, env=env, timeout=600,    # the script comes first
                          stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,     # no prompt
                          stderr=subprocess.STDOUT)                             # an error is output as well
    return done.stdout.decode(errors="replace")                                 # for the comparison


def agree(said, answer):                                                        # the page may end a long error with ..
    if answer.startswith("'") and answer.endswith(" .."):                       # a part of its text
        return said.startswith(answer[:-3])                                     # the rest is left out
    return said == answer                                                       # letter for letter


def main():                                                                     # see the top of the file
    ask = argparse.ArgumentParser(description="Check the SQL reference.")       # --help
    ask.add_argument("--text", action="store_true")                             # without L
    ask.add_argument("--l")                                                     # the program
    ask.add_argument("--lib")                                                   # the library
    opts = ask.parse_args()                                                     # wrong options end here
    if not opts.text and not (opts.l and opts.lib):                             # the full check needs both
        ask.error("--l and --lib, or --text")                                   # say so
    text = PAGE.read_text()                                                     # the page
    rows, bad, ran = entries(text), [], 0                                       # entries, faults, examples that ran
    have = {d: {n.strip("()").lower() for e in rows if e.call                   # today() is written with brackets
                for n, where in e.names.items() if d in where}                  # names of a dialect
            for d in ("pg", "ch")}                                              # for both
    own, ch = of_source()                                                       # what the source says
    bad += [f"no entry for {n} in `{d}`" for d, names in                        # the plugin's own work in both
            (("pg", own), ("ch", ch)) for n in sorted(names - have[d])]         # and the names of `ch`
    bad += [f"{e.sign} has no example" for e in rows if not e.pairs]            # an entry needs one
    bad += [f"`ch` doesn't accept {n}" for n in sorted(have["ch"] - ch)]        # the page promises too much
    if (late := text.count(UNSEEN)):                                            # not ready for a release
        bad.append(f"{late} examples are marked as not run")                    # run the full check, then take the marks away
    if not opts.text:                                                           # now with L
        l, lib = os.path.abspath(opts.l), os.path.abspath(opts.lib)             # for another folder
        blocks = [*FENCE.finditer(text)]                                        # of the whole page
        with tempfile.TemporaryDirectory() as made:                             # nothing is left behind
            work = pathlib.Path(made)                                           # L runs here
            todo = [*jobs(rows)]                                                # every statement
            (work / "statements.txt").write_text(                               # one on a line
                "".join(f"{d}\t{s}\n" for _, d, s, _ in todo))                  # dialect and text
            (work / "tables.q").write_text("".join(                             # the page's own tables
                b[2] for b in blocks if b[1] == "q tables"))                    # a block with that mark
            shutil.copy(SQL / "tests/functions.q", work)                        # it runs them
            said = run(l, lib, work, "functions.q").split("\n")                 # one line for each
            mark = "functions of the engine:"                                   # behind the answers
            if len(said) <= len(todo) or said[len(todo)] != mark:               # L ended early
                sys.exit("functions.q:\n" + "\n".join(said[-20:]))              # its last words
            for (what, d, sql, answer), got in zip(todo, said):                 # in the same order
                null = what.endswith("of a null") and got.startswith("'")       # an argument that must be a constant
                if agree(got, answer) or null:                                  # as the page says
                    ran += 1                                                    # counted
                else:                                                           # what was asked and what came
                    bad.append(f"{what} in `{d}`: {sql}\n    gives {got}"       # both, for a comparison
                               f"\n    not   {answer}")                         # one below the other
            every = {n for n in said[len(todo) + 1:]                            # what a session lists
                     if re.fullmatch(r"\w+", n)}                                # some rows there hold a syntax
            bad += [f"SHOW FUNCTIONS has {n}, and there is no entry"            # the engine's functions
                    for n in sorted(every - have["pg"])]                        # without an entry
            for block, after in zip(blocks, blocks[1:]):                        # the README's longer examples
                if block[1] == "q example":                                     # with their output behind them
                    (work / "block.q").write_text(block[2])                     # a script
                    got = run(l, lib, work, "block.q")                          # each in its own process
                    ran += 1                                                    # counted
                    same = [re.sub(" +$", "", t, flags=re.M)                    # L pads its columns to the widest cell
                            for t in (got, after[2])]                           # and a page leaves such blanks out
                    if after[1] != "text" or same[0] != same[1]:                # what is printed must stand behind it
                        line = text.count("\n", 0, block.start()) + 1           # where it is
                        bad.append(f"README.md:{line} prints\n{got}")           # what came
    print("\n".join(bad), end="\n" if bad else "")                              # all faults
    count = len({n for names in have.values() for n in names})                  # a name of both counts once
    print(f"sql reference: {len(rows)} entries, {count} names, "                # the last line
          f"{len(own)} registered by the plugin, "                              # of them
          f"{ran} statements ran, {len(bad)} FAIL")                             # and the verdict
    return bool(bad)                                                            # 1 fails a build


if __name__ == "__main__":                                                      # a program, not a module
    sys.exit(main())                                                            # the exit status
