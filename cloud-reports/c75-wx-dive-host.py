"""Reproduce the C75 Linux probes from a WinuxCmd root. Supply a fresh output directory."""

import os
from pathlib import Path
import pty
import re
import subprocess
import sys

SRC = Path("rust2/crates/winux-cmds/src").resolve()
MODULES = {
    "grep": "fs_win fsutil grep",
    "logger": "fs_win fsutil argopt logger",
    "man": "fs_win fsutil gnuhelp man",
    "stty": "fs_win fsutil gnuhelp stty",
    "tic": "argopt gnuhelp toe",
    "which": "fs_win fsutil argopt which",
}
MAIN = """
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ctx = winux_core::Ctx::new(std::env::current_dir().unwrap(), &winux_core::ProcessEnv);
    let (mut input, mut output, mut err) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = winux_core::Io::new(&mut input, &mut output, &mut err);
    let result = winux_core::run_contained(ENTRY, &args, &mut io, &ctx);
    std::process::exit(result.status() as i32);
}
"""


def registry_fixture():
    # man reads names and checks existence. Never dispatch any other applet.
    lib = (SRC / "lib.rs").read_text()
    table = lib[lib.index("static REGISTRY:"):lib.index("/// Run library command")]
    return """
use winux_core::CmdFn;
fn unused(_: &[std::ffi::OsString], _: &mut winux_core::Io, _: &winux_core::Ctx)
    -> winux_core::CmdResult { unreachable!() }
""" + re.sub(r'(", )\w+::\w+(\),)', r'\1unused\2', table)


def run(out, tag, command):
    # Failures are evidence. Keep the full diagnostics and continue the matrix.
    p = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=120)
    (out / f"{tag}.log").write_bytes(p.stdout)
    lines = p.stdout.decode(errors="replace").splitlines()
    evidence = [s for s in lines if s.startswith("test result:") or "error:" in s
                or s.startswith("error[")]
    print(tag, p.returncode, *evidence[:2], flush=True)
    return p.returncode == 0


def build(out, name, modules):
    cpp = Path(f"src/commands/{name}.cpp")
    for file in [cpp, *sorted(Path(f"tests/unit/{name}").glob("*.cpp"))]:
        extra = [] if file == cpp else ["-Itests"]
        run(out, file.name, ["g++", "-std=c++23", "-Isrc", *extra, "-c", file,
                             "-o", out / (file.name + ".o")])

    # Retain the module tree, including nested test files, without editing sources.
    for m in [*modules, "wincon"]:
        for f in (SRC / (m + ".rs"), SRC / m):
            if f.exists() and not (out / f.name).exists():
                (out / f.name).symlink_to(f)
    body = "".join(f"pub mod {m};\n" for m in modules)
    body += "#[cfg(with_wincon)] pub mod wincon;\n"
    root = out / f"{name}_root.rs"
    rustc = ["rustc", "--edition=2021", root]
    for lib in (["winux_core", "winux_regex"] if name == "grep" else ["winux_core"]):
        rustc += ["--extern", f"{lib}={out}/deps/debug/lib{lib}.rlib"]
    if name == "man":
        root.write_text(body)
        run(out, "man.no-registry", rustc + ["--crate-type=lib", "--emit=metadata",
                                              "-o", out / "man.rmeta"])
        body += registry_fixture()
    root.write_text(body + MAIN.replace("ENTRY", f"{modules[-1]}::{name}_cmd"))
    test_filter = "toe::tests::tic_" if name == "tic" else name + "::"
    for variant, flags in [("", []), (".wincon", ["--cfg", "with_wincon"])]:
        tag = name + variant
        run(out, tag + ".bin", rustc + flags + ["-o", out / (tag + ".bin")])
        tests = out / (tag + ".test")
        if run(out, tag + ".build-tests", rustc + flags + ["--test", "-o", tests]):
            run(out, tag + ".tests", [tests, "--test-threads=1", test_filter])
            if tag == "grep":
                run(out, "fsutil.tests", [tests, "--test-threads=1", "fsutil::"])


def probe_files(out):
    cwd = out / "files"
    cwd.mkdir()
    for name in ("NUL.txt", "normal", "normal.exe", "myterm.ti", "notexec"):
        file = cwd / name
        file.write_text("wx-test|test terminal,\n\tcols#80,\n" if name == "myterm.ti" else "hit\n")
        file.chmod(0o755 if name in ("NUL.txt", "normal") else 0o644)

    def probe(name, *args, stdin=subprocess.DEVNULL):
        exe = out / (name + ".bin")
        if not exe.exists():
            return
        p = subprocess.run([exe, *args], cwd=cwd, env={"PATH": str(cwd), "LC_ALL": "C"},
                           stdin=stdin, capture_output=True, timeout=5)
        print(name, *args, "=>", p.returncode, repr(p.stdout), repr(p.stderr))

    for operand in ("NUL.txt", "/dev/null"):
        probe("grep", "hit", operand)
        probe("logger", "--no-act", "-s", "-t", "wx", "-f", operand)
        probe("man", "-C", operand, "-w", "cat")
        probe("stty", "-F", operand, "size")
    for name in ("NUL.txt", "normal", "notexec"):
        probe("which", "--skip-dot", name)
    probe("grep", "-P", "hit", "normal")
    probe("grep", "-E", "h.t", "normal")
    probe("logger", "--no-act", "-u", "/dev/log", "hit")
    probe("logger", "--no-act", "--journald")
    probe("man", "cat")
    probe("man", "-w", "cat")
    probe("man", "wx-no-page")
    probe("tic", "-V")
    probe("tic", "myterm.ti")
    probe("tic", "-c", "myterm.ti")
    master, slave = pty.openpty()
    try:
        print("pty isatty", os.isatty(slave), os.ttyname(slave))
        probe("stty", "size", stdin=slave)
        probe("stty", "-F", os.ttyname(slave), "size")
    finally:
        os.close(slave)
        os.close(master)


def main(out):
    out.mkdir(parents=True)
    opts = ["--offline", "--locked", "--manifest-path", "rust2/Cargo.toml",
            "--target-dir", out / "deps"]
    subprocess.run(["cargo", "build", *opts, "-p", "winux-core", "-p", "winux-regex"], check=True)
    run(out, "grep_matrix", ["cargo", "test", *opts, "-p", "winux-regex", "--test", "grep_matrix"])
    test = out / "wincon.test"
    if run(out, "wincon.build-tests", ["rustc", "--edition=2021", "--test", SRC / "wincon.rs",
                                        "-o", test]):
        run(out, "wincon.tests", [test])
    for name, modules in MODULES.items():
        build(out, name, modules.split())
    probe_files(out)


if __name__ == "__main__":
    main(Path(sys.argv[1]).resolve())
