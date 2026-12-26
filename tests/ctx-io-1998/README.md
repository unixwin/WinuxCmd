# Ctx/Io product checks (Refs #1998)

From this directory, run with Python 3 and the product executable.
Supply a matching driver build to also check direct Rust dispatch, buffered ABI and one-byte streaming ABI input.

```powershell
py -3 check.py .\winuxcmd.exe
py -3 check.py .\winuxcmd.exe --driver .\winuxcmd-driver.exe
py -3 live.py .\winuxcmd.exe
```

The first command checks binary stdin, relative paths, environment values and exit status. The last checks that tr emits output before EOF and verifies all output bytes. Both exit zero on success.
