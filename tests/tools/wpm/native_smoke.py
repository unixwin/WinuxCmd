"""Small x64 Windows smoke using the runner's existing MinGW runtime."""
import argparse
import ctypes
import json
import os
from pathlib import Path
import tempfile
import zipfile

from matrix import Root, digest, emit, machine, win


SOURCE = r'''
#include <windows.h>
#include <pthread.h>
#include <stdio.h>

static void *worker(void *arg) { return arg; }

int main(void) {
    pthread_t thread;
    if (pthread_create(&thread, NULL, worker, NULL) || pthread_join(thread, NULL))
        return 2;
    HMODULE module = GetModuleHandleW(L"libwinpthread-1.dll");
    if (!module) return 3;
    WCHAR path[32768];
    DWORD length = GetModuleFileNameW(module, path, 32768);
    if (!length || length >= 32768) return 4;
    FILE *out = fopen("loaded.txt", "wb");
    if (!out) return 5;
    fprintf(out, "%d\n", VERSION);
    if (fwrite(path, sizeof(WCHAR), length, out) != length) return 6;
    return fclose(out) != 0;
}
'''


def stage(root, gcc, runtime, number):
    exe = root.root / f'build{number}.exe'
    if root.run(gcc, 'probe.c', '-pthread', f'-DVERSION={number}', '-o', exe.name) != 0:
        raise RuntimeError('MinGW compile failed')
    archive = root.root / f'v{number}.zip'
    with zipfile.ZipFile(archive, 'w') as package:
        package.write(exe, 'probe.exe')
        package.write(runtime, runtime.name)
    artifact = dict(type='zip', layout='shim', size=archive.stat().st_size,
                    sha256=digest(archive), urls=['file:///' + win(archive).replace('\\', '/')],
                    files=[{'from': name, 'to': 'bin/' + name}
                           for name in ('probe.exe', runtime.name)])
    item = dict(name='fixture', kind='external', version=f'{number}.0.0',
                commands=['probe'], artifacts={'windows-x64': artifact})
    root.index.write_text(json.dumps(dict(schema=1, packages=[item])), encoding='utf8')


def check(root, runtime, number):
    version, targets = root.state('fixture')
    report = root.root / 'loaded.txt'
    report.unlink(missing_ok=True)
    rc = root.run(root.bin / 'probe.exe')
    if rc != 0 or not report.exists():
        return False
    build, path = report.read_bytes().split(b'\n', 1)
    actual = path.decode('utf-16-le')
    expected = root.root / 'opt/fixture/bin' / runtime.name
    same = actual.replace('\\', '/').casefold() == win(expected).replace('\\', '/').casefold()
    ok = (same and expected.is_file() and digest(expected) == digest(runtime)
          and build == str(number).encode() and version == f'{number}.0.0'
          and targets.get('probe') == 'opt/fixture/bin/probe.exe')
    emit(case=root.label, loaded=actual, expected=win(expected), build=build.decode(),
         expected_build=number, dll_sha256=digest(runtime), passed=ok)
    return ok


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('old', 'current', 'tar', 'gcc', 'runtime'):
        parser.add_argument('--' + key, required=True, type=Path)
    parser.add_argument('--wine', type=Path)
    args = parser.parse_args()
    if bool(args.wine) != (os.name != 'nt'):
        parser.error('use --wine only on non-Windows hosts')
    if not args.wine:
        process, native = ctypes.c_ushort(), ctypes.c_ushort()
        if not ctypes.windll.kernel32.IsWow64Process2(
                ctypes.c_void_p(-1), ctypes.byref(process), ctypes.byref(native)):
            raise ctypes.WinError()
        if native.value != 0x8664:
            parser.error('requires native Windows x64')
    if args.runtime.name != 'libwinpthread-1.dll' or any(
            machine(p) != 'x64' for p in (args.gcc, args.tar, args.runtime)):
        parser.error('supply matching x64 MinGW gcc, libwinpthread-1.dll and bsdtar')
    with tempfile.TemporaryDirectory(prefix='wpm-smoke-') as directory:
        root = Root(Path(directory).resolve(), args, 'runtime')
        (root.root / 'probe.c').write_text(SOURCE, encoding='ascii')
        root.engine(args.old)
        stage(root, args.gcc.resolve(), args.runtime, 1)
        if root.wpm('install', 'fixture') != 0 or not check(root, args.runtime, 1):
            return 1
        root.engine(args.current)
        stage(root, args.gcc.resolve(), args.runtime, 2)
        ok = check(root, args.runtime, 1)
        if args.wine:
            emit(case='held', skipped='requires Windows sharing semantics')
        else:
            root.label = 'held'
            # CPython's Windows file open does not share delete access.
            with (root.root / 'opt/fixture/bin/probe.exe').open('rb'):
                rc = root.wpm('update', 'fixture')
            ok &= rc is not None and check(root, args.runtime, 1 if rc else 2)
        root.label = 'retry'
        ok &= root.wpm('update', 'fixture') == 0
        ok &= check(root, args.runtime, 2)
        return int(not ok)


if __name__ == '__main__':
    raise SystemExit(main())
