"""From a WinuxCmd root, run with a fresh output directory outside the checkout."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path.cwd()
SRC = ROOT / "rust2/crates/winux-cmds/src"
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


def replay(outs):
    # Only for the reviewed tables at the dossier revision. Like run-gate.sh,
    # this opt-in step executes the checkout's shell setup snippets.
    for app in APPS:
        scores = [0] * len(outs)
        errors = [0] * len(outs)
        rows = 0
        table = Path("rust2/gate/cases", app + ".tsv")
        for raw in table.read_bytes().split(b"\n"):
            if not raw or raw.startswith(b"#"):
                continue
            case, mode, setup, overrides, stdin, *args = raw.split(b"\t")
            if mode not in (b"strict", b"exit"):
                continue
            assert not stdin.startswith(b"@"), "unhandled stdin token"
            rows += 1
            args = [b"" if a == b"@EMPTY@" else a for a in args]
            results = []
            for binary in [Path("/usr/bin") / app] + [p / app / "cmd" for p in outs]:
                with tempfile.TemporaryDirectory(dir=outs[0]) as d:
                    env = dict(PATH="/usr/bin:/bin", LANG="C.UTF-8", LC_ALL="C.UTF-8", PWD=d, HOME=d)
                    if setup:
                        subprocess.run(["/bin/bash", "--noprofile", "--norc", "-c", setup],
                                       cwd=d, env=env, check=True, timeout=10)
                    if overrides:
                        env.update(s.split("=", 1) for s in overrides.decode().split(","))
                    result = subprocess.run([app, *args], executable=binary, cwd=d, env=env,
                                            input=stdin, capture_output=True, timeout=10,
                                            start_new_session=True)
                    results.append((result.returncode, result.stdout, result.stderr))
            ref = results[0]
            for i, r in enumerate(results[1:]):
                match = r[0] == ref[0] and (mode == b"exit" or r[1] == ref[1])
                scores[i] += match
                errors[i] += r[2] != ref[2]
                if not match:
                    print("DIFF", case.decode(), outs[i].name, r[0], ref[0],
                          r[1][:65], ref[1][:65], ref[2][:90])
            if results[1][2] != results[2][2]:
                print("STDERR-CHANGE", case.decode(), results[1][2][:105],
                      results[2][2][:105], ref[2][:105])
        print("RESULT", app, rows, *scores, "stderr-mismatches", *errors, flush=True)


if len(sys.argv) == 4 and sys.argv[1] == "--replay":
    replay([Path(p).resolve() for p in sys.argv[2:]])
    sys.exit(0)
if len(sys.argv) != 2 or sys.argv[1].startswith("-"):
    sys.exit("Supply a fresh directory or --replay BEFORE AFTER")
OUT = Path(sys.argv[1]).resolve()
OUT.mkdir(parents=True)
ENV = dict(os.environ, LC_ALL="C", TMPDIR=str(OUT))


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
        target = work / "redirect"
        target.write_bytes(b"abc")
        with target.open("r+b") as fd:
            p = subprocess.run([d / "cmd", "-n", "0", "-z", "-x", "-"],
                               stdout=fd, cwd=work, env=ENV, timeout=5)
        print(app, "redirected stdout", p.returncode, target.read_bytes())
    elif app == "sync":
        call("NUL.txt")
        call("indir")
    elif app == "tee":
        call("/dev/zero", data=b"hi\n")
        call("/dev/null", data=b"hi\n")
        print(app, "NUL exists", (work / "NUL").exists())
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
