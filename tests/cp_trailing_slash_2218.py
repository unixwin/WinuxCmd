"""Python 3.9+. Run with --gnu, or --exe path/to/winuxcmd.exe [--wine path/to/wine64]."""
import argparse, hashlib, os, subprocess, tempfile
from pathlib import Path

parser = argparse.ArgumentParser(description=__doc__)
mode = parser.add_mutually_exclusive_group(required=True)
mode.add_argument('--gnu', action='store_true')
mode.add_argument('--exe', type=Path)
parser.add_argument('--wine', type=Path)
args = parser.parse_args()
if args.gnu:
    prefix = ['cp']
else:
    exe = args.exe.resolve(strict=True)
    if exe.name.lower() != 'winuxcmd.exe':
        parser.error('Use the original winuxcmd.exe filename')
    print('SHA256', hashlib.sha256(exe.read_bytes()).hexdigest())
    prefix = ([str(args.wine.resolve(strict=True))] if args.wine else []) + [str(exe), 'cp']
env = dict(os.environ, LC_ALL='C', LANG='C', WINUX_LANG='en')
data = b'WinuxCmd #2218\x00\xff\r\nend\n'
missing = b"cp: cannot create regular file 'nodir_xyz/': Not a directory\n"
cases = [
    (['somefile','nodir_xyz/'], 1, missing, None),
    (['--attributes-only','somefile','nodir_xyz/'], 1, missing, None),
    (['somefile','missing/child/'], 1, b"cp: cannot create regular file 'missing/child/': No such file or directory\n", None),
    (['somefile','copy.bin'], 0, b'', 'copy.bin'),
    (['somefile','existing/'], 0, b'', 'existing/somefile'),
]
failed = 0
for argv, rc, err, target in cases:
    with tempfile.TemporaryDirectory(prefix='cp2218-') as tmp:
        root = Path(tmp)
        (root/'somefile').write_bytes(data)
        (root/'existing').mkdir()
        expected = {'somefile':data, 'existing':None}
        if target:
            expected[target] = data
        proc = subprocess.run(prefix+argv, cwd=root, env=env, capture_output=True,
                              stdin=subprocess.DEVNULL, timeout=60)
        tree = {p.relative_to(root).as_posix(): None if p.is_dir() else p.read_bytes()
                for p in root.rglob('*')}
        got = (proc.returncode, proc.stdout, proc.stderr, tree)
        want = (rc, b'', err, expected)
        print('PASS' if got == want else 'FAIL', prefix+argv, repr(got))
        if got != want:
            failed += 1
            print('expected', repr(want))
print('failed', failed, 'of', len(cases))
raise SystemExit(int(bool(failed)))
