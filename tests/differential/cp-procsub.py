"""Replay Rubash C113 on Linux. Main is the baseline, C113 is the candidate."""

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import signal
import subprocess
import tempfile


def with_writers(copy):
    # The original test ends in wait, which can hide a failed cp.
    return (
        f"exec 8> >(cat; echo eof); echo a >&8; {copy}; "
        'rc=$?; echo y >&8; exec 8>&-; wait; exit "$rc"'
    )


CASES = {
    # The five cases in C113's tests/cli_tests/dev_fd_operands.rs.
    "stream": "cp <(echo x) >(cat)",
    "file": 'cp "$PWD/seed" >(cat)',
    "bytes": r"cp <(printf 'a\000\377b') >(cat; echo eof; exit 7)",
    "writers": (
        "exec 8> >(cat; echo eof); echo a >&8; cp <(echo x) /dev/fd/8; "
        "echo y >&8; exec 8>&-; wait"
    ),
    "closed": "cp /dev/fd/8 >(cat; echo eof) 8<&-",
    # Independent checks of copy status, descriptor lifetime and file contents.
    "saved-status": with_writers("cp <(echo x) /dev/fd/8"),
    "file-writers": with_writers("cp seed /dev/fd/8"),
    "proc-alias": with_writers("cp seed /proc/self/fd/8"),
    "consumer": 'cp <(echo x) >(cat; exit 7); rc=$?; wait "$!"; echo "$?:$rc"',
    "large": "cp large >(cat)",
    "null": "cp /dev/null >(cat; echo eof)",
    "missing": "cp absent >(cat; echo eof)",
    "directory": "cp dir >(cat; echo eof)",
    "stream-to-file": "cp <(echo x) out",
    "file-to-file": "cp seed out",
}

# C113 explicitly leaves these policies to the external cp on PATH.
FALLBACK = {
    "multi": "cp seed seed >(cat; echo eof)",
    "target": "cp -t >(cat; echo eof) seed",
    "recursive": "cp -R seed >(cat; echo eof)",
    "update": "cp -u seed >(cat; echo eof)",
    "remove": "cp --remove-destination seed >(cat; echo eof)",
}


def run(shell, script, gnu, tracer):
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "case.sh").write_text(script + "\n")
        (root / "seed").write_bytes(b"x\n")
        os.utime(root / "seed", (1000000000, 1000000000))  # Older than the pipe for -u.
        (root / "large").write_bytes(bytes(range(256)) * 1025)
        (root / "dir").mkdir()
        trace = root / "trace"
        env = {"LC_ALL": "C", "PATH": str(gnu), "HOME": directory, "TMPDIR": directory}
        cmd = [
            tracer, "-f", "-qq", "-s", "4096", "-e", "trace=execve,execveat",
            "-o", trace, shell, "case.sh",
        ]
        with subprocess.Popen(
            cmd, cwd=root, env=env, start_new_session=True,
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
        ) as child:
            try:
                out, err = child.communicate(timeout=10)
            except subprocess.TimeoutExpired:
                os.killpg(child.pid, signal.SIGKILL)
                child.communicate()
                raise
        images = re.findall(r'\bexecve(?:at)?\((?:[^",\n]+, )?"([^"]+)"', trace.read_text())
        if not images or images[0] != str(shell):
            raise RuntimeError(f"Could not trace {shell}: {err!r}")
        copies = [image for image in images if Path(image).name == "cp"]
        dest = root / "out"
        content = dest.read_bytes() if dest.exists() else None
        return copies, (child.returncode, out, err, content)


def display(value):
    # Only shorten the display. Compare the complete raw bytes.
    if isinstance(value, bytes) and len(value) > 128:
        return f"{len(value)} bytes, sha256={hashlib.sha256(value).hexdigest()}"
    return repr(value)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--gnu-bin", required=True, type=Path)
    parser.add_argument("--bash", required=True, type=Path)
    parser.add_argument("--main", required=True, type=Path)
    parser.add_argument("--c113", required=True, type=Path)
    args = parser.parse_args()
    gnu = args.gnu_bin.resolve()
    tracer = shutil.which("strace")
    if not tracer:
        parser.error("strace is required to distinguish an external cp from emulation")
    for name in ("cp", "cat"):
        version = subprocess.check_output([gnu / name, "--version"], env={"LC_ALL": "C"})
        if version.splitlines()[0] != f"{name} (GNU coreutils) 9.4".encode():
            parser.error(f"Expected GNU {name} 9.4 in {gnu}")

    failures = 0
    print("case\tengine\tcp_execs\texit\tstdout\tstderr\tout_file\tresult")
    for case, script in (CASES | FALLBACK).items():
        for engine, shell in [("GNU", args.bash), ("main", args.main), ("C113", args.c113)]:
            copies, result = run(shell.resolve(), script, gnu, tracer)
            if engine == "GNU":
                if copies != [str(gnu / "cp")]:
                    parser.error(f"{case}: unexpected GNU cp executions {copies}")
                expected = result
                verdict = "reference"
            else:
                verdict = "match" if result == expected else "diff"
                if engine == "C113":
                    wanted = [str(gnu / "cp")] if case in FALLBACK else []
                    if copies != wanted:
                        verdict = "wrong-route"
                    failures += verdict != "match"
            print(case, engine, len(copies), *map(display, result), verdict, sep="\t")
    return int(failures > 0)


if __name__ == "__main__":
    raise SystemExit(main())
