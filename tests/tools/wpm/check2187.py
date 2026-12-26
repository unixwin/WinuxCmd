"""Run on disposable Windows x64 or Linux with --wine wine64."""
import argparse, hashlib, json, ntpath, os, subprocess, tempfile
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument('exe', type=Path)
parser.add_argument('--wine', type=Path)
args = parser.parse_args()
if bool(args.wine) != (os.name != 'nt'):
    parser.error('use --wine only outside Windows')
driver = ([str(args.wine.resolve())] if args.wine else []) + [str(args.exe.resolve()), 'wpm']

def win(p):
    return 'Z:' + str(p).replace('/', '\\') if args.wine else str(p)

def url(p):
    return 'file:///' + win(p).replace('\\', '/')

def check(root, env):
    payload = root / 'source' / 'jq.exe'
    payload.parent.mkdir()
    payload.write_bytes(b'external exe\n')
    artifact = dict(type='exe', sha256=hashlib.sha256(payload.read_bytes()).hexdigest(),
                    urls=[url(payload)], files=[{'from':'bin/jq.exe'}])
    item = dict(name='jq', version='1.0.0', kind='external', artifacts={'windows-x64':artifact})
    index = root / 'fixture.json'
    index.write_text(json.dumps(dict(schema=1, name='fixture', version='fixture-exe-index',
                                     packages=[item])), encoding='utf8')
    def run(*argv):
        cmd = driver + list(argv) + ['--root', win(root)]
        r = subprocess.run(cmd, cwd=root, env=env, capture_output=True, timeout=120)
        print(*cmd, 'rc=', r.returncode, flush=True)
        if r.returncode:
            raise RuntimeError((r.stdout, r.stderr[-1600:]))
        return r.stdout
    run('source', 'add', 'fixture', url(index))
    run('source', 'use', 'fixture')
    data = json.loads(run('install', 'jq', '--json', '--no-path'))
    print(data, flush=True)
    path = data['user_path']
    if (data['failed'] != 0 or data['results'] != [dict(name='jq', status='installed',
            dry_run=False, version='1.0.0', errors=[])] or
            path['action'] != 'skipped_declined' or path['changed'] is not False or
            ntpath.normcase(path['entry']) != ntpath.normcase(win(root / 'bin')) or
            (root / 'usr/bin/jq.exe').read_bytes() != payload.read_bytes()):
        raise RuntimeError('install or user_path mismatch')

before = os.environ.get('PATH')
with tempfile.TemporaryDirectory(prefix='wpm2187-') as tmp:
    base = Path(tmp).resolve()
    if args.wine:
        env = dict(PATH=os.defpath, HOME=str(base), XDG_CACHE_HOME=str(base),
                   WINEPREFIX=str(base / 'prefix'), WINEDEBUG='-all', LANG='C.UTF-8')
        if 'WPM_TEST_DLL_DIR' in os.environ:
            env['WINEPATH'] = win(Path(os.environ['WPM_TEST_DLL_DIR']).resolve())
    else:
        env = {k:v for k,v in os.environ.items() if k.upper() in
               ('SYSTEMROOT','WINDIR','COMSPEC','SYSTEMDRIVE','PROCESSOR_ARCHITECTURE')}
        env.update(PATH=os.path.join(env['SystemRoot'],'System32'), TEMP=tmp, TMP=tmp,
                   APPDATA=tmp, LOCALAPPDATA=tmp, USERPROFILE=tmp)
    try:
        for i in range(2):
            root = base / f'wct-{os.getpid()}-2187-{i}'
            root.mkdir()
            check(root, env)
    finally:
        if args.wine:
            server = args.wine.resolve().with_name('wineserver')
            if server.exists():
                subprocess.run([server, '-w'], env=env, timeout=90, check=True)
if before != os.environ.get('PATH'):
    raise RuntimeError('parent PATH changed')
print('PASS two isolated installs, parent process PATH unchanged')
