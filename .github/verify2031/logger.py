"""Check help only. No logger messages or destinations."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

source, snapshot, variant = sys.argv[1:]
messages = json.loads(Path(snapshot).read_bytes())["messages"]
new = "command.logger.option.octet-count"
old = new + "ing"
assert old in messages and new not in messages
english = "use RFC 6587 octet counting for TCP"
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    exe = root / "usr/bin/winuxcmd.exe"
    exe.parent.mkdir(parents=True)
    shutil.copyfile(source, exe)
    external = root / ".wpm/i18n/zh-CN/catalog.json"

    def check(lang, expected, explicit=False):
        env = dict(os.environ, WINUX_LANG=lang, LANG="C", LC_ALL="", LC_MESSAGES="")
        env.pop("WINUX_I18N_DEV_FILE", None)
        if explicit:
            env["WINUX_I18N_DEV_FILE"] = str(external)
        p = subprocess.run([str(exe), "logger", "--help"], cwd=root, env=env,
                           input=b"", capture_output=True, timeout=15)
        text = " ".join(p.stdout.decode("utf-8").split())
        print(variant, lang, "explicit", explicit, "logger --help", p.returncode,
              text[text.rfind("--octet-count"):][:95])
        if (p.returncode or p.stderr or "--octet-counting" in text or
                "--octet-count " + expected not in text):
            raise RuntimeError((expected, text, p.stderr))

    embedded = variant != "control"
    check("off", english)
    check("zh-CN", messages[old] if embedded else english)
    external.parent.mkdir(parents=True)
    external.write_text(json.dumps({"messages": {old: "OLD-ONLY"}}))
    check("zh-CN", messages[old] if embedded else "OLD-ONLY")
    external.write_text(json.dumps({"messages": {old: "OLD-ONLY", new: "NEW-WINS"}}))
    check("zh-CN", messages[old] if variant == "embedded" else "NEW-WINS", True)
    print("PASS logger", variant)
