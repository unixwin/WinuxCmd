"""Assemble just the direct differential gate in a temporary Linux crate."""
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

APPLETS = (
    "date seq expr factor sleep yes true false echo printf printenv env "
    "dirname basename pathchk namei head tail uniq sort"
).split()
CRATES = Path(__file__).resolve().parents[2] / "rust2/crates"


def build(work):
    src = CRATES / "winux-cmds/src"
    lib = (src / "lib.rs").read_text()
    registry, end = lib.split("static REGISTRY: &[(&str, CmdFn)] = &[")
    entries, api = end.split("\n];", 1)
    rows = []
    modules = set("argopt fs_win fsutil glob gnuhelp messages ls modemap col_unicode".split())
    for name in APPLETS:
        row, = re.findall(rf'^    \("{name}", (\w+)::(\w+)\),$', entries, re.M)
        modules.add(row[0])
        rows.append(f'    ("{name}", {row[0]}::{row[1]}),')
    # The applets and shared helpers are source symlinks, including tail's submodules.
    for mod in modules:
        (work / f"{mod}.rs").symlink_to(src / f"{mod}.rs")
    (work / "tail").symlink_to(src / "tail", target_is_directory=True)

    # env imports the resolver, but these probes never execute a child. Leave out
    # the independent Windows-only batch/spawn helpers after quote_windows_arg.
    child, _ = (src / "childproc.rs").read_text().split("/// The COMSPEC route (")
    (work / "childproc.rs").write_text(
        child.replace("use std::os::windows::process::CommandExt as _;", "")
    )
    imports = registry[registry.index("use std::ffi::OsString;"):]
    (work / "lib.rs").write_text(
        "".join(f"pub mod {m};\n" for m in sorted(modules | {"childproc"}))
        + imports + "static REGISTRY: &[(&str, CmdFn)] = &[\n"
        + "\n".join(rows) + "\n];" + api
    )
    # Use the gate's ProcessHost and run_direct verbatim. No ABI or memory flags.
    driver = (CRATES / "winuxcmd-driver/src/main.rs").read_text()
    host = driver[:driver.index("fn main() {")]
    direct = driver[driver.index("fn run_direct("):driver.index("fn c_string(")]
    (work / "main.rs").write_text(
        re.sub(r"^use winuxcmd_ffi::.*$", "", host, flags=re.M)
        + direct + """
fn main() {
    let argv: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(run_direct(&argv));
}
"""
    )
    (work / "Cargo.toml").write_text(f"""
[package]
name = "c79-driver"
version = "0.1.0"
edition = "2021"

[lib]
name = "winux_cmds"
path = "lib.rs"

[[bin]]
name = "c79-driver"
path = "main.rs"

[dependencies]
winux-core = {{ path = "{CRATES / 'winux-core'}" }}
winux-regex = {{ path = "{CRATES / 'winux-regex'}" }}
""")
    cargo = shutil.which("cargo") or Path.home() / ".cargo/bin/cargo"
    subprocess.run([cargo, "build", "--offline", "--target-dir", work / "target"],
                   cwd=work, check=True)
    return work / "target/debug/c79-driver"


if __name__ == "__main__":
    dest = Path(sys.argv[1]).resolve()
    with tempfile.TemporaryDirectory(dir=dest.parent) as tmp:
        shutil.copy2(build(Path(tmp)), dest)
