"""python check.py path/to/winuxcmd.exe hexdump   (or a standalone hexdump path)"""
import os, subprocess, sys, tempfile
if len(sys.argv)<2:
    sys.exit(__doc__)
cmd=sys.argv[1:]
plain=b'61 62 63'
red=b' '.join(b'\x1b[31m'+b+b'\x1b[0m' for b in plain.split())
failed=total=0
for mode in ['pipe','file']+(['pty'] if os.name=='posix' else []):
    for opt in ['', '-L','--color','--color=auto','--color=always','--color=never']:
        args=cmd+([opt] if opt else [])+['-e','3/1 "%02x_L[red] "']
        expect=red if opt=='--color=always' or (mode=='pty' and opt in ('','-L','--color','--color=auto')) else plain
        with tempfile.TemporaryFile() as file:
            target=subprocess.PIPE if mode=='pipe' else file
            if mode=='pty':
                import pty
                master,target=pty.openpty()
            r=subprocess.run(args,input=b'abc',stdout=target,stderr=subprocess.PIPE,
                             env=dict(os.environ,TERM='xterm',LC_ALL='C'),timeout=5)
            data=r.stdout
            if mode=='pty':
                os.close(target)
                try:
                    data=os.read(master,4096)
                except OSError:
                    data=b''
                finally:
                    os.close(master)
            if mode=='file':
                file.seek(0)
                data=file.read()
        ok=(r.returncode,data,r.stderr)==(0,expect,b'')
        failed+=not ok
        total+=1
        print('PASS' if ok else 'FAIL',mode,opt or 'default',r.returncode,repr(data),repr(r.stderr))
print(f'{total-failed}/{total} passed')
sys.exit(int(failed!=0))
