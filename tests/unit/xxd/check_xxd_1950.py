"""Python 3.8+ from the repository root:
py -3 tests/unit/xxd/check_xxd_1950.py build/xxd.exe --profile issue
py -3 tests/unit/xxd/check_xxd_1950.py build/xxd.exe --profile gate
For multicall builds use --multicall build/winuxcmd.exe instead of build/xxd.exe.
Exit 0 for exact matches, 1 for differences, 2 for invocation errors.
"""
import argparse
from pathlib import Path
import subprocess
import tempfile

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('exe', type=Path)
    parser.add_argument('--multicall', action='store_true')
    parser.add_argument('--profile', choices=['issue', 'gate'], default='issue',
                        help='issue = Vim 9.2.1417 (default), gate = Vim 9.1.0016')
    opts = parser.parse_args()
    cmd = [str(opts.exe.absolute())] + (['xxd'] if opts.multicall else [])
    gate = opts.profile == 'gate'
    version = '2023-10-25' if gate else '2026-06-16'
    gap = '   ' if gate else '  '
    data = b'0123456789abcdefZ'
    cases = [
        (['-v'], b'', f'xxd {version} by Juergen Weigert et al.\n'.encode()),
        (['-s','0x10','sample'], b'00000010: 5a' + b' '*39 + b'Z\n', b''),
        (['-e','-c','8','-s','2','sample'],
         (f'00000002: 35343332 39383736{gap}23456789\n'
          f'0000000a: 64636261   5a6665{gap}abcdefZ\n').encode(), b''),
    ]
    for group, full, tail in [
        (2,'3130 3332 3534 3736 3938 6261 6463 6665','  5a'),
        (4,'33323130 37363534 62613938 66656463','      5a'),
        (8,'3736353433323130 6665646362613938','              5a'),
    ]:
        args = ['-e'] if group == 4 else ['-e','-g',str(group)]
        out = (f'00000000: {full}{gap}0123456789abcdef\n'
               f'00000010: {tail.ljust(len(full))}{gap}Z\n').encode()
        cases.extend([(args,out,b''),(args+['sample'],out,b'')])
    failed = 0
    with tempfile.TemporaryDirectory() as cwd:
        (Path(cwd)/'sample').write_bytes(data)
        for args,out,err in cases:
            try:
                p = subprocess.run(cmd+args, cwd=cwd, capture_output=True,
                                   input=b'' if 'sample' in args else data, timeout=10)
            except (OSError,subprocess.TimeoutExpired) as exc:
                parser.exit(2, str(exc)+'\n')
            actual = p.returncode,p.stdout,p.stderr
            expected = 0,out,err
            ok = actual == expected
            print('PASS' if ok else 'FAIL', *args, 'rc', p.returncode)
            if not ok:
                failed += 1
                print('expected', expected, 'got', actual)
    print(opts.profile, len(cases)-failed, '/', len(cases))
    return int(bool(failed))

if __name__ == '__main__':
    raise SystemExit(main())
