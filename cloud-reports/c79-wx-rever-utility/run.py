"""Run the corpus twice. Compare bytes before serializing any evidence."""
import argparse
import json
import os
import select
import shutil
import stat
import subprocess
from contextlib import contextmanager
from pathlib import Path

from cases import BASE_ENV, cases
from driver import APPLETS

WORK = Path("/workspace/scratch/c79-work")
PREFIX = 256


def as_bytes(s):
    return s if isinstance(s, bytes) else s.encode()


def snapshot(root):
    result = {}
    for p in sorted(root.rglob("*")):
        name = os.fsencode(p.relative_to(root)).hex()
        st = p.lstat()
        mode = stat.S_IMODE(st.st_mode)
        if stat.S_ISLNK(st.st_mode):
            result[name] = ("link", os.fsencode(os.readlink(p)))
        elif stat.S_ISDIR(st.st_mode):
            result[name] = ("dir", f"{mode:04o}")
        else:
            # Even under mask 0777 record contents. Measure before opening and
            # only add owner-read on this disposable copy after the child exits.
            if not mode & 0o400:
                p.chmod(mode | 0o400)
            result[name] = ("file", f"{mode:04o}", p.read_bytes())
    return result


@contextmanager
def fixture(c):
    # An exclusive, repeatable absolute path matters to namei's printed walk.
    WORK.mkdir(mode=0o700)
    try:
        for name, data in c.files.items():
            f = WORK / os.fsdecode(name)
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(data)
            f.chmod(c.pre_mode)
            os.utime(f, (946684800, 946684800))
        for name, target in c.links.items():
            (WORK / name).symlink_to(target)
        yield snapshot(WORK)
    finally:
        shutil.rmtree(WORK)


def bounded_yes(argv, opts):
    # The consumer closes its pipe after PREFIX bytes. Compare that full
    # prefix, all stderr and the actual wait result, including signal deaths.
    with subprocess.Popen(argv, **opts) as p:
        try:
            p.stdin.close()
            out = bytearray()
            while len(out) < PREFIX:
                if not select.select([p.stdout], [], [], 5)[0]:
                    raise TimeoutError(argv)
                data = os.read(p.stdout.fileno(), PREFIX - len(out))
                if not data:
                    break
                out.extend(data)
            p.stdout.close()
            p.wait(timeout=5)
            return bytes(out), p.stderr.read(), p.returncode
        finally:
            if p.poll() is None:
                p.kill()


def observe(c, exe, driver=False):
    # argv[0] must be the bare applet for the reference diagnostics. The
    # executable itself is an absolute path, never a shell or PATH lookup.
    argv = ([b"c79-driver"] if driver else []) + [c.app.encode(), *map(as_bytes, c.args)]
    opts = dict(executable=exe, cwd=WORK, env={**BASE_ENV, **c.env}, umask=c.mask,
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    with fixture(c) as before:
        if c.app == "yes":
            out, err, rc = bounded_yes(argv, opts)
        else:
            with subprocess.Popen(argv, **opts) as p:
                try:
                    out, err = p.communicate(c.data, timeout=5)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.communicate()
                    raise
                rc = p.returncode
        after = snapshot(WORK)
        changed = {k: after.get(k) for k in sorted(before.keys() | after.keys())
                   if before.get(k) != after.get(k)}
        return dict(stdout=out, stderr=err, rc=rc, files=changed)


def reference(root, app):
    return next(p for p in (root / "usr/bin" / app, root / "bin" / app) if p.is_file())


def run_one(c, driver, old=None):
    ref = observe(c, reference(Path("/"), c.app))
    wx = observe(c, driver, True)
    diff = [k for k in ref if ref[k] != wx[k]]
    row = dict(id=c.id, diff=diff, system=ref)
    if diff:
        row["wx"] = wx
    if old and c.app != "namei":
        earlier = observe(c, reference(old, c.app))
        if earlier != ref:
            row["gnu91"] = earlier
    return row


def run(rows, driver, old):
    assert len({c.id for c in rows}) == len(rows)
    for c in rows:
        try:
            row = run_one(c, driver, old)
            if row != run_one(c, driver, old):
                raise RuntimeError(f"non-repeatable observation: {row!r}")
            yield row
        except Exception:
            print("failed", c.id, flush=True)
            raise


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("driver", type=Path)
    parser.add_argument("--old", type=Path, help="optional unpacked Debian coreutils 9.1 root")
    parser.add_argument("--id", action="append", help="select exact ID, repeatable")
    parser.add_argument("--minimal", action="store_true")
    args = parser.parse_args()
    rows = cases()
    assert {c.app for c in rows} == set(APPLETS)
    if args.minimal:
        from minima import minima
        rows = minima()
    if args.id:
        rows = [c for c in rows if c.id in args.id]
        assert {c.id for c in rows} == set(args.id)
    for row in run(rows, args.driver.resolve(), args.old and args.old.resolve()):
        print(json.dumps(row, default=bytes.hex, separators=(",", ":")), flush=True)


if __name__ == "__main__":
    main()
