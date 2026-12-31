"""Linux probes for the paths dossier. Run at the repo root with a fresh output path."""
from pathlib import Path
import os
import subprocess
import sys

if len(sys.argv) != 2:
    sys.exit("usage: python3 cloud-reports/c69-isolate.py NEW_OUTPUT_DIRECTORY")

root = Path.cwd()
src = root / "rust2/crates/winux-cmds/src"
out = Path(sys.argv[1]).resolve()
out.mkdir(parents=True)
os.environ.update(LC_ALL="C", WINUXCMD_PRODUCT_VERSION=(root / "PROJECT_VERSION").read_text().strip())
rust = ["rustc", "--edition=2021"]
core = out / "libwinux_core.rlib"
subprocess.run(rust + ["--crate-name", "winux_core", "--crate-type=rlib",
                       "rust2/crates/winux-core/src/lib.rs", "-o", core], check=True)
rust += ["--extern", f"winux_core={core}"]

# Keep the real run/lookup boundary (including for cat's dispatch tests).
lib = (src / "lib.rs").read_text()
imports = lib[lib.index("use std::ffi::OsString;"):lib.index("\n", lib.index("static REGISTRY:")) + 1]
dispatch = lib[lib.index("];\n\n/// Every library command"):]
listing = "glob gnuhelp modemap"
deps = {
    "digestsum": "digest gnuhelp", "cat": "ls " + listing,
    "cksum": "b64core digest gnuhelp", "dir": "ls " + listing,
    "fmt": "", "fold": "", "head": "glob gnuhelp", "ls": listing,
    "mktemp": "gnuhelp", "paste": "", "realpath": "canon messages",
    "rmdir": "messages", "sort": "glob gnuhelp col_unicode",
    "tail": "head glob gnuhelp", "uniq": "glob", "updatedb": "",
}
applets = ("b2sum cat cksum dir fmt fold head ls md5sum mktemp paste realpath "
           "rmdir sha1sum sort tail uniq updatedb vdir").split()
host = """
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ctx = Ctx::new(std::env::current_dir().unwrap(), &winux_core::ProcessEnv);
    let (mut i, mut o, mut e) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = Io::new(&mut i, &mut o, &mut e);
    let rc = run(REGISTRY[0].0, &args, &mut io, &ctx).unwrap().status();
    std::process::exit(rc as i32);
}
"""


def record(log, cmd, cwd):
    result = subprocess.run(cmd, cwd=cwd, stdin=subprocess.DEVNULL, timeout=90,
                            stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    log.write_bytes(result.stdout)
    lines = result.stdout.decode(errors="replace").splitlines()
    status = next((s for s in lines if s.startswith(("test result:", "error:", "error["))
                   or "fatal error:" in s), "")
    print(log.parent.name, log.name, result.returncode, status, flush=True)
    with (out / "status.tsv").open("a") as f:
        print(log.parent.name, log.name, result.returncode, status, sep="\t", file=f)
    return result.returncode == 0


def paths(app, work):
    # Supply a real name containing a literal colon. No shell or external oracle.
    here = work / "fixtures"
    here.mkdir()
    name = "a:b"
    target = here / name
    args = [name]
    if app in ("ls", "dir", "vdir"):
        (target / "sub").mkdir(parents=True)
        (target / "sub/leaf").write_text("data\n")
        args = ["-1R", name]
    elif app in ("rmdir", "mktemp", "updatedb"):
        target.mkdir()
        if app == "mktemp":
            args = ["-p", name, "probeXXXXXX"]
        if app == "updatedb":
            (target / "leaf").touch()
            args = ["-d", name, "-o", "out.db"]
    else:
        target.write_text("b\na\n")
        if app == "realpath":
            args = ["-e", name]
        else:
            record(work / "null.log", [work / "app", "/dev/null"], here)
    record(work / "colon.log", [work / "app", *args], here)
    if app in ("cat", "head", "sort", "tail", "uniq", "ls", "dir", "vdir"):
        (here / "data:dir").mkdir()
        (here / "data:dir/in.txt").write_text("ok\n")
        record(work / "glob.log", ["env", "WINUX_SHELL_GLOB=native", work / "app",
                                  "data:dir/*.txt"], here)
    if app in ("fmt", "fold", "paste", "b2sum", "md5sum", "sha1sum"):
        (here / "dir").mkdir()
        record(work / "directory.log", [work / "app", "dir/.."], here)


for app in applets:
    work = out / app
    work.mkdir()
    record(work / "cpp.log", ["g++", "-std=c++23", "-fmodules-ts", "-Isrc", "-c",
                              f"src/commands/{app}.cpp", "-o", work / "wrapper.o"], root)
    record(work / "cpp-test.log", ["g++", "-std=c++23", "-fmodules-ts", "-Isrc", "-Itests",
                                   "-Itests/framework", "-c", f"tests/unit/{app}/{app}_unit_test.cpp",
                                   "-o", work / "test.o"], root)
    row = next(s for s in lib.splitlines() if s.startswith(f'    ("{app}",'))
    module = row.split()[1].split("::")[0]
    modules = [module, "fs_win"] + deps[module].split()
    if module not in ("dir", "ls"):
        modules += ["argopt", "fsutil"]
    elif "crate::fsutil::" in (src / "ls.rs").read_text():
        modules.append("fsutil")
    for name in modules + ["wincon"]:
        (work / f"{name}.rs").symlink_to(src / f"{name}.rs")
        if (src / name).is_dir():
            (work / name).symlink_to(src / name)
    code = "".join(f"pub mod {m};\n" for m in modules) + imports + row + "\n" + dispatch
    (work / "isolated.rs").write_text(code + host)
    if record(work / "build.log", rust + ["isolated.rs", "-o", "app"], work):
        paths(app, work)
    if record(work / "test-build.log", rust + ["--test", "isolated.rs", "-o", "unit"], work):
        record(work / "tests.log", ["./unit", module + "::", "--test-threads=1"], work)
        if app == "cat":
            record(work / "shared.log", ["./unit", "fsutil::", "fs_win::", "glob::",
                                         "--test-threads=1"], work)
    # The real library root declares wincon unconditionally. Measure its
    # incremental link cost separately from the Linux dependency closure.
    (work / "console.rs").write_text("pub mod wincon;\n" + code + host)
    if record(work / "console-build.log", rust + ["--test", "console.rs", "-o", "console"], work):
        record(work / "console-tests.log", ["./console", module + "::", "--test-threads=1"], work)
