"""Refs unixwin/WinuxCmd #2243 and #2242. Python 3.8+.
py -3 tests/scripts/tr2243.py .\\winuxcmd.exe
python3 tests/scripts/tr2243.py --direct "$(command -v tr)"
Exit mask: 1 behavior, 2 quote-only mismatch, 4 launch/timeout.
"""
import argparse
import os
from pathlib import Path
import subprocess

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("exe", type=Path)
parser.add_argument("--direct", action="store_true", help="standalone tr only")
parser.add_argument("--boundary97", action="store_true",
                    help="also check trailing -- against GNU 9.7 (not verified on 9.4)")
opts = parser.parse_args()
cmd = [str(opts.exe.resolve())] + ([] if opts.direct else ["tr"])
valid = {"a b": b"bbb\n", "-s a": b"a\n", "-s a b": b"b\n",
         "-d a": b"\n", "-ds a b": b"\n", "-cd a": b"aaa",
         "-c a b": b"aaab", "-cs a b": b"aaab", "-cds a b": b"aaa",
         "-t a b": b"bbb\n"}
invalid = {prefix + "a b extra": "extra" for prefix in
           ("", "-s ", "-ds ", "-c ", "-t ", "-cds ", "-- ")}
invalid.update({"a b extra last": "extra", "-d a b": "b", "-d a b extra": "b",
                "-cd a b extra": "b", "-- a b -x": "-x"})
if opts.boundary97:
    invalid["a b -- -x"] = "--"


def diagnostic(args, operand, utf8):
    quoted = f"‘{operand}’" if utf8 else f"'{operand}'"
    msg = f"tr: extra operand {quoted}\n"
    if args == "-d a b":
        msg += "Only one string may be given when deleting without squeezing repeats.\n"
    return (msg + "Try 'tr --help' for more information.\n").encode()


status = exact = quotes = failed = 0
for locale in ("C", "POSIX", "C.UTF-8"):
    env = dict(os.environ, LANG=locale, LC_ALL=locale, LANGUAGE="C")
    env.pop("POSIXLY_CORRECT", None)
    env.pop("WINUX_LANG", None)
    utf8 = locale == "C.UTF-8"
    for args in [*invalid, *valid]:
        expected = ((1, b"", diagnostic(args, invalid[args], utf8)) if args in invalid
                    else (0, valid[args], b""))
        try:
            # GNU includes argv[0] in the help line.
            argv = ["tr"] if opts.direct and os.name == "posix" else cmd
            result = subprocess.run(argv + args.split(), executable=cmd[0], input=b"aaa\n", env=env,
                                    capture_output=True, timeout=10)
        except (OSError, subprocess.TimeoutExpired) as error:
            print(locale, args, error)
            raise SystemExit(status | 4)
        got = result.returncode, result.stdout, result.stderr
        if got == expected:
            exact += 1
            continue
        if args in invalid and got == (1, b"", diagnostic(args, invalid[args], not utf8)):
            status |= 2
            quotes += 1
            reason = "QUOTE #2242"
        else:
            status |= 1
            failed += 1
            reason = "FAIL"
        print(reason, locale, args, "got", got, "expected", expected)
print(cmd, "exact", exact, "quote_only", quotes, "other_failures", failed)
raise SystemExit(status)
