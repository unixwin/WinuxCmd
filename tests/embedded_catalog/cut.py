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
snapshot = Path(sys.argv[2]).read_bytes()
messages = json.loads(snapshot)["messages"]
if src.read_bytes().count(snapshot) != 1:
    raise RuntimeError("expected exactly one raw catalog in the exe")
dev = sys.argv[3] == "dev"
print("single catalog", src, len(snapshot), "dev", dev)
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
            if line != b"cut: " + chinese:
                raise RuntimeError("Rust did not use embedded catalog")
            print("RUST_CATALOG PASS")
        elif line != b"cut: " + english:
            raise RuntimeError("bad English fallback")
        normal = run("cut", "-f", "2")
        print(lang, "Rust cut -f 2", normal.returncode, normal.stdout.hex())
        if normal.returncode or normal.stderr or normal.stdout != expected:
            raise RuntimeError("cut changed data")
        if (root / ".wpm").exists():
            raise RuntimeError("unexpected external files")

    external = root / ".wpm/i18n/zh-CN/catalog.json"
    external.parent.mkdir(parents=True)
    external.write_text(json.dumps({"messages": {
        "main.subtitle": "DEV-HELP",
        "command.cut.error.numbered_from_one_fields": "DEV-FIELDS",
    }}), encoding="utf-8")
    for explicit in (False, True):
        env["WINUX_LANG"] = "zh-CN"
        if explicit:
            env["WINUX_I18N_DEV_FILE"] = str(external)
        use_dev = explicit and dev
        title = b"DEV-HELP" if use_dev else messages["main.subtitle"].encode()
        error = b"DEV-FIELDS" if use_dev else chinese
        help_result = run()
        diagnostic = run("cut", "-f", "0")
        normal = run("cut", "-f", "2")
        print("explicit", explicit, help_result.stdout.splitlines()[0].decode(),
              diagnostic.stderr.splitlines()[0].decode())
        if (help_result.returncode != 1 or help_result.stderr or
                title not in help_result.stdout.splitlines()[0] or
                messages["common.usage"].encode() not in help_result.stdout.splitlines()[1] or
                diagnostic.returncode != 1 or diagnostic.stdout or
                diagnostic.stderr.splitlines()[0] != b"cut: " + error or
                normal.returncode or normal.stderr or normal.stdout != expected):
            raise RuntimeError("override or data mismatch")
    env["WINUX_LANG"] = "off"
    if run("cut", "-f", "0").stderr.splitlines()[0] != b"cut: " + english:
        raise RuntimeError("override leaked into off")
    print("PASS shared C++ and Rust catalog", src)
