# WinuxCmd launch applets on Linux

**11 of 14 Rust modules built and linked after one shared change to `childproc`.** None built on the fetched `main`. The remaining compile failures are local to `nice`, `nohup` and `xargs`. Of the 11 runnable applet suites, 8 passed in full. Across those suites, 129 tests passed and 10 failed. Even some passing suites missed important runtime failures, including unchanged child buffering in `stdbuf` and zero resource usage in `time`.

A second shared change to `fsutil::resolve` fixed four failing reads of `/dev/null` and stopped `time` from writing a literal file named `NUL`. It exposed a separate copy failure in `install`. Both changes are prototypes. The C++ host remains Windows-specific. No product build was attempted.

## What was measured

| Revision on `codex/c71-wx-dive-launch` | Linux Rust libraries | Linked test binaries | Existing applet tests passed / failed | Isolated C++ registrations built |
|---|---:|---:|---:|---:|
| `5a7517d4` (origin/main at branch creation) | 0/14 | 0/14 | Could not run | 0/14 |
| `313e7898` (Unix child lookup and launch) | 11/14 | 11/14 | 129 / 10 | 0/14 |
| `f41d10cf` (also native Unix paths) | 11/14 | 11/14 | 129 / 10 | 0/14 |

I compiled each applet in its own crate root with the repository's support modules and separately compiled its unmodified in-tree Rust tests. I ran the applet namespace whenever the test binary linked. Each successful library also linked into a separate one-applet executable for the runtime checks below. The two prototype revisions had the same applet build outcomes and the same individual test failures. Shared-module tests are counted separately. See [reproduction](#reproduction) for commands and scope.

The CMake registration list and the delegation contract are in `CMakeLists.txt:52-58,80`. The Rust registry in `rust2/crates/winux-cmds/src/lib.rs:274-403` selects the implementations. Rust filenames below are relative to [rust2/crates/winux-cmds/src](../rust2/crates/winux-cmds/src). C++ registration filenames are relative to [src/commands](../src/commands). References use the baseline unless marked as prototype lines. All applet files stayed unchanged.

### First diagnostics

With `argopt` and `childproc` declared first in each probe, both the library and test compilations for **every** applet on main started with the following diagnostic. The locations are relative to the source symlinks in the generated probe directory.

```text
childproc.rs:43:14: error[E0433]: cannot find `windows` in `os`: could not find `windows` in `os`
```

The table gives the first Rust error per build. **Linked** means the library, direct host and test binary all built. A dash means the tests never started. The C++ column gives the lines of the precompiled header (PCH) include and the call into the Rust bridge. Every registration hit the same first header error, detailed below.

| Applet | Main first error (E0433) | After both changes | Tests passed / failed | C++ include, call |
|---|---|---|---:|---|
| diff3 | `childproc.rs:43:14` | Linked | 5 / 0 | `diff3.cpp:10,67` |
| env | `childproc.rs:43:14` | Linked | 15 / 1 | `env.cpp:10,90` |
| install | `childproc.rs:43:14` | Linked | 19 / 0 | `install.cpp:10,73` |
| nice | `childproc.rs:43:14` | E0433 `nice.rs:336:18` | — | `nice.cpp:11,52` |
| nohup | `childproc.rs:43:14` | E0433 `nohup.rs:54:14` | — | `nohup.cpp:11,59` |
| patch | `childproc.rs:43:14` | Linked | 28 / 0 | `patch.cpp:12,141` |
| sdiff | `childproc.rs:43:14` | Linked | 16 / 0 | `sdiff.cpp:10,64` |
| sed | `childproc.rs:43:14` | Linked | 21 / 1 | `sed.cpp:8,88` |
| split | `childproc.rs:43:14` | Linked | 14 / 0 | `split.cpp:10,93` |
| stdbuf | `childproc.rs:43:14` | Linked | 5 / 0 | `stdbuf.cpp:11,53` |
| time | `childproc.rs:43:14` | Linked | 2 / 0 | `time.cpp:4,68` |
| timeout | `childproc.rs:43:14` | Linked | 2 / 8 | `timeout.cpp:10,74` |
| watch | `childproc.rs:43:14` | Linked | 2 / 0 | `watch.cpp:10,63` |
| xargs | `childproc.rs:43:14` | E0433 `xargs.rs:110:14` | — | `xargs.cpp:8,101` |

### Shared barriers and independent checks

**Child launch.** On main, `childproc.rs:43` imports `std::os::windows::process::CommandExt` unconditionally. Every baseline build also reported E0599, no method named `raw_arg`, at `childproc.rs:745:7,746:7`. These calls assemble the `COMSPEC` / `cmd.exe /d /s /c` batch command at lines 731–747. Guarding only the import leaves both calls and a Windows resolver. Lines 122–160 convert slashes to backslashes, 195–215 expand PATHEXT, 310–322 classify batch, MZ and shebang files (no ELF), and 505–514, 542–565 search Windows directories using backslash joins.

In `313e7898`, [childproc.rs](../rust2/crates/winux-cmds/src/childproc.rs) gates the Windows extension and batch builder (47–48, 810–833). The Unix resolver (614–654) uses the injected, case-sensitive PATH, resolves relative and empty entries against the child cwd, checks for an executable regular file and hands the path to the OS. Native scripts use the kernel's interpreter handling. The Unix shell path leaves the command text alone (724–728). The command builder passes argv separately and clears the inherited environment before applying the supplied entries and cwd (840–884).

This is a limited PATH search. The execute-bit check does not establish effective access under ACLs or mount restrictions. An execution failure after lookup does not resume PATH search. The launch representation still requires UTF-8 paths. The kernel can report missing interpreters at spawn, where several callers collapse errors to permission denied.

**Operand paths.** On main, `fsutil.rs:234-263` sends even Unix names through `rust2/crates/winux-core/src/path.rs:759-789`. Its device map at lines 189–196 rewrites `/dev/null` to `NUL` and `/dev/tty` to `CONIN$`. In `f41d10cf`, [fsutil.rs:234–245](../rust2/crates/winux-cmds/src/fsutil.rs#L234-L245) preserves the empty-operand check and uses `winux_core::abs_path` (`rust2/crates/winux-core/src/lib.rs:426-434`) on Unix. The change applies to all Unix callers of this helper. It does not replace other direct device mappings or the non-Windows metadata and timestamp stubs at `fs_win.rs:1922-1928,1950-1960`.

I ran each column in a fresh directory containing one empty file named `empty`, with `LC_ALL=C` and `PATH=/usr/bin:/bin`. The commands below name the isolated executable by applet. The first five probes all reported “No such file or directory” for `/dev/null` with only the launch change.

| Probe | `313e7898` | `f41d10cf` |
|---|---|---|
| `diff3 /dev/null empty empty` | exit 2 | exit 0 |
| `sdiff /dev/null empty` | exit 2 | exit 0 |
| `sed -n p /dev/null` | exit 2 | exit 0 |
| `split /dev/null` | exit 1 | exit 0 |
| `install /dev/null output` | exit 1, stat failed | exit 1, “cannot create regular file 'output': File name too long” |
| `time -o /dev/null /bin/true` | exit 0, created a 35-byte `NUL` | exit 0, no `NUL` file |

**C++ host and test harness.** I compiled each registration and each corresponding C++ unit-test translation unit separately at all three revisions. The first errors were identical across the group.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory
```

The applet PCH also includes `windows.h`, `fileapi.h`, `handleapi.h` and `io.h` (`src/pch/pch.h:18-32`). The shared `src/bridge/rust2_bridge.cppm:38-39,54,286-306,486` depends on that PCH, `GetEnvironmentStringsW`, `HANDLE`, `GetStdHandle`, console APIs and `WriteFile`. CMake chooses MSVC Rust triples by default and propagates Windows libraries including `kernel32`, `advapi32` and `ws2_32` (`CMakeLists.txt:748-764,816`). Those later dependencies come from source inspection. Compilation never reached the product linker. A Linux host needs native environment, descriptor and terminal adapters plus target-specific build wiring, or a direct Rust host. `tests/framework/winuxtest.h:21-26` also includes the Windows process harness. No C++ test executable ran.

## Applet dossiers

These observations use the final isolated hosts. The fixes below distinguish what the shared prototypes enabled from work still needed. No applet code or existing test assertion was changed.

### diff3

`diff3.rs:13-15,717-765,1006-1023` imports **childproc** for `--diff-program`. The ordinary path computes edits in `diff_engine`, but the optional branch must also compile. It builds a child, captures stdout and parses normal diff output. There is no local Windows process API in that path. **fsutil** supplies native file operands through `diff3.rs:975` and `diff_engine.rs:378-399`.

With three identical files, `--diff-program=/usr/bin/diff` returned 0 with empty output. A missing program returned 2 and identified the missing subsidiary program. Both shared changes cover the launch and device cases exercised here.

### env

`env.rs:91-96,1004-1048` resolves against the newly assembled environment and cwd through **childproc**, then bypasses its normal command builder. `exec_argv` flattens argv into a Windows command line, including COMSPEC routing (`env.rs:1058-1133`). Only the Windows `spawn_ordered` uses `kernel32`, a UTF-16 environment block, standard handles, `CreateProcessW` and a wait (`env.rs:1144-1206,1239-1289`). The compiled non-Windows body at `env.rs:1292-1301` always returns 127. Signal options are accepted without action at `env.rs:727`.

`env -i MARK=one` printed `MARK=one` and exited 0. `env -i /bin/true` reported “No such file or directory” and exited 127. The failing test at `env.rs:1608-1622` wrote a non-executable text file. It got the expected status 126 but “Permission denied” instead of “Exec format error”.

**Next fix.** Extend the shared Unix launch API to carry argv, explicit argv[0], ordered environment entries and cwd without Win32 quoting. Replace the local stub and add child signal handling. The print-only path already returns before the spawn (`env.rs:1365-1372`).

### install

`install.rs:14-15,1134-1169` pulls in **childproc** for `-s` and `--strip-program`. Mode reads and writes already select Unix `PermissionsExt` (`install.rs:188-205`). Named accounts use Windows lookup and return false elsewhere. Numeric IDs reach unconditional Windows warnings (`install.rs:448-460,797-803,849-854`). The Windows timestamp path calls `fs_win::file_meta` and `set_file_times`. Its non-Windows replacement returns success without doing anything (`install.rs:463-482,1173-1181`).

`-s --strip-program=/bin/true` copied a regular file and returned 0, confirming child launch only. With a source timestamp explicitly set in the past, `-p` returned 0 but the destination mtime differed. `-o root` returned 1, “invalid user 'root'”. The **fsutil** fix got `/dev/null` past the source stat (`install.rs:1028-1045`). The next operation is `fs::copy` (`install.rs:1113-1124`), whose error passes through `fsutil.rs:27-36`, mapping `InvalidInput` to “File name too long”.

**Next fix.** Provide Unix account lookup, ownership and timestamp operations in the shared filesystem layer. Use a streaming copy for device inputs and preserve meaningful errors.

### nice

The shared **childproc** builder at `nice.rs:291-292` clears only the first barrier. `nice.rs:336-338,361` still needs Windows `AsRawHandle`, `CommandExt::creation_flags(CREATE_SUSPENDED)` and `Child::as_raw_handle`. Both missing methods produced E0599. Even the no-command path uses `GetPriorityClass(GetCurrentProcess())` (`nice.rs:94-95,279`). The unconditional `kernel32` declarations, Toolhelp snapshot, thread enumeration and resume, priority change, wait and exit-code calls are at `nice.rs:46-54,125-165,356-404`.

**Next fix.** Have the process layer read Unix priority with `getpriority`, apply `setpriority` in the child before exec and collect native wait status. Keep changes out of the hosting process. Compilation stopped before the Linux test link. Fixtures also set a Windows priority class and invoke `cmd /c` (`nice.rs:474-482,518-532`).

### nohup

`nohup.rs:54,358-378` uses **childproc** and separately imports Windows `CommandExt` to request `CREATE_NEW_PROCESS_GROUP`. Rustc reports E0433 on the import and E0599 on `creation_flags`. The terminal path opens the literal `NUL` for writing, reads HOME via case-insensitive `win32_env_get` and converts OS errors as Win32 codes (`nohup.rs:104-110,200-212,230-249`). A child without a numeric exit code maps to 125 (`nohup.rs:458`).

**Next fix.** Add child-only SIGHUP ignore handling to **childproc**, use a write-only Unix null device for terminal stdin, native environment and error handling, and Unix signal status. A new process group alone does not implement SIGHUP immunity. The test target failed to compile. Its child and redirection tests use `cmd` (`nohup.rs:505-520,652-720`).

### patch

The dependency is inside an optional checkout branch. `patch.rs:1624-1643,2673-2706` chooses RCS `co` or SCCS `get` for a missing controlled file, then accepts only `ChildLaunch::Image` and checks both child success and target existence. The import at line 2694 brings in **childproc** even for ordinary unified patches. The embedded ed interpreter at `patch.rs:1298-1303` does not launch `ed`.

The Unix resolver represents directly executable scripts as `Image`. With a scratch `RCS/v.c,v` and an executable `co` shell fixture on PATH that logged argv and wrote `a` to `v.c`, `patch -g1 v.c` received a one-line unified replacement. The fixture logged separate `-l` and `v.c` arguments, the file contained `b` followed by a newline and the exit was 0. This exercised the checkout protocol with a fixture. Real RCS and SCCS tools were not tested. For Unix filenames, guard the unconditional backslash replacement in `checkout` at line 1627 as the display helper already does at lines 1472–1479.

### sdiff

Both the merge editor (`sdiff.rs:303-336`, EDITOR or `ed`) and external comparator (`sdiff.rs:452-501,646-657`) resolve and run via **childproc**. The in-process reader at `sdiff.rs:679-686` goes through `diff_engine.rs:378-399` and **fsutil**. The Windows comparator test at `sdiff.rs:1160-1179` uses a `.cmd` fixture and was excluded by its existing cfg.

With `--diff-program=/usr/bin/diff`, equal files under `-s` returned 0 and differing files under `-w20` returned 1 with a side-by-side row. In a separate merge, `EDITOR=/bin/true` and the response `e l` retained the left line and returned 1. The shared prototypes suffice for these branches.

### sed

`sed/exec.rs:1732-1767` resolves `sh` via **childproc** for shell execution. The fallback still tries `cmd.exe /d /c` unconditionally on lookup failure. Given one input line, `-n 'e printf launched'` printed `launched` and exited 0. With PATH empty it exited 4, “sed: error in subprocess”.

In-place editing is independent. The Windows attributes module uses `OsStrExt`, `MetadataExt` and `SetFileAttributesW` from `kernel32`. The non-Windows getter returns `None` and the setter does nothing (`sed/exec.rs:228-255`). The replacement file loses the original attributes across rename (`sed/exec.rs:752,777-810`). In `sed.rs:644-669`, content and backup checks passed, then `perm.readonly()` failed. **Next fix.** Add Unix permission preservation to the shared filesystem layer and a Unix shell fallback to **childproc**. The native input path at `sed/exec.rs:677-703` already benefits from **fsutil**.

### split

The local Windows import and `cmd.exe` raw arguments are already guarded (`split.rs:12-14,555-566`). The filter branch calls **childproc** without a platform guard at `split.rs:550-553`. That pulls in the Windows first-word resolver and quoting (`childproc.rs:621-652,659-698` on main). Unix now leaves shell lookup to `sh -c`. **fsutil** also handles file input (`split.rs:1150,1326,1430`).

With `-l 1 --filter='cat > "$FILE"' - part` and two input lines, the applet returned 0 and wrote each line to the corresponding `partaa` or `partab`. With the literal prefix `'file $HOME '`, the same filter returned 2 because the shell expanded HOME inside the substituted filename. `split.rs:553,568-570` both substitutes text and exports FILE. **Next fix.** On Unix pass the filter unchanged and supply the filename only in the child environment.

### stdbuf

`stdbuf.rs:307-308,359-375` uses **childproc**, sets `WINUX_STDBUF_*` and `_STDBUF_*`, then waits. The cooperating Windows host calls `setvbuf` but explicitly ignores line mode (`src/Main/main.cpp:32-49,524-526`). The launcher does not load a Linux buffering library.

`-oL /usr/bin/printenv _STDBUF_O WINUX_STDBUF_O` returned 0 and printed two lines of `L`. I also compiled a glibc child that called `fputs("x", stdout)`, then reported `!!__flbf(stdout)` and `__fbufsize(stdout)` to stderr with stdout redirected to a file. Direct invocation and launches with `-oL`, `-o0`, and `-o128` all returned 0 and reported line flag 0 and size 4096. The marker changed in every wrapped run. **Next fix.** Supply a Linux child-side buffering library and loader integration for supported dynamic executables. Environment markers alone had no effect in this probe.

### time

`time.rs:517-518,551-573` uses **childproc**, measures wall time with `Instant`, waits and then requests metrics. The `AsRawHandle`, `GetProcessTimes`, `GetSystemInfo` and `K32GetProcessMemoryInfo` backend is gated (`time.rs:274-370`). The non-Windows collector at lines 373–379 returns constant zero CPU, RSS and faults, plus a fixed page size. The two tests at lines 654–714 exercise formatting, diagnostics and options.

With `-f '%U %S %M %R %Z %x'`, both `/bin/true` and a Python child allocating 12 MiB yielded `0.00 0.00 0 0 4096 0`. The latter child itself reported max RSS 18304 KiB and 4687 minor faults via `resource.getrusage`. **Next fix.** Collect Unix per-child usage as part of reaping (for example, `wait4`), obtain the host page size, and decode signaled exits. **fsutil** fixes the separate output path at `time.rs:495`.

### timeout

`timeout.rs:35,502-519` calls **childproc** to resolve and spawn. The wait loop uses `try_wait` and substitutes 125 for an absent exit code (568–587). Expiry computes a status from the requested signal, but the implementation uses `Child::kill` on the direct child, including for plain signal zero (590–658). The signal name in the message therefore need not match the signal delivered to the child. **Next fix.** Share a Unix signal, process-group and wait-status backend with the other launchers, including foreground handling and the delayed kill phase.

`1 sh -c 'exit 7'` returned 7. `0.05 /bin/sleep 2` returned 124. `-s 0 --preserve-status 0.05 /bin/sleep 2` returned 128. The existing suite failed in three distinct ways.

- Five tests launched `cmd /c` and got 127 where they expected 0 (`timeout.rs:711-712,884-885,893-894,916-917,928-929`). These include the duration and signal grammar tests at their child execution assertions.
- Two used the System32 `ping.exe` path constructed at `timeout.rs:698-705` and got 127 where they expected 124 (720–721, 743–744).
- `non_pe_children_report_gnu_wording` expected “Exec format error” at `timeout.rs:764-771`. A direct repeat on a non-executable text file returned 126 and “Permission denied”.

### watch

The default shell branch already chooses `sh -c` on Linux and `cmd.exe /c` on Windows (`watch.rs:275-285`). The direct `-x` branch at `watch.rs:13,305-327,508-512` needs **childproc** at compile time for both modes. This is the only Rust compile barrier observed here. The two tests (`watch.rs:594-629`) cover options and helpers, so I also ran one cycle through each launch path.

`-t --count=1 -x printf %s 'two words'` printed `two words`. The shell form `-t --count=1 printf hello` printed `hello`. Both returned 0. The shell branch receives no `Ctx` and inherits the host's cwd and environment. Header and interval lookup still use case-insensitive `win32_env_get`, with COMPUTERNAME preferred over HOSTNAME (`watch.rs:247-253,424-429`). **Next fix.** Add a context-aware shell launcher to **childproc** and use native Unix environment lookup for these settings.

### xargs

The compiler checks both in-process echo (`xargs.rs:1357-1376`) and the external launcher, which imports **childproc** at `xargs.rs:114-116` and resolves commands at lines 1407 and 2057. After the shared fix, E0433 remains on Windows `CommandExt` at `xargs.rs:110` and `AsRawHandle` at 1810 and 1837. E0599 remains on `raw_arg` at 1440 and 1442 and `as_raw_handle` at 1823 and 1843. The `cmd /c` quoting branch is at 1428–1451. For parallel launches, `wait_one` calls `wait_any`, which links `kernel32` and uses `WaitForMultipleObjects` or polls `WaitForSingleObject` (1333–1347, 1807–1850).

**Next fix.** Keep Unix argv as native arguments, budget argv and environment in bytes instead of Windows UTF-16 and cmd limits (120–129, 1020–1053, 1092–1115), and add a shared Unix wait-any operation for owned children. Replace `CONIN$` with a Unix tty adapter (899–904) and use native error and signal status instead of Win32 error 206 and NTSTATUS mapping (1498–1505, 1883–1904). The test target failed to compile. Tests at `xargs/tests.rs:738-750,799-816` also depend on `cmd`.

## Shared tests and verification limits

I ran the helper namespaces once per revision, separately from the applet totals. On main I compiled a root containing only `childproc` and another containing `fs_win` and `fsutil`. After each change I used the linked `diff3` test binary, which includes both helpers.

| Test filter | Main | Launch change | Both changes |
|---|---|---|---|
| `childproc::` | E0433 at 43:14 | 2 passed, 15 failed | 2 passed, 15 failed |
| `fsutil::` | 4 passed, 3 failed | 4 passed, 3 failed | 5 passed, 3 failed |

- All 15 existing Linux-enabled resolver tests failed. Twelve observed `NotExecutable` on fixtures written without Unix execute permission. Three shell-fallback tests found the actual `/bin/sh` where the fixtures expected a fake `sh.exe` or no shell. See prototype `childproc.rs:906-924,927-959,961-1016`. The two new Unix tests at lines 1281–1327 passed, including an actual executable script with spaces and a `.cmd` suffix, a literal dollar sign in argv, child cwd, and PATH search past a non-executable file.
- The same three existing filesystem tests failed on every run. Their assertions use Windows drive and shell-namespace roots (prototype `fsutil.rs:815,880,922`). The new Unix device and literal filename test passed (prototype `fsutil.rs:761-769`). No existing test was disabled.
- On this Linux machine, all 14 isolated Rust test roots also passed `--test --emit=metadata` for `x86_64-pc-windows-msvc` at all three revisions. This checks Windows cfg branches and types only. There was no Windows link or execution.
- The product-level gate expects Windows executables and WSL (`rust2/gate/run-gate.sh:130-131,295-308`). It was outside this isolated run. The C++ test compilation failures above precluded running those tests.

## Reproduction

I ran the probes on Debian 13.7 with Linux 6.18.64 x86_64 and glibc 2.41. The Linux Rust target was `x86_64-unknown-linux-gnu`. Tool versions were `rustc 1.101.0 (4fe83d837 2026-12-22)`, `cargo 1.101.0 (6b5fa4792 2026-12-16)` and `g++ (Debian 14.2.0-19) 14.2.0`. The harness shell was **UNCALIBRATED GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu)**. No Bash comparison was made. The system `/bin/sh` resolved to `/usr/bin/dash`.

The [probe script](c71-wx-dive-launch.sh) builds only `winux-core` and `winux-regex` with Cargo, offline and locked. It symlinks the actual command sources and test data into a fresh output tree. Each generated crate root declares its own applet and the needed modules (including the existing `echo` implementation for `xargs`). It never compiles the full command registry, driver, FFI crate or CMake project. Rustc builds an rlib and, independently, a libtest executable. The direct host calls `winux_core::run_contained` with process IO, cwd, environment and default host facts. The tests use their own injected fixtures.

Run from this branch with the installed targets and a writable scratch directory. The following keeps the checkout untouched and runs the same script against all three source revisions.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
probe="$PWD/cloud-reports/c71-wx-dive-launch.sh"
scratch=$(mktemp -d)
for rev in 5a7517d4 313e7898 f41d10cf; do
    tree="$scratch/$rev"
    mkdir "$tree"
    git archive "$rev" PROJECT_VERSION rust2/Cargo.toml rust2/Cargo.lock \
        rust2/crates src tests/framework tests/unit | tar -x -C "$tree"
    (cd "$tree" && bash "$probe" "$scratch/$rev-linux")
    (cd "$tree" && bash "$probe" "$scratch/$rev-msvc" x86_64-pc-windows-msvc)
done
```

Read each output directory's `<applet>/build.log`, `link.log`, `cpp.log`, and, where produced, `host.log` and `tests.log`. The cross-target diagnostics are in `check.log`. The script continues past individual failures so the complete matrix is available. It runs `./tests "<applet>::" --test-threads=1` with a 120-second external timeout. I verified the selected test names and outcomes in the logs. No selected applet tests were ignored. For the additional C++ test probes, I ran the following command from each source tree for each applet name `n`, with `out` set to its Linux output directory.

```sh
LC_ALL=C g++ -std=c++23 -fmodules-ts -Itests -Isrc -c \
    "tests/unit/$n/${n}_unit_test.cpp" -o "$out/$n/cpp_test.o"
```

For example, after the last revision, the following runs the two separate helper filters and selected direct-host checks. The helper suites include the failures above.

```sh
out="$scratch/f41d10cf-linux"
"$out/diff3/tests" 'childproc::' --test-threads=1
"$out/diff3/tests" 'fsutil::' --test-threads=1
"$out/env/applet" -i /bin/true
"$out/timeout/applet" 1 sh -c 'exit 7'
"$out/time/applet" -f '%U %S %M %R %Z %x' /bin/true
printf 'line\n' | "$out/sed/applet" -n 'e printf launched'
```
