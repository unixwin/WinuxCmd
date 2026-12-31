# Linux isolation of grep, logger, man, stty, tic and which

**All six Rust applets linked in isolation on Linux.** For `man`, the
harness supplied the registry names without compiling the other applets.
Adding the library's shared `wincon` module exposed an unconditional link to
`kernel32`. Guarding that import let all six link and run their 75 existing
applet tests. A second change fixed the tested Linux path lookups for five applets.
The C++ entry points still stop at `winsock2.h`. No full product build was
attempted.

The baseline was `origin/main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`.
I reran the probes after the console change at `6b8805d1` and with both changes
at `558e4dfd` on `codex/c75-wx-dive-host`. Source lines refer to the latter
unless marked **base**. Short Rust paths start in
[`rust2/crates/winux-cmds/src/`](../rust2/crates/winux-cmds/src/).
`core/` below means [`rust2/crates/winux-core/src/`](../rust2/crates/winux-core/src/).

## First errors and existing applet tests

Each row was built separately as a Rust executable and a Rust test binary,
then built again with just `pub mod wincon` added. The minimal column shows
the first error or a successful link. Test counts are passing tests, with
zero failures or ignored tests in each runnable applet selection.

| Applet and Rust registration | Minimal Rust build, both revisions | Minimal tests, base → both fixes | With wincon, base → both fixes | C++ include site under `src/commands/` |
|---|---|---:|---|---|
| grep · `lib.rs:322` | linked | 23 → 23 | `-lkernel32` → 23 passed | `grep.cpp:11` |
| logger · `lib.rs:347` | linked | 16 → 16 | `-lkernel32` → 16 passed | `logger.cpp:8` |
| man · `lib.rs:341` | E0425 without registry, linked with fixture | 15 → 15 | `-lkernel32` → 15 passed with fixture | `man.cpp:9` |
| stty · `lib.rs:342` | linked | 18 → 18 | `-lkernel32` → 18 passed | `stty.cpp:10` |
| tic · `lib.rs:399` | linked via `toe.rs` | 1 → 1 | `-lkernel32` → 1 passed | `tic.cpp:5` |
| which · `lib.rs:356` | linked | 2 → 2 | `-lkernel32` → 2 passed | `which.cpp:8` |

**The shared link failure.** `lib.rs:181` includes `wincon` on every target.
On **base**, `wincon.rs:60-78` attached `#[link(name = "kernel32")]` to the
console extern block even when no Windows function was called. Every such
binary and test binary failed with the same first error as
`rustc --test` on `wincon.rs` alone.

```text
error: linking with `cc` failed: exit status: 1
  = note: rust-lld: error: unable to find library -lkernel32
```

The prototype guards the extern block with `#[cfg(windows)]`
([`wincon.rs:60-79`](../rust2/crates/winux-cmds/src/wincon.rs#L60)), keeping
the types and layout test available. The Windows callers are already gated
(`stty.rs:171-187`, `ls.rs:1401-1402,1841-1852`, `who.rs:164-165,223`).
The guard alone let all 75 applet tests and the separate layout test pass.
This checks the effect of including `wincon` in each isolated root. Other
registry modules were outside the probe.

**The C++ host.** All six translation units returned 1 at every stage with
the same first diagnostic from the include sites above.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
```

The header also unconditionally includes `windows.h`, `fileapi.h`,
`handleapi.h` and `io.h` (`src/pch/pch.h:18-32`). Beyond that first error,
[`src/bridge/rust2_bridge.cppm`](../src/bridge/rust2_bridge.cppm) snapshots
`GetEnvironmentStringsW` and `GetCurrentDirectoryW` (52-74), probes `HANDLE`s
with `GetStdHandle`, `GetConsoleMode`, `GetConsoleScreenBufferInfo` and
`GetFileType` (286-315), and calls `winuxcmd_run_v4` (559-575). Its stdin
callback handles Win32 errors (666-684). `CMakeLists.txt:80,611-619` drops
these registrations when Rust is off. Lines 760-766 and 803-819 select
MSVC targets, `winuxcmd_ffi.lib` and Windows libraries including `advapi32`,
`kernel32` and `ws2_32`. These are source dependencies beyond the failed
include. The C++ probes never reached the linker.

**Shared host work for all six.** A Linux host can call the Rust commands
with `Io`, `Ctx` and `HostServices` instead of going through this bridge.
The driver already has Unix `isatty` and Linux `TIOCGWINSZ` implementations
(`rust2/crates/winuxcmd-driver/src/main.rs:45-56,154-164,215-239,349-369`).
Retaining the C++ entry points would require platform-specific headers,
bridge implementations and native link settings too.

## What changed at runtime

On **base**, `fsutil.rs:234-273` sent ordinary Linux operands through
`core/path.rs:759-789`. Its pseudo-device table maps `/dev/null` to `NUL`
(`core/path.rs:189-196`). A different rule sends `NUL.txt` through the
Windows `\\?\` prefix because its stem is a DOS device
(`core/path.rs:251-263`, **base** `fsutil.rs:278-286,348-355`).
The added regression test first failed with `left: "NUL"` and
`right: "/dev/null"`.

[`fsutil::resolve` at 234-249](../rust2/crates/winux-cmds/src/fsutil.rs#L234)
now keeps the empty-operand check, then uses `core/lib.rs:426-434`
(`abs_path`) for Linux relative paths and for absolute paths when no shell
root is configured. Relative names use the injected cwd. Absolute operands
with a configured root still use the existing mapping
(`core/path.rs:393-408`). The change affects callers outside this group too.
This probe covered the standalone, unconfigured case. It leaves the
separate device synthesis and FIFO logic in `fsutil.rs:152-161` intact.

The fixture contained an executable `NUL.txt` holding `hit\n`. Its directory
was the entire `PATH`, with `LC_ALL=C`. The console-only run reproduced the
baseline outcomes. Numbers below are process exit statuses.

| Invocation | Base | Both fixes |
|---|---|---|
| `grep hit NUL.txt` | 2, missing file | 0, stdout `hit` |
| `grep hit /dev/null` | 2, missing file | 1, no match, empty stderr |
| `logger --no-act -s -t wx -f NUL.txt` | 1, missing file | 0, stderr ended in `wx: hit` |
| Same logger flags with `/dev/null` | 1, missing file | 0, silent |
| `man -C NUL.txt -w cat` and `man -C /dev/null -w cat` | 1, cannot open config | 0, `winuxcmd/man/cat.txt` for each |
| `stty -F NUL.txt size` and `stty -F /dev/null size` | 1, `No such file or directory` | 1, `Inappropriate ioctl for device` for each |
| `which --skip-dot NUL.txt` | 1, no path | 0, absolute path to the fixture |

## Per-applet findings

### grep

**Ordinary matching runs. Perl matching still needs a host implementation.**
`grep/mod.rs:162-166,820-823` runs the applet and asks the host whether
stdout is a terminal. `grep/pattern.rs:19-22` uses `winux-regex`.
`grep -E h.t normal` printed `hit` and returned 0. `grep -P hit normal`
returned 2 with `Perl matching not supported in a --disable-perl-regexp build`
both before and after (`grep/mod.rs:540-563`). The product routes Perl to
the C++ PCRE2 path and other patterns to streaming Rust
(`src/commands/grep.cpp:526-527,2261-2264`). That C++ file also uses
`_get_osfhandle`, `HANDLE`, `GetConsoleMode`, `FILE_NAME_INFO`,
`GetFileInformationByHandleEx` and `GetFileSizeEx` (24-51,1968-1974).

**Fix.** Use the shared `fsutil` change and the host's tty facts for normal
grep. Move the Windows-only carrier and drive rules in `grep/walk.rs:597-629`
behind a platform check. They run before `fsutil`. A file literally named
`a:b` containing `hit\n` still gave `grep hit a:b` status 2, missing file.
The extended-path retry at `grep/walk.rs:637-667` is also Windows-specific.
Perl needs a Linux PCRE2 route at the `uses_perl_with` decision
(`grep/mod.rs:214-224`).

### logger

**Local delivery silently succeeds without writing.** The C++ registration
streams stdin (`src/commands/logger.cpp:54-64`). On Windows,
`logger.rs:989-992,1021-1078` uses wide strings, `kernel32`'s
`OutputDebugStringW` and `advapi32`'s `RegisterEventSourceW`,
`ReportEventW` and `DeregisterEventSource`. The Linux branch at
`logger.rs:1095-1104` returns `true` without performing I/O and fixes the
time offset at zero. `logger --socket-errors=on -t wx local-probe` returned
0 with empty streams in every run. The no-op is visible in source at the
call site and callee (`logger.rs:1497-1513,1095-1099`). The real loopback
UDP/TCP framing test passed (`logger.rs:2543-2594`).

**Fix.** `fsutil` repairs `-f` (`logger.rs:1716-1721`). A Unix local logging
backend must send to a syslog socket and report delivery errors. The
`-u /dev/log` and `--journald` probes with `--no-act` both returned 1 with
Windows-only diagnostics (`logger.rs:1800-1807,1854-1861`). Gate those
refusals by platform and supply a journal backend separately. Local time
and clock quality also need host support. The Windows code calls
`GetTimeZoneInformation` and runs `w32tm.exe` via `GetSystemDirectoryW`.
Linux reports no accuracy (`logger.rs:801-818,840-852,1083-1103`).

### man

**The registry is required at compile time. Page bodies need a host.**
Removing the registry from the otherwise complete isolated root gave
``error[E0425]: cannot find function `lookup` in the crate root`` at
`man.rs:358:12`, then missing `registry` at `man.rs:501,533`.
The fixture keeps the registry names and lookup logic from
`lib.rs:207-420` and replaces dispatch pointers with an unreachable function. It supplies no pages. With it, `man cat` returned
0 with empty stdout, `man -w cat` printed `winuxcmd/man/cat.txt`, and
`man wx-no-page` returned 16 (`man.rs:353-364,391-398,557-579,600-622`).

**Fix.** Reuse `HostServices::page_source` and `PageSource::Host`
(`core/host.rs:75-82`, `core/page.rs:69-79,92-117`) with portable name and
page providers. The product gets text from `CommandRegistry::getManPage`
through `run_man_with_pages` (`src/commands/man.cpp:123-134`,
`src/bridge/rust2_bridge.cppm:1078-1082,1096-1100`). The existing injected
page test passed (`man/tests.rs:185-226`). For standalone packaging, split
name lookup from dispatch so it does not pull in every command. `fsutil`
fixes only the `-C` existence check (`man.rs:480-496`).

### stty

**It links, but the Linux terminal implementation always fails.**
`src/commands/stty.cpp:209` forwards to Rust. `stty.rs:171-200,251-287,358-367`
uses `OsStrExt::encode_wide`, a `*mut c_void` handle (`wincon.rs:25`),
`CreateFileW`, `GetConsoleMode`, `SetConsoleMode` and console window/buffer
APIs. The non-Windows branch substitutes `isize`, returns invalid handles,
checks only metadata for `-F` and returns `None` or `false` for mode and size
operations (`stty.rs:388-446,477-480`). After `fsutil` passes the existence
check, the mode check still returns 1 (`stty.rs:1644-1692`).

**Control and fix.** On a Python `pty.openpty()` slave, `os.isatty` was true,
`termios.tcgetattr` succeeded and `tcgetwinsize` read back the configured
27 rows and 91 columns. Both `stty size` with that stdin and
`stty -F /dev/pts/0 size` returned 1, `Inappropriate ioctl for device`,
before and after. Add a Unix terminal service for the actual injected fd
or opened device, with `tcgetattr`, `tcsetattr`, `TIOCGWINSZ` and
`TIOCSWINSZ`. The existing host geometry query alone cannot set modes.

### tic

**The Rust command unconditionally refuses to compile terminfo.**
`src/commands/tic.cpp:31-38` dispatches to `toe::tic_cmd`
(`toe.rs:95-158`). `tic -V` printed the literal `ncurses 6.6.20251230`
and returned 0. With an existing `myterm.ti`, `tic myterm.ti` returned 1
and `tic: terminfo compilation not supported on Windows`. `tic -c myterm.ti`
also returned 1. The option refusal is at 125-130, and a source operand
reaches 154-158 without any file open or compiler call. The existing test
at 194-208 expects that refusal.

**Fix.** The `wincon` guard resolves the shared link issue. There is no
`fsutil` dependency or missing ncurses link in this module. Add a terminfo
compiler and database backend shared with `toe`, which currently prints
a fixed entry list (`toe.rs:85-92`).

### which

**It searches with Windows rules on Linux.** The C++ registration forwards
to Rust (`src/commands/which.cpp:39-47`). `which.rs:144-176,193-206` translates
drive spellings, reads environment names case-insensitively through
`core/lib.rs:496-501`, splits Linux PATH entries on
colons and prepends the cwd. `which.rs:222-243,291-308,349-378` tries PATHEXT and built-in
suffixes before the bare name and checks only `is_file()`.

With an executable `normal` and mode 0644 `normal.exe`, `which --skip-dot normal`
picked `normal.exe`. It also returned 0 for a mode 0644 file named `notexec`.
With `PATH` set to a separate empty directory, `which cwdonly` found the
executable in the cwd. All outcomes persisted.

**Fix.** `fsutil` fixes the parent and candidate lookup
(`which.rs:286,305-307`). A shared Unix executable search should use exact
environment keys, PATH order including explicit empty entries, literal
names and an execute-access check. Reuse `HostServices::stdio` for
`--tty-only` (`which.rs:438`). Aliases and functions still have explicit
Windows refusals (`which.rs:426-436`).

## Reproduction and limits

The host reported Debian GNU/Linux 13, Linux 6.18.64 x86_64, g++ 14.2.0
(Debian 14.2.0-19), Python 3.12.14, rustc 1.101.0 (4fe83d837),
Cargo 1.101.0 (6b5fa4792) and Rust host `x86_64-unknown-linux-gnu`.
The probes invoked the isolated binaries directly. No comparison used
system Bash (GNU bash 5.2.37(1)-release, x86_64-pc-linux-gnu, **UNCALIBRATED**).

From this branch at the checkout root, the following replays the baseline
and final probes in separate source snapshots. The
[probe script](c75-wx-dive-host.py) prints return codes and writes one log
per compilation and test selection. It continues after expected failures,
so inspect the rows to see the outcome of each probe. I repeated both runs
from clean archives. The script's summaries matched the checkout runs
after removing output paths, test durations and the logger timestamp.

```sh
export PATH="$HOME/.cargo/bin:$PATH"
probe="$PWD/cloud-reports/c75-wx-dive-host.py"
work=$(mktemp -d)
for rev in 5a7517d4 558e4dfd; do
  mkdir "$work/$rev"
  git archive "$rev" rust2 src tests/framework tests/unit | tar -x -C "$work/$rev"
  (cd "$work/$rev" && python3 "$probe" "$work/$rev-run") | tee "$work/$rev.log"
done
```

- Cargo built only `winux-core` and `winux-regex` offline with the lockfile.
  The script uses `rustc --edition=2021` with `winux-core` (plus `winux-regex`
  for grep), the modules at script lines 11-18, and `--test` for each test
  binary. The entry calls `winux_core::run_contained` with process streams,
  `ProcessEnv` and the default `Ctx` host (`core/lib.rs:226-233,338-344`).
  The test filter selects the applet namespace, including grep's byte tests.
  For tic it selects `toe::tests::tic_`. Windows-only tests such as
  `grep/tests.rs:412-415` and `stty/tests.rs:880-882` are excluded by Rust.
  The separate `winux-regex` test target `grep_matrix` passed 2/2 before
  and after using checked-in expectations.
- The extra `a:b`, `cwdonly`, local logger and sized PTY controls above
  used the minimal binaries directly. The PTY control used Python
  `termios.tcsetwinsize(slave, (27, 91))` before invoking the applet.
- For C++, each `g++ -std=c++23 -Isrc -c src/commands/<name>.cpp` probe
  compiled one file. With `-Itests` added, all seven
  `tests/unit/<name>/*.cpp` probes, including both grep files, stopped at
  `tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory`
  via `tests/framework/winuxtest.h:21` before and after. Those tests could
  not run. Their launcher uses `CreateProcessW`
  (`tests/framework/process_win32.cpp:77`). The product differential gate
  requires Windows executables and WSL (`rust2/gate/run-gate.sh:130-131,308`)
  and was outside this isolation run.
- Separate `fsutil::` tests went from **4 passed, 3 failed** to
  **5 passed, 3 failed**. The new Linux regression at `fsutil.rs:763-771`
  passed. The same failures remained in `native_floor_predicate` (882),
  `preserve_root_operand_raw_and_native_roots` (817) and
  `preserve_root_operand_shell_namespace` (924). They supply Windows drive
  and shell-root paths directly to root guards (`fsutil.rs:635-650,664-684,773-777`).
  They bypass the changed resolver. No root protection was changed.
- As a cross-check after both fixes, I built the same two Rust dependencies
  for `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc`, then passed
  each target's rlibs to `rustc --target <triple> --cfg with_wincon --emit=metadata`
  on every isolated root. All six type-checked for each target. I did not
  link or run Windows executables.
