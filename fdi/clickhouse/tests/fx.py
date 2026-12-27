#!/usr/bin/env python3
# fmt: off
# black and ruff would move the comments that stand in column 81.
"""fx.py - build the recorded tables of test_ch_fx.q with real ClickHouse servers.

A case is fx/<case>.sql. Every server version in fx/versions.txt runs it once
with `clickhouse local`, in an empty directory, and what it wrote is kept in the
archive fx/<version>.tar.gz as <version>/<case>/ (sorted names, no times or
owners: the same files give the same bytes; fx.q unpacks them for a test):
    data/d/<table>/, metadata/d/<table>.sql  the tables, as the server left them
    t.native[.lz4|.zst]        files the case wrote with INTO OUTFILE
    expected.tsv               the answer of the last SELECT (names, types, rows)
    sql.md5                    the md5 of the .sql these files came from

The case creates its table as `t` (the session is already in database d) or
writes t.native; the last SELECT must state its ORDER BY. Comment lines steer it:
    -- q: select from t where a=1    what L runs; without it, select from t
    -- only: 25.3.6.56 27.1.1.1439   the versions that can run it; else all
    -- err: nyi: clickhouse type *   L must raise this (a like pattern) instead
    -- rows: 0                       the right answer has no rows; else that fails
    -- pack: --none                  pack t.native with `clickhouse compressor`
    -- mask: 3900000000 9 30         afterwards, by hand: the newest part claims so
                                     many rows, of which only these are kept

usage: fx.py [-f] [--bin DIR]... [--fx DIR] [CASE]...
  --bin   a `clickhouse` program or a directory to search (or $CH_FX_BIN, colon
          separated); each is asked for its version, and only ever run as
          `clickhouse local`
  -f      rebuild a case whose sql has not changed; else that case is left alone
"""
import argparse, glob, gzip, hashlib, os, re, shutil, struct                    # the standard library
import subprocess, sys, tarfile, tempfile                                       # and nothing else

HERE = os.path.dirname(os.path.abspath(__file__))                               # fx lies beside this file
ENV = dict(os.environ, TZ='UTC', LC_ALL='C')                                    # so that a time prints the same everywhere


def servers(dirs, want):                                                        # want: the versions of versions.txt
    """{version: program} for the wanted versions found under dirs."""
    got = {}                                                                    # the first program of a version wins
    for top in dirs:                                                            # each a program or a directory
        found = os.walk(top) if os.path.isdir(top) else [                       # all below it...
            (os.path.dirname(top), [], ['clickhouse'])]                         # ...or itself
        for d, _, names in found:                                               # d: a directory with files names
            p = os.path.join(d, 'clickhouse')                                   # the only name looked for
            if 'clickhouse' not in names or not os.access(p, os.X_OK):          # not one
                continue                                                        # to the next directory
            r = subprocess.run([p, 'local', '--version'], env=ENV,              # a path can lie about its version
                               capture_output=True, text=True)                  # so the program says it
            m = re.search(r'version (\d+(?:\.\d+)+)', r.stdout)                 # four numbers
            if m and m[1] in want:                                              # others are left alone
                got.setdefault(m[1], p)                                         # keep it
    return got                                                                  # some may be missing


def directive(sql, key):                                                        # the same lines that fx.q reads
    m = re.search(rf'^-- {key}:[ \t]*(.*?)[ \t]*$', sql, re.M)                  # one line of the case
    return m and m[1]                                                           # its value, or None


def build(prog, sql, dest):                                                     # an error text, or None
    """Run one case with one server; dest is replaced only when all worked."""
    parent = os.path.dirname(dest)                                              # on the same disk, so a rename will do
    with tempfile.TemporaryDirectory(prefix='chfx.', dir=parent) as tmp:        # it goes in any case
        out, root = tmp + '/out', tmp + '/root'                                 # what is kept; the server's own files
        os.makedirs(out)                                                        # where OUTFILE writes
        run = [prog, 'local', '--path', root, '--multiquery',                   # no server is started
               '--max_threads', '1']                                            # one thread: the same parts every time
        text = sql.rstrip().rstrip(';')                                         # the last SELECT gets a format
        r = subprocess.run(                                                     # the whole case at once
            run, input=(f'CREATE DATABASE d ENGINE=Atomic; USE d;\n{text}'      # the database of every case
                        ' FORMAT TSVWithNamesAndTypes;').encode(),              # what test_ch_fx.q reads
            cwd=out, env=ENV, capture_output=True)                              # both outputs
        if r.returncode:                                                        # the server refused it
            return r.stderr.decode('utf8', 'replace').strip()[:600]             # in its own words
        if r.stdout.count(b'\n') < 2:                                           # names and types are always there
            return 'the last statement gave no answer'                          # as when it is no SELECT
        data = root + '/data/d'                                                 # links to the tables
        for t in os.listdir(data) if os.path.isdir(data) else []:               # a Native case has none
            shutil.copytree(f'{data}/{t}', f'{out}/data/d/{t}')                 # follows the link into store/
            os.makedirs(out + '/metadata/d', exist_ok=True)                     # once is enough
            shutil.copy(f'{root}/metadata/d/{t}.sql', out + '/metadata/d')      # the key and the settings
        if not (os.path.isdir(out + '/data/d/t') or                             # the table...
                any(f.startswith('t.native') for f in os.listdir(out))):        # ...or the file
            return 'no table t and no file t.native*'                           # L would have nothing to read
        if directive(sql, 'mask'):                                              # a part that no server would write
            part = max(glob.glob(out + '/data/d/t/*_*_*_*_*'))                  # the newest: a DELETE has made it
            mask(prog, part, *map(int, directive(sql, 'mask').split()))         # rows, and those kept
        if directive(sql, 'pack'):                                              # the server's own packing, not an lz4 or zstd file
            r2 = subprocess.run(                                                # to a second file
                [prog, 'compressor', *directive(sql, 'pack').split(),           # by its options
                 out + '/t.native', out + '/packed'],                           # from, to
                env=ENV, capture_output=True)                                   # quiet
            if r2.returncode:                                                   # the packer refused
                return r2.stderr.decode('utf8', 'replace').strip()[:600]        # its words again
            os.replace(out + '/packed', out + '/t.native')                      # under the name of the plain one
        with open(out + '/expected.tsv', 'wb') as f:                            # bytes, as they came
            f.write(r.stdout)                                                   # the answer
        with open(out + '/sql.md5', 'w') as f:                                  # which question it answers
            f.write(hashlib.md5(sql.encode()).hexdigest() + '\n')               # fx.q compares it
        shutil.rmtree(dest, ignore_errors=True)                                 # the old files
        os.rename(out, dest)                                                    # the new ones


def varint(n):                                                                  # seven bits a byte, low first
    """n as the format stores a count."""
    return bytes([n]) if n < 128 else bytes([n & 127 | 128]) + varint(n >> 7)   # the high bit: more follow


def mask(prog, part, rows, *kept):                                              # for the case mask_huge
    """Let a part of one sparse column z and a delete mask claim more rows than
    any memory holds. The mask becomes sparse too, so a few bytes stand for all
    rows, and every fact agrees: marks, count.txt, positions. The server's
    compressor packs the blocks, so their checksums are right."""
    def put(name, data):                                                        # one stream of a column
        r = subprocess.run([prog, 'compressor', '--none'], input=data,          # not packed, but with a header
                           env=ENV, capture_output=True, check=True)            # an error ends this script
        with open(f'{part}/{name}.bin', 'wb') as f:                             # its data
            f.write(r.stdout)                                                   # one block
        with open(f'{part}/{name}.mrk2', 'wb') as f:                            # its marks: one granule, then the end of the file
            f.write(struct.pack('<6Q', 0, 0, rows, len(r.stdout), 0, 0))        # three numbers each

    def edit(name, old, new):                                                   # one text of the part
        s = open(f'{part}/{name}').read()                                       # all of it
        if s.count(old) != 1:                                                   # another version writes it differently
            raise ValueError(f'{name}: {old!r} is there {s.count(old)} times')  # then this has to change
        with open(f'{part}/{name}', 'w') as f:                                  # in place
            f.write(s.replace(old, new))                                        # once
    gaps = [b - a - 1 for a, b in zip([-1, *kept], kept)]                       # rows left out before each kept one
    where = b''.join(map(varint, gaps)) + varint(                               # the positions...
        rows - kept[-1] - 1 | 1 << 62)                                          # ...and the rows after the last, with the flag of the end
    for name in 'z', '_row_exists':                                             # both have values on the kept rows only
        put(name + '.sparse.idx', where)                                        # so the same positions
    put('_row_exists', b'\1' * len(kept))                                       # 1: the row is there
    with open(part + '/z.mrk2', 'r+b') as f:                                    # its data stay
        f.seek(16)                                                              # the third number of the first mark
        f.write(struct.pack('<Q', rows))                                        # rows of the granule
    edit('count.txt', open(part + '/count.txt').read(), str(rows))              # rows of the part
    edit('serialization.json', '"kind":"Default","name":"_row_exists"',         # it was written plain
         '"kind":"Sparse","name":"_row_exists"')                                # and is sparse now
    if os.path.exists(part + '/columns_substreams.txt'):                        # newer servers list the files
        edit('columns_substreams.txt',                                          # one more than before
             '1 substreams for column `_row_exists`:\n',                        # the values
             '2 substreams for column `_row_exists`:\n'                         # the values...
             '\t_row_exists.sparse.idx\n')                                      # ...and the positions


def files(d):                                                                   # in one order everywhere
    """Every file under d."""
    return sorted(os.path.join(p, f) for p, _, fs in os.walk(d) for f in fs)    # whole paths


def size(d):                                                                    # for the report
    """The bytes of all files under d."""
    return sum(map(os.path.getsize, files(d)))                                  # unpacked


def pack(top, v, dest):                                                         # one archive a server
    """Archive top/v; nothing in it says when, where or by whom it was packed."""
    USTAR = tarfile.USTAR_FORMAT                                                # the plainest header
    with (open(dest + '.new', 'wb') as f,                                       # renamed when it is whole
          gzip.GzipFile('', 'wb', 9, f, 0) as z,                                # neither a name nor a time in it
          tarfile.open(fileobj=z, mode='w', format=USTAR) as t):                # files one after another
        for p in files(f'{top}/{v}'):                                           # sorted
            i = tarfile.TarInfo(os.path.relpath(p, top))                        # mode 644, owner 0, time 0
            i.size = os.path.getsize(p)                                         # the one fact it needs
            with open(p, 'rb') as g:                                            # the content
                t.addfile(i, g)                                                 # behind its header
    os.replace(dest + '.new', dest)                                             # only a whole archive takes the name


def main():                                                                     # see the usage above
    """Read the command line, build, and end with 1 when a case failed."""
    a = argparse.ArgumentParser(usage=__doc__[__doc__.index('fx.py [-f]'):])    # the text above is the help
    a.add_argument('-f', action='store_true')                                   # rebuild
    a.add_argument('--bin', action='append', default=[])                        # more than one may be given
    a.add_argument('--fx', default=HERE + '/fx')                                # another place for all of it
    a.add_argument('case', nargs='*')                                           # none: every case
    a = a.parse_args()                                                          # or the help
    vers = open(a.fx + '/versions.txt').read().split()                          # one a line
    prog = servers(a.bin or os.environ.get('CH_FX_BIN', '').split(':'), vers)   # those that are here
    have = sorted(f[:-4] for f in os.listdir(a.fx) if f.endswith('.sql'))       # the cases there are
    if set(a.case) - set(have):                                                 # a slip of the pen
        sys.exit('fx.py: no such case: '                                        # before anything is changed
                 + ' '.join(sorted(set(a.case) - set(have))))                   # which
    with tempfile.TemporaryDirectory(prefix='chfx.') as top:                    # the archives, unpacked
        bad = update(a, vers, prog, have, top)                                  # and brought up to date
    sys.exit(bad > 0)                                                           # 1: some case is missing or old


def update(a, vers, prog, have, top):                                           # a: the command line
    """Unpack the archives, bring the cases up to date, pack them again; the
    number of cases that failed."""
    bad = 0                                                                     # none yet
    for v in vers:                                                              # each server
        os.makedirs(f'{top}/{v}')                                               # a new version has no archive
        if os.path.exists(f'{a.fx}/{v}.tar.gz'):                                # the others have
            with tarfile.open(f'{a.fx}/{v}.tar.gz') as t:                       # what was built before
                t.extractall(top, filter='data')                                # plain files only
        for c in set(os.listdir(f'{top}/{v}')) - set(have):                     # its .sql is gone
            shutil.rmtree(f'{top}/{v}/{c}')                                     # so nobody reads it
    for c in a.case or have:                                                    # one case after another
        sql = open(f'{a.fx}/{c}.sql').read()                                    # the question
        only = (directive(sql, 'only') or ' '.join(vers)).split()               # who can answer it
        if set(only) - set(vers):                                               # it would never be built
            sys.exit(f'fx.py: {c}: unknown version in "-- only:"')              # nothing was packed yet
        for v in vers:                                                          # by each server
            bad += case(a, prog.get(v), sql, f'{top}/{v}/{c}', v in only,       # 0 or 1
                        f'{v} {c}: ')                                           # how its line begins
    for v in vers:                                                              # also when some case failed: the others are good
        pack(top, v, f'{a.fx}/{v}.tar.gz')                                      # the same bytes when nothing changed
        print(f'{v}.tar.gz: {len(files(f"{top}/{v}"))} files, '                 # what is in it
              f'{size(f"{top}/{v}")} bytes, '                                   # unpacked
              f'packed {os.path.getsize(f"{a.fx}/{v}.tar.gz")}')                # and as it is in the repository
    print(f'fixtures: {len(have)} cases, {bad} failed')                         # the sum that a caller reads
    return bad                                                                  # for the exit code


def case(a, prog, sql, dest, wanted, name):                                     # prog: None when there is no such program
    """Bring one case of one server up to date; did that fail?"""
    if not wanted:                                                              # not for this version, or no longer
        shutil.rmtree(dest, ignore_errors=True)                                 # then there are no files of it
        return False                                                            # which is right
    try:                                                                        # is it there?
        same = (open(dest + '/sql.md5').read().strip()                          # the question it was built from
                == hashlib.md5(sql.encode()).hexdigest())                       # and the one of today
    except OSError:                                                             # never built
        same = False                                                            # so build it
    if same and not a.f:                                                        # a server is not needed for it
        print(name + 'up to date')                                              # said
        return False                                                            # and left alone
    err = (build(prog, sql, dest) if prog else                                  # the text of what went wrong
           'no server program of this version (see --bin)')                     # it stays as it was
    print(name + (f'FAILED: {err}' if err                                       # one line a case
                  else f'built, {size(dest)} bytes'), flush=True)               # at once: a build takes seconds
    return err is not None                                                      # counted by the caller


main()                                                                          # this file is a program, not a module
