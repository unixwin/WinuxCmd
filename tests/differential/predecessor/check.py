"""Run a sibling probe suite on Linux with a Windows driver under Wine.

Put the upstream tools first on PATH. Example from the repository root:
python tests/differential/predecessor/check.py archive wine64 /abs/winuxcmd-driver.exe
Use a launcher accepting the applet name as its first argument. For C++ file
use a wrapper dispatching to file.exe. Use absolute paths for the launcher.
Requires C, C.UTF-8, en_US.UTF-8 and zh_CN.UTF-8 for the locale suites.
"""
import base64
import json
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory


def compare_side(case, launcher):
    env = dict(os.environ, LC_ALL=case.get("locale", "C"), TERM="xterm")
    env.pop("SHELL", None)
    with TemporaryDirectory() as folder:
        for name, value in case.get("files", {}).items():
            (Path(folder) / name).write_bytes(base64.b64decode(value))
        if "setup" in case:
            subprocess.run(launcher + case["setup"], cwd=folder, env=env,
                           stdin=subprocess.DEVNULL, capture_output=True, check=True, timeout=20)
        closed = case.get("closed", False)
        with (Path(folder) / "redirect").open("w+b") as sink:
            if case.get("redirect"):
                sink.write(b"abcdef")
                sink.seek(0)
            result = subprocess.run(
                launcher + case["argv"], cwd=folder, env=env, timeout=20,
                input=None if closed else base64.b64decode(case.get("stdin", "")),
                preexec_fn=(lambda: os.close(0)) if closed else None,
                stdout=sink if case.get("redirect") else subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
        effects = [(Path(folder) / name).read_bytes() for name in case.get("check", [])]
        if "stat" in case:
            mode = subprocess.run(launcher + ["stat", "-c", "%a", case["stat"]],
                                  cwd=folder, env=env, capture_output=True, check=True, timeout=20)
            effects.append(mode.stdout.strip())
        return [result.returncode, result.stdout, result.stderr, *effects]


if __name__ == "__main__":
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    suite = Path(__file__).with_name(sys.argv[1] + ".json")
    failures = 0
    for probe in json.loads(suite.read_text(encoding="utf-8")):
        actual = compare_side(probe, sys.argv[2:])
        expected = compare_side(probe, [])
        labels = ["exit", "stdout", "stderr", *probe.get("check", [])]
        if "stat" in probe:
            labels.append("mode")
        differences = [name for name, x, y in zip(labels, actual, expected) if x != y]
        failures += bool(differences)
        print(differences or "PASS", probe["argv"], probe.get("locale", "C"))
    sys.exit(bool(failures))
