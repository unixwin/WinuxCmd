r"""Refs #2376. Python 3.8+, standard library only. Exit 0 pass, 1 failure.
py -3 cat_stream_2376.py --product .\winuxcmd.exe

Proves the product's cat STREAMS stdin to stdout in its stdin shapes
(no FILE operand, or a /dev/stdin operand):

  A. flow before EOF: bytes fed into cat's stdin pipe must appear on its
     stdout while the pipe is still open. A whole-buffer stdout capture
     (the #2376 defect: the host drains the run's output only after the
     run ends) delivers nothing until EOF, so this case times out.
  B. the /dev/stdin operand form streams the same way.
  C. early-close termination: with an unbounded producer feeding cat and
     a reader that takes 6 bytes and closes, cat must die on its own
     (broken pipe on the live write) instead of accumulating output in
     memory forever; the pipeline stage must not need a timeout kill.

GNU cat passes all three trivially (chunked copy, SIGPIPE death).
"""
import argparse
from pathlib import Path
import subprocess
import sys
import threading
import time

TIMEOUT = 5.0


def read_exact(stream, n, timeout):
    """Read exactly n bytes or return None on timeout/EOF."""
    box = {}

    def _rd():
        try:
            box['data'] = stream.read(n)
        except Exception as exc:  # noqa: BLE001 - report any read failure
            box['err'] = exc

    t = threading.Thread(target=_rd, daemon=True)
    t.start()
    t.join(timeout)
    if t.is_alive():
        return None
    if 'err' in box:
        raise box['err']
    return box.get('data')


def flow_before_eof(prefix, args, label,
                    expect1=b'hello\n', expect2=b'world\n'):
    """Cases A/B/D: output must arrive while stdin is still open."""
    p = subprocess.Popen(prefix + ['cat'] + args,
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.PIPE)
    try:
        p.stdin.write(b'hello\n')
        p.stdin.flush()
        got = read_exact(p.stdout, len(expect1), TIMEOUT)
        if got != expect1:
            raise ValueError(
                f'no streamed output before EOF (got {got!r}, want {expect1!r}); '
                'stdout is buffered until the run ends')
        p.stdin.write(b'world\n')
        p.stdin.flush()
        got = read_exact(p.stdout, len(expect2), TIMEOUT)
        if got != expect2:
            raise ValueError(
                f'second chunk did not stream (got {got!r}, want {expect2!r})')
        p.stdin.close()
        rc = p.wait(timeout=TIMEOUT)
        err = p.stderr.read()
        if rc != 0 or err:
            raise ValueError(f'rc={rc} stderr={err[:100]!r}')
    except Exception:
        p.kill()
        p.wait()
        raise
    print(f'PASS {label}: chunks streamed before EOF, clean exit')


def early_close_termination(prefix):
    """Case C: unbounded feed + reader closes after 6 bytes -> cat dies."""
    p = subprocess.Popen(prefix + ['cat'],
                         stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                         stderr=subprocess.PIPE)
    stop = threading.Event()

    def _feed():
        chunk = b'y\n' * 4096
        while not stop.is_set():
            try:
                p.stdin.write(chunk)
                p.stdin.flush()
            except (BrokenPipeError, OSError, ValueError):
                return

    feeder = threading.Thread(target=_feed, daemon=True)
    feeder.start()
    try:
        got = read_exact(p.stdout, 6, TIMEOUT)
        if got != b'y\ny\ny\n':
            raise ValueError(
                f'reader got {got!r} instead of the first 6 streamed bytes; '
                'nothing reaches downstream while the producer runs')
        p.stdout.close()  # downstream walks away, like `head -c 6` exiting
        try:
            p.wait(timeout=TIMEOUT)
        except subprocess.TimeoutExpired:
            raise ValueError(
                'cat kept running after downstream closed '
                f'(>{TIMEOUT:.0f}s): output is being accumulated, '
                'not streamed') from None
    finally:
        stop.set()
        if p.poll() is None:
            p.kill()
            p.wait()
        feeder.join(timeout=2)
    print('PASS C early-close: cat terminated on broken pipe, no kill needed')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--product', type=Path, required=True,
                        help='packaged winuxcmd.exe')
    opts = parser.parse_args()
    prefix = [str(opts.product.resolve())]
    failed = False
    for label, fn in [
        ('A no-operand', lambda: flow_before_eof(prefix, [], 'A no-operand')),
        ('B /dev/stdin', lambda: flow_before_eof(prefix, ['/dev/stdin'],
                                                'B /dev/stdin')),
        ('C early-close', lambda: early_close_termination(prefix)),
        ('D -n', lambda: flow_before_eof(
            prefix, ['-n'], 'D -n',
            expect1=b'     1\thello\n',
            expect2=b'     2\tworld\n')),
    ]:
        print(subprocess.list2cmdline(prefix + ['cat']), label, end=' ',
              flush=True)
        try:
            fn()
        except Exception as exc:  # noqa: BLE001 - ledger every failure
            failed = True
            print(f'FAIL {label}: {exc}', flush=True)
    return 1 if failed else 0


if __name__ == '__main__':
    sys.exit(main())
