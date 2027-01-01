#!/usr/bin/env python3
"""Compare Linux who selection with GNU, including the unfiltered parser control.

Run with --driver target/debug/winuxcmd-driver --gnu /path/to/gnu-9.4/who.
Each invocation gets its own directory and file. Default-file checks are
opt-in because they depend on the host's login and boot records.
"""

import argparse
import os
from pathlib import Path
import struct
import subprocess
import tempfile


# glibc x86-64 <utmp.h>: type, pid, line, id, user, host, exit status,
# session, timeval, address, reserved. The on-disk timeval uses two int32s.
UTMP = struct.Struct("<h2xi32s4s32s256shhiii16x20x")
RUN_LVL, BOOT_TIME = 1, 2
INIT_PROCESS, LOGIN_PROCESS, USER_PROCESS, DEAD_PROCESS = 5, 6, 7, 8


def record(kind, minute, pid, line, ident, user=b"", host=b"", term=0, code=0):
    return UTMP.pack(kind, pid, line, ident, user, host, term, code,
                     0, 1704067200 + minute * 60, 0)


def fixtures():
    alice = record(USER_PROCESS, 4, 103, b"pts/995", b"p3", b"alice", b"one.test")
    mixed = b"".join([
        record(BOOT_TIME, 0, 0, b"~", b"~~", b"reboot"),
        record(RUN_LVL, 1, (ord("3") << 8) | ord("5"), b"~", b"~~", b"runlevel"),
        record(INIT_PROCESS, 2, 101, b"ttyX1", b"i1"),
        record(LOGIN_PROCESS, 3, 102, b"ttyX2", b"l2", b"LOGIN"),
        alice,
        record(DEAD_PROCESS, 5, 104, b"ttyX4", b"d4", term=9, code=3),
        record(USER_PROCESS, 6, 105, b"ttyX5", b"u5", b"bob"),
    ])
    return {
        "user": alice,
        "mixed": mixed,
        "empty": b"",
        "partial": mixed[:UTMP.size - 1],
        "tail": mixed[:-1],
    }


def invoke(command, option, data):
    with tempfile.TemporaryDirectory() as directory:
        args = command + ([option] if option else [])
        if data is not None:
            (Path(directory) / "utmp").write_bytes(data)
            args.append("utmp")
        result = subprocess.run(
            args, cwd=directory, stdin=subprocess.DEVNULL, capture_output=True,
            env={"LC_ALL": "C", "TZ": "UTC"}, timeout=10,
        )
        return result.returncode, result.stdout, result.stderr


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--driver", type=Path, required=True)
    parser.add_argument("--gnu", type=Path, default=Path("/usr/bin/who"))
    parser.add_argument("--include-default", action="store_true")
    args = parser.parse_args()
    if os.uname().sysname != "Linux" or os.uname().machine != "x86_64":
        parser.error("the fixture requires Linux x86-64")
    gnu = [args.gnu.resolve(strict=True)]
    driver = [args.driver.resolve(strict=True), "who"]
    print(subprocess.check_output(gnu + ["--version"]).splitlines()[0].decode())
    inputs = fixtures()
    control = invoke(gnu, "-q", inputs["mixed"])
    if control != (0, b"alice bob\n# users=2\n", b""):
        parser.error(f"GNU who did not read both fixture sessions: {control!r}")
    if args.include_default:
        inputs["default"] = None
    options = [
        "", "-u", "-q", "-a", "-b", "-d", "-p", "-l", "-r", "-t",
        "--all", "--boot", "--dead", "--process", "--login", "--runlevel", "--time",
        "-bdpl", "-bdlprtTu", "-aH", "-bH", "-dH", "-pH", "-lH", "-rH", "-tH",
        "-ub", "-as", "-qa",
    ]
    failures = 0
    for name, data in inputs.items():
        for option in options:
            label = f"{name} {option or 'plain'}"
            for attempt in range(1, 4):
                expected = invoke(gnu, option, data)
                actual = invoke(driver, option, data)
                if actual != expected:
                    failures += 1
                    print(f"FAIL {label} run {attempt} GNU={expected!r} driver={actual!r}")
    print(f"{failures} mismatches in {len(inputs) * len(options) * 3} comparisons")
    return int(failures != 0)


if __name__ == "__main__":
    raise SystemExit(main())
