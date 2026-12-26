"""Refs #2262. From repo root run py -3 rust2/gate/column_2262.py [path/to/winuxcmd.exe].
Use --direct path/to/column for util-linux 2.39.3 or a standalone applet.
Exit 0 for matching all cases, 1 for differences, 2 for execution errors.
"""
import argparse
import subprocess
import sys

CASES = [
    ("short-hidden", "-t -d -N A,B -c 30", b"x  abcdefgh\n"),
    ("long-visible", "-t -N LONGHEADERNAME,B -c 30",
     b"LONGHEADERNAME  B\nx               abcdefgh\n"),
    ("long-hidden", "-t -d -N LONGHEADERNAME,B -c 30",
     b"x               abcdefgh\n"),
    ("long-hidden-wrap", "-t -d -N LONGHEADERNAME,B -W 2 -c 12",
     b"x               abcdefgh\n"),
]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", nargs="?", default="build-vs/usr/bin/winuxcmd.exe")
    parser.add_argument("--direct", action="store_true")
    args = parser.parse_args()
    prefix = [args.exe] if args.direct else [args.exe, "column"]
    failures = 0
    for name, options, expected in CASES:
        cmd = prefix + options.split()
        try:
            run = subprocess.run(cmd, input=b"x abcdefgh\n", capture_output=True,
                                 timeout=10)
        except (OSError, subprocess.TimeoutExpired) as err:
            print(name, cmd, err, file=sys.stderr)
            return 2
        ok = (run.returncode == 0 and not run.stderr and
              run.stdout.replace(b"\r\n", b"\n") == expected)
        print("PASS" if ok else "FAIL", name, cmd, "rc", run.returncode,
              "stdout", repr(run.stdout), "stderr", repr(run.stderr))
        if not ok:
            failures += 1
            print("expected", repr(expected))
    print(f"{failures}/{len(CASES)} differences")
    return int(bool(failures))


if __name__ == "__main__":
    sys.exit(main())
