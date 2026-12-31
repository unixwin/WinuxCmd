"""Run from the WinuxCmd root with a fresh output directory.
Use --replay BEFORE AFTER on two such directories to compare TSV cases.
Collect diagnostics, including expected failures. No product or workspace build.
"""

import os
from pathlib import Path
import shlex
import shutil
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
            cmd = cpp + [f"src/commands/{app}.cpp", "-o", folder / f"{app}.o"]
            record(folder / f"{app}.cpp.log", cmd)
            unit = Path(f"tests/unit/{app}/{app}_unit_test.cpp")
            if unit.exists():
                cmd = cpp + ["-Itests", unit, "-o", folder / "unit.o"]
                record(folder / f"{app}.unit.cpp.log", cmd)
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

    with tempfile.TemporaryDirectory(dir=out) as tmp:
        wd = Path(tmp)
        for app in ("u2d", "unix2dos"):
            script = wd / "script"
            script.write_bytes(b"a\n")
            script.chmod(0o700)
            p = subprocess.run([out / f"run-{app}", "script"], cwd=wd,
                               capture_output=True, umask=0o022, timeout=5)
            print(app, "0700 ->", oct(script.stat().st_mode & 0o777), p.returncode)
        (wd / "dir").mkdir()
        (wd / "Dir").mkdir()
        (wd / "dir/tool").write_bytes(b"x")
        with (wd / "dir/tool").open("rb") as disk:
            for command in ("whereis -b -B Dir dir -f tool", "xxd -p -s -1"):
                app, *args = command.split()
                p = subprocess.run([out / f"run-{app}", *args], cwd=wd, stdin=disk,
                                   capture_output=True, timeout=5)
                print(command, p.returncode, p.stdout, p.stderr)


def fixture(wd, setup, before):
    # Only the setup forms used by this group. The two runs copy the same fixture.
    for part in setup.split(";"):
        words = shlex.split(part)
        if not words:
            continue
        if words[0] == "mkdir":
            for name in words[1:]:
                if name != "-p":
                    (wd / name).mkdir(parents=True, exist_ok=True)
        elif words[0] == "touch":
            (wd / words[1]).touch()
        elif words == ["rm", "-f", "f"]:
            (wd / "f").unlink()
        elif words == ["chmod", "444", "ro1"]:
            (wd / "ro1").chmod(0o444)
        elif words[0] in ("printf", "xxd") and words[2] == ">":
            cmd = "/usr/bin/printf" if words[0] == "printf" else before / "run-xxd"
            (wd / words[3]).write_bytes(subprocess.check_output([cmd, words[1]], cwd=wd))
        else:
            raise ValueError(part)


def replay(before, after):
    count = changes = 0
    for name in sorted(app for names, _ in MODULES.values() for app in names.split()):
        cases = Path("rust2/gate/cases") / f"{name}.tsv"
        if not cases.exists():
            continue
        total = 0
        for row in cases.read_text().splitlines():
            if not row or row.startswith("#"):
                continue
            key, _, setup, extra, stdin, *args = row.split("\t")
            args = ["" if arg == "@EMPTY@" else arg for arg in args]
            env = {"LC_ALL": "C.UTF-8", "PATH": "/usr/bin:/bin"}
            env.update(item.split("=", 1) for item in extra.split(",") if item)
            data = stdin.encode()
            if stdin.startswith("@ESC@"):
                data = subprocess.check_output(["/usr/bin/printf", "%b", stdin[5:]])
            with tempfile.TemporaryDirectory() as td:
                source = Path(td) / "fixture"
                source.mkdir()
                fixture(source, setup, before)
                results = []
                for side, root in enumerate((before, after)):
                    wd = shutil.copytree(source, Path(td) / str(side))
                    p = subprocess.run([root / f"run-{name}", *args], cwd=wd, env=env,
                                       input=data, capture_output=True, timeout=5)

                    def norm(buf):
                        return buf.replace(os.fsencode(wd), b"$cwd")

                    files = {f.relative_to(wd): norm(f.read_bytes())
                             for f in wd.rglob("*") if f.is_file()}
                    results.append((p.returncode, norm(p.stdout), norm(p.stderr), files))
                if results[0] != results[1]:
                    print("changed", name, key)
                    changes += 1
                if any(r[0] < 0 or r[0] == 125 for r in results):
                    print("check status", name, key)
                total += 1
        print(name, total)
        count += total
    print("total", count, "changed", changes)


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--replay":
        replay(Path(sys.argv[2]).resolve(), Path(sys.argv[3]).resolve())
        sys.exit()
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    output = Path(sys.argv[1]).resolve()
    output.mkdir()
    build(output)
    observe(output)
