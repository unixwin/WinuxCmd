"""Refs #1959. Run python cpio_reset_access.py winuxcmd.exe cpio
or python cpio_reset_access.py cpio. Exit 77 means access-time
updates were not observable in the control. No system policy is changed.
"""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

DATA = b"cpio reset access time test\n"
TIMES = (1000000000, 1100000000)


def exercise(command, mode, reset):
    with tempfile.TemporaryDirectory(prefix="cpio-atime-") as temp:
        root = Path(temp)
        src = root / "member.txt"
        src.write_bytes(DATA)
        (root / "out").mkdir()
        os.utime(src, TIMES)
        before = src.stat()
        flags = [mode] + (["-a"] if reset else [])
        flags += ["-H", "newc"] if mode == "-o" else ["out"]
        p = subprocess.run(command + flags, cwd=root, input=b"member.txt\n",
                           capture_output=True, timeout=45)
        after = src.stat()
        print(" ".join(flags), "rc", p.returncode, "atime",
              before.st_atime_ns, after.st_atime_ns, "mtime",
              before.st_mtime_ns, after.st_mtime_ns, "stderr", repr(p.stderr))
        if p.returncode:
            raise ValueError("command failed")
        if mode == "-p":
            actual = (root / "out" / src.name).read_bytes()
        else:
            buf = p.stdout
            if buf[:6] != b"070701":
                raise ValueError("expected newc")
            size = int(buf[54:62], 16)
            end = 110 + int(buf[94:102], 16)
            if buf[110:end] != b"member.txt\0":
                raise ValueError("wrong member name")
            start = (end + 3) & ~3
            actual = buf[start:start + size]
        if actual != DATA or before.st_mtime_ns != after.st_mtime_ns:
            raise ValueError("payload or source mtime changed")
        return before.st_atime_ns != after.st_atime_ns


def main(command):
    if not command:
        sys.exit(__doc__)
    command[0] = str(Path(shutil.which(command[0]) or command[0]).resolve(strict=True))
    command[1:] = [str(Path(arg).resolve()) if arg.lower().endswith(".exe") and Path(arg).is_file() else arg
                   for arg in command[1:]]
    print("command", command)
    outcomes = []
    for mode in ("-o", "-p"):
        try:
            control = exercise(command, mode, False)
            changed = exercise(command, mode, True)
            result = "FAIL" if changed else ("PASS" if control else "SKIP")
        except (ValueError, OSError, subprocess.TimeoutExpired) as exc:
            print(exc)
            result = "FAIL"
        print(mode, result)
        outcomes.append(result)
    return 1 if "FAIL" in outcomes else (77 if "SKIP" in outcomes else 0)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
