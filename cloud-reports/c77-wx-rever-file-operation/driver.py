"""Build only a Linux probe executable in an empty scratch directory."""

import json
import os
from pathlib import Path
import re
import subprocess
import sys

APPLETS = "cp mv rm ln install mkdir rmdir touch stat readlink realpath shred truncate dd".split()
HELPERS = "argopt canon date fs_win fsutil glob gnuhelp ls messages modemap".split()
CRATES = Path(__file__).resolve().parents[2] / "rust2/crates"

# install's optional external strip launcher imports Windows process extensions.
# No probe uses --strip. Make any entry to this path fatal to the experiment.
GUARD = """
mod childproc {
    pub enum ChildResolve { Found(()), Other }
    pub fn resolve_child(_: &str, _: &winux_core::Ctx) -> ChildResolve {
        std::process::abort()
    }
    pub fn build_child_command(_: &(), _: &[String], _: &winux_core::Ctx)
        -> std::process::Command { std::process::abort() }
}
"""


def build(root):
    src = root / "src"
    src.mkdir(parents=True)
    cmds = CRATES / "winux-cmds/src"
    for name in APPLETS + HELPERS:
        for path in (cmds / (name + ".rs"), cmds / name):
            if path.exists():
                (src / path.name).symlink_to(path)

    lib = (cmds / "lib.rs").read_text()
    declarations = "".join(f"pub mod {m};\n" for m in APPLETS + HELPERS)
    start = lib.index("use std::ffi::OsString;")
    first = lib.index("\n", lib.index("static REGISTRY:")) + 1
    end = lib.index("];", first)
    rows = [row for row in lib[first:end].splitlines(keepends=True)
            if (m := re.match(r'\s*\("([^"]+)",', row)) and m[1] in APPLETS]
    assert len(rows) == len(APPLETS)
    (src / "lib.rs").write_text(declarations + GUARD + lib[start:first] + "".join(rows) + lib[end:])

    # Use the actual ProcessHost and run_direct. Omit ABI and memory-report switches.
    cli = (CRATES / "winuxcmd-driver/src/main.rs").read_text()
    host = cli[cli.index("struct ProcessHost;"):cli.index("fn main()")]
    direct = cli[cli.index("fn run_direct("):cli.index("fn c_string(")]
    (src / "main.rs").write_text("""
use std::io::Write;
use winux_cmds::fs_win::FileTime;
use winux_core::host::HostServices;
use winux_core::{Ctx, Io, ProcessEnv, StdinMeta, StdioMeta};
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(run_direct(&args));
}
""" + host + direct)
    (root / "Cargo.toml").write_text(f"""
[workspace]
[package]
name = "wx-file-probe"
version = "0.0.0"
edition = "2021"
[lib]
name = "winux_cmds"
[dependencies]
winux-core = {{ path = {json.dumps(str(CRATES / 'winux-core'))} }}
""")
    # truncate -o alone calls these Win32 functions. Supply abort-only symbols
    # so the Linux linker can build the binary without emulating any filesystem.
    (root / "guard.c").write_text("""
#include <stdint.h>
#include <stdlib.h>
int GetVolumePathNameW(const uint16_t *p, uint16_t *q, uint32_t n) { abort(); }
int GetDiskFreeSpaceW(const uint16_t *p, uint32_t *a, uint32_t *b,
                      uint32_t *c, uint32_t *d) { abort(); }
""")
    subprocess.run(["cc", "-c", "guard.c"], cwd=root, check=True)
    subprocess.run(["ar", "rcs", "libkernel32.a", "guard.o"], cwd=root, check=True)
    subprocess.run(["cargo", "build", "--offline"], cwd=root, check=True,
                   env={**os.environ, "LIBRARY_PATH": str(root)})
    print(root / "target/debug/wx-file-probe")


if __name__ == "__main__":
    build(Path(sys.argv[1]).resolve())
