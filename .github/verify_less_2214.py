"""Windows verification only. Use ordinary named files and the built dispatcher."""
import hashlib
import queue
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

from winpty import PtyProcess, Backend

exe = Path(sys.argv[1]).resolve(strict=True)
print(exe, hashlib.sha256(exe.read_bytes()).hexdigest())
bad = b"missing.txt: No such file or directory\n"
first = b"FIRST2214\n"
last = b"LAST2214\n"
with tempfile.TemporaryDirectory() as tmp:
    Path(tmp, "good.txt").write_bytes(first)
    Path(tmp, "last.txt").write_bytes(last)
    for args, out, err, rc in [
        (["good.txt", "missing.txt", "last.txt"], first + bad + last, b"", 0),
        (["missing.txt", "good.txt"], first, bad, 0),
        (["missing.txt"], b"", bad, 1),
    ]:
        p = subprocess.run([str(exe), "less", *args], cwd=tmp, capture_output=True, timeout=15)
        print(args, "stdout", repr(p.stdout), "stderr", repr(p.stderr), "rc", p.returncode)
        assert (p.stdout, p.stderr, p.returncode) == (out, err, rc)
    print("PASS redirected")
    args = [str(exe), "less", "good.txt", "missing.txt", "last.txt"]
    p = PtyProcess.spawn(args, cwd=tmp, dimensions=(24, 100), backend=Backend.ConPTY)
    chunks = queue.Queue()

    def reader():
        try:
            while True:
                data = p.read(4096)
                if not data:
                    break
                chunks.put(data)
        except (EOFError, OSError):
            pass
        finally:
            chunks.put(None)

    threading.Thread(target=reader, daemon=True).start()

    def receive(until):
        end = time.monotonic() + 15
        text = ""
        while not until(text):
            chunk = chunks.get(timeout=max(0.01, end - time.monotonic()))
            if chunk is None:
                raise RuntimeError("early ConPTY EOF")
            print("ConPTY", repr(chunk))
            text += chunk
        return text

    try:
        page = receive(lambda s: "FIRST2214" in s and "missing.txt" in s)
        assert "No such file" not in page and "LAST2214" not in page
        print("PASS first page before navigation")
        p.write(":n\r")
        second = receive(lambda s: "No such file or directory" in s and "LAST2214" in s)
        assert second.index("No such file") < second.index("LAST2214")
        print("PASS diagnostic on navigation")
        p.write("q")
        end = time.monotonic() + 10
        while p.isalive() and time.monotonic() < end:
            time.sleep(.1)
        assert not p.isalive()
        print("ConPTY exit", p.exitstatus)
        assert p.exitstatus == 0
    finally:
        if p.isalive():
            p.terminate(force=True)
