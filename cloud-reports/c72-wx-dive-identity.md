# WinuxCmd on Linux · identity and system information

**All 13 Rust applets linked in isolation after the prototypes. On main, only `hostid` and `users` linked.** One return-type correction in `winsys` unlocked 10 applets. A separate fix in `who` unlocked the last one. The final run of existing Rust applet tests had **76 passes and 11 failures**. The C++ registrations still stop in the Windows precompiled header.

The most consequential remaining issue is identity accuracy. The isolated `id` returned status 1 with the normal environment. Giving it `USERNAME=alice` made it report UID and GID 0 for a process running as UID and GID 1000. Consumers should treat these Linux identity results as placeholders.

## Measured changes

Source references below use **main at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`** unless marked **branch**. Bare Rust filenames are under [rust2/crates/winux-cmds/src](../rust2/crates/winux-cmds/src/). All runs used this Cloud computer. No full product, whole command crate, driver or FFI library was built.

| Revision and isolated change | Rust executables linked | Existing applet tests passed | Failed | Local case comparisons matched |
|---|---:|---:|---:|---:|
| `5a7517d4` main | 2/13 | 14 | 0 | 26/26 |
| `0994068e` convert the processor query to `Option` | 12/13 | 67 | 10 | 124/135 |
| `7c4aa6d9` call the typed session enumerator in `who` | 13/13 | 75 | 12 | 128/139 |
| `dc838a3b` use glibc for system CPU and page counts | 13/13 | 76 | 11 | 128/139 |

Each line counts only tests that actually ran. The two new failures at `7c4aa6d9` came from the newly runnable `who` suite. The last change fixed `getconf::tests::known_variables`. No applet test or expected output was edited. The comparison column is a separate replay of selected existing case rows against local executables, described [below](#local-case-replay).

### Per-applet build and test ledger

Each C++ cell gives the lines in `src/commands/<applet>.cpp` that include the precompiled header (PCH) and call `winux::rust2::run_command`, respectively. The adjacent column locates the Rust registry entry in `lib.rs`. Every C++ command hit the same first error **C** below. The Rust diagnostic column applies to both the ordinary build and the test build. Test cells show **passed / failed**. A dash means the test executable could not be built. Every final Rust executable and test binary linked.

| Applet | C++ PCH / call | Registry | Main Rust first error | Main tests | After shared type fix | Final tests | Final local matches |
|---|---:|---:|---|---:|---:|---:|---:|
| [arch](#arch) | 10 / 42 | 259 | E0308 | — | 3 / 0 | 3 / 0 | 9/9 |
| [getconf](#getconf) | 10 / 61 | 236 | E0308 | — | 7 / 1 | 8 / 0 | 6/7 |
| [groups](#groups) | 9 / 40 | 260 | E0308 | — | 3 / 2 | 3 / 2 | 10/10 |
| [hostid](#hostid) | 11 / 55 | 272 | none | 8 / 0 | 8 / 0 | 8 / 0 | 11/11 |
| [hostname](#hostname) | 10 / 81 | 237 | E0308 | — | 5 / 0 | 5 / 0 | 1/2 |
| [id](#id) | 10 / 57 | 238 | E0308 | — | 2 / 3 | 2 / 3 | 8/10 |
| [logname](#logname) | 10 / 43 | 346 | E0308 | — | 6 / 1 | 6 / 1 | 24/27 |
| [nproc](#nproc) | 10 / 51 | 232 | E0308 | — | 6 / 0 | 6 / 0 | 11/12 |
| [pinky](#pinky) | 5 / 55 | 307 | E0308 | — | 14 / 0 | 14 / 0 | 17/18 |
| [uname](#uname) | 10 / 65 | 239 | E0308 | — | 3 / 2 | 3 / 2 | 5/6 |
| [users](#users) | 10 / 41 | 273 | none | 6 / 0 | 6 / 0 | 6 / 0 | 15/15 |
| [who](#who) | 10 / 77 | 296 | E0282 | — | — | 8 / 2 | 4/4 |
| [whoami](#whoami) | 10 / 55 | 231 | E0308 | — | 4 / 1 | 4 / 1 | 7/8 |

### Actual first errors and shared fixes

#### E0308 in `winsys.rs:539:9`

The non-Windows implementation at lines 518–539 promises `Option<u32>`. Mapping the successful value of `available_parallelism()` leaves a `Result`. Rust checks the whole included module, even when an applet calls only the name or account functions. The diagnostic was identical across the 10 affected applets.

```text
error[E0308]: mismatched types
   --> .../winsys.rs:539:9
    expected `Option<u32>`, found `Result<u32, Error>`
    = note: expected enum `Option<u32>`
               found enum `Result<u32, std::io::Error>`
```

The [branch implementation](../rust2/crates/winux-cmds/src/winsys.rs#L534) uses `.ok().map(...)` at lines 534–538. An unsuccessful query yields `None`, preserving the caller's fallback in `nproc.rs:165`. Windows imports in `winsys.rs:32–33,76–142` are conditional. On the final run, `readelf -d` showed the same three dynamic dependencies for every isolated binary — `libgcc_s.so.1`, `libc.so.6` and `ld-linux-x86-64.so.2`.

#### E0282 in `who.rs:690:19`

At lines 663–674 both surviving Linux branches construct an unconstrained `Vec::new()`. The first field access cannot determine its element type.

```text
error[E0282]: type annotations needed for `&_`
   --> .../who.rs:690:19
690 |             .map(|e| e.user.as_str())
```

The [branch fix](../rust2/crates/winux-cmds/src/who.rs#L662) calls the existing `enumerate_entries(include_idle) -> Vec<WhoEntry>` on either platform unless records are suppressed (`who.rs:459–462,662–674` on the branch). Windows retains its session filter. The Linux enumerator still returns an empty list. In an exploratory build that also included `winsys`, E0308 preceded E0282. The only `winsys` use in `who.rs:440` is inside `#[cfg(windows)]` at line 381. Removing that extraneous dependency isolated E0282 on main.

#### C · shared C++ host

All 13 command compilations and all 13 C++ unit compilations failed before and after the changes. The first line below is the command error and the second is the unit-test error.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory
```

The command PCH continues with `windows.h` and Win32/CRT headers at `src/pch/pch.h:19–32`. The test chain is `tests/unit/<applet>/<applet>_unit_test.cpp:3` (line 4 for `pinky`) → `tests/framework/winuxtest.h:21` → `framework_pch.h:20`. The runner needs `CreatePipe` and `CreateProcessW` at `tests/framework/process_win32.cpp:52–54,77`. No C++ tests executed.

The shared fix for this layer is a Linux host for the Rust commands, or a platform split in the C++ PCH, bridge, build targets and test runner. The following dependencies come from source inspection. Compilation stopped before reaching them.

- `CMakeLists.txt:53–68,80,611–618` lists the replacements and drops their registrations when Rust is off. Disabling Rust removes these commands.
- `CMakeLists.txt:748–766,781–788,803–816` selects an MSVC triple and `winuxcmd_ffi.lib`, then propagates Windows libraries including `kernel32`, `advapi32`, `ntdll`, `wtsapi32` and `netapi32`. A Linux host needs native artifacts and conditional linkage.
- `src/bridge/rust2_bridge.cppm:38,52–74,295–297,559–571,1135–1151` uses `GetEnvironmentStringsW`, `GetCurrentDirectoryW` and `GetStdHandle` to supply the host state around `winuxcmd_run_v4`. A native adapter can supply the environment, working directory and stream facts through `winux_core`.

## Applet findings

The ledger identifies each compile fix. Runtime observations use the final isolated executables unless another stage is named. The proposed fixes below describe the remaining work. The CPU and page queries marked as prototypes are on the branch.

### arch

`arch.rs:22,87` prints `winsys::imp::machine_arch()`. The Windows path reads `SystemInfo.arch` via kernel32 `GetNativeSystemInfo` (`winsys.rs:49–62,76–79,193–202`). The non-Windows path at lines 528–530 always returns `unknown`. The run printed `unknown` with status 0 while `os.uname().machine` was `x86_64`. The test at `arch.rs:108–116` accepts any nonempty single line.

#### Proposed shared fix

Populate the machine field from Linux `uname(2)` in `winsys` for both `arch` and `uname -m`. Check the field against the running kernel to catch two identical placeholder responses.

### getconf

`getconf.rs:46–64,152–171` uses a case-insensitive Windows table. Both CPU names call the same helper. `winsys.rs:204–208,223–247` reads `SystemInfo` with `GetNativeSystemInfo` and divides `GlobalMemoryStatus` byte counts by page size. Linux used process parallelism, fixed 4096-byte pages and `(0, 0)` at lines 532–548. That zero caused `known_variables` to fail at `getconf.rs:283`.

#### Prototype on this branch

The GNU/Linux backend in [branch winsys.rs:540–592](../rust2/crates/winux-cmds/src/winsys.rs#L540) calls glibc `get_nprocs_conf`, `get_nprocs`, `getpagesize`, `get_phys_pages` and `get_avphys_pages`. [Branch getconf.rs:51–63,153–174](../rust2/crates/winux-cmds/src/getconf.rs#L51) uses separate configured and online counts in both individual queries and `-a`. Windows keeps its previous count for both. The [affinity experiment](#cpu-and-memory-controls) also exercises `nproc`.

#### Remaining limits

`ARG_MAX` was 32767 and `PATH_MAX .` was 260. Linux `sysconf` and `pathconf` reported 2097152 and 4096 respectively. The dump also gave `NAME_MAX` 260 against 255 locally. Replace those constants with `sysconf` and per-path `pathconf` in the same backend. The path check at `getconf.rs:174–189` accepts DOS device names and uses `fsutil.rs:234–264` for Windows path translation. Tests at `getconf.rs:264–284,304–323` explicitly accept Windows limits, so green tests cover only the existing contract.

### groups

`groups.rs:89–106,111–139` resolves the default name via `GetUserNameW`, then uses the named-user path for every lookup. `winsys.rs:95–97,130–151,249–258,432–472` binds advapi32 and netapi32, reads `GROUP_USERS_INFO_0` via `NetUserGetGroups` and frees it with `NetApiBufferFree`. The special `None` conversion at `groups.rs:43–55` uses `LookupAccountNameW` and the SID mapping at `winsys.rs:475–515`.

Linux reads `USERNAME` at `winsys.rs:550–552` and always returns `NERR_USER_NOT_FOUND` for a user lookup at lines 569–577. Bare `groups` silently exited 1. Both `groups agent` and `groups root` exited 1 with “no such user”. `self_line_shape` and `option_grammar` failed at `groups.rs:179,208`.

#### Proposed shared fix

Use an account backend in `winsys` shared with `id`. Read the effective primary GID and `getgroups` for the current process. Use `getpwnam_r`, `getgrouplist` and `getgrgid_r` for named users. Distinguish a missing user from a lookup failure and limit the `None` convention to Windows.

### hostid

This module already linked. `hostid.rs:3–11,33–46` describes the old registry model, but the active implementation hashes the injected `COMPUTERNAME` with FNV-1a and prints its low 32 bits. There is no registry call or `winsys` dependency. The absent variable produced `84222325` on main and on the branch. Setting it to `box-a` produced `6684bfe4` and `box-b` produced `6684c4fd`. The local `/usr/bin/hostid` returned `1aace85b`. The test at `hostid.rs:252–268` checks dependence on the environment.

#### Proposed shared fix

Add a separate host identifier operation to `winsys` backed by Linux libc `gethostid()`. Keep the eight-digit formatter. Changing the hostname provider alone cannot affect this code.

### hostname

The read path at `hostname.rs:361` uses kernel32 `GetComputerNameW` through `winsys.rs:76–78,165–174`. Lines 520–522 fall back to process `COMPUTERNAME` or `unknown`. It printed `unknown` here and echoed `box-a` and `box-b` under the corresponding overrides, just like `uname -n`. The host had a different, nonempty nodename. `hostname.rs:398–404` checks only the line shape.

#### Proposed shared fix

Share Linux `gethostname` or the `uname(2)` nodename with `uname -n`. Treat mutation separately. `hostname.rs:249–326` validates `-F` and returns success without applying it, while lines 345–359 reject a single name. A setter needs a permission-aware `sethostname` implementation and suitable error handling. The existing tests at lines 407–416 and 436–470 exercised the current behavior. No system hostname setter was run.

### id

`id.rs:217–228,233–266,295–351` formats a single process identity. The Windows path opens a token and calls `GetTokenInformation` for user, primary group and groups (`winsys.rs:95–128,155–158,336–425`). The group parser assumes an eight-byte offset and 16-byte SID entries at lines 360–374. `sid_to_account` derives numeric IDs from SID subauthorities, including domain/integrity remapping, then calls `LookupAccountSidW` at lines 269–333.

The non-Windows path at `winsys.rs:550–566` requires `USERNAME` and clones one account with ID `0` for every role. Bare `id`, `-u` and `-Gn` each returned 1 with `id: cannot get process identity`. The environment experiment produced `uid=0(alice) gid=0(alice) groups=0(alice)`. The host reported `uid=1000(agent) gid=1000(agent) groups=1000(agent)`. Failures were `default_format_shape`, `only_selectors` and `zero_and_operands` at `id.rs:386,406,449`.

#### Proposed shared fix

Give the `winsys` account backend real/effective UID and GID queries, supplementary groups and NSS name resolution shared with `groups` and `whoami`. Resolve operands independently. Currently only the process name or ID matches, and `-r` cannot select a different identity (`id.rs:233–253,290–316`). The space assertion at `id.rs:421` also assumes multiple groups, while this host reported one.

### logname

`logname.rs:73–82` calls the same `winsys::imp::user_name` as `whoami`. That is advapi32 `GetUserNameW` on Windows and process `USERNAME` elsewhere (`winsys.rs:95–97,249–258,550–552`). With no `USERNAME`, the applet returned 1 and `logname: no login name`. `prints_nonempty_login_name` failed at `logname.rs:96`. Here `os.getlogin()` raised errno 25 and `/usr/bin/logname` returned the same status and diagnostic as the applet. Setting `USERNAME=alice` made the applet print `alice` with status 0.

#### Proposed shared fix

Split login-session lookup from effective-account lookup. Use `getlogin_r` in a login provider shared with the session tools, with a real no-login outcome for detached jobs. A test that requires a nonempty login needs a session fixture.

### nproc

`nproc.rs:162–193` distinguishes installed processors from those available to this process. Windows uses `GetNativeSystemInfo` for the former and counts bits from `GetProcessAffinityMask(GetCurrentProcess(), ...)` for the latter (`winsys.rs:76–86,204–221`). On main, lines 532–540 use `available_parallelism()` for both and contain E0308. The OpenMP overrides apply only to the default path.

#### Prototype on this branch

After the type correction, [branch winsys.rs:534–562](../rust2/crates/winux-cmds/src/winsys.rs#L534) retains Rust's process query and obtains the configured count separately for `--all`. This fixed the pinned-process case and both `getconf` system counts. Default `nproc` still returned 4 versus 5 for local coreutils with the original affinity. The observed CPU quota was `400000 100000` in `/sys/fs/cgroup/cpu.max`. The default needs an explicit quota versus affinity policy for the intended coreutils version. All six existing tests passed even before the CPU split.

### pinky

The Windows block in `pinky.rs:310–344,395–435` uses wtsapi32 `WTSEnumerateSessionsW`, `WTSQuerySessionInformationW` and `WTSFreeMemory` with a current-user fallback. The Linux block returns an empty vector at lines 438–445. The default run printed just the heading. Short rows hardcode `console` and an unknown full name, then convert timestamps to FILETIME ticks (`pinky.rs:204–251`). The non-Windows `fs_win.rs:2018–2020` local-time conversion returns `None`.

Long format has an unconditional `winsys` dependency at `pinky.rs:450–453,562–568`, explaining E0308. It resolves only the current `USERNAME`, uses `USERDOMAIN` and synthesizes a home and shell at lines 260–291. `-l agent` showed `???` for the actual user. With the environment overrides, `-l alice` showed `LAB\alice`, `C:/Users/alice` and the literal shell field `/usr/bin/bash`.

#### Proposed shared fix

Reuse the session reader and native local-time conversion proposed for `who`, plus the NSS account backend for GECOS, home and shell. The 14 passing tests include formatter inputs supplied directly at `pinky.rs:628–682`. They do not establish that Linux sessions are enumerated.

### uname

`uname.rs:176–203` hardcodes `Windows_NT` for the kernel and OS, `PC` for the hardware platform and `unknown` for the processor. It asks `winsys` for the node, a numeric version triple and the machine. Those calls use kernel32 `GetComputerNameW`, ntdll `RtlGetVersion` on `OsVersionInfoW` and `GetNativeSystemInfo` (`winsys.rs:39–62,76–93,165–202`). Linux receives the environment-derived name, `(10, 0, 0)` and `unknown` at lines 520–530.

`uname -a` returned `Windows_NT unknown 10.0 0 unknown unknown PC Windows_NT`. Both `all_prints_every_field_in_gnu_order` and `single_flags_hold_positions` failed on the expected machine `x86_64` at `uname.rs:256,270`. The suite also asserts Windows strings at lines 238–259 and 264–296.

#### Proposed shared fix

Supply Linux `uname(2)` fields through `winsys`, sharing machine and nodename with `arch` and `hostname`. Keep release and version as strings. Move the hardcoded OS/platform selection and the handling of unknown fields under `-a` into platform-aware formatting.

### users

`users.rs:57–76` checks that a FILE operand can be opened and ignores its contents. It reads the injected `ctx.env.get("USERNAME")`, sorts at most one name and writes a newline. There is no WTS binding or `winsys` dependency in this module. With the [populated session file](#session-and-environment-controls) the result on both main and the branch was a bare newline, or `alice` under the override. The tests at `users.rs:105–128` exercise an injected user, an empty environment and a missing file.

#### Proposed shared fix

Consume the same Linux utmp/utmpx records as `who` and `pinky`. Read the requested file when supplied, select `USER_PROCESS`, preserve multiple sessions for one login and sort the resulting names.

### who

The independent E0282 fix enables execution. Windows uses wtsapi32 session enumeration and queries, `WTSGetActiveConsoleSessionId`, `ProcessIdToSessionId` and a kernel32 Toolhelp process walk for the session leader (`who.rs:164–239,262–305,314–378,381–457`). On Linux the typed enumerator at lines 460–463 is empty. Lines 651–661 check only existence of the supplied file. The session filter at lines 676–682 is Windows-only. Logon rendering at lines 485–505 depends on the same FILETIME conversion as `pinky`.

Bare `who` produced no output. `who -q` reported zero even with a populated file. `who -a` returned 1 with `who: option is not supported on Windows: --all` from `who.rs:612–621`. `heading_shape` and `long_form_columns` got one line instead of two at `who.rs:782,801` (branch lines 774 and 793). The former also expects a console row.

#### Proposed shared fix

Implement a Linux session provider for the default database and explicit files, carrying type, login, tty, PID, host and timestamp. Match `-m` against stdin's terminal, convert Unix timestamps with a native local-time routine and dispatch the other record selectors by type. Use a fixture for the tests that assume an interactive row.

### whoami

`whoami.rs:83–103` calls `winsys::imp::user_name`. The Windows side uses advapi32 `GetUserNameW` with a UTF-16 buffer (`winsys.rs:95–97,249–258`). The non-Windows side at lines 550–552 consults only process `USERNAME`. The normal run returned 1 with `whoami: cannot find name of user ID`. `prints_user_name` failed at `whoami.rs:135`. Under the override it returned `alice`, while the actual effective user was `agent`.

#### Proposed shared fix

Resolve `geteuid()` via `getpwuid_r` in the same account provider as `id -un`. Preserve an unresolved-name error and keep the login-session lookup used by `logname` separate.

## Runtime checks

### CPU and memory controls

I ran the same executables with the inherited CPU set and then used `os.sched_setaffinity` to pin the probe process and its children to CPU 0. The table compares `7c4aa6d9` with `dc838a3b`. Each pair is **original / pinned**. The control programs were invoked directly by Python.

| Query | Before glibc queries | After glibc queries | Local `/usr/bin` control |
|---|---:|---:|---:|
| `nproc` | 4 / 1 | 4 / 1 | 5 / 1 |
| `nproc --all` | 4 / 1 | 5 / 5 | 5 / 5 |
| `getconf _NPROCESSORS_CONF` | 4 / 1 | 5 / 5 | 5 / 5 |
| `getconf _NPROCESSORS_ONLN` | 4 / 1 | 5 / 5 | 5 / 5 |

The inherited set was CPUs 0–4. Both `os.sysconf` CPU queries returned 5. `getconf _PHYS_PAGES` went from 0 to 4610019, matching `os.sysconf("SC_PHYS_PAGES")`. Page size stayed at 4096. `getconf -a` also changed from zero available pages to a positive value (4192152 in the final repeat). Available memory varies during execution. The glibc implementation is conditional on `target_os = "linux"` and `target_env = "gnu"`. Other non-Windows targets retain the earlier estimates.

### Session and environment controls

`/var/run/utmp` was absent, so an empty default list was inconclusive. I compiled a private fixture generator with `gcc -std=c11` and the system `<utmp.h>`. It wrote three zero-initialized `struct utmp` records to a scratch file, 1152 bytes total. The records were `USER_PROCESS zoe pts/81`, `DEAD_PROCESS old pts/82` and `USER_PROCESS amy pts/83`, in that order. The control programs read the same file.

| Explicit file query | Branch stdout | Local coreutils stdout |
|---|---|---|
| `who -q sessions.utmp` | `\n# users=0\n` | `zoe amy\n# users=2\n` |
| `users sessions.utmp` | `\n` | `amy zoe\n` |

All four invocations returned 0. Setting `USERNAME=alice` and `USERDOMAIN=LAB` changed `users` to `alice\n` and left `who -q` at zero. Account probes used these same overrides. Host probes set only `COMPUTERNAME=box-a` or `COMPUTERNAME=box-b`. These experiments used `LC_ALL=C`, `TZ=UTC` and an otherwise empty environment. Linux controls used Python's `os` and `pwd` and direct `/usr/bin` executables. A second run with only `USERNAME=alice` added to that base environment reproduced the account behavior for `id`, `whoami`, `logname`, `groups` and `users`. The kernel identification from `os.uname()` was `Linux 6.18.64 x86_64`.

## Reproduction and coverage

The [companion probe](c72-wx-dive-identity.py) records build logs, test logs, generated Rust roots, command status/stdout/stderr, affinity samples and local comparisons. I ran the session fixture, environment overrides and Windows metadata checks separately. Use a new output directory for each revision. From this branch at the repository root, the following runs the two endpoints while leaving the checkout in place.

```sh
source "$HOME/.cargo/env"
probe="$PWD/cloud-reports/c72-wx-dive-identity.py"
out=$(mktemp -d)
mkdir "$out/main"
git archive 5a7517d4 rust2 src tests PROJECT_VERSION | tar -x -C "$out/main"
(cd "$out/main" && python3 "$probe" "$out/before")
python3 "$probe" "$out/after"
```

- The host was Debian 13.7, glibc 2.41, Python 3.12.14, g++ 14.2.0, rustc 1.101.0 (`4fe83d837`) and Cargo 1.101.0 (`6b5fa4792`), targeting `x86_64-unknown-linux-gnu`.
- Only `cargo build --manifest-path rust2/Cargo.toml -p winux-core --locked --offline --target-dir <out>` was needed as a prerequisite. Each generated root uses `#[path]` to include one real applet and its required helpers. `rustc --edition=2021 --extern winux_core=<out>/debug/libwinux_core.rlib` linked the normal binary and built a separate `--test` binary. No replacement APIs, stub modules or edited copies were supplied.
- The small host calls `run_contained` with the applet function, `Io`, `Ctx::new` and `ProcessEnv` (`rust2/crates/winux-core/src/lib.rs:54–71,231–235,338–350,503–521`). It has default stream facts. It bypasses dispatcher interception of help/version. The filter `<applet>::tests:: --test-threads=1` ran only that applet's existing tests. The harness clears `USERNAME`, `COMPUTERNAME`, `USERDOMAIN`, `OMP_NUM_THREADS` and `OMP_THREAD_LIMIT`. A failed probe is recorded and the next applet still runs.
- The separate C++ probes used `g++ -std=c++23 -fmodules-ts -Isrc -Itests -c` on each registration and unit source. The repository's Visual Studio product build and Windows test runner were outside this isolated exercise.
- As a separate compatibility check on Linux, all 13 isolated Rust test roots type-checked with `rustc --test --emit=metadata` for both installed targets `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`. Each used the target's `winux-core` rlib and `who` additionally included `wincon` and `winsys`. This check had no Windows link or execution stage.

### Local case replay

**GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu) — UNCALIBRATED**. Bash ran no reference commands for these comparisons. The companion runs each selected case directly against the isolated binary and the corresponding `/usr/bin/<applet>` with bare program name and `LC_ALL=C.UTF-8`. Observed versions included GNU coreutils 9.7, Debian glibc getconf 2.41 and hostname 3.25.

The full gate requires the Windows driver, C++ executable and WSL (`rust2/gate/run-gate.sh:130–131,308,868`). I replayed read-only rows from `rust2/gate/cases/<applet>.tsv` using its `strict` rule (status and stdout bytes) and `exit` rule (status only) at lines 881–890 and 909–913. The harness expands `@EMPTY@` and applies row environment assignments. It skips setup and stdin fixtures, Windows comparisons, record-only rows and host mutation. Of 306 input rows, 158 were `win`, 4 were `note` and 5 were `hostname -F` cases excluded from local comparison. **61/61 exit and 67/78 strict rows matched** on the final run.

The 11 local case differences were recorded separately from the Rust unit test failures.

- Equal status, different stdout for help in `gc19-help` and `id18-help`.
- Equal status, different version text in `hn20-version`, `id22-version`, `lo23-version`, `lo24-version-abbrev`, `lo25-version-then-h`, `np21-version`, `un18-version` and `wa06-version`. For example, isolated `id --version` reported coreutils 9.4 and the local executable reported 9.7.
- `pk11-unrecognized-long` (`pinky --lookup root`) returned 1 with an unrecognized option in the module and 0 with a heading in local coreutils. The option table at `pinky.rs:50–98` has only short application options.

A fresh archive of main and a second branch run with the final harness reproduced the build errors, test totals and per-case comparison results. The isolation results leave product integration, interactive session behavior and native Windows execution unverified.
