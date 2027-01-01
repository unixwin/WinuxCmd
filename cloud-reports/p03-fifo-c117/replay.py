"""Reproduce the local FIFO evidence on Linux. See README.md for scope."""

import argparse
import json
import os
from pathlib import Path
import shlex
import shutil
import stat
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
REVS = {
    "main": "5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f",
    "c61": "55170b6fad389430d19a4655172b2b6b5d789645",
    "c70": "674fe1f5060eafbdf17faf81207953bde4ac9080",
    "c117": "0dbf54eb16cbb94232f3421682eae2d55ae5d03d",
}
# One independent fixture per row, even for later calls skipped when an
# earlier assertion panics. Only the duplicate mknod calls share a directory.
MKFIFO = {
    "attached_short_value": ["-m600 pm"],
    "context_after_dashdash_is_a_name": ["-- --context=x"],
    "context_warns_but_creates": [
        "--context=cval pz3", "-Z pz5", "--context pz4", "--context= pz6",
        "--con=cval pz7", "--c pz8", "--contextual=x pz9", "-Z ctx pz",
    ],
    "empty_operand_is_enoent_not_cwd": ["''"],
    "existing_names_fail_with_rc1": ["p p", "reg"],
    "missing_parent_is_enoent": ["nodir/x"],
    "multiple_names_and_mixed_failure": ["ok1 nodir/bad ok2"],
}
MKNOD = {
    "context_warn_on_fifo": ["--context=c pf p", "--context= pe p", "--context pb p"],
    "create_failure_follows_quotef": ["nodir/x p", "'' p"],
    "exists_wording_follows_quotef": ["mp p"],
    "fifo_via_marker": ["mp p"],
    "missing_parent_enoent": ["nodir/x p"],
    "mode_applies_to_fifo": ["-m 600 m6 p"],
    "type_first_char_and_check_order": ["q1 pz", "q2 pp", "x1 x", "x2 x 1 zz", "x3 pz 1 3"],
}


def cases():
    for app, tests in [("mkfifo", MKFIFO), ("mknod", MKNOD)]:
        for name, inputs in tests.items():
            for words in inputs:
                argv = [app, *shlex.split(words)]
                count = 2 if name == "exists_wording_follows_quotef" else 1
                setup = "printf x > reg" if words == "reg" else ""
                yield f"{app}::tests::{name}", [argv] * count, "022", setup

    # C117's integration tests, identified by source line, without assigning
    # original case IDs. The last two calls in each command are loop iterations.
    for app, tail, line, default in [("mkfifo", [], 27, 44), ("mknod", ["p"], 35, 45)]:
        modes = [("022", "660"), ("022", "777"), ("077", "600"), ("077", "a=rw")]
        for i, (mask, mode) in enumerate(modes):
            yield f"fifo_modes.rs:{line + i}", [[app, "-m", mode, "name", *tail]], mask, ""
        for mask in ("022", "077"):
            yield f"fifo_modes.rs:{default}", [[app, "name", *tail]], mask, ""


def gate_cases():
    for app in ("mkfifo", "mknod"):
        src = f"{REVS['main']}:rust2/gate/cases/{app}.tsv"
        table = subprocess.check_output(["git", "show", src], cwd=ROOT, text=True)
        for line in table.splitlines():
            if not line or line.startswith("#"):
                continue
            key, mode, setup, env, stdin, *args = line.split("\t")
            if mode != "strict":
                continue
            if env or stdin:
                raise ValueError(f"unsupported fixture for {key}")
            argv = [app, *("" if word == "@EMPTY@" else word for word in args)]
            yield key, [argv], "022", setup


def build(work):
    # All four trees use byte-identical winux-core sources.
    for rev in REVS.values():
        subprocess.run(["git", "diff", "--exit-code", rev, "--", "rust2/crates/winux-core",
                        "PROJECT_VERSION"], cwd=ROOT, check=True)
    subprocess.run(["cargo", "build", "--offline", "--locked", "-p", "winux-core",
                    "--target-dir", work / "core"], cwd=ROOT / "rust2", check=True)
    rustc = ["rustc", "--edition=2021", "--extern",
             f"winux_core={work}/core/debug/libwinux_core.rlib", "probe.rs"]
    for label, rev in REVS.items():
        path = work / label
        path.mkdir()
        shutil.copy(HERE / "probe.rs", path)
        modules = ["argopt", "fs_win", "fsutil", "gnuhelp", "messages", "mkfifo", "mknod"]
        if label == "c61":
            modules.append("fs_win/unix")
        for module in modules:
            dest = path / f"{module}.rs"
            dest.parent.mkdir(exist_ok=True)
            source = f"{rev}:rust2/crates/winux-cmds/src/{module}.rs"
            dest.write_bytes(subprocess.check_output(["git", "show", source], cwd=ROOT))
        subprocess.run(rustc, cwd=path, check=True)
        if label == "main":
            # C61 Appendix B excludes these two Windows-only fixtures. Do
            # this only in the temporary test copy after compiling the host.
            src = path / "mkfifo.rs"
            code = src.read_text()
            for fn in ("create_and_marker_shape", "readonly_mode_sets_readonly_attr"):
                code = code.replace(f"    fn {fn}()", f"    #[cfg(windows)]\n    fn {fn}()")
            src.write_text(code)
        subprocess.run([*rustc, "--test", "-o", "tests"], cwd=path, check=True)
        result = subprocess.run(
            ["./tests", "--test-threads=1", "mkfifo::tests::", "mknod::tests::"],
            cwd=path, timeout=20, stdout=subprocess.PIPE, text=True, umask=0o022,
            env={**os.environ, "TMPDIR": str(work), "LC_ALL": "C"},
        )
        print(f"[{label}]\n{result.stdout.strip()}", file=sys.stderr)
        failures = {row.split()[1] for row in result.stdout.splitlines()
                    if row.startswith("test ") and row.endswith(" ... FAILED")}
        expected = {key for key, *_ in cases() if "::tests::" in key} if label == "main" else set()
        if failures != expected or result.returncode != (101 if expected else 0):
            raise RuntimeError(f"unexpected unit test results on {label}")


def observe(work, gnu, driver, commands, mask, setup):
    with tempfile.TemporaryDirectory(dir=work) as tmp:
        root = Path(tmp)
        if setup in ("printf x > reg", "printf x > mp"):
            node = root / setup.split()[-1]
            node.write_bytes(b"x")
            node.chmod(0o644)
        elif setup == "mkdir dd":
            (root / "dd").mkdir()
            (root / "dd").chmod(0o755)
        elif setup:
            raise ValueError(setup)
        steps = []
        for argv in commands:
            p = subprocess.run(
                [driver, *argv] if driver else argv, executable=None if driver else gnu / argv[0],
                cwd=root, env={"LC_ALL": "C", "TZ": "UTC0", "PATH": "/usr/bin:/bin"},
                umask=int(mask, 8), input=b"", capture_output=True, timeout=5,
            )
            if p.returncode not in (0, 1):
                raise RuntimeError((driver, argv, p.returncode, p.stderr))
            tree = {}
            for node in sorted(root.iterdir()):
                mode = node.lstat().st_mode
                kind = stat.filemode(mode)[0]
                entry = [kind, f"{stat.S_IMODE(mode):04o}"]
                if stat.S_ISREG(mode):
                    entry.append(node.read_bytes().hex())
                tree[node.name] = entry
            steps.append([p.returncode, p.stdout.decode(), p.stderr.decode(), tree])
        return steps


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gnu_bin", type=Path, help="directory with GNU 9.4 mkfifo and mknod")
    parser.add_argument("--drivers", nargs=2, type=Path, metavar=("PORT", "PORT_C117"),
                        help="also check full Linux drivers against main and C117 respectively")
    args = parser.parse_args()
    gnu = args.gnu_bin.resolve()
    for cmd in ("mkfifo", "mknod"):
        version = subprocess.check_output([gnu / cmd, "--version"], env={"LC_ALL": "C"})
        if version.splitlines()[0] != f"{cmd} (GNU coreutils) 9.4".encode():
            parser.error(f"expected GNU coreutils 9.4 for {cmd}")
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp).resolve()
        build(work)
        drivers = {"gnu": None, **{side: work / side / "probe" for side in REVS}}
        for key, commands, mask, setup in (*cases(), *gate_cases()):
            row = dict(source=key, argv=commands, umask=mask)
            if setup:
                row["setup"] = setup
            for side in (*drivers, *reversed(drivers)):
                result = observe(work, gnu, drivers[side], commands, mask, setup)
                if side != "gnu" and result == row["gnu"]:
                    result = "gnu"
                if row.setdefault(side, result) != result:
                    raise RuntimeError(f"unstable result for {key} {commands} on {side}")
            if args.drivers:
                for side, driver in zip(("main", "c117"), args.drivers):
                    expected = row["gnu"] if row[side] == "gnu" else row[side]
                    if observe(work, gnu, driver.resolve(), commands, mask, setup) != expected:
                        raise RuntimeError(f"{driver} differs from {side} on {key} {commands}")
            print(json.dumps(row, separators=(",", ":")))


if __name__ == "__main__":
    main()
