"""Check both i18n baseline CLIs against a disposable local catalog."""
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest


class LegacyBaselineCli(unittest.TestCase):
    def test_refresh_keeps_old_legacy_and_reports_new_drift(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            scripts = Path(__file__).resolve().parents[2] / "scripts"
            (root / "scripts").mkdir()
            for name in ("check_i18n_drift", "i18n_batch", "i18n_rust"):
                shutil.copyfile(scripts / (name + ".py"), root / "scripts" / (name + ".py"))
            source = root / "tree/commands"
            source.mkdir(parents=True)
            (source / "sample.cpp").write_text(
                'REGISTER_COMMAND(sample, "sample", "sample FILE", "Sample", '
                '"examples", "see also", "author", "license", OPTIONS) {}\n',
                encoding="utf-8")
            core = root / "tree/core"
            core.mkdir()
            (core / "cmd_meta.cppm").write_text(
                '"command." + std::string(name) + ".description"\n'
                '"command." + std::string(name) + ".option."\n', encoding="utf-8")

            def invoke(script, *args, expected=0):
                result = subprocess.run([sys.executable, "-B", script, *args],
                                        cwd=root, capture_output=True, text=True)
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
                return result.stdout

            catalog = root / "catalogs/zh-CN/catalog.json"
            catalog.parent.mkdir(parents=True)
            invoke("scripts/i18n_batch.py", "extract", "--source", source, "--output", catalog)
            data = json.loads(catalog.read_text(encoding="utf-8"))
            old, new = "legacy.000000000000000a", "legacy.000000000000000b"
            del data["messages"]["command.sample.synopsis"]
            data["messages"].update({old: "Old", new: "New"})
            catalog.write_text(json.dumps(data), encoding="utf-8")
            before = root / "before.json"
            before.write_text(json.dumps({"locales": {"zh-CN": {"extra": [old]}}}),
                              encoding="utf-8")
            after = root / "after.json"
            shutil.copyfile(before, after)
            args = ("scripts/check_i18n_drift.py", "--source", source, "--i18n-repo", root,
                    "--baseline", after, "--source-hashes", root / "hashes.json")
            invoke(*args, "--update-baseline")
            buckets = json.loads(after.read_text(encoding="utf-8"))["locales"]["zh-CN"]
            self.assertEqual(buckets, {"extra": [old], "missing": ["command.sample.synopsis"]})
            self.assertIn(new, invoke(*args, expected=1))
            growth = scripts / "check_i18n_baseline_growth.py"
            invoke(growth, before, after)
            invoke(*args, "--update-baseline", "--allow-legacy")
            self.assertIn(new, invoke(growth, before, after, expected=1))
