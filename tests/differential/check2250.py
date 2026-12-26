"""Windows: py -3 check2250.py build/winuxcmd.exe
Linux reference only: python3 check2250.py --gnu
Exit 0 all matched, 1 discrepancy, 2 configuration or execution error.
"""
import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile

def check(exe, operand, reason):
    with tempfile.TemporaryDirectory(prefix="mkdir 2250 ") as tmp:
        root = Path(tmp)
        file = root / "blockfile"
        file.write_bytes(b"f\n")
        (root / "parent").mkdir()
        args = [str(exe), "mkdir", operand] if exe else ["mkdir", operand]
        result = subprocess.run(args, cwd=root, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=15,
                                env=dict(os.environ, WINUX_LANG="en", LC_ALL="C", LANG="C"))
        rc = 1 if reason else 0
        expected = (f"mkdir: cannot create directory '{operand}': {reason}\n".encode()
                    if reason else b"")
        tree = sorted(p.relative_to(root).as_posix() for p in root.rglob("*"))
        want = ["blockfile", "parent"] + ([] if reason else [operand])
        good = (result.returncode == rc and not result.stdout
                and result.stderr.replace(b"\r\n", b"\n") == expected
                and tree == want and file.is_file() and file.read_bytes() == b"f\n"
                and (root / "parent").is_dir() and (reason or (root / operand).is_dir()))
        print("PASS" if good else "FAIL", args, "rc", result.returncode,
              "stdout", repr(result.stdout), "stderr", repr(result.stderr), "tree", tree)
        if not good:
            print("expected", rc, b"", expected, want)
        return bool(good)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    group = parser.add_mutually_exclusive_group(required=True)
    group.add_argument("exe", nargs="?", type=Path)
    group.add_argument("--gnu", action="store_true")
    opts = parser.parse_args()
    exe = None
    if opts.gnu:
        if os.name == "nt":
            parser.error("--gnu requires Linux")
        print("GNU reference only")
    else:
        exe = opts.exe.resolve()
        if os.name != "nt" or exe.name.lower() != "winuxcmd.exe" or not exe.is_file():
            parser.error("Provide an existing winuxcmd.exe on Windows")
        print("Windows", exe, "sha256", hashlib.sha256(exe.read_bytes()).hexdigest())
    cases = [("blockfile/sub2", "Not a directory"),
             ("blockfile/a/b", "Not a directory"),
             ("missing/sub2", "No such file or directory"),
             ("blockfile", "File exists"), ("parent", "File exists"),
             ("parent/sub2", None)]
    try:
        results = [check(exe, operand, reason) for operand, reason in cases]
    except (OSError, subprocess.TimeoutExpired) as err:
        parser.error(str(err))
    return int(not all(results))

if __name__ == "__main__":
    raise SystemExit(main())
