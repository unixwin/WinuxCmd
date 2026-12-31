# WinuxCmd on Linux — dirname through join

**All 17 applets linked as isolated Rust executables on main. All 17 C++ registration probes stopped at the same missing header.** Eight of the executables still failed to read ordinary Linux filenames. The prototype fixes those reads and a related wildcard bug that could select a different file. The Windows host, the unfiltered command registry and the optional file-classification engine remain separate integration problems.

| Measured here | Main `5a7517d4` | Prototype `5d1d5ece` |
|---|---:|---:|
| Isolated Rust executables linked, default features | 17/17 | 17/17 |
| C++ registration probes compiled | 0/17 | 0/17 |
| Existing applet-module tests passed, distinct test names | 153/153 | 153/153 |
| Literal-name reads matching the ordinary-name control | 0/24 | 24/24 |
| Direct wildcard probes selecting the intended file | 0/3 | 3/3 |
| `file` linked with `host-zlib` and no C++ provider | No | No |

The [replay script](c65-wx-dive-commong-2.py) runs one target at a time. The baseline was an archive of `origin/main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`. The second run used the branch source at `5d1d5eceab4b85ea0d413e94b29288d03742d212`. Both runs used fresh output directories. No full product, workspace-wide command library, FFI static library or driver build was attempted. All runtime observations come from direct execution of the isolated binaries. No system shell was used as a comparison oracle.

## Per-applet build record

Bare Rust paths below are relative to [rust2/crates/winux-cmds/src](../rust2/crates/winux-cmds/src). `core/` denotes [rust2/crates/winux-core/src](../rust2/crates/winux-core/src). C++ registration filenames are relative to [src/commands](../src/commands). Source locations refer to main except where marked as prototype locations.

In each row the registry number is the line in `lib.rs`. The C++ pair gives the PCH include and the call into the bridge. **Every row** produced the following first C++ error on both runs, with compiler exit 1. The two grep aliases compile the same translation unit separately.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
```

Rust “none” means the individual binary linked with Cargo exit 0 on both runs. The tests column counts passing tests in the named module before → after. Each row had zero module-test failures and zero ignored tests. The final column identifies the applicable host route and shared fixes. The registry barrier applies to every row.

| Applet | Registry and Rust entry | C++ include → bridge | First Rust error | Tests | Shared work |
|---|---|---|---|---:|---|
| dirname | 215 · `dirname.rs:40` | `dirname.cpp:10 → 45` | none | 3 → 3 | Host, byte-preserving argv |
| dos2unix | 348 · `line_endings.rs:2088` | `dos2unix.cpp:10 → 105` | none | 13 → 13 | Streaming host, fsutil, glob |
| echo | 256 · `echo.rs:73` | `echo.cpp:10 → 122` | none | 13 → 13 | Host, byte-preserving argv |
| egrep | 323 · `grep/mod.rs:168` | `grep.cpp:11 → 2285` | none | 23 → 24 | Streaming host, fsutil, grep walk |
| envsubst | 400 · `envsubst.rs:154` | `envsubst.cpp:7 → 33` | none | 4 → 4 | Streaming host, environment bytes |
| expand | 275 · `expand.rs:477` | `expand.cpp:10 → 53` | none | 9 → 9 | Streaming host, fsutil |
| expr | 325 · `expr.rs:741` | `expr.cpp:11 → 48` | none | 3 → 3 | Host, byte-preserving argv |
| factor | 258 · `factor.rs:66` | `factor.cpp:10 → 66` | none | 9 → 9 | Streaming host |
| false | 210 · `truefalse.rs:63` | `false.cpp:10 → 49` | none | 5 → 5 | Host |
| fgrep | 324 · `grep/mod.rs:189` | `grep.cpp:11 → 2299` | none | 23 → 24 | Streaming host, fsutil, grep walk |
| file | 406 · `file.rs:1291` | `file.cpp:10 → 405,408` | none by default, link failure with `host-zlib` | 18 → 18 | Both host routes, fsutil, glob, native file types and magic provider |
| free | 338 · `free.rs:349` | `free.cpp:10 → 87` | none | 2 → 2 | Host, readable procfs |
| getopt | 335 · `getopt.rs:574` | `getopt.cpp:8 → 44` | none | 4 → 4 | Host, byte-preserving argv |
| hexdump | 366 · `hexdump.rs:1691` | `hexdump.cpp:10 → 77` | none | 28 → 28 | Streaming host, fsutil, glob |
| hmac256 | 365 · `hmac256.rs:73` | `hmac256.cpp:7 → 49` | none | 2 → 2 | Streaming host, fsutil |
| infocmp | 363 · `infocmp.rs:298` | `infocmp.cpp:5 → 34` | none | 2 → 2 | Host, system terminfo for broader coverage |
| join | 270 · `join.rs:719` | `join.cpp:10 → 82` | none | 15 → 15 | Streaming host, fsutil |

There were 176 → 178 passing test executions. Both `grep::` runs exercise the same suite, including `grep/tests.rs:278–294` for both wrappers. Deduplicating by full test name gives 153 → 154, with every baseline name present after the change. The extra name is the Unix grep regression. The module filter also includes siblings where they share a source module, such as `true` with `false`, `unix2dos` with `dos2unix` and `tput` with `infocmp`. The counts cover Rust module tests only. The product-dependent C++ tests and differential gate were outside the isolated runs.

## Why the product routes are blocked

### Windows host and bridge

`CMakeLists.txt:52–58,74–80,611–618` puts these registrations behind Rust support. Turning it off drops the commands. `src/pch/pch.h:18–32` unconditionally includes `winsock2.h`, `windows.h`, `io.h` and other Windows SDK/CRT headers. The compiler stopped before resolving the C++ module imports. The following dependencies come from tracing the source past that point.

- The plain route is `src/bridge/rust2_bridge.cppm:1135–1152,624–630`. The streaming route at `1240–1244,1017–1028` joins it in `run_v4` at `541–576`. Even `false` constructs `HostCall` at line 545. Lines 52–74 and 134–145 use `GetEnvironmentStringsW`, `FreeEnvironmentStringsW`, `DWORD` and `GetCurrentDirectoryW`. Stream facts use `HANDLE`, `GetStdHandle`, `GetConsoleMode` and `GetFileType` at 286–314.
- Streaming adds `stdin_feed_read` at 666–684, with Win32 byte counts, `GetLastError` and Windows EOF codes. `src/utils/file_io.cppm:366–368,475–494` supplies `_setmode(_fileno(stdin), _O_BINARY)` and `ReadFile`. A Linux host needs native stdin, EOF and pipe errors along with native environment, cwd and terminal facts.
- `CMakeLists.txt:748–766,782–789,803–820` selects MSVC targets, consumes `winuxcmd_ffi.lib`, enables `winux-cmds/host-zlib` and propagates libraries including `kernel32`, `advapi32`, `ws2_32` and `ntdll`. A Linux entry can instead supply `Io`, `Ctx` and `HostServices` through the Rust API. `rust2/crates/winuxcmd-driver/src/main.rs:349–378` illustrates that route. Keeping the C++ route entails a platform-specific PCH, bridge and target/link selection as well.

### Command registry

A direct Rust call still needs a usable set of modules. `lib.rs:101,207–212,410–438` unconditionally brings in `test_cmd` for `test` and `[`. The driver and FFI depend on `winux-cmds` at `rust2/crates/winuxcmd-driver/Cargo.toml:14–17` and `rust2/crates/winuxcmd-ffi/Cargo.toml:30`. I checked just that sibling with its real `fsutil`, `fs_win` and `modemap` modules. Both runs returned Cargo 101 with this first error.

```text
error[E0433]: cannot find `windows` in `os`
   --> sibling/test_cmd.rs:676:18
676 |     use std::os::windows::fs::MetadataExt;
```

`test_cmd.rs:690` then produced E0599 on `Metadata::file_attributes()`. Lines 672–700 assume a Windows system-attribute FIFO marker. Gate the module and its registry rows together for a portable subset, or use Unix `FileTypeExt::is_fifo` on native metadata and retain the marker probe on Windows. This isolated sibling failure establishes a concrete obstacle to reusing the whole registry. It does not establish the error order or completeness of any larger build.

## Eight applets that opened the wrong path

On main, `fsutil.rs:234–273` passes string operands to `core/path.rs:759–788`. That function maps `/dev/null` to `NUL` (`core/path.rs:189–205`), folds drive syntax (`325–338`), and replaces literal colons with U+F03A (`357–381`). The subsequent `literal_operand_path` can prefix a device-stem filename like `NUL.txt` with `\\?\` (`fsutil.rs:278–285,348–355` and `core/path.rs:251–263`). These are active string rewrites on the baseline Linux build. The Win32 FFI in `fs_win.rs:163–170` is already conditional.

Direct wildcard expansion can change the name **before** the reader sees it. On main, `glob.rs:210–224` normalizes the pattern and splits on both slash and backslash. Its existence and directory checks at `157,165–170,217` use `fs_win::api_path`, which still applies Windows normalization in its non-Windows implementation at `fs_win.rs:2024–2036`.

### Prototype

Commit `f24a5556` preserves the empty-operand check and then calls `winux_core::abs_path` on Unix (`fsutil.rs:235–244` on the branch, `core/lib.rs:425–434`). Absolute operands keep their bytes. Relative ones use the injected cwd. The grep walker also skips Windows name recognition, colon substitution, drive reconstruction and extended-path retries on Unix (`grep/walk.rs:591–601,641–644` on the branch). Commit `5d1d5ece` applies the same resolution during globbing and uses native separators (`glob.rs:107–110,138,151–157,170–181,223–236` on the branch). Windows keeps its existing path conversions. The changes affect shared callers beyond this sample. Only the applets listed here were exercised as commands.

### Literal fixtures

In a fresh cwd, `plain`, `log:one`, `NUL.txt` and `x:one` each contained `key\talpha\r\n`. `right` contained `key beta\n`. The table shows the status for **each** of the three unusual names, all of which gave the same result per row. Every baseline failure reported `No such file or directory`. I compared status, stdout and stderr to the `plain` control after substituting only the displayed filename. All controls worked on both revisions. The last column is a separate probe.

| Applet and argv, `F` is the input | Status main → branch | Branch observation for `F` | `/dev/null` status main → branch |
|---|---:|---|---:|
| `dos2unix -O F` | 2 → 0 | `key\talpha\n` | 2 → 0, skipped non-regular file |
| `egrep 'key\|other' F` | 2 → 0 | Matched the full original line | 2 → 1, no match |
| `expand F` | 1 → 0 | `key     alpha\r\n` with five spaces | 1 → 0, empty |
| `fgrep key F` | 2 → 0 | Matched the full original line | 2 → 1, no match |
| `file -b F` | 0 → 0 | `cannot open` changed to `ASCII text, with CRLF line terminators` | 0 → 0, `cannot open` changed to `empty` |
| `hexdump -C F` | 1 → 0 | Final offset `0000000b` | 1 → 0, empty |
| `hmac256 test F` | 1 → 0 | Same digest as `plain`, followed by the requested name | 1 → 0, digest emitted |
| `join F right` | 1 → 0 | `key alpha\r beta\n` | 1 → 0, empty |

### Wrong-file check

I then created `log<U+F03A>one` containing `other\r\n` alongside `log:one`. Both aliases searching for `key` in `log:one` went from status 1 to 0. With `--devices=skip` both also went from 1 to 0 on an ordinary file named `NUL` containing `key\n`. The wildcard probes passed `log:*` directly, without shell expansion. All returned 0 on both revisions, so the evidence is in their output.

| Probe | Main | Branch |
|---|---|---|
| `dos2unix -O` | `other\n` | `key\talpha\n` |
| `file` | Displayed `log<U+F03A>one` | Displayed `log:one` |
| `hexdump -C` | `other..`, offset `00000007` | `key.alpha..`, offset `0000000b` |

### Source trail for each file reader

- **dos2unix** uses `line_endings.rs:209–210,1162–1176,1505–1516` for resolution, regular-file checks and `-O` reads. `1844–1850` expands wildcards first. `GetConsoleOutputCP` and `kernel32` are guarded at `1813–1820`. The other branch returns 0 and selects code page 437 at `1822–1840`. With `-iso` and stdin `a\r\n` I saw both code-page messages, `a\n` and status 0.
- **egrep** prepends `-E` at `grep/mod.rs:168–185`. **fgrep** prepends `-F` at `189–204`. They share `grep/walk.rs:264–275,344–357,375–393,591–666`. On main this checks a carrier filename before the literal name and treats `x:one` as drive-relative. Both wrappers emitted their own warning. Both `-P x` probes exited 2 with the disabled-Perl message at `grep/mod.rs:540–547`. The C++ comments at `grep.cpp:2277–2285,2297–2299` predict a matcher conflict, but the observed diagnostic differs. Neither alias calls the `grep` PCRE2 split at `2261–2264`. Compiling that shared C++ file still pulls in `_get_osfhandle`, `HANDLE` and `GetFileInformationByHandleEx` at `24–41`.
- **expand** checks metadata via `resolve`, reads through `fsutil::read_operand_all` and maps a failed read to a missing-file diagnostic (`expand.rs:537–572`). **join** uses the same reader and probes metadata again on error (`join.rs:912–958`). Both then use lossy UTF-8 conversion for content. Their shared open path is `fsutil.rs:152–170`. The prototype leaves the separate synthetic device reader at `fsutil.rs:75–112,153–155` in place.
- **hexdump** resolves format files at `hexdump.rs:1749`, expands operands at `1834–1836` and uses `fsutil::resolve` plus `open_read_operand` at `1907–1927`. The Windows FIFO marker branch in `fs_win.rs:2158–2184` returns false on Linux, allowing ordinary `File::open`. The missing-name report here occurred before any dump was produced.
- **hmac256** uses `digest` and injected reads (`hmac256.rs:10–13,25,105–117`). The file branch calls `fsutil::resolve` then `File::open` at `117–139`. Its failed-open directory test delegates to `fsutil.rs:146–149` and the non-Windows `file_meta` stub, which always returns `Err(2)` at `fs_win.rs:1922–1928`. Native metadata is needed there for reliable error classification. There was no Windows cryptography link error.
- **file** expands operands at `file.rs:1456–1457` and calls `fsutil::resolve` before metadata at `1205–1214`. The Windows `OpenOptionsExt`, `AsRawHandle` and `SetFileTime` code is conditional. Linux uses `File::open` and optionally restores atime via `FileTimes` (`1109–1154`). Two independent limits remain, detailed next.

### Why file needs more than a path fix

**The product feature needs a C++ provider.** `rust2/crates/winux-cmds/Cargo.toml:8–13` leaves `host-zlib` opt-in. The default classifier at `file.rs:946,1276–1280` worked. `file -m db NUL` returned 1 on both runs and reported that `--magic-file` is unsupported on Windows even on this Linux host (`1545–1564`).

With the product feature enabled, Cargo exited 101 on both revisions. The first error was ``error: linking with `cc` failed: exit status: 1``. The first unresolved symbol was `winux_file_close`, followed by `winux_file_open` and `winux_file_inspect`. `file.rs:1015–1034,1619–1634` requests the callbacks. Their definitions are inside `file.cpp:311,335,349` with magic and compression headers at `12–15`. Keep the built-in mode for a reduced Linux build or extract and link the callback provider independently of the Windows registration.

**A native FIFO blocks the default probe.** I created a named pipe with `os.mkfifo` and no writer. `file -b stream` timed out at the one-second limit on both runs. `file.rs:1250–1271` asks only about Windows FIFO markers, then falls through to `read_prefix`. The non-Windows marker check is always false (`fs_win.rs:2166–2169`). A Unix file-type check before opening would permit classification without waiting for a writer. Device classification also remains incomplete, as the `empty` result for `/dev/null` shows.

## Nine applets without the shared file-open failure

The plain and streaming host work above applies to every row. These module probes found no additional unconditional Windows API or link dependency in the default Rust implementations.

| Applet | Source and remaining assumptions | Direct result on both revisions |
|---|---|---|
| dirname | `dirname.rs:19–37,40–59` splits on `/` and writes the result. No filesystem lookup. Line 56 converts the name with `to_string_lossy`. | `a/b` produced `a\n`, status 0. The parent of `\xff/a` lost its original byte. |
| echo | `echo.rs:73–84` explicitly assumes Windows UTF-16 argv and converts it before invoking `echo_bytes`. The lower-level byte path already accepts raw bytes. | `-e` with literal `x\ty` produced a tab between the letters, status 0. A raw `ff` argument lost its original byte. |
| envsubst | `envsubst.rs:95–145,217–221` reads injected input and substitutes `ctx.env` values. `core/lib.rs:505–520` provides exact-name lookup. Lines 123 and 144 in `envsubst.rs` convert values lossily. | With `WX=yes`, input `$WX!\n` produced `yes!\n`, status 0. `$RAW` with a single `ff` value lost that byte. |
| expr | `expr.rs:449–463` uses `winux_regex` for basic regex matching. `741–764` materializes UTF-8 string tokens, including verbatim operands. | `2 + 3` produced `5\n`, status 0. The verbatim operation `+` followed by byte `ff` replaced it. |
| factor | `factor.rs:66–69,99–132` uses `argopt`, injected stdin and local number processing. No Windows arithmetic library is involved. The host must supply stdin when there are no operands. | Operand `12` produced `12: 2 2 3\n`, status 0. |
| false | `truefalse.rs:42–55,62–65` calls the common status routine with 1. It uses only injected output for sole help/version operands. | No arguments produced empty stdout and stderr, status 1 as defined by the entry. |
| free | `free.rs:86–158` guards `kernel32`, `GlobalMemoryStatusEx` and `K32GetPerformanceInfo`. `161–190` reads `/proc/meminfo` instead. The default snapshot remains zero if that read fails. | Status 0 with a `Mem:` total of 18440076 in both runs. This environment supplied procfs. |
| getopt | `getopt.rs:118–163,384–395,574–605,679–696` implements parsing and quoting in Rust and reads `GETOPT_COMPATIBLE` and `POSIXLY_CORRECT` from the context. It converts remaining operands to strings. No getopt-win32 link is required here. | `-o a: -- -a fox` produced ` -a 'fox' --\n`, status 0. Passing byte `ff` in place of `fox` replaced it inside the quotes. |
| infocmp | `infocmp.rs:177–225,349–389` uses a built-in table, `TERM` and a special `windows-ansi` entry. The guarded `GetStdHandle` / `GetConsoleScreenBufferInfo` code at `444–495` is called by `tput` at `637–638`. The table has no system terminfo lookup. | `TERM=vt100` produced a built-in VT100 description, status 0. `unknown-wx-type` produced a terminfo error and status 1. |

### Byte fidelity

In all five raw-byte probes the input byte `ff` became the UTF-8 sequence `ef bf bd` with exit 0. The filesystem prototype preserves bytes supplied to the resolver. It cannot recover earlier lossy conversions. A shared Unix `OsStrExt::as_bytes` adapter for argv and environment values would let byte-oriented paths preserve data. Text parsers such as `expr` also need a policy for invalid UTF-8. These probes establish a limitation beyond simple compilation.

## Shared tests and limits

I ran the helper suites separately so that unrelated assertions could not hide the applet results. Counts below are **passed / failed**.

| Suite | Main | Branch | Observed cause or change |
|---|---:|---:|---|
| `fsutil::` | 4 / 3 | 5 / 3 | `native_floor_predicate`, `preserve_root_operand_raw_and_native_roots` and `preserve_root_operand_shell_namespace` failed on synthetic Windows paths. The assertions at `fsutil.rs:865,800,907` moved to `888,823,930`. The new native-name test passed. |
| `fs_win::` | 5 / 0 | 5 / 0 | Same Linux-selected tests in both runs. Windows-only probes were excluded by their existing guards. |
| `glob::` | 0 / 4 | 4 / 1 | Three tests hit the drive-letter assertion in `core/lib.rs:623`. Commit `dfcf208d` returns the native Unix scratch path at branch lines 621–624. Those three and the new collision test passed. `other_drive_dialects_expand` still slices a Linux temp path as if it began with a drive, yielding `/cygdrive//mp/…` (`glob.rs:290–298`, branch 320–328). |
| `winux-core --lib` | 58 / 1 | 58 / 1 | `path::tests::tmp_base_adopts_resolvable_posix_drive_forms` requires the real temp path to start with a drive letter and colon. `core/path.rs:1141–1144` saw `/tmp`. |

I ran the new tests against the unfixed paths first. `fsutil::tests::unix_operands_keep_native_names` obtained a U+F03A spelling, `grep::tests::unix_files_are_not_drive_paths_or_dos_devices` returned 1 for the collision and `glob::tests::unix_globs_keep_colons_and_backslashes` selected the carrier file. All passed with the prototype (`fsutil.rs:760–777`, `grep/tests.rs:321–334` and `glob.rs:264–279` on the branch). No existing failing assertion was disabled.

For each of the eight file readers, `cargo check` succeeded on the branch for both `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`. These are cross-target type checks performed on Linux. Windows linking and execution were not tested.

`git diff --check` passed. File-level `rustfmt --check` still suggests formatting changes in `glob.rs` and `grep/tests.rs`. I compared the suggested edits against the baseline and found no new formatting differences.

## Reproduce

The host reported Linux `6.18.64` x86_64, Rust target `x86_64-unknown-linux-gnu`, `rustc 1.101.0 (4fe83d837 2026-12-22)`, `cargo 1.101.0 (6b5fa4792 2026-12-16)`, `g++ (Debian 14.2.0-19) 14.2.0` and Python `3.12.14`.

Run from the branch root with Cargo on PATH. The script creates a scratch Cargo package with separate binary targets. Each uses symlinks to the real module and required siblings, with real path dependencies on `winux-core` and `winux-regex`. The small main invokes the function named in the registry via `core/lib.rs:338–344` with `ProcessEnv`, the actual cwd, stdin, captured output and the default non-terminal host (`core/lib.rs:216–233`). No Windows headers, host symbols or OS services were stubbed by the script.

```sh
set -eu
if [ -f "$HOME/.cargo/env" ]; then . "$HOME/.cargo/env"; fi
probe="$PWD/cloud-reports/c65-wx-dive-commong-2.py"
d=$(mktemp -d)
mkdir "$d/main"
git archive 5a7517d4 PROJECT_VERSION src rust2/Cargo.toml rust2/Cargo.lock rust2/crates |
    tar -x -C "$d/main"
(cd "$d/main" && python3 "$probe" "$d/baseline") > "$d/baseline.log"
python3 "$probe" "$d/final" > "$d/final.log"
for tree in "$d/main" "$PWD"
do
    (cd "$tree" && CARGO_TARGET_DIR="$d/core-$(basename "$tree")" cargo test \
        --offline --locked --manifest-path rust2/Cargo.toml -p winux-core --lib) || echo "core tests failed"
done
cd "$d/final"
for target in x86_64-pc-windows-msvc aarch64-pc-windows-msvc
do
    for app in dos2unix egrep expand fgrep file hexdump hmac256 join
    do
        cargo check --offline --bin "wx_$app" --target "$target"
    done
done
```

The script runs `g++ -std=c++23 -Isrc -c src/commands/<unit>.cpp -o <scratch-object>`, `cargo build --offline --bin wx_<name>` and `cargo test --offline --bin wx_<name> -- <module>:: --test-threads=1`. The extra targets are `cargo check --offline --bin wx_sibling` and `cargo build --offline --bin wx_file --features host-zlib`. Read the per-command return codes in the two summary logs. The script continues through expected negative probes. Each output directory retains the complete `*.cpp.log`, `*.build`, `*.test`, `sibling.log` and `file.host` diagnostics.
