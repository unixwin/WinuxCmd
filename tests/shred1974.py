"""Refs #1974. Run with python shred1974.py PATH_TO_SHRED.EXE.
Only temporary regular files are used. Exit 2 means inconclusive.
"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile


def block_size(path):
    if os.name != "nt":
        return path.stat().st_blksize
    import ctypes as c
    from ctypes import wintypes as w
    kernel = c.WinDLL("kernel32", use_last_error=True)
    volume = c.create_unicode_buffer(32768)
    if not kernel.GetVolumePathNameW(str(path), volume, len(volume)):
        raise c.WinError(c.get_last_error())
    values = [w.DWORD() for _ in range(4)]
    if not kernel.GetDiskFreeSpaceW(volume.value, *(c.byref(v) for v in values)):
        raise c.WinError(c.get_last_error())
    return values[0].value * values[1].value


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("shred", type=Path)
    exe = parser.parse_args().shred.absolute()
    if not exe.is_file():
        parser.error("provide an existing shred executable")
    failed = False
    with tempfile.TemporaryDirectory(prefix="shred1974-") as tmp:
        path = Path(tmp).resolve() / "out.bin"
        path.write_bytes(b"abcdef")
        block = block_size(path)
        print(f"exe={exe} block={block}")
        if not 6 < block <= 4 * 1024 * 1024:
            return 2
        # Exercise two passes. The final zero pass makes all bytes checkable.
        for label, size, offset, extra, expected in [
            ("default", 6, 0, [], block),
            ("past-block", block + 1, 3, [], 2 * block),
            ("exact", 6, 3, ["-x"], 6),
            ("explicit", 6, 0, ["-s", "6"], 6),
        ]:
            path.write_bytes(b"A" * size)
            args = ["-n", "1", "-z", *extra, "-"]
            with path.open("r+b", buffering=0) as out:
                out.seek(offset)
                result = subprocess.run(
                    [str(exe), *args], cwd=tmp, stdin=subprocess.DEVNULL,
                    stdout=out, stderr=subprocess.PIPE, timeout=15,
                    env=dict(os.environ, LC_ALL="C"))
            actual = path.stat().st_size
            zero = actual == expected and path.read_bytes() == bytes(expected)
            ok = result.returncode == 0 and zero and not result.stderr
            failed |= not ok
            print("PASS" if ok else "FAIL", label, *args,
                  f"initial={size} offset={offset} rc={result.returncode}",
                  f"bytes={actual}/{expected} stderr={result.stderr[:300]!r}")
    if failed:
        return 1
    if block == 512:
        print("Inconclusive for fixed 512-byte rounding. Use a larger block volume.")
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
