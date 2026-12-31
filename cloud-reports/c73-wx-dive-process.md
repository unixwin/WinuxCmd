# Linux portability of WinuxCmd process applets

**All 11 Rust applets linked in isolation after two shared changes, up from 9 on main.** The number of existing applet tests that passed rose from 55 to 133. No executed test failed. All 11 C++ wrappers still fail on the first Windows header. Most Rust implementations select a placeholder on Linux. In particular, `kill` reported success without delivering SIGTERM. `vmstat` already reads live counters when explicitly pointed at `/proc`.

## Baseline and scope

I tested `unixwin/WinuxCmd` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` (the verified `origin/main` tip) on Linux 6.18.64 x86_64, using rustc 1.101.0 (4fe83d837), Cargo 1.101.0 (6b5fa4792) and g++ 14.2.0 (Debian 14.2.0-19). Rust used the host target `x86_64-unknown-linux-gnu`. I compiled individual translation units and Rust module sets only. I did not configure or build the product, run its Windows integration suite or compare with a system shell.

Unless marked otherwise, Rust paths below are relative to `rust2/crates/winux-cmds/src/` at that baseline. The C++ entries are relative to `src/commands/`. All eleven names appear in `CMakeLists.txt:74-80`. Turning Rust off removes their registrations (`CMakeLists.txt:612-616`).

## Per-applet build results

Each row is a separate Linux binary and a separate test binary. **Linked** means there was no Rust compile or link error. Counts include only the existing tests for that applet. **Blocked** means rustc failed before tests could run. The C++ column gives the PCH include line and the Rust dispatch line in each wrapper. The last column points to the Rust registry entry in `lib.rs`.

| Applet | C++ wrapper, include → dispatch | Rust before | Tests before | Rust after | Tests after | Registry line |
|---|---|---|---:|---|---:|---:|
| `kill` | `kill.cpp:12 → 196` | Linked | 2 | Linked | 2 | 404 |
| `killall` | `killall.cpp:8 → 57` | Linked | 3 | Linked | 3 | 352 |
| `lsof` | `lsof.cpp:9 → 95` | E0433 at `childproc.rs:43:14` | Blocked | Linked | 33 | 314 |
| `pgrep` | `pgrep.cpp:8 → 55` | Linked | 2 | Linked | 2 | 380 |
| `pkill` | `pkill.cpp:8 → 59` | Linked | 2 | Linked | 2 | 382 |
| `ps` | `ps.cpp:7 → 74` | E0433 at `childproc.rs:43:14` | Blocked | Linked | 45 | 217 |
| `renice` | `renice.cpp:7 → 44` | Linked | 2 | Linked | 2 | 393 |
| `top` | `top.cpp:11 → 214` | Linked | 17 | Linked | 17 | 343 |
| `uptime` | `uptime.cpp:10 → 41` | Linked | 4 | Linked | 4 | 397 |
| `vmstat` | `vmstat.cpp:9 → 45` | Linked | 22 | Linked | 22 | 331 |
| `w` | `w.cpp:10 → 49` | Linked | 1 | Linked | 1 | 354 |

## What fails first

**Every C++ wrapper reported the same first diagnostic on Linux.**

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
```

The next includes at `src/pch/pch.h:19-32` require `windows.h`, `io.h`, Toolhelp and other SDK headers. The shared fix is a portable host and bridge. Even with a separate PCH, `src/bridge/rust2_bridge.cppm:38,54-71,289-297,559-571` uses the Windows environment block, wide cwd and console handles to call `winuxcmd_run_v4`. CMake selects MSVC triples, a `.lib` and Windows import libraries (`CMakeLists.txt:748-766,798-816`). A Linux host could call the Rust command interface with native streams and environment. These downstream requirements are source observations. The wrapper probes stopped at the header.

**The Rust builds of `ps` and `lsof` stopped at the same import.** The compiler reported this first in both binary and test builds.

```text
error[E0433]: cannot find `windows` in `os`
  --> childproc.rs:43:14
43 | use std::os::windows::process::CommandExt as _;
```

`ps/collect.rs:34-44` reaches into `nice.rs:65-74` for one numeric conversion, even on Linux. That compiles the entire `nice` module including `childproc` (`nice.rs:34`), the unguarded `kernel32` link (`nice.rs:46-55`), `AsRawHandle`, `CommandExt`, `creation_flags` and `as_raw_handle` (`nice.rs:336-338,361`). The batch launcher also needs `CommandExt::raw_arg` (`childproc.rs:745-746`). The compiler failed before linking. `lsof.rs:1351` references `ps::model::comm_of_image`, so declaring the real `ps` module also brings in `ps.rs:22-27` and that collector. A narrower control exposing only the original `ps/model.rs` under `ps::model` linked and passed 33 `lsof` tests on the baseline.

**Adding `winsys` to the isolated `ps`, `lsof` and `vmstat` sets exposed a separate error.** It was first for `vmstat` and secondary to E0433 for the others. The registry declares it unconditionally (`lib.rs:118`), but the relevant calls are Windows-only (`winproc.rs:340-341,952`, `ps.rs:249-252`, `ps/collect.rs:255-272`, `vmstat.rs:1123-1124,1192`). Minimal Linux `vmstat` therefore builds without it.

```text
error[E0308]: mismatched types
   --> winsys.rs:539:9
expected `Option<u32>`, found `Result<u32, Error>`
```

## What the prototypes changed

1. **Split the priority conversion from process creation** in `ae78f74a`. The private module `priority.rs:5-21` holds the Win32 class constants and the shared class-to-nice mapping. See that revision's `lib.rs:163`, `ps/collect.rs:25,35-44`, `nice.rs:36-39` and `renice.rs:23-26`. The commands keep their different reverse conversion thresholds. This removed the `nice → childproc` dependency from the isolated `ps` and `lsof` builds. Both linked immediately and passed 45 and 33 tests respectively. The two existing `renice` tests also passed. The new standalone mapping test at `priority.rs:23-36` passed separately with `rustc --edition=2021 --test priority.rs -o "$out/priority-test" && "$out/priority-test"` from the module directory.
2. **Fix the non-Windows return type** in `68834ca7`. At that revision's `winsys.rs:538-541`, `.ok()` converts the result of `available_parallelism()` to the declared optional value before mapping it to `u32`. A standalone probe went from E0308 to `Some(4)`, equal to the standard library query here.

I also repeated the three builds with `winsys` explicitly declared. These are separate controls and their tests are excluded from the totals above.

| Extended module set | Baseline first error | After priority split | After both changes |
|---|---|---|---|
| `lsof` + `winsys` | E0433 | E0308 | Linked, 33 passed |
| `ps` + `winsys` | E0433 | E0308 | Linked, 45 passed |
| `vmstat` + `winsys` | E0308 | E0308 | Linked, 22 passed |

The prototypes leave the collectors, signal paths and product wiring unchanged. `lib.rs:24,70` still declares `childproc` and `nice` in the complete command library. No full-library or product build verdict follows from these isolated results.

## Runtime findings and next shared fixes

I called each linked `<name>_cmd` directly through injected `Io` and `Ctx`. A Python harness started `/usr/bin/sleep 30`, checked its `/proc/<pid>/comm` and descriptor 0, then cleaned it up after the probes. `P` denotes that child's PID and `Q` its parent's PID. The baseline used P=4208, Q=4206 and the final run used P=7749, Q=7747. Results apply to both runs where a binary existed. The shared fixes below describe work still needed for live Linux behavior.

### kill

**Observed** — `kill -0 1000000000` returned 0 even though `/proc/sys/kernel/pid_max` read 4194304. `kill -TERM P` also returned 0. The child was still running after a 250 ms wait in each run.

**Cause** — `kill.rs:146-175,196-248` opens a Windows process, checks its exit code and uses `EnumWindows`, `PostMessageW(WM_CLOSE)`, `WaitForSingleObject` and `TerminateProcess` via kernel32/user32. At `kill.rs:251-260` the Linux path rejects negative signals and two special PID values, then simply returns success. Queued payloads are rejected and target parsing accepts only unsigned decimal PIDs (`kill.rs:381-418`).

**Shared fix** — Give `kill`, `pkill` and `killall` one POSIX signal backend. Pass the actual signal to `kill(2)`, including the zero probe, and preserve permission and missing-process errors. Validate signed PID semantics before conversion. Group targets and queued delivery also need parser and `sigqueue` support.

### killall

**Observed** — `killall -s 0 sleep` returned 1 and printed `sleep: no process found` while the child was alive.

**Cause** — This applet has its own `sys` module. It uses `ProcessEntry32W`, Toolhelp, `QueryFullProcessImageNameW`, `GetProcessTimes`, token/SID lookup, `TerminateProcess` and wait handles (`killall.rs:184-210,226-280,318-376,379-432,441-479`). The non-Windows replacements at `killall.rs:495-517` give an empty list, zero time, no accounts, false liveness and unsupported termination. The caller skips PID 4, normalizes paths as Windows paths, strips `.exe` and passes no signal number for nonzero delivery (`killall.rs:166-173,695-731,750-766,783-790,819-825`).

**Shared fix** — Adapt `ProcEntry` to the same Linux procfs snapshot as `procps_select`, including executable path, UID and creation time. Keep Windows path and PID rules on Windows. Use the shared signal backend and track identity across `-w` waits to handle PID reuse.

### lsof

**Observed** — The complete module went from E0433 to a linked binary. `lsof -p P` returned 1 with both streams empty despite the open descriptor. The model-only control did the same before and after, passing 33 existing tests on each run.

**Cause** — The priority split resolves the `ps` build dependency above. Live collection is a second issue. `lsof.rs:32-33,3401-3442` selects `NoSystem` on Linux. It returns no processes, no network or account resolutions and ENOENT for metadata and directories. `lsof/win.rs:928-929,1606-1619,1823-1839` uses the NT system handle table, the `winproc` snapshot and `DuplicateHandle`. Object and file queries use `NtQueryObject`, `NtQueryInformationFile` and `GetFileInformationByHandle` (`lsof/win.rs:507,567-608,631`). Sockets and RPC depend on IP Helper, Winsock and Rpcrt4 (`lsof/win.rs:241-261,1016-1024,2269-2288`).

**Shared fix** — Implement `lsof::Collector` over the shared process snapshot plus `/proc/<pid>/{fd,fdinfo,cwd,exe,maps}`. Resolve socket inodes in the appropriate network namespace and use native filesystem, account and service lookups. The tests inject `Fake` (`lsof/tests.rs:166-200,269-282`).

### pgrep

**Observed** — `pgrep -P Q -x sleep` returned 1 without a match.

**Cause** — `pgrep.rs:121-139,202-203,216-234` uses `procps_select::sys` for account validation, session, process and thread data. On Windows it uses `Process32FirstW/NextW` and `Thread32First/Next`, `NtQueryInformationProcess` for command lines, `ProcessIdToSessionId`, process times and token lookups (`procps_select.rs:436-489,585-618,648-708,730-787`). The `-L` lock probe uses wide paths, `CreateFileW` and `LockFileEx` (`procps_select.rs:555-582`). On Linux the process and thread vectors are empty, session defaults to 1, time is zero and account, lock and owner queries fail (`procps_select.rs:845-882`).

**Shared fix** — Implement the Linux side of `procps_select::sys` for both selectors. Read `stat`, `status`, `cmdline` and `task` under each PID. Preserve separate real and effective identities, use native session and pidfile locking APIs and normalize start ticks before age comparisons. The selector currently compares one owner against both UID lists, uses 100 ns units and strips `.exe` (`procps_select.rs:137-144,275-329`).

### pkill

**Observed** — `pkill -0 -P Q -x sleep` returned 1 with empty output while the child was alive.

**Cause** — `pkill.rs:98-107,240-241,254-282` parses the signal and then encounters the same empty `procps_select` list. Even with rows, the Linux check returns false and termination returns `unsupported` (`procps_select.rs:883-888`). On Windows `OpenProcess` and `WaitForSingleObject` probe liveness. Nonzero signals all become `TerminateProcess(h, 1)` followed by a wait (`procps_select.rs:789-842`). The call at `pkill.rs:264` has already dropped the requested signal number.

**Shared fix** — Use the `pgrep` procfs selector and change the delivery interface to accept the signal, then reuse the `kill` backend. Filling the process list alone leaves both probe and delivery broken. The C++ wrappers for `pkill` and `killall` also include `procps_select.h` at line 18, which still uses `HANDLE`, `ReadFile`, `CreateFileW` and `FILETIME` (`src/commands/procps_select.h:321-357,510-517`).

### ps

**Observed** — After the priority split `ps -p P` reached the live entry and returned 1 with `fatal library error, reap`. Its 45 tests include synthetic process tables (`ps/tests.rs:78-128,161-172`).

**Cause** — `ps.rs:271-282,303-315` uses `collect::snapshot` and handles `None` with that diagnostic. Linux returns `None` unconditionally in `ps/collect.rs:337-340` and for account names in `ps.rs:247-257`. The Windows collector at `ps/collect.rs:255-335` relies on `winproc::sys::snapshot`, process handles, token users/groups, console hosts, priority classes and process parameters. `winproc.rs:522-525,650-658,716-740` reads `NtQuerySystemInformation` class 5 as `SysProcInfo` and thread records. The alternate `winproc` snapshot also returns `None` (`winproc.rs:1488-1497`).

**Shared fix** — Keep `priority` for the build. Fill `ps::model::Snapshot` directly from the Linux procfs snapshot and native account resolver. Use the Linux session ID, process group, controlling terminal and nice fields in place of console ancestry (`ps/collect.rs:83-143`). Convert ticks and boot time for the existing FILETIME consumers (`winproc.rs:27-31,203-209`, `ps/output.rs:503-513`). Changing only `winproc::sys::snapshot` would leave `ps` on its separate Linux `None` path.

### renice

**Observed** — `renice 10 -p P` returned 1 with `Function not implemented (os error 38)`.

**Cause** — `renice.rs:76-127` opens a kernel32 process handle and calls `GetPriorityClass` and `SetPriorityClass`. The Linux replacement explicitly returns raw error 38 (`renice.rs:130-141`). Groups and users are rejected during parsing (`renice.rs:173-186`). Even PID mode maps the requested value into a Windows class before calling the backend (`renice.rs:60-74,257-282`).

**Shared fix** — The prototype shares only the class conversion. Let a POSIX priority backend for `nice` and `renice` take signed nice values and target kind, using `getpriority(2)` and `setpriority(2)` directly. Keep class conversion in the Windows path and enable the group/user selectors on Linux. The live and missing-PID Rust tests are Windows-only (`renice.rs:353-383`).

### top

**Observed** — `top -b -n 1 -p P` returned 0 with no process row, `0 total, 1 running`, zero physical memory and `00:00:00 up 0:00`. The wrapper handles some informational flags itself (`top.cpp:189-214`). This probe exercised the batch sampler.

**Cause** — `top.rs:1558-1582` always constructs `WinSampler`. Windows time, CPU, memory and width use `GetTickCount64`, `GetLocalTime`, `GetSystemTimes`, `NtQuerySystemInformation`, `GlobalMemoryStatusEx` and `GetConsoleScreenBufferInfo`. The corresponding fallbacks supply zero, defaults, an empty vector or no width (`top.rs:1024-1074,1094-1117,1136-1174,1193-1213,1243-1266`). Process data uses Toolhelp, `GetProcessTimes`, `K32GetProcessMemoryInfo` and token/SID lookup. The other branches supply no rows, blank owner and a single CPU (`top.rs:1288-1306,1396-1426,1495-1531`). The renderer assumes one user. The sampler assumes one running task and derives load from CPU percentage (`top.rs:751-768,992-1019`).

**Shared fix** — Implement a Linux `Sampler` using the `ps` snapshot and `vmstat` procfs counters, plus `/proc/loadavg`, uptime, session count and host terminal width. Derive task-state counts from the actual rows. Replacing `winproc` alone would miss this independent sampler.

### uptime

**Observed** — The default returned 0 with `00:00:00 up 0 min`, one user and unavailable averages. `uptime -s` returned 0 with `1970-01-01 00:00:00`.

**Cause** — The Windows implementation links wtsapi32 and kernel32, enumerates active sessions with `WTSEnumerateSessionsW` and `WTSQuerySessionInformationW`, and computes boot time using `GetTickCount64`, `GetLocalTime` and SYSTEMTIME/FILETIME conversions (`uptime.rs:43-71,94-154`). Linux supplies zero uptime, epoch dates and one user (`uptime.rs:157-188`). The default formatter hardcodes `N/A` for load (`uptime.rs:265-269,303-322`).

**Shared fix** — Share a Linux clock, load and session provider with `w` and `top`. Read uptime and load from procfs, derive the boot timestamp with local-time conversion and count real logins through utmpx or an available session service. Pass averages to the formatter.

### vmstat

**Observed** — Without an override, `vmstat` returned 0 with `free` and `cache` both zero and `id` 100. Injecting `WINUX_VMSTAT_PROCFS=/proc` into `Ctx.env` returned 0 and populated the same columns. The baseline `free/cache/id` values were `17178416/484280/90` and the final values were `16648632/950952/87`. These are separate live samples.

**Cause** — `vmstat.rs:390-403` honors the override first, otherwise selects `NullSource` off Windows. It returns a default sample with uptime 1.0 and page size 4 KiB, empty disks and no slabs (`vmstat.rs:1087-1121`). `WinSource` uses PDH for disk queue time plus `winproc::sys` memory, paging, disk, CPU, process and boot data (`vmstat.rs:1142-1177,1221-1290`). These include `GlobalMemoryStatusEx`, `K32GetPerformanceInfo` and `GetSystemTimes` (`winproc.rs:1140-1184`).

**Shared fix** — On Linux default to the existing `vmstat::procfs::Procfs`, preserving the explicit fixture root and input checks (`vmstat.rs:530-540`, `vmstat/procfs.rs:48-118,120-153`). Share the counter reader with `top`. The `winsys` type fix only affects builds that include that module. No change to the data-source default was needed to test the override.

### w

**Observed** — `w` returned 0, printed the uptime line with `00:00:00 up 0 min`, zero users and unavailable averages, then the column headings and no session rows.

**Cause** — The Windows path combines `GetTickCount64`, WTS session enumeration and queries with Toolhelp, `ProcessIdToSessionId` and `GetProcessTimes` (`w.rs:149-186,263-285,325-376`). Linux returns zero uptime and an empty row vector (`w.rs:380-391`). The header embeds midnight and unavailable averages independently of the backend (`w.rs:448-469`). The row renderer ignores `logon_time` and prints spaces (`w.rs:512-537`). Empty output alone cannot establish whether the host had logged-in users.

**Shared fix** — Reuse the `uptime` clock and session provider and join login records to the shared procfs process table by terminal and session. Populate login, idle and CPU fields and render the supplied clock, averages and login time.

## Verification boundaries

- Both before and after, I attempted to compile every wrapper using `g++ -std=c++23 -fmodules-ts -Isrc -c src/commands/<name>.cpp -o <scratch>/<name>.o`. I also tried each `tests/unit/<name>/<name>_unit_test.cpp` separately with `g++ -std=c++23 -Itests -include tests/framework/framework_pch.h -c`. All eleven test sources stopped at `./tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory` in both runs. The normal suite depends on product executables (`tests/CMakeLists.txt:80-81,152-166`). The three-way gate also expects Windows executables (`rust2/gate/run-gate.sh:4-7`).
- I built only `winux-core` and `winux-regex` with Cargo. The Linux test runs used the unchanged applet tests via `rustc --test`, filtered to the named module, including nested modules. The totals exclude filtered dependency tests, repeat runs and controls. Windows-only tests such as `top.rs:1862,2163` were excluded by target configuration.
- After both changes I also ran `rustc --test --emit=metadata` on isolated `ps`, `lsof`, `renice`, `nice` and `vmstat` module sets using target-specific support libraries for `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`. All ten type checks succeeded. No Windows binary was linked or run.

## Reproduce the isolated Rust builds

I reran this block against an archive of `5a7517d4` and the checkout at `68834ca7`. It reproduced each first error and test count in the main table. Run it from the checkout root with the Rust toolchain on PATH. The scratch roots link to the original files and subdirectories, including nested tests. The harness adds only a temporary crate root and a caller. The caller starts with an empty test environment, forwarding just the optional procfs override. It captures output using `rust2/crates/winux-core/src/lib.rs:526-566,569-606`. No replacement APIs or registry stubs are needed.

```bash
set -eu
src="$PWD/rust2/crates/winux-cmds/src"
out=$(mktemp -d)
echo "Scratch directory $out"
cargo build --manifest-path rust2/Cargo.toml --locked --offline \
  -p winux-core -p winux-regex --target-dir "$out/core"
libs="$out/core/debug"
common="argopt fs_win fsutil gnuhelp date winproc"
for a in kill killall lsof pgrep pkill ps renice top uptime vmstat w; do
  case "$a" in
    kill|top) deps="" ;;
    killall) deps="argopt bre" ;;
    pgrep|pkill) deps="argopt bre fs_win fsutil procps_select" ;;
    ps|lsof)
      deps="$common"
      if [ -f "$src/priority.rs" ]; then deps="$deps priority"
      else deps="$deps childproc nice"; fi
      if [ "$a" = lsof ]; then deps="$deps ps"; fi ;;
    renice)
      deps="argopt gnuhelp"
      if [ -f "$src/priority.rs" ]; then deps="$deps priority"; fi ;;
    uptime) deps="argopt messages" ;;
    vmstat) deps="$common" ;;
    w) deps="argopt" ;;
  esac
  d="$out/$a"
  mkdir "$d"
  echo "Building $a"
  echo '#![allow(dead_code, unused_imports)]' > "$d/probe.rs"
  for m in $deps "$a"; do
    ln -s "$src/$m.rs" "$d/"
    if [ -d "$src/$m" ]; then ln -s "$src/$m" "$d/"; fi
    echo "pub mod $m;" >> "$d/probe.rs"
  done
  cat >> "$d/probe.rs" <<RS
fn main() {
    use winux_core::test_support::{MemIo, ScratchCtx};
    let mut sc = ScratchCtx::new("$a");
    if let Ok(root) = std::env::var("WINUX_VMSTAT_PROCFS") {
        sc.env.set("WINUX_VMSTAT_PROCFS", &root);
    }
    let mut io = MemIo::new("");
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let status = ${a}::${a}_cmd(&args, &mut io.split(), &sc.ctx()).unwrap();
    print!("{}", io.out());
    eprint!("{}", io.err());
    drop(sc);
    std::process::exit(status as i32);
}
RS
  opts=(--edition=2021 --extern "winux_regex=$libs/libwinux_regex.rlib"
        --extern "winux_core=$libs/libwinux_core.rlib" "$d/probe.rs")
  rustc "${opts[@]}" -o "$d/run" 2>"$d/build.log" || head -n 7 "$d/build.log"
  if rustc "${opts[@]}" --test -o "$d/test" 2>"$d/test-build.log"; then
    "$d/test" "$a::" --test-threads=1
  else
    head -n 7 "$d/test-build.log"
  fi
done
```

To reproduce the extended sets, append `winsys` to `deps` for `ps`, `lsof` and `vmstat` before emitting the modules. For the narrower `lsof` control keep `argopt fs_win fsutil gnuhelp date lsof`, link the `ps/` directory and declare `pub mod ps { pub(crate) mod model; }` instead of importing the whole applet. To exercise the data-source switch, run `"$out/vmstat/run"` with the override unset and then `WINUX_VMSTAT_PROCFS=/proc "$out/vmstat/run"`.
