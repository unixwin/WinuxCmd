r"""Windows x64, Python 3.10+. Use a trusted WPM root after wpm install mingw.
py -3 mingw2188.py --root "%WPM_ROOT%" --git-bin "%GIT_MINGW_BIN%"
Set these cmd.exe variables to the WPM root and Git directory containing libwinpthread-1.dll.
No registry changes. Tests bin-only exposure, then Git after bin. The private
directory control cannot turn a failing case into a pass. Exit 2 = incomplete.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import tempfile

DLL = 'libwinpthread-1.dll'
SOURCE = r'''
#include <windows.h>
#include <pthread.h>
#include <stdio.h>
static void *worker(void *arg) { return arg; }
int main(void) {
    pthread_t t;
    void *result = NULL;
    int marker = 42;
    if (pthread_create(&t, NULL, worker, &marker) ||
        pthread_join(t, &result) || result != &marker) return 10;
    puts("thread");
    HMODULE mod = GetModuleHandleW(L"libwinpthread-1.dll");
    if (!mod) return 11;
    WCHAR path[32768];
    DWORD n = GetModuleFileNameW(mod, path, 32768);
    if (!n || n >= 32768) return 12;
    char utf8[131072];
    if (!WideCharToMultiByte(CP_UTF8, 0, path, -1, utf8, sizeof utf8, NULL, NULL))
        return 13;
    puts(utf8);
    return 0;
}
'''


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def accepted(rc, lines, root):
    if rc or len(lines) != 2 or lines[0] != 'thread':
        return False
    loaded = Path(lines[1])
    expected = root / 'opt/mingw/bin' / DLL
    return (loaded.is_absolute() and loaded.is_file()
            and loaded.resolve() in {expected.resolve(), root / 'bin' / DLL}
            and digest(loaded) == digest(expected))


def test(args, work):
    root = args.root.resolve(strict=True)
    private = root / 'opt/mingw/bin'
    entry = root / 'bin'
    system = Path(os.environ['SystemRoot']) / 'System32'
    git = args.git_bin.resolve(strict=True) if args.git_bin else None
    if git and (not (git / DLL).is_file() or git in (private, entry)):
        raise ValueError('Supply a separate Git bin containing ' + DLL)
    print(json.dumps(dict(root=str(root), package_sha256=digest(private / DLL),
                          git_sha256=digest(git / DLL) if git else None)))

    def run(case, dirs, command):
        env = dict(os.environ, PATH=os.pathsep.join(map(str, dirs)))
        proc = subprocess.run(command, cwd=work, env=env, timeout=120, capture_output=True)
        lines = proc.stdout.decode('utf8', errors='replace').splitlines()
        ok = accepted(proc.returncode, lines, root) if case != 'compile' else proc.returncode == 0
        print(json.dumps(dict(case=case, command=list(map(str, command)),
                              rc=proc.returncode, status=hex(proc.returncode & 0xffffffff),
                              stdout=lines, stderr=proc.stderr.decode(errors='replace'),
                              passed=ok)))
        return ok

    (work / 'hello.c').write_text(SOURCE, encoding='ascii')
    exe = work / 'hello.exe'
    if not run('compile', [entry, system], [entry / 'gcc.exe', '-O2', '-o',
                                           'hello.exe', 'hello.c', '-lpthread']):
        return 1
    ok = run('clean', [entry, system], [exe])
    if git:
        ok &= run('with-git', [entry, git, system], [exe])
    else:
        print(json.dumps(dict(case='with-git', skipped='missing --git-bin')))
    ok &= run('control', [private, entry, system], [exe])
    return 1 if not ok else (0 if git else 2)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, required=True)
    parser.add_argument('--git-bin', type=Path)
    args = parser.parse_args()
    if os.name != 'nt':
        parser.error('requires native Windows')
    import ctypes
    previous = ctypes.windll.kernel32.SetErrorMode(0x8001)
    try:
        with tempfile.TemporaryDirectory(prefix='wpm 2188 ') as tmp:
            code = test(args, Path(tmp))
    except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
        parser.error(str(exc))
    finally:
        ctypes.windll.kernel32.SetErrorMode(previous)
    raise SystemExit(code)
