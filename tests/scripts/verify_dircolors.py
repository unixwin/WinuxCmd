"""python verify_dircolors.py PATH/TO/winuxcmd.exe [--direct for standalone dircolors]"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("program", type=Path)
parser.add_argument("--direct", action="store_true")
args = parser.parse_args()
cmd = [str(args.program.resolve(strict=True))]
if not args.direct:
    cmd.append("dircolors")
env = dict(os.environ, LC_ALL="C", TERM="xterm", COLORTERM="", WINUX_LANG="en")
failures = 0
with tempfile.TemporaryDirectory() as cwd:
    root = Path(cwd)
    (root / "adir").mkdir()
    (root / "two words").mkdir()
    (root / "db").write_bytes(b"DIR 01;33\n")
    for operand, rc, out, err in [
        ("adir", 1, b"", b"dircolors: adir: read error: Is a directory\n"),
        ("two words", 1, b"", b"dircolors: 'two words': read error: Is a directory\n"),
        ("missing", 1, b"", b"dircolors: missing: No such file or directory\n"),
        ("db", 0, b"LS_COLORS='di=01;33:';\nexport LS_COLORS\n", b""),
    ]:
        p = subprocess.run([*(["dircolors"] if args.direct else cmd), "-b", operand],
                           executable=cmd[0], cwd=cwd, env=env, input=b"",
                           capture_output=True, timeout=10)
        actual = (p.returncode, p.stdout, p.stderr)
        passed = actual == (rc, out, err)
        print("PASS" if passed else "FAIL", repr(operand), actual)
        failures += int(not passed)
raise SystemExit(int(bool(failures)))
