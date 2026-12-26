"""Refs #2221 | UNVERIFIED-BY-CAPTAIN
Windows 10 1809+ with ConPTY and Python 3.10+ (normal user).
py -m pip install pywinpty==3.1.2
py check2221.py winuxcmd.exe [--input B.txt]
py check2221.py --self-test
Each invocation creates a new evidence folder. Exit 0 exact, 1 product
difference, 2 inconclusive. pywinpty captures decoded VT, not raw wire bytes.
"""
import argparse, ctypes, hashlib, json, os, re, subprocess, sys, tempfile, time
from pathlib import Path

START, END = b"WX2221BEGIN", b"WX2221END"
CSI = re.compile(rb"\x1b\[[0-?]*[ -/]*[@-~]")
OSC = re.compile(rb"\x1b\].*?(?:\x07|\x1b\\\\)", re.S)
ROOT = Path(__file__).resolve()

def payload(raw):
    data = CSI.sub(b"", OSC.sub(b"", raw)).replace(b"\r",b"").replace(b"\n",b"")
    if data.count(START)!=1 or data.count(END)!=1 or data.index(START)>=data.index(END):
        raise ValueError("missing or ambiguous console markers")
    return data.split(START)[1].split(END)[0]

def stats(ref, got):
    i = next((n for n,(x,y) in enumerate(zip(ref,got)) if x!=y),min(len(ref),len(got)))
    positions = [m.start() for m in re.finditer(b"\xef\xbf\xbd",got)]
    return dict(exact=ref==got, delta=len(got)-len(ref), replacements=len(positions),
                offsets=positions[:32], first=None if ref==got else i,
                mod8192=None if ref==got else i%8192,
                expected=ref[i:i+16].hex(), actual=got[i:i+16].hex())

def verdict(ref, pipe, control, live):
    if pipe!=ref or control!=ref:
        return 2
    return int(live!=ref)

def worker(mode, exe, folder):
    from ctypes import wintypes as w
    k=ctypes.WinDLL("kernel32",use_last_error=True)
    k.GetStdHandle.restype=w.HANDLE
    h=k.GetStdHandle(-11)
    k.WriteConsoleW.argtypes=[w.HANDLE,w.LPCWSTR,w.DWORD,ctypes.POINTER(w.DWORD),w.LPVOID]
    def write(s):
        n=len(s.encode("utf-16-le"))//2
        done=w.DWORD()
        if not k.WriteConsoleW(h,s,n,ctypes.byref(done),None) or done.value!=n:
            raise OSError("short or failed WriteConsoleW",done.value,n)
    src=Path(folder)/"input.bin"
    write(START.decode())
    if mode=="control":
        write(src.read_bytes().decode())
        rc=0
    else:
        with src.open("rb") as f, (Path(folder)/"stderr.bin").open("wb") as err:
            rc=subprocess.run([exe,"tr","a","a"],stdin=f,stdout=sys.stdout,stderr=err,timeout=30).returncode
    write(END.decode())
    (Path(folder)/(mode+".rc")).write_text(str(rc))
    time.sleep(.25)

def capture(mode, exe, folder):
    from winpty import PtyProcess
    from winpty.enums import Backend
    cmd=[sys.executable,str(ROOT),"--worker",mode,exe,folder]
    p=PtyProcess.spawn(cmd,dimensions=(120,1024),backend=str(Backend.ConPTY))
    with (Path(folder)/(mode+".vt")).open("wb") as out:
        try:
            while True:
                s=p.read(8192)
                if not s: continue
                out.write(s.encode())
        except EOFError:
            pass
        finally:
            p.close()

def run(exe, source):
    if os.name!="nt": raise RuntimeError("Windows ConPTY required")
    exe=str(Path(exe).resolve(strict=True))
    folder=Path(tempfile.mkdtemp(prefix="wx2221-",dir=os.getcwd()))
    print(folder,flush=True)
    ref=Path(source).read_bytes() if source else ("中文abc🙂汉🚀z"*5000).encode()
    if not ref or any(ord(c)<32 or c in "\x7f\ufffd" for c in ref.decode()) or START in ref or END in ref:
        raise ValueError("use printable UTF-8, no line breaks, markers or U+FFFD")
    (folder/"input.bin").write_bytes(ref)
    result=dict(exe=exe,sha256=hashlib.sha256(Path(exe).read_bytes()).hexdigest(),
                input_sha256=hashlib.sha256(ref).hexdigest(),size=len(ref))
    with (folder/"input.bin").open("rb") as f:
        r=subprocess.run([exe,"tr","a","a"],stdin=f,capture_output=True,timeout=30)
    (folder/"pipe.bin").write_bytes(r.stdout)
    (folder/"pipe.err").write_bytes(r.stderr)
    result["pipe"]=stats(ref,r.stdout)
    print("pipe",r.returncode,result["pipe"],flush=True)
    r.check_returncode()
    outputs=[]
    for mode in ("control","live"):
        subprocess.run([sys.executable,str(ROOT),"--capture",mode,exe,str(folder)],timeout=50,check=True)
        rc=int((folder/(mode+".rc")).read_text())
        if rc: raise RuntimeError(f"{mode} exited {rc}")
        data=payload((folder/(mode+".vt")).read_bytes())
        (folder/(mode+".bin")).write_bytes(data)
        outputs.append(data)
        result[mode]=stats(ref,data)
    code=verdict(ref,r.stdout,*outputs)
    result["exit"]=code
    report=json.dumps(result,indent=2)
    (folder/"result.json").write_text(report)
    print(report)
    return code

def test():
    ref=("中文abc🙂汉🚀z"*5000).encode()
    assert payload(b"\x1b[2J"+START+ref[:8192]+b"\r\n"+ref[8192:]+END+b"\x1b[0m")==ref
    pos=8192+228
    b=b"x"*pos+"汉".encode()
    bad=b[:pos]+"�汉汉".encode()
    s=stats(b,bad)
    assert (s["delta"],s["mod8192"],s["replacements"])==(6,228,1)
    assert [verdict(b,*x) for x in [(b,b,b),(b,b,bad),(b,bad,bad),(bad,b,b)]]==[0,1,2,2]
    try: payload(START+ref)
    except ValueError: pass
    else: raise AssertionError("accepted truncated stream")
    print("PASS 105000-byte VT, +6B duplicate at mod 228, four verdicts, truncation")

if __name__=="__main__":
    if sys.argv[1:2]==["--worker"]: worker(*sys.argv[2:])
    elif sys.argv[1:2]==["--capture"]: capture(*sys.argv[2:])
    elif sys.argv[1:]==["--self-test"]: test()
    else:
        a=argparse.ArgumentParser(description=__doc__)
        a.add_argument("exe")
        a.add_argument("--input")
        args=a.parse_args()
        try: sys.exit(run(args.exe,args.input))
        except Exception as e:
            print("INCONCLUSIVE",repr(e),file=sys.stderr)
            sys.exit(2)
