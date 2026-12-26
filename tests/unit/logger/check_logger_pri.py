"""Run python check_logger_pri.py winuxcmd.exe logger or python check_logger_pri.py logger."""
import socket, subprocess, sys, re
if len(sys.argv)<2:
    sys.exit(__doc__)
with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as sock:
    sock.bind(("127.0.0.1",0))
    sock.settimeout(2)
    args = sys.argv[1:] + ["-n","127.0.0.1","-P",str(sock.getsockname()[1]),"-d","-t","test","-p","local3.info","--prio-prefix"]
    result = subprocess.run(args,input=b"<3>alpha\n<11>beta\n<0>gamma\n<7>delta\n",timeout=8)
    print(args, "rc",result.returncode)
    if result.returncode:
        sys.exit(result.returncode)
    expected = {"alpha":155,"beta":11,"gamma":152,"delta":159}
    actual = {}
    for _ in expected:
        data = sock.recv(4096).rstrip(b"\0\r\n")
        actual[data.split()[-1].decode()] = int(re.match(rb"<(\d+)>",data)[1])
    print("PRI",actual,"expected",expected)
    sys.exit(int(actual!=expected))
