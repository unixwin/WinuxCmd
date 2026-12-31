# WinuxCmd on Linux · base32 through dircolors

**All 17 Rust entry points compiled and linked in isolation on both revisions. All 17 C++ registrations failed at the same Windows header.** The most consequential runtime failure was silent. With a disposable file named `NUL` in the working directory, `dd of=/dev/null status=none` returned success and replaced that file's contents. The Linux resolver prototype kept it intact and restored access to ordinary Linux filenames in 13 applets.

I tested `main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` and the prototypes through `964db0b7` on `codex/c64-wx-dive-commong-1`. All results below come from this Linux environment. No product, full command crate, driver or FFI library build was attempted.

| Measured result | Main | With prototypes |
|---|---:|---:|
| Rust entry points linked / attempted | 17/17 | 17/17 |
| C++ registration objects compiled / attempted | 0/17 | 0/17 |
| Existing distinct Rust applet tests passed / run | 146/146 | 146/146 |
| New Rust applet regression tests passed / run | — | 2/2 |
| Shared helper tests passed / run, including new resolver and glob tests after the changes | 51/58 | 53/60 |
| File probes matching ordinary-name controls for `in:put` and `NUL.txt` | 0/26 | 26/26 |
| Wildcard probes finding the file under `in:put/` | 0/6 | 6/6 |
| Directory probes returning internal status 125 among the three encoders and `cmp` | 4/4 | 0/4 |

## Isolated builds and first errors

`CMakeLists.txt:52–58,80,615–618` lists the Rust replacements and removes their registrations when Rust support is off. Each `src/commands/<name>.cpp` delegates to Rust. The table gives the include line and the actual bridge call lines in each file. Each `winsock2.h` entry refers to this first compiler error, unchanged on rerun.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
```

Rust paths below are relative to [rust2/crates/winux-cmds/src](../rust2/crates/winux-cmds/src/). `core/` denotes [rust2/crates/winux-core/src](../rust2/crates/winux-core/src/). References use the prototype revision unless marked **main**. The registry column is the source line in `lib.rs`. For every row, both the executable and the separate `--test` build returned 0 on each revision. **There was no Rust compile or link error in any applet.** Warnings included unused imports and unused helper functions.

| Applet | C++ include → bridge call(s) | First C++ error, both runs | Registry → Rust entry | Passed tests, before → after |
|---|---|---|---|---:|
| base32 | `base32.cpp:10 → 59,61` | winsock2.h | `230 → basenc.rs:244` | 7 → 8 |
| base64 | `base64.cpp:10 → 62,64` | winsock2.h | `229 → basenc.rs:240` | 7 → 8 |
| basename | `basename.cpp:10 → 58` | winsock2.h | `213 → basename.rs:56` | 5 → 5 |
| basenc | `basenc.cpp:11 → 54` | winsock2.h | `334 → basenc.rs:683` | 7 → 8 |
| cal | `cal.cpp:6 → 62` | winsock2.h | `327 → cal.rs:258` | 3 → 3 |
| clear | `clear.cpp:10 → 46` | winsock2.h | `395 → clear.rs:31` | 2 → 2 |
| cmp | `cmp.cpp:8 → 46` | winsock2.h | `372 → cmp.rs:265` | 3 → 4 |
| col | `col.cpp:10 → 56` | winsock2.h | `377 → col.rs:775` | 15 → 15 |
| column | `column.cpp:10 → 90` | winsock2.h | `405 → column.rs:1185` | 19 → 19 |
| comm | `comm.cpp:10 → 57,59` | winsock2.h | `378 → comm.rs:284` | 3 → 3 |
| csplit | `csplit.cpp:11 → 72` | winsock2.h | `292 → csplit.rs:728` | 15 → 15 |
| cut | `cut.cpp:8 → 68` | winsock2.h | `282 → cut.rs:349` | 6 → 6 |
| d2u | `d2u.cpp:10 → 106` | winsock2.h | `349 → line_endings.rs:2092` | 13 → 13 |
| date | `date.cpp:13 → 185` | winsock2.h | `305 → date.rs:2637` | 16 → 16 |
| dd | `dd.cpp:3 → 78,80` | winsock2.h | `379 → dd.rs:1037` | 20 → 20 |
| diff | `diff.cpp:10 → 134` | winsock2.h | `390 → diff.rs:1629` | 9 → 9 |
| dircolors | `dircolors.cpp:10 → 56` | winsock2.h | `329 → dircolors.rs:765` | 10 → 10 |

Each executable selected its own registry function. The three encoders ran the **same** `basenc::tests` suite separately. The totals count each qualified test name once. The `d2u` row covers the entire `line_endings::tests` family, including its alias test. The file probes invoked `d2u_cmd` itself. No applet test failed or was ignored. Platform-gated tests such as `csplit.rs:1514–1516` were absent from the Linux binaries.

## Shared barriers and fixes

### Registration, host and link

For **every row**, a Linux host can call the Rust functions directly with `Io`, `Ctx` and `run_contained` (`core/lib.rs:226–243,295–298,338–344`). The probes exercised this route. A production host needs to supply real stream facts via `HostServices` (`core/host.rs:37–64`). The non-Windows driver has examples in `rust2/crates/winuxcmd-driver/src/main.rs:124–127,154–164,215–242` for pipe defaults, `isatty` and terminal geometry.

Keeping the existing C++ route requires work at each of these points.

* **PCH and modules.** `src/pch/pch.h:18–32` imports Winsock, `windows.h`, `fileapi.h`, `handleapi.h`, `io.h` and other SDK headers unconditionally. A second diagnostic run with `-DPCH_H` skipped that header. All 17 then failed with `std: error: failed to read compiled module: No such file or directory` for `gcm.cache/std.gcm`. The isolated GCC invocation has no prebuilt `std` module. A portable registration build needs platform-specific includes and built module dependencies, including `core`, `utils` and `rust2_bridge`.
* **Bridge.** Both `run_command` and `run_command_with_stdin_streaming` in `src/bridge/rust2_bridge.cppm:1135–1150,1240–1244` depend on the host. Lines 286–314 and 551–576 use `HANDLE`, `DWORD`, `GetStdHandle`, `GetConsoleMode`, `GetConsoleScreenBufferInfo` and `GetFileType` to prepare the v4 call. Streaming reads at 663–683 use `file_io::read_stdin_record` (`src/utils/file_io.cppm:475–494`, `ReadFile`). A POSIX backend needs file descriptors, terminal queries, byte reads/writes and errno handling.
* **Link.** `CMakeLists.txt:748–766,787–789,798–820` selects Windows MSVC targets by default, expects `winuxcmd_ffi.lib` and specifies libraries including `advapi32`, `kernel32`, `ntdll` and `ws2_32`. A Linux target needs a native archive and target-specific link dependencies. This is source evidence. The registration probes stopped before that link.

### Rust registry

`lib.rs:24,119,181,207,437–438` includes unrelated platform modules before dispatch. Two standalone probes gave independent evidence for separating platform-specific modules and registry entries from a portable command set.

| Isolated module | First error and cause | Shared fix |
|---|---|---|
| `childproc.rs` | `` error[E0433]: cannot find `windows` in `os` `` at 43:14 on `std::os::windows::process::CommandExt`. The later `raw_arg` calls at 745–746 also failed. `xargs.rs:110,1440–1442` uses that extension too. | Gate Windows process creation and its consumers, or provide POSIX argv handling. |
| `wincon.rs` | `` error: linking with `cc` failed: exit status: 1 `` followed by `rust-lld: error: unable to find library -lkernel32`. The unconditional link and Win32 console declarations are at 60–78. | Compile the Win32 console bindings only for Windows and use host terminal services on Linux. |

These are failures in separate modules. No first error is inferred for a full build.

### Linux pathname and directory handling

**Native operands, commit `7a139fe1`.** On main, `fsutil.rs:234–273` called `core/path.rs:759–788` on Linux. The latter invokes `resolve_pseudo_device` (189–205, `/dev/null` → `NUL`) and `fold_carrier_colons` (357–385, colon → U+F03A). The literal-path code in **main** `fsutil.rs:278–286,348–355` adds a Win32 extended path prefix for DOS device stems such as `NUL.txt`. The new Linux branch at `fsutil.rs:234–245` preserves empty operands and uses `ctx.cwd.join(p)`, which accepts absolute paths unchanged. It skips the Windows shell namespace on Linux, including configured root remapping. The new test at 761–771 failed before the fix with actual `"NUL"` versus expected `"/dev/null"` and passed afterward.

**Directory reads, commit `7670df94`.** Linux allowed the open, then returned `Io(Os { code: 21, kind: IsADirectory, message: "Is a directory" })` in the newly added tests before the fix. Main propagated the read failure through `?` at `basenc.rs:165–167,768–770` and `cmp.rs:488–495`. `core/lib.rs:264–267,315–320` maps this to status 125. The shared encoder reader now handles that error at `basenc.rs:86–130`. `cmp.rs:426–447` checks the open files after its same-path shortcut. Stdin and the shared open behavior of unrelated commands were left alone.

| Probe with directory `d5` | Main | Resolver alone | Final | Final stderr |
|---|---:|---:|---:|---|
| `base32 d5` | 125 | 125 | 1 | `base32: read error: Is a directory` |
| `base64 d5` | 125 | 125 | 1 | `base64: read error: Is a directory` |
| `basenc --base16 d5` | 125 | 125 | 1 | `basenc: cannot open 'd5' for reading: Is a directory` |
| `cmp d5 other` | 125 | 125 | 2 | `cmp: d5: Is a directory` |

All four initially had empty stderr. I replayed the `basenc` case from `rust2/gate/cases/basenc.tsv:47` and invoked the local GNU programs directly with the same argv and `LC_ALL=C`. GNU coreutils 9.7 matched the two single-codec results. GNU `basenc` returned 1 but printed `basenc: read error: Is a directory`. The prototype preserves WinuxCmd's existing diagnostic. GNU diffutils 3.10 matched the final `cmp` status and bytes in both operand orders and with `-s`, `-n 0` and `d5 d5`. The last returned 0 and `-n 0` changed from 0 to 2.

**Wildcard expansion, commit `964db0b7`.** The first two changes fixed direct opens but left a second Windows path conversion in **main** `glob.rs:151–170,210–224`. Before enumeration, it normalized the pattern and passed the directory to `fs_win::api_path` (`fs_win.rs:2024–2036`). The Linux code now uses `fsutil::resolve` for existence checks and enumeration, splits only on slash and preserves drive-like components and backslashes (`glob.rs:105–126,151–155,170–189,229–240`). It still respects the host's wildcard opt-out. The regression test at 268–285 initially got `None` for `in:put/*.txt`. It now passes with both relative and absolute patterns.

I supplied the literal pattern `in:put/*.txt` as argv, with one match `in:put/a.txt` containing `a\nb\n`. The same data was in `other`. I set `WINUX_SHELL_GLOB=native` for this probe because `dd.rs:623–640` requires it for `if=`. No shell expanded the pattern. Each main result below was unchanged at `7670df94`.

| Applet and wildcard call site | Main → final status | Final result |
|---|---:|---|
| `basenc --base16` · `basenc.rs:759–760` | 1 → 0 | `610A620A\n` |
| `cmp` against `other` · `cmp.rs:373–374` | 2 → 0 | Equal, empty stdout |
| `column -t` · `column.rs:1418–1419` | 1 → 0 | `a\nb\n` |
| `d2u -O` · `line_endings.rs:1849–1850` | 2 → 0 | `a\nb\n` and the matched name on stderr |
| `dd if=… status=none` · `dd.rs:632–633` | 1 → 0 | `a\nb\n` |
| `diff` against `other` · `diff.rs:1854–1855` | 2 → 0 | Equal, empty stdout |

## Applet findings

In the following probes, `F` stands for a real file named `in:put` and then `NUL.txt`. Both names gave the stated status change in each row. On main, both produced a missing-file diagnostic. The ordinary-name controls `plain` and `input.` succeeded before and after. The harness created each case in a fresh directory, used `a\nb\n` for input and an identical `other` where needed, and set the input mtime to 1234567890. The exceptions were CRLF input for `d2u` and `DIR 01;34\n` for `dircolors`. I compared status, stdout, stderr allowing for the displayed filename, and any split files. The resolver alone restored all 26 matches. The results held through both subsequent changes.

In addition to the **registration and registry** fixes above, each entry identifies the relevant shared Rust code. The Windows APIs marked as gated are excluded from the Linux builds.

### base32

`basenc.rs:244–246` selects `b64core::base32_codec`. The shared run function reads stdin directly or passes a file to `read_named_input` at 202–215. The codec needs no Windows API. The shared fixes are `fsutil::resolve` through `open_read_operand` (`fsutil.rs:152–161`) and the encoder directory handling. `base32 F` went from 1 to 0 and emitted `MEFGECQ=\n`.

### base64

`basenc.rs:240–242` selects the base64 codec and reaches the same file path at 211. The byte codec in `b64core.rs:68–70,106,157` compiled unchanged. The shared fixes are `fsutil::resolve` and `basenc::read_named_input`. `base64 F` went from 1 to 0 and emitted `YQpiCg==\n`.

### basename

**The tested UTF-8 case needs only the host and registry fixes.** `basename.rs:35–52` strips and splits on slash without opening the operand. `basename a/in:put` returned 0 and `in:put\n` twice. Unix byte names still lose information at `basename.rs:79–83` through `to_string_lossy`. Passing the bytes `61 2f ff` returned `ef bf bd 0a` twice. Keep the original `OsString` supplied by `argopt.rs:526,730` and split its Unix bytes to preserve arbitrary names.

### basenc

`basenc.rs:756–766,778–788` expands wildcard arguments before the named read. This entry also uses the fixes in `fsutil::resolve` and `basenc::read_named_input`. `basenc --base16 F` went from 1 to 0 and emitted `610A620A\n`. The separate `glob` fix above restored expansion under colon-containing directories.

### cal

`cal.rs:53–83` binds `GetLocalTime` with a `SystemTimeWin` struct only on Windows. Lines 85–101 derive the default month from Unix epoch days, with no local offset, and line 392 uses it. **The host and registry suffice for explicit months.** `cal 2 2024` returned 0 and printed February with day 29 twice. The default month differed from local time here. With `TZ=XXX-14` on the afternoon of 2026-12-31 UTC, libc local time and the isolated `date` both showed 2027-01-01. Both versions of `cal` still showed December 2026. A shared local-time provider with `date` would supply the missing offset.

### clear

**The host and registry suffice for ANSI output.** `clear.rs:31–48` writes escape sequences to the injected writer. `clear -x` returned 0 and bytes `1b 5b 48 1b 5b 32 4a` on both runs. Even with `TERM=dumb`, the default emitted the home, erase and scrollback sequences. Terminal-specific behavior would need a capability lookup. No Win32 console API is required by this module.

### cmp

`cmp.rs:373–379,398–424` expands globs and uses `fsutil::resolve` then `File::open` on each operand. The shared fixes are native resolution and the directory check at 436–447. `cmp F other` went from 2 to 0 with empty stdout. The comparison loop at 499–508 can propagate read errors, which explains the pre-fix directory result. Wildcard arguments also benefit from the shared `glob` fix.

### col

**The host and registry suffice for injected streams.** `col.rs:550–555,761–795` uses `col_unicode` width tables and stdin/stdout. It references `fsutil::reason` for errors, so it needs that module to compile, but never resolves a filename. The Win32 raw error mapping in `fsutil.rs:18–26` is gated. `col -b` with `a\x08b\n` returned 0 and `b\n` on both runs.

### column

`column.rs:1439–1445` calls `fsutil::resolve` before its metadata check and read. After the resolver fix, `column -t F` went from 1 to 0 with `a\nb\n`. The wildcard path starts at 1418. Terminal geometry comes through the host, but 1370–1393 reads `LINES` and `COLUMNS` through case-insensitive `core/lib.rs:496–501`. In both builds, four single-letter input lines printed in one tabbed row with an empty environment. Either `columns=9` or `COLUMNS=9` produced four rows. Use exact `EnvSource::get` on Linux for POSIX casing.

### comm

`comm.rs:113–136` reads `-` from injected stdin, prechecks directories with metadata and opens named inputs through `fsutil`. The change to `fsutil::resolve` covers both metadata and open. `comm F other` went from 1 to 0 and printed `\t\ta\n\t\tb\n`. No direct Win32 API is needed.

### csplit

`csplit.rs:827–844` uses `fsutil::resolve` for input. Fixing that resolver changed the status of `csplit F 2` from 1 to 0. The counts were `2\n2\n`, with `xx00` containing `a\n` and `xx01` containing `b\n`. The output prefix has a separate drive-dialect normalization at 766–779 and lexical join at 704–705. Keep that distinction when extending native resolution to `-f`. The default prefix was exercised here.

### cut

`cut.rs:523–552` reaches `fsutil::resolve` via `open_read_operand`. With native path resolution, `cut -b1 F` went from 1 to 0 with `a\nb\n`. The module handles a failed read locally. A directory returned 1 and `cut: d5: read error` both times.

### d2u

`line_endings.rs:2092–2094` selects `Family::Dos2Unix` under its own alias. Lines 209–210 and 1505–1517 resolve the filename through `fsutil::resolve`. After the fix, `d2u -O F` went from 2 to 0 and converted `a\r\nb\r\n` to `a\nb\n`. The `kernel32!GetConsoleOutputCP` binding at 1813–1825 is gated. With `-v -iso` and `a\r\n` both builds reported active code page 0 and selected 437 (1827–1840). Use a host encoding policy for native locale defaults. Wildcards go through `glob` at 1845–1855.

### date

The change to `fsutil::resolve` covers `-f` and `-r` at `date.rs:2834–2854,2890–2902`. `date -u -r F +%s` went from 1 to 0 and printed `1234567890`. Time and locale still need a shared Unix backend. `GetTimeZoneInformation` and `GetLocaleInfoEx` are gated at 738–779 and 2093–2165. The fallback uses UTC and C locale (520–534,647–658,1977–1988). With `TZ=America/New_York`, `LC_ALL=fr_FR.UTF-8` and epoch zero, both builds printed `UTC +0000 January`. POSIX `TZ=EST5` yielded `EST -0500`. `--resolution` returned the fixed `0.000000100` (2904–2906). The clock-setting path at 2812–2831 unconditionally rejects changes. I did not try to set the clock.

### dd

The change to `fsutil::resolve` covers input through `dd.rs:1159–1164` and output through 1192–1212. `dd if=F status=none` went from 1 to 0 and copied `a\nb\n`. With `of=/dev/null`, stdin `payload` and a scratch `NUL` containing `keep`, both exits were 0. The file ended as `payload` before and `keep` after. The native wildcard case additionally needs the `glob` change. Separately, `iflag=directory` on a regular file still returned 0 and copied its bytes, consistent with the no-op flags at 145–155. A POSIX open-flags backend is needed. `fsutil.rs:70–107,152–155` also retains simulated devices ahead of resolution.

### diff

The change to `fsutil::resolve` covers file loading (`diff.rs:1062–1074`, `diff_engine.rs:378–399`) and metadata (430–446 in `diff.rs`). `diff F other` went from 2 to 0 with empty stdout. The isolated build included the real `winux-regex`, `bre`, `diff_engine` and `date`. Unified headers inherit `date::effective_zone`. With `TZ=EST5` and differing files timestamped 1234567890, both builds returned 1 and printed `-0500` in the headers. Native local time therefore belongs in the shared date backend. The wildcard call is at `diff.rs:1854–1855`.

### dircolors

`dircolors.rs:660–686` opens the database through `fsutil::resolve`. With the resolver fix, `dircolors -b F` went from 1 to 0 with `di=01;34:` in the exported value. `IntoRawHandle` and `kernel32!CloseHandle` are Windows-only (690–709). Linux directory reads reached the read-error path with status 1 in both runs. The failed-open fallback uses `fsutil.rs:146–149` and the non-Windows `file_meta` stub returning `Err(2)` in `fs_win.rs:1922–1928`. The stdin path at 504–519 still compares a raw error to Win32 `ERROR_INVALID_HANDLE` (6, `fs_win.rs:45`). A POSIX metadata and errno adapter should classify closed descriptors. Only valid pipe input was checked for stdin.

## Test boundaries and reproduction

The seven shared failures were identical by name before and after. They are outside the applet totals.

* `fsutil::tests::{native_floor_predicate,preserve_root_operand_raw_and_native_roots,preserve_root_operand_shell_namespace}` failed at `fsutil.rs:881,816,923` respectively. The tests feed Windows drive roots and shell roots to host `Path::components` logic (`fsutil.rs:606–646,662–681`). Linux does not parse a drive prefix there.
* `glob::tests::{host_opt_out_disables_wildcard_expansion,literal_relative_and_unmatched_keep_their_contract,posix_absolute_pattern_expands}` hit the absolute-drive assertion at `core/lib.rs:620–627` on Linux scratch paths. `other_drive_dialects_expand` built a drive name from the first byte of a Unix path and failed at `glob.rs:326–334`. None of these tests was disabled.
* I attempted each `tests/unit/<name>/<name>_unit_test.cpp` separately. All 17 stopped on both runs at `tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory` via `tests/framework/winuxtest.h:21`. No Windows pipeline test executable ran. The product differential gate was not run.

As a Windows compatibility check from Linux, I built only the two supporting Rust crates for each installed MSVC target and ran `rustc --emit=metadata --target` on the isolated executable roots. Both main and the final code passed 17/17 for `x86_64-pc-windows-msvc` and 17/17 for `aarch64-pc-windows-msvc`. These checks cover type checking only. No Windows link or execution was tested. The prototypes reuse existing diagnostics and translation keys. No catalog strings, command help, options or versions were added.

The environment reported Linux `6.18.64 x86_64`, `rustc 1.101.0 (4fe83d837 2026-12-22)`, target `x86_64-unknown-linux-gnu`, Cargo `1.101.0 (6b5fa4792 2026-12-16)`, G++ `14.2.0 (Debian 14.2.0-19)` and Python `3.12.14`. System shell **UNCALIBRATED** — `GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu)`. Bash only launched commands. No Bash behavior comparison was used.

The [probe script](c64-wx-dive-commong-1.py) builds only `winux-core` and `winux-regex` with locked offline Cargo. It symlinks the original source modules into independent crate roots, selects the registered entry point, and invokes `rustc --edition=2021` for a binary and a test binary. The executable uses a real `MapEnv`, cwd, locked stdio and `Ctx::new` with captured-stream defaults. It bypasses product dispatch and injects no substitute Windows symbols. Each test binary runs its module's `::tests::` filter with one thread. Shared helper filters run separately. C++ probes use `g++ -std=c++23 -fmodules-ts -Isrc -c`, adding `-Itests` for test files.

To repeat the main matrix from this branch with fresh output paths and the same runner, use the following commands. The report script records expected failures in logs, so inspect the per-module results and `runtime.log` even when Python exits successfully.

```sh
source "$HOME/.cargo/env"
runner="$PWD/cloud-reports/c64-wx-dive-commong-1.py"
work=$(mktemp -d)
git worktree add --detach "$work/main" 5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f
(cd "$work/main" && python3 "$runner" "$work/before")
python3 "$runner" "$work/after"
```

The two supplemental registry checks are expected to fail independently. From the checkout root, run each with the helper library just built.

```sh
src=rust2/crates/winux-cmds/src
rustc --edition=2021 --crate-type=lib "$src/childproc.rs" \
  --extern winux_core="$work/after/target/debug/libwinux_core.rlib" -o "$work/libchildproc.rlib"
rustc --edition=2021 --test "$src/wincon.rs" -o "$work/wincon-tests"
```
