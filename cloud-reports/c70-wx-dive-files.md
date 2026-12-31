# WinuxCmd file applets on Linux

**12 of 16 isolated Rust entry points linked on the prototype, up from 10 on main.** The two new links are `[` and `test`, which share code. The biggest change among modules that already linked was `rm`. Its suite went from 5 passing and 28 failing to 33 passing and none failing. Every C++ command wrapper still stopped at `winsock2.h`.

The baseline is [main at 5a7517d4](https://github.com/unixwin/WinuxCmd/tree/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f), verified against the remote when creating `codex/c70-wx-dive-files`. The final source run is [e9b8df1b](https://github.com/unixwin/WinuxCmd/tree/e9b8df1b6843ba7c89ad0523e34e56d8c39f595c). **Source locations below refer to main** unless marked “branch” or tied to a prototype commit. Bare Rust filenames are relative to [rust2/crates/winux-cmds/src](https://github.com/unixwin/WinuxCmd/tree/5a7517d4/rust2/crates/winux-cmds/src). No product build, dispatcher build or Windows run was attempted.

## Results by entry point

Each binary probe calls the registered function directly. “Linked” means the compiler and linker returned zero. An arrow separates main from the prototype. A single build result applies to both runs. Test pairs are **passed / failed** for the applet's own Rust tests. A diagnostic in a test column means the test binary could not be built. No test count is inferred from such a failure.

| Applet | Rust binary, first failure or success | Tests on main | Tests on branch | Isolated invocation and observed exit status |
|---|---|---|---|---|
| `[` | E0433 `test_cmd.rs:676:18` → linked | same E0433 | 7 / 0 | `[ -p pipe ]` unavailable → 0 |
| `cp` | Linked | E0425 `cp/tests.rs:1005:9` | same E0425 | `cp a b` 1 → 1 |
| `cpio` | Linked | 13 / 9 | 21 / 1 | `cpio -o -H newc` with `a` on stdin 2 → 0 |
| `df` | Link failed on `-lkernel32` | same link error | same link error | `df .` unavailable |
| `du` | E0425 `du.rs:453:30` | same E0425 | same E0425 | `du -b a` unavailable |
| `find` | E0433 `childproc.rs:43:14` | same E0433 | same E0433 | `find . -name a` unavailable |
| `ln` | Linked | 6 / 11 | 15 / 2 | `ln a b` 1 → 0 |
| `mkfifo` | Linked | E0433 `mkfifo.rs:602:22` | 13 / 0 | `mkfifo -m 600 b` 1 → 0 |
| `mknod` | Linked | E0433 `mkfifo.rs:602:22` | 12 / 0 | `mknod b p` 1 → 0 |
| `mv` | Linked | 4 / 27 | 4 / 27 | `mv a b` 1 → 1 |
| `rm` | Linked | 5 / 28 | 33 / 0 | `rm a` 1 → 0 |
| `stat` | Linked | E0433 `stat.rs:1644:27` | 12 / 5 | `stat -c %s a` 1 → 0 |
| `test` | E0433 `test_cmd.rs:676:18` → linked | same E0433 | 7 / 0 | `test -p pipe` unavailable → 0 |
| `touch` | Linked | 3 / 17 | 3 / 17 | `touch b` 1 → 1 |
| `truncate` | Link failed on `-lkernel32` | same link error | same link error | `truncate -s 3 a` unavailable |
| `wc` | Linked | 19 / 12 | 29 / 2 | `wc a` 0 → 0, padding changed |

The first diagnostics are reproduced below. The E0425 messages apply to `du` and the `cp` test build respectively. Separate `rustc --emit=metadata` runs for `df` and `truncate` returned zero, isolating their failures to the link step.

```text
error[E0433]: cannot find `windows` in `os`
error[E0425]: cannot find type `Path` in this scope
error[E0425]: cannot find function `create_junction` in this scope
error: linking with `cc` failed: exit status: 1
  = note: rust-lld: error: unable to find library -lkernel32
```

The two branch `test_cmd::` runs executed the same seven tests, including `bracket_statuses`. Count them once when assessing coverage. The main and branch harnesses produced 6 and 11 runnable test binaries respectively. The smoke commands returned zero for 1 of the 10 baseline binaries and 9 of the 12 branch binaries. Those exit statuses alone do not establish correctness, as `wc` demonstrates.

For the suites that ran on main, these were the first failing tests in the serial logs. Line numbers identify the original assertion or panic.

| Applet | First failure on main | Location |
|---|---|---|
| `cpio` | `cpio::tests::append_needs_the_same_format` | `cpio.rs:4552:9` |
| `ln` | `ln::tests::backup_existing_and_numbered_pick_next_version` | `ln.rs:1507:9` |
| `mv` | `mv::tests::backing_up_might_destroy_source` | `mv/tests.rs:287:5` |
| `rm` | `rm::tests::bulk_prompt_once` | `rm/tests.rs:340:5` |
| `touch` | `touch::tests::creates_and_updates` | `touch/tests.rs:122:9` |
| `wc` | `wc::tests::chars_count_follows_lc_ctype_locale` | `wc.rs:3130:9` |

## The C++ boundary shared by every row

All 16 isolated command objects failed in both runs with `src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory`. The next includes at lines 19–32 require `windows.h`, `fileapi.h`, `handleapi.h`, `io.h` and other Windows headers. The bridge itself includes that PCH at `src/bridge/rust2_bridge.cppm:38` and obtains Windows `HANDLE` values with `GetStdHandle` at lines 295–297. A Linux host needs a platform-specific PCH and stream/dispatch adapter, or a native Rust host calling the same functions. Each isolated Rust binary exercises the latter boundary without linking the product.

Each C++ source below is under `src/commands/`. The two locations identify the PCH include and the call to `winux::rust2`. The registry column points to `lib.rs`. The last column gives the line in the isolated `tests/unit/<stem>/<stem>_unit_test.cpp` that led to the missing header.

| Applet | C++ source | PCH line | Rust call line | Registry line | Test include line |
|---|---|---:|---:|---:|---:|
| `[` | `test_bracket.cpp` | 10 | 134 | 212 | 4 |
| `cp` | `cp.cpp` | 12 | 206 | 226 | 10 |
| `cpio` | `cpio.cpp` | 11 | 109 | 333 | 4 |
| `df` | `df.cpp` | 10 | 109 | 228 | 5 |
| `du` | `du.cpp` | 10 | 165 | 306 | 7 |
| `find` | `find.cpp` | 10 | 416 | 309 | 3 |
| `ln` | `ln.cpp` | 13 | 126, 128 | 269 | 3 |
| `mkfifo` | `mkfifo.cpp` | 5 | 42 | 299 | 1 |
| `mknod` | `mknod.cpp` | 5 | 42 | 300 | 1 |
| `mv` | `mv.cpp` | 52 | 149 | 227 | 6 |
| `rm` | `rm.cpp` | 13 | 143 | 220 | 3 |
| `stat` | `stat.cpp` | 11 | 143 | 267 | 3 |
| `test` | `test.cpp` | 10 | 141 | 211 | 4 |
| `touch` | `touch.cpp` | 3 | 83 | 268 | 3 |
| `truncate` | `truncate.cpp` | 10 | 63 | 244 | 3 |
| `wc` | `wc.cpp` | 3 | 116, 118 | 353 | 3 |

In both runs 15 C++ unit sources stopped at `tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory` via `tests/framework/winuxtest.h:21`. The exception was `tests/unit/find/find_unit_test.cpp:3:10: fatal error: AclAPI.h: No such file or directory`. No C++ tests could execute. The normal test target also depends on product links at `tests/CMakeLists.txt:152–166`.

## What changed in the shared code

| Checkpoint | Change and measured effect |
|---|---|
| `ee793e97` | Test fixtures only. The `stat` symlink fixture uses the Unix symlink helper. The FIFO fixtures use native file type and read-only permissions on Linux, preserving marker-byte and attribute checks on Windows. Reading a native FIFO to check marker bytes would wait for a writer. With production stubs intact, `stat` ran 2 / 15, `mkfifo` 4 / 9 and `mknod` 5 / 7. |
| `b622b626` | Linux `fs_win::file_meta` uses `metadata` or `symlink_metadata`. Unix unlink skips the Windows read-only permission change. At this step `cpio` ran 20 / 2, `rm` 32 / 1, `stat` 11 / 6 and `wc` 29 / 2. |
| `d082faab` | Native joins in `fs_win::api_path` and `fsutil::resolve`, plus hard links and symlinks. The configured shell-root refusal test stopped reporting a missing path. `rm` reached 33 / 0, `stat` 12 / 5, `cpio` 21 / 1 and `ln` 9 / 8. |
| `0d551c5c` | Shared Linux `mkfifo(3)` backend and Unix `FileTypeExt::is_fifo` predicate. Both creation suites passed. Both predicate entry points linked and ran. The Windows-only marker test stays Windows-only. |
| `b95e5774` | Native separators and unlink for link replacement. `ln` reached 15 / 2. The test that returned early on failed symlink creation on main now exercised replacement successfully. |
| `e9b8df1b` | Propagated the native FIFO bit through `FileMeta`. A separate pipe check changed `stat -c %F pipe` from `regular empty file` to `fifo` and `wc -c pipe` from `0 pipe` to `12 pipe` with the same 12 bytes written. |

The branch implementation is at `fs_win.rs:1930–1982,2021–2023,2032–2034,2063–2066,2099–2108`, `fsutil.rs:234–245` and `rm.rs:966–971`. It maps selected OS errors back to the codes existing callers expect, projects `st_dev` to a 32-bit volume serial and converts timestamps to the existing FILETIME representation. Those conversions and the remaining stubs limit the prototype. On the branch, `mkfifo.rs:348–372` creates a native FIFO, `test_cmd.rs:695–701` recognizes it without opening it, and `fs_win.rs:153–154,1980` supplies the type to `stat.rs:1171–1176`, `wc.rs:1938–1941,2231–2238,2423–2426`, `cpio.rs:2456–2457,3564` and `rm.rs:1400,1685–1690`.

## Per-applet dossier

### `[`

`test_cmd.rs:164–186` calls `eval_args` in bracket mode and consumes the closing `]`. Even a string comparison must compile the FIFO helper used by `-f` and `-p` at lines 575 and 615. That helper imports `std::os::windows::fs::MetadataExt` at 676 and calls `file_attributes()` at 690 to check `FILE_ATTRIBUTE_SYSTEM`. The marker fixture repeats the import at 901 and links `SetFileAttributesW` at 913–924.

**Shared fix — `test_cmd::is_fifo`.** The branch keeps the marker implementation on Windows and checks Unix file type on a followed metadata snapshot. The Windows marker fixture is gated at branch line 890. On a pipe created by the isolated `mknod`, `[ -p node ]` returned 0. Omitting the closing bracket returned 2 and `[: missing ']'`. The device limitations below apply here too.

### `cp`

`cp.rs:299–318` checks the source via `Copier::meta` or `lexists`. `cp/copy.rs:114–119,183–185` calls `cp::winfs`. Its Windows implementation at `cp/winfs.rs:92–97,212–281` uses `OsStrExt`, `FromRawHandle`, `CreateFileW`, `GetFileInformationByHandle`, `ReadFile` and `WriteFile`. On Linux, `attributes` returns `None` and `meta` returns `Err(2)` at lines 964–980. Both runs printed `cp: cannot stat 'a': No such file or directory` for an existing file. The open, directory and data-transfer functions are also stubs at 993–1028.

**Shared fix — `cp::winfs`, also used by `mv`.** Adapt native metadata into `Meta` (lines 53–65), implement native opens, byte transfer and directory iteration, and avoid the verbatim Windows path conversion at 1045–1059. The `fs_win` prototype does not replace this second backend. Tests reference Windows-only fixture helpers at `cp/tests.rs:845–846,920–921,937–1033`. In a scratch copy only, adding `#[cfg(windows)]` to the six callers at lines 933, 959, 974, 1000, 1014 and 1028 let the remaining suite run. It reported 15 passed and 53 failed. This reduced run is excluded from the main table.

### `cpio`

Copy-out and pass-through call `fs_win::file_meta` at `cpio.rs:2433–2438,3477–3487`. Main's `fs_win.rs:1922–1928` returns `Err(2)` instead of the Windows `CreateFileW` and handle information path at 765–815. Main printed `cpio: a: Cannot stat: No such file or directory`. Both newc streams were 512 bytes. Only the branch archive contained the input bytes. A separate branch archive of `node` carried a FIFO mode in its newc header.

**Shared fix — `fs_win` metadata, link and timestamp operations.** The hard-link path at `cpio.rs:2976–2979,3573–3579` now works in the copy-pass test. The remaining failure is `reset_access_time_restores_source_times` at branch `cpio.rs:4504`, where the setup unwraps `Err(1)` from `set_file_times`. That stub also affects `touch` and `stat`. Ownership remains SID-based at `cpio.rs:806,3130–3156` and `chown.rs:393–396,627–635`. It needs native UID/GID lookup and no-follow ownership changes. Native FIFO pass-through still takes the unsupported special-file path at branch `cpio.rs:3564–3573`.

### `df`

`df.rs:288–313` links `kernel32` unconditionally. `query_volume` uses `GetDiskFreeSpaceExW`, `GetVolumeInformationW` and `GetDriveTypeW` at 327–361. `local_volumes` enumerates drive strings with `GetLogicalDriveStringsW` at 384–386, and the operand path uses `GetVolumePathNameW` at 406–410. The binary and test links failed before any argument handling could run.

**Shared fix — filesystem capacity and mount lookup for `df` and `stat -f`.** Gate the Windows imports and calls together. A Linux implementation needs mount enumeration and mount-point resolution from the process mount table, plus `statvfs` for totals, free and available space. The block-size queries in `du` and `truncate` need separate per-file facts.

### `du`

The Windows module imports `Path` at `du.rs:235–237`. The sibling non-Windows `imp` at 441–465 uses it without importing it at 453, 459 and 462. A scratch copy with only `use std::path::Path;` inserted inside that module linked. Both `du -b a` and `du a` then exited 0 and printed `0\ta\n` for the 12-byte fixture. Its existing suite reported 14 passed and 16 failed. This import experiment is separate from the branch.

**Shared fix — native metadata and allocation in `du::imp`.** At lines 450–464 the stubs supply no attributes or identity, zero allocation and a constant cluster size. Lines 850–878 and 909–916 use these answers for deduplication and size. Replace the `GetCompressedFileSizeW`, `GetDiskFreeSpaceW`, `GetFileAttributesExW` and handle identity model (247–258, 299–315, 357–439) with native length, allocated blocks, timestamps and full device/inode identity. Expose those fields from the same metadata backend as `stat`. Merely importing `Path` left the byte counts wrong.

### `find`

The first error comes through `find/exec.rs:23` from the unconditional `std::os::windows::process::CommandExt` import at `childproc.rs:43`. The same build also failed on `Command::raw_arg` for the batch shell at `childproc.rs:734–746`, `OsStringExt::from_wide` at `find/entry.rs:253`, and `winsys.rs:538–539` returning `Result<u32, Error>` where `Option<u32>` was declared. The account lookup consumer is at `find/parse.rs:1382`.

**Shared fix — `childproc` and `winsys` plus `find::winfs`.** Use native argv and path bytes, separate batch launching, and correct the non-Windows return type. A second probe compiled only `fs_win` and `find::winfs` with an empty main. Its link failed on both `-lkernel32` and `-ladvapi32`. `find/winfs.rs:125–200` declares `FindFirstFileExW`, `FindNextFileW`, handle queries, volume and delete calls, `GetNamedSecurityInfoW` and `LookupAccountSidW`. The Linux backend needs directory iteration, stat/lstat, filesystem queries and uid/gid lookups. `cpio` only imports `find::fnm` at `cpio.rs:65` and avoids this traversal backend.

### `ln`

`ln.rs:737–749` selects junction, symlink or hard-link creation. On Windows, `fs_win.rs:1060–1063,1267–1270,1357–1386` uses `DeleteFileW`, `CreateHardLinkW` and `CreateSymbolicLinkW`. The stubs at 1961–1969 and 1990–1995 return `Err(1)`. Main printed `ln: failed to create hard link 'b': Operation not permitted`.

**Shared fix — `fs_win` native links and unlink, plus native path separators.** The branch probe verified that `a` and `b` shared an inode. `ln -s a sl` followed by `ln -sf c sl` left `sl` pointing to `c`. Branch `ln.rs:333,440,579–582,848` uses native joins and reports the first unlink error without retrying deletion. The two failures at branch `ln.rs:971,1204` expect Windows `.\solo` and `dd\b` in diagnostics. Separate probes printed `./a` and `dd/a` for the equivalent `a` fixture. Junction creation still has no Linux implementation.

### `mkfifo`

`mkfifo.rs:237–251,298–344` creates a marker with `CreateFileW` and `WriteFile`, then sets Windows attributes. The non-Windows backend at 348–356 always returns no attributes and creation code 1. The mapping at 362–372 turns it into `Invalid argument`. The executable linked and `mkfifo -m 600 b` failed with that message. The test build reached the unguarded Windows metadata imports at 602 and 610.

**Shared fix — `mkfifo::imp`.** The branch passes the parsed permission bits into the Linux libc call and checks existing names without following symlinks. The fixture observed `prw-------`. The Linux fixture checks the node type without a blocking read. The Windows-only test imports were `std::os::windows::fs::MetadataExt` for `file_attributes()`. Explicit modes are still filtered by the process umask. Under the measured `0077` umask, a separate `-m 666` invocation created mode `0600`.

### `mknod`

`mknod.rs:37,319–350` imports and calls the same `mkfifo::imp` for type `p`. Main printed `mknod: b: Invalid argument`. The isolated test build compiled the imported `mkfifo` test module too, so the first error is at `mkfifo.rs:602:22` even though `mknod.rs` has no such import.

**Shared fix — `mkfifo::imp` for FIFOs, a separate native device backend for other types.** The branch created a real `prw-------` node. Types `b`, `c` and `u` still reach an unconditional `Operation not permitted` at `mknod.rs:356–368`. The isolated `mknod c c 1 3` returned 1 from that branch. The suite explicitly expects this result at 405–419. Its green result therefore gives no evidence of a Linux device creation syscall or of the host's device privileges.

### `mv`

`mv.rs:92,546–560,810–819` takes source metadata through `cp::winfs`. Its non-Windows `meta` stub (`cp/winfs.rs:978–980`) produced `mv: cannot stat 'a': No such file or directory` on both runs. `mv.rs:656,1642–1650` also requires both rename variants. Windows calls `MoveFileExW` with and without `MOVEFILE_REPLACE_EXISTING` at `cp/winfs.rs:727–749`. Both stubs return `Err(2)` at 996–1001.

**Shared fix — `cp::winfs` plus native rename semantics.** Use native replace and atomic no-replace operations with correct error translation. Preserve the cross-device distinction that selects the copy/remove fallback at `mv.rs:1157–1185,1851–1875`. That path still needs the same byte transfer and deletion functions as `cp`. Case-insensitive comparisons at `mv.rs:671–699` also need review on case-sensitive filesystems.

### `rm`

`rm.rs:1128–1141` returns on a failed `fs_win::file_meta` probe, before the ordinary `std::fs::remove_file` call at 1425–1432. On main `rm a` printed `rm: cannot remove 'a': No such file or directory` and left `a` in place. The Windows attribute reads are already gated at 1647–1691. The Windows workaround at 963–977 clears read-only permissions before unlink, which can affect surviving Unix hard links.

**Shared fix — `fs_win` lstat and native paths.** The branch removed `a`, passed the configured-root refusal test (`rm/tests.rs:524–535`) and preserved mode `0400` on another hard link in a separate run. The interactive prompt identified a real FIFO. This is still a prototype. `rm.rs:925–927,946–959` treats a backslash as a separator and interprets raw removal errors using Win32 codes. The separate shared root-predicate failures below also remain.

### `stat`

`stat.rs:1122–1147` uses `stdin_meta` or `file_meta_exe`. The latter retries a missing bare path as `.exe` at `fs_win.rs:2075–2086`. Both lookups hit the main `Err(2)` stub. Main printed `stat: cannot statx 'a': No such file or directory`. The Windows-only `symlink_file` test calls at `stat.rs:1644,1666` independently blocked the suite.

**Shared fix — `fs_win` metadata, with further work in stream, mode and filesystem information.** Branch `stat -c %s a` printed `12`, and the symlink test passed. The probes exposed these additional limitations.

- `stat -c %F /dev/null` printed `character special file`. Bare `NUL` failed, as did the test expectation that `reg/..` resolves to a directory (`stat.rs:1289–1294,1486–1489`).
- `stat -c %a a` printed `644` for a file measured as `0600`. `stat.rs:154–196,1163` synthesizes modes and `fs_win.rs:1996–2017` supplies dummy accounts and no ACL mode. Native mode and uid/gid data are needed.
- `stat -c %s -` reported `Bad file descriptor` with supplied input. The shared non-Windows `stdin_meta` at `fs_win.rs:1947–1949` always returns `ERROR_INVALID_HANDLE`.
- `stat -f a` exited 0 with empty stdout. `stat.rs:392–413,636–657,716–720,1197–1225` gates `GetVolumePathNameW`, `GetVolumeInformationW` and `GetDiskFreeSpaceExW`, then silently consumes `None` off Windows. Share the mount and capacity backend with `df`.

The other three failing tests were timestamp setup (`set_file_times`) and two absolute-glob fixtures whose `ScratchCtx::posix` asserts a drive-letter path at `rust2/crates/winux-core/src/lib.rs:623`.

### `test`

`test_cmd.rs:159–160` calls the same evaluator as `[` with bracket mode off. The unguarded `MetadataExt` and `file_attributes` at 676 and 690 blocked compilation. **Shared fix — `test_cmd::is_fifo`**, described under `[`. In independent runs both predicates returned 0 for `-p` and 1 for `-f` on a native FIFO. For a regular file containing `!<fifo>` both statuses reversed.

The tests cover only part of the Unix surface. Both forms returned 1 for `-c /dev/null`. `test_cmd.rs:631–665` asks the DOS device probe, which always returns false off Windows (`rust2/crates/winux-core/src/path.rs:941–963`). `test a -ef c` returned 1 for two names of the same hard-linked file. Lines 517–545 compare canonical paths. Use native device/inode identity and file types here. Access, executable extensions, ownership and special bits at 586–619 also need native predicates.

### `touch`

`touch.rs:346,529–557` queries metadata, creates missing files and sets times. `fs_win.rs:1018–1038,1250–1265` uses `CreateFileW` and `SetFileTime`. The non-Windows create and time setters at 1950–1966 return `Err(1)`. Both `touch b` runs printed `touch: cannot touch 'b': Operation not permitted`. With working metadata, an existing `a` instead reported `setting times of 'a': Operation not permitted`. A separate `-d` invocation rejected `2004-02-29 16:21:42`.

**Shared fix — `fs_win` creation, timestamps and local time conversion.** Supply non-truncating creation and native timestamp updates with omit and no-follow handling, also needed by `cpio` and `stat`. `fs_win.rs:600–620,2018–2023` uses Windows timezone conversions and returns `None` off Windows. `touch.rs:748–763,931,976` also needs a working civil-time path. The time grammar and the drive-path glob fixtures account for failures beyond simple creation.

### `truncate`

`truncate.rs:413–441` already opens through Rust and calls `set_len`. The `-o` multiplier at 339 calls `io_block_size_for`. Its unconditional `#[link(name = "kernel32")]` at 459–473 and UTF-16 calls to `GetVolumePathNameW` and `GetDiskFreeSpaceW` at 484–506 break both links even for a plain `-s` request.

**Shared fix — per-file block size alongside `du` metadata.** Gate the entire Windows geometry path. Query the Linux file's preferred I/O block size through `MetadataExt::blksize`, accounting for a destination that does not exist yet. This is distinct from allocated storage or filesystem free space.

### `wc`

The counting code linked and returned 0 on both runs. `wc.rs:1917–1942,1958–1984` uses file sizes and stream classes to choose field width. `wc.rs:2218–2232,2408–2429` consults the same metadata for a filename list and the byte-count shortcut. The main `file_meta` stub made the width calculation treat the file as a failed stat. The observed stdout changed from `"1 2 12 a\n"` to `" 1  2 12 a\n"`.

**Shared fix — `fs_win` path and stdin metadata.** Path size and the native FIFO bit fixed the file probes. The two remaining failures are stdin width in `repeated_dash_operands_each_contribute_stdin_size` and padding in `chars_count_follows_lc_ctype_locale` (`wc.rs:3061–3066,3115–3130`). The latter produced the expected counts with different spacing. Windows maps `_get_osfhandle(0)` through `GetFileType` and `GetFileInformationByHandle` at `fs_win.rs:934–969`. Its Linux stub always fails. Share descriptor class and size with `stat -` through the injected host so tests using memory streams have explicit stream facts.

## Reproduction and checks

Linux `6.18.64 x86_64`, Rust host `x86_64-unknown-linux-gnu`, `rustc 1.101.0 (4fe83d837 2026-12-22)`, `cargo 1.101.0 (6b5fa4792 2026-12-16)` and `g++ (Debian 14.2.0-19) 14.2.0`. System shell **GNU bash 5.2.37(1)-release (x86_64-pc-linux-gnu), UNCALIBRATED**. No system Bash or host applet comparison was used. The harness runs the isolated binaries directly from Python.

Run [the probe script](c70-wx-dive-files.py) from this checkout with Cargo and rustc on PATH. The following commands use a fresh directory for each side and the same script for both.

```sh
repo=$(pwd)
out=$(mktemp -d)
mkdir "$out/main"
git archive 5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f \
  src tests/framework tests/unit rust2/Cargo.toml rust2/Cargo.lock rust2/crates |
  tar -x -C "$out/main"
(cd "$out/main" && python3 "$repo/cloud-reports/c70-wx-dive-files.py" "$out/before")
python3 cloud-reports/c70-wx-dive-files.py "$out/after"
```

- Only `winux-core` and `winux-regex` were built with `cargo build --offline --locked -p winux-core -p winux-regex` and a fresh target directory. Each generated `probe.rs` declares the applet and its real dependency modules using source symlinks. `mv` imports just `cp::winfs` and `cpio` just `find::fnm` from those respective parents. The probe uses `Ctx::new`, an empty `MapEnv` and explicit stdio. It bypasses registry lookup, the product FFI and the C++ host.
- `rustc --edition=2021 probe.rs` with both `--extern` paths produced an executable, then a separate `--test` build. Each runnable suite used `--test-threads=1` and its module-name filter. Individual build failures returned 1, failing test runs 101 and successful runs 0. The script continues across failures. Inspect each directory's `bin.log`, `test.log`, `run.log` when available, and `smoke.json` for linked commands. Each fixture starts with `a` containing `hello world\n` and a native `pipe`. Extra diagnostic experiments in the dossier are separate from that matrix.
- Each C++ attempt used `g++ -std=c++23 -I src -c` with one wrapper, or the same flags plus `-I tests` for its test source. Both attempts record their own first error in `cpp.log` and `unit.log`. Product-level tests that require `winuxcmd.exe` were outside this run.
- Running `rm/suite --test-threads=1 fs_win:: fsutil::` on each side separately yielded 9 passed and 3 failed on each. The same `fsutil` tests failed on native drive roots, the `/e` drive spelling and shell-root `.` (`fsutil.rs:800,865,907`). The green `rm` suite does not certify every root spelling.
- No catalog keys, fallback messages or translations changed. `git diff --check` was clean. `rustfmt --edition 2021 --config skip_children=true --check` reported the same pre-existing formatting differences in `fs_win.rs`, `ln.rs` and `wc.rs` on both sides.
