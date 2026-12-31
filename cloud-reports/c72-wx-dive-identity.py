"""Probe individual WinuxCmd identity modules from a checkout on Linux."""

import json
import os
from pathlib import Path
import subprocess
import sys

# One applet per crate. Include only real helper modules, including fsutil's
# dependency on fs_win. The C++ registration and test TUs are separate probes.
MODULES = {
    "arch": "argopt gnuhelp winsys",
    "getconf": "argopt winsys fsutil fs_win",
    "groups": "argopt gnuhelp winsys",
    "hostid": "argopt gnuhelp",
    "hostname": "argopt fsutil fs_win winsys",
    "id": "argopt gnuhelp winsys",
    "logname": "argopt gnuhelp messages winsys",
    "nproc": "argopt gnuhelp winsys",
    "pinky": "argopt gnuhelp fs_win winsys",
    "uname": "argopt gnuhelp winsys",
    "users": "argopt messages fsutil fs_win",
    "who": "argopt gnuhelp messages fsutil fs_win",  # winsys is cfg(windows) here
    "whoami": "argopt gnuhelp messages winsys",
}

# Read-only probes of the isolated commands. Record status and the two
# streams separately, including empty output and trailing newlines.
PROBES = {
    "getconf": ["ARG_MAX", "PATH_MAX .", "PAGESIZE", "_PHYS_PAGES", "_NPROCESSORS_ONLN"],
    "groups": ["agent", "root"],
    "id": ["-u", "-Gn", "root"],
    "nproc": ["--all"],
    "pinky": ["-l agent"],
    "uname": ["-a", "-m", "-n"],
    "who": ["-q", "-a"],
}

MAIN = """
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let ctx = winux_core::Ctx::new(std::env::current_dir().unwrap(), &winux_core::ProcessEnv);
    let (mut input, mut out, mut err) = (std::io::stdin(), std::io::stdout(), std::io::stderr());
    let mut io = winux_core::Io::new(&mut input, &mut out, &mut err);
    let result = winux_core::run_contained(APP::APP_cmd, &args, &mut io, &ctx);
    std::process::exit(result.status() as i32);
}
"""


def run(log, command):
    proc = subprocess.run(command, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    log.write_bytes(proc.stdout)
    if proc.returncode and not log.name.endswith(".test.log"):
        lines = proc.stdout.decode(errors="replace").splitlines()
        first = next((s for s in lines if "error" in s), lines[:1])
        print(log.name, first)
    return proc.returncode == 0


def main():
    if len(sys.argv) != 2:
        sys.exit(f"Usage: python3 {sys.argv[0]} NEW_OUTPUT_DIRECTORY")
    target = Path(sys.argv[1]).resolve()
    target.mkdir(parents=True, exist_ok=False)
    src = Path("rust2/crates/winux-cmds/src").resolve()
    for key in ("USERNAME", "COMPUTERNAME", "USERDOMAIN", "OMP_NUM_THREADS", "OMP_THREAD_LIMIT"):
        os.environ.pop(key, None)
    subprocess.run([
        "cargo", "build", "--manifest-path", "rust2/Cargo.toml", "-p", "winux-core",
        "--locked", "--offline", "--target-dir", target,
    ], check=True)
    core = target / "debug/libwinux_core.rlib"
    for app, helpers in MODULES.items():
        for suffix, source in [
            ("cpp", f"src/commands/{app}.cpp"),
            ("unit", f"tests/unit/{app}/{app}_unit_test.cpp"),
        ]:
            run(target / f"{app}.{suffix}.log", [
                "g++", "-std=c++23", "-fmodules-ts", "-Isrc", "-Itests", "-c", source,
                "-o", target / f"{app}.{suffix}.o",
            ])
        wrapper = target / f"{app}.rs"
        wrapper.write_text("".join(
            f'#[path = {json.dumps(str(src / (name + ".rs")))}] mod {name};\n'
            for name in [*helpers.split(), app]
        ) + MAIN.replace("APP", app))
        rust = ["rustc", "--edition=2021", "--extern", f"winux_core={core}", str(wrapper)]
        if run(target / f"{app}.build.log", rust + ["-o", target / app]):
            print(app, "linked")
            probes = []
            for args in ["", *PROBES.get(app, [])]:
                proc = subprocess.run([target / app, *args.split()], input=b"", capture_output=True)
                probes.append([args, proc.returncode, proc.stdout.decode(), proc.stderr.decode()])
            (target / f"{app}.json").write_text(json.dumps(probes, indent=2) + "\n")
        binary = target / f"{app}.test"
        if run(target / f"{app}.test-build.log", rust + ["--test", "-o", binary]):
            log = target / f"{app}.test.log"
            run(log, [binary, f"{app}::tests::", "--test-threads=1"])
            results = log.read_text().splitlines()
            summary = next(line for line in results if line.startswith("test result:"))
            print(app, summary, flush=True)


if __name__ == "__main__":
    main()
