"""Refs #1977. Python 3.8+. Run: py -3 split_rr_1977.py winuxcmd.exe
Use --standalone with a split binary. Exit 0 pass, 1 mismatch, 2 launch/IO failure.
"""
import argparse
from pathlib import Path
import subprocess
import tempfile
import time


def snapshot(root):
    return {p.name: p.read_bytes() for p in sorted(root.iterdir()) if p.is_file()}


def check(cmd, root, timeout):
    expected = {}
    ok = True
    with subprocess.Popen(cmd, cwd=root, stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE) as proc:
        try:
            for wave, payload in enumerate((b"A\nB\n", b"C\nD\n"), 1):
                proc.stdin.write(payload)
                proc.stdin.flush()
                for name, line in zip(("xaa", "xab"), payload.splitlines(True)):
                    expected[name] = expected.get(name, b"") + line
                deadline = time.monotonic() + timeout
                while True:
                    try:
                        actual = snapshot(root)
                    except PermissionError as exc:
                        actual = str(exc)
                    live = proc.poll() is None
                    if actual == expected or not live or time.monotonic() >= deadline:
                        break
                    time.sleep(0.02)
                print("before EOF", wave, "alive", live, "got", actual, "want", expected)
                ok = ok and live and actual == expected
                if not live:
                    break
            out, err = proc.communicate(timeout=timeout)
            final = snapshot(root)
            print("after EOF", final, "rc", proc.returncode, "stdout", out, "stderr", err)
            return int(not (ok and proc.returncode == 0 and not out and not err and final == expected))
        finally:
            if proc.poll() is None:
                proc.kill()
                proc.wait()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("--standalone", action="store_true")
    parser.add_argument("--timeout", type=float, default=3.0)
    args = parser.parse_args()
    if not 0 < args.timeout <= 60:
        parser.error("timeout must be in (0, 60]")
    cmd = [str(args.exe.resolve())] + ([] if args.standalone else ["split"])
    cmd += ["-u", "-n", "r/2"]
    print("argv", cmd)
    try:
        with tempfile.TemporaryDirectory(prefix="split1977-") as tmp:
            return check(cmd, Path(tmp), args.timeout)
    except (OSError, subprocess.TimeoutExpired) as exc:
        print(exc)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
