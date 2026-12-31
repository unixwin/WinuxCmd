"""From a WinuxCmd root, run with a fresh output directory outside the checkout."""
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path.cwd()
SRC = ROOT / "rust2/crates/winux-cmds/src"
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir(parents=True)
ENV = dict(os.environ, LC_ALL="C", TMPDIR=str(OUT))
APPS = """pwd readlink reset rev seq sha224sum sha256sum sha384sum sha512sum
          shred shuf sleep strings sum sync tac tee""".split()
EXTRA = dict(
    pwd="", readlink="canon messages fsutil", reset="", rev="fsutil",
    seq="messages", digestsum="digest fsutil gnuhelp", shred="fsutil glob gnuhelp",
    shuf="fsutil gnuhelp messages", sleep="messages", strings="fsutil",
    sum="fsutil gnuhelp", sync="fsutil", tac="bre fsutil gnuhelp", tee="fsutil",
)
DRIVER = """
#[cfg(not(test))]
fn main() {
    use winux_core::{run_contained, Ctx, Io, ProcessEnv};
    let ctx = Ctx::new(std::env::current_dir().unwrap(), &ProcessEnv);
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let (mut input, mut out, mut err) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = Io::new(&mut input, &mut out, &mut err);
    let result = run_contained(MODULE::APPLET_cmd, &args, &mut io, &ctx);
    std::process::exit(result.status() as i32);
}
"""


def run(log, *cmd, cwd=ROOT):
    proc = subprocess.run(cmd, cwd=cwd, env=ENV, stdin=subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=90)
    log.write_bytes(proc.stdout)
    lines = proc.stdout.decode(errors="replace").splitlines()
    summary = next((x for x in lines if x.startswith("test result:") or
                    "error:" in x or x.startswith("error[")), "")
    print(log.relative_to(OUT), proc.returncode, summary, flush=True)
    return proc.returncode


def exercise(app, d):
    # No shell or product dispatcher. Keep writes inside a new scratch directory.
    work = d / "work"
    work.mkdir()
    (work / "indir").mkdir()
    (work / "NUL.txt").write_bytes(b"abcd\n")
    (work / "f").write_bytes(b"abc")
    (work / "symlink").symlink_to(r"a\b")

    def call(*args, data=b"", cwd=work):
        p = subprocess.run([d / "cmd", *args], input=data, capture_output=True,
                           cwd=cwd, timeout=5, env=dict(ENV, PWD=str(cwd)))
        print(app, args, p.returncode, p.stdout, p.stderr)

    if app == "pwd":
        sub = work / r"a\b"
        sub.mkdir()
        call("-P", cwd=sub)
    elif app == "readlink":
        call("symlink")
        call("-m", "/var/absent")
    elif app == "reset":
        call("-q", "vt100")
        call("-I")
    elif app == "seq":
        call("0", "0.5", "1")
    elif app == "sleep":
        call("0.0001")
    elif app == "shred":
        call("-n", "0", "-z", "-x", "NUL.txt")
        print(app, "NUL.txt after wipe", (work / "NUL.txt").read_bytes())
        call("-n", "0", "-z", "-x", "-")
    elif app == "sync":
        call("NUL.txt")
        call("indir")
    elif app == "tee":
        call("/dev/null", data=b"hi\n")
        print(app, "NUL exists", (work / "NUL").exists())
        call("/dev/zero", data=b"hi\n")
        call("NUL.txt", data=b"hi\n")
        print(app, "NUL.txt after tee", (work / "NUL.txt").read_bytes())
    else:
        call("indir")
        call("/dev/null")
        call("NUL.txt")
        if app.startswith("sha"):
            call("-c", "indir")
            call("f")


core = OUT / "target/debug/libwinux_core.rlib"
if run(OUT / "core.log", "cargo", "build", "--locked", "--offline", "--manifest-path",
       "rust2/Cargo.toml", "-p", "winux-core", "--target-dir", OUT / "target"):
    sys.exit(1)
rust = ["rustc", "--edition=2021", "--extern", f"winux_core={core}"]
cpp = ["g++", "-std=c++23", "-fmodules-ts", "-Isrc", "-c"]
# Two independent probes of dependencies included by the stock registry.
run(OUT / "childproc.log", *rust, "--crate-type=lib", SRC / "childproc.rs",
    "-o", OUT / "libchildproc.rlib")
run(OUT / "wincon.log", *rust, "--test", SRC / "wincon.rs", "-o", OUT / "wincon")

seen = set()
for app in APPS:
    d = OUT / app
    d.mkdir()
    run(d / "cpp.log", *cpp, f"src/commands/{app}.cpp", "-o", d / "shim.o")
    run(d / "unit-build.log", *cpp, "-Itests", f"tests/unit/{app}/{app}_unit_test.cpp",
        "-o", d / "unit.o")
    module = "digestsum" if app.startswith("sha") else app
    modules = [module, "argopt", *EXTRA[module].split()]
    if "fsutil" in modules:
        modules.append("fs_win")
    code = "".join(f'#[path = "{SRC}/{m}.rs"] pub mod {m};\n' for m in modules)
    harness = d / "probe.rs"
    harness.write_text(code + DRIVER.replace("MODULE", module).replace("APPLET", app))
    if not run(d / "build.log", *rust, harness, "-o", d / "cmd"):
        exercise(app, d)
    if not run(d / "test-build.log", *rust, harness, "--test", "-o", d / "tests"):
        for m in modules:
            if m == module or m not in seen:
                run(d / f"{m}.log", d / "tests", f"{m}::", "--test-threads=1", cwd=d)
                seen.add(m)
