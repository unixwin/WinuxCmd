"""Run from the WinuxCmd root with a fresh output directory as the sole argument.
Collect diagnostics, including expected failures. No product or workspace build.
"""

import os
from pathlib import Path
import subprocess
import sys
import tempfile

# Rust module -> command names, direct and transitive sibling modules.
MODULES = {
    "toe": ("toe", "argopt gnuhelp"),
    "infocmp": ("tput", "argopt"),
    "tr": ("tr", "argopt gnuhelp"),
    "tree": ("tree", "argopt fs_win fsutil glob gnuhelp"),
    "truefalse": ("true", ""),
    "tsort": ("tsort", "argopt fs_win fsutil messages"),
    "tty": ("tty", "argopt gnuhelp messages"),
    "tzset": ("tzset", "argopt"),
    "line_endings": ("u2d unix2dos", "fs_win fsutil glob"),
    "unexpand": ("unexpand", "argopt expand fs_win fsutil"),
    "unlink": ("unlink", "argopt fs_win fsutil messages"),
    "whereis": ("whereis", "argopt fs_win fsutil"),
    "xxd": ("xxd", "argopt fs_win fsutil glob messages"),
    "yes": ("yes", "argopt fs_win fsutil gnuhelp"),
}

# Inject a known geometry and the actual terminal classification of stdin.
MAIN = """
use std::io::{self, IsTerminal, Write};
use winux_core::{ConsoleSize, Ctx, Io, ProcessEnv, StdioMeta, run_contained};
struct Host;
impl winux_core::host::HostServices for Host {
    fn stdio(&self) -> StdioMeta {
        StdioMeta::with_tty([io::stdin().is_terminal(), false, false])
    }
    fn console_size(&self) -> ConsoleSize { ConsoleSize::new(111, 39) }
}
fn main() {
    let ctx = Ctx::with_host(std::env::current_dir().unwrap(), &ProcessEnv, &Host);
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let (mut input, mut out, mut err) = (io::stdin().lock(), io::stdout().lock(), io::stderr().lock());
    let mut streams = Io::new(&mut input, &mut out, &mut err);
    let result = run_contained(ENTRY, &args, &mut streams, &ctx);
    out.flush().unwrap();
    std::process::exit(result.status() as i32);
}
"""


def record(log, cmd):
    result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, timeout=90)
    log.write_text(result.stdout)
    lines = result.stdout.splitlines()
    first = next((s for s in lines if "error:" in s or s.startswith("error[")), "")
    summary = next((s for s in lines if s.startswith("test result:")), "")
    print(log.parent.name, log.stem, result.returncode, summary or first, flush=True)
    return result.returncode == 0


def build(out):
    src = Path("rust2/crates/winux-cmds/src").resolve()
    os.environ["WINUXCMD_PRODUCT_VERSION"] = Path("PROJECT_VERSION").read_text().strip()
    core = out / "libwinux_core.rlib"
    rust = ["rustc", "--edition=2021"]
    subprocess.run(rust + ["--crate-name", "winux_core", "--crate-type=rlib",
                           "rust2/crates/winux-core/src/lib.rs", "-o", core], check=True)
    rust += ["--extern", f"winux_core={core}"]
    cpp = ["g++", "-std=c++23", "-fmodules-ts", "-Isrc", "-c"]
    for module, (names, deps) in MODULES.items():
        folder = out / module
        folder.mkdir()
        modules = [module, *deps.split()]
        for name in modules:
            file = src / f"{name}.rs"
            (folder / file.name).symlink_to(file)
        if module == "line_endings":
            (folder / module).symlink_to(src / module)  # mod tables
        root = "".join(f"pub mod {name};\n" for name in modules)
        for app in names.split():
            record(folder / f"{app}.cpp.log", cpp + [f"src/commands/{app}.cpp",
                                                     "-o", folder / f"{app}.o"])
            unit = Path(f"tests/unit/{app}/{app}_unit_test.cpp")
            if unit.exists():
                record(folder / f"{app}.unit.cpp.log", cpp + ["-Itests", unit,
                                                              "-o", folder / "unit.o"])
            main = folder / "main.rs"
            main.write_text(root + MAIN.replace("ENTRY", f"{module}::{app}_cmd"))
            record(folder / f"{app}.rs.log", rust + [main, "-o", out / f"run-{app}"])

        harness = folder / "suite.rs"
        harness.write_text(root)
        tests = folder / "unit"
        if record(folder / "compile-tests.log", rust + ["--test", harness, "-o", tests]):
            record(folder / "tests.log", [tests, "--test-threads=1", f"{module}::tests::"])
            if module == "tree":
                record(folder / "helpers.log", [tests, "--test-threads=1",
                                                 "fsutil::", "glob::", "fs_win::"])


def observe(out):
    def run(command, *, file=None, data=None, env=None, **streams):
        app, *args = command.split()
        with tempfile.TemporaryDirectory(dir=out) as tmp:
            wd = Path(tmp)
            path = wd / "NUL.txt"
            if file is not None:
                path.write_bytes(file)
            (wd / "plain").write_bytes(b"plain")
            streams.setdefault("stdout", subprocess.PIPE)
            if data is None:
                streams.setdefault("stdin", subprocess.DEVNULL)
            result = subprocess.run([out / f"run-{app}", *args], cwd=wd, input=data,
                                    stderr=subprocess.PIPE, env={"LC_ALL": "C", **(env or {})},
                                    timeout=5, **streams)
            files = {p.name: p.read_bytes() for p in wd.iterdir() if p.name != "plain"}
            stdout = (result.stdout or b"").replace(os.fsencode(wd), b"$cwd")
            print(command, env or "", result.returncode, stdout, result.stderr, files)

    run("toe")
    run("toe -a")
    run("tput -T xterm cols lines")
    run("tr a-z A-Z", data=b"a\0b\r\n")
    run("tree NUL.txt", file=b"a")
    run("tree plain/child")
    run("true --help x")
    run("tsort NUL.txt", file=b"a b\n")
    run("tty", data=b"")
    master, slave = os.openpty()
    try:
        print("PTY", os.ttyname(slave))
        run("tty", stdin=slave)
    finally:
        os.close(slave)
        os.close(master)
    run("tzset")
    run("tzset", env={"TZ": "Europe/Paris"})
    run("u2d NUL.txt", file=b"a\n")
    run("unexpand NUL.txt", file=b"        x\n")
    run("unix2dos NUL.txt", file=b"a\n")
    run("unix2dos -iso", data=b"x\n")
    run("unlink NUL.txt", file=b"a")
    run("whereis -b -B . -f NUL.txt", file=b"a")
    run("xxd -p NUL.txt", file=b"A")
    run("xxd -p - /dev/null", data=b"A")
    run("tsort /dev/null")
    run("unexpand /dev/null")
    run("yes ok", env={"WINUXCMD_YES_REPEAT_LIMIT": "2"})
    reader, writer = os.pipe()
    os.close(reader)
    try:
        run("yes", stdout=writer)
    finally:
        os.close(writer)


if __name__ == "__main__":
    output = Path(sys.argv[1]).resolve()
    output.mkdir()
    build(output)
    observe(output)
