"""Finite tr test. Keep stdin open until the first output byte or timeout."""
import subprocess, threading, sys
from pathlib import Path
cmd = [str(Path(x).resolve(strict=True)) for x in sys.argv[1:]]
payload = b"abc " * 32768
seen = threading.Event()
release = threading.Event()
out = bytearray()
err = bytearray()

def receive():
    first = p.stdout.read(1)
    if first:
        seen.set()
    out.extend(first + p.stdout.read())

def send():
    try:
        p.stdin.write(payload)
        p.stdin.flush()
        release.wait(30)
    finally:
        p.stdin.close()

with subprocess.Popen(cmd + ["tr", "a-z", "A-Z"], stdin=subprocess.PIPE,
                      stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
    workers = [threading.Thread(target=f) for f in
               (receive, send, lambda: err.extend(p.stderr.read()))]
    for worker in workers:
        worker.start()
    early = seen.wait(15)
    release.set()
    try:
        p.wait(timeout=15)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait()
        raise
    for worker in workers:
        worker.join()
    exact = out == payload.upper()
    print("before_eof", early, "exit", p.returncode, "bytes", len(out),
          "exact", exact, "stderr", len(err))
    sys.exit(int(not (early and exact and not err and p.returncode == 0)))
