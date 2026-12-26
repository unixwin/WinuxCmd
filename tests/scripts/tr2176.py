"""Python 3.9+. Run from repo root: py -3 tests/scripts/tr2176.py ./winuxcmd.exe
Only uses local pipes. No shell, admin rights, GNU tools or network required.
"""
import argparse
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import threading
import time


def check(exe, timeout):
    cmd = [str(Path(exe).resolve(strict=True)), "tr"]
    cases = [
        (["y", "n"], b"y\n" * 8192 + bytes(range(256)),
         b"n\n" * 8192 + bytes(range(256)).replace(b"y", b"n")),
        (["-ds", "b", "a"], b"a" * 8191 + b"baaa\x00\xff\r\n", b"a\x00\xff\r\n"),
    ]
    for args, data, expected in cases:
        r = sp.run(cmd + args, input=data, capture_output=True, timeout=timeout)
        if r.returncode or r.stdout != expected or r.stderr:
            raise ValueError(f"{args} rc={r.returncode} bytes={len(r.stdout)} stderr={r.stderr[:200]!r}")
        print("finite", args, "rc=0 exact bytes", len(expected))

    with tempfile.TemporaryFile() as err, sp.Popen(
        cmd + ["y", "n"], stdin=sp.PIPE, stdout=sp.PIPE, stderr=err, bufsize=0
    ) as p:
        # Bound the producer to 1 MiB. Keep stdin open even when the budget
        # runs out, so EOF-buffered implementations cannot accidentally pass.
        def feed():
            block = b"y\n" * 4096
            try:
                for _ in range(128):
                    view = memoryview(block)
                    while view:
                        count = p.stdin.write(view)
                        if not count:
                            return
                        view = view[count:]
            except BrokenPipeError:
                pass
            except OSError as e:
                if getattr(e, "winerror", None) not in (109, 232):
                    errors.append(e)

        errors = []
        first = []
        writer = threading.Thread(target=feed, daemon=True)
        reader = threading.Thread(target=lambda: first.append(p.stdout.readline(3)), daemon=True)
        start = time.monotonic()
        try:
            reader.start()
            writer.start()
            reader.join(timeout)
            if reader.is_alive():
                raise TimeoutError("no first line before EOF")
            if first != [b"n\n"] or p.poll() is not None:
                raise ValueError(f"unexpected first line or early exit {first!r} rc={p.poll()}")
            print(f"first n LF before EOF in {time.monotonic()-start:.3f}s")
            p.stdout.close()
            closed = time.monotonic()
            rc = p.wait(timeout=timeout)
            err.seek(0)
            diag = err.read(200)
            print(f"after downstream close rc={rc} in {time.monotonic()-closed:.3f}s stderr={diag!r}")
            if rc != 141 or diag:
                raise ValueError("unexpected broken pipe result")
        finally:
            if p.poll() is None:
                p.kill()
            p.wait()
            writer.join(timeout)
            reader.join(timeout)
        if errors or writer.is_alive():
            raise RuntimeError(f"producer did not finish cleanly {errors!r}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("exe")
    parser.add_argument("--timeout", type=float, default=5)
    args = parser.parse_args()
    try:
        check(args.exe, args.timeout)
    except (OSError, ValueError, RuntimeError, sp.TimeoutExpired) as exc:
        sys.exit(f"FAIL {exc}")
    print("PASS", args.exe)
