#!/usr/bin/env python3
"""Replay the C119 FILE vectors, or capture a fresh pack in a new directory."""

import argparse
import json
from pathlib import Path
import platform
import struct
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent
ENV = {"LC_ALL": "C", "TZ": "UTC"}
# glibc Linux x86-64 struct utmp. ut_session and both timeval fields are
# 32 bits even on this 64-bit ABI. Zero the address and reserved bytes.
UTMP = struct.Struct("<h2xi32s4s32s256shhiIi16x20x")
EMPTY, RUN_LVL, BOOT_TIME, NEW_TIME, OLD_TIME = range(5)
INIT_PROCESS, LOGIN_PROCESS, USER_PROCESS, DEAD_PROCESS, ACCOUNTING = range(5, 10)

# Each spelling gets its own process and capture. The earlier C119 probe
# also exercised plain FILE, two user views, clusters and headings.
SELECTORS = {
    "-a": "--all",
    "-b": "--boot",
    "-d": "--dead",
    "-p": "--process",
    "-l": "--login",
    "-r": "--runlevel",
    "-t": "--time",
}
CONTROLS = (
    "", "-u", "-q", "-bdpl", "-bdlprtTu", "-aH", "-bH", "-dH", "-pH",
    "-lH", "-rH", "-tH", "-ub", "-as", "-qa",
)


def record(kind, minute, pid, line, ident, user=b"", host=b"", term=0, code=0):
    return UTMP.pack(
        kind, pid, line, ident, user, host, term, code, 0, 1704067200 + 60 * minute, 0
    )


def fixtures():
    # Preserve all five files from d824d9b7, including its exact truncations.
    alice = record(USER_PROCESS, 4, 103, b"pts/995", b"p3", b"alice", b"one.test")
    mixed = b"".join([
        record(BOOT_TIME, 0, 0, b"~", b"~~", b"reboot"),
        record(RUN_LVL, 1, ord("3") * 256 + ord("5"), b"~", b"~~", b"runlevel"),
        record(INIT_PROCESS, 2, 101, b"ttyX1", b"i1"),
        record(LOGIN_PROCESS, 3, 102, b"ttyX2", b"l2", b"LOGIN"),
        alice,
        record(DEAD_PROCESS, 5, 104, b"ttyX4", b"d4", term=9, code=3),
        record(USER_PROCESS, 6, 105, b"ttyX5", b"u5", b"bob"),
    ])
    complete = mixed + b"".join([
        record(OLD_TIME, 7, 0, b"|", b"|", b"date"),
        record(NEW_TIME, 8, 0, b"{", b"{", b"date"),
        record(USER_PROCESS, 9, 106, b"ttyX6", b"u6", b"alice"),
        record(USER_PROCESS, 10, 107, b"ttyX7", b"u7"),
        record(ACCOUNTING, 11, 108, b"ttyX8", b"u8", b"ignore"),
        record(EMPTY, 12, 109, b"ttyX9", b"u9", b"ignore"),
    ])
    # Repeated classes with deliberately decreasing timestamps, no users.
    events = b"".join([
        record(BOOT_TIME, 62, 0, b"~", b"~~", b"reboot"),
        record(RUN_LVL, 61, ord("N") * 256 + ord("3"), b"~", b"~~", b"runlevel"),
        record(NEW_TIME, 60, 0, b"{", b"{", b"date"),
        record(DEAD_PROCESS, 59, 76543, b"ttyGone", b"FULL", b"old", term=15, code=42),
        record(BOOT_TIME, 58, 0, b"~", b"~~", b"reboot"),
        record(RUN_LVL, 57, ord("2"), b"~", b"~~", b"runlevel"),
        record(NEW_TIME, 56, 0, b"{", b"{", b"date"),
        record(DEAD_PROCESS, 55, 321, b"ttyEnd", b"x"),
    ])
    return {
        "complete.utmp": complete,
        "events.utmp": events,
        "mixed.utmp": mixed,
        "user.utmp": alice,
        "empty.utmp": b"",
        "partial.utmp": mixed[:UTMP.size - 1],
        "tail.utmp": mixed[:-1],
        "garbage.utmp": b"garbage",
        "local.utmp": record(
            USER_PROCESS, 13, 110, b"ttyC119-local", b"test", b"abcdefghijklmnopqrstuvwxyz012345"
        ),
    }


def cases(files):
    for name in files:
        for short, long in SELECTORS.items():
            for flag in (short, long):
                yield "selectors", flag, [flag, name]
        for flag in CONTROLS:
            yield "controls", flag or "plain", [flag, name] if flag else [name]

    # Additional gate options with explicit files. --lookup gets no host,
    # so the capture never needs a name service.
    for flags in (
        "-H", "-H -u", "-w", "-T", "-m", "--writable", "-s", "--message", "-H -q", "-m -q"
    ):
        yield "controls", flags, [*flags.split(), "complete.utmp"]
    yield "controls", "--lookup", ["--lookup", "local.utmp"]


def run(command, args, files):
    name = args[-1]
    with tempfile.TemporaryDirectory() as cwd:
        (Path(cwd) / name).write_bytes(files[name])
        result = subprocess.run(
            [*command, *args], cwd=cwd, env=ENV, stdin=subprocess.DEVNULL,
            capture_output=True, timeout=10,
        )
    return result.returncode, result.stdout, result.stderr


def snapshot_name(flag):
    return SELECTORS.get(flag, flag).removeprefix("--") + ".stdout"


def capture(directory, command, files):
    version = subprocess.check_output([*command, "--version"], env=ENV).splitlines()[0]
    if version != b"who (GNU coreutils) 9.4":
        raise SystemExit(f"capture requires GNU who 9.4, got {version!r}")
    count = run(command, ["-q", "complete.utmp"], files)
    if count != (0, b"alice bob alice\n# users=3\n", b""):
        raise SystemExit("GNU who did not read all three fixture sessions")

    rows = {"selectors": [], "controls": []}
    outputs = {}
    for group, key, args in cases(files):
        status, out, err = run(command, args, files)
        if status or err:
            raise SystemExit(f"unexpected oracle result for {args}: {status}, {err!r}")
        if group == "selectors" and args[-1] == "complete.utmp":
            filename = snapshot_name(key)
            if not out or outputs.setdefault(filename, out) != out:
                raise SystemExit(f"empty selection or alias mismatch for {key}")
        rows[group].append(json.dumps({
            "id": key, "argv": args, "exit": status,
            "stdout": out.decode("ascii"), "stderr": err.decode("ascii"),
        }))

    directory.mkdir()
    for subdir, contents in [("fixtures", files), ("stdout", outputs)]:
        (directory / subdir).mkdir()
        for name, data in contents.items():
            (directory / subdir / name).write_bytes(data)
    for group, lines in rows.items():
        (directory / f"{group}.jsonl").write_bytes(("\n".join(lines) + "\n").encode("ascii"))


def verify(directory, command, files, selectors_only):
    for name, data in files.items():
        if (directory / "fixtures" / name).read_bytes() != data:
            raise SystemExit(f"fixture differs from its definition: {name}")
    rows = {}
    for group in ("selectors", "controls"):
        lines = (directory / f"{group}.jsonl").read_bytes().splitlines()
        rows[group] = map(json.loads, lines)

    failed = total = 0
    for group, key, args in cases(files):
        row = next(rows[group], None)
        if not row or row["id"] != key or row["argv"] != args:
            raise SystemExit(f"missing or misplaced {group} row for {args}")
        expected = row["exit"], row["stdout"].encode("ascii"), row["stderr"].encode("ascii")
        if group == "selectors" and args[-1] == "complete.utmp":
            filename = snapshot_name(key)
            if expected[1] != (directory / "stdout" / filename).read_bytes():
                raise SystemExit(f"raw stdout disagrees with {key}")
        if selectors_only and group == "controls":
            continue
        actual = run(command, args, files)
        total += 1
        if actual != expected:
            print(f"FAIL {args!r}\n  expected {expected!r}\n  observed {actual!r}")
            failed += 1
    if any(next(lines, None) is not None for lines in rows.values()):
        raise SystemExit("unexpected extra vector")
    print(f"{len(files)} fixtures, {total} comparisons, {failed} mismatches")
    return int(failed != 0)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    program = parser.add_mutually_exclusive_group()
    program.add_argument("--who", type=Path, help="standalone who (default /usr/bin/who)")
    program.add_argument("--driver", type=Path, help="invoke DRIVER who ...")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--selectors-only", action="store_true", help="run only the 14 C119 IDs")
    mode.add_argument("--capture", type=Path, metavar="NEW_DIR",
                      help="capture GNU 9.4 results outside the committed pack")
    args = parser.parse_args()
    if args.capture and args.driver:
        parser.error("capture requires a standalone GNU who")
    if args.capture and args.capture.exists():
        parser.error("capture requires a new directory")
    if platform.system() != "Linux" or platform.machine() != "x86_64":
        parser.error("use Linux x86-64 with the glibc utmp layout")
    for line in ("pts/995", "ttyX5", "ttyX6", "ttyC119-local"):
        if (Path("/dev") / line).exists():
            parser.error(f"/dev/{line} exists, so mesg and idle would be host-dependent")

    binary = args.driver or args.who or Path("/usr/bin/who")
    command = [binary.absolute()] + (["who"] if args.driver else [])
    files = fixtures()
    if args.capture:
        capture(args.capture, command, files)
    return verify(args.capture or ROOT, command, files, args.selectors_only)


if __name__ == "__main__":
    raise SystemExit(main())
