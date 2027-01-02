"""Independent C169 fixtures. Invoke with BUILD_DIR GNU_SRC_DIR [case ...]."""
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

build, gnu = (Path(p).resolve() for p in sys.argv[1:3])
bins = build / "target/debug"
wx = bins / "winuxcmd-driver"
host = bins / "probe"
env = dict(LC_ALL="C", TZ="UTC0", PATH="/usr/bin:/bin", TMPDIR="/tmp")
cases = """cwd read nul slash long copy meta fifo size hard unlink create owner
local stdin times reason arch sessions pages sed namespace identity groups
order drive glob exec tools links sep tmp""".split()


def run(label, binary, argv, wd, data=b"", **variables):
    result = subprocess.run(argv, executable=binary, input=data, capture_output=True,
                            timeout=10, cwd=wd, env={**env, **variables})
    print(label, shlex.join(argv), "=>", result.returncode,
          repr(result.stdout), repr(result.stderr))
    return result


def test(case, wd):
    def w(*args, **options):
        return run("WX", wx, ["driver", *args], wd, **options)

    def probe(*args, **options):
        return run("API", host, ["probe", *args], wd, **options)

    def ref(*args, cwd=wd, **options):
        # Use a bare argv[0] for GNU diagnostics. Never search PATH for GNU.
        return run("GNU", gnu / args[0], args, cwd, **options)

    a = wd / "a"
    a.write_bytes(b"hello")
    if case == "cwd":
        logical = wd / "logical"
        logical.mkdir()
        (logical / "inside").touch()
        for name in ("ls", "dir", "vdir"):
            args = [name, "-1"]
            probe("ctx", *args)
            ref(*args, cwd=logical)
        probe("ctx", "ls", "in*", WINUX_SHELL_GLOB="native")
        ref("ls", "inside", cwd=logical)
    elif case == "read":
        (wd / "d").mkdir()
        for cmd in ("sha1sum", "b2sum", "fold", "paste"):
            path = "d" if cmd.endswith("sum") else "d/.."
            w(cmd, path)
            ref(cmd, path)
    elif case == "nul":
        args = ["cksum", "-a", "bsd", "/dev/null"]
        w(*args)
        ref(*args)
        (wd / "NUL").write_bytes(b"ABC")
        w(*args)
        ref(*args)
    elif case == "slash":
        w("realpath", "a/")
        ref("realpath", "a/")
    elif case == "long":
        name = "n" * 230 + ".txt"
        (wd / name).write_bytes(b"LONG")
        probe("long", name)
        w("cp", name, "out")
        print("WX out exists", (wd / "out").exists())
        ref("cp", name, "out")
        print("GNU out", repr((wd / "out").read_bytes()))
    elif case == "copy":
        w("cp", "a", "b")
        w("mv", "a", "b")
        ref("cp", "a", "b")
        print("GNU b", repr((wd / "b").read_bytes()))
    elif case == "meta":
        (wd / "d").mkdir()
        w("stat", "-c", "%s", "a")
        ref("stat", "-c", "%s", "a")
        w("rm", "a")
        w("fmt", "d/..")
        ref("fmt", "d/..")
        w("touch", "a/")
    elif case == "fifo":
        w("mkfifo", "p")
        w("mknod", "q", "p")
        ref("mkfifo", "p")
        print("GNU FIFO", (wd / "p").is_fifo())
    elif case == "size":
        w("du", "-B1", "a")
        ref("du", "-B1", "a")
        w("du", "-b", "a")
        ref("du", "-b", "a")
    elif case == "hard":
        w("ln", "a", "b")
        ref("ln", "a", "b")
    elif case == "unlink":
        (wd / "b").touch()
        w("ln", "-f", "a", "b")
        ref("ln", "-f", "a", "b")
    elif case == "create":
        w("touch", "new")
        w("touch", "-d", "fortnight", "f")
        w("touch", "-d", "2020-01-02 03:04:05 EST", "z")
        w("touch", "-d", "Thu Jan 2 03:04:05 UTC 2020", "w")
        ref("touch", "new")
    elif case == "owner":
        w("chgrp", "0", "a")
        w("chown", "--reference=a", "a")
    elif case == "local":
        w("touch", "-d", "2004-02-29 16:21:42", "a")
        ref("touch", "-d", "2004-02-29 16:21:42", "a")
        w("find", "a", "!", "-newermt", "2021-01-01")
    elif case == "stdin":
        w("wc", data=b"abc\n")
        ref("wc", data=b"abc\n")
    elif case == "times":
        # Direct call in probe.rs to avoid touch's earlier create_file failure.
        probe("times")
    elif case == "reason":
        w("cp", "-t", "absent", "a")
        ref("cp", "-t", "absent", "a")
    elif case == "arch":
        w("uname", "-m")
        ref("uname", "-m")
    elif case == "sessions":
        w("who", "-H")
        ref("who", "-H")
    elif case == "pages":
        w("getconf", "PHYS_PAGES")
        print("sysconf", os.sysconf("SC_PHYS_PAGES"))
    elif case == "sed":
        a.chmod(0o444)
        w("sed", "-i", "s/h/H/", "a")
        print("mode after", oct(a.stat().st_mode & 0o777))
    elif case == "namespace":
        w("chmod", "-R", "--preserve-root", "755", ".",
          __RUBASH_SHELL_ROOT=str(wd))
        w("chown", "-R", "--preserve-root", "1234", ".",
          __RUBASH_SHELL_ROOT=str(wd))
    elif case == "identity":
        for cmd in ("whoami", "logname", "id"):
            print("USERNAME unset, then agent")
            w(cmd)
            w(cmd, USERNAME="agent")
    elif case == "groups":
        for cmd in (["groups"], ["id", "-G"]):
            print("USERNAME unset, then agent")
            w(*cmd)
            w(*cmd, USERNAME="agent")
    elif case == "order":
        for base in ("/tmp", "/dev/shm"):
            with tempfile.TemporaryDirectory(dir=base) as other:
                sub = Path(other) / "sub"
                (sub / "deep").mkdir(parents=True)
                (sub / "aa").touch()
                (sub / "deep/x").touch()
                print(base, os.listdir(sub))
                run("WX", wx, ["driver", "chmod", "-vR", "700", "sub"], other)
    elif case == "drive":
        probe("drive")
        w("chmod", "-R", "755", "Q:\\")
    elif case == "glob":
        probe("posix")
    elif case == "exec":
        (wd / "img.bin").write_bytes(b"MZ")
        (wd / "sh.exe").write_bytes(b"MZ")
        probe("exec", PATH=str(wd))
        w("timeout", "1", "./a")
        ref("timeout", "1", "./a")
    elif case == "tools":
        w("timeout", "1", "cmd", "/c", "exit")
        w("xargs", "cmd", "/c", "echo", data=b"ok\n")
        w("timeout", "1", "/bin/true")
    elif case == "links":
        (wd / "dir").mkdir()
        w("du", "-Ls", "dirlink", "dir")
        w("chmod", "-vR", "700", "dir")
    elif case == "sep":
        (wd / "b1/b2").mkdir(parents=True)
        w("rmdir", "-p", r"b1\b2")
        ref("rmdir", "-p", r"b1\b2")
        w("updatedb", "-d", "b1", "-o", "out.db", "-v")
    elif case == "tmp":
        probe("tmp")
    else:
        raise ValueError(case)


if __name__ == "__main__":
    os.umask(0o022)
    assert b"coreutils) 9.4\n" in subprocess.check_output(
        [gnu / "cp", "--version"], env=env)
    for key in sys.argv[3:] or cases:
        print("##", key)
        with tempfile.TemporaryDirectory(prefix="c169-fixture-", dir="/tmp") as temp:
            test(key, Path(temp))
