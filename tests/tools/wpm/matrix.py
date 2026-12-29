"""Run against trusted, unpacked WinuxCmd releases in disposable roots."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import signal
import socket
import subprocess
import tempfile
import zipfile


def emit(**row):
    print(json.dumps(row), flush=True)


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def machine(path):
    with path.open('rb') as stream:
        stream.seek(60)
        stream.seek(int.from_bytes(stream.read(4), 'little'))
        if stream.read(4) != b'PE\0\0':
            raise ValueError(path)
        return {b'\x64\x86': 'x64', b'\x64\xaa': 'arm64'}[stream.read(2)]


def win(path):
    return str(path) if os.name == 'nt' else 'Z:' + str(path)


class Root:
    def __init__(self, base, options, label):
        self.root = base / label
        self.bin = self.root / 'bin'
        self.usr = self.root / 'usr/bin'
        self.usr.mkdir(parents=True, exist_ok=True)
        self.index = self.root / '.wpm/indexes/official.json'
        self.index.parent.mkdir(parents=True, exist_ok=True)
        self.runner = [str(options.wine.resolve())] if options.wine else []
        self.arch = machine(options.tar)
        self.label = label
        self.env = os.environ.copy()
        if self.runner:
            self.env['WINEPATH'] = win(self.bin)
        else:
            self.env['PATH'] = str(self.bin) + ';' + os.environ['SystemRoot'] + r'\System32'
        for key in list(self.env):
            if key.lower().endswith('_proxy'):
                del self.env[key]
        for key in ('TEMP', 'TMP', 'CARGO_HOME', 'RUSTUP_HOME', 'HOME', 'USERPROFILE',
                    'LOCALAPPDATA', 'APPDATA'):
            self.env[key] = win(self.root)
        shutil.copyfile(options.tar, self.usr / 'tar.exe')

    def engine(self, release):
        for name in ('winuxcmd.exe', 'winuxcmd-shim.exe'):
            source = release / 'usr/bin' / name
            if machine(source) != self.arch:
                raise ValueError(source)
            shutil.copyfile(source, self.usr / name)
        link = self.usr / 'wpm.exe'
        link.unlink(missing_ok=True)
        os.link(self.usr / 'winuxcmd.exe', link)
        emit(case=self.label, arch=self.arch, wine=bool(self.runner), engine=digest(link))
        if self.run(link, '--version') != 0:
            raise RuntimeError(f'{self.label}: wpm --version failed')

    def run(self, exe, *args):
        try:
            result = subprocess.run([*self.runner, str(exe), *args], cwd=self.root,
                                    env=self.env, capture_output=True, timeout=600)
        except (OSError, subprocess.TimeoutExpired) as exc:
            emit(case=self.label, command=exe.name, args=args, error=str(exc))
            return None
        emit(case=self.label, command=exe.name, args=args, rc=result.returncode,
             stdout=result.stdout[:1200].decode(errors='replace'),
             stderr=result.stderr[-1000:].decode(errors='replace'))
        return result.returncode

    def wpm(self, verb, name):
        return self.run(self.usr / 'wpm.exe', verb, name, '--root', win(self.root),
                        '--no-path', '--yes', '--json')

    def state(self, name):
        receipt = self.root / '.wpm/installed' / (name + '.json')
        mapping = self.root / '.wpm/shims.map'
        targets = {}
        if mapping.exists():
            for line in mapping.read_text(encoding='utf8').splitlines():
                if line and not line.startswith('#'):
                    command, payload = line.split('=', 1)
                    targets[command] = payload.replace('\\', '/')
        version = json.loads(receipt.read_bytes())['version'] if receipt.exists() else None
        emit(case=self.label, package=name, version=version, targets=targets)
        return version, targets

    def probe(self, package):
        name = package['name']
        version, targets = self.state(name)
        ok = version == package['version']
        matching = True
        for command in package['commands']:
            if package['artifacts']['windows-' + self.arch].get('layout') == 'shim':
                target = targets.get(command, '')
                payload = self.root / target
                if (not target.startswith('opt/' + name + '/') or not payload.is_file()
                        or machine(payload) != self.arch):
                    emit(case=self.label, command=command, error='invalid shim target')
                    matching = False
                    continue
            flag = '-version' if name == 'ffmpeg' else '--version'
            entry = self.bin / (command + '.exe')
            if entry.is_file() and machine(entry) != self.arch:
                emit(case=self.label, command=command, skipped='architecture mismatch')
                matching = False
                continue
            ok &= self.run(entry, flag) == 0
        if not matching:
            return False
        if name == 'mingw':
            pthread = ('#include <pthread.h>\n'
                       'static void *worker(void *arg){return arg;}\n'
                       'int main(void){pthread_t t; return pthread_create(&t,0,worker,0)'
                       ' || pthread_join(t,0);}')
            for cc, ext, body in [('gcc', 'c', 'int main(void){return 0;}'),
                                  ('gcc', 'thread.c', pthread),
                                  ('g++', 'cpp', '#include <iostream>\nint main(){std::cout<<42;}'),
                                  ('gfortran', 'f90', 'program t\nprint *,42\nend program t')]:
                source = 'hello.' + ext
                (self.root / source).write_text(body + '\n')
                output = ext + '.exe'
                flags = ['-pthread'] if ext == 'thread.c' else []
                if self.run(self.bin / (cc + '.exe'), source, *flags, '-o', output) == 0:
                    ok &= self.run(self.root / output) == 0
                else:
                    ok = False
        if name == 'rust':
            (self.root / 'hello.rs').write_text('pub fn answer() -> u32 { 42 }')
            ok &= self.run(self.bin / 'rustc.exe', '--crate-type=lib', 'hello.rs') == 0
        if name == 'ffmpeg':
            ok &= self.run(self.bin / 'ffmpeg.exe', '-f', 'lavfi', '-i', 'sine=d=0.1',
                           'tone.wav') == 0
            ok &= self.run(self.bin / 'ffprobe.exe', 'tone.wav') == 0
        return ok


def baseline(root, assets):
    index = json.loads((assets / 'index.json').read_bytes())
    packages = {p['name']: p for p in index['packages']}
    selected = []
    for name in ('rust', 'mingw', 'ffmpeg'):
        package = packages[name]
        artifact = package['artifacts'].get('windows-' + root.arch)
        if not artifact:
            emit(case=root.label, package=name, skipped='no matching artifact')
            continue
        archive = (assets / (name + '.zip')).resolve()
        if digest(archive) != artifact['sha256'] or archive.stat().st_size != artifact['size']:
            raise ValueError(archive)
        artifact['urls'] = ['file:///' + win(archive).replace('\\', '/')]
        selected.append(package)
    root.index.write_text(json.dumps(dict(index, packages=selected)), encoding='utf8')
    ok = len(selected) == 3
    for package in selected:
        rc = root.wpm('install', package['name'])
        usable = root.probe(package)
        emit(case=root.label, package=package['name'], install=rc, usable=usable)
        ok &= rc == 0 and usable
    return ok


def stage(root, tar, version, url=None):
    archive = root.root / (version + '.zip')
    if not archive.exists():
        with zipfile.ZipFile(archive, 'w') as package:
            package.write(tar, 'probe.exe')
            package.writestr('version.txt', version)
    artifact = dict(type='zip', layout='shim', size=archive.stat().st_size,
                    sha256=digest(archive),
                    urls=[url or 'file:///' + win(archive).replace('\\', '/')],
                    files=[{'from': name, 'to': 'bin/' + name}
                           for name in ('probe.exe', 'version.txt')])
    item = dict(name='fixture', kind='external', version=version, commands=['probe'],
                artifacts={'windows-' + root.arch: artifact})
    root.index.write_text(json.dumps(dict(schema=1, packages=[item])), encoding='utf8')


def healthy(root, expected):
    version, targets = root.state('fixture')
    marker = root.root / 'opt/fixture/bin/version.txt'
    rc = root.run(root.bin / 'probe.exe', '--version')
    return (rc == 0 and version == expected and marker.exists()
            and marker.read_text() == expected
            and targets.get('probe') == 'opt/fixture/bin/probe.exe')


def interrupt(root, listener):
    # Wait for a real request before sending a console event to this group only.
    listener.listen()
    listener.settimeout(20)
    command = [str(root.usr / 'wpm.exe'), 'update', 'fixture', '--root',
               win(root.root), '--no-path', '--yes', '--json']
    with subprocess.Popen(command, cwd=root.root, env=root.env, stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE,
                          creationflags=subprocess.CREATE_NEW_PROCESS_GROUP) as child:
        try:
            conn, _ = listener.accept()
            with conn:
                conn.settimeout(10)
                if not conn.recv(4096).startswith(b'GET '):
                    raise RuntimeError('no fixture request')
                child.send_signal(signal.CTRL_BREAK_EVENT)
                out, err = child.communicate(timeout=20)
                emit(case=root.label, rc=child.returncode, stdout=out.decode(errors='replace'),
                     stderr=err.decode(errors='replace'))
                return child.returncode != 0
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()


def exercise(base, args):
    ok = True
    for case in ('upgrade', 'offline', 'held', 'interrupt'):
        if args.wine and case in ('held', 'interrupt'):
            emit(case=case, skipped='requires Windows console or file sharing semantics')
            continue
        root = Root(base, args, case)
        root.engine(args.old)
        stage(root, args.tar, '1.0.0')
        if root.wpm('install', 'fixture') != 0 or not healthy(root, '1.0.0'):
            ok = False
            continue
        root.engine(args.current)
        ok &= healthy(root, '1.0.0')
        if case in ('offline', 'interrupt'):
            with socket.socket() as listener:
                listener.bind(('127.0.0.1', 0))
                port = listener.getsockname()[1]
                root.env.update(WPM_NO_PROXY='127.0.0.1', NO_PROXY='127.0.0.1')
                stage(root, args.tar, '2.0.0', f'http://127.0.0.1:{port}/fixture.zip')
                if case == 'interrupt':
                    ok &= interrupt(root, listener)
                else:
                    ok &= root.wpm('update', 'fixture') not in (None, 0)
            ok &= healthy(root, '1.0.0')
        stage(root, args.tar, '2.0.0')
        if case == 'held':
            with (root.root / 'opt/fixture/bin/probe.exe').open('rb'):
                rc = root.wpm('update', 'fixture')
                ok &= rc is not None
            ok &= healthy(root, '1.0.0' if rc else '2.0.0')
        ok &= root.wpm('update', 'fixture') == 0
        ok &= healthy(root, '2.0.0')
    return ok


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('old', 'current', 'tar'):
        parser.add_argument('--' + name, type=Path, required=True)
    parser.add_argument('--assets', type=Path)
    parser.add_argument('--wine', type=Path)
    args = parser.parse_args()
    if bool(args.wine) != (os.name != 'nt'):
        parser.error('use --wine only on non-Windows hosts')
    if not args.wine:
        import ctypes
        process, native = ctypes.c_ushort(), ctypes.c_ushort()
        if not ctypes.windll.kernel32.IsWow64Process2(
                ctypes.c_void_p(-1), ctypes.byref(process), ctypes.byref(native)):
            raise ctypes.WinError()
        if {0x8664: 'x64', 0xAA64: 'arm64'}.get(native.value) != machine(args.tar):
            parser.error('use matching native binaries')
    with tempfile.TemporaryDirectory(prefix='wpm-') as directory:
        base = Path(directory).resolve()
        ok = True
        if args.assets:
            for label in ('old', 'current'):
                root = Root(base, args, label)
                root.engine(getattr(args, label))
                ok &= baseline(root, args.assets)
        else:
            ok = exercise(base, args)
        return int(not ok)


if __name__ == '__main__':
    raise SystemExit(main())
