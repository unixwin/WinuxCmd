r"""Windows Python 3.9+. Use an existing, writable, trusted UNC scratch folder.
Example: py -3 cp_unc_2236.py .\winuxcmd.exe \\server\share\scratch
No share creation, drive mapping, or changes to system settings.
"""
import argparse
import os
from pathlib import Path, PureWindowsPath
import subprocess
import tempfile

PREFIX = "\\\\?\\UNC\\"
DATA = bytes(range(256)) * 17


def extended(folder):
    path = PureWindowsPath(folder)
    if (not path.is_absolute() or not path.drive.startswith("\\\\")
            or path.drive.startswith(("\\\\?", "\\\\."))
            or ".." in path.parts):
        raise ValueError("Expected an ordinary absolute UNC folder without '..'")
    return PREFIX + str(path)[2:]


def operand(path):
    # Only the fixture uses extended paths. Give cp ordinary UNC arguments.
    return str(path).replace(PREFIX, "\\\\", 1)


def exercise(command, scratch, sep):
    with tempfile.TemporaryDirectory(prefix="cp 2236 ", dir=scratch) as tmp:
        root = Path(tmp)
        deep = root
        while len(operand(deep)) < 280:
            deep /= "segment-" + "a" * 40
            deep.mkdir()
        src = root / "input.bin"
        src.write_bytes(DATA)
        (deep / "seed.bin").write_bytes(DATA)
        (deep / "dir").mkdir()
        (deep / "sub").mkdir()
        cases = [
            ("control", src, operand(root / "control.bin"), root / "control.bin"),
            ("write", src, operand(deep / "out.bin"), deep / "out.bin"),
            ("read", deep / "seed.bin", operand(root / "read.bin"), root / "read.bin"),
            ("directory", src, operand(deep / "dir") + sep, deep / "dir" / src.name),
            ("parent", src, operand(deep / "sub" / ".." / "fold.bin"), deep / "fold.bin"),
        ]
        failures = []
        for label, source, dest, expected in cases:
            argv = [*command, operand(source), dest]
            print(label, repr(argv), flush=True)
            proc = subprocess.run(argv, timeout=45)
            ok = (proc.returncode == 0 and expected.is_file()
                  and expected.read_bytes() == DATA and source.read_bytes() == DATA)
            print(label, "exit", proc.returncode, "PASS" if ok else "FAIL", flush=True)
            if not ok:
                failures.append(label)
        if failures:
            raise RuntimeError("Failed copies: " + ", ".join(failures))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe", type=Path)
    parser.add_argument("scratch")
    args = parser.parse_args()
    if os.name != "nt":
        parser.error("Requires Windows and an existing writable UNC scratch folder")
    if args.exe.name.lower() != "winuxcmd.exe" or not args.exe.is_file():
        parser.error("Specify the path to winuxcmd.exe")
    try:
        folder = extended(args.scratch)
    except ValueError as exc:
        parser.error(str(exc))
    if len(operand(folder).encode("utf-8")) > 160:
        parser.error("Choose a shorter scratch path for the short control copy")
    if not Path(folder).is_dir():
        parser.error("Scratch folder unavailable")
    exercise([str(args.exe.absolute()), "cp"], folder, "\\")


if __name__ == "__main__":
    main()
