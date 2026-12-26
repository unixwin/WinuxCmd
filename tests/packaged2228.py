r"""Windows: py -3 packaged2228.py path\to\winuxcmd.exe. Wine: set WINELOADER and WINEPREFIX."""
import sys, os, tempfile, subprocess, hashlib, json
from pathlib import Path

exe=Path(sys.argv[1]).resolve(strict=True)
wine=os.name!='nt'
cmd=([os.environ['WINELOADER']] if wine else [])+[str(exe)]
env=dict(os.environ,LC_ALL='C')
env.pop('WINUX_LANG',None)
print(exe,hashlib.sha256(exe.read_bytes()).hexdigest(),flush=True)
base=Path(os.environ['WINEPREFIX'])/'drive_c' if wine else None
failed=0
with tempfile.TemporaryDirectory(prefix='wc2228-',dir=base) as tmp:
    root=Path(tmp).resolve()
    stem='C:\\'+root.name if wine else str(root)
    if len(stem)<3 or stem[1:3]!=':\\':
        sys.exit('Requires a drive-absolute temporary directory')
    f=root/'f1'
    f.write_bytes(b'x')
    name=stem+r'\f1'
    cases=[(name+r'\.\z',name),(name.replace('\\','/')+'/./z',name.replace('\\','/')),
           (name+r'/.\./z',name),(name+r'\z',name)]
    for arg,expected in cases:
        result=subprocess.run(cmd+['mkdir','-p',arg],cwd=root,env=env,capture_output=True,timeout=60)
        err=result.stderr.decode('utf8',errors='replace').replace('\r\n','\n')
        ok=(result.returncode==1 and result.stdout==b'' and
            err==f"mkdir: cannot create directory '{expected}': Not a directory\n"
            and list(root.iterdir())==[f] and f.read_bytes()==b'x')
        print(json.dumps(dict(operand=arg,rc=result.returncode,stdout=result.stdout.decode(errors='replace'),stderr=err,ok=ok)),flush=True)
        failed+=int(not ok)
sys.exit(failed)
