"""Build just the requested registrations, Rust entry points and their unit tests on Linux.

Run from the checkout root with a fresh output directory as the argument.
The .cpp probes are expected to fail on missing Windows headers.
"""

import os
from pathlib import Path
import re
import subprocess
import sys

SRC = Path("rust2/crates/winux-cmds/src").resolve()
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir()
APPS = "base32 base64 basename basenc cal clear cmp col column comm csplit cut d2u date dd diff dircolors"
DEPS = {
    "basenc": "argopt b64core fsutil glob gnuhelp messages",
    "basename": "argopt messages",
    "cal": "argopt",
    "clear": "argopt",
    "cmp": "argopt fsutil glob",
    "col": "argopt col_unicode fsutil",
    "column": "argopt col_unicode fsutil glob",
    "comm": "argopt fsutil gnuhelp messages",
    "csplit": "argopt bre fsutil gnuhelp messages",
    "cut": "argopt fsutil gnuhelp",
    "line_endings": "fsutil glob",
    "date": "argopt fsutil gnuhelp",
    "dd": "argopt fsutil glob gnuhelp",
    "diff": "argopt bre date diff_engine fsutil glob gnuhelp",
    "dircolors": "argopt fsutil gnuhelp",
}
MAIN = """
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let env = winux_core::MapEnv { vars: std::env::vars_os().collect() };
    let ctx = winux_core::Ctx::new(std::env::current_dir().unwrap(), &env);
    let mut io = winux_core::Io {
        stdin: &mut std::io::stdin().lock(),
        stdout: &mut std::io::stdout().lock(),
        stderr: &mut std::io::stderr().lock(),
    };
    let result = winux_core::run_contained(ENTRY, &args, &mut io, &ctx);
    io.stdout.flush().unwrap();
    std::process::exit(result.status() as i32);
}
"""


def record(log, command, **options):
    run = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                         text=True, env=dict(os.environ, LC_ALL="C"), **options)
    log.write_text(run.stdout)
    if run.returncode:
        print(log.name, run.returncode,
              next((s for s in run.stdout.splitlines() if "error:" in s or "error[" in s), "see log"))
    return run


subprocess.run(["cargo", "build", "--manifest-path", "rust2/Cargo.toml", "--locked",
                "--offline", "-p", "winux-core", "-p", "winux-regex",
                "--target-dir", OUT / "target"], check=True)
libs = OUT / "target/debug"
registry = (SRC / "lib.rs").read_text()
for name in APPS.split():
    work = OUT / name
    work.mkdir()
    cxx = ["g++", "-std=c++23", "-fmodules-ts", "-Isrc", "-c"]
    registration = [f"src/commands/{name}.cpp", "-o", work / "reg.o"]
    record(OUT / f"{name}.cpp.log", cxx + registration)
    # Separate diagnostic. Skip the PCH to expose the next import dependency.
    record(OUT / f"{name}.skip-pch.log", cxx + ["-DPCH_H"] + registration)
    unit = f"tests/unit/{name}/{name}_unit_test.cpp"
    record(OUT / f"{name}.cpp-test.log", cxx + ["-Itests", unit, "-o", work / "unit.o"])

    mod, func = re.search(r'\("' + name + r'", (\w+)::(\w+)\)', registry).groups()
    modules = [mod, *DEPS[mod].split()]
    if "fsutil" in modules:
        modules.append("fs_win")
    for m in modules:
        (work / f"{m}.rs").symlink_to(SRC / f"{m}.rs")
        if (SRC / m).is_dir():
            (work / m).symlink_to(SRC / m, target_is_directory=True)
    root = work / "probe.rs"
    root.write_text("".join(f"pub mod {m};\n" for m in modules) +
                    MAIN.replace("ENTRY", f"{mod}::{func}"))
    rustc = ["rustc", "--edition=2021", root, "--extern", f"winux_core={libs}/libwinux_core.rlib"]
    if mod == "diff":
        rustc += ["--extern", f"winux_regex={libs}/libwinux_regex.rlib"]
    binary = record(OUT / f"{name}.rust.log", rustc + ["-o", work / "cmd"])
    tests = record(OUT / f"{name}.test-build.log", rustc + ["--test", "-o", work / "tests"])
    if tests.returncode == 0:
        run = record(OUT / f"{name}.tests.log",
                     [work / "tests", f"{mod}::tests::", "--test-threads=1"], cwd=work)
        print(name, "binary rc", binary.returncode, run.stdout.strip().splitlines()[-1], flush=True)

# Run the shared helper tests once per helper, separately from the applet counts.
for name, filters in {
    "base32": ["argopt::", "b64core::", "fs_win::", "fsutil::", "glob::", "gnuhelp::"],
    "diff": ["bre::", "diff_engine::"],
    "col": ["col_unicode::"],
}.items():
    work = OUT / name
    if (work / "tests").exists():
        record(OUT / f"{name}.helpers.log",
               [work / "tests", *filters, "--test-threads=1"], cwd=work)


def invoke(app, args, cwd, stdin=b"", **env):
    run = subprocess.run(
        [OUT / app / "cmd", *args], input=stdin, cwd=cwd, capture_output=True,
        env={"LC_ALL": "C", "TZ": "UTC0", **env}, timeout=10,
    )
    return run.returncode, run.stdout, run.stderr


def file_trial(app, args, filename):
    cwd = OUT / "runtime" / app / filename
    cwd.mkdir(parents=True)
    data = {"d2u": b"a\r\nb\r\n", "dircolors": b"DIR 01;34\n"}.get(app, b"a\nb\n")
    (cwd / filename).write_bytes(data)
    os.utime(cwd / filename, (1234567890, 1234567890))
    (cwd / "other").write_bytes(data)
    result = invoke(app, [a.format(filename) for a in args], cwd)
    return (*result, [f.read_bytes() for f in sorted(cwd.glob("xx*"))])


cases = {
    "base32": ["{}"],
    "base64": ["{}"],
    "basenc": ["--base16", "{}"],
    "cmp": ["{}", "other"],
    "column": ["-t", "{}"],
    "comm": ["{}", "other"],
    "csplit": ["{}", "2"],
    "cut": ["-b1", "{}"],
    "d2u": ["-O", "{}"],
    "date": ["-u", "-r", "{}", "+%s"],
    "dd": ["if={}", "status=none"],
    "diff": ["{}", "other"],
    "dircolors": ["-b", "{}"],
}
with (OUT / "runtime.log").open("w") as log:
    for app, args in cases.items():
        for filename in ("plain", "in:put", "NUL.txt", "input."):
            print(app, filename, file_trial(app, args, filename), file=log)
    for app, args, stdin in [
        ("basename", ["a/in:put"], b""),
        ("clear", ["-x"], b""),
        ("col", ["-b"], b"a\bb\n"),
        ("cal", ["2", "2024"], b""),
    ]:
        print(app, invoke(app, args, OUT, stdin), file=log)
    cwd = OUT / "runtime"
    sentinel = cwd / "NUL"
    sentinel.write_bytes(b"keep")
    result = invoke("dd", ["of=/dev/null", "status=none"], cwd, b"payload")
    print("dd-null", result, sentinel.read_bytes(), file=log)

    # Replay gate/cases/basenc.tsv be38-dir-operand and related directory cases.
    (cwd / "d5").mkdir()
    (cwd / "other").write_bytes(b"a\nb\n")
    for app in ("base32", "base64", "basenc", "cmp", "cut", "dircolors"):
        args = [a.format("d5") for a in cases[app]]
        print(app, "directory", invoke(app, args, cwd), file=log)

    # Supply a literal pattern directly to each command. dd opts in explicitly.
    (cwd / "in:put").mkdir()
    (cwd / "in:put/a.txt").write_bytes((cwd / "other").read_bytes())
    for app in ("basenc", "cmp", "column", "d2u", "dd", "diff"):
        args = [a.format("in:put/*.txt") for a in cases[app]]
        result = invoke(app, args, cwd, WINUX_SHELL_GLOB="native")
        print(app, "glob", result, file=log)
