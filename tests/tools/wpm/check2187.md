# WPM local install check for #2187

Use Python 3.10+ and a portable x64 build on a disposable runner. From the repository root, adjust the executable paths as needed.

```
python tests/tools/wpm/check2187.py portable/usr/bin/winuxcmd.exe
python3 tests/tools/wpm/check2187.py portable/usr/bin/winuxcmd.exe --wine runtime/bin/wine64
```

Choose the first command on Windows or the second on Linux with Wine. Wine uses a fresh temporary prefix. Set WPM_TEST_DLL_DIR only if your Wine installation needs a separate directory for zlib1.dll.

Two temporary roots use a local file source. Each install explicitly passes --no-path and checks the installed bytes, skipped_declined, changed=false and the reported bin directory. The script also checks the parent process PATH. It does not read the registry or test automatic flag injection in the C++ Pipeline.
