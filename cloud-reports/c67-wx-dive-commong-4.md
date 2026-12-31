# WinuxCmd on Linux · common group 4

**All 17 Rust entry points built and linked in isolation on both revisions.** All 17 C++ command registrations stopped at `winsock2.h`. The isolated binaries used the Rust implementations directly. The stock registry also pulls in unrelated Windows modules. Porting the C++ dispatcher would also require replacing its Windows process and console bridge.

The shared `fsutil` prototype raised the number of passing applet tests from **117/119 to 119/119**. It fixed real file operations on Linux, including a silent misdirection of `tee /dev/null` to a local file named `NUL`. **Do not treat successful exit as evidence of durability or erasure.** Both revisions returned success for a no-operand `sync` without a flush syscall and for `shred -` without changing a prefilled redirected file.

| Scope | Measurement |
|---|---|
| Repository | `unixwin/WinuxCmd`, branch `codex/c67-wx-dive-commong-4` |
| Before | `origin/main` at branch creation, `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` |
| After | `71bba62d1265837dcc246b82ae01ebfd759e81d0`, [probe and case replay](c67-wx-dive-commong-4.py) at `634dad88` |
| Machine | Linux 6.18.64 x86_64, `x86_64-unknown-linux-gnu`, rustc 1.101.0 (4fe83d837), cargo 1.101.0 (6b5fa4792), g++ (Debian 14.2.0-19) 14.2.0, Python 3.12.14, strace 6.13 |
| Build boundary | Only `winux-core`, isolated Rust modules and their real dependencies, individual C++ translation units and two isolated registry dependencies. No product build, whole command crate, FFI library or Windows run. |

## Build evidence by applet

In this report bare Rust filenames refer to `rust2/crates/winux-cmds/src/`. `core/` in Rust citations means `rust2/crates/winux-core/src/`. Line numbers are on the prototype unless marked **base**. Only `fsutil.rs` changed in the product source.

`CMakeLists.txt:53-58,74-80,611-618` selects these commands as Rust replacements and excludes their C++ registrations when Rust is disabled. In the table, the C++ numbers are lines in `src/commands/<applet>.cpp` for the PCH include and the call into `rust2_bridge`. **B** calls `run_command`, **S** calls `run_command_with_stdin_streaming`, and **S/B** has both branches. The registry column gives the line in `lib.rs` followed by the actual entry point. An OK Rust result means the executable and the `--test` binary both linked, with no first error. The C++ error shown applied before and after.

| Applet | C++ include → bridge | Registry → Rust source | Rust before → after | C++ first missing header | Existing Rust tests passed before → after |
|---|---|---|---|---|---|
| pwd | 12 → 76 B | 218 → `pwd.rs:17` | OK → OK | `winsock2.h` | 5/5 → 5/5 |
| readlink | 10 → 66 B | 222 → `readlink.rs:68` | OK → OK | `winsock2.h` | 6/6 → 6/6 |
| reset | 5 → 51 B | 396 → `reset.rs:37` | OK → OK | `winsock2.h` | 2/2 → 2/2 |
| rev | 11 → 58,60 S/B | 257 → `rev.rs:72` | OK → OK | `winsock2.h` | 8/8 → 8/8 |
| seq | 10 → 82 B | 265 → `seq.rs:1144` | OK → OK | `winsock2.h` | 12/12 → 12/12 |
| sha224sum | 10 → 83,86 S/B | 246 → `digestsum.rs:211` | OK → OK | `winsock2.h` | 21/23 → 23/23 shared |
| sha256sum | 10 → 78,80 S/B | 253 → `digestsum.rs:227` | OK → OK | `winsock2.h` | 21/23 → 23/23 shared |
| sha384sum | 10 → 83,86 S/B | 247 → `digestsum.rs:215` | OK → OK | `winsock2.h` | 21/23 → 23/23 shared |
| sha512sum | 10 → 81,83 S/B | 254 → `digestsum.rs:231` | OK → OK | `winsock2.h` | 21/23 → 23/23 shared |
| shred | 5 → 54 B | 371 → `shred.rs:832` | OK → OK | `winsock2.h` | 6/6 → 6/6 |
| shuf | 10 → 71 S | 293 → `shuf.rs:575` | OK → OK | `winsock2.h` | 11/11 → 11/11 |
| sleep | 10 → 47 B | 241 → `sleep.rs:175` | OK → OK | `winsock2.h` | 5/5 → 5/5 |
| strings | 10 → 105,107 S/B | 384 → `strings.rs:1503` | OK → OK | `winsock2.h` | 11/11 → 11/11 |
| sum | 10 → 54 S | 285 → `sum.rs:74` | OK → OK | `winsock2.h` | 6/6 → 6/6 |
| sync | 10 → 57 B | 208 → `sync.rs:23` | OK → OK | `winsock2.h` | 5/5 → 5/5 |
| tac | 10 → 66,68 S/B | 243 → `tac.rs:169` | OK → OK | `winsock2.h` | 9/9 → 9/9 |
| tee | 13 → 66 S | 266 → `tee.rs:317` | OK → OK | `winsock2.h` | 10/10 → 10/10 |

The four SHA binaries each select their own function. Their four test runs exercise the same `digestsum::` tests, including other algorithms. The total counts this suite once across **14 distinct applet modules**. Linux `cfg` selection applies, e.g. the Windows handle test at `shred.rs:1246-1256` is excluded.

### What actually stops a Linux build

- **C++ host.** Each registration compile returned 1. Its exact first error was `src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory`. Line 19 includes `windows.h` and lines 23–32 include more Windows SDK and CRT headers. Each isolated `tests/unit/<applet>/<applet>_unit_test.cpp` compile also returned 1. Its first error was `tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory`. The framework imports its Win32 process runner in `tests/framework/winuxtest.h:21-26`. No C++ test executed.
- **Bridge and link.** `src/bridge/rust2_bridge.cppm:38,52-55,286-306,559-571` uses the same PCH, `GetEnvironmentStringsW`, `HANDLE`, `GetStdHandle` and console mode/geometry before invoking `winuxcmd_run_v4`. The two paths at `1135-1151,1240-1244` differ in stdin handling. The stream callback fetches a Windows handle at `663-679`. `CMakeLists.txt:748-766,803-820` defaults to Windows MSVC targets and `winuxcmd_ffi.lib` with `kernel32`, `advapi32`, `ntdll`, `ws2_32` and other Windows libraries. These are downstream source findings. The C++ probes stopped at preprocessing.
- **Rust registry.** `lib.rs:24,181,207-208,410-420,437-439` includes unrelated modules unconditionally and dispatches through a static table. Isolating `childproc.rs` produced ``error[E0433]: cannot find `windows` in `os` `` at `43:14` on `std::os::windows::process::CommandExt`, followed by missing `Command::raw_arg` at `745`. Isolating `wincon.rs:60-78` as a test binary produced ``error: linking with `cc` failed: exit status: 1`` and `rust-lld: error: unable to find library -lkernel32`. Both failed the same way on both runs. Each diagnostic came from its own module probe. Whole-crate error order was not measured.
- **Shared route for every row.** Select platform modules and their registry entries together in `winux-cmds/src/lib.rs`. A Linux CLI can then supply cwd, environment, streams and terminal facts through `core/lib.rs:55-72,231-245,338` and `core/host.rs:37-93`. Keeping the C++ front end would additionally require platform-specific PCH, bridge, build target and link settings. The probe demonstrates the Rust route by injecting `Io` and `Ctx` and calling the selected function via `run_contained`. It bypasses the registry and leaves default host services in place.

## Shared prototype and direct evidence

**Native operands.** On the base revision, `fsutil.rs:234-273,278-286,348-356` always applies the Windows namespace rules. `core/path.rs:189-205,759-788` rewrites `/dev/null` to `NUL` and folds drive syntax and colons. Device stems with extensions take the NT verbatim prefix. For `sha224sum`, `strace` showed `openat` on relative `NUL` and an absolute Linux filename prefixed with `\\?\` respectively. Both failed with `ENOENT` even though the requested paths existed. The base device implementations at `fsutil.rs:117-136,152-161` also substitute a synthetic reader or a write to `NUL` for devices such as `/dev/zero`.

On Linux, `fsutil.rs:251-266` now handles the empty path first, then uses `core/lib.rs:426-434` for relative names, `/dev` and absolute paths without a configured shell root. Other absolute paths retain the existing mapping when the host supplies a shell root (`core/path.rs:393-408`). `fsutil.rs:114-144,162-171` leaves device I/O to the Linux kernel. This is a prototype for native paths. Configured shell roots, other callers of `core/path.rs` and the Windows build were outside the run.

**Directory reads.** The base reader at `fsutil.rs:152-161` passed any successfully opened file to the caller. For `sha224sum indir` the trace showed a successful `openat(..., O_RDONLY|O_CLOEXEC)` followed by `read(...) = -1 EISDIR`. The hash loop at `digestsum.rs:682-710` reduced that to `read error`, missing the directory-specific open failure path. The new reader at `fsutil.rs:171-178` checks the opened handle on Linux. When metadata identifies a directory it returns `ErrorKind::IsADirectory`. The trace now shows `statx` on the descriptor with `S_IFDIR` and the applet emits `Is a directory`. This adds a metadata query per ordinary read open. Applet-specific diagnostics still use existing paths such as `fsutil.rs:199-235`.

Two existing assertions failed before the change. `digestsum::tests::wave6_missing_and_directory` calls `sha1sum_cmd` at `digestsum.rs:2194-2201`. `zero_terminator_and_errors` calls `b2sum_cmd` at `2394-2402`. Both passed afterwards. To verify the four requested algorithms independently, I ran each on `indir`, `-c indir`, `/dev/null`, `NUL.txt` containing `abcd\n` and `f` containing `abc`. The four directory cases in hash mode changed from `read error` to `Is a directory` with status 1. All four check-list directory cases retained `read error` and status 1 (`digestsum.rs:1846-1881`). All four ordinary `f` results matched Python `hashlib` on both runs. The eight `/dev/null` and `NUL.txt` runs changed from status 1 to status 0 with matching digests and filename fields.

## Applet dossiers

The shared host and registry work above applies to every entry. The following observations distinguish additional Linux behavior from those integration barriers. All named-file writes and wipes used disposable fixtures. Unless a change is shown, both revisions gave the same result.

### pwd

`pwd.rs:46-74,88-96` canonicalizes via Rust std, checks logical `PWD` using both separators and renders through `core/path.rs:727-740`. In a directory with the single component `a\b`, `pwd -P` printed a path ending in `a/b`. `/usr/bin/pwd -P` preserved the backslash. Fix the Unix display policy in `winux_core::path::shell_display_path` and the component split in `pwd`. Preserve literal Unix names. The `fsutil` prototype does not touch this path.

### readlink

`readlink.rs:118-151,186-193` uses `std::fs::read_link` for plain reads, `canon` for canonicalization, and the same shell display function as `pwd`. A stored relative target `a\b` printed as `a/b`. `readlink -m /var/absent` printed `<cwd>/var/absent`. The Linux reference returned `a\b` and `/var/absent`. `canon.rs:39-40,71-75,118-145,175-188,232-245` handles drive roots, starts an unclaimed slash-rooted walk at cwd and builds backslash paths even for some missing leaves. Fix `canon` and `core/path.rs:800-812` together with display. Anchor Unix absolute paths at `/` and preserve raw symlink targets. Changing only the final slash substitution would leave the wrong anchor.

### reset

`reset.rs:37-67` parses options, chooses an operand, `TERM` or `xterm`, and returns early for `-q`. It writes fixed escape bytes, with no terminal attribute calls. `-I` produced stderr `\x1bc\x1b[?25h\x1b[0m`. With pipes and no controlling terminal, the seven query rows succeeded in Rust while the installed `reset` exited 10 with `terminal attributes: No such device or address`. With a fresh `pty.openpty()` slave on stdin and stderr, `-q vt100` returned 0 and `vt100\n` on both sides. Implement terminal access in the host (`core/host.rs:37-75`) with termios and terminal capabilities if full reset behavior is required. The fixed-string query already runs in isolation.

### rev

`rev.rs:95-132,145-156` uses injected input, locale selection and `fsutil::open_read_operand`. No Windows console calls are needed for reversal. The fix runs in `fsutil`. `NUL.txt` changed from an open failure to `dcba\n`, `/dev/null` from status 1 to 0, and the directory diagnostic from `rev: indir: read error` to `rev: cannot open indir: Is a directory`. The latter is the Windows-style recovery described at `rev.rs:26-28`. Help and version are embedded at `59-70`.

### seq

`seq.rs:1144-1204,1263-1274,1297-1324,1379-1396` parses arguments in Rust and selects integer or decimal paths. `seq 0 0.5 1` printed `0.0\n0.5\n1.0\n`. The tested computations need only the shared Linux registry and host. The host must supply the branded help/version surface if required, since `seq.rs:1204` simply returns 0. No local Win32 type, link or filesystem dependency was needed.

### sha224sum

`digestsum.rs:211-213,152` selects `Algo::Sha224` and `digest.rs:157`. The fix runs in `fsutil::resolve` and `open_read_operand` through `digestsum.rs:1814-1815`. The directory case `s224a06-directory` now produces `sha224sum: e4: Is a directory`. The corresponding C++ assertion uses `indir` at `tests/unit/sha224sum/sha224sum_unit_test.cpp:38-49`.

### sha256sum

`digestsum.rs:227-229,153` selects `Algo::Sha256` and `digest.rs:149`. The fix runs in the same `fsutil` reader and resolver. `s256a06-directory` now produces `sha256sum: d1: Is a directory`, matching the diagnostic form in `tests/unit/sha256sum/sha256sum_unit_test.cpp:35-46`. Listed targets in check mode use `std::fs::read(resolve(...))` directly at `digestsum.rs:1937-1952`, so the resolver matters even outside the shared reader.

### sha384sum

`digestsum.rs:215-217,154` selects `Algo::Sha384` and `digest.rs:386`. The fix runs in the shared `fsutil` reader and resolver. `s384a06-directory` now produces `sha384sum: g4: Is a directory`. See `tests/unit/sha384sum/sha384sum_unit_test.cpp:38-49` for the same assertion on `indir`.

### sha512sum

`digestsum.rs:231-233,155` selects `Algo::Sha512` and `digest.rs:378`. The fix runs in the shared `fsutil` reader and resolver. `s512a06-directory` now produces `sha512sum: d1: Is a directory`. See `tests/unit/sha512sum/sha512sum_unit_test.cpp:38-49`. All four functions link the repository's Rust digest code directly. None of these isolated builds needed a Windows crypto provider.

### shred

`shred.rs:103-150,190-196,281-283,790-801` guards the `advapi32` random source, `kernel32` handle/volume calls, `DeviceIoControl`, `ntdll` query and `CloseHandle` behind Windows configuration. Linux instead compiles `377-429`. Its block size is fixed at 4096, it has a deterministic fallback if opening `/dev/urandom` fails, and stdout is always classified as `Device`. Named operands now use the fixed `fsutil::resolve` at `1073-1096,1156`. `-n 0 -z -x NUL.txt` changed from status 1 and unchanged bytes to status 0 and five zero bytes.

**Remaining risk.** With `-n 0 -z -x -` and stdout open read/write on a three-byte scratch file without truncation, status was 0 and the bytes remained `abc`. The device path supplies zero length (`1100-1122`), so the loop skips the write (`985-991`). Implement a real Unix `shred::sys` and a host-provided seekable stdout interface with type, size, append and truncate semantics. Use native block metadata and handle entropy failures explicitly. The Windows-oriented glob path (`glob.rs:107-123,210-224`) also needs host-specific expansion rules.

### shuf

`shuf.rs:779-803,842-865,1105-1116` resolves the input, `--random-source` and `-o` paths before calling std file APIs. The default generator at `436-464` uses time, process ID and an address. The fix runs in `fsutil::resolve`, since these branches bypass `open_read_operand`. `NUL.txt` changed from status 1 to `abcd\n` with status 0, and `/dev/null` became empty input. Directory input still reports `shuf: read error: Is a directory` through its existing metadata check.

### sleep

`sleep.rs:175-196,208-222` sums durations and uses `std::thread::sleep`. The reference to `Sleep(INFINITE)` is a comment. The shared registry and host cover basic use. For finer timing, change the millisecond rounding in `sleep.rs`. With `strace -qq -e trace=nanosleep,clock_nanosleep`, `0.0001` issued no sleep call and `0.002` issued `clock_nanosleep` with `tv_nsec=2000000`. Both returned 0. This checks requested syscall duration only.

### strings

`strings.rs:290-305,1408-1415,1455-1476,1503-1529` resolves response files and performs metadata checks before opening file operands. The byte scanners can also consume injected stdin. The fix runs in `fsutil::resolve` and the shared reader. The prior `'NUL.txt': No such file` changed to `abcd\n`. `/dev/null` now succeeds with no output. The version banner at `110-111` is a fixed Ubuntu binutils string.

### sum

`sum.rs:39-58,130-185,191-207` implements the two checksums in Rust. It already recovered directory errors on failed reads. The fix runs in `fsutil::resolve` and the shared reader. A missing-file diagnostic for `NUL.txt` became `04199     1 NUL.txt` and `/dev/null` produced `00000     0 /dev/null`. Both previously exited 1 and now exit 0. `sum: indir: Is a directory` was unchanged.

### sync

`sync.rs:101-130` guards `OpenOptionsExt`, `FILE_FLAG_BACKUP_SEMANTICS` and the Windows `FlushFileBuffers` path. The non-Windows branch opens a file and calls `sync_all`. The fix runs in `fsutil::resolve` for the `NUL.txt` operand, changing status 1 to 0. A directory operand succeeded on both runs.

**Remaining gap.** `sync.rs:65-93` validates flags but returns 0 for no operands and passes no mode to `open_and_flush`. With `strace -qq -e trace=sync,syncfs,fsync,fdatasync`, both `sync` and `sync -f` issued none of these calls. `sync f`, `sync -d f` and `sync -f f` all issued `fsync(3) = 0`. A Linux sync backend should dispatch to `sync(2)`, `syncfs(2)`, `sync_data` or `sync_all` according to the request and distinguish open from flush errors.

### tac

`tac.rs:33-36,249-310,316-324` uses the Rust `bre` engine and the shared reader. A Linux directory read previously reached the generic message at `258-270`. The fix runs in `fsutil`. The existing branch at `282-297` now emits `tac: indir: read error: Is a directory`, as asserted by `tests/unit/tac/tac_unit_test.cpp:326-342`. `NUL.txt` and `/dev/null` changed from status 1 to 0.

### tee

`tee.rs:85-111` calls `fs_win::api_path` and checks for a Windows FIFO marker. On Linux `fs_win.rs:2024-2036,2166-2169,2193-2199` still normalizes names but the marker test is false, so the actual open goes through `fsutil::open_write_operand`. The fix runs there and in `resolve`. With `hi\n` as in `tests/differential/corpus/tee/01-dev-null.case:1-5`, status was 0 both times. The base created a stray `NUL` file. The prototype sent the bytes to the device. `/dev/zero` changed from status 1 to 0 in a clean directory and `NUL.txt` now contains `hi\n`.

**Remaining gap.** Both `-i` and `--ignore-interrupts` are no-ops (`tee.rs:343,380`). After reading a copied `ready\n` line, I sent SIGINT to the isolated `tee -i` process with its stdin pipe still open. Python reported return code −2 on both revisions. `/usr/bin/tee -i` survived until EOF and returned 0. Implement signal policy in the Unix host. Also separate the raw Windows pipe codes and default error status at `tee.rs:53-63,169-181` from Unix signal handling.

## Test coverage and remaining failures

### Shared modules

The helper suites ran once per module, separately from the applet counts. They went from **53 passed, 7 failed** to **55 passed, 7 failed**. Both new Linux regression tests at `fsutil.rs:780-800` passed. No helper tests were disabled or rewritten.

| Helper | Passed / failed before | Passed / failed after | Observed failures |
|---|---|---|---|
| `argopt` | 23 / 0 | 23 / 0 | None |
| `canon` | 3 / 0 | 3 / 0 | None |
| `messages` | 0 / 0 | 0 / 0 | No matching tests |
| `fsutil` | 4 / 3 | 6 / 3 | `native_floor_predicate`, `preserve_root_operand_raw_and_native_roots`, `preserve_root_operand_shell_namespace` |
| `fs_win` | 5 / 0 | 5 / 0 | None |
| `digest` | 9 / 0 | 9 / 0 | None |
| `gnuhelp` | 3 / 0 | 3 / 0 | None |
| `glob` | 0 / 4 | 0 / 4 | `host_opt_out_disables_wildcard_expansion`, `literal_relative_and_unmatched_keep_their_contract`, `other_drive_dialects_expand`, `posix_absolute_pattern_expands` |
| `bre` | 6 / 0 | 6 / 0 | None |

The `fsutil` failures at base `865,800,907` and after `911,846,953` pass synthetic Windows paths directly to root guards. The code relies on native `Path::components` and `Component::Prefix` (`fsutil.rs:625-668,681-706`), which do not interpret drive/UNC paths that way on Linux. The fixtures bypass `resolve` (`802-806`). Three `glob` cases assert in `core/lib.rs:620-627` that scratch paths start with a drive letter. The fourth slices the drive from the Linux path and fails at `glob.rs:290-298`. These need platform-specific path fixtures and guard coverage. A successful applet run does not certify recursive root protection. Also, `fs_win.rs:1922-1928` still returns `Err(2)` for non-Windows `file_meta`. The successful readers in this group use std metadata or plain file reads.

### Local replay of existing cases

I replayed all `strict` and `exit` rows from `rust2/gate/cases/<applet>.tsv` in fresh directories. `strict` compares raw stdout and exit status, `exit` only the status. Stderr differences are counted separately (`rust2/gate/run-gate.sh:33-53`). This was a two-revision comparison with installed `/usr/bin/<applet>` executables. The Windows/Rust driver, WSL and C++ legs in `run-gate.sh:2-7` were not run. The replay excludes `win` and `note` rows and does not score filesystem effects, duration or terminal state.

**Local references, UNCALIBRATED.** The installed utilities identified themselves as GNU coreutils 9.7, util-linux rev 2.41.5, ncurses reset 6.5.20250216 and GNU binutils for Debian 2.44. System **GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu) — UNCALIBRATED** ran only the TSV setup snippets. The applets and references were invoked directly, with `LC_ALL=C.UTF-8` plus row overrides and no controlling terminal. No shell builtin served as a reference.

| Applet | Matching cases before | Matching cases after | Stderr differences before → after | Cases missing the stated criterion on both |
|---|---:|---:|---:|---|
| pwd | 2/2 | 2/2 | 0 → 0 | — |
| readlink | 24/24 | 24/24 | 1 → 1 | — |
| reset | 2/9 | 2/9 | 9 → 9 | `rs01`–`rs07`, no terminal |
| rev | 19/22 | 19/22 | 0 → 0 | `rv14` help, `rv16` and `rv17` version |
| seq | 60/60 | 60/60 | 7 → 7 | — |
| sha224sum | 48/50 | 48/50 | 1 → 0 | `s224a12` help, `s224a19` version |
| sha256sum | 31/31 | 31/31 | 1 → 0 | — |
| sha384sum | 26/28 | 26/28 | 1 → 0 | `s384a12` help, `s384a19` version |
| sha512sum | 31/31 | 31/31 | 1 → 0 | — |
| shred | 8/8 | 8/8 | 1 → 1 | — |
| shuf | 47/48 | 47/48 | 11 → 11 | `su31` version |
| sleep | 24/24 | 24/24 | 8 → 8 | — |
| strings | 56/57 | 56/57 | 4 → 4 | `sg56` version |
| sum | 26/26 | 26/26 | 0 → 0 | — |
| sync | 20/20 | 20/20 | 0 → 0 | — |
| tac | 26/27 | 26/27 | 0 → 0 | `ta27` version |
| tee | 22/22 | 22/22 | 0 → 0 | — |
| **Total** | **472/489** | **472/489** | **45 → 41** | **17 differences** |

Only `s224a06-directory`, `s256a06-directory`, `s384a06-directory` and `s512a06-directory` changed stderr. They all matched the local references after the fix. Each already agreed on empty stdout and status 1, so the primary score was unchanged. The help/version differences include embedded text at `rev.rs:59-70`, `digestsum.rs:295-356,518-526`, `gnuhelp.rs:18-32`, `shuf.rs:602`, `strings.rs:110-111` and `tac.rs:195`.

## Reproduction

Run from this branch at the repository root with cargo and rustc on PATH. The companion script writes generated crate roots, binaries and individual logs to fresh output directories. Its optional replay executes the reviewed checkout's fixture setup snippets. Each invocation reads the Rust sources or case tables from its current working directory.

```sh
probe="$PWD/cloud-reports/c67-wx-dive-commong-4.py"
out=$(mktemp -d)
git worktree add --detach "$out/original" 5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f
(cd "$out/original" && python3 "$probe" "$out/main") > "$out/main.log"
python3 "$probe" "$out/linux" > "$out/linux.log"
python3 "$probe" --replay "$out/main" "$out/linux" > "$out/verified.log"
```

`cargo build --locked --offline --manifest-path rust2/Cargo.toml -p winux-core` supplies the real rlib in a separate target directory per run. For each applet, `rustc --edition=2021 --extern winux_core=...` compiles a crate root with `#[path]` references to the source and required sibling modules. A second invocation adds `--test`. The runner filters by module with `--test-threads=1`. There are no generated Windows API stubs. The two C++ probes use `g++ -std=c++23 -fmodules-ts -Isrc -c` and add `-Itests` for the unit file. A script exit alone does not indicate that every probe passed. Inspect the summary and per-probe logs.

For syscall spot checks, repeat with `side=main` and `side=linux`. The applet probes have already created the fixtures.

```sh
for side in main linux; do
  (cd "$out/$side/sha224sum/work" &&
    strace -qq -e trace=openat,read,statx ../cmd indir /dev/null NUL.txt)
  (cd "$out/$side/sync/work" &&
    for args in '' '-f' 'f' '-d f' '-f f'; do
      strace -qq -e trace=sync,syncfs,fsync,fdatasync ../cmd $args
    done)
  for value in 0.0001 0.002; do
    strace -qq -e trace=nanosleep,clock_nanosleep "$out/$side/sleep/cmd" "$value"
  done
done
```

The directory probe intentionally returns nonzero. The separate pseudo-terminal, SIGINT and Python `hashlib` checks described above are supplemental to the script. No options, help, catalog keys or translated strings changed. The prototype reuses existing diagnostic paths.
