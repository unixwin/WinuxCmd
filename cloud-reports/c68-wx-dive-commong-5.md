# WinuxCmd on Linux · common group 5

**All 15 Rust entry points linked and ran in isolation on Linux. All 15 C++ registrations failed to compile.** The earliest host failures are missing Windows headers. The Rust commands shared a path resolution bug. A Linux check in `fsutil::resolve` restored access to `NUL.txt` for eight applets and stopped `xxd` from creating a local file when writing to `/dev/null`.

I tested `main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` and the resolver prototype at `824731765f766dc4f7ef11c47cb44eaae8c1a086` on `codex/c68-wx-dive-commong-5`. The [companion probe](c68-wx-dive-commong-5.py) builds individual entry points and test harnesses. I did not configure or build the product, the full Rust registry, the FFI library or the driver.

## Build and test evidence

In the table, `.cpp` paths are relative to `src/commands/`. Their three line numbers identify the PCH include, `import rust2_bridge` and the bridge call, in order. Rust command files and `lib.rs` are relative to `rust2/crates/winux-cmds/src/`. The registry line is in that `lib.rs`. `core/` below means `rust2/crates/winux-core/src/`. Line numbers describe the prototype checkout unless marked `main`.

| Applet | C++ source lines | Missing header on both runs | Registry → Rust entry | Rust link before → after | Module tests passed before → after | TSV rows replayed |
|---|---|---|---|---|---|---:|
| toe | `toe.cpp:5,10,38` | `winsock2.h` | `398 → toe.rs:25` | OK → OK | 2 → 2 | 5 |
| tput | `tput.cpp:5,11,33` | `winsock2.h` | `364 → infocmp.rs:555` | OK → OK | 2 → 2 | 6 |
| tr | `tr.cpp:13,20,81` | `io.h` at `tr.cpp:11` | `283 → tr.rs:568` | OK → OK | 16 → 16 | 46 |
| tree | `tree.cpp:10,18,94` | `winsock2.h` | `368 → tree.rs:365` | OK → OK | 16 → 16 | 30 |
| true | `true.cpp:10,17,48` | `winsock2.h` | `209 → truefalse.rs:58` | OK → OK | 5 → 5 | 20 |
| tsort | `tsort.cpp:5,9,32` | `winsock2.h` | `271 → tsort.rs:28` | OK → OK | 7 → 7 | 25 |
| tty | `tty.cpp:10,17,52` | `winsock2.h` | `298 → tty.rs:125` | OK → OK | 11 → 11 | 22 |
| tzset | `tzset.cpp:5,10,29` | `winsock2.h` | `374 → tzset.rs:146` | OK → OK | 4 → 4 | 6 |
| u2d | `u2d.cpp:10,17,107` | `winsock2.h` | `351 → line_endings.rs:2100` | OK → OK | shared 13 → 13 | — |
| unexpand | `unexpand.cpp:10,17,61–62` | `winsock2.h` | `276 → unexpand.rs:211` | OK → OK | 8 → 8 | 27 |
| unix2dos | `unix2dos.cpp:10,17,107` | `winsock2.h` | `350 → line_endings.rs:2096` | OK → OK | same 13 | 16 |
| unlink | `unlink.cpp:10,17,47` | `winsock2.h` | `240 → unlink.rs:130` | OK → OK | 7 → 7 | 22 |
| whereis | `whereis.cpp:12,17,48` | `winsock2.h` | `357 → whereis.rs:214` | OK → OK | 2 → 2 | 12 |
| xxd | `xxd.cpp:5,9,63` | `winsock2.h` | `383 → xxd.rs:905` | OK → OK | 28 → 28 | 133 |
| yes | `yes.cpp:10,20,83` | `winsock2.h` | `392 → yes.rs:59` | OK → OK | 3 → 3 | — |

Every Rust entry point compiled and linked with status 0. Some modules emitted warnings, including unused imports. `readelf -d` showed only `libgcc_s.so.1`, `libc.so.6` and `ld-linux-x86-64.so.2` as needed libraries on each executable in both sets. All C++ attempts returned 1. These are the literal first diagnostics.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
src/commands/tr.cpp:11:10: fatal error: io.h: No such file or directory
```

**Rust tests.** The 14 distinct module suites recorded **124 passed, 0 failed, 0 ignored** on each run. Counts cover complete modules. `toe` includes `tic`, `infocmp` includes `tput`, `truefalse` includes `false` and `line_endings` covers both conversion directions and their aliases. Each alias got its own linked executable. The shared suite counts once.

**C++ tests.** All 14 existing `tests/unit/<name>/<name>_unit_test.cpp` compilation attempts on each side stopped at `tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory`. There was no corresponding `whereis` file. No C++ test ran. The framework imports Windows process support at `tests/framework/winuxtest.h:21–24`. Its launcher uses `CreatePipe` and `CreateProcessW` in `tests/framework/process_win32.cpp:52–54,77`.

**Case replay.** I ran 370 rows from `rust2/gate/cases/<name>.tsv` on each side. **0 rows changed** in status, stdout, stderr or the relative names and contents of regular files left behind. The dashes mark missing tables. The replay used fresh copies of the same fixtures, substituted `$cwd` for the scratch path and fed stdin by pipe. The baseline `xxd` generated the shared dumps for `xx33`–`xx35`. This measures regressions between the isolated binaries. It cannot establish correctness against the three external programs described in `rust2/gate/run-gate.sh:4–7`. It also excludes `cases-posix/` and permission bits.

## What blocks the Windows host on Linux

Every row needs the following shared host work to retain the C++ registration path. These dependencies come from source inspection. Compilation stopped before the link step.

- **PCH and CMake.** `src/pch/pch.h:18–32` includes Winsock, `windows.h`, `fileapi.h`, `handleapi.h` and CRT `io.h` unconditionally. Split the portable includes from the Windows SDK and guard direct CRT includes too. `CMakeLists.txt:80,611–619` removes these registrations when Rust is disabled. With Rust enabled, `CMakeLists.txt:748–766,816–820` defaults to a Windows MSVC triple, names `winuxcmd_ffi.lib` and links libraries including `kernel32`, `advapi32`, `ws2_32`, `shell32` and `ole32`. Select the native target, archive and libraries per platform.
- **`src/bridge/rust2_bridge.cppm`.** Even a command that ignores its environment reaches `HostCall` and `compute_host_facts` at lines 541–551. Lines 52–74 and 134–145 call `GetEnvironmentStringsW` and `GetCurrentDirectoryW`. Lines 286–333 use `HANDLE`, `DWORD`, `GetStdHandle`, `GetConsoleMode`, `GetConsoleScreenBufferInfo`, `GetFileType` and `SetFilePointerEx`. Supply cwd, environment and descriptor metadata from a Linux host through `Ctx` and `HostServices` (`core/lib.rs:237–242`, `core/host.rs:38–63`). The Rust registry dispatch contract is in `lib.rs:437–438`.
- **Streaming I/O.** The stdin callback at bridge lines 663–684 reads through a Windows handle and translates `GetLastError`. Lines 1240–1244 select this path. Lines 1255–1260 also enable live stdout via `WriteFile` at line 486. Use descriptor reads and writes with EOF and broken-pipe handling for Linux. `core/lib.rs:276–284` already recognizes Rust `BrokenPipe`.

## Shared prototype and measured effects

On `main`, `fsutil.rs:234–273` sent Linux operands through the Windows namespace rules. `core/path.rs:189–205,759–776` turns `/dev/null` into `NUL`. `core/path.rs:251–263` recognizes the reserved stem in `NUL.txt`, then `fsutil.rs:278–286,348–355` on `main` adds a literal `\\?\` prefix. Both spellings pointed at the wrong object here.

The prototype keeps the empty operand check and returns `ctx.cwd.join(p)` on Linux at `fsutil.rs:235–246`. This preserves an absolute path and anchors a relative one to the injected cwd. It bypasses the Windows shell mappings for **all** Linux callers of this helper. Other targets retain their existing path. Both new regression tests (`fsutil.rs:762–778`) failed against the original resolver and passed with the change. The original empty-operand test also passed.

Each row below used a fresh directory. Numbers are process exit statuses. `\n`, `\r` and `\t` represent actual bytes. For `whereis` and `xxd` in particular, exit status alone would miss the defect.

| Invocation and fixture | Before | After |
|---|---|---|
| `tree NUL.txt`, regular file | 1, cannot access | 0, printed `$cwd/NUL.txt` |
| `tsort NUL.txt`, `a b\n` | 1, no such file | 0, `a\nb\n` |
| `u2d NUL.txt`, `a\n` | 2, skipped and unchanged | 0, file contained `a\r\n` |
| `unexpand NUL.txt`, eight spaces then `x\n` | 1, no such file | 0, `\tx\n` |
| `unix2dos NUL.txt`, `a\n` | 2, skipped and unchanged | 0, file contained `a\r\n` |
| `unlink NUL.txt`, regular file | 1, file remained | 0, file removed |
| `whereis -b -B . -f NUL.txt`, regular file | 0, `NUL.txt:` | 0, `NUL.txt: $cwd/NUL.txt` |
| `xxd -p NUL.txt`, `A` | 2, no such file | 0, `41\n` |
| `tsort /dev/null` | 1, no such file | 0, empty stdout |
| `unexpand /dev/null` | 1, no such file | 0, empty stdout |
| `xxd -p - /dev/null`, stdin `A` | 0, created `NUL` containing `41\n` | 0, no file created |

The change is confined to `resolve`. `fsutil.rs:122–133,152–161` still handles synthesized devices separately, including an explicit `open("NUL")` for some writes. `glob.rs:210–224` and `fs_win.rs:2024–2036` still normalize wildcard paths separately. The literal-path results do not cover those paths.

## Per-applet findings and next fixes

The C++ host work above applies to every entry. The findings below separate it from the behavior of the Rust command body. Unless the before/after table shows a change, the observations below held on both runs.

### toe

`toe.rs:62–70` unconditionally reports missing Windows terminfo support for `-a`, `-s`, `-u`, `-U` and `-v`. `toe -a` returned 0 with that diagnostic and empty stdout. With no arguments it printed the four hard-coded rows at `toe.rs:85–92`, starting with `windows-ansi`. There is no Linux link failure in this module. Share a native terminfo reader with `infocmp` and `tput` for enumeration and lookup.

### tput

`infocmp.rs:444–495` guards the `kernel32` link, `GetStdHandle` and `GetConsoleScreenBufferInfo` with `cfg(windows)`. The non-Windows function at lines 494–495 leaves the table values untouched. `tput -T xterm cols lines` returned 0 and printed `80\n24\n` despite the injected host size of 111 × 39. The values came from `infocmp.rs:102–109,637–651`. Lookup also defaults unknown terminals to xterm (`infocmp.rs:177–226`). Use the terminfo reader and `HostServices::console_size`. The driver's Linux `ioctl(TIOCGWINSZ)` implementation is at `rust2/crates/winuxcmd-driver/src/main.rs:215–239`.

### tr

`tr.cpp:10–13` includes CRT `io.h` before the PCH. Guard or remove this include and port the live bridge selected at `tr.cpp:81`. The byte loop at `tr.rs:823–865` uses injected reads and writes. Translating `a-z` to `A-Z` returned 0 and changed `a\x00b\r\n` to `A\x00B\r\n`. No Windows API blocked this Rust path.

### tree

`tree.rs:431,475–493` resolves the output file and named roots through `fsutil::resolve`. The prototype fixed the named root. Hidden-file detection already switches from Windows `MetadataExt::file_attributes` to dot names (`tree.rs:151–162`). A second issue remains. With `plain` a regular file, `tree plain/child` returned 1 and printed `Invalid argument`. `tree.rs:144–148,498–502` passes positive Linux errno values to `fs_win.rs:2091–2115`, whose directory error is Windows code 267. Use `fsutil::reason` (`fsutil.rs:13–37`) for Linux `ErrorKind` values.

### true

`truefalse.rs:42–60` examines a sole help/version operand, writes through `Io` and returns the requested status. `true --help x` returned 0 with both streams empty. There is no applet-specific Windows dependency here. The shared host and registration changes suffice for the tested path. The product dispatcher owns sole help/version handling (`true.cpp:43–48`).

### tsort

`tsort.rs:61–93` reads injected stdin for `-`. A named operand goes through `resolve` for metadata and `fsutil::read_operand_all` for data. The latter reaches `File::open` through `fsutil.rs:152–170`. The Linux FIFO-marker predicate already returns false (`fs_win.rs:2166–2169`). The resolver fixed both tested file spellings. Port the bridge's streaming stdin path for `tsort.cpp:32`.

### tty

`tty.rs:108–126` gets the terminal bit from `ctx.host.stdio()` but prints `con` for every terminal. A pipe produced `not a tty` and status 1. A real PTY identified as `/dev/pts/0` produced `con` and status 0. `core/lib.rs:85–99` carries only booleans. Extend `HostServices` with an optional terminal name from the Linux host, e.g. via `ttyname_r`. The driver's `isatty` loop at `rust2/crates/winuxcmd-driver/src/main.rs:154–163` supplies only the classification.

### tzset

`tzset.rs:70–113` limits `DynamicTimeZoneInformation` and `GetDynamicTimeZoneInformation` to Windows. The Linux branch at `tzset.rs:134–144,184–190` returned `Europe/Paris` with that `TZ` and `Etc/UTC` with `TZ` absent, both status 0. It never consults the configured system zone. Add host timezone discovery, for example the zoneinfo target of `/etc/localtime`, when the injected environment has no override.

### u2d

`line_endings.rs:2100–2102` passes its own name and `Family::Unix2Dos` to the common converter. `line_endings.rs:209–211,1275–1286` resolves both input and destination through `fsutil`. The fix restored in-place conversion. The Windows code page call is guarded (`line_endings.rs:1812–1840`). The remaining mode problem below affects this alias too. Share the converter fix with `unix2dos` and the streaming stdin bridge with `tsort`.

### unexpand

`unexpand.rs:26–29` imports tab-stop logic from `expand.rs:40–49,95`. That real dependency compiled. `unexpand.rs:428–454` uses injected stdin or a metadata probe followed by `fsutil::read_operand_all`. The resolver fixed the file and null-device cases. The error arm for `read_operand_all` still reports every failure as a missing file at line 450. Use `fsutil::reason` to preserve the Linux error class and supply streaming stdin for `unexpand.cpp:61–62`.

### unix2dos

`line_endings.rs:2096–2098` selects the same family as `u2d`. The shared resolver restored the in-place rewrite. For `-iso` the `kernel32!GetConsoleOutputCP` call is Windows-only. Linux supplies 0 and falls back to 437 (`line_endings.rs:1813–1840`). With stdin `x\n` the command reported both values and emitted `x\r\n` with status 0. Make code page selection an explicit host policy for this family.

**Mode loss in both aliases remains open.** With umask `0022`, each in-place conversion of an ordinary `0700` file returned 0 and left it `0644`, losing execute access and granting group and other read access. `line_endings.rs:1222–1228,1428–1435,1465` creates a temporary file with default permissions, copies only the read-only state and renames it. Ownership switches are no-ops at lines 1885–1886. This needs a separate Unix metadata policy for `convert_new_file`, including restrictive temporary creation and preservation of the intended access bits before replacement. The path prototype leaves these semantics untouched.

### unlink

`unlink.rs:50–77` gates `FILE_ATTRIBUTE_READONLY`, reparse-point checks and Windows `MetadataExt`. Linux already calls `std::fs::remove_file`. The failure was earlier at `unlink.rs:163,178`, which passed the rewritten filename to that function. The resolver fix removed the intended file. This path does not call the non-Windows `fs_win::delete_file` stub at `fs_win.rs:1961–1963`.

### whereis

`whereis.rs:47–52,81–101` uses Linux path separators for `PATH` and guards the Windows search directories. `canonical_dir` and `join_hits` use `fsutil::resolve` (`whereis.rs:67–77,139–153`). The fix restored the literal hit. Separately, `whereis -b -B Dir dir -f tool` printed only `tool:` and returned 0 when only `dir/tool` existed. `whereis.rs:55–65,369–374` lowercases and folds backslashes before deduplication. `whereis.rs:403–417` still tries Windows suffixes. Split out native search rules with case-sensitive Linux directory keys and exact-name lookup.

### xxd

`xxd.rs:1357–1363,1576,1616` uses the shared operand helpers for file reads, output and reverse patches. The fix restored literal input and null output. `xxd.rs:1337–1344` also rejects negative seeks on pipe-class stdin. With a regular file redirected to stdin, `xxd -p -s -1` returned 4 and `Sorry, cannot seek.` The probe inherited the pipe default from `core/host.rs:59–63`. The driver's non-Windows `process_stdin_meta` also always returns pipe (`rust2/crates/winuxcmd-driver/src/main.rs:124–127`). Supply file type and starting offset from the host using `fstat` and `lseek`, matching the disk classification at bridge lines 314–327.

### yes

The product has a separate C++ fast path. `yes.cpp:45–55,82–104` delegates a repeat limit or option handling to Rust. The ordinary repetition loop uses `fwrite`. `_setmode` is guarded, but `io.h` at line 13 and `_doserrno` with `ERROR_BROKEN_PIPE` and `ERROR_NO_DATA` at lines 58–61 are unconditional. Guard these and keep `EPIPE`, or stream through `yes.rs:51–56,93–110`. The Rust implementation returned 0 and wrote `ok\nok\n` with `WINUXCMD_YES_REPEAT_LIMIT=2`. With the reader closed before launch, it returned 141. Its `fsutil` use here is error formatting, independent of path resolution.

## Helper failures outside the applet counts

Each probe run executed `fsutil::`, `glob::` and `fs_win::` separately from the applet counts using the `tree` harness. The baseline recorded **9 passed and 7 failed**. The prototype recorded **11 passed and the same 7 failed**. Both harness runs returned 101. Only the two new resolver tests account for the increase.

- `native_floor_predicate`, `preserve_root_operand_raw_and_native_roots` and `preserve_root_operand_shell_namespace` failed at `fsutil.rs:889,824,931` respectively. They feed Windows volume and namespace strings to host `Path` parsing. The predicates depend on `Component::Prefix` or an anchored configured root (`fsutil.rs:634–649,663–682`).
- `posix_absolute_pattern_expands`, `literal_relative_and_unmatched_keep_their_contract` and `host_opt_out_disables_wildcard_expansion` called `ScratchCtx::posix` at `glob.rs:263,316,351`. Its assertion at `core/lib.rs:620–627` requires a drive letter and colon. `other_drive_dialects_expand` failed at `glob.rs:287–298` after slicing a Linux scratch path as a drive path. Separate Windows dialect fixtures from native Linux path fixtures before using these tests to judge glob support.

## Reproduction

The host reported Debian 13.7, Linux `6.18.64 x86_64`, `rustc 1.101.0 (4fe83d837 2026-12-22)` for `x86_64-unknown-linux-gnu`, `g++ (Debian 14.2.0-19) 14.2.0` and Python 3.12.14. System shell identification only — **UNCALIBRATED**, `GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu)`. No comparison used Bash as an oracle.

The first bare `rustc` attempt on `winux-core` returned 1 at `core/lib.rs:293:35` with ``error: environment variable `WINUXCMD_PRODUCT_VERSION` not defined at compile time``. Direct compilation bypasses `rust2/crates/winux-core/build.rs:12–29`. The probe supplies `1.2.11` from `PROJECT_VERSION`, then compiles the real core as an rlib. This setup error precedes all applet builds.

For each module, the script symlinks its source and the sibling dependencies listed in `MODULES` into a fresh crate root. It also links the `line_endings/` directory for `mod tables`. It uses `rustc --edition=2021 --extern winux_core=…` to link each command through `core/lib.rs:338–344`, then `rustc --test` and `--test-threads=1 <module>::tests::` for the existing tests. C++ probes use `g++ -std=c++23 -fmodules-ts -Isrc -c` and add `-Itests` for the test files. No Windows API stubs were added to the harness.

Run from this branch at the repository root. Use the same script for both source trees. Each output directory gets per-module compiler and test logs. The script collects expected failures, so inspect the individual statuses.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
probe="$PWD/cloud-reports/c68-wx-dive-commong-5.py"
work=$(mktemp -d)
mkdir "$work/base"
git archive 5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f \
  PROJECT_VERSION src tests/framework tests/unit \
  rust2/crates/winux-core rust2/crates/winux-cmds/src | tar -x -C "$work/base"
(cd "$work/base" && python3 "$probe" "$work/A") > "$work/A.log"
python3 "$probe" "$work/B" > "$work/B.log"
python3 "$probe" --replay "$work/A" "$work/B"
```

I also ran `rustc --emit=metadata` on the prototype core and `rustc --test --emit=metadata` for the isolated suites with each installed MSVC target. All 14 suites type-checked for `x86_64-pc-windows-msvc` and all 14 for `aarch64-pc-windows-msvc`. There was no Windows link or execution. The prototype changes no message text, catalog keys or command options.
