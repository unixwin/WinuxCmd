"""Verify the C++ and Rust routes separately with no installed catalog."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

src = Path(sys.argv[1])
messages = json.loads(Path(sys.argv[2]).read_bytes())["messages"]
english = b"fields are numbered from 1"
chinese = messages["command.cut.error.numbered_from_one_fields"].encode()
if chinese == english or not chinese:
    raise ValueError("Expected distinct pinned translation")
print("product sha256", hashlib.sha256(src.read_bytes()).hexdigest())
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    exe = root / "usr/bin/winuxcmd.exe"
    exe.parent.mkdir(parents=True)
    shutil.copyfile(src, exe)
    data = b"row1\tfields are numbered from 1\nrow2\t" + chinese + b"\n"
    expected = english + b"\n" + chinese + b"\n"
    for lang in ("zh-CN", "off", "en-US"):
        env = dict(os.environ, WINUX_LANG=lang, LANG="C", LC_ALL="", LC_MESSAGES="")
        env.pop("WINUX_I18N_DEV_FILE", None)

        def run(*args):
            return subprocess.run([str(exe), *args], cwd=root, env=env,
                                  input=data, capture_output=True, timeout=15)

        help_result = run()
        title = (messages["main.subtitle"].encode() if lang == "zh-CN"
                 else b"Windows Compatible Linux Command Set")
        print(lang, "C++", help_result.returncode, help_result.stdout.splitlines()[0].decode())
        if (help_result.returncode != 1 or help_result.stderr or
                title not in help_result.stdout.splitlines()[0] or
                b"wpm install winuxcmd-i18n-zh-cn" in help_result.stdout):
            raise RuntimeError("unexpected C++ help")
        diagnostic = run("cut", "-f", "0")
        line = diagnostic.stderr.splitlines()[0]
        print(lang, "Rust cut -f 0", diagnostic.returncode, line.decode())
        if (diagnostic.returncode != 1 or diagnostic.stdout or
                line not in (b"cut: " + english, b"cut: " + chinese)):
            raise RuntimeError("unexpected cut error")
        if lang == "zh-CN":
            print("RUST_CATALOG", "PASS" if line == b"cut: " + chinese else "GAP_ENGLISH")
        elif line != b"cut: " + english:
            raise RuntimeError("bad English fallback")
        normal = run("cut", "-f", "2")
        print(lang, "Rust cut -f 2", normal.returncode, normal.stdout.hex())
        if normal.returncode or normal.stderr or normal.stdout != expected:
            raise RuntimeError("cut changed data")
        if (root / ".wpm").exists():
            raise RuntimeError("unexpected external files")
