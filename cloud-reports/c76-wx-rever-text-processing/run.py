"""Run each side directly with isolated fixtures. No shell or text decoding."""
import argparse
import json
import os
import stat
import subprocess
import tempfile
from collections import Counter
from pathlib import Path

from cases import probes
from harness import GNU, UTIL


def render(obj):
    return json.dumps(obj, separators=(",", ":"), sort_keys=True)


def tree(root):
    result = {}
    for path in sorted(root.rglob("*")):
        rel = path.relative_to(root).as_posix()
        mode = path.lstat().st_mode
        row = {"mode": f"{stat.S_IMODE(mode):04o}"}
        if stat.S_ISLNK(mode):
            row["link"] = os.readlink(path)
        elif stat.S_ISREG(mode):
            if not mode & stat.S_IRUSR:
                # Inspect mode 0000 files without changing child-visible permissions.
                path.chmod(stat.S_IMODE(mode) | stat.S_IRUSR)
                try:
                    row["hex"] = path.read_bytes().hex()
                finally:
                    path.chmod(stat.S_IMODE(mode))
            else:
                row["hex"] = path.read_bytes().hex()
        else:
            assert stat.S_ISDIR(mode)
            row["dir"] = True
        result[rel] = row
    return result


def run(cmd, p, scratch):
    with tempfile.TemporaryDirectory(dir=scratch) as wd:
        root = Path(wd)
        for d in p["dirs"]:
            (root / d).mkdir(parents=True, exist_ok=True)
        for name, data in p["files"].items():
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(bytes.fromhex(data))
            path.chmod(int(p["modes"].get(name, "0644"), 8))
            os.utime(path, (946684800, 946684800))
        for name, target in p["links"].items():
            (root / name).symlink_to(target)
        before = tree(root)
        child = subprocess.run([cmd[0].name, *cmd[1:]], executable=cmd[0],
                               input=bytes.fromhex(p["stdin"]), capture_output=True,
                               cwd=root, timeout=5, umask=int(p["umask"], 8),
                               env={"LC_ALL": p["locale"], "TZ": "UTC0", "COLUMNS": "80",
                                    "TMPDIR": p["tmpdir"], "PATH": "/usr/bin:/bin"})
        after = tree(root)
        delta = {k: after.get(k) for k in set(before) | set(after)
                 if before.get(k) != after.get(k)}
        return dict(stdout=child.stdout.hex(), stderr=child.stderr.hex(),
                    status=child.returncode, changes=delta)


def compare(a, b):
    return [k for k in ("stdout", "stderr", "status", "changes") if a[k] != b[k]]


def measure(p, work):
    app, *args = p["argv"]
    oracle = work / "bsd/usr/bin" if app in ("col", "column") else Path("/usr/bin")
    result = {"probe": p}
    commands = {"ref": [oracle / app, *args], "wx": [work / "host/text_driver", app, *args]}
    if app in GNU:
        commands["gnu91"] = [work / "gnu91/usr/bin" / app, *args]
    for key, cmd in commands.items():
        result[key] = run(cmd, p, work)
    result["diff"] = compare(result["ref"], result["wx"])
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("work", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("ids", nargs="*", help="optional exact probe IDs")
    args = parser.parse_args()
    if os.geteuid() == 0:
        parser.error("Run as a non-root user for permission probes")
    cases = list(probes())
    keys = [p["id"] for p in cases]
    assert len(keys) == len(set(keys)) == len({render({**p, "id": ""}) for p in cases})
    if set(args.ids) - set(keys):
        parser.error("unknown IDs")
    counts = Counter()
    with args.output.open("w") as out:
        for p in cases:
            if args.ids and p["id"] not in args.ids:
                continue
            row = measure(p, args.work.resolve())
            counts["different" if row["diff"] else "matched"] += 1
            print(render(row), file=out)
    print(counts)


if __name__ == "__main__":
    main()
