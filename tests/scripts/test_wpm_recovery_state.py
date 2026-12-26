"""WPM supplies real receipts. Only this test writes a journal.

Set WPM_EXE to winuxcmd.exe and run from the repository root with
    python tests/scripts/test_wpm_recovery_state.py -v
Without WPM_EXE the test skips. On Linux use Wine with a Z drive mapping
and optionally set WINELOADER. Set WPM_ARCH to arm64 for an ARM64 binary.
The child exits with 73 after each snapshot. Recovery decisions are modeled
in a temporary root. This test does not implement rollback in WPM.
"""
import hashlib
import json
import os
from pathlib import Path
import platform
import subprocess
import sys
import tempfile
import unittest

PHASES = ("prepared", "replacing", "activating", "receipt_committed", "cleanup")


def persist(path, record):
    temp = path.with_suffix(".tmp")
    with temp.open("w", encoding="utf8") as stream:
        json.dump(record, stream)
        stream.flush()
        os.fsync(stream.fileno())
    os.replace(temp, path)


def decision(path, receipt, linked_digest):
    """Read-only decision for one package. Never remove files on ambiguous evidence."""
    try:
        data = path.read_bytes()
    except FileNotFoundError:
        return "legacy"
    try:
        entry = json.loads(data)
        if entry["schema"] != 1 or entry["phase"] not in PHASES:
            return "review"
        old, new, phase = entry["old"], entry["new"], entry["phase"]
        if (not isinstance(old, dict) or not isinstance(new, dict)
                or old.get("name") != "jq" or new.get("name") != "jq"
                or not old.get("sha256") or not new.get("sha256")
                or old == new):
            return "review"
        if receipt == old:
            if phase == "prepared" and linked_digest == old["sha256"]:
                return "discard_stage"
            if phase in ("replacing", "activating"):
                return "rollback"
        # A process can exit after receipt replacement and before the phase update.
        if (receipt == new and linked_digest == new["sha256"]
                and phase in ("activating", "receipt_committed", "cleanup")):
            return "resume_cleanup"
    except (KeyError, ValueError, TypeError):
        pass
    return "review"


def install(root, version):
    def windows(p):
        return str(p) if os.name == "nt" else "Z:" + str(p).replace("/", "\\")

    src = root / f"fixture-{version}.exe"
    src.write_bytes(f"inert version {version}\n".encode())
    digest = hashlib.sha256(src.read_bytes()).hexdigest()
    arch = os.environ.get("WPM_ARCH", platform.machine()).lower()
    key = "windows-arm64" if arch in ("arm64", "aarch64") else "windows-x64"
    artifact = {"type": "exe", "sha256": digest,
                "urls": ["file://" + windows(src).replace("\\", "/")],
                "files": [{"from": "jq.exe"}]}
    pkg = dict(name="jq", version=f"{version}.0.0", kind="external",
               commands=["jq"], artifacts={key: artifact})
    index = root / ".wpm/indexes/official.json"
    index.parent.mkdir(parents=True, exist_ok=True)
    index.write_text(json.dumps(dict(schema=1, name="fixture", version="1",
                                     packages=[pkg])), encoding="utf8")
    cmd = [os.environ["WPM_EXE"], "wpm", "install", "jq", "--root", windows(root),
           "--no-path", "--json"]
    if version == 2:
        cmd.append("--force")
    if os.name != "nt":
        cmd.insert(0, os.environ.get("WINELOADER", "wine"))
    result = subprocess.run(cmd, capture_output=True, timeout=120, check=True)
    receipt = json.loads((root / ".wpm/installed/jq.json").read_bytes())
    payload = root / "usr/bin/jq.exe"
    if (json.loads(result.stdout)["results"][0]["status"] != "installed"
            or not payload.samefile(root / "bin/jq.exe")
            or payload.read_bytes() != src.read_bytes()
            or receipt["version"] != pkg["version"] or receipt["sha256"] != digest):
        raise AssertionError("fixture installation did not match receipt")
    print(f"wpm install jq v{version} rc={result.returncode}, receipt and links OK")
    return receipt


class Recovery(unittest.TestCase):
    @unittest.skipUnless(os.environ.get("WPM_EXE"), "set WPM_EXE to winuxcmd.exe")
    def test_restart(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            path = root / "experiment.json"
            old, new = install(root, 1), install(root, 2)
            self.assertEqual(decision(path, new, new["sha256"]), "legacy")
            for phase in PHASES:
                child = subprocess.run([sys.executable, __file__, "stop", str(path),
                                        phase, json.dumps(old), json.dumps(new)], timeout=15)
                self.assertEqual(child.returncode, 73)
                self.assertEqual(json.loads(path.read_bytes())["phase"], phase)
                cases = {
                    "prepared": [(old, old["sha256"], "discard_stage")],
                    "replacing": [(old, None, "rollback")],
                    "activating": [(old, new["sha256"], "rollback"),
                                   (new, new["sha256"], "resume_cleanup")],
                    "receipt_committed": [(new, new["sha256"], "resume_cleanup"),
                                          (old, new["sha256"], "review"),
                                          (new, None, "review")],
                    "cleanup": [(new, new["sha256"], "resume_cleanup")],
                }
                for receipt, digest, expected in cases[phase]:
                    for _ in range(2):
                        self.assertEqual(decision(path, receipt, digest), expected)
                    print(phase, "child rc=73", expected)
            # Exit before rename leaves the previous complete record authoritative.
            path.with_suffix(".tmp").write_bytes(b"{")
            self.assertEqual(decision(path, new, new["sha256"]), "resume_cleanup")
            path.write_bytes(b"{")
            self.assertEqual(decision(path, new, new["sha256"]), "review")
            persist(path, {"schema": 2})
            self.assertEqual(decision(path, new, new["sha256"]), "review")


if __name__ == "__main__":
    if sys.argv[1:2] == ["stop"]:
        _, _, file, phase, before, after = sys.argv
        persist(Path(file), dict(schema=1, phase=phase, old=json.loads(before),
                                 new=json.loads(after)))
        os._exit(73)
    else:
        unittest.main()
