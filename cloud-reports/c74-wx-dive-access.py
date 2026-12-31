"""Linux isolation probes. Run from the checkout root with a fresh output directory."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

# Direct and transitive crate-local dependencies of each entry point.
modules = {
    "chcon": "argopt fs_win fsutil gnuhelp messages",
    "chgrp": "argopt fs_win fsutil gnuhelp chown",
    "chmod": "argopt fs_win fsutil modemap",
    "chown": "argopt fs_win fsutil",
    "chroot": "argopt canon fs_win fsutil gnuhelp messages",
    "getfacl": "argopt fs_win fsutil",
    "runcon": "argopt gnuhelp",
}

if len(sys.argv) != 2:
    sys.exit(f"usage: {sys.argv[0]} NEW_OUTPUT_DIRECTORY")
out = Path(sys.argv[1]).resolve()
out.mkdir()
os.environ["TMPDIR"] = str(out)
os.environ.pop("C74_SCRATCH_ROOT", None)
src = Path("rust2/crates/winux-cmds/src").resolve()
subprocess.run([
    "cargo", "build", "--locked", "--offline", "--manifest-path", "rust2/Cargo.toml",
    "-p", "winux-core", "--target-dir", out,
], check=True)


def run(label, *cmd):
    result = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    (out / f"{label}.log").write_text(result.stdout)
    lines = result.stdout.splitlines()
    message = next((s for s in lines if "error:" in s or "error[" in s or "test result:" in s), "")
    print(label, result.returncode, message, flush=True)
    return result.returncode == 0


def smoke(name, *args, root=False):
    with tempfile.TemporaryDirectory(dir=out) as tmp:
        f = Path(tmp) / "f"
        f.touch(mode=0o600)
        (Path(tmp) / "ref").touch()
        (Path(tmp) / "jail").mkdir()
        (Path(tmp) / "dangling").symlink_to("missing")
        env = os.environ.copy()
        if root:
            env["C74_SCRATCH_ROOT"] = "1"
        result = subprocess.run([out / name, *args], cwd=tmp, env=env,
                                capture_output=True, text=True, timeout=10)
        st = f.stat()
        print(name, args, result.returncode, repr(result.stdout), repr(result.stderr),
              f"f={st.st_uid}:{st.st_gid} {st.st_mode & 0o7777:04o}")


# Replay the applet side only, with individual scratch fixtures. Never
# run a TSV setup as shell code, target / recursively or simulate icacls.
def replay(name):
    results = {}
    for line in Path(f"rust2/gate/cases/{name}.tsv").read_text().splitlines():
        if not line or line.startswith("#"):
            continue
        case, _, setup, env, stdin, *args = line.split("\t")
        if case in {"cg15-preserve-root", "gf20-acl-modified"}:
            continue
        if env or stdin:
            raise ValueError(f"unsupported environment or stdin in {case}")
        args = ["" if a == "@EMPTY@" else a for a in args]
        if name in {"chmod", "chown", "chgrp"} and any(
            Path(a).is_absolute() or ".." in Path(a).parts for a in args
        ):
            raise ValueError(f"outside scratch directory in {case}")
        with tempfile.TemporaryDirectory(dir=out) as tmp:
            for step in filter(None, setup.split("; ")):
                words = step.split()
                path = Path(tmp) / words[-1]
                if not path.resolve().is_relative_to(tmp):
                    raise ValueError(step)
                match words:
                    case ["touch", _]:
                        path.touch()
                    case ["mkdir", _] | ["mkdir", "-p", _]:
                        path.mkdir(parents=True)
                    case ["printf", data, ">", _]:
                        path.write_text(data)
                    case ["ln", "-s", target, _]:
                        path.symlink_to(target)
                    case _:
                        raise ValueError(step)
            result = subprocess.run([out / name, *args], cwd=tmp, capture_output=True,
                                    text=True, timeout=10, stdin=subprocess.DEVNULL)
            results[case] = [result.returncode, result.stdout, result.stderr]
    (out / f"{name}-cases.json").write_text(json.dumps(results, indent=2))
    print(name, len(results), "TSV invocations")


build_errors = []
for name, deps in modules.items():
    cpp = ["g++", "-std=c++23", "-fmodules-ts", "-Isrc", "-Itests", "-c"]
    run(name + "-wrapper", *cpp, f"src/commands/{name}.cpp", "-o", out / f"{name}.o")
    run(name + "-unit", *cpp, f"tests/unit/{name}/{name}_unit_test.cpp",
        "-o", out / f"{name}-unit.o")

    root = out / f"probe_{name}.rs"
    root.write_text("".join(
        f'#[path = {json.dumps(str(src / (m + ".rs")))}] pub mod {m};\n'
        for m in [*deps.split(), name]
    ) + """
fn main() {
    let mut env = winux_core::MapEnv::new();
    if std::env::var_os("C74_SCRATCH_ROOT").is_some() {
        env.set("__RUBASH_SHELL_ROOT", std::env::current_dir().unwrap().to_str().unwrap());
    }
    let ctx = winux_core::Ctx::new(std::env::current_dir().unwrap(), &env);
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let (mut i, mut o, mut e) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = winux_core::Io::new(&mut i, &mut o, &mut e);
    let code = APPLET::APPLET_cmd(&args, &mut io, &ctx).unwrap();
    std::process::exit(code as i32);
}
""".replace("APPLET", name))
    rust = ["rustc", "--edition=2021", "--extern",
            f"winux_core={out}/debug/libwinux_core.rlib", root]
    built = run(name + "-build", *rust, "-o", out / name)
    tests = out / f"{name}-tests"
    if run(name + "-test-build", *rust, "--test", "-o", tests):
        run(name + "-tests", tests, f"{name}::tests::", "--test-threads=1")
    else:
        build_errors.append(name + "-tests")
    if built:
        replay(name)
    else:
        build_errors.append(name)

if build_errors:
    sys.exit(f"failed Rust builds: {build_errors}")

smoke("chcon", "u:r:t:s0", "f")
smoke("chcon", "-t", "user_t", "f")
smoke("chcon", "--reference=ref", "f")
for name in ["chgrp", "chown"]:
    smoke(name, "-v", "--reference=ref", "f")
    smoke(name, "-h", "-v", "--reference=ref", "dangling")
    smoke(name, "root", "f")
    smoke(name, "0", "f")
    smoke(name, "--preserve-root", "-R", "0", ".", root=True)
smoke("chmod", "--preserve-root", "-R", "755", ".", root=True)
smoke("chmod", "-v", "755", "f")
smoke("chroot", "jail", "true")
smoke("getfacl", "f")
smoke("getfacl", "-n", "f")
smoke("runcon")
smoke("runcon", "u:r:t:s0", "true")
