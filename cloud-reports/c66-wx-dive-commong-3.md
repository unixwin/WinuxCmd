# WinuxCmd on Linux · common group 3

**All 17 Rust implementations linked in isolation. All 17 C++ registrations failed at the same Windows header.** A shared path change restored literal Linux filename handling in ten applets. The most consequential case was `od /dev/null`. With a local file named `NUL`, the original code silently dumped that file instead of reading the null device.

Tested in the WinuxCmd checkout on `codex/c66-wx-dive-commong-3`. The baseline was `origin/main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`. Commit `2292644c` adds the reproductions. Commit `f8b8a5d8` implements the prototype. All line references use the baseline unless marked **after**. Results below come from isolated runs on this machine. There was no product, full command crate, CMake, FFI or dispatcher build.

| Check | Baseline | After |
|---|---:|---:|
| Rust command executables linked | 17/17 | 17/17 |
| Rust test executables linked | 17/17 | 17/17 |
| Existing applet tests passed | 238/238 | 238/238 |
| C++ registration objects compiled | 0/17 | 0/17 |
| Applets that accessed the literal `NUL.txt` in the targeted probe | 0/10 | 10/10 |
| Applets that accessed the literal `a:b` in the same probe | 0/10 | 10/10 |

## What was built

The environment was Debian 13.7, Linux `6.18.64` on x86-64, `rustc 1.101.0 (4fe83d837 2026-12-22)` for `x86_64-unknown-linux-gnu`, Cargo `1.101.0 (6b5fa4792 2026-12-16)` and G++ `14.2.0-19`. The default test locale was `LC_ALL=C` unless a probe set a different value. **UNCALIBRATED — GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu)** was the system shell. No Bash builtin served as a reference program. The differential runs below used external executables.

`CMakeLists.txt:52–58,80,611–618` identifies the Rust replacements and removes their C++ registrations when Rust is disabled. Each registration imports `rust2_bridge`. The Rust implementations live in `rust2/crates/winux-cmds/src/`, the base directory for bare `.rs` references below. `core/` in Rust citations means `rust2/crates/winux-core/src/`.

Each probe links one applet and its actual source dependencies into a small Rust executable, then compiles a separate `rustc --test` executable from the same modules. The caller injects process arguments, current directory, `ProcessEnv`, locked streams and the default non-terminal host via `Ctx::new` and `run_contained` (`core/lib.rs:54–71,216–244,338–343,505–522`). The harness adds no Win32 substitutes. Existing non-Windows stubs in the selected sources stay active. The run filter was `<applet>::`, including `less/tests.rs`. The tests exercise simulated terminals where supplied by the applet. No live TTY was driven.

### First errors and test counts

For **each** registration, in both rounds, G++ returned 1 with this first diagnostic, shortened only by removing the checkout prefix.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
```

Each row gives the `src/commands/` source lines for the PCH include and bridge call, followed by the Rust `lib.rs` registry line. “OK” means both the native executable and the test executable linked with no first error. The C++ error column applies to both rounds. The registry column gives the line number in `lib.rs`. Pass counts include only the named applet. The new `mkdir` test is separated from the existing tests.

| Applet | C++ include → call | Bridge route | Registry | First C++ error | Rust before → after | Existing passes before → after |
|---|---|---|---:|---|---|---:|
| less | `less.cpp:10 → 96` | pager | 387 | `winsock2.h` | OK → OK | 66 → 66 |
| locale | `locale.cpp:10 → 48` | buffer | 388 | `winsock2.h` | OK → OK | 5 → 5 |
| locate | `locate.cpp:11 → 97–98` | stream | 344 | `winsock2.h` | OK → OK¹ | 7 → 7 |
| look | `look.cpp:12 → 50` | buffer | 345 | `winsock2.h` | OK → OK | 11 → 11 |
| mkdir | `mkdir.cpp:10 → 62` | buffer | 219 | `winsock2.h` | OK → OK | 4 → 4 (+1 new) |
| more | `more.cpp:10 → 66` | pager | 386 | `winsock2.h` | OK → OK | 11 → 11 |
| mpicalc | `mpicalc.cpp:8 → 37–41` | buffer or stream | 369 | `winsock2.h` | OK → OK | 1 → 1 |
| namei | `namei.cpp:12 → 42` | buffer | 358 | `winsock2.h` | OK → OK | 4 → 4 |
| nl | `nl.cpp:10 → 62–69` | stream or buffer | 370 | `winsock2.h` | OK → OK | 10 → 10 |
| numfmt | `numfmt.cpp:11 → 198–199` | stream | 278 | `winsock2.h` | OK → OK | 19 → 19 |
| od | `od.cpp:11 → 117` | stream | 284 | `winsock2.h` | OK → OK | 18 → 18 |
| pathchk | `pathchk.cpp:6 → 42` | buffer | 291 | `winsock2.h` | OK → OK | 10 → 10 |
| pidof | `pidof.cpp:7 → 31` | buffer | 394 | `winsock2.h` | OK → OK | 2 → 2 |
| pr | `pr.cpp:10 → 134` | stream | 373 | `winsock2.h` | OK → OK | 23 → 23 |
| printenv | `printenv.cpp:10 → 57` | buffer | 216 | `winsock2.h` | OK → OK | 7 → 7 |
| printf | `printf.cpp:11 → 47` | buffer | 385 | `winsock2.h` | OK → OK | 21 → 21 |
| ptx | `ptx.cpp:6 → 79` | stream | 294 | `winsock2.h` | OK → OK | 19 → 19 |

¹ `locate` uses `find::fnm`. A second build including all of `find` failed in both rounds. See the dependency evidence below.

## Shared barriers and fixes

**Rust registry.** Both the driver and FFI crate depend on `winux-cmds` (`rust2/crates/winuxcmd-driver/Cargo.toml:12–17` and `rust2/crates/winuxcmd-ffi/Cargo.toml:28–30`). `lib.rs:24,43,118,181` declares `childproc`, `find`, `winsys` and `wincon` unconditionally. Even commands without file or terminal I/O inherit those modules in a normal build. Each dependency probe below has its own first error. The order in a product build remains untested.

| Isolated dependency probe | First error on both revisions | Shared fix |
|---|---|---|
| `childproc.rs` as a library with `winux_core` | `` error[E0433]: cannot find `windows` in `os` `` at `childproc.rs:43:14` | Split Windows `CommandExt` and `raw_arg` (`745–746`) from Unix argv-based spawning. Exclude the spawner and its callers from a portable registry until ready. |
| `wincon.rs` as a test executable | ``error: linking with `cc` failed: exit status: 1``, then `rust-lld: error: unable to find library -lkernel32` | Gate the unconditional `#[link(name = "kernel32")]` and console API at `wincon.rs:60–78` along with Windows callers. Supply Unix terminal facts through the host. |
| `locate` with all of `find.rs` | `E0433` at `childproc.rs:43:14` via `find/exec.rs:23` | Expose `find/fnm.rs:105` separately from the walker. The full module list at `find.rs:40–47` also brings in `OsStringExt::from_wide` at `find/entry.rs:253`, `kernel32` and `advapi32` at `find/winfs.rs:125–149,175–196`, and `winsys` via `find/parse.rs:1382`. The same run reported `E0308` at `winsys.rs:538–539`, where the non-Windows fallback returns `Result` for an `Option<u32>` signature. |

A Linux registry should select modules **and** matching entries together (`lib.rs:410–437`). Filtering at dispatch time alone leaves imports and native link directives in the crate. A direct Rust host can reuse the driver's `isatty`, window-size query and injected I/O (`rust2/crates/winuxcmd-driver/src/main.rs:154–164,215–239,347–377`).

**C++ host.** Every row above needs this work if retaining the registrations. `src/pch/pch.h:18–32` includes `winsock2.h`, `windows.h`, `fileapi.h`, `handleapi.h` and `io.h` unconditionally. `CMakeLists.txt:750–766,803–820` defaults to Windows MSVC targets, imports `winuxcmd_ffi.lib` and names Windows system libraries including `advapi32`, `kernel32` and `ws2_32`. Select native target, archive and libraries per platform. Split the PCH and supply a POSIX implementation of `src/bridge/rust2_bridge.cppm`. Removing the first include alone cannot supply the following services.

- **Buffer** uses `run_command` at `1135–1151`. The shared bridge snapshots `GetEnvironmentStringsW` and `GetCurrentDirectoryW` at `52–74` and reads `HANDLE`, `GetStdHandle`, `GetConsoleMode` and `GetFileType` at `286–322`. A Unix host needs native env, cwd, file descriptors and terminal metadata.
- **Stream** uses `run_command_with_stdin_streaming` at `1240–1244` and `stdin_feed_read_impl` at `663–684`. It also needs a Unix read callback with EOF and error handling in place of the CRT binary mode and `ReadFile` path (`src/utils/file_io.cppm:368,475–495`).
- **Pager** uses `run_command_pager` at `1266–1277`. It saves console modes, opens `CONIN$` with `CreateFileW` and decodes `ReadConsoleInputW` records at `753–795,849–865`. A shared Unix adapter needs raw terminal mode with restoration, a controlling TTY when stdin is the document, and key/resize events encoded for `pager_key.rs:9–33`. TTY detection alone cannot deliver these events.

## Prototype and measured effects

**Resolver.** On main, `fsutil.rs:234–273` normalizes UTF-8 operands through `core/path.rs:759–788`. Even with no shell root, `/dev/null` becomes `NUL` (`core/path.rs:189–205`), drive spellings are converted (`271–338`) and literal colons become U+F03A (`357–383`). A DOS device stem plus extension triggers a `\\?\` prefix via `core/path.rs:251–263` and `fsutil.rs:278–287,348–356`. On Linux these transformations change which file is accessed. The failing regression printed a path beginning `\\?\/tmp/` for `NUL.txt`.

**After the fix**, `fsutil.rs:226–230,240–252` keeps the empty operand empty and uses `ctx.cwd.join(p)` on Linux without an explicit shell tree. Absolute operands remain absolute. Configured roots detected by `core/path.rs:393–407` keep the existing dialect. `mkdir.rs:116–127,244–252` uses that same predicate before its earlier canonicalization and drive walk. This avoids creating one spelling and opening another. The prototype leaves `core/path.rs`, Windows APIs, messages and catalog keys unchanged. It applies to other `fsutil::resolve` callers outside this sample too. Their behavior was not tested.

For the following runs, each fresh scratch directory had no shell root. For each name, first run `mkdir NAME` and inspect the actual child. Remove test directories, then create a regular file named `NAME` containing `alpha\n` and a text `files.db` containing `NAME\n`. Run the shown commands with empty stdin and captured streams. The ordinary control name `ordinary` worked in all ten commands on both revisions. Results below apply independently to **both** `NUL.txt` and `a:b`. Status alone would miss failures in `more` and `mkdir`.

| Invocation | Baseline observation | After observation |
|---|---|---|
| `less NAME` | 1, no such file | 0, `alpha` |
| `locate -d files.db -e NAME` | 1, empty output | 0, literal name |
| `look al NAME` | 1, no such file | 0, `alpha` |
| `mkdir NAME` | `NUL.txt` returned 1. `a:b` returned 0 but created `a\u{F03A}b` | 0, actual directory under each literal name |
| `more NAME` | 0, empty stdout, “cannot open” on stderr | 0, banner and `alpha`, empty stderr |
| `namei -o NAME` | 1, missing path component | 0, terminal file component found |
| `nl NAME` | 1, no such file | 0, line 1 with `alpha` |
| `od -An -tx1 NAME` | 1, no such file | 0, `61 6c 70 68 61 0a` |
| `pr -t NAME` | 1, no such file | 0, `alpha` |
| `ptx NAME` | 1, no such file | 0, index entry for `alpha` |

## Applet dossiers

The **registry** and **C++ host** barriers apply to every row in the build matrix. The entries below identify the narrowest additional fix, including cases where the isolated Rust body already works. Runtime observations without a before/after split held on both revisions.

### less

`less.rs:3101–3102,3253–3293` selects captured output from host facts and calls `read_file_content`. File reads at `1735–1741,1750–1781` use the **resolver**. The Unix special case for `/dev/null` covers only that one spelling. The prototype restores both tested literal names. Wildcard expansion remains separate (`less.rs:3145–3155`, `glob.rs:210–222` calls the Windows normalizer and `fs_win::api_path`). Extend the native path policy there. Interactive reads at `less.rs:2212,2238,2357` require the shared **pager** adapter.

### locale

The `kernel32` import and `EnumSystemLocalesEx` callback are Windows-only (`locale.rs:436–481`). The non-Windows `win_nls` at `493–501` supplies fixed lists to `793–805`. `-a` printed `C`, `C.utf8`, `POSIX` and `-m` printed `ANSI_X3.4-1968`, `UTF-8`. These outputs do not query installed locale data. `503–535` resolves category names from the environment and synthesizes values. Use a host locale provider shared with `winux_core::locale` for enumeration and locale data. No direct Linux link failure here.

### locate

`locate.rs:22–26` needs `winux_regex` and the byte matcher `find::fnm::fnmatch`. Keep **fnm** independent of the Windows walker as demonstrated by the two builds. `locate.rs:431–461` already uses a colon-separated database list on Linux. `492–494,599–604` use the **resolver** for database reads and existence filtering. Before the fix, `-e` silently discarded a real match. `212–232,490–494` select `LOCALAPPDATA/WinuxCmd/locate.db` or relative `locate.db` and parse lines of text. A native system index would need a separate backend shared with `updatedb`. The file probes use the current text format.

### look

The directory check and dictionary read (`look.rs:191–198,282–298`) use `fsutil::resolve` and `read_operand_all`. The latter reaches the **resolver** through `fsutil.rs:152–170`. The explicit dictionary probes now work. With one operand, `look.rs:41–44,235–254` tries `WORDLIST` via a direct process-relative open and falls back to `/usr/share/dict/words`. That path was absent here and `look al` returned 1. Supply a dictionary and use the injected cwd for the preliminary check too.

### mkdir

The **resolver** sees an already converted name. `mkdir.rs:94–102,116–123` calls `canon.rs:39–40` and `core/path.rs:800–812` first. The `-p` walk at `mkdir.rs:234–264,296–305` can bypass `resolve` altogether. The shared policy covers both paths after the change. Permissions are still a separate barrier. `mkdir.rs:161–171,351–358` discards the mode application result. `modemap.rs:337–351,394–401,471–478` substitutes a fixed non-Windows mask, a read-only bit and a DACL write. `fs_win.rs:2012–2017` stubs the ACL operations. With process umask `022`, `mkdir -m 700 private` returned 0 and created mode `0755`. Add Unix creation and permission handling in **modemap**, respecting inherited umask and explicit modes.

### more

The non-TTY route at `more.rs:496–508` calls `copy_file_to_stdout`. Its metadata/open errors at `121–147` write stderr and return to a caller that still exits 0. The **resolver** restores output in both probes. Interactive file reads also resolve operands (`199–202,215–221`). `264–292` consumes `pager_key::read_event`, so live paging needs the same **pager** service as `less`.

### mpicalc

No Windows library is needed by the calculator. `mpicalc.rs:5–10,51,510,663–699` uses its Rust `BigInt`, `argopt` and injected streams. `0A 05 + p\n` yielded `0F\n` with status 0. The command reads until EOF at `684–687` before processing tokens. `mpicalc.cpp:37–41` takes the **buffer** route for metadata and positional usage, the **stream** route for calculations. A portable **registry** and stdin host suffice for this batch behavior. Incremental interaction would additionally need a different read loop.

### namei

`namei.rs:210–260` guards `OsStrExt`, `GetFileAttributesW`, `CreateFileW`, `DeviceIoControl` and `GetFinalPathNameByHandleW`. `347–384` uses Unix-capable `symlink_metadata` and `read_link` but hardcodes both owner and group to `root`. `namei -o ordinary` showed `root root` on a file whose measured UID and GID were both 1000. The **resolver** fixed entry lookup at `393–400`. The drive/UNC and backslash parser (`87–123`) and executable-extension mode heuristic (`176–207`) remain. Use Unix path components, `MetadataExt` and account lookup in the metadata backend.

### nl

`nl.rs:6–9,716,746–747,762–794` reads injected stdin or opens file operands through `fsutil::open_read_operand`. Its regex engine is `winux_regex`. The Winux FIFO marker probe returns false on Linux (`fs_win.rs:2161–2169`) and `fsutil.rs:152–162` falls through to `File::open`. The **resolver** restored the numbered file output. With a local `NUL` containing `alpha\n`, `nl /dev/null` changed from a numbered `alpha` line to empty stdout, status 0 both times. `nl.cpp:62–69` needs the **stream** route when stdin is an operand.

### numfmt

`numfmt.rs:721–736,1018–1031` handles argv or injected stdin directly. `--to=iec 2048` produced `2.0K` with status 0. The **registry** and **stream** host are the build barriers. For locale fidelity, `705–719,930` guesses grouping from environment strings and `418–440` inserts commas in groups of three. With `--grouping --from=auto 1234567.0`, setting only `LC_ALL=de_DE.UTF-8` yielded `1,234,567.0` while `LC_ALL=C` yielded `1234567.0`. These are injected names, with no assumption that the locales are installed. Share locale data with **locale**. The raw integer shortcut at `1307–1323` bypasses grouping for plain `1234567` in that probe.

### od

`od.rs:1444–1453` uses `fsutil::open_read_operand` and a follow-up metadata probe. Without a local `NUL`, `od /dev/null` changed from status 1 and “No such file or directory” to 0 and `0000000\n`. With a local `NUL` containing `alpha\n` the baseline returned 0 and ended its dump at `0000006`. The **resolver** now produces the empty dump in either directory. Two separate limits remain. `od.rs:1309–1313` converts argv lossily and `fsutil.rs:153–155` still intercepts synthesized devices (`core/path.rs:222–229`) before resolution. Keep Unix path bytes and use native device reads on Linux.

### pathchk

`pathchk.rs:170–204` collapses both slash styles and goes directly to `fs_win::api_path`. That non-Windows path still calls `normalize_operand` (`fs_win.rs:2024–2037`). `core/path.rs:941–963` stubs DOS probing. Even after successful metadata lookup, `pathchk.rs:395–402` applies `windows_path_error` (`122–155`), which rejects DOS stems and special characters. With the real `NUL.txt` present the default command returned 1 and `invalid Windows filename` on both revisions. `-p NUL.txt` returned 0. Give the default and `-P` paths a Unix filesystem policy and native path resolution. Retain the independent portable checks. The existing `windows_subject_rules` test (`523–532`) explicitly expects Windows behavior.

### pidof

`pidof.rs:39–104` gates the `kernel32` Toolhelp snapshot, `ProcessEntry32W` and `Process32FirstW` and `Process32NextW`. The active path at `106–125` reads `/proc/<pid>/comm` and skips self. It requires readable procfs. `24–37` strips `.exe`, treats backslash as a separator and matches case-insensitively. `pidof PYTHON3.exe` returned the PID of the invoking `python3` process on both runs, verified against its own PID and `/proc/self/comm`. `pidof.rs:146–148` accepts `-x` without changing the matcher. Keep the procfs enumerator and separate Unix matching from the Windows naming policy. No Toolhelp link is required in isolation.

### pr

`pr.rs:2564–2572,2666–2671` opens files after **resolver** translation. `-t` isolated that change from header formatting. The header uses `date::effective_zone` (`pr.rs:1493–1509`). `date.rs:647–657,738–779` guards `kernel32!GetTimeZoneInformation` and uses UTC when `TZ` is absent on Linux. With the file mtime set to Unix epoch, `pr -D '%Z %z %H' epoch` showed `UTC +0000 00` with no `TZ` and `EST -0500 19` under `TZ=EST5`. Add a Unix local-zone implementation to **date** for host-local headers.

### printenv

`printenv.rs:54–60,95–119` reads `ctx.env`, with exact-case `ProcessEnv` lookup (`core/lib.rs:505–522`). The Win32 dependency lies in the **buffer** host's environment snapshot. `printenv -0 T` with `T=alpha` wrote `alpha` followed by NUL. A value with bytes `78 ff` yielded `78 ef bf bd 0a`. On Unix, preserve raw `OsStr` bytes when emitting names and values. Exact non-UTF-8 lookup would also require byte keys in `EnvSource::get` (`core/lib.rs:206–211`).

### printf

`printf.rs:11,671,2042,2288` uses `ls` quoting and `fsutil::reason`, without opening filesystem operands. `ls.rs:2542,2718` provides the helpers. Its `OsStrExt`, `kernel32` and console calls (`1401–1406,1441–1443,1841–1852`) are behind `cfg(windows)` with an alternate module at `1905`. A portable **registry** can avoid `wincon` entirely for this applet. Moving the quoting helpers to a shared text module would reduce dependencies. `printf %s alpha` wrote `alpha`. Argument bytes `78 ff` became `78 ef bf bd` at `printf.rs:2220–2224`. Use a byte-preserving argv path for Unix `%s`.

### ptx

`ptx.rs:336–364,521–538` uses injected stdin for `-` and the **resolver** plus `std::fs::read` otherwise. The break, ignore and only lists use the same reader at `552–567`. `read_input_string` drops errors via `.ok()`, so a missing list can silently change output. With `a:b` and `epoch` both containing `alpha\n`, `ptx -i a:b epoch` returned 0 and indexed `alpha` before the fix. It returned 0 with no output after the ignore file became reachable. The **stream** host covers stdin.

## Verification beyond the applet filters

**New regressions.** Running `mkdir/suite linux_ --test-threads=1` on the test-only commit gave 1 pass and 3 failures. `linux_literal_operands` saw a verbatim Windows prefix, `linux_null_device_is_absolute` got `NUL` and `linux_literal_directory_names` could not find the requested child. The explicit shell namespace control passed. The new directory test also covers `mkdir -p tree/x:y` and `mkdir -p d:/sub`. All 4 passed after the fix (`fsutil.rs:766–796` and `mkdir.rs:474–485` **after**). The post-fix applet filter count is 239 including that one new `mkdir` test. The three new shared tests are counted separately.

**Other shared tests.** Running `look/suite fsutil:: --test-threads=1` gave 4 passed and 3 failed before, 7 passed and the same 3 failed after. Both suite exits were 101. The failing assertions pass synthetic drive or shell paths directly to the guard logic. They bypass the changed resolver. Linux `Path::components` does not parse those as Windows prefixes (`fsutil.rs:601–643,657–676`). No guard or expectation was weakened.

| Failing test | First failed example | Baseline → after line in `fsutil.rs` |
|---|---|---|
| `native_floor_predicate` | native drive root `C:\\` | 865 → 907 |
| `preserve_root_operand_raw_and_native_roots` | `/e` with supplied drive root | 800 → 842 |
| `preserve_root_operand_shell_namespace` | `.` with supplied `T:\sandbox\root` | 907 → 949 |

**Differential corpus.** I ran a scratch copy of `tests/differential/runner.sh` with the selected applets' existing `corpus/<name>/*.case` files, `normalize.sed`, allowlist and whitelists. Each `<name>.exe` was a symlink to that applet's isolated Linux executable. The runner used `GNU_BIN=/usr/bin` and `ORACLE_LOCALE=C`, with the full-product baseline comparison disabled. The reference binaries were GNU coreutils 9.7 and util-linux 2.41.5. **UNCALIBRATED — GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu)** launched the commands via `exec` (`runner.sh:354–382`). In particular, `printf` resolved to `/usr/bin/printf`.

| Runner result | Before | After |
|---|---:|---:|
| Cases selected | 55 | 55 |
| PASS | 45 | 46 |
| KNOWN_DIFF | 3 | 3 |
| SKIP | 6 | 6 |
| EXIT_DIFF | 1 | 0 |
| Runner status | 1 | 0 |

The only case whose classification changed was `corpus/od/02-dev-null.case`, from EXIT_DIFF to PASS. The known differences were `namei/01-basic`, `namei/02-no-exist` and `od/01-invalid-utf8-operand` (`tests/differential/whitelist.txt:30,32,49`). The runner lacked reference executables for `locate` and `look`. I also replayed their inputs directly on both revisions. In filename order, `locate` returned 1 with the missing database diagnostic, then 0 with the zero limit. `look` returned 0 with `apple` and `apply`, 0 with `Apple` and `Apply`, 1 with no match, then 1 for the missing dictionary. These remain skips in the comparison.

**Scope.** The C++ unit target depends on product links (`tests/CMakeLists.txt:152–166`). The three-way gate expects a Windows driver, C++ product and WSL (`rust2/gate/run-gate.sh:1–7`). Neither ran. For a Windows compilation check only, I built the two support libraries for `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` and ran `rustc --emit=metadata --target <triple>` on the isolated `mkdir` caller, including `fsutil`, after the fix. Both exited 0. No Windows binary was linked or executed.

## Reproducing the isolation

Run this Python 3 block from the repository root at each revision with Cargo and rustc on PATH. The checkout parent must be writable. It prints a fresh output directory, then each applet with its C++ compile, Rust link and Rust test-link exit statuses. Inspect `cpp`, `build`, `compile-tests` and `results` under each applet. `probe` accepts the applet's arguments directly. This block was rerun on the prototype.

<details>
<summary>Isolated Linux build and unit test driver</summary>

```python
import os, subprocess as sp, tempfile
from pathlib import Path

repo = Path.cwd()
src = repo / "rust2/crates/winux-cmds/src"
out = Path(tempfile.mkdtemp(dir=repo.parent, prefix="wx-isolated-"))
print(out, flush=True)
sp.run(["cargo", "build", "--offline", "--locked", "--manifest-path",
        "rust2/Cargo.toml", "-p", "winux-core", "-p", "winux-regex",
        "--target-dir", out / "lib"], check=True)
lib = out / "lib/debug"
deps = {
    "less": "argopt pager_key col_unicode glob fsutil",
    "locale": "argopt gnuhelp", "locate": "argopt find/fnm fsutil",
    "look": "argopt fsutil", "mkdir": "argopt canon fsutil modemap messages",
    "more": "argopt pager_key fsutil gnuhelp", "mpicalc": "argopt",
    "namei": "argopt fsutil", "nl": "argopt fsutil gnuhelp",
    "numfmt": "argopt", "od": "argopt fsutil gnuhelp",
    "pathchk": "argopt fsutil gnuhelp", "pidof": "argopt",
    "pr": "argopt date fsutil gnuhelp", "printenv": "argopt gnuhelp",
    "printf": "fsutil gnuhelp ls glob modemap", "ptx": "argopt fsutil gnuhelp",
}
for a, support in deps.items():
    d = out / a
    d.mkdir()
    def run(log, args):
        with (d / log).open("w") as f:
            return sp.run(args, cwd=d, stdout=f, stderr=sp.STDOUT, timeout=100,
                          env=dict(os.environ, LC_ALL="C", TMPDIR=str(d))).returncode

    cpp = run("cpp", ["g++", "-std=c++23", "-fmodules-ts", "-I" + str(repo / "src"),
                      "-c", repo / f"src/commands/{a}.cpp", "-o", "registration.o"])
    mods = support.split() + [a]
    if "fsutil" in mods:
        mods.append("fs_win")
    code = ""
    for m in mods:
        if m == "find/fnm":
            code += "pub mod find { pub mod fnm; }\n"
            (d / "find").symlink_to(src / "find")
        else:
            code += f"pub mod {m};\n"
            (d / f"{m}.rs").symlink_to(src / f"{m}.rs")
    for p in {"less": ["less"], "pr": ["pr-help.txt"]}.get(a, []):
        (d / p).symlink_to(src / p)
    code += """#[cfg(not(test))]
fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let ctx = winux_core::Ctx::new(std::env::current_dir().unwrap(), &winux_core::ProcessEnv);
    let status = winux_core::run_contained(APP::APP_cmd, &args, &mut winux_core::Io::new(
        &mut std::io::stdin().lock(), &mut std::io::stdout().lock(), &mut std::io::stderr().lock()), &ctx).status();
    std::process::exit(status as i32);
}
""".replace("APP", a)
    (d / "main.rs").write_text(code)
    cmd = ["rustc", "--edition=2021", "main.rs", "--extern",
           f"winux_core={lib}/libwinux_core.rlib", "--extern",
           f"winux_regex={lib}/libwinux_regex.rlib"]
    build = run("build", cmd + ["-o", "probe"])
    test = run("compile-tests", cmd + ["--test", "-o", "suite"])
    print(a, cpp, build, test, flush=True)
    if not test:
        run("results", ["./suite", a + "::", "--test-threads=1"])
        print((d / "results").read_text().strip().splitlines()[-1], flush=True)
```

</details>

For the additional `locate` build, replace the inline `find` module with `pub mod find;`, symlink `find.rs` beside the existing `find/` and include `date modemap childproc touch winsys messages glob gnuhelp` as additional modules. For the two standalone probes run `rustc --edition=2021 --crate-type=lib --extern winux_core=LIB/libwinux_core.rlib SRC/childproc.rs` and `rustc --edition=2021 --test SRC/wincon.rs` in scratch, substituting the generated `lib/debug` directory and the command source directory for `LIB` and `SRC`.

To replay the differential subset, copy the runner, `whitelist*.txt`, `oracle-host-allowlist.txt` and `normalize.sed` to a scratch directory `D`. Copy just the existing corpus directories for the selected commands to `D/corpus`, preserving their names. Set `OUT` to the absolute output directory printed above and `D` to an absolute path.

```sh
mkdir -p "$D/bin"
for exe in "$OUT"/*/probe; do
    name=$(basename "$(dirname "$exe")")
    ln -s "$exe" "$D/bin/$name.exe"
done
WINUXCMD_BIN="$D/bin" GNU_BIN=/usr/bin ORACLE_LOCALE=C \
    bash "$D/runner.sh" --corpus "$D/corpus" --baseline "" \
    --report "$D/report.md" --results "$D/results.tsv"
```
