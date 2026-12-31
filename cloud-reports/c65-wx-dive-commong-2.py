"""Run from the checkout root with a fresh output directory outside the repo.

The command sources are symlinks. Only the named binary is compiled per Cargo
invocation. Expected negative probes are recorded alongside successful runs.
"""
import json
import os
from pathlib import Path
import subprocess
import sys

HELPERS = {
    "dirname": "argopt messages",
    "dos2unix": "fsutil fs_win glob",
    "echo": "gnuhelp",
    "egrep": "fsutil fs_win",
    "envsubst": "argopt gnuhelp",
    "expand": "argopt fsutil fs_win",
    "expr": "messages",
    "factor": "argopt gnuhelp",
    "false": "",
    "fgrep": "fsutil fs_win",
    "file": "argopt fsutil fs_win glob",
    "free": "argopt gnuhelp messages",
    "getopt": "argopt",
    "hexdump": "argopt fsutil fs_win glob",
    "hmac256": "digest fsutil fs_win gnuhelp",
    "infocmp": "argopt",
    "join": "argopt messages fsutil fs_win",
}
ALIASES = {"egrep": "grep", "fgrep": "grep", "false": "truefalse", "dos2unix": "line_endings"}
CRATES = Path("rust2/crates").resolve()
SRC = CRATES / "winux-cmds/src"
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir()
os.environ["CARGO_TARGET_DIR"] = str(OUT / "target")


def target(app, mod, helpers):
    folder = OUT / app
    folder.mkdir()
    main = ""
    for item in [mod, *helpers.split()]:
        main += f"pub mod {item};\n"
        for path in [SRC / (item + ".rs"), SRC / item]:
            if path.exists():
                (folder / path.name).symlink_to(path)
    if app == "sibling":
        main += "fn main() {}\n"
    else:
        main += f"""
fn main() {{
    use std::io::Write;
    use winux_core::{{run_contained, Ctx, Io, ProcessEnv}};
    let ctx = Ctx::new(std::env::current_dir().unwrap(), &ProcessEnv);
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (mut i, mut o, mut e) = (std::io::stdin(), Vec::new(), Vec::new());
    let result = run_contained({mod}::{app}_cmd, &args, &mut Io::new(&mut i, &mut o, &mut e), &ctx);
    std::io::stdout().write_all(&o).unwrap();
    std::io::stderr().write_all(&e).unwrap();
    std::process::exit(result.status() as i32)
}}
"""
    (folder / "main.rs").write_text(main)
    return f'[[bin]]\nname="wx_{app}"\npath="{app}/main.rs"\n'


def record(log, command, cwd=OUT):
    proc = subprocess.run(command, cwd=cwd, stderr=subprocess.STDOUT, stdout=subprocess.PIPE)
    (OUT / log).write_bytes(proc.stdout)
    lines = proc.stdout.decode(errors="replace").splitlines()
    first = next((s for s in lines if s.startswith(("error", "test result:")) or "error:" in s), "")
    print(log, proc.returncode, first, flush=True)
    return proc.returncode


manifest = f"""[package]
name = "isolated"
version = "0.0.0"
edition = "2021"
[workspace]
[dependencies]
winux-core = {{ path = {json.dumps(str(CRATES / 'winux-core'))} }}
winux-regex = {{ path = {json.dumps(str(CRATES / 'winux-regex'))} }}
[features]
host-zlib = []
[profile.dev]
debug = 0
"""
for name, dependencies in HELPERS.items():
    manifest += target(name, ALIASES.get(name, name), dependencies)
manifest += target("sibling", "test_cmd", "modemap fsutil fs_win")
(OUT / "Cargo.toml").write_text(manifest)

built = set()
for name in HELPERS:
    module = ALIASES.get(name, name)
    cpp = "grep" if module == "grep" else name
    record(name + ".cpp.log", [
        "g++", "-std=c++23", "-Isrc", "-c", f"src/commands/{cpp}.cpp",
        "-o", str(OUT / (name + ".o")),
    ], Path.cwd())
    args = ["--offline", "--bin", "wx_" + name]
    if record(name + ".build", ["cargo", "build", *args]) == 0:
        built.add(name)
    record(name + ".test", ["cargo", "test", *args, "--", module + "::", "--test-threads=1"])

for module in ("fsutil", "fs_win", "glob"):
    record(module + ".test", [
        "cargo", "test", "--offline", "--bin", "wx_dos2unix", "--", module + "::", "--test-threads=1",
    ])
record("sibling.log", ["cargo", "check", "--offline", "--bin", "wx_sibling"])

work = OUT / "fixtures"
work.mkdir()


def probe(name, *args, stdin=b"", timeout=5):
    if name not in built:
        return
    exe = OUT / "target/debug" / ("wx_" + name)
    proc = subprocess.run(
        [exe, *args], cwd=work, input=stdin, capture_output=True, timeout=timeout,
        env={"LC_ALL": "C", "WX": "yes", "TERM": "vt100", b"RAW": b"\xff"},
    )
    print(name, repr(args), proc.returncode, repr(proc.stdout), repr(proc.stderr), flush=True)


probe("dirname", "a/b")
probe("echo", "-e", r"x\ty")
probe("envsubst", stdin=b"$WX!\n")
probe("expr", "2", "+", "3")
probe("factor", "12")
probe("false")
probe("free")
probe("getopt", "-o", "a:", "--", "-a", "fox")
probe("infocmp")
probe("infocmp", "unknown-wx-type")
probe("dos2unix", "-iso", stdin=b"a\r\n")
for name in ("egrep", "fgrep"):
    probe(name, "-P", "x", stdin=b"x\n")
probe("dirname", b"\xff/a")
probe("echo", b"\xff")
probe("envsubst", stdin=b"$RAW\n")
probe("expr", "+", b"\xff")
probe("getopt", "-o", "a:", "--", "-a", b"\xff")

(work / "right").write_bytes(b"key beta\n")
for filename in ("plain", "log:one", "NUL.txt", "/dev/null", "x:one"):
    if filename != "/dev/null":
        (work / filename).write_bytes(b"key\talpha\r\n")
    probe("dos2unix", "-O", filename)
    probe("egrep", "key|other", filename)
    probe("expand", filename)
    probe("fgrep", "key", filename)
    probe("file", "-b", filename)
    probe("hexdump", "-C", filename)
    probe("hmac256", "test", filename)
    probe("join", filename, "right")

# A different file exists under the spelling used to encode a colon on NTFS.
(work / "log\uf03aone").write_bytes(b"other\r\n")
(work / "NUL").write_bytes(b"key\n")
for name in ("egrep", "fgrep"):
    probe(name, "key", "log:one")
    probe(name, "--devices=skip", "key", "NUL")
probe("dos2unix", "-O", "log:*")
probe("file", "log:*")
probe("hexdump", "-C", "log:*")
probe("file", "-m", "db", "NUL")
os.mkfifo(work / "stream")
try:
    probe("file", "-b", "stream", timeout=1)
except subprocess.TimeoutExpired:
    print("file -b stream timed out after 1 second")

record("file.host", ["cargo", "build", "--offline", "--bin", "wx_file", "--features", "host-zlib"])
