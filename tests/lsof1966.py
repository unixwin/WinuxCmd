"""English build, isolated CI only. python lsof1966.py path/to/lsof.exe
For a multicall dispatcher use python lsof1966.py path/to/dispatcher.exe lsof
Only informational exits. Never print product output on failure.
"""
import os, re, subprocess, sys
if len(sys.argv) != 2 and not (len(sys.argv)==3 and sys.argv[2]=='lsof'):
    sys.exit(__doc__)
cmd = [os.path.abspath(sys.argv[1]), *sys.argv[2:]]
def check(*args, tokens=(), same=None):
    result = subprocess.run(cmd+list(args), capture_output=True, timeout=10,
                            env=dict(os.environ, LC_ALL='C', LANG='C'))
    data = result.stderr.replace(b'\r\n', b'\n')
    ok = (result.returncode == 0 and not result.stdout and
          all(t in data for t in tokens) and (same is None or data == same))
    print(*args, 'rc',result.returncode,'stdout bytes',len(result.stdout),
          'stderr bytes',len(data),'PASS' if ok else 'FAIL')
    if not ok:
        sys.exit(1)
    return data
version = check('-v', tokens=[b'revision: 4.99.7'])
check('--version', same=version)
help_text = check('-h', tokens=[b'lsof 4.99.7', b'-a AND', b'-t terse', b'+D', b'-F?'])
check('--help', same=help_text)
fields = check('-F?',tokens=[b'field description'])
ids = set(re.findall(rb'^\s*([a-zA-Z0-9])\s+', fields, re.M))
if not set(bytes([i]) for i in b'pcftinuLPT0') <= ids:
    sys.exit('missing required field IDs')
check('-i','-F?',same=fields)
check('-i4TCP:8080','-nP','-F?',same=fields)
check('-i6','-F?',same=fields)
