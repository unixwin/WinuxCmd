"""Run from a WinuxCmd checkout in a VS developer prompt. See README.md."""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

def run(*args, cwd=None, capture=False):
    print("+", subprocess.list2cmdline(list(map(str,args))), flush=True)
    return subprocess.run(args, cwd=cwd, check=True, stdout=subprocess.PIPE if capture else None,
                          text=True, encoding="utf-8", errors="replace").stdout

def norm(s):
    return s.replace("\\", "/").lower()

def inspect(build):
    # Match references even in LINK_LIBRARIES, where Ninja may have no input edge.
    manifest = norm((build / "build.ninja").read_text(encoding="utf-8", errors="replace"))
    pattern = r"cmakefiles/[^\s\"'|]*?synth_\d+\.dir/[^\s\"'|]*?std\.compat\.ixx\.obj(?![.\w-])"
    refs = set(re.findall(pattern, manifest))
    producers = set()
    for line in run("ninja", "-t", "targets", "all", cwd=build, capture=True).splitlines():
        path, _, rule = line.rpartition(": ")
        if norm(path).endswith("/std.compat.ixx.obj"):
            print("OUTPUT", path, rule)
            if rule.startswith("CXX_COMPILER"):
                producers.add(norm(path))
    if not refs:
        print("INCONCLUSIVE: no recognized synth std.compat.ixx.obj paths")
        return 2
    missing = refs - producers
    for path in sorted(missing):
        print("MISSING CXX_COMPILER", path)
    print("referenced paths", len(refs), "missing", len(missing))
    return 1 if missing else 0

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--inspect", type=Path, help="existing single-config Ninja build directory")
    p.add_argument("--arch", choices=["x64","arm64"], default="x64")
    p.add_argument("--edition", choices=["default","full"], default="default")
    p.add_argument("--link", action="store_true", help="also build winuxcmd after graph check")
    a = p.parse_args()
    if a.inspect:
        if a.link:
            p.error("--link requires fresh configure")
        return inspect(a.inspect)
    if os.name != "nt" or os.getenv("VSCMD_ARG_TGT_ARCH","").lower() != a.arch:
        p.error("use vcvarsall.bat x64 or x64_arm64 matching --arch")
    if not Path("cmake/enable_import_std.cmake").is_file():
        p.error("run from WinuxCmd root")
    version = run("cmake","--version",capture=True).splitlines()[0]
    print(version, os.getenv("VCToolsVersion"))
    if tuple(map(int,version.split()[2].split(".")[:2])) < (4,5):
        p.error("requires unpinned CMake >=4.5")
    build = Path(tempfile.mkdtemp(prefix="winux1865-"))
    print("Retained build directory", build)
    tests = "ON" if (a.arch,a.edition)==("x64","default") else "OFF"
    run("cmake","-S",".","-B",build,"-G","Ninja","-DCMAKE_BUILD_TYPE=Release",
        f"-DCMAKE_C_COMPILER_TARGET={a.arch}",f"-DCMAKE_CXX_COMPILER_TARGET={a.arch}",
        f"-DWINUXCMD_PACKAGE_ARCH={a.arch}",f"-DWINUXCMD_PACKAGE_EDITION={a.edition}",
        "-DWINUXCMD_ENABLE_RUST2=ON","-DBUILD_MODE=RELEASE","-DUSE_STATIC_CRT=ON",
        f"-DENABLE_TESTS={tests}","-DCMAKE_CXX_STANDARD=23","-DCMAKE_CXX_STANDARD_REQUIRED=ON",
        "-DCMAKE_CXX_FLAGS=/std:c++latest /EHsc")
    rc = inspect(build)
    if rc == 0 and a.link:
        run("cmake","--build",build,"--config","Release","--target","winuxcmd")
    return rc

if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.CalledProcessError) as exc:
        print(exc, file=sys.stderr)
        sys.exit(3)
