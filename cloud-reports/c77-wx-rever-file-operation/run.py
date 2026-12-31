"""Run each fixture twice on each executable, recreating the exact same cwd."""

import argparse
import collections
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess

from cases import APPLETS, corpus

EPOCH = 1_600_000_000_000_000_000
ENV = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "TZ": "UTC0"}


def setup(root, c):
    root.mkdir(mode=0o700)
    for name, kind, mode, data in c.nodes:
        path = root / name
        if kind == "l":
            path.symlink_to(os.fsdecode(data))
        elif kind == "d":
            path.mkdir()
        else:
            path.write_bytes(data)
        if kind != "l":
            path.chmod(mode)
    for name, *_ in c.nodes:
        os.utime(root / name, ns=(EPOCH, EPOCH), follow_symlinks=False)


def snapshot(root, c):
    tree = {}

    def visit(path):
        info = path.lstat()
        mode = stat.S_IMODE(info.st_mode)
        row = {"mode": f"{mode:04o}"}
        tree[str(path.relative_to(root))] = row
        # For -p only compare preservation of a known mtime. Reads can
        # advance source atime and newly written files can have "now" times.
        if c.times and c.app in ("cp", "install"):
            if path.name == "b":
                row["preserved_mtime"] = info.st_mtime_ns == EPOCH
        elif c.times:
            row.update(atime=info.st_atime_ns, mtime=info.st_mtime_ns)
        if stat.S_ISLNK(info.st_mode):
            row.update(kind="l", target=os.readlink(bytes(path)).hex())
        elif stat.S_ISDIR(info.st_mode):
            row.update(kind="d")
            # Save actual mode first. Permit inspection/cleanup of mode 000.
            path.chmod(mode | 0o700)
            for child in sorted(path.iterdir()):
                visit(child)
        else:
            assert stat.S_ISREG(info.st_mode) and info.st_size <= 65536
            if not mode & 0o400:
                path.chmod(mode | 0o400)
            row.update(kind="f", links=info.st_nlink, data=path.read_bytes().hex())
            if not mode & 0o400:
                path.chmod(mode)

    for child in sorted(root.iterdir()):
        visit(child)
    return tree


def execute(root, c, cmd):
    setup(root, c)
    try:
        # Both GNU releases must see the same argv[0] as the applet name.
        argv = [cmd[0].name, *cmd[1:], *c.args] if len(cmd) > 1 else [c.app, *c.args]
        p = subprocess.run(argv, executable=cmd[0], cwd=root, input=c.stdin, capture_output=True,
                           env={**ENV, "__RUBASH_UMASK": f"{c.mask:04o}"}, umask=c.mask,
                           timeout=10)
        if p.returncode < 0 or p.returncode in (125, 126, 127):
            raise RuntimeError((c.id, cmd, p.returncode, p.stderr))
        return dict(exit=p.returncode, stdout=p.stdout.hex(), stderr=p.stderr.hex(),
                    tree=snapshot(root, c))
    finally:
        shutil.rmtree(root)


def diff(a, b):
    keys = [k for k in ("exit", "stdout", "stderr") if a[k] != b[k]]
    ta, tb = a["tree"], b["tree"]
    if ta.keys() != tb.keys():
        keys.append("names")
    return keys + sorted({k for path in ta.keys() & tb.keys()
                          for k in ta[path].keys() | tb[path].keys()
                          if ta[path].get(k) != tb[path].get(k)})


def oracles(legacy):
    refs = {}
    for app in APPLETS:
        gnu = Path("/usr/bin") / app
        old, = [p / app for p in (legacy / "bin", legacy / "usr/bin") if (p / app).is_file()]
        for exe in (gnu, old):
            out = subprocess.check_output([exe, "--version"], env=ENV)
            print(exe, out.splitlines()[0].decode())
        refs[app] = (gnu, old)
    return refs


def observe(root, driver, refs, c):
    gnu, old = refs[c.app]
    commands = [[gnu], [driver, c.app], [old]]
    results = [execute(root, c, cmd) for cmd in commands]
    for cmd, expected in reversed(list(zip(commands, results))):
        got = execute(root, c, cmd)
        if got != expected:
            raise RuntimeError(("unstable", c.id, cmd, diff(expected, got)))
    g, w, o = results
    return dict(id=c.id, diff=diff(g, w), legacy_diff=diff(g, o),
                gnu=g, wx=w if w != g else "gnu", legacy=o if o != g else "gnu")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("driver", type=Path)
    parser.add_argument("legacy", type=Path, help="root of extracted coreutils 9.1 package")
    parser.add_argument("output", type=Path)
    parser.add_argument("--work", type=Path, help="unused path for the per-run scratch directory")
    parser.add_argument("--id", action="append", help="only this ID (repeatable)")
    args = parser.parse_args()
    driver = args.driver.resolve()
    refs = oracles(args.legacy.resolve())
    root = (args.work or driver.parent / "fixture").resolve()
    print("cwd", root)
    cases = corpus()
    if args.id:
        by_id = {c.id: c for c in cases}
        cases = [by_id[i] for i in args.id]
    counts = collections.Counter()
    with args.output.open("w", encoding="ascii") as out:
        for c in cases:
            row = observe(root, driver, refs, c)
            counts[c.app, bool(row["diff"])] += 1
            print(json.dumps(row, separators=(",", ":")), file=out, flush=True)
    print(len(cases), counts)


if __name__ == "__main__":
    main()
