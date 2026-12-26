"""Run with python check_stty.py PATH/TO/stty.exe or PATH/TO/winuxcmd.exe stty."""
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

CASES = {"sub": "sub", "my dir": "'my dir'", "a'b": '"a\'b"',
         "a^b": "'a^b'", "a]b": "a]b", "a#b": "a#b", "#ab": "'#ab'"}


def main():
    if len(sys.argv) < 2 or sys.argv[2:] not in ([], ["stty"]):
        sys.exit(__doc__)
    exe = Path(sys.argv[1]).resolve(strict=True)
    if exe.suffix.lower() in (".bat", ".cmd"):
        sys.exit("Use a native executable.")
    cmd = [str(exe), *sys.argv[2:]]
    print("Testing", cmd)
    failures = total = 0
    with TemporaryDirectory() as tmp:
        for name, quoted in CASES.items():
            (Path(tmp) / name).mkdir()
            expected = (1, b"", f"stty: {quoted}: Inappropriate ioctl for device\n".encode())
            for args in (["-F", name, "size"], ["--file=" + name, "-a"]):
                p = subprocess.run(cmd + args, cwd=tmp, stdin=subprocess.DEVNULL,
                                   env=dict(os.environ, LC_ALL="C", LANGUAGE="C"),
                                   capture_output=True, timeout=10)
                actual = (p.returncode, p.stdout, p.stderr.replace(b"\r\n", b"\n"))
                total += 1
                print(args, actual)
                if actual != expected:
                    failures += 1
                    print("FAIL expected", expected)
    print(f"{total - failures}/{total} passed")
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
