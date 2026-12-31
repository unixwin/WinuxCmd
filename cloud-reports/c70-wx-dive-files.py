"""Probe Linux builds from a WinuxCmd checkout or source archive.

Pass a fresh output directory. Failures of individual builds and tests are
expected evidence. The script reports their return codes and keeps the logs.
"""

import json
import os
import stat
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

# Only the named Rust module and its dependencies. A dotted name includes
# one dependency submodule without pulling its parent command into the probe.
DEPS = {
    "bracket": "fsutil modemap",
    "cp": "fsutil modemap",
    "cpio": "argopt fsutil find.fnm chown",
    "df": "argopt fsutil digestsum digest gnuhelp",
    "du": "argopt fsutil date gnuhelp messages",
    "find": "argopt fsutil date gnuhelp messages glob modemap childproc winsys touch",
    "ln": "argopt messages",
    "mkfifo": "argopt fsutil gnuhelp messages",
    "mknod": "argopt fsutil gnuhelp messages mkfifo",
    "mv": "fsutil glob modemap cp.winfs ls gnuhelp",
    "rm": "argopt fsutil gnuhelp",
    "stat": "argopt fsutil date glob gnuhelp messages modemap",
    "test": "fsutil modemap",
    "touch": "argopt glob messages modemap",
    "truncate": "argopt fsutil messages",
    "wc": "argopt fsutil glob gnuhelp",
}
# Every app runs in its own directory. No shell or host applet dispatch.
SMOKE = {
    "bracket": ["-p", "pipe", "]"],
    "cp": ["a", "b"],
    "cpio": ["-o", "-H", "newc"],
    "df": ["."],
    "du": ["-b", "a"],
    "find": [".", "-name", "a"],
    "ln": ["a", "b"],
    "mkfifo": ["-m", "600", "b"],
    "mknod": ["b", "p"],
    "mv": ["a", "b"],
    "rm": ["a"],
    "stat": ["-c", "%s", "a"],
    "test": ["-p", "pipe"],
    "touch": ["b"],
    "truncate": ["-s", "3", "a"],
    "wc": ["a"],
}
MAIN = """
#[cfg(not(test))]
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let env = winux_core::MapEnv::new();
    let ctx = winux_core::Ctx::new(std::env::current_dir().unwrap(), &env);
    let (mut input, mut out, mut err) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = winux_core::Io::new(&mut input, &mut out, &mut err);
    let rc = ENTRY(&args, &mut io, &ctx).unwrap();
    std::process::exit(rc as i32);
}
"""


def probe(name):
    work = output / name
    work.mkdir()
    mod = "test_cmd" if name in ("bracket", "test") else name
    cpp = "test_bracket" if name == "bracket" else name
    entry = f"{mod}::{name}_cmd"
    lines = []
    for dep in [mod, "fs_win", *DEPS[name].split()]:
        parent, _, child = dep.partition(".")
        if child:
            lines.append(f"pub mod {parent} {{ pub mod {child}; }}")
        else:
            (work / f"{dep}.rs").symlink_to(src / f"{dep}.rs")
            lines.append(f"pub mod {dep};")
        if (src / parent).is_dir():
            (work / parent).symlink_to(src / parent)
    (work / "probe.rs").write_text("\n".join(lines) + MAIN.replace("ENTRY", entry))
    rust = [
        "rustc", "--edition=2021", "probe.rs",
        "--extern", f"winux_core={libs}/libwinux_core.rlib",
        "--extern", f"winux_regex={libs}/libwinux_regex.rlib",
    ]
    cxx = ["g++", "-std=c++23", "-I", root / "src", "-c"]
    unit = root / "tests/unit" / cpp / f"{cpp}_unit_test.cpp"
    results = []
    for step, cmd in [
        ("cpp", [*cxx, root / "src/commands" / f"{cpp}.cpp", "-o", "wrapper.o"]),
        ("unit", [*cxx, "-I", root / "tests", unit, "-o", "unit.o"]),
        ("bin", [*rust, "-o", "app"]),
        ("test", [*rust, "--test", "-o", "suite"]),
        ("run", ["./suite", "--test-threads=1", f"{mod}::"]),
    ]:
        if step == "run" and not (work / "suite").exists():
            continue
        with (work / f"{step}.log").open("w") as log:
            proc = subprocess.run(cmd, cwd=work, stdout=log, stderr=subprocess.STDOUT)
            rc = proc.returncode
        results.append(f"{step}={rc}")
    if (work / "app").exists():
        fixture = work / "fixture"
        fixture.mkdir()
        (fixture / "a").write_bytes(b"hello world\n")
        os.mkfifo(fixture / "pipe")
        r = subprocess.run(
            [work / "app", *SMOKE[name]], cwd=fixture, timeout=10,
            input=b"a\n" if name == "cpio" else b"", capture_output=True,
        )
        files = {f.name: stat.filemode(f.lstat().st_mode) for f in sorted(fixture.iterdir())}
        record = dict(
            rc=r.returncode, stdout=repr(r.stdout[:60]), length=len(r.stdout),
            stderr=repr(r.stderr), files=files,
        )
        if name == "cpio":
            record["has_payload"] = b"hello world\n" in r.stdout
        if name == "ln":
            dst = fixture / "b"
            record["same_inode"] = dst.exists() and dst.samefile(fixture / "a")
        (work / "smoke.json").write_text(json.dumps(record) + "\n")
        results.append(f"smoke={r.returncode}")
    print(name, *results, flush=True)


if __name__ == "__main__":
    root = Path.cwd()
    src = root / "rust2/crates/winux-cmds/src"
    output = Path(sys.argv[1]).resolve()
    output.mkdir()
    os.environ["TMPDIR"] = str(output)
    libs = output / "target/debug"
    subprocess.run(
        ["cargo", "build", "--offline", "--locked", "-p", "winux-core",
         "-p", "winux-regex", "--target-dir", libs.parent],
        cwd=root / "rust2", check=True,
    )
    with ThreadPoolExecutor(max_workers=3) as pool:
        list(pool.map(probe, DEPS))
