"""Refs #1956. Python 3.8+. Run: py -3 tests/check1956.py winuxcmd.exe
Exit 0 all match, 1 mismatch, 2 launch/timeout error. No shell or installation.
"""
import argparse
import os
from pathlib import Path
import subprocess
import sys

SHELL = (b"getopt: unknown shell after -s or --shell argument\n"
         b"Try 'getopt --help' for more information.\n")
ALPHA = b"getopt: option '--alpha' doesn't allow an argument\n"
CASES = [
    ("go40", ["-T", "--help"], 4, b"", b""),
    ("go41", ["-T", "--version"], 4, b"", b""),
    ("go42", ["-s", "nonsense", "--help"], 2, b"", SHELL),
    ("go43", ["-o", "", "-l", "alpha", "--", "--alpha=x"], 1, b" --\n", ALPHA),
    ("go44", ["-o", "", "-l", "alpha,beta:", "--", "--alpha=x", "--beta=y"],
     1, b" --beta 'y' --\n", ALPHA),
    ("long-test", ["--test", "--help"], 4, b"", b""),
    ("bad-shell", ["-s", "bogus", "--help"], 2, b"", SHELL),
    ("valid", ["-o", "", "-l", "alpha", "--", "--alpha"], 0, b" --alpha --\n", b""),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--direct", action="store_true",
                        help="Standalone getopt reference or isolated handler only")
    args = parser.parse_args()
    exe = str(args.binary.resolve())
    prefix = ["getopt"] if args.direct else [exe, "getopt"]
    env = dict(os.environ, LC_ALL="C", WINUX_LANG="")
    for key in ("GETOPT_COMPATIBLE", "POSIXLY_CORRECT"):
        env.pop(key, None)
    print("reference/handler" if args.direct else "product", exe)
    failed = 0
    for label, argv, rc, out, err in CASES:
        try:
            p = subprocess.run(prefix + argv, executable=exe, env=env,
                               stdin=subprocess.DEVNULL, capture_output=True, timeout=10)
        except (OSError, subprocess.TimeoutExpired) as exc:
            print(label, exc, file=sys.stderr)
            return 2
        actual = (p.returncode, p.stdout.replace(b"\r\n", b"\n"),
                  p.stderr.replace(b"\r\n", b"\n"))
        expected = (rc, out, err)
        print(label, repr(argv), actual)
        if actual != expected:
            failed += 1
            print("FAIL expected", expected)
    print(f"{len(CASES)-failed}/{len(CASES)} passed")
    return int(bool(failed))


if __name__ == "__main__":
    sys.exit(main())
