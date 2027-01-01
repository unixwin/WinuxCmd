"""Replay the named uname gate rows and the separate C122 Linux tests."""

import argparse
import ast
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
MAIN = "5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f"
C122 = "5d5a92b745d501de7dfb97c6fe8052e1904d2872"
SRC = "rust2/crates/winux-cmds/src"
CORE = "rust2/crates/winux-core/src"
GATE = "rust2/gate/cases/uname.tsv"
DRIVER = """
mod argopt;
mod gnuhelp;
mod winsys;
mod uname;

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ctx = winux_core::Ctx::new(std::env::current_dir().unwrap(), &winux_core::ProcessEnv);
    let (mut input, mut out, mut err) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = winux_core::Io::new(&mut input, &mut out, &mut err);
    let result = winux_core::run_contained(uname::uname_cmd, &args, &mut io, &ctx);
    std::process::exit(result.status() as i32);
}
"""


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT)


def source(path, revision=MAIN):
    return git("show", f"{revision}:{path}")


def manifest():
    rows = []
    for line, text in enumerate(source(GATE).decode().splitlines(), 1):
        if not text or text.startswith("#"):
            continue
        name, mode, setup, env, stdin, *args = text.split("\t")
        if setup or env or stdin or any(a.startswith("@") for a in args):
            raise ValueError(f"Unexpected fixture or expansion in {name}")
        rows.append(dict(id=name, argv=["uname", *args], mode=mode, tsv_line=line))

    # Verify the entire input against the generator without executing it.
    tree = ast.parse(source("rust2/gate/gen-cases.py"))
    expected = next(
        ast.literal_eval(node.value)
        for node in tree.body
        if isinstance(node, ast.Assign)
        and any(
            isinstance(t, ast.Name) and t.id == "uname_rows" for t in node.targets
        )
    )
    actual = [(r["id"], r["mode"], "", "", "", r["argv"][1:]) for r in rows]
    if actual != expected or len(rows) != 22 or len({r["id"] for r in rows}) != 22:
        raise ValueError("uname table and generator disagree or IDs are incomplete")
    return rows


def branch_probes():
    # The two Linux tests at C122:285-318 have no case IDs. Keep them separate.
    lines = source(f"{SRC}/uname.rs", C122).decode().splitlines()
    flags = re.findall(r'"(-[^"]+)"', "\n".join(lines[287:305]))
    clusters = re.findall(r'"(-[^"]+)"', lines[313])
    mixed = re.findall(r'"(-[^"]+)"', lines[316])
    if (len(flags), len(clusters), len(mixed)) != (18, 6, 3):
        raise ValueError("Unexpected C122 Linux probe definitions")
    args = [[], *([f] for f in flags + clusters), mixed]
    return [dict(argv=["uname", *a]) for a in args]


def isolated_applets(work):
    changed = git("diff", "--name-only", MAIN, C122).decode().splitlines()
    if changed != [f"{SRC}/uname.rs"]:
        raise ValueError("Unexpected changes outside the C122 applet")
    for path in git("ls-tree", "-r", "--name-only", MAIN, CORE).decode().splitlines():
        (work / Path(path).name).write_bytes(source(path))
    rustc = ["rustc", "--edition=2021", "-A", "dead_code"]
    subprocess.run(
        [*rustc, "--crate-type=rlib", "--crate-name=winux_core", "lib.rs"],
        cwd=work,
        check=True,
        env={
            **os.environ,
            "WINUXCMD_PRODUCT_VERSION": source("PROJECT_VERSION").decode().strip(),
        },
    )
    for name in ("argopt", "gnuhelp", "winsys"):
        (work / f"{name}.rs").write_bytes(source(f"{SRC}/{name}.rs"))
    (work / "runner.rs").write_text(DRIVER)
    build = [*rustc, "--extern", "winux_core=libwinux_core.rlib", "runner.rs"]
    (work / "uname.rs").write_bytes(source(f"{SRC}/uname.rs"))
    probe = subprocess.run([*build, "-o", "main"], cwd=work, capture_output=True)
    if b"error[E0308]" not in probe.stderr or b"winsys.rs:539" not in probe.stderr:
        raise RuntimeError(f"Expected the main Linux type error, got {probe.stderr!r}")
    # Exclude only the unused available_processors function in the scratch copy.
    # The three non-Windows identity helpers remain byte-for-byte intact.
    winsys = work / "winsys.rs"
    lines = winsys.read_bytes().splitlines(keepends=True)
    if b"fn available_processors()" not in lines[537] or lines[539].strip() != b"}":
        raise ValueError("Unexpected winsys source")
    winsys.write_bytes(b"".join(lines[:537] + lines[540:]))
    for name, rev in (("main", MAIN), ("c122", C122)):
        (work / "uname.rs").write_bytes(source(f"{SRC}/uname.rs", rev))
        subprocess.run([*build, "-o", name], cwd=work, check=True)
    return {"main": work / "main", "c122": work / "c122"}


def observe(binary, argv, locale, work):
    p = subprocess.run(
        argv,
        executable=binary,
        cwd=work,
        input=b"",
        capture_output=True,
        env={"LC_ALL": locale},
        timeout=5,
    )
    if p.returncode not in (0, 1):
        raise RuntimeError((binary, argv, p.returncode, p.stderr))
    # Strict UTF-8 round-trips all streams in this corpus. No text-mode IO.
    return dict(rc=p.returncode, stdout=p.stdout.decode(), stderr=p.stderr.decode())


def replay(row, binaries, work):
    def run(locale):
        return {k: observe(v, row["argv"], locale, work) for k, v in binaries.items()}

    samples = {}
    for locale in ("C.UTF-8", "C"):
        samples[locale] = run(locale)
        if samples[locale] != run(locale):
            raise RuntimeError(f"Unstable result for {row} in {locale}")
    primary = samples["C.UTF-8"]
    ref = primary["gnu94"]
    result = dict(row)
    for name in ("main", "c122"):
        result[name + "_diff"] = [k for k in ref if primary[name][k] != ref[k]]
    # Store complete subject and reference streams, plus only differing controls.
    for name, obs in primary.items():
        if name in ("main", "c122", "gnu94") or obs != ref:
            result[name] = obs
    changes = {k: v for k, v in samples["C"].items() if v != primary[k]}
    if changes:
        result["C_overrides"] = changes
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("gnu94", type=Path, help="unpatched GNU coreutils 9.4 uname")
    parser.add_argument("ubuntu94", type=Path, help="Ubuntu 9.4-3ubuntu6 uname")
    parser.add_argument("output", type=Path, help="new evidence directory")
    args = parser.parse_args()
    references = {
        "gnu94": args.gnu94.resolve(),
        "ubuntu94": args.ubuntu94.resolve(),
        "debian97": Path("/usr/bin/uname"),
    }
    for name, path in references.items():
        banner = observe(path, ["uname", "--version"], "C", ROOT)["stdout"]
        version = banner.splitlines()[0]
        expected = "9.7" if name == "debian97" else "9.4"
        if version != f"uname (GNU coreutils) {expected}":
            raise ValueError((path, version))
        print(name, version, hashlib.sha256(path.read_bytes()).hexdigest())
    rows = manifest()
    probes = branch_probes()
    args.output.mkdir()
    with tempfile.TemporaryDirectory(dir=args.output) as tmp:
        work = Path(tmp).resolve()
        binaries = {**isolated_applets(work), **references}
        for filename, inputs in (
            ("manifest", rows),
            ("results", rows),
            ("probes", probes),
        ):
            counts = Counter()
            with (args.output / f"{filename}.jsonl").open("w") as out:
                for row in inputs:
                    data = row if filename == "manifest" else replay(row, binaries, work)
                    if filename != "manifest":
                        counts[",".join(data["main_diff"]) or "exact"] += 1
                    print(json.dumps(data), file=out)
            print(filename, len(inputs), dict(counts))


if __name__ == "__main__":
    main()
