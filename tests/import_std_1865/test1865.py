from pathlib import Path
from tempfile import TemporaryDirectory
import subprocess
import sys

paths = [f"CMakeFiles/@cmake_cxx_std@synth_{i}.dir/C_/MSVC/modules/std.compat.ixx.obj" for i in (0,3)]
for case, count, expected in [("both",2,0),("partial",1,1),("BMI-only",0,1),("unknown",0,2),("phony",0,1)]:
    with TemporaryDirectory() as d:
        graph = "rule CXX_COMPILER__test_Release\n  command = echo compile\n"
        for i,path in enumerate(paths):
            graph += f"build {path}.ifc: phony\n"
            if i<count:
                graph += f"build {path}: CXX_COMPILER__test_Release std.compat.ixx\n"
            if case=="phony":
                graph += f"build {path}: phony\n"
        if case!="unknown":
            graph += "build winuxcmd.exe: phony\n  LINK_LIBRARIES = " + " ".join(paths).replace("/","\\") + "\n"
        Path(d,"build.ninja").write_text(graph,encoding="utf-8")
        rc = subprocess.run([sys.executable,Path(__file__).with_name("check1865.py"),"--inspect",d]).returncode
        print(case,rc,flush=True)
        if rc != expected:
            raise SystemExit(f"expected {expected}, got {rc}")
