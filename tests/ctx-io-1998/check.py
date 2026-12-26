"""Run finite #1998 cases against the product and optionally its Rust driver."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

p = argparse.ArgumentParser()
p.add_argument("exe", type=Path)
p.add_argument("--driver", type=Path)
p.add_argument("--wine", type=Path)
a = p.parse_args()
prefix = [str(a.wine.resolve(strict=True))] if a.wine else []
routes = {"exe": prefix + [str(a.exe.resolve(strict=True))]}
if a.driver:
    driver = prefix + [str(a.driver.resolve(strict=True))]
    routes.update(rust=driver, abi=driver + ["--abi"],
                  stream=driver + ["--abi-stream", "--feed-chunk", "1"])
data = bytes(range(256)) * 40 + b"end"
key = "WINUX_1998_VALUE"
cases = [
    (["cat"], data, data, 0, "A"),
    (["cat", "sample file.txt"], b"", b"relative\n", 0, "A"),
    (["tr", "a-z", "A-Z"], b"abc Z\n" * 4096, b"ABC Z\n" * 4096, 0, "A"),
    (["printenv", key], b"", b"first value\n", 0, "first value"),
    (["printenv", key], b"", b"second\n", 0, "second"),
    (["false"], b"", b"", 1, "A"),
]
failed = 0
for route, cmd in routes.items():
    with tempfile.TemporaryDirectory() as cwd:
        Path(cwd, "sample file.txt").write_bytes(b"relative\n")
        for args, stdin, expected, code, value in cases:
            try:
                r = subprocess.run(cmd + args, cwd=cwd, env=dict(os.environ, **{key: value}),
                                   input=stdin, capture_output=True, timeout=45)
            except subprocess.TimeoutExpired:
                print(route, args, "TIMEOUT", flush=True)
                failed += 1
                continue
            ok = (r.returncode, r.stdout, r.stderr) == (code, expected, b"")
            failed += int(not ok)
            print(route, args, value, "exit", r.returncode, "bytes", len(r.stdout),
                  "stderr", len(r.stderr), "PASS" if ok else "FAIL", flush=True)
            if not ok:
                print(repr(r.stdout[:64]), repr(r.stderr[:160]))
print("cases", len(routes)*len(cases), "failed", failed)
raise SystemExit(int(bool(failed)))
