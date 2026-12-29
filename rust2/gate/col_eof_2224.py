r"""Refs #2224. Python 3.8+, standard library only. Exit 0 pass, 1 failure.
py -3 col_eof_2224.py --product .\winuxcmd.exe --driver .\winuxcmd-driver.exe
Either executable may be supplied alone. Use --legacy alone to demonstrate
that a pre-buffering driver fails the same -H check (expected exit 1).
"""
import argparse
import os
from pathlib import Path
import subprocess
import time


def check(prefix, args, product=False):
    # Keep a separate writer. communicate() must never send EOF on our behalf.
    r, w = os.pipe()
    with os.fdopen(w, 'wb', buffering=0) as writer, os.fdopen(r, 'rb') as reader:
        start = time.monotonic()
        with subprocess.Popen(prefix + ['col'] + args, stdin=reader,
                              stdout=subprocess.PIPE, stderr=subprocess.PIPE) as p:
            reader.close()
            try:
                if not args:
                    # Normal filtering must wait for input and process it.
                    try:
                        p.wait(timeout=0.3)
                    except subprocess.TimeoutExpired:
                        writer.write(b'abc\n')
                        writer.close()
                    else:
                        raise ValueError('filter exited before receiving data')
                out, err = p.communicate(timeout=3)
            except subprocess.TimeoutExpired:
                p.kill()
                p.communicate()
                raise ValueError('timeout after 3s ' + ('before EOF' if args else 'after EOF'))
        elapsed = time.monotonic() - start
    out = out.replace(b'\r\n', b'\n')
    if not args:
        match = out == b'abc\n'
    elif product and args[0] in ('-V', '--version', '--help'):
        # Product dispatcher owns these three banners. Keep -H on util-linux.
        marker = (b'Usage: col [OPTION]...\n' if args[0] == '--help'
                  else b'col (WinuxCmd) ')
        reference = subprocess.run(prefix + ['col'] + args, stdin=subprocess.DEVNULL,
                                   capture_output=True, timeout=3)
        match = (out.startswith(marker) and not reference.returncode and not reference.stderr
                 and out == reference.stdout.replace(b'\r\n', b'\n'))
    elif args[0] in ('-V', '--version'):
        match = out.startswith(b'col from util-linux ')
    else:
        match = b'Usage:\n col [options]' in out
    if p.returncode or err or not match:
        raise ValueError(f'rc={p.returncode} stdout={out[:100]!r} stderr={err[:100]!r}')
    print(f'PASS {elapsed:.4f}s rc=0 bytes={len(out)}', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--product', type=Path, help='packaged winuxcmd.exe')
    parser.add_argument('--driver', type=Path, help='test direct and --abi-stream')
    parser.add_argument('--legacy', type=Path, help='negative control driver --abi')
    opts = parser.parse_args()
    targets = []
    cases = [['-H'], ['-H', '-q'], ['--help'], ['-V'], ['--version'], []]
    if opts.product:
        targets.append(([str(opts.product.resolve())], cases))
    if opts.driver:
        driver = str(opts.driver.resolve())
        targets.extend([([driver], cases), ([driver, '--abi-stream'], cases)])
    if opts.legacy:
        targets.append(([str(opts.legacy.resolve()), '--abi'], [['-H']]))
    if not targets:
        parser.error('supply --product, --driver or --legacy')
    failed = False
    for prefix, tests in targets:
        for args in tests:
            print(subprocess.list2cmdline(prefix + ['col'] + args), end=' ', flush=True)
            try:
                check(prefix, args, bool(opts.product and prefix == [str(opts.product.resolve())]))
            except (ValueError, OSError, subprocess.TimeoutExpired) as exc:
                print('FAIL', exc, flush=True)
                failed = True
                if isinstance(exc, OSError):
                    break
    return int(failed)


if __name__ == '__main__':
    raise SystemExit(main())
