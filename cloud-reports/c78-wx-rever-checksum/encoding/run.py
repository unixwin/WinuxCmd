"""Run the report corpus on Linux. No shell, text conversion or output normalization."""

import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
from tempfile import TemporaryDirectory

from corpus import GNU, EXTRA, battery

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
ENV = {"LC_ALL": "C", "TZ": "UTC", "PATH": "/usr/bin:/bin"}


def build(directory):
    rustc = shutil.which("rustc") or str(Path.home() / ".cargo/bin/rustc")
    core = directory / "libwinux_core.rlib"
    host = directory / "wx"
    env = dict(os.environ, WINUXCMD_PRODUCT_VERSION=(ROOT / "PROJECT_VERSION").read_text().strip())
    subprocess.run([rustc, "--edition", "2021", "--crate-name", "winux_core", "--crate-type",
                    "rlib", ROOT / "rust2/crates/winux-core/src/lib.rs", "-o", core],
                   env=env, check=True)
    subprocess.run([rustc, "--edition", "2021", HERE / "host.rs", "--extern",
                    f"winux_core={core}", "-o", host], check=True)
    return host


def snapshot(directory):
    tree = {}
    for f in sorted(directory.rglob("*")):
        mode = stat.S_IMODE(f.stat().st_mode)
        name = str(f.relative_to(directory))
        if f.is_dir():
            tree[name] = (mode, None)
        else:
            # For restrictive masks, sample mode first, then read the closed file.
            if not mode & stat.S_IRUSR:
                f.chmod(mode | stat.S_IRUSR)
            tree[name] = (mode, f.read_bytes())
    return tree


def execute(case, executable, product=False):
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name, data in case.files.items():
            f = root / name
            f.parent.mkdir(parents=True, exist_ok=True)
            f.write_bytes(data)
            f.chmod(case.modes.get(name, 0o644))
        before = snapshot(root)
        argv = [case.app, *case.args]
        if product:
            argv.insert(0, str(executable))
        p = subprocess.run(argv, executable=executable, cwd=root, input=case.stdin,
                           env=ENV, capture_output=True, umask=case.mask, timeout=15)
        if p.returncode < 0 or p.returncode in (125, 126, 127):
            raise RuntimeError((case.id, argv, p.returncode, p.stderr))
        after = snapshot(root)
        delta = {s: after.get(s) for s in sorted(before.keys() | after.keys())
                 if before.get(s) != after.get(s)}
        return dict(status=p.returncode, stdout=p.stdout, stderr=p.stderr, files=delta)


def compare(case, host, extra, old, pinned):
    ref = (Path("/usr/bin") if case.app in GNU else extra) / case.app

    def trial():
        pair = {"ref": execute(case, ref), "wx": execute(case, host, True)}
        if pair["ref"] != pair["wx"]:
            if case.app in GNU:
                pair["old"] = execute(case, old / case.app)
            if case.app in GNU or case.app == "hexdump":
                pair["pinned"] = execute(case, pinned / case.app)
        return pair

    observed = trial()
    if observed != trial():
        raise RuntimeError("unstable result " + case.id)
    diff = [k for k, v in observed["ref"].items() if v != observed["wx"][k]]
    return diff, observed


def compact(result, full=False):
    def encode(data):
        if full or len(data) <= 32:
            return data.hex()
        return {"bytes": len(data), "sha256": hashlib.sha256(data).hexdigest()}

    files = {}
    for name, value in result["files"].items():
        if value is None:
            files[name] = None
        else:
            mode, data = value
            files[name] = [f"{mode:04o}", None if data is None else encode(data)]
    return [result["status"], encode(result["stdout"]), encode(result["stderr"]), files]


def versions(extra, old, pinned):
    for directory, commands in ((Path("/usr/bin"), GNU), (old, GNU), (extra, EXTRA),
                                (pinned, GNU + ("hexdump",))):
        for app in commands:
            exe = directory / app
            proc = subprocess.run([exe, "-v" if app == "xxd" else "--version"], env=ENV,
                                  capture_output=True, check=True)
            print(exe, (proc.stdout + proc.stderr).splitlines()[0].decode(), file=sys.stderr)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refs", type=Path, required=True, help="root populated by refs.sh")
    parser.add_argument("--only", action="append", help="limit replay to a case ID")
    args = parser.parse_args()
    paths = [args.refs.resolve() / d / "usr/bin" for d in ("oracle", "old", "pinned")]
    versions(*paths)
    cases = list(battery())
    assert len({c.id for c in cases}) == len(cases)
    assert len({(c.app, c.args, c.stdin, tuple(c.files.items()), c.mask, tuple(c.modes.items()))
                for c in cases}) == len(cases)
    if args.only and set(args.only) - {c.id for c in cases}:
        parser.error("unknown case ID")
    with TemporaryDirectory() as tmp:
        host = build(Path(tmp))
        for case in cases:
            if args.only and case.id not in args.only:
                continue
            diff, results = compare(case, host, *paths)
            row = dict(id=case.id, diff=diff, ref=compact(results["ref"], bool(diff)))
            if diff:
                row.update({k: compact(v, True) for k, v in results.items() if k != "ref"})
            print(json.dumps(row, separators=(",", ":")))


if __name__ == "__main__":
    main()
