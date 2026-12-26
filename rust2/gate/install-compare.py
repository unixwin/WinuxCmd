"""Python 3: python install-compare.py PATH_TO_WINUXCMD_OR_DRIVER_EXE
GNU reference: python3 install-compare.py --gnu PATH_TO_GNU_INSTALL
"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("exe", type=Path)
parser.add_argument("--gnu", action="store_true")
opts = parser.parse_args()
cmd = [str(opts.exe.resolve(strict=True))]
if not opts.gnu:
    cmd.append("install")
cmd += ["-C", "-v", "-m", "644", "s.txt", "d.txt"]
env = dict(os.environ, LC_ALL="C")
env.pop("WINUX_LANG", None)
failed = False
with tempfile.TemporaryDirectory(prefix="install1987-") as td:
    src, dst = (Path(td) / name for name in ("s.txt", "d.txt"))
    dst.write_bytes(b"same")
    dst.chmod(0o644)
    os.utime(dst, (946684800, 946684800))
    before = dst.stat()
    for label, payload, expected in [
        ("equal", b"same", b""),
        ("changed-same-length", b"diff", b"removed 'd.txt'\n's.txt' -> 'd.txt'\n"),
    ]:
        src.write_bytes(payload)
        result = subprocess.run(cmd, cwd=td, env=env, capture_output=True,
                                stdin=subprocess.DEVNULL, timeout=20)
        ok = (result.returncode == 0 and not result.stderr
              and result.stdout.replace(b"\r\n", b"\n") == expected
              and dst.is_file() and dst.read_bytes() == payload)
        if label == "equal" and dst.is_file():
            after = dst.stat()
            ok = ok and os.path.samestat(before, after) and before.st_mtime_ns == after.st_mtime_ns
        print(label, "PASS" if ok else "FAIL", "rc", result.returncode,
              "stdout", repr(result.stdout), "stderr", repr(result.stderr))
        failed |= not ok
        if not ok:
            break
raise SystemExit(int(failed))
