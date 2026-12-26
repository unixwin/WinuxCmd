"""python3 ptx1906.py /path/to/gnu/ptx /path/to/winuxcmd.exe ptx
For a standalone ptx binary omit the final argument. Use GNU 9.4 and LC_ALL=C.
"""
import os, random, subprocess, sys
from pathlib import Path
from tempfile import TemporaryDirectory
os.environ["LC_ALL"] = "C"
oracle, target = sys.argv[1], sys.argv[2:]
assert target
failures = 0

def compare(data, args):
    global failures
    def result(cmd):
        p = subprocess.run(cmd + args, input=data, capture_output=True)
        return p.returncode, p.stdout, p.stderr
    expected, got = result([oracle]), result(target)
    if expected != got or expected[0]:
        failures += 1
        if failures <= 3:
            print(args, data, expected, got)
        return 0
    return 1

samples = ["hello—中文", "中文— hello", "hello world", "alpha beta gamma delta",
           "a b c d e f g h i j k l m n", "one two three four five six seven eight nine ten",
           "longkeyword", "hi, bye! alpha-beta", "one two\nthree four", "aaa bbb ccc ddd"]
options = [["-w", str(w)] for w in range(2, 51, 2)]
options += [["-w", str(w), "-g", str(g)] for w in (10, 22, 31, 42) for g in (1, 2, 5)]
options += [["-w", str(w), "-F", "..."] for w in (14, 20, 30, 40)]
print("matrix", sum(compare((x+"\n").encode(), a) for x in samples for a in options), "/410")
for flags in (False, True):
    random.seed(1)
    passed = 0
    for i in range(600):
        x = " ".join(chr(97+j)*random.randint(1,7) for j in range(random.randint(2,11)))
        args = ["-w", str(random.randrange(8,65))]
        if flags:
            args.extend(["-g", str(random.randrange(1,6)), "-F", random.choice(["...", "/"])])
        passed += compare((x+"\n").encode(), args)
    print("generated, flags", flags, passed, "/600")
with TemporaryDirectory() as tmp:
    path = Path(tmp)/"sample.txt"
    passed = 0
    for x in samples:
        path.write_bytes((x+"\n").encode())
        for a in [[], ["-w","24"], ["-w","78"]]:
            passed += compare(b"", a+[str(path)])
    print("file", passed, "/30")
sys.exit(bool(failures))
