"""Run from the repository root with Python 3 on Windows.
py tests/unit/cygpath/check1954.py winuxcmd.exe --oracle cygpath.exe

Supply the built WinuxCmd executable and the Cygwin reference executable.
Windows and Cygwin verification is pending. Confirm that both preserve CR
before adopting the tracker expectation. Each target is checked separately.
Use --direct for standalone cygpath. Exit 1 indicates a #1954 expectation
failure. With --oracle, report any disagreement with the tracker separately.
"""
import argparse
from pathlib import Path
import subprocess
import tempfile

p = argparse.ArgumentParser(description=__doc__)
p.add_argument("exe", type=Path)
p.add_argument("--direct", action="store_true")
p.add_argument("--oracle", type=Path)
args = p.parse_args()
targets = [("product", [str(args.exe.resolve())] + ([] if args.direct else ["cygpath"]))]
if args.oracle:
    targets.append(("oracle", [str(args.oracle.resolve())]))
failed = 0
with tempfile.TemporaryDirectory() as tmp:
    for label, cmd in targets:
        for src in ["paths.txt", "-"]:
            # Compare against LF output from the same transport. Keep all bytes.
            for case, data in [("LF", b"Alpha\nBeta\nGamma"),
                               ("mixed", b"Alpha\r\nBeta\nGamma"),
                               ("terminal", b"Alpha\nBeta\nGamma\r\n")]:
                if src != "-":
                    Path(tmp, src).write_bytes(data)
                r = subprocess.run(cmd + ["-f", src], cwd=tmp, timeout=15,
                                   input=data if src == "-" else b"", capture_output=True)
                if case == "LF":
                    sep = b"\r\n" if r.stdout.startswith(b"Alpha\r\n") else b"\n"
                lines = [b"Alpha", b"Beta", b"Gamma"]
                if case != "LF":
                    lines[0 if case == "mixed" else 2] += b"\r"
                expected = sep.join(lines) + sep
                ok = r.returncode == 0 and not r.stderr and r.stdout == expected
                failed += int(not ok)
                print(label, src, case, "PASS" if ok else "TRACKER-DIFF",
                      r.returncode, repr(r.stdout), repr(r.stderr), "expected", repr(expected))
print("differences:", failed)
raise SystemExit(int(bool(failed)))
