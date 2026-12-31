"""Compile the direct gate path for just the text applets on Linux.

The full workspace also pulls in Windows-only commands. Generate the two
crate roots in a scratch directory. No applet or helper is copied or edited.
"""
import argparse
import os
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CRATES = ROOT / "rust2/crates"
SRC = CRATES / "winux-cmds/src"
GNU = "cut fold fmt nl pr tac join comm ptx tsort".split()
UTIL = "rev column col".split()
HELPERS = "argopt bre col_unicode date fs_win fsutil glob gnuhelp messages".split()


def build(out):
    out = out.resolve()
    os.environ["WINUXCMD_PRODUCT_VERSION"] = (ROOT / "PROJECT_VERSION").read_text().strip()
    out.mkdir(parents=True, exist_ok=True)
    lib = (SRC / "lib.rs").read_text()
    registry = lib[lib.index("use std::ffi::OsString;"):]
    # Keep the real lookup, run and registration lines, except unrelated commands.
    rows = re.findall(r'^    \("([^"]+)", .*$', registry, flags=re.M)
    assert all(rows.count(name) == 1 for name in GNU + UTIL)
    modules = [f'#[path = "{SRC / (name + ".rs")}"] pub mod {name};'
               for name in GNU + UTIL + HELPERS]
    selected = [line for line in registry.splitlines()
                if not line.startswith('    ("') or line.split('"')[1] in GNU + UTIL]
    (out / "lib.rs").write_text("\n".join(modules + selected) + "\n")

    host = (CRATES / "winuxcmd-driver/src/main.rs").read_text()
    preamble = host[:host.index("fn main()")]
    direct = host[host.index("fn run_direct("):host.index("fn c_string(")]
    main = """
fn main() {
    let argv: Vec<_> = std::env::args_os().skip(1).collect();
    std::process::exit(run_direct(&argv));
}
"""
    (out / "main.rs").write_text(
        re.sub("^use winuxcmd_ffi::.*$", "", preamble, flags=re.M) + direct + main)

    def compile_rs(name, src, *deps, binary=False, flags=()):
        args = ["rustc", "--edition=2021", "--crate-name", name,
                "--crate-type", "bin" if binary else "rlib", "-L", str(out),
                "--out-dir", str(out), *flags]
        for dep in deps:
            args += ["--extern", f"{dep}={out}/lib{dep}.rlib"]
        subprocess.run([*args, str(src)], check=True)

    compile_rs("winux_core", CRATES / "winux-core/src/lib.rs")
    compile_rs("winux_regex", CRATES / "winux-regex/src/lib.rs",
               flags=("--cfg", 'feature="fast-path"'))
    compile_rs("winux_cmds", out / "lib.rs", "winux_core", "winux_regex")
    compile_rs("text_driver", out / "main.rs", "winux_cmds", "winux_core",
               binary=True, flags=("-A", "unused_imports"))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path)
    build(parser.parse_args().out)
