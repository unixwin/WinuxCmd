"""Run with python3 ps_cumulative.py ps or py -3 ps_cumulative.py winuxcmd.exe ps."""
import os
import subprocess as sp
import sys
import time

def send(p):
    p.stdin.write("continue\n")
    p.stdin.flush()

def launch(mode):
    return sp.Popen([sys.executable, __file__, mode], stdin=sp.PIPE,
                    stdout=sp.PIPE, text=True)

def check(cmd):
    def sample(label):
        data = []
        for opts in ([], ["--cumulative"], ["S"]):
            args = cmd + opts + ["-p", str(parent.pid), "-o", "pid=,times=,time=,bsdtime=,pcpu=,c="]
            r = sp.run(args, capture_output=True, text=True, timeout=10,
                       env=dict(os.environ, LC_ALL="C", WINUX_LANG="en"))
            print(label, args, r.returncode, repr(r.stdout), repr(r.stderr), flush=True)
            r.check_returncode()
            pid, seconds, clock, bsd, pcpu, c = r.stdout.split()
            h,m,s = map(int, clock.split(":"))
            if int(pid) != parent.pid or int(seconds) != h*3600+m*60+s:
                raise ValueError("PID or CPU fields disagree")
            minutes, sec = map(int, bsd.split(":"))
            data.append((int(seconds), minutes*60+sec, float(pcpu), int(c)))
        return data
    with launch("parent") as parent:
        try:
            if parent.stdout.readline().strip() != "ready":
                raise RuntimeError("parent failed")
            before = sample("before")
            send(parent)
            cpu = float(parent.stdout.readline())
            live = sample("live")
            send(parent)
            if parent.stdout.readline().strip() != "reaped":
                raise RuntimeError("child wait failed")
            after = sample("reaped")
        finally:
            parent.stdin.close()
    print("child CPU",cpu,"plain/long/BSD",before,live,after)
    if parent.returncode or not 3 <= cpu < 4 or before[0][0] != after[0][0]:
        return 2
    own = before[0][0]
    # procps-ng 4.0.4 keeps TIME and TIMES exclusive even under S.
    if any(row[:2] != (own, own) for row in before + live + after[:1]):
        return 1
    for seconds, bsd, pcpu, c in after[1:]:
        if seconds != own or bsd-own not in (3, 4):
            return 1
        if pcpu <= after[0][2] or c <= after[0][3]:
            return 1
    return int(after[1][1] != after[2][1])

if __name__ == "__main__":
    if sys.argv[1:] == ["child"]:
        start = time.process_time()
        while time.process_time()-start < 3.2:
            sum(range(10000))
        print(time.process_time()-start, flush=True)
        sys.stdin.readline()
    elif sys.argv[1:] == ["parent"]:
        print("ready", flush=True)
        if sys.stdin.readline():
            with launch("child") as child:
                print(child.stdout.readline().strip(), flush=True)
                if not sys.stdin.readline():
                    child.stdin.close()
                    sys.exit(2)
                send(child)
                if child.wait(timeout=10):
                    sys.exit(2)
            print("reaped", flush=True)
            sys.stdin.readline()
    else:
        sys.exit(check(sys.argv[1:] or ["ps"]))
