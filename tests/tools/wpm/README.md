# WPM runtime matrix

Run manually with Python 3.11+ on disposable Windows x64 and Windows ARM64
workers in a console. Supply trusted releases and the matching native bsdtar.
No administrator privileges, live index refresh, global network switch or
persistent PATH change is needed. The harness uses a temporary root, child
environment, local archives, and `wpm.exe --root ... --no-path --yes --json`.
It runs commands through the resulting `bin` entries from outside their payload
directories. Save stdout as JSON Lines. A failed check returns 1. Check for
explicit skips even on success.

## Reproduce the comparison

1. Unpack the appropriate [v1.2.9](https://github.com/unixwin/WinuxCmd/releases/tag/v1.2.9)
   and [v1.2.10](https://github.com/unixwin/WinuxCmd/releases/tag/v1.2.10)
   portable ZIPs as `old` and `current` so each contains `usr/bin/winuxcmd.exe`
   and `usr/bin/winuxcmd-shim.exe`. For a newer build supply its release tree.
2. Save the [pinned official index](https://raw.githubusercontent.com/unixwin/wpm-source/e991c4e75e1dc91accc46b5c1c1db798193240b9/index.json)
   as `assets/index.json`. Download the matching bsdtar artifact as `tar.exe`
   and verify its SHA-256 against the index before executing.
3. For the package run, save the matching Rust, full MinGW and FFmpeg ZIPs
   from the index as `assets/{rust,mingw,ffmpeg}.zip`. The pinned FFmpeg URL
   returned HTTP 404. Use the [Gyan release mirror](https://github.com/GyanD/codexffmpeg/releases/download/8.1.2/ffmpeg-8.1.2-essentials_build.zip)
   from unixwin/wpm-source#291. The harness checks size and SHA-256, replaces
   only download URLs in the selected package records and keeps the pinned
   file mappings. Allow about 8 GiB free. Missing architectures are reported
   as skipped and make the package run incomplete.

```powershell
python -B tests/tools/wpm/matrix.py --old old --current current --tar tar.exe --assets assets > packages.jsonl
python -B tests/tools/wpm/matrix.py --old old --current current --tar tar.exe > recovery.jsonl
```

The second invocation needs only the release trees and tar. Each case installs
a shim package containing a copy of bsdtar and a version marker with the old
engine, switches engines in place, then updates the package. It checks the
receipt, marker, `.wpm/shims.map` target and live entry. A closed loopback
port simulates an unavailable server. A separate case sends Ctrl+Break only
to a new process group after receiving its loopback GET. Both require the
old version to work before retrying with the identical local ZIP. A held
payload may be parked successfully or cause a clean failure. Retry after
releasing the handle must leave version 2.0.0 usable.

For supplementary Linux x64 coverage add `--wine /absolute/path/to/wine64`
with a fresh WINEPREFIX and the standard Z drive mapping. Wine skips the
Windows sharing and console cases. Its process codes are the low eight bits.

## Observed baseline

Debian 13 x86-64, Wine 10.0, bsdtar 3.8.1. The portable x64 ZIP hashes
matched GitHub release digests. Both engines report WPM 0.4.0. The v1.2.10
tag matched main at b8e19c4ef3bd64eb18b458a584139f583f78b78d. v1.2.9 was
95b3456b4a64f4e613af717acf0dbe6fd7a74ac3. All six installs reported
`user_path.changed=false`. The following are observed Wine exit codes.

| Probe | v1.2.9 | main |
| --- | ---: | ---: |
| Install Rust 1.98.1 / MinGW 16.2.0-r3 / FFmpeg 8.1.2 from local ZIPs | 0 / 0 / 0 | 0 / 0 / 0 |
| cargo | 0 | 0 |
| rustc, rustfmt, clippy-driver, compile Rust library | 53 each | 53 each |
| All 19 MinGW commands, four compile/link steps, plain C execution | 0 each | 0 each |
| Run pthread, C++, Fortran outputs | 53 each | 53 each |
| ffmpeg, ffprobe, ffplay versions, generate WAV, probe WAV | 0 each | 0 each |

The map selected `opt/rust/rustc.exe`. Wine reported missing rustc_driver and
std DLLs (loader status c0000135). Running `opt/rust/bin/rustc.exe --version`
directly returned 0. The map selected `opt/mingw/bin/gcc.exe`. Wine reported
missing libwinpthread-1, libstdc++-6 and libgfortran-5 respectively. Adding
only the private MinGW bin to the child WINEPATH made all three outputs run
with exit 0 in both roots. FFmpeg used flat entries.

The fixture installed with v1.2.9 and updated with main (0 → 0). Unavailable
loopback update returned 1, the v1 probe returned 0 and retry returned 0
with the v2 marker, receipt and working `opt/fixture/bin/probe.exe` target.
Windows x64 and ARM64 native runs, held files and Ctrl+Break remain unverified.
Both ARM64 releases contained ARM64 engine and forwarder PE headers. The pinned
index had no windows-arm64 artifact for any of these three packages.

## Small native x64 check

On a disposable Windows x64 worker with Python 3.11+, the two portable roots
and verified tar above, use an existing x64 POSIX MinGW toolchain. Point
`$tool` at its real bin directory containing gcc and its matching runtime.
No full package download, network access during the test or CI changes are
needed. From the candidate checkout in PowerShell run

```powershell
$tool = Split-Path (Get-Command gcc.exe -CommandType Application | Select-Object -First 1).Source
python -Bu tests/tools/wpm/native_smoke.py --old old --current current --tar tar.exe --gcc "$tool/gcc.exe" --runtime "$tool/libwinpthread-1.dll" > native.jsonl
$rc = $LASTEXITCODE
Get-Content native.jsonl
exit $rc
```

The two fixture builds call pthread and report the actual loaded DLL path via
GetModuleFileNameW. Each check requires a matching private path, runtime hash,
build number, receipt and shim target. After switching engines, hold the v1
executable open during update. A successful update must run v2. A failed update
must still run v1. After releasing the handle the next update must run v2.
The JSON Lines include child exit codes and the DLL path. A missing compiler
or runtime is a setup failure. Wine can exercise the package checks with
`--wine` but explicitly skips the held-file step.
