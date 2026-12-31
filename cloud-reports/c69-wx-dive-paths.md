# Linux portability of 19 WinuxCmd path and stream applets

**Every Rust entry linked in isolation on Linux at the tested main revision.** Every C++ registration stopped at `winsock2.h`. Adding just the library's shared console module to each isolated Rust test build exposed a second barrier, `-lkernel32`. A one-line Windows guard cleared all 19 of those links. The remaining porting work is observable in filesystem behavior even when the linker succeeds.

The measurements compare `unixwin/WinuxCmd` main `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` with prototype `69de1abf8194b683c56129db5cb65a2386ec0e45` on `codex/c69-wx-dive-paths`. Source references use **main** unless marked **prototype**. Paths ending in `.rs` are relative to `rust2/crates/winux-cmds/src/`. The prefix `core/` means `rust2/crates/winux-core/src/`.

| Measured outcome | Main | Prototype |
|---|---:|---:|
| C++ registration objects compiled | 0/19 | 0/19 |
| Primary C++ unit-test objects compiled | 0/19 | 0/19 |
| Isolated Rust executables linked | 19/19 | 19/19 |
| Isolated Rust test binaries linked | 19/19 | 19/19 |
| Same test builds with `wincon` included | 0/19 | 19/19 |
| Distinct applet tests passing | 220/247 | 241/247 |
| Successful literal `a:b` probes | 0/19 | 18/19 |
| Successful `/dev/null` reads | 0/12 | 12/12 |
| Successful native wildcard probes | 0/8 | 8/8 |

No formerly passing applet test failed. The six remaining failures belong to `fmt`, `mktemp`, `realpath`, `rmdir` and `updatedb`. Also see the live `tail -F` replacement probe below. Passing unit tests did not cover that case.

## What failed first

These are the first diagnostics for **each row** of the applet table. Each C++ translation unit and Rust entry got a separate compilation. The second Rust test build adds only the console module.

| Probe | Main first error | Prototype result |
|---|---|---|
| `src/commands/<name>.cpp` | `src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory` | Same, exit 1 |
| `tests/unit/<name>/<name>_unit_test.cpp` | `tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory` | Same, exit 1. No C++ tests executed. |
| Rust executable and `rustc --test` with the Linux module dependencies | None, exit 0 for both | Both exit 0 |
| Rust `--test` with `pub mod wincon;` added | ``error: linking with `cc` failed: exit status: 1`` followed by `rust-lld: error: unable to find library -lkernel32` | Exit 0. The applet tests also ran with this module present. |

**C++ host.** `CMakeLists.txt:54–80,612–618` identifies these as Rust implementations and excludes the registrations if Rust is disabled. `src/pch/pch.h:18–32` pulls in Winsock, Windows, handle, file and CRT headers. The bridge itself includes the PCH at `src/bridge/rust2_bridge.cppm:38`, probes `_fileno` at 208, uses `HANDLE`, `GetConsoleMode` and `GetStdHandle` at 286–297, and uses `WriteFile` at 486. The build selects MSVC triples and `winuxcmd_ffi.lib` at `CMakeLists.txt:760–766` and lists Windows libraries at 803–820. A Linux host can use `winux_cmds::run` with injected streams and context. Keeping the C++ host would also require a portable PCH, a descriptor-based stream bridge and target-specific linking. No product build or link was attempted.

**Rust console.** `lib.rs:181` declares `wincon` unconditionally. `wincon.rs:60–78` attached `kernel32` even when no console function was called. `ls.rs:1401–1405,1841–1852` uses the console imports only inside the Windows backend. Compiling `wincon.rs` alone as a test binary reproduced the linker error. Guarding its extern block at **prototype** `wincon.rs:60–62` fixed that link and its layout test passed. With only that guard at `89676c70`, all 19 test builds with `wincon` linked and their per-test outcomes matched the baseline minimal builds exactly. This isolates the link fix from the path fixes. Other modules in the full registry were outside this experiment.

## Per-applet evidence

The C++ column gives line numbers for the `pch.h` include and calls into the bridge in `src/commands/<name>.cpp`. The next column gives the `lib.rs` registration line and the implementation entry. The two shared suites, `digestsum` and `dir`, were rerun for each name. Their counts describe the entire defining module, including sibling commands. Totals count each fully qualified test once across the 16 modules. The table gives **passed/failed** for the existing module tests and **exit status** for the runtime probes, main → prototype. A dash means the probe was omitted for that applet.

- **Literal** uses a real `a:b` file containing `b\na\n`. Listings use `-1R a:b` over `a:b/sub/leaf`. `mktemp` uses `-p a:b probeXXXXXX`, `rmdir` removes an empty `a:b`, `updatedb` uses `-d a:b -o out.db` and `realpath` uses `-e a:b`.
- **Null** gives the applet `/dev/null` as its input file. **Glob** passes `data:dir/*.txt` literally in argv with `WINUX_SHELL_GLOB=native` and one file `data:dir/in.txt` containing `ok\n`. No shell expanded it.

| Applet | C++ include / call | Registry → Rust entry | Tests | Literal | Null | Glob |
|---|---|---|---:|---:|---:|---:|
| `b2sum` | 10 / 87, 90 | 245 → `digestsum.rs:207` | 21/2 → 23/0 | 1 → 0 | 1 → 0 | — |
| `cat` | 8 / 77, 79 | 214 → `cat.rs:238` | 8/2 → 10/0 | 1 → 0 | 1 → 0 | 1 → 0 |
| `cksum` | 10 / 145, 147 | 304 → `cksum.rs:426` | 25/1 → 26/0 | 1 → 0 | 1 → 0 | — |
| `dir` | 10 / 238 | 328 → `dir.rs:18` | 2/6 → 8/0 | 2 → 0 | — | 2 → 0 |
| `fmt` | 10 / 83, 85 | 262 → `fmt.rs:670` | 10/1 → 10/1 | 1 → 0 | 1 → 0 | — |
| `fold` | 11 / 63, 65 | 263 → `fold.rs:160` | 8/1 → 9/0 | 1 → 0 | 1 → 0 | — |
| `head` | 3 / 86 | 280 → `head.rs:511` | 16/1 → 17/0 | 1 → 0 | 1 → 0 | 1 → 0 |
| `ls` | 13 / 216 | 315 → `ls.rs:5594` | 10/1 → 11/0 | 2 → 0 | — | 2 → 0 |
| `md5sum` | 10 / 78, 80 | 251 → `digestsum.rs:219` | 21/2 → 23/0 | 1 → 0 | 1 → 0 | — |
| `mktemp` | 10 / 69 | 286 → `mktemp.rs:203` | 8/1 → 8/1 | 1 → 0 | — | — |
| `paste` | 10 / 59, 61 | 264 → `paste.rs:268` | 7/1 → 8/0 | 1 → 0 | 1 → 0 | — |
| `realpath` | 10 / 81 | 223 → `realpath.rs:79` | 4/1 → 4/1 | 1 → 1 | — | — |
| `rmdir` | 8 / 46 | 221 → `rmdir.rs:41` | 4/1 → 4/1 | 1 → 0 | — | — |
| `sha1sum` | 10 / 82, 84 | 252 → `digestsum.rs:223` | 21/2 → 23/0 | 1 → 0 | 1 → 0 | — |
| `sort` | 10 / 128 | 242 → `sort.rs:887` | 49/2 → 51/0 | 2 → 0 | 2 → 0 | 2 → 0 |
| `tail` | 3 / 139 | 281 → `tail.rs:717` | 32/2 → 34/0 | 1 → 0 | 1 → 0 | 1 → 0 |
| `uniq` | 10 / 75, 77 | 277 → `uniq.rs:346` | 7/2 → 9/0 | 1 → 0 | 1 → 0 | 1 → 0 |
| `updatedb` | 11 / 54 | 336 → `updatedb.rs:315` | 9/2 → 9/2 | 1 → 0 | — | — |
| `vdir` | 10 / 246 | 330 → `dir.rs:26` | 2/6 → 8/0 | 2 → 0 | — | 2 → 0 |

## Shared causes and prototype

**`fsutil` and `core/path.rs`.** `fsutil.rs:234–273` normalizes operands before joining them to `ctx.cwd`. `core/path.rs:189–205,759–785` maps `/dev/null` to `NUL`, standard streams to `CONIN$` or `CONOUT$`, and drive spellings to Windows paths. `core/path.rs:357–384` replaces a filename colon with U+F03A. Linux opens that as a different name. All twelve null probes reported a missing file on main. The prototype preserves empty operands and joins native paths directly at `fsutil.rs:252–263`. Unix reads and writes now use kernel devices and FIFOs at `fsutil.rs:122–141,161–170`. This change applies to the shared helper's other Unix callers too. Only the requested applets and the helper tests below were exercised.

**Directories on the read path.** On Linux a directory can open successfully and fail at read time. Several commands classify it only on the failed-open path. `fsutil.rs:146–161` uses `fs_win::file_meta`, implemented on Windows with `CreateFileW` and `GetFileInformationByHandle[Ex]` (`fs_win.rs:163–185,754–765,797–803`). The non-Windows function always returns `Err(2)` at `fs_win.rs:1922–1928`. The prototype checks metadata on the open Unix file and returns `IsADirectory` before reading, with a native directory probe for callers at `fsutil.rs:152–169`. The broader `fs_win` stubs remain.

**Wildcard expansion and test setup.** `glob.rs:107–142,151–169,210–224` splits drive and UNC roots, treats backslash as a separator, and calls `normalize_operand` and `fs_win::api_path` (`fs_win.rs:2024–2037`). The initial changes to literal paths and listings at `28484ba9` left all eight `data:dir/*.txt` probes failing. The prototype uses Unix roots and separators, skips the Windows conversion and resolves lookups through `fsutil` at `glob.rs:106–111,134–141,159–171,189–195,220–237`. All eight runs then read `ok\n` or listed `data:dir/in.txt`. Separately, `core/lib.rs:612–627` asserts a drive letter before constructing an absolute glob fixture. The prototype returns the native Unix scratch path at `core/lib.rs:620–624`. This lets the original assertions execute without skipping tests or changing expected output.

**Listing backend.** `ls.rs:1401–1405,1441–1449` gates `OsStrExt`, `FindFirstFileW` and `FindNextFileW` behind Windows. Unix already has `symlink_metadata` and `read_dir` at `ls.rs:1905–1926,1963–1989`. The non-Windows `api_path` at 2098–2107 discards `ctx`. The tests listed the harness directory, including `isolated.rs`, instead of the scratch files. `join_path` inserts a backslash at 3624–3632 and feeds it through 4853 and 5231–5240 into the next recursive lookup. The prototype anchors probes and ownership reads to the supplied cwd and uses the native separator at `ls.rs:2098–2109,3075–3085,3628–3637,4098–4105`. All three recursive listings reached `leaf`. One shared assumption remains. With only `ghost.exe` present, `ls -1 ghost`, `dir -1 ghost` and `vdir -1 ghost` all returned 0 and printed `ghost` on both revisions. Gate the `.exe` retry in `ls.rs:2214–2236` on Windows for native Linux name lookup.

## Applet findings

### Checksums

- **b2sum.** `digestsum.rs:207–208,149–151` calls the Rust BLAKE2b implementation at `digest.rs:511`. The blocker is the shared input path at `digestsum.rs:682–706,1814–1816`. The copy failure produced `b2sum: dir/..: read error`. With the `fsutil` directory fix it produced `b2sum: dir/..: Is a directory`, still exit 1. This fixes the assertion at `digestsum.rs:2393–2402`.
- **cksum.** `cksum.rs:246–274,662–682` already probes for directories. The BSD path fails because `resolve` and `open_read_operand` receive `/dev/null` and try `NUL`. `bsd_sysv_forms` at `cksum.rs:1191–1198` saw empty stdout on main. Native `fsutil` resolution restored the expected checksum line and the literal probe printed `1491219681 4 a:b`.
- **md5sum.** `digestsum.rs:219–220,149` selects `digest.rs:641`. Its file path uses the same open/copy split at `digestsum.rs:682–706`. The shared suite checks directories through b2sum and sha1sum. I also ran md5sum itself. The `dir/..` diagnostic changed from `read error` to `Is a directory` with exit 1. The native `fsutil` fix covers both this and the missing `a:b` input.
- **sha1sum.** `digestsum.rs:223–224,150` selects `digest.rs:767`. The generic read failure at `digestsum.rs:685–689` caused `wave6_missing_and_directory` to report `sha1sum: d: read error` at 2193–2201. The `fsutil` change reaches `gnu_open_reason` at 702. The direct `dir/..` probe now says `Is a directory` with exit 1.

### Readers and formatters

- **cat.** `cat.rs:324–330,356–380` uses `glob` and `fsutil`. It also pulls in `ls` for quoting at 235. Both failed tests panicked in `ScratchCtx::posix` at `core/lib.rs:623` via `cat.rs:482,559`. The fixture and Unix path changes fixed those tests and all three direct probes. The C++ stdin-directory branch at `src/commands/cat.cpp:65` independently needs the equivalent of `fstat` for `GetStdHandle` and `GetFileInformationByHandle` in `src/utils/file_io.cppm:352–357`.
- **fmt.** `fmt.rs:984,1012–1035` uses `read_operand_all` and the failed-open directory probe. The first failure at 1128 was `cannot open 'dir/..' for reading: Invalid argument`. The prototype now reports `fmt: read error`, exit 1. The same test then reaches the second assertion at 1132. Line 1130 explicitly appends `\..`, a literal suffix on Unix. Use `Path::join("..")` for this fixture. The unchanged test count hides the first fix.
- **fold.** `fold.rs:302–329` sent an opened directory to `fold_file` and emitted `fold: read error: dir/..`. The `fsutil` open-time classification now reaches the directory branch and emits `fold: dir/..: Is a directory`, exit 1, satisfying `fold.rs:420`.
- **head.** `head.rs:718–719,744–765` routes fd 0 aliases to injected stdin but other names to `open_read_operand`. Native `fsutil` and `glob` fix the device and filename failures. The baseline absolute-pattern test failed in the drive-only fixture at `head.rs:1242` before expansion.
- **paste.** `paste.rs:413–430` accepted a directory as a readable slot and later emitted `paste: read error`. `fsutil` now reports the directory on the open path. The direct result was `paste: dir/..: Is a directory`, exit 1, matching `paste.rs:509`.
- **sort.** The operand list uses `glob` at `sort.rs:994–1003` and `fsutil` at 3500–3513. The drive assertion came from `sort/tests.rs:1118,1130`. The Unix scratch-path change fixed both tests. Native `fsutil` and `glob` handling fixed the direct file probes. Named collation remains limited. `LCMapStringEx`, `IsValidLocaleName` and `CompareStringEx` are Windows-only at `sort.rs:2280–2301,2337–2363`. Unix falls back to byte comparison at 2457–2463. With `LC_ALL=en_US.UTF-8`, input `apple\nBanana\n` printed `Banana\napple\n` on both revisions. Named-locale support needs a Unix collation backend.
- **tail.** `tail.rs:1014–1025,1136–1148` expands patterns and opens `resolve`'s path directly. The `glob`, `fsutil` and fixture fixes cover the probes and `tail.rs:1833,1847`. **Follow by name still misses data.** `tail/sys.rs:34–81` gates the Windows handle, file-ID and change-notification APIs. Unix returns ID `(0, 0)`, link count 1, an `exists_by_id` that always returns false and a timer instead of change notifications at 323–355,396–404. `tail/follow.rs:629–676` treats the replacement as the same file and retains its offset. On each revision I started `tail -F -s 0.02 --pid=<writer> log` with a one-second sleeper as writer, waited for `old\n`, atomically replaced the file with a distinct inode containing `new\n` and appended `after\n`. Both revisions exited 0 with only `old\nafter\n`. Use Unix device/inode identity and link count in `tail/sys.rs` and recheck replacement and deletion behavior.
- **uniq.** `uniq.rs:247–256,656–657` uses the shared reader, writer and wildcard expansion. `uniq.rs:832,846` hit the fixture assertion. Besides the table results, `uniq - /dev/zero` with `line\n` on stdin changed from missing file (1) to success (0). `/dev/full` failed on both, moving from an open error to `write error: No space left on device` as the Unix `fsutil` writer reached the real device.

### Listings and path operations

- **dir.** `dir.rs:18–23` forwards to `ls::run_as` with column and escape defaults. The `ls` cwd bug caused `dir -d 'test data'` to return 2 at `dir.rs:46–55`. Six shared wrapper tests failed, including quoting and default-format checks at 148–157,187,222. The listing and glob fixes restored the injected directory, recursive lookup and escaping.
- **ls.** `ls.rs:5594–5596` enters the shared listing engine. `issue1922_listing_output_is_identical_across_names` at 6014–6026 saw the process directory. Use the listing fix above and `glob` for native expansion at 2397–2412. The live nested listing initially reported `cannot open directory 'a:b/sub'` and now lists `leaf`. The `.exe` alias remains.
- **mktemp.** The reference to `GetTempFileName` at `src/commands/mktemp.cpp:55` is help text. `mktemp.rs:528–545` actually uses `create_dir` or `File::create_new`. Native `fsutil` resolution at `mktemp.rs:322–339` let `-p a:b` create a verified file. The default directory still falls back to cwd at 290–299. `core/path.rs:467–517` only adopts slash-prefixed environment values that fold to existing Windows drives and gates `GetTempPathW` on Windows. `mktemp.rs:628` panics with `tmp_base must answer`. With `TMPDIR` set to an existing absolute subdirectory, `mktemp -u` printed a name directly under cwd on both revisions. Give `tmp_base` a Unix TMPDIR/default branch and keep Unix `/var/tmp` independent of the Windows mapping at `core/path.rs:593–607` and `mktemp.rs:629–666`.
- **realpath.** This command bypasses `fsutil::resolve`. `realpath.rs:148–160` calls `canon.rs:39–40,165–174` and `core/path.rs:800–813`, so `-e a:b` still searches for the carrier spelling. In default mode the fallback at `canon.rs:205–257` reconstructs the leaf using `\` at 235, causing the metadata probe to miss the existing regular file. `realpath file.txt/` returned 0 and printed the file on both revisions, failing `realpath.rs:330–338`. The display conversion at `core/path.rs:727–740` masks that internal separator. With distinct `Upper` and `upper` directories, `--relative-to=Upper upper/x` printed `x` both times because `realpath.rs:205–214` uses case-insensitive comparison. Give `canon` native Unix preparation, joins and symlink handling, and compare Unix components case-sensitively.
- **rmdir.** `rmdir.rs:141–170` resolves the original operand before `symlink_metadata` and `remove_dir`. The `fsutil` prototype removed the literal `a:b` directory. Both versions removed an ordinary `upper/empty`. The parent walk at 77–97 still splits on backslashes and stops at a drive prefix. `parents_dot_prefix_and_backslash` at 248–263 creates `b1/b2` but passes `b1\b2`, which Linux treats as one name. It returned 1 with `No such file or directory`. Use native separators for ascent and test Windows spellings on Windows. Converting every backslash on Linux could select a different directory.
- **updatedb.** Roots and output go through `fsutil` at `updatedb.rs:172–175,273–274,345–352`. On main the error named `a<U+F03A>b`. The prototype wrote a database containing `a:b/leaf`. The two failures are separator expectations in `missing_root_reports_reason_and_fails` and `verbose_wording_matches_the_predecessor` at 634–666. They embed `\nosuch` and `\t` as Windows path suffixes. The live `-v -d upper -o idx` run succeeded on both revisions and stored the root and its child. Use native path joins for expected diagnostics. Separately, 117–143 still rewrites backslashes in stored names, splits lists on semicolons and defaults to `LOCALAPPDATA/WinuxCmd/locate.db` or `locate.db`. A Linux storage policy should be shared with the database reader.
- **vdir.** `dir.rs:26–34` selects the long-format default in the same `ls::run_as` engine. The cwd error affected `dir.rs:99–125,132–141`, including the `-1` override and NUL-delimited output. The listing fix also anchors the Unix owner/group lookup that used `metadata(path)` without `ctx` at `ls.rs:4094–4101`. The native wildcard probe printed a long row naming `data:dir/in.txt`. The Windows executable-name retry still applies.

## Reproduction and limits

I ran the [probe script](c69-isolate.py) with Python 3.12.14, `g++ (Debian 14.2.0-19) 14.2.0` and `rustc 1.101.0 (4fe83d837 2026-12-22)`, host `x86_64-unknown-linux-gnu`, Linux `6.18.64`, `LC_ALL=C`. No shell or reference executable supplied expected output. The local Bash version was **GNU bash, version 5.2.37(1)-release (x86_64-pc-linux-gnu), UNCALIBRATED**.

Run from the checkout at the prototype or report commit with Rust on PATH. Use a new output directory. The following reproduces the main and prototype tables without a product build. The additional probes described in the individual findings used the resulting `<output>/<applet>/app` binaries in fresh fixture directories.

```sh
repo=$PWD
out=$(mktemp -d)
mkdir "$out/source"
git archive 5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f \
  PROJECT_VERSION rust2/crates/winux-core rust2/crates/winux-cmds \
  src/commands src/pch src/core tests/framework tests/unit | tar -xC "$out/source"
(cd "$out/source" && python3 "$repo/cloud-reports/c69-isolate.py" "$out/main")
python3 cloud-reports/c69-isolate.py "$out/after"
```

- `status.tsv` records applet, log, exit status and first build error or test summary where applicable. Each applet directory contains the generated roots, complete compiler logs, tests, fixtures and merged output logs. The script continues across failures. Read each status, since script completion alone says nothing about a probe's success.
- C++ used `g++ -std=c++23 -fmodules-ts -Isrc -c` and added `-Itests -Itests/framework` for the primary test source. The product gate expects Windows executables and WSL (`rust2/gate/run-gate.sh:5–6,130–131,295–296`). No gate, full workspace, product or C++ runtime result is inferred.
- The initial bare `rustc` core invocation failed at `core/lib.rs:293:35` with ``environment variable `WINUXCMD_PRODUCT_VERSION` not defined at compile time``. The script supplies `1.2.11` from `PROJECT_VERSION`, following `rust2/crates/winux-core/build.rs:12–29`. It builds only that support rlib and the selected applet sources using Rust 2021. Each generated root imports the original modules by symlink, keeps one real registry row and reuses `lib.rs:200–207,407–439`, including `run_contained`. Its small host supplies stdio, process environment and cwd. There are no replacement applet bodies or Win32 shims.
- The script links an executable, then compiles with `rustc --test` and runs the module filter with `--test-threads=1`, including nested tests such as `tail::follow`. It repeats that test build with `wincon`. Each executed suite returned 0 on success or 101 on failure. The applet test IDs and outcomes matched between both prototype variants. Counts exclude shared helper suites.
- For an additional check I compiled `core/lib.rs` and `wincon.rs` individually with `rustc --edition=2021 --test`. Core passed 58/59 both times. `core/path.rs:1141–1144` asserts a drive prefix for the real temp directory, here `/tmp`. The standalone console went from link failure to 1/1. The separate `cat` harness filter `fsutil:: fs_win:: glob::` improved from 9/16 to 12/16. The remaining failures are synthetic Windows volume and shell-root expectations at `fsutil.rs:800,865,907` and the drive-derived pattern at `glob.rs:286–298`. These are unresolved portability gaps in shared tests.
- For each installed `x86_64-pc-windows-msvc` and `aarch64-pc-windows-msvc` target I produced core metadata and type-checked all 19 prototype `console.rs` roots with `rustc --edition=2021 --target <target> --test --emit=metadata --extern winux_core=<target-specific rmeta>`. All succeeded. No Windows linking or execution was performed.
