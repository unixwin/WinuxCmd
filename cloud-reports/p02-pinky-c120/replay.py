"""Replay the published pinky inputs on Linux. Run from the repository root."""

import argparse
import json
from pathlib import Path
import struct
import subprocess
import tempfile

TABLE = "rust2/gate/cases/pinky.tsv"
WAVE5 = "9c9859f16119d596f2c16e2583e29be6c1524ed7"
C120 = "0e200a882b1c90c79486362a3424c930654fba8c"


def rows():
    def read(data):
        return [line.split("\t") for line in data.decode().splitlines()
                if line and not line.startswith("#")]

    original = read(subprocess.check_output(["git", "show", f"{WAVE5}:{TABLE}"]))
    family = [row for row in original if row[1] == "win"]
    table = Path(TABLE).read_bytes()
    if table != subprocess.check_output(["git", "show", f"{C120}:{TABLE}"]):
        raise ValueError("pinky table differs from C120")
    current = read(table)
    if len(family) != 10 or [row for row in current if row in family] != family:
        raise ValueError("expected the ten unchanged wave 5 win rows")
    for row in current:
        name, mode, setup, env, stdin, *args = row
        if setup or env or stdin:
            raise ValueError(f"unhandled fixture in {name}")
        yield name, mode, ["" if a == "@EMPTY@" else a for a in args], row in family


def observe(commands, args, cwd, env):
    # Pass literal words (including --, empty arguments and cmx) without a shell.
    results = {}
    for side, (binary, prefix) in commands.items():
        argv0 = str(binary) if prefix else "pinky"
        proc = subprocess.run(
            [argv0, *prefix, *args], executable=binary, input=b"", cwd=cwd,
            env=env, capture_output=True, timeout=10,
        )
        if proc.returncode not in (0, 1):
            raise RuntimeError(f"{side} {args} failed: {proc!r}")
        result = [
            proc.returncode,
            proc.stdout.decode("ascii"),
            proc.stderr.decode("ascii"),
        ]
        results[side] = "main" if result == results.get("main") else result
    return results


def fixture(directory, nss):
    # Linux x86-64 glibc struct utmpx. Three USER_PROCESS records at UTC midnight.
    record = struct.Struct("<h2xi32s4s32s256shhiii16x20x")
    with (directory / "sessions.utmp").open("wb") as file:
        for pid, user in enumerate((b"cmx", b"other", b"root"), 1):
            line = f"pts/9876{pid}".encode()
            file.write(record.pack(7, pid, line, b"tty", user, b"", 0, 0, 0, 1704067200, 0))

    # Only redirect libc's utmp file selection for the child processes.
    source = b"""
#define _GNU_SOURCE
#include <utmp.h>
#include <utmpx.h>
int utmpxname(const char *unused) { return utmpname("./sessions.utmp"); }
"""
    subprocess.run(["cc", "-shared", "-fPIC", "-x", "c", "-", "-o", "session.so"],
                   cwd=directory, input=source, check=True)
    (directory / "passwd").write_text("cmx:x:1000:1000:Dr. & Example,Room 42:cmx:/bin/sh\n")
    (directory / "group").write_text("cmx:x:1000:\n")
    (directory / "cmx").mkdir()
    (directory / "cmx/.project").write_text("test project\n")
    (directory / "cmx/.plan").write_text("test plan\n")
    return {
        "LC_ALL": "C", "TZ": "UTC",
        "LD_PRELOAD": f"{directory}/session.so:{nss}",
        "NSS_WRAPPER_PASSWD": str(directory / "passwd"),
        "NSS_WRAPPER_GROUP": str(directory / "group"),
    }


def check_fixture(gnu, cwd, env):
    # A dynamic loader can warn and continue if a preload fails. Refuse an
    # empty fixture even when pinky itself returns success.
    for args, marker in ((["-f"], b"pts/98761"), (["-l", "cmx"], b"Dr. Cmx Example")):
        output = subprocess.run(
            [gnu, *args], cwd=cwd, env=env, capture_output=True, check=True, timeout=10,
        )
        if output.stderr or marker not in output.stdout:
            raise RuntimeError(f"GNU fixture check failed: {output!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("main", "c120", "gnu94", "nss"):
        parser.add_argument(f"--{name}", type=Path, required=True)
    parser.add_argument("--drivers", action="store_true", help="both Rust hosts take an applet name")
    parser.add_argument("--all", action="store_true", help="include the other 25 TSV rows")
    options = parser.parse_args()
    prefix = ["pinky"] if options.drivers else []
    hosts = {
        "main": (options.main.resolve(strict=True), prefix),
        "c120": (options.c120.resolve(strict=True), prefix),
        "gnu94": (options.gnu94.resolve(strict=True), []),
    }
    gnu = hosts["gnu94"][0]
    version = subprocess.check_output([gnu, "--version"], env={"LC_ALL": "C"})
    if version.splitlines()[0] != b"pinky (GNU coreutils) 9.4":
        parser.error("expected GNU pinky 9.4")

    with tempfile.TemporaryDirectory() as tmp:
        cwd = Path(tmp)
        private = cwd / "private"
        private.mkdir()
        test_env = fixture(private, options.nss.resolve(strict=True))
        check_fixture(gnu, private, test_env)
        for name, mode, args, member in rows():
            if not member and not options.all:
                continue
            entry = {"id": name, "mode": mode, "argv": args}
            for locale in ("C.UTF-8", "C"):
                entry[locale] = observe(hosts, args, cwd, {"LC_ALL": locale})
            if member:
                entry["fixture"] = observe(hosts, args, private, test_env)
            print(json.dumps(entry))

        # Earlier account probes, independent of the numbered TSV rows.
        for args in (["-l", "agent"], ["-lhp", "root"], ["-lbhp", "nosuchuser99", "root"]):
            result = observe(hosts, args, cwd, {"LC_ALL": "C", "TZ": "UTC"})
            print(json.dumps({"control": args, "C": result}))


if __name__ == "__main__":
    main()
