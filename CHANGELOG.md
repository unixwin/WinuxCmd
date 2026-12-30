# Changelog

All notable changes to WinuxCmd are documented here. Format follows
[Keep a Changelog](https://keepachangelog.com/); versions follow the
repository release tags.

## [Unreleased]

## [1.2.11] - 2026-12-30

93 merged PRs since v1.2.10: 52 fixes, plus command-host test extractions,
performance work, and i18n consolidation.

### Highlights

- `file` embeds libmagic 5.45 in the Rust command host and finishes its
  inspection options (#2362); stdin classification, link selection, and MIME
  output formats aligned (#2315).
- `lsof`, `ps`, and `vmstat` Windows collectors integrated and completed:
  native flags retained, task/endpoint/network selection, `-K` thread records,
  `-E` socket peers, `-X` IP exclusion (#2321, #2343, #2351, #2361); vmstat
  handles 32-bit counter wrap and procfs CPU splits (#2346, #2352, #2359).
- An opt-in embedded zh-CN catalog is shared across the C++ and Rust command
  hosts (#2284); 62 zh-CN keys were migrated in-PR and consolidated (#2360);
  the i18n drift baseline no longer absorbs legacy records (#2258).

### Command fixes (GNU coreutils 9.4 / util-linux parity)

- less/pager: named files load when navigation reaches them (#2283); empty
  search prompts reuse the last pattern (#2301); paging counts screen rows so
  wrapped lines keep the first page (#2304); display and startup options are
  applied from argv and LESS (#2311); piped `+G` input, resize, and Ctrl-Break
  handled (#2326); Unicode prompts and keys preserved (#2316, #2325).
- sort: explicit en_US UTF-8 whole-line ordering (#2295); LC_COLLATE honored
  for Windows lexical comparisons (#2306); Chinese whole-line ordering for
  mixed scripts (#2348); prefix caching for plain keys (#2285).
- column: `-m/--table-maxout` width expansion (#2269) and
  `-e/--table-header-repeat` per page (#2272); hidden title widths and wrap
  ties match GNU (#2294); parent trees rendered and malformed input bytes
  preserved (#2310).
- cpio: GNU archive modes integrated (documented newc default kept) (#2319);
  GNU binary output by default (#2347).
- install: full destination modes compared, identical copies stay silent
  (#2313); read-only fallback after ACLs (#2353); option-like suffixes kept
  literal, `--strip` distinguished (#2355); full modes preserved when Windows
  drops the ACL marker (#2358).
- Others: cat diagnostics and ENOTDIR (#2292, #2299); split separator escaping
  and round-robin streaming (#2286, #2307); sdiff width diagnostics and
  external-diff modes (#2291, #2309); ptx grid, widths, and zero-width
  rejection (#2281, #2312, #2336); patch checkout/symlink/debug options and
  conditional blocks (#2314, #2330); dircolors escaped literals and GNU 9.4
  shell selection (#2300, #2305); cygpath /proc/cygdrive round-trip and file
  operand streaming (#2296, #2318); logger facility inheritance, streaming,
  and RFC5424 timeQuality (#2298, #2320, #2354); shred fstat/truncation
  failures reported instead of silently assumed (#2271, #2276); dd/pr/shuf/
  stdbuf/tee/users/who/yes diagnostic parity (#2334–#2342); cksum digest
  alignment validation (#2332); hexdump end offsets (#2345); stty duplicate
  constant removed (#2322); console VT state restored on capture changes
  (#2324).
- wpm: staged mappings are resolved before installed files are replaced
  (#2279); Kustomize release tags ordered correctly in outdated checks
  (#2289); the user-PATH helper prunes dead %TEMP% entries (#2270).

### Internal

- Inline tests were extracted into per-command test files for less, sort,
  hexdump, touch, patch, stty, xargs and others (behavior-preserving);
  join borrows fields instead of copying (#2287).

## [1.2.10] - 2026-12-25

### Added

- less: GNU 710 option-scan and error faces (#2213)

### Fixed

- split: match GNU --filter failure wording and propagate the filter exit code (#2201)
- wpm: bootstrap the bsdtar extractor so .tar.xz installs work on stock Windows 10 (#2208)
- wpm: stop user-PATH pollution from throwaway roots (#2211)
- bridge: live stdout for streaming applets, opt in tr (#2216)
- ls: emit stderr before stdout for the ls family on merged streams (#2215)
- getopt: dispatcher interception stands down after getopt's own terminal event (#2222)
- dispatcher: help/version interception loses to earlier terminal events (#2223)
- tail: obsolete count context gate (#2225)
- mkdir: name the failing non-directory component under -p (#2226)
- ln: report EEXIST on a duplicate hard link name without -f (#2227)
- cp: preserve the trailing separator in winfs::extended_path (#2233)
- ln: report EEXIST for `ln a a` and `ln a ./a` without -f/-b/-i (#2234)
- cp: report ENOTDIR for a trailing-slash destination on create failure (#2230)
- mkdir: align dot segments in shown_prefixes with fs_comps (#2232)
- col: switch the bridge to streaming stdin so -H/--help/-V exit before EOF (#2235)
- bridge: switch digest and base32/base64 commands to streaming stdin (#2237)
- bridge: switch fmt/fold/paste/rev/uniq/wc to streaming stdin (#2238)
- bridge: switch comm/envsubst/hmac256/logger/mpicalc/strings/xxd to streaming stdin (#2240)
- bridge: switch cat/cpio/cygpath/tee to streaming stdin (#2241)
- tr: reject extra operands beyond two like GNU coreutils 9.4 (#2244)
- fs_win: map Win32 error 1921 to ELOOP in win32_reason (#2245)
- split: quote --verbose filenames with quoteaf (#2247)
- sdiff: resolve directory operands and detect binary files (#2246)
- cp: preserve the UNC prefix in winfs::extended_path (#2239)
- mkdir: report ENOTDIR when creating under a regular file (#2251)
- rmdir: preserve metadata errors and report ENOTDIR under regular files (#2254)
- logger: align pencode, --octet-count, --msgid, -f warning, and -S 0 with util-linux 2.39.3 (#2255)
- column: support empty -o/-s and leading whitespace in -c (#2248)
- split: quote a multi-character separator with GNU escaping (#2253)
- split: stream -u/--unbuffered round-robin -n r/k/N output (#2256)
- column: match the util-linux -c range error and 0/negative column selectors (#2257)
- column: error rc=1 on an undefined column name (#2259)
- column: use wcwidth display width and char-boundary -W wrap (#2260)
- column: exclude hidden heading widths and keep rightmost tie order (#2264)
- bridge: return SIGPIPE status 141 when the stdout pipe closes early (#2265)
- date: fix the Win32 TIME_ZONE_INFORMATION SYSTEMTIME layout (#2267)

### Changed

- Automated version bump script + fix non-tag version extraction (#2212)
- Gate ledger adjudication — B-group 13 reason rewrites (sole-spelling interception) (#2220)

### Known issues

- The logger ship-gate baseline (lg28) is red on this release: the underlying fix (#2261) was not merged before the freeze, so the red baseline ships disclosed rather than fixed.

## [1.2.9] - 2026-12-18

### Added

- Allow unvalidated targets for -j/--junction matching mklink /j (#2082)
- Port cmp to std-only rust2, wire via rust2_bridge, and add gate table (#2092)
- Port kill to std-only rust2, wire via rust2_bridge, and add gate table (#2094)
- Port column to std-only rust2, wire via rust2_bridge, and add gate table (#2095)
- A real deactivate for the activation lifecycle, with a byte-identical restore (#2117)
- Port vmstat to std-only rust2, wire via rust2_bridge, and add gate table (#2174)
- Add HostServices::expand_wildcards opt-out for shell hosts (#2192)

### Fixed

- **wpm installs .tar.xz packages on stock Windows 10 (#2207)**: extraction shelled out to whatever `tar.exe` CreateProcessW finds first, and the bsdtar shipped in Windows 10's System32 is built without liblzma, so .tar.xz packages could not be installed at all (reported via niubash#1314). wpm now prefers the tar from its own installed `bsdtar` package — the index's libarchive build with liblzma — invoked by absolute path; a `.tar.xz` install secures that extractor first through the normal install path when it is missing, and any other archive whose system-tar attempt fails is retried once with the managed extractor. The bsdtar package itself is a single-file exe artifact, so the bootstrap cannot recurse. New unit tests pin the proactive bootstrap, the failure fallback, and the unchanged failure when the index carries no extractor package.
- **env launches shebang-less script operands through /bin/sh (#1848)**: the residual face of the native-launcher git-hook contract — after #1623/#1628 taught env to re-read `#!` lines, a hook script with no shebang at all (or a bare `#!`) still died at the resolver's BadFormat verdict (126 "Exec format error"; CreateProcess's ERROR_BAD_EXE_FORMAT → "Permission denied" on 1.2.1). glibc's execvp — and Cygwin's — retry such a file through /bin/sh with the script as the first argument (probed WSL GNU: a shebang-less text file runs, an empty file exits 0), and env now makes the same retry: the shell resolves through the same chain a shebang interpreter takes (native spelling, shell-namespace mapper, PATH leaf), so the real host shell (the rubash-provided sh.exe) picks the script up; a host with no sh at all keeps the historical 126. Other spawners (timeout/xargs/…) keep their documented BadFormat boundary for now.
- Align -s/-c validation with procps 4.0.4 (#2097)
- First terminal event wins; reject --opt=value for no-arg options (#2099)
- Dangling-symlink handling matches GNU 9.4 (#2101)
- Close the remaining patch gaps against GNU patch 2.7.6 (#2111)
- Uninstall the shim package's links instead of protecting them (#2115)
- Installed refuses the global flags it cannot honour (#2118)
- Accept -V as the short --version for killall, pkill, pgrep and namei (#2121)
- --version prints the GNU banner in every mode; whereis -V derives the product version (#2125)
- Support 0b/0B binary prefix and silent empty numeric arg (#2135)
- Fix --backup=existing numbering and -n symlink-to-dir handling (#2157)
- Touch -h dangling link, rmdir -p chain, rm read_dir errors, mkdir -p diagnostic (#2158)
- Preserve nav key identity across bridge and handle UTF-8 prompt echo/backspace (#2162)
- Map Win32 sharing/directory/symlink errors and trailing-slash dirs (#2163)
- Stream stdin instead of slurping whole input (#2164)
- Surface stdout write errors (ENOSPC) and add /dev/zero & /dev/full tests (#2172)
- Switch -m character decoding by LC_CTYPE/LC_ALL locale (#2173)
- Align interval validation with procps (#2178)
- Reject non-positive -w width and share stdin for '- -' (#2179)
- Make iflag=fullblock loop short reads on piped stdin (#2181)
- Correct in-process priority handling for niu.exe targets (#2183)
- Advance empty matches by characters, not bytes (#2184)
- Honour umask on the file-creation layer (#2186)
- Map broken pipe Outcome::Io to SIGPIPE status 141 (#2191)
- Stream tr input in chunks, with a broken-pipe regression pin (#2193)
- Fix functional gaps across patch, hexdump, sort, xargs, time, pgrep, pkill, chmod, ls and find (#2195)
- Three small product gaps - tree --dirsfirst, diff invented options, more $MORE (#2196)
- Three verified small gaps - locale POSIX fallback, less -n polarity, diff3 version banner (#2197)

### Changed

- Ship-gate table and baseline maintenance (3 PRs): #2112, #2116, #2189
- GNU option audit and unclaimed small gaps (#2090)
- Gate pins for +NUM after -- (#2096)
- Pin the cross-width -i backref fold matrix; close stale-audit issue #2142 (#2182)
- Sync drift baseline with the #2101 chgrp/chmod strings (#2185)

## [1.2.6] - 2026-12-09

### Fixed

- **Regex engine: multibyte empty-match advance, cross-width `-i` backrefs (#2128, closes #1907, #1909, #1910)**: the shared `winux-regex` engine and `sed` no longer stall or mis-split on multibyte text — empty matches advance by a whole character instead of a byte, case-insensitive backreferences match across byte-width differences (the `s`/`ſ` class of folds), and the gate pins for the cluster are recorded.
- **Console-aware commands receive real host facts (#2130, closes #2127)**: the host now plumbs stream facts across the bridge ABI (v3 to v4) — tty bits, console geometry, stdin kind, and live stdout/stderr callbacks — instead of letting each command guess. `less` and `more` page properly on a real console through a dedicated pager entry (previously they could hang waiting on the wrong stream), and the audit that came with it also fixed `grep --color=auto` (was hardwired off), `test -t`, `tty`, `nohup`, `mv -i` / `rm` confirmation prompts, `tree -C`, `which`, and `tail -f` following. Commands probed and confirmed unaffected: `ls`, `stty`, `top`, `infocmp`, `stat`, `wc`, `shred`, `cp`, `column`, and the env helpers.

### Added

- **`wpm --scope` selects the install layer (#2131, closes #2018)**: package operations can target the per-user layer (`%LOCALAPPDATA%`) or the per-machine layer explicitly, with registry-based install-mode detection (the Inno uninstall key — no marker files or environment overrides), a machine-write lock with operation-private staging for machine updates, and per-layer `installed` / `outdated` reporting that annotates entries shadowing or shadowed by the other layer. The zh-CN catalog is synced for the new strings (winuxcmd-i18n#92).

## [1.2.5] - 2026-12-08

### Fixed

- **Command help keys keyed by the registered command name (i18n extractor)**: `scripts/i18n_batch.py` took `command.<x>.*` from `REGISTER_COMMAND`'s first argument (the C++ symbol), while the runtime looks keys up from the command name the macro registers (`cmd_meta.cppm` builds `"command." + name + ".description"`). The two spellings differ for nine registrations - `expr_cmd`, `factor_cmd`, `false_cmd`, `nproc_cmd`, `printf_cmd`, `rev_cmd`, `time_cmd`, `true_cmd` and `bracket` (for `[`) - so those commands' help descriptions, synopses and options were extracted under keys no lookup reads and stayed English in every locale. The extractor now parses the macro's quoted name argument, and a command name that is not a plain identifier (`[`) is listed explicitly instead of being skipped. The `i18n-drift` gate also asserts every emitted `command.<x>.*` key against the registered name and the `cmd_meta.cppm` lookup shape, so the two sides cannot drift apart again.
- **Multibyte characters in the shared regex (#1907, #1909, #1910, PR #1921)**: grep, sed and find treat a multibyte character as one unit — bracket expressions match whole characters (`[^：]`, `[一-龥]`), `-i` / sed `I` folds non-ASCII letters (`É`/`é`, `ς`/`Σ`), and a quantifier repeats the character instead of its last byte (`é+`). A byte that is not valid UTF-8 matches only that byte, never the Latin-1 character with the same value. Under `LC_ALL=C` and other non-UTF-8 locales, grep and sed treat every byte as one character like GNU, so `sed 's/[\x80-\xff]//g'` strips non-ASCII text and `.` matches a single byte.
- **wpm installed refuses flags it cannot honour (#219)**: `installed` is a read-only listing of one root's local index, but it accepted every global wpm flag and silently ignored the ones it does not implement — `-a`/`--all`, `--plain`, `-s`/`--source`, `--category`, `-f`, `-v`, `-y`, `--proxy`, `--from` and `--path`/`--no-path` all left the listing byte-identical and returned 0, so a script that read the command's answer as "is it really installed" got a reply that looked refined and was not. They are now refused with the standard "option used in invalid context" diagnostic and exit status 1; `--root`/`-r` (which root to read), `--json` and `--dry-run` keep working, and a caller that passes none of them keeps the exact previous output. The report behind #219 read `-r` as a listing modifier: `-r` is the `--root` spelling, no version of wpm ever gave it a reverse or recursive meaning, and a bare `-r` was already a parser error.

- **`ls` operand failures report the real Win32 reason (#2051, closes #2050)**: the probe no longer hardcodes `No such file or directory` for every failure — `ls .` in a home directory intermittently failed with a misleading diagnostic; the true reason is surfaced and the probe retries once.
- **diff family `--version` and `-I` diagnostics (#2083, closes #2078)**: diff/diff3/sdiff attribute themselves to GNU diffutils 3.10 and align the bad `-I` regex diagnostic.
- **Held-back gate rows closed**: `install` (#2106, 21 rows, `VERSION_CONTROL` carried across WSL interop), `hexdump` (#2105, 22 rows — 21 port bugs, 1 row bug), `split` size-suffix grammar (#2104), `shred`'s first case table (#2103); `hexdump`, `install`, `patch` and `split` got their case tables back in #2077, and the legacy unmeasured rust2 commands are documented in `coverage-exemptions.tsv` (#2093).
- **Smaller fixes**: `ps` exits 1 when the selection matches no process (#2085); `pldd` retries `CreateToolhelp32Snapshot` on `ERROR_BAD_LENGTH` (#2089); base32/base64 follow GNU's windowing decode rules (#2052); csplit uses POSIX BRE for its patterns (#2059); `locate -n` reads its value again (#2070); tzset follows Cygwin semantics on the wired Rust body (#2074).

### Changed

- **Breaking: `ps` defaults to the procps listing (#1965, PR #2023)**: plain `ps` now prints `PID TTY TIME CMD` instead of the Cygwin/Git-Bash columns. Use `ps -W` or `ps --windows` to retain the Windows listing (`PID PPID PGID WINPID TTY UID STIME COMMAND`), including `WINPID`; no columns or capabilities have been removed. Scripts that parse the old default must select this flag explicitly.
- **rust2: the Rust `Ctx`/`Io` API is the canonical command surface (#1998)**: `winux_cmds::run(name, args, &mut Io, &Ctx)` is now the one dispatch every host uses — the gate driver, Rust hosts that link the crates, and the C ABI inside `winuxcmd.exe`. The panic/broken-handle contract (status 125) lives in that Rust call, and the host's stream facts (terminal classes, stdin class, `touch -` stdout retiming) reach commands through `Ctx`'s host instead of per-command metadata entry points. `winuxcmd-ffi` is now a thin, fully panic-contained C shell that only decodes its C arguments and hands back the captured output. Its C symbols and version (2) are unchanged, and the unused cdylib build was dropped (staticlib + rlib remain).
- **rust2 port wave (#1488)**: `wc` (#2053), `env` (#2054), `pr` (#2055), the unified diff/diff3/sdiff engine (#2056), `dd` (#2057), `top` (#2058) and `man` (#2061) landed as Rust library ports wired into the binary, and the rust2 `cp` wire re-landed with `cp.cpp` reduced to a registration shim (#2062, #1757). The gate now fails red instead of going neutral when a gate is skipped (#2063), requires every shipped rust2 command to be scored or exempt (#2065), and fails on a truncated stderr-check visit (#2066).

## [1.2.4] - 2026-12-02

### Added

- **wpm expose / unexpose (#1835, PR #2012)**: wpm gains the post-hoc exposure switch — `wpm expose` (re)builds an installed package's entry links in `winuxcmd\bin` and `wpm unexpose` withdraws them, so a package installed without exposure can be exposed later, and an exposed one withdrawn, without a reinstall. This is the A side of #1844, split off and landed on its own.
- **wpm keeps `winuxcmd\bin` on the user PATH (#2013, PR #2014)**: install and expose now ensure the entry bin directory is on the user PATH by default (`--no-path` opts out; `links rebuild` joins only through its explicit `--path` flag, so the niubash installer's unconditional rebuild call can never write the PATH against a declined installer task). The write side the niubash#313 record assumed had in fact never existed; the uninstaller already swept both entries.

### Fixed

- **cp -n diagnostic (#1879, PR #1978)**: `cp -n` now prints GNU's "not replacing" diagnostic and returns GNU's exit status instead of silently skipping with rc 0 (I_ALWAYS_NO per pristine GNU coreutils 9.4).
- **cp --parents drive designator (#1980, PR #1992)**: `cp --parents` with a backslash drive-absolute destination no longer leaves a bare `C:` directory in the current directory.
- **Path layer: drive-absolute, `..` and colon operands (#1870, #1872, #1874; PRs #1875, #1873, #1876)**: `mkdir -p` anchors drive-absolute operands at the drive root instead of resolving them drive-relatively; `..` operand components are collapsed at the api_path boundary so the fs applets (stat/touch/fmt family) accept them; literal-colon operand components are carrier-encoded in the canon layer instead of failing.
- **ls Unicode output and quoting (#1883, #1890; PRs #1887, #1893)**: printable Unicode is no longer shown as escape sequences when no POSIX locale is in play, and shell-escape quoting merges adjacent $'...' segments into one segment in the C locale like GNU instead of segmenting per character.
- **realpath -m / readlink -m relative `..` (#1908, PR #1918)**: a relative `..` under `-m` ascends from the current directory again instead of never going above it.
- **Bracket ranges in the shared regex (#1911, PR #1919)**: ranges after the first in a character class are ranges again — `[A-Za-z]` matches `b` — across grep, sed and find.
- **od -w non-multiple width (#1943, PR #1951)**: a `-w` width that is not a multiple of the format unit size now warns and falls back to the format-size LCM like GNU instead of being silently accepted.

### Changed

- **cat and uniq run on the rust2 library (#1488; PRs #1882, #1877)**: both commands are wired to their Rust library ports through the bridge. The uniq wiring also fixes `+NUM` after `--` being taken as a skip-chars count instead of a file operand (PR #2009; the Rust face of #1878 — that issue stays open on its C++ face).

### Full list

All 12 issues closed in the window (2026-11-25 – 12-01) that are new to this release (two further in-window closures are not listed: #1869, whose fix PR #1871 is the v1.2.3 tag target and so already shipped in 1.2.3, and #1953, closed as not planned — a tracking note with no fix shipped), grouped by command/theme (mechanical classification, one group per issue; titles verbatim):

#### cp (2)

- #1879 [bug] cp -n: skips without GNU's "not replacing" diagnostic and returns 0
- #1980 cp --parents with a backslash drive-absolute destination leaves a `C:` directory in the current directory

#### ls (2)

- #1883 ls 中文显示成了转义字符
- #1890 [bug] ls shell-escape quoting segments $'...' per character in C locale (GNU merges one segment)

#### mkdir (1)

- #1870 [mkdir] -p 接盘符绝对路径：同盘 cwd 下「D:/…」按盘符相对落盘（目标不建、cwd 长树），反斜杠写法又不建父级

#### od (1)

- #1943 [bug] od: -w width not a multiple of the format unit size gets no GNU warning or fallback

#### realpath (1)

- #1908 realpath -m / readlink -m: a relative `..` never goes above the current directory

#### wpm (2)

- #1835 wpm 需要事后暴露/收回开关：已装包命令在 winuxcmd\bin 的补建与撤销（install -g 的正身）
- #2013 wpm: ensure winuxcmd\bin is on the user PATH (the niubash#313 write side does not exist)

#### Cross-cutting & other (3)

- #1872 [bug] operands with a `..` component fail across fs applets (stat/touch/fmt family) — split from #1869
- #1874 [bug] applets fail on literal-colon operands: canon layer does not carrier-encode operand path components
- #1911 grep/sed/find: only the first range in a bracket is a range; `[A-Za-z]` does not match `b`
## [1.2.3] - 2026-11-24

### Fixed

- **env -i empty-environment launch (#1837, PR #1841)**: `env -i` no longer fails to launch commands whose environment block reduces to a single empty entry (rc 126 was returned instead); the fix carries regression pins, and the env suite passes 54/54 with the captain-run GNU coreutils 9.4 end-to-end shapes matching.
- **diff -r spurious command echo (#1861)**: recursive diff no longer prints a spurious command line for every compared file pair, including identical files; exit codes were already correct — the pollution was output-only.
- **ls at a drive root (#1862)**: `ls` no longer fails with `cannot access '.'` when the process working directory is a drive root (the niubash #1082 field report).
- **seq with huge equal arguments (#1860)**: `seq` no longer loops forever printing the value when start and stop are huge and equal; it prints the single line GNU prints.

### Changed

- **CMake 4.5 build wiring (#1865, PR #1867)**: the import-std wiring adapts to CMake 4.5's shipped model instead of the ≤4.4 experimental UUID table, which dead-ended into LNK1181 once the windows-2025 runner image rolled to CMake 4.5. #1865 stays open for the toolchain unpin retry once the image rolls again.

### Full list

All 5 issues closed in the window (2026-11-22 – 11-24) that are new to this release (one further closure, #1847, was already listed under 1.2.2), grouped by command (mechanical classification, one group per issue; titles verbatim):

#### diff (1)

- #1861 diff -r / -rq prints a spurious command line for every file pair, including identical files

#### env (2)

- #1837 env: env -i fails to launch some commands with an empty environment block (rc126)
- #1840 env polish: child-block U+FFFD byte loss, message forms, stale env.md status

#### ls (1)

- #1862 ls: cannot access '.' when the process cwd is a drive root

#### seq (1)

- #1860 [bug] seq with huge equal args loops forever printing 1e21 instead of one line

## [1.2.2] - 2026-11-22

### Changed

- **locale value model (#1549)**: `locale` answers keyword operands from the
  new `utils:locale_db` layer, which projects the Win32 NLS database
  (`GetLocaleInfoEx`, `GetCPInfo`, `GetStringTypeW`) onto POSIX `lconv`,
  `strftime` and codeset semantics instead of the hard-coded
  `keyword_value()` table. The C/POSIX locale now reports glibc's empty
  monetary strings and `-1` flags, and `LC_ALL`/`LC_<CATEGORY>`/`LANG` select
  the values (the Windows user locale is the last resort). `-k` additionally
  accepts `grouping`, `mon_grouping`, `am_pm`, `d_fmt`, `t_fmt`, `d_t_fmt`,
  `t_fmt_ampm`, `p_sign_posn` and `n_sign_posn`.
- **locale inventories and category dumps (#1549 phase 2)**: `locale -a`
  enumerates `EnumSystemLocalesEx(LOCALE_ALL)` in POSIX spelling with
  glibc-normalized codeset suffixes (always C/C.utf8/POSIX, sorted,
  de-duplicated) instead of the fixed representative list, and `locale -m`
  enumerates the NLS code page catalogue. `locale CATEGORY`,
  `locale -c CATEGORY` and `locale -k CATEGORY` now dump the glibc
  categories.def item stream for all twelve categories — C/POSIX is
  byte-identical to glibc 2.39 — with `LC_MONETARY`'s international
  `int_*`/`duo_*` block, `date_fmt`, week/calendar items, `measurement`, and
  the `LC_CTYPE` class/digit tables. `date`'s default output now comes from
  `date_fmt` (C/POSIX unchanged).

### Fixed

- **date locale formats (#1549)**: `%a/%A/%b/%h/%B/%p/%P/%r/%x/%X/%c` come
  from the `LC_TIME` value model instead of fixed C-locale literals, and
  `-R`/`--rfc-email` stays in English as GNU keeps it. `%h` now expands to
  the abbreviated month (`%b`), not the full month name.
- **date input formats (#1813)**: `date -d` now accepts weekday and
  month-name forms, day+time composites, `TZ=` prefixes, `@`-epoch
  fractions, RFC 2822 dates, and `YYYYMMDDTHHMM`, matching the GNU
  coreutils parser shapes verified against coreutils 9.4.

### Full list

All 127 issues closed in the window (2026-11-03 – 11-22), grouped by command/theme (mechanical classification, one group per issue; titles verbatim):

#### bsdtar (1)

- #1530 [bsdtar] 解 winlibs 发行 zip 在特定条目失败：Unsupported ZIP compression method (8: deflation)

#### cat (2)

- #1803 cat: reading a directory on stdin must report EISDIR (rc 1), not silent EOF (rc 0)
- #1807 cat 读目录 stdin 静默 rc=0，应报 `cat: -: Is a directory`、rc=1

#### chown (3)

- #1701 chown: no-op ownership change fails with "Operation not permitted" (rc 1) where GNU retains (rc 0)
- #1702 chown: -v reports on stderr and -c prints "retained" lines (GNU: stdout, -c silent)
- #1703 chown: empty user spec '' is rejected (GNU treats it as a no-op, rc 0)

#### cksum (3)

- #1709 cksum -c accepts CRC/untagged-CRC checksum lines that GNU 9.4 rejects
- #1710 cksum: -a crc32b is accepted (GNU 9.4 has no such algorithm)
- #1752 cksum --base64 -a sha256 check file rejected (GNU accepts)

#### comm (1)

- #1712 comm - -: exits 0 without GNU's "Bad file descriptor" diagnostic (residual #429)

#### cp (5)

- #1647 [cp] 任何符号链接源都无法复制：cannot open ... Invalid argument（默认/-d/-L/-r/-a）
- #1648 [cp] -i 拒绝复制时退出码为 0（GNU 为 1）
- #1693 [cp] -r -H <dir-symlink> 失败：rc=1，目标目录未创建（GNU 跟随复制；#1647 拆出）
- #1757 cp no-dereference symlink recreation regressed after #1743 (rust2 cp wire)
- #1788 cp -n warning matches GNU 9.4 oracle — audit ruling (niubash#993 S10)

#### csplit (1)

- #1591 csplit/pathchk/ptx bare -h is misrouted to --help (GNU: invalid option)

#### cut (1)

- #1511 [C2] cut field mode breaks when field delimiter == record delimiter

#### date (2)

- #1813 rust2 date: parse-datetime subset still outside the port (weekday/month names, combined day+time, TZ= prefixes, @fraction, RFC 2822)
- #1847 [gnu-baseline] date 解析覆盖缺口：Jan-2-2020（Mon-D-Y 连字符形）与裸 monday 0304 被拒，GNU 接受

#### dd (2)

- #1707 dd: status summary lacks GNU's FULL+PARTIAL record shape and time/rate suffix
- #1708 dd: conv=ascii/ebcdic/ibm/block/unblock/ucase/lcase/swab rejected as "not supported on Windows"

#### df (1)

- #1657 [df] --output 末列尾随空格、表头未按列宽对齐

#### diff (1)

- #1527 diff: optional context forms (--unified=/--context=, -c/-u) still error past UINT64_MAX — needs OptionalUIntClamp

#### du (5)

- #1656 [du] -L 不跟随目录符号链接参数，错误行缺原因
- #1670 [du] -L 下同一目录经链接名与实名到达时去重失效（dirlink + dir 打印两行，GNU 仅一行）
- #1748 du: -L 对目录符号链接操作数不跟随遍历目标
- #1754 du accepts --summarize together with --all (GNU rejects)
- #1755 du accepts --threshold -0 (GNU rejects)

#### echo (1)

- #1621 [bug] echo -r/--repeat 仍被 int 解析拒收：退役扩展拼写下 rc 1，GNU rc 0

#### env (5)

- #1622 [packaging] 默认版剥离 env 入口链接是误归类：env 不是 bash 内建，#!/usr/bin/env 的 git hook 无 env.exe 可用（niubash#1002）
- #1623 [bug] env 启动 #! 脚本失败（Permission denied/126）：未接入 execvp 形 childproc 解析，#!/usr/bin/env 的 git hook 依赖它（niubash#1002）
- #1836 env: options after the first assignment are treated as the command (no getopt permutation)
- #1838 env: no env.exe in the installed link set — nested env broken once the shell builtin is gone
- #1839 env: -a/--argv0 cannot dispatch any suite command (multicall argv0 conflict)

#### factor (1)

- #1814 rust2 factor: operands and stdin tokens above u64::MAX are rejected (u64-only number theory boundary)

#### find (3)

- #1617 [compat] find 不认 --help/--version 双横线拼法：被当谓词报 unknown predicate（GNU 双拼法同义注册）
- #1633 [compat] find --help/--version 优先级偏差：预扫描先于表达式解析，错误 + help 组合时 GNU 报错优先（wc-b3 3a76db02 后续）
- #1718 [find] -foo -context（裸）先报 ctx 缺操作数，GNU 先报 -foo 未知谓词

#### fold (1)

- #342 [candidate] fold: bug(fold): when passing $'\xFF' it reports incorrect error messages (uutils#12806)

#### grep (10)

- #1507 [G11] grep: binary detection samples only the first 64 KiB on the streaming path
- #1508 [G12] grep -o with multiple patterns prints overlapping pieces instead of leftmost-longest
- #1509 [G18] grep count options above INT_MAX rejected instead of ceilinged (shared parser INT_TYPE)
- #1510 [G19] grep missing-pattern diagnostic shape (usage-text plumbing)
- #1515 [A5-G13 residual] grep context line numbers are never width-padded like GNU
- #1516 [A5-G17 residual] grep: an invalid --color value makes GNU print help to stdout and exit 0; ours errors
- #1521 grep/diff numeric options: (INT64_MAX, UINT64_MAX] band should clamp like GNU (residual of #1519)
- #1531 grep's default engine is ~73x slower than --no-pcre, and that flag is undocumented
- #1722 [grep] egrep/fgrep print the obsolescent warning on every call; GNU 3.11 prints none
- #1723 [grep] `grep x ''` reports 'Is a directory'; GNU reports 'No such file or directory'

#### hexdump (1)

- #1522 Text-mode narrow-ctor operand readers (dircolors, hexdump -f, hostname -F) share the #342 filename class

#### hostid (1)

- #1802 hostid: -h must be an invalid option (rc 1), like -v/-V — ho12 sibling gap

#### hostname (1)

- #1526 hostname: -F is advertised in help, rejected by the parser, and its read branch is dead code

#### join (1)

- #1713 join -z still splits newline-terminated input (residual #1008)

#### ln (3)

- #1609 [ln] create_symlink absolutizes the link TARGET
- #1651 [ln] -i/-f 顺序未遵循 last-wins：-i -f 仍提示并拒绝
- #1675 [ln] -b 与 -i 同用时提示顺序与 GNU 不符（未提示直接备份）

#### locale (1)

- #1549 locale 值模型重做（跟踪单）：以 locale-database 模拟层替代 keyword_value() 值表

#### ls (15)

- #1396 [perf] unsigned applets pay a per-spawn AV scan on security-software machines: git 20ms vs ls/which 0.9s (warm)
- #1504 ls: COLUMNS env var ignored when stdout is not a terminal (GNU uses it as the width fallback)
- #1536 [ls] COLUMNS face merged via #1534 diverges from GNU in five recorded ways
- #1542 ls: grid takes 2 columns at exact width where GNU takes 1 (<= vs strict <)
- #1543 [ls] grid column fit accepts an exact-fit layout (total == width) where GNU calculate_columns requires strict <
- #1572 [compat] ls/stat 对裸名缺 .exe 后缀透明：引擎 test/exec 已透明，同一文件多种答案（niubash#993 §3 stat 家族合并建议）
- #1639 [ls] -l 符号链接行缺 ` -> target`，链接 size 恒为 0
- #1640 [ls] -L 无法解引用符号链接：文件/目录链接均报 cannot access，rc=2
- #1641 [ls] 列填充偏差：-s 大小列不右对齐；-x/--format=across 列距多 1 空格、窄宽度少一列
- #1642 [ls] --group-directories-first 未把指向目录的符号链接归入目录组
- #1643 [ls] -Z 直接报 not supported 并 rc=1（GNU 非 SELinux 环境输出 '?' 且 rc=0）
- #1644 [ls/du] --si 未生效：仍按 1024 计算并输出大写 K（GNU 1000 进制、小写 k）
- #1645 [ls] 非法 --sort 值退出码 2 且候选表含 name/type（GNU rc=1，候选表不同）
- #1646 [ls] 引用风格差异：-b 不转义空格/非 ASCII；--quoting-style=shell 给 bak~ 多加引号并用 '\'' 转撇号
- #1777 [compat] 权限模型不自洽：ls -l 恒 777、stat 不认可执行扩展、find/test 已按 0755 判定 —— 需统一为单一 mode 值模型（niubash#993 §3 收尾，#1572 姊妹面）

#### mv (2)

- #374 [candidate] mv: minorbug(mv): when -m is \x01 it do not quote it like gnu (uutils#13834)
- #1649 [mv] 目录覆盖普通文件时静默替换整个文件（GNU 拒绝，rc=1）

#### printf (1)

- #471 [wording] bug(printf): big hex values, lead to mismatch in outputs last two digits when paired with rounding (uutils#13867)

#### realpath (1)

- #1783 Unify realpath/readlink -f/pwd on the shell display spelling (niubash#993 §7)

#### rm (2)

- #1650 [rm] 空操作数 '' 被当成缺操作数（GNU 报 cannot remove ''）
- #1672 [native_path] 空操作数经 to_extended_path 被绝对化成 CWD（共享层隐患，rm 面已坐实 #1650）

#### shred (1)

- #917 [wording] shred should treat - as standard output (uutils#12288)

#### sort (1)

- #1812 rust2 sort: --debug accepted but emits no GNU key annotation or ordering diagnostics

#### split (3)

- #289 [candidate] split:  invalid number of chunks: '18446744073709551616' (uutils#10389)
- #1524 split numeric overflow deaths miss GNU's ': Numerical result out of range' suffix (residual of #289)
- #1711 split: -a overflow diagnostic drops the argument and ERANGE suffix (residual #1524)

#### stat (6)

- #1611 [stat] %s for a symlink reports 0 instead of the target-name length
- #1652 [stat] -L 对符号链接报 ENOENT（GNU 解引用并输出目标信息）
- #1653 [stat] '-' 操作数不支持（回归 #1089）
- #1654 [stat] %N/默认头缺 ` -> target`，符号链接 %s 为 0（回归 #1058/#1611）
- #1655 [stat] TZ 环境变量被忽略：时间恒为本地 +0800
- #1787 stat %F: 'regular empty file' vs 'regular file' — audit ruling (niubash#993 S9)

#### tail (3)

- #1513 [T1/SH1] bare tail --follow fails 'ambiguous argument' — shared parser collapses bare vs empty OptionalString
- #1637 tail follow unit test hangs on non-Windows: sys::Pid::dead() stub always returns false and the test is not cfg-gated
- #1638 tail/sys.rs FFI redeclarations conflict with du.rs/who.rs signatures (-D warnings hygiene)

#### timeout (1)

- #1587 timeout: non-PE targets exit 126 with an empty stderr (no diagnostic)

#### touch (3)

- #1704 touch: "-a -m" together drops the atime update
- #1705 touch -d/-t date grammar residual: bare fortnight, a fortnight, EST, leap second, year 0000 rejected
- #1706 touch: empty operand '' is treated as a missing operand

#### tr (1)

- #1512 [R2] tr accepts a class/repeat construct as a range endpoint

#### uniq (1)

- #1523 uniq counts: GNU clamps past UINT64_MAX, WinuxCmd parse-errors (residual of #1519)

#### wpm (2)

- #1535 [wpm] shim 布局非 adapter 命令硬链接 payload：带私有 DLL 的包在 bin/ 启动 0xC0000135
- #1537 [wpm] shim 布局目录级映射安装不写 shims.map 注册：mingw 18 条命令装完即哑

#### CI & tests (8)

- #1602 [ci] no workflow runs `cargo test` or `run-gate.sh` — Rust unit tests and gate rows never execute in CI
- #1604 [ci] cargo test and run-gate.sh are never executed by any CI job
- #1607 [test] canon dangling test asserts on its own scratch-dir name
- #1608 [test] chown from_filter assumes Administrators never owns the file
- #1610 [test] nice no-command test assumes the test process runs at Normal priority
- #1616 [ci] run-gate.sh is never executed by any CI job
- #1692 [CI] rust2-gate 在 main 上失败：GNU 侧零输出（81× g_rc=MISSING）
- #1761 [test] W 波接线后的陈旧 C++ pin 家族：mktemp/find/dir/cp-symlink 共 10 例在 main 上持续红

#### Audits & tracking (2)

- #1462 逐命令对照 Oracle 源码审计：全命令面行为契约核验与修复（用户 2026-10-31 令）
- #1517 [实验 Q4] WinuxCmd 镜像关闭 193 条的分层抽验（win 侧需 1.5 天运行时复核）

#### Cross-cutting & other (17)

- #1487 [ffi] winuxcore.dll 产品路径实证：调用不应用 shell 重定向（数据丢失）+ dispatch 期不轮询取消 + 出货认领面为空（niubash#727 门①③ 皆红）
- #1488 [2.0 长线] 命令库化：显式 IO 的库形态命令集（Rust 重写候选）与机械替换路线
- #1519 [G18 后续] 共享选项解析器缺无符号路径：(INT64_MAX, UINT64_MAX] 对 uintmax 类选项仍解析失败
- #1552 arm64 full 构建 LNK2001：rust2_bridge 引用 winuxcmd_abi_version/winuxcmd_run/winuxcmd_free_buf 未解析
- #1573 argopt: --help/--version 之后的未知选项未按 getopt_long 短路（GNU 先出帮助 rc 0）
- #1581 dispatcher: --help/--version 拦截扫描不按 argv 顺序终结（先出现的非法选项被后面的 --help 覆盖；--help --version 出顶层 banner）
- #1590 rust2/gate/run-gate.sh is a syntax error on master (missing done, POSIX_MODE guard dropped)
- #1595 childproc: shebang interpreter that is itself a script gets a duplicated argv token
- #1714 dispatcher: -V is intercepted as --version for every applet; GNU coreutils rejects -V
- #1726 [native_path] empty operand still absolutized to CWD via to_extended_path (shared layer; stat-only fix #1725)
- #1753 dead HashAlgorithm::Crc32b remains in src/utils/digest.cppm after #1747
- #1758 [bug] i18n-drift CI gate crashes in i18n_rust.py tokenizer on winuxcmd-driver/src/main.rs — gate permanently red, real drift unchecked
- #1767 [gate] GNU 9.4 首次诚实打分行清零：六分片分歧行清单（distro pin 后暴露）
- #1769 [bug] 1.x C++ tmp_base_w 的 /tmp 解析在 Git Bash 父进程下循环映射（TEMP=/tmp → /tmp）
- #1779 Synthesize /dev/zero, /dev/random, /dev/urandom, /dev/full for all tools (niubash#993 §5)
- #1785 ps: Git-Bash-compatible listing face + -W/--windows (WINPID column) (niubash#993 S5)
- #1791 mvn via junction reports SDKMAN-canonical Maven home — mechanism is rubash spawn canonicalization (niubash#993 S11)

## [2.0.0] - unreleased (WP-R draft, 2026-11-14)

> Draft for captain review. The wiring waves that land between this snapshot
> and the tag change the per-command counts; refresh them from
> `DOCS/2.0-inventory.tsv` and the release gate run before publishing.

**中文摘要**：2.0 把命令核心换成库形态 Rust（显式注入 IO、显式环境/cwd、
返回状态码、静态链接进同一个 exe），命令集/帮助面/edition/WPM 不变；
退役 `echo -u/-r`、`fmt -m/-P/-x/-X/-T`、`fold -c`、`numfmt
--unit-separator/-M/-l` 等 1.x 私有拼写；修正 `ln -s`、`stat -c %C`、
`rmdir -p`、`touch -d/-t`、digest 操作数、`expand/-4,8`、`seq` 精度等
记录在案的 1.x 偏差。逐命令差异见 `DOCS/2.0-MIGRATION.md`。

### Added

- **Library-form command core (rust2)**: commands are now plain functions
  (`run(args, &mut Io, &Ctx) -> CmdResult`) with explicitly injected IO,
  explicit cwd/env, no process-global mutable state, and a returned status
  instead of `exit()`. The staticlib is folded into `winuxcmd.exe` by the
  same MSVC link (one image, one CRT); there is no separate runtime and no
  C++ fallback body. 50 applets are wired at this snapshot, 32 more have a
  green differential gate and wait for a wiring wave (`DOCS/2.0-inventory.tsv`).
- **`winux-regex`**: a std-only BRE/ERE engine (GNU extensions,
  backreferences, POSIX leftmost-longest, glibc capture/empty-iteration
  rules) shared by the Rust side; `grep -P` keeps the existing pinned PCRE2
  face (`DOCS/2.0-regex-engine-decision.md`).
- **Streaming stdin ABI v2**: `winuxcmd_run_stream` adds a pull callback so
  a command can read stdin incrementally without a whole-buffer copy; host
  stop maps to GNU's 124, host read failure to the command's own status.
  `b2sum`, `sha224sum`, `sha384sum` and `tac` route through it; segmented
  feeding is byte-identical to the v1 buffer path.
- **Rust I18N seam**: `tr!` gives every runtime message a stable key, an
  English fallback, named placeholders and a never-panicking fallback on a
  broken/partial catalog; translations are injected per invocation through
  the host, and the zh-CN catalog is published from the separate
  `unixwin/winuxcmd-i18n` repository.
- **Gate/QC tooling**: three-way differential gate (Rust driver / GNU WSL
  oracle / 1.x exe), generated case tables, a note registry, and QC audits
  for note rows, win rows, help surfaces, POSIX gaps and duplicate cases.

### Changed

- **`sort`** is a GNU `sort.c` port: accepts `+POS1`/`-POS2`, `-S100k` and
  `-y100`; 64 MiB plain sort measured 12.0x faster than the 1.x C++ sort on
  NTFS (2.1x with `-n`); `-R` is deterministic (FNV-1a order) by design.
- **`seq`** uses an exact fixed-point path: no f64 drift past 17 significant
  digits and no non-terminating sub-ulp steps; error output no longer
  appends a spurious `Try 'seq --help'`.
- **`numfmt --field`** preserves the original field width (aligned columns).
- **`expand`/`unexpand`** accept GNU's obsolescent digit/comma lists
  (`-4,8`); **`sort`** accepts the traditional key forms; **`hostid`/`users`**
  accept `-h`; **`ln -s`** creates real symlinks through
  `ALLOW_UNPRIVILEGED_CREATE` without absolutizing the target.
- **Digest and `rev` operands are literal**: the product no longer
  glob-expands operands (the shell does, as with GNU); `rev -h/-V` prints
  the util-linux text instead of a parse error.
- **`readlink -f/-e/-m`** print `/`-separated canonical names; **`rmdir -p`**
  no longer appends a trailing slash; **`tee`** uses GNU's unquoted
  open-failure name; **`touch`** accepts the space-separated `-d` form and
  rejects the 1.x `-t .99` stamp.
- **`stat`** returns 0 for `-c %C` and follows GNU's format-slot last-wins
  and escape rules; **`ln -i`** decline returns 1.

### Removed

- **`echo -u`/`--upper`** and **`echo -r`/`--repeat`**: GNU `echo.c` treats
  them as data; 2.0 prints them as data (rc 0) instead of applying an
  extension or rejecting the int value (#1621).
- **`fmt -m/--preserve-headers`, `-P/--skip-prefix`, `-x/--exact-prefix`,
  `-X/--exact-skip-prefix`, `-T/--tab-width`**: not GNU fmt options; 2.0
  follows GNU's invalid-option path.
- **`fold -c`/`--characters`**: not a POSIX/GNU fold option.
- **`numfmt --unit-separator`, `-M`, `-l`**, and the `Z/Y/R/Q` input
  suffixes as accepted by 1.x: GNU 9.4 rejects them.
- **PCRE2 SDK tree from release payloads** (1.2.0 change, still in effect):
  archives carry runtime `usr/bin` plus docs only.

### Fixed

- Corrected 1.x behaviors recorded as `r=c:no` in the gate ledger: GNU
  quoting in digest errors; digest/`rev` literal operands; `expand`/
  `unexpand` comma lists; `tee` diagnostics; `rmdir -p`; `touch -d/-t`;
  `ln -i`/`-s`; `stat -c %C`; `false --help` status; `seq` diagnostics and
  decimal stepping; `numfmt` field padding; `xargs`' 26 quoting/EOF/batch
  divergences (library side).
- The full list is in `DOCS/2.0-MIGRATION.md` §5 with per-row evidence.

### Platform

- Documented Windows subsets unchanged: NTFS mode bits (owner-write ↔
  read-only attribute), ownership via `SetNamedSecurityInfoW` where the OS
  grants `WRITE_OWNER`, `df` inode columns 0/`-`, SELinux capability
  probes, the `!<fifo>` named-pipe bridge, and symlink creation requiring
  Developer Mode or elevation where the OS refuses.
- Open `compat-gap` issues at this snapshot (#1639–#1657, #1670, #1672,
  #1675) are 1.x file-operation bugs tracked for the Rust rewrites, not
  2.0 regressions.

## [1.2.1] - 2026-11-02

### Fixed

- **sed nested-quantifier hang (#1495)**: the `portable_regex` engine's
  `collect_repeat` enumerated every parse of a repetition recursively with no
  memoization, so a nested quantifier such as `s/^\(.*\)*$/X/` over a 32-char
  line split it into every ordered chunk decomposition (exponential). Repeat
  exploration is now memoized, and nested quantifiers no longer backtrack
  catastrophically (Refs rubash#2481).
- **sed POSIX subexpression capture rules (#1496)**: capture groups were
  numbered in closing order instead of the opening order POSIX.1-2017 XBD 9.1
  prescribes (glibc numbers by the opening delimiter), and empty loop
  iterations were discarded instead of being counted toward `\{m,n\}` lower
  bounds. Both are fixed in `src/utils/regex.cppm`; `s/^\(\(x\)*\)*$/[\1|[\2]]/`
  over `xxxx` now matches GNU sed (`[xxxx|[x]]`).
- **readlink `/` separators and unprivileged `ln -s` (#1491)**:
  `readlink -f/-e/-m` now print `/`-separated canonical names (GNU
  `canonicalize_filename_mode` assembles them with `/` by construction); the
  drive spelling the resolver chose is kept, and the no-mode form still prints
  the stored target verbatim. `ln -s` now tries `CreateSymbolicLinkW` with
  `SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE` first, so Developer Mode
  creates real symlinks without elevation; the silent copy downgrade stays
  opt-in (GNU `ln` has no downgrade to mirror).
- **wpm `--force` shims.map refresh and local MSVC build break (#1492,
  #1497)**: `wpm --force` now refreshes the stale shims.map entries reported by
  #1492, and the missing `<ctime>` / `<string_view>` includes that broke
  local MSVC 14.51 source builds are added.
- **FIFO marker read-side bridge (#1493)**: reader applets that opened
  operands through a raw `std::ifstream` bypassed the `!<fifo>` marker bridge
  and read the marker bytes as content; those operand opens now route through
  `file_io::open_binary_file`, so `od -c p` and friends rendezvous with the
  writer like the shared readers do.

## [1.2.0] - 2026-11-01

### Changed

- **edition split (default vs full, #1438)**: the default edition no longer
  materializes entry links for `[`, `env`, `false`, `kill`, `test`, `time`,
  `true` — commands whose user-facing semantics the host shell's builtins
  define. The commands stay fully implemented and dispatchable through the
  multicall binary (`winuxcmd kill ...`); `echo`, `printf`, `pwd` keep their
  entries. A `wpm links rebuild` on a default-edition install also sweeps
  stale hardlinks of these names left by a 1.1.x install. The name list is
  defined once in the `winux_edition` namespace of
  `src/core/dispatcher.cppm`; `WINUXCMD_PACKAGE_EDITION=full`
  builds the full edition, which materializes all 178 entries under the
  `-full` asset names (`WinuxCmd-<version>-win-<arch>-full.*`) and is not
  distributed through wpm.

### Removed

- **PCRE2 SDK tree from release payloads**: PCRE2's unconditional install
  rules shipped headers, static import libs, CMake/pkgconfig metadata, man
  pages and HTML docs (~7.8 MB) inside every standalone archive and the
  installer stage. The runtime-only strip runs in the install tree now, so
  archives carry `usr/bin` plus the project docs and nothing else (#1438).

## [1.1.20] - 2026-10-22

### Fixed

- **bare drive-root operands** (`ls /e`, `cp /e ...`, every applet that
  touches the filesystem outside the shared `native_path` boundary): a bare
  MSYS drive root (`/e`, `/e/`) bypassed the drive-dialect recognizer and
  decayed to a cwd-drive-relative path, so resolution depended on the
  caller's drive. Glob expansion, digest open-failure probes, `mktemp` and
  the classification probes of head/tail/sort/nl/fmt/fold/comm/join/paste/
  cut and the *sum family now run on the resolved spelling; `df` keeps the
  operand spelling for diagnostics. `sort -T` normalizes the dialect hint at
  temp-dir construction and at chunk cleanup, so spill chunks no longer leak
  onto the hinted drive root (#1230).
- **env --file/-f**: the operand was opened with a raw `ifstream`, so MSYS
  drive-dialect spellings (`/e/...`) decayed to a cwd-relative path and
  missed the named file. `read_env_file` resolves the operand once through
  `normalize_api_operand`; the directory-classification probe runs on the
  native spelling while diagnostics keep the caller's text (#1275).
- **csplit -f/--prefix**: same family — the output-operand prefix reached
  `fopen` unfolded, so `/e/prefix-` created `prefix-00` on the cwd drive.
  The prefix folds through the shared boundary before any creation
  (#1276).
- **build**: the unity build matched command sources with
  `ABS_SOURCE_FILE MATCHES "${COMMANDS_DIR}.*"`, building the regex from a
  literal path. On checkouts under paths containing regex metacharacters
  (e.g. `D:\code\C++Files\...`) the pattern cannot compile and configure
  aborts with "Regular expression ... cannot compile". The metacharacters
  are escaped before the match (#1281).

### Added

- **`--help` footer**: every applet's `--help` output now ends with the
  unixwin.dev portal link, so the documentation surface is reachable from
  the binary itself (#1273). The README and the guides link the portal too
  (#1271).

## [1.1.19] - 2026-10-21

### Fixed

- **chgrp / chown**: #1249 CR follow-ups (#1262). `//e/..`-class operands
  (the POSIX two-slash rule keeps them rooted at `//e`, never `/`) now
  report `cannot access '//e/..': No such file or directory` from both
  commands - chown printed the Win32 invalid-name text where chgrp and
  the MSYS oracle print ENOENT. `chgrp -R` propagates a failing
  descendant through `process_directory` like chown's
  `process_recursive` does, instead of still exiting 0. The operand
  spelling convention is now documented in DOCS/gnu-coreutils: messages
  quote the operand verbatim, so `///` prints as `///` where MSYS shows
  `/` after its own argv-layer collapse (same refusal, display-only
  divergence).
- **opt/ payload argv adapter (gawk CRLF)**: `usr\bin\<cmd>` shims and the
  `winuxcmd <cmd>`/`<cmd>.exe` forwarding path now splice a fixed argv
  prefix ahead of the forwarded arguments for commands that need one. The
  only current entry is `awk`/`gawk` -> `-v BINMODE=3`: the bundled
  ezwinports gawk is a text-mode mingw build whose CRT rewrote every `\n`
  as `\r\n` on write and folded `\r\n` into `\n` on read, while every
  winuxcmd applet does binary stdio (unixwin/niubash#467). That build
  carries gawk's BINMODE feature but ignores the `BINMODE` environment
  variable, so the command-line switch is the only lever; splicing it
  first keeps a user's own `-v BINMODE=...` authoritative (later
  assignments win). The `bin\<cmd>` PATH-entry link for adapted commands
  now hardlinks a forwarder (`winuxcmd-shim.exe`, or `winuxcmd.exe` on an
  installation that predates it) instead of the payload itself, and both
  forwarders probe the installation root at the `bin\` depth as well as
  the canonical `usr\bin\` one.
- **`winuxcmd <verb>` forwarding**: `winuxcmd <name> args` forwarded the
  verb itself as the payload's first argument, so `winuxcmd gawk '{print}'`
  failed with "cannot open file '{print $1}'" and every `layout: shim`
  payload reached through the verb form saw a corrupted argv. The verb
  token is now skipped when the forwarded command line is rebuilt.

## [1.1.18] - 2026-10-20

### Fixed

- **winuxcmd-shim**: `winuxcmd-shim.exe` previously gated child creation
  flags on `GetConsoleMode(GetStdHandle(...))` and passed
  `DETACHED_PROCESS` whenever stdio was redirected (`python - <<'EOF'`,
  pipes, agent runs). That stripped the inherited console
  (`GetConsoleCP() == 0` in the payload), causing every console-subsystem
  grandchild (`python` -> `git.exe`, `node` -> child tools) to allocate a
  fresh `conhost.exe` and flash a visible console window on the desktop
  (unixwin/niubash#466). The shim now releases only a sole-owned *visible*
  auto-allocated console (`IsWindowVisible` + `GetConsoleProcessList == 1`)
  when stdio is non-console, keeps any inherited or hidden console
  (`GetConsoleCP() != 0` -> `flags = 0`), and uses `CREATE_NO_WINDOW`
  (never `DETACHED_PROCESS`) when `GetConsoleCP() == 0`.
- **mkfifo / mknod**: FIFO/device-node path operands resolved against the
  cwd drive (#1235, #1230 sweep). The raw `/e/p` spelling reached the
  existence probe and `create_winux_fifo_w`, and Win32 roots a leading `/e`
  on the CURRENT drive, so from a `C:` cwd `mkfifo /e/p` probed
  `<cwd>:\e\p` (ENOENT for a real `E:\p`) and would have landed the marker
  beside the cwd; `mknod /e p` from a `D:` cwd really created a `D:\e`
  marker file. Operands now fold once through the shared
  `make_api_path_operand` boundary before any filesystem call;
  `/cygdrive/e`, `/mnt/e` and bare `/e` (which now reports "File exists"
  like MSYS) share the fold, and messages keep the operand spelling as
  typed.
- **chgrp / chown / chcon**: `--reference` and target file operands
  resolved against the cwd drive (#1241, same sweep). An unfolded
  `/e/...` spelling made `GetFileAttributesW` /
  `GetNamedSecurityInfoW` / the `WRITE_OWNER` open answer for
  `<cwd>:\e\...`, so existing `E:` files were reported as missing from
  any other cwd, `chgrp -R --preserve-root /e` missed the failsafe and
  descended into `<cwd>:\e`, and chown/chcon globs enumerated the wrong
  drive. Security lookups, attribute probes, the recursive walks and the
  glob pattern all fold through the shared boundary first (children
  re-fold from their display spelling, chmod `-R` precedent); error text
  keeps the user's spelling. The preserve-root failsafe gained the same
  fold, plus direct root matches for the spellings the operand layer
  collapses onto `/`: all-separator forms (`//`, `///` - a verbatim
  `GetFullPathNameW("//")` answers for an UNC-ish name, which let
  `chown -R --preserve-root X //` bypass the check and really walk the
  shell root) and lexically collapsing forms (`/e/..`, `/tmp/..`), the
  latter with the `(same as '/')` suffix MSYS prints; `//e/..` keeps the
  POSIX two-slash rule and resolves against `//e` like MSYS.
- **date**: `date -r FILE` / `--reference=FILE` probed the operand the
  same way - the raw spelling went straight to `GetFileAttributesExW`,
  so `/e/Data/ref` and its `/cygdrive/e`, `/mnt/e` spellings reported
  "failed to get modification time" from a foreign cwd for a file that
  exists on the operand's drive (#1256, same sweep; the `-f DATEFILE`
  open was fixed in #1239, this is that family's second read point in
  date). The operand folds once through the shared
  `normalize_api_operand` boundary before the attribute probe; the
  failure message keeps quoting the operand exactly as typed, like MSYS.

## [1.1.17] - 2026-10-19

### Added

- **wpm**: a package entry can be an alias for another one (`alias_of`), so one
  tool has one name - `wpm install git` installs `niugit` and says so, with a
  depth bound, a cycle detector and a clear error when the target is missing.
  `wpm info` shows the forwarding; `wpm list` labels such an entry `alias`.
- **wpm**: a `layout: shim` command's payload is resolved from the artifact's
  `files` mapping when it is not at the `opt/<pkg>/<command>.exe` convention, so
  a payload that has to keep its own directory layout (an executable beside its
  resource directories) gets a shim that can find it.

### Fixed

- **shred**: `shred /e/Data/secret` from a `C:` cwd handed the raw "/e/..."
  text to CreateFileW, and Win32 resolved a leading `/e` against the
  CURRENT drive (#1240). For the only data-destroying command in the
  toolset that misparse was doubly dangerous: when a shadow `C:\e\...`
  happened to exist, shred silently overwrote THAT file and exited 0 -
  the requested E:\ target stayed intact, i.e. a false success over the
  wrong victim; when no shadow existed, a perfectly good E:\ file was
  reported "cannot open". Every operand now folds through the shared
  `make_api_path_operand` boundary before the overwrite, the `--force`
  retry, the native-glob pass (a `/e/*.log` pattern expands against the
  operand drive) and the `-u`/`--remove` unlink, and the Win32 calls use
  the extended form like the other post-#1233 commands. Messages keep
  printing the operand spelling as typed; `/cygdrive/e`, `/mnt/e` and
  Windows-form spellings share the fold, and a missing operand still
  fails with rc 1 like MSYS.
- **mkdir**: `mkdir -p /e/Data` from a `C:` cwd really created a shadow
  `C:\e\Data` tree - the one audited misparse that writes to the wrong
  place (#1233, found by the #1230 sweep). Win32 resolves a leading `/e`
  against the CURRENT drive, so the raw operand reached
  CreateDirectoryW / `create_directories` rooted on the wrong volume, an
  existing `E:\Data` reported ENOENT instead of "File exists", and `-m` /
  `-v` answered for the shadow path. Every operand now folds through the
  shared `normalize_api_operand` boundary once on entry to
  `create_directory` (and in the `-m`/existence helpers) before any
  filesystem call; GNU-style messages keep printing what the user typed,
  like MSYS does. `/cygdrive/e`, `/mnt/e` and bare `/e` spellings all
  share the fold, and `mkdir -p /e` (bare drive root) is a silent no-op
  instead of creating `<cwd>:\e`.
- **ln**: `/e/...` link operands resolved against the cwd drive (#1234,
  same sweep). `std::filesystem::absolute`/`GetFileAttributesW`/
  `FindFirstFileW`/`CreateHardLinkW`/`CreateSymbolicLinkW` all rooted a
  raw `/e/Data` spelling on the current drive, so the hard-link source
  probe failed with "failed to access", `-t DIR` rejected a real
  directory, and a privileged `ln -s` wrote the link beside the cwd
  instead of on the operand's drive. Sources and targets fold through
  `normalize_api_operand` once per job (and in the directory-detection
  probes) before any Win32 call; create/removal error text quotes the
  operand spelling as typed. Messages and link text stay verbatim; only
  the API-facing path is folded.
- **ldd**: `/e/x.exe`, `/cygdrive/e/x.exe` and `/mnt/e/x.exe` operands were
  handed as raw text to a bare `std::ifstream`, and the CRT resolves a
  leading `/e` against the CURRENT drive - from a foreign cwd every POSIX
  spelling reported `cannot open` for a file that exists on the operand's
  drive, while MSYS ldd opens the same spelling from anywhere (#1238,
  found by the #1230 sweep). The operand now folds once through the shared
  `normalize_api_operand` boundary at `load_file`, the single point every
  caller opens through (covering the default, `--name` and `--unused`
  paths); error messages keep quoting the operand exactly as typed.
- **date**: `date -f DATEFILE` opened the file the same way, so
  `/e/Data/dates.txt` and its `/cygdrive/e`, `/mnt/e` spellings reported
  `No such file or directory` from a foreign cwd, and the directory probe
  that produces the "Is a directory" report ran against the shadow path
  too (#1239, same sweep). The `-f` operand folds through the shared
  `normalize_api_operand` boundary before the `is_directory` probe and
  the open; the open-failure messages keep printing the operand as the
  user typed it. Bare `/e` (drive root) now correctly reports
  "read error: Is a directory" instead of ENOENT.

### Added

- **native path**: `/mnt/X/...` operands resolve like `/X/...` and `X:\...` -
  the WSL interop spelling (#1172). WSL mounts the Windows drives under
  `/mnt`, and that spelling reached argv verbatim whenever a tool was invoked
  directly (PowerShell, cmd, a scheduler, an agent) rather than through
  rubash, whose argv funnel already pre-translates the form for every child
  (rubash#444, rubash#592). `normalize_api_operand_w` now folds `/mnt/X` to
  the MSYS `/X` spelling before the drive branch, so a single drive-letter
  arm keeps owning every POSIX drive form. The accepted shape matches
  rubash's `windows_mnt_drive_argument` byte-for-byte: a lowercase `mnt`
  literal, a drive letter of either case, exactly `/mnt/X` or `/mnt/X/...`.
  Bare `/mnt` (the WSL root) and non-drive children (`/mnt/data`,
  `/mnt/cfoo`, `/mnt/123`) stay verbatim, `/mnt/cygdrive/d` cannot fold
  twice, and the existing verbatim classes (`/cygdrive/*`, `/dev/*`, bare
  `/`, `/X...` switches) are untouched. Every tool on the shared operand
  boundary (ls, du, sed, cp, ...) picks the form up at once; under a
  configured shell root the resolution is unchanged, since the niubash#346
  shell-ns arm already mapped this exact shape.
- **realpath/readlink/stat**: the shared resolver behind `realpath`,
  `readlink -f/-e/-m` and `stat -L` folded only the single-letter drive
  form, so `/cygdrive/e/...` and `/mnt/e/...` stranded on the current drive
  (or, with a shell root configured, mapped under the shell tree) while the
  same spelling folded correctly for stat/test -f at the argv boundary -
  "test -f said yes, realpath said no" for one and the same operand
  (#1246, the #850 family, confirmed by the #1245 review). The resolver now
  runs the cygdrive (#1145) and /mnt (#1172) prefix folds before the
  single-letter rule, in the exact order the argv boundary does, so every
  command answers one spelling identically; a folded prefix operand is
  native-dialect input and is never re-expressed as a shell-namespace path.
  stat itself routes its operand through the shared argv boundary since
  #1245, which also made shell-namespace spellings (`stat /usr/bin` under a
  configured shell root) resolve like ls and readlink -f instead of
  reporting ENOENT.
- **look**: a dictionary ending in a final newline carried a phantom empty
  entry at the END of the sorted line array, and the binary search's
  midpoint could land on it - an empty string sorts before every key - so
  lower_bound jumped past the last real word and `look -f delt` printed
  nothing for a dictionary ending "…charlie\ndelta\n" (#1251). The final
  newline at EOF no longer synthesizes an entry (matching util-linux look,
  which also treats a lone "\n" file as exactly one empty entry); empty
  lines in the middle of the dictionary keep working as real entries.
- **tree**: the `-o` output operand did not fold through the shared
  `normalize_api_operand` boundary, so `tree -o /e/probe/out.txt` from a
  foreign cwd opened a shadow `C:\e\probe\out.txt` on the cwd's drive - or
  failed to open at all - instead of writing on the named drive (#1254,
  the write-side follow-up to #1236). The output operand folds once like
  the root operand; the open-failure message keeps quoting the spelling as
  typed.

## [1.1.16] - 2026-10-19

### Fixed

- **mkdir / ln**: POSIX drive-dialect operands (`/e/...`, `/cygdrive/e/...`)
  reached creation and removal folded onto the cwd drive, so `mkdir /e/d`
  from a `C:` cwd created `C:\e\d`. Both commands fold operands through the
  shared boundary before any Win32 call; `ln` also quotes the operand
  spelling in `-f` removal failures, and `canonicalize_path_w` folds the
  dialect so `realpath`/`readlink -f` agree (#1231, #1233, #1234).

## [1.1.15] - 2026-10-19

### Added

- **native_path**: `/mnt/X` WSL-interop drive operands resolve like `/e`
  and `/cygdrive/e` (with a required separator, so `/mnt` itself stays a
  directory) (#1172). The release archive ships the package shim and maps
  it; indexing refuses files the archive lacks.

### Fixed

- **echo, text tools, xxd, *sum**: octal `\0nnn` escapes, CRLF CR
  retention, and `xxd -p` wrapping gained the text-marker treatment
  (#1203, #1204, #1205).
- **wpm**: the shim forwarder is delivered and migrated across the wpm
  lifecycle (#1207), and an update keeps **two** rollback copies
  (#1206, #1208).

## [1.1.14] - 2026-10-17

### Added

- **wpm**: `wpm links verify` reports, by path, every command link that does not
  run the installed `winuxcmd.exe` - the diagnosis that was missing while a
  stale link could keep one command on an older build for hours without a word.
- **wpm**: `winuxcmd-shim.exe`, a small forwarder behind `layout: shim`
  packages. `usr\bin\python.exe` and its siblings used to be a hardlink to an
  older `winuxcmd.exe` whose only job was to spawn `opt\<pkg>\<command>.exe`,
  so every `python`/`node`/`curl`/`ssh` call paid a whole WinuxCmd startup; the
  dispatch hop drops from a measured 24.5 ms to 12.1 ms. An installation without
  the forwarder keeps the previous behaviour, and `wpm links rebuild --force`
  (which activation already runs) switches existing installs over.

### Fixed

- **wpm**: `wpm update winuxcmd` no longer leaves a command link on the previous
  image silently. A link that cannot be deleted is parked and replaced, the
  failing link is named, the links are verified after the swap and relinked
  once, and the detached update helper writes its output to
  `.wpm\logs\self-update-<stamp>-<pid>.log` (newest three kept) instead of
  discarding it.
- **wpm**: the self-update keeps the newest two rollback copies of
  `winuxcmd.exe` and prunes older ones - one machine had accumulated 61.8 MB -
  and `wpm clean backup` (and `clean all`) reclaims them.

## [1.1.13] - 2026-10-17

### Fixed

- **wpm**: a package upgrade now replaces files that a running program holds
  open, instead of failing halfway. 1.1.12 refused up front when it *thought* a
  destination could not be replaced, but the probe it used — opening the name
  with `DELETE` access — succeeds against a file another process has mapped as
  its image, while the delete and the overwrite that follow both fail with
  Access denied. On a real installation this meant `wpm install niugit --force`
  still failed while git's `fsmonitor--daemon` held
  `libexec/git-core/git.exe`, and it failed *after* the reconcile and the entry
  links had run, leaving the package half-updated.

  Destinations are now **renamed aside** (`<name>.wpm-old-<pid>`) before
  anything is written: a rename is exactly what a mapped image permits, the
  running process keeps its old bytes, and the operation is reversible. If a
  destination cannot even be renamed, the ones already parked are put back and
  the install refuses with the culprit and the processes running from it — so
  an upgrade is either complete or untouched. Once the install commits, the
  parked names are deleted; while the old process still holds them the name
  stays, and `wpm clean` removes it later.
- **wpm**: a superseded path the new version no longer maps is parked the same
  way instead of aborting the upgrade when a live process holds it.
- **wpm**: `wpm clean staging` and `wpm clean all` also remove parked
  `.wpm-old-<pid>` names left by earlier installs.

Verified on a live installation with 28 `fsmonitor--daemon` processes holding
the payload: the forced upgrade succeeds, `usr/bin/git.exe` and `bin/git.exe`
both share the payload inode, and `.wpm/staging` is pruned.

## [1.1.12] - 2026-10-16

### Fixed

- **wpm**: an install is refused **up front** when a destination is held open by
  a running program, instead of failing halfway through. A file held by another
  process cannot be replaced on Windows at all — delete and overwrite both
  return *Access denied* — so the old behaviour could leave a package
  half-updated; an upgrade of niugit was observed with `opt/niugit` on the new
  version while the PATH entry still ran the old one. WPM now probes every
  destination before writing anything, lists the files and the programs running
  from them, and leaves the installation exactly as it was. Close the listed
  programs and retry.
- **wpm**: flat-layout file mappings are copied from the package's **payload**
  rather than the extraction directory, so a mapping that duplicates a path
  already covered by a directory mapping no longer produces a second copy of
  the package and a PATH entry pointing into `.wpm/staging` (the two
  destinations now share one inode). The staging tree is pruned after a
  successful install.

### Added

- **wpm**: every package command gets a PATH entry link at
  `<root>/bin/<cmd>.exe` — a hardlink to the real binary (the payload under
  `opt/<pkg>/` for shim packages, the mapped binary in `usr/bin/` for flat
  ones), never a launcher, so nothing extra runs per invocation. The links are
  recorded in the package receipt and kept in sync by install, update,
  `wpm links rebuild` and uninstall.

## [1.1.11] - 2026-10-16

### Fixed

- **wpm**: `wpm update winuxcmd` swaps the image by unlinking the old name
  and moving the staged binary into place instead of overwriting a
  running/mapped image in place. The in-place write fails with "being used by
  another process" whenever any process holds the file (observed on a live
  install, where the update silently kept the old version), and writing under
  a mapped image is unsafe for the processes already running from it. The
  in-place path remains the fallback when the unlink itself fails.
- **wpm**: installing a package reconciles its own previous install first -
  destinations the new artifact no longer maps are removed and, on a version
  change, files inside still-mapped directories that the new payload dropped
  are pruned. Before, a layout change left inert leftovers behind (the retired
  shim launcher `opt\<pkg>\<cmd>.exe` after a move to `layout: flat`, or a
  stale DLL in a PATH directory from older flat packaging). Only paths
  recorded in the package's own receipt are touched, they must resolve inside
  the root, and the winuxcmd image and the running executable are never
  deleted.
- **wpm**: `outdated` orders versions instead of comparing strings, so a stale
  mirror advertising an older version no longer reports a
  `update available: 2.55.0.5 -> 2.55.0.4` downgrade. The order is the
  dotted-numeric core plus, when present, a Debian-style packaging revision
  (`5.4.1-unixwin2` > `5.4.1-unixwin1` > `5.4.1`) - what a repackaged artifact
  needs, since the upstream version stays and our rebuild gets a revision.
  Vendor spellings (`9.5.0.0p1`, `r42`, ...) keep the conservative "any
  difference is an update" rule.

## [1.1.10] - 2026-10-16

### Added

- **native_path**: normalized API operands now resolve the shell tree — the bare
  `/` and every path below the configured install root, `/tmp`, `/var/tmp`,
  `/home` and the `/mnt/X` WSL drive form — and a shell-namespaced operand's
  canonical result is re-expressed in the POSIX face, so `readlink -f` and
  `realpath` agree with `pwd`. The executable-leaf open order (an existing
  as-spelled path wins, else the `X.exe` sibling) keeps `test -f /usr/bin/seq`
  and `head -1 /usr/bin/seq` consistent while `ls -d` keeps the operand
  spelling. The layer is inert unless a shell root is configured, so standalone
  WinuxCmd keeps its native dialect (unixwin/niubash#346).

## [1.1.9] - 2026-10-16

### Fixed

- **wpm**: installing a payload file over an existing `usr\bin` command name
  now breaks the old WinuxCmd multicall hardlink with POSIX-semantics unlink
  instead of a plain `DeleteFileW`. Every `usr\bin` entry is a link to the
  same on-disk image as the running `wpm.exe`/`winuxcmd.exe`, so the plain
  delete self-locked and failed with `Access denied` ("failed to break
  WinuxCmd hardlink"). Only `layout: flat` packages, whose payload maps the
  real binary onto `usr\bin\<cmd>.exe`, ever reach this path — first hit by
  `wpm install niugit --force` (unixwin/niu-git#8). The same POSIX unlink is
  now used by the stale-link cleanup and alias-replacement paths, which had
  the identical hazard.

## [1.1.8] - 2026-10-15

### Changed

- **wpm**: shim payload resolution checks shallow per-package locations
  (`<pkg>/<cmd>.exe`, plus `bin/`, `libexec/`, `lib/`, `sbin/`, `usr/bin/` at
  depth 1-3, shallowest wins) before falling back to the bounded recursive
  scan, so command-differs-from-package shims (`git` -> `niugit`, `cargo` ->
  `rust`, `clang` -> `llvm`, `nu` -> `nushell`, `nvim` -> `neovim`) no longer
  pay a whole-`opt/` tree walk on every invocation (~15k files). `time git`
  through the shim 212 ms -> 77 ms; a prompt-style git hook batch
  847 ms -> 291 ms; direct-hit shims (`python`, `curl`, `node`) are unchanged
  (unixwin/niu-git#8).

### Fixed

- **ls**: `/` (also spelled `//`, `///`) resolves to the shell root named by
  `__RUBASH_SHELL_ROOT`/`NIU_ROOT`/`WINUXSH_ROOT`/`RUBASH_ROOT` instead of
  enumerating the drive root, independently of the current directory;
  recursive listings keep the logical `/...` headers while lookups and entry
  metadata go through the shell root (unixwin/niubash#346).

## [1.1.7] - 

### Added

- **diff3**: full GNU diffutils 3.10 alignment on the shared diff engine —
  three-way block merge (`make_3way_diff`), default report with GNU's
  odd-one-out section rules, ed scripts (`-A`/`-e`/`-E`/`-3`/`-x`/`-X` with
  `-i` final write), merged output (`-m`, `-L` labels, `-T` initial tab,
  `--strip-trailing-cr`, `--diff-program`), `-` stdin operands and GNU exit
  statuses (0 ok / 1 conflicts / 2 trouble) with byte-verified usage
  diagnostics (issue #1127, P1).
- **sdiff**: rebuilt on `diff --side-by-side` output — GNU's gutter formula,
  `|`/`<`/`>`/`(`/`)` row markers and `/`/`\` separators for rows missing a
  trailing newline; `-l`/`-s`, `-w`/`--tabsize`/`-t`, the ignore-option
  family (`-i`/`-E`/`-Z`/`-b`/`-W`/`-B`/`-I`/`-a`/`--strip-trailing-cr`,
  `-d`/`-H`/`--diff-program`) forwarded into matching only, and `-o` merged
  output that auto-merges non-interactively (overlaps keep the left column)
  per issue #1127, P1.

### Changed

- **winuxcmd**: the bare `winuxcmd` listing groups commands into GNU
  coreutils-style sections (File operations, Text processing, Shell
  utilities, ...) with alphabetical entries and a discovery guide
  (`winuxcmd <command> --help`, `winuxcmd help <command>`,
  `winuxcmd --list-all`, `wpm search`); `winuxcmd --list-all` preserves the
  flat alphabetical listing. When the system locale is non-English and its
  i18n catalog is not installed, one hint line points at the matching WPM
  package (`wpm install winuxcmd-i18n-zh-cn` + `WINUX_LANG`) (#1155).
- **seq**: output is assembled into 64 KiB buffer chunks instead of one
  `WriteFile` per line, and integral first/increment sequences (default
  fixed format, precision 0, no `--format`/`-w`, |operands| <= 2^52) emit
  through a `std::to_chars` fast path like GNU seq.c's integer bypass.
  100k lines, release build: `seq 1 100000` 332 ms -> ~45 ms and
  `seq 1 100000 | wc -l` 903 ms -> ~45 ms (GNU/WSL oracle 7-10 ms; the
  residual is Windows process spawn). The byte stream is unchanged — a
  regression test pins all 588,895 bytes across several flush rounds
  (#1173).
- **diff**: side-by-side output now shares the GNU diffutils `side.c`
  printer with sdiff (identical rows, `(`/`)` remainders, `/`/`\`
  separators, common rows for equal inputs); `-E` expands tabs across the
  whole line for matching, `-B`/`-I` drop ignored hunks and realign their
  lines positionally instead of filtering buffers, and a final line without
  a newline only compares equal to the other side's incomplete last line
  (issue #1127, P1).
- **docs**: the GNU coreutils compatibility records the one deliberate
  Windows deviation around literal-glob operands — NTFS/Win32 forbid `*` in
  file names, so `touch 'x*x'` reports the NTFS error where GNU creates the
  literal file, `touch -c 'x*x'` silently skips like GNU (fixed in #1152),
  and the derived `ls 'x*x'` miss is a consequence of GNU's own creation
  succeeding; the touch test exemption is registered in
  `DOCS/gnu-coreutils/touch.md` and `COMPATIBILITY_MATRIX.md` (#1143, #1167).

### Fixed

- **spawn**: every child-process launch (the xargs/`find -exec`/pipeline
  spawn family) resolves through a shared GNU `execvp`-style resolver —
  bare names search PATH only (no cwd or implicit System32 shadowing, so
  `sort`/`find`/`tree`... pick the GNU-compatible binary the caller put on
  PATH first) and POSIX PATH spellings (`/c/...`, `/cygdrive/c/...`,
  `:`-separated entries) are split and converted before resolution
  (owner-reported, #1169).
- **find**: POSIX drive-form start points (`/c/...`, `/d/...`,
  `/cygdrive/c/...`) now resolve through the same operand boundary as every
  other tool's path operands, matching msys find semantics where the tool's
  own POSIX layer handles the start point. Command-line roots, `-files0-from`
  entries, and the `-files0-from` source operand all go through it (#1170).
- **tests**: the grep junction recursion cases degrade to a SKIP on hosts
  without symlink-creation privilege (error 1314) instead of failing, mirroring
  the `*_or_skip` helper every other unit test file uses (#1168). New tput
  GNU-differential tests pin that every tput path — success, unknown
  capability, missing operand — leaves piped stdin untouched, the contract
  GNU tput is known for (#1166).
- **i18n**: the WPM message catalog resolves at the WinuxCmd install root, so
  localized messages work when `winuxcmd.exe` is invoked through a shim or
  PATH entry outside the install directory (#1151).
- **touch**: GNU-parity handling of unmatched literal-glob operands — names
  that glob to nothing are treated as missing under `-c` (skipped) instead of
  being created verbatim, matching GNU coreutils (#1152).
- **wpm**: interaction-audit fixes (#1156). `wpm outdated` now anchors
  installed versions on install receipts, so it keeps reporting a pending
  update after `wpm index update` instead of flipping to "all up to date"
  while old files are still on disk. `wpm install --json` prints one
  machine-readable payload (statuses `installed`, `already_installed`,
  `would_install`, `not_found`, `not_installable`, `preflight_failed`,
  `download_failed`, `error`) with all human progress routed to stderr, and
  `wpm index update --json` prints a matching payload. `wpm --help` now
  documents the `install` `--force` reinstall/overwrite semantics. Verified
  by measurement: piped `y`/`n` confirmation on `wpm uninstall` stdin (and
  `-y` in any argument position) already behaved correctly on this branch,
  and locked destination files already fail loudly with exit 1 on both
  install and uninstall; regression tests pin all of these behaviors.
- **du**: an operand's trailing separator run collapses to a single slash —
  `du src/` prints `src/` and `src/bin` (never `src//bin`), `du src//` prints
  byte-identically to `du src/`, and `du src` keeps the plain form, matching
  GNU coreutils (#1159).
- **du, sed**: POSIX drive-form operands (`/d/...`, `/cygdrive/d/...`)
  resolve through the shared operand boundary — du used to reject them
  with ENOENT while accepting `D:/...`, and sed could not read them as
  input files, `-i` targets, `-f` script files or the `r`/`w`/`W`
  script-embedded paths. Both now route operands through the same
  boundary grep/wc/head/find already use (the L2 self-parse contract,
  uniformly applied); error messages and the `=`/`F` filename display
  keep the operand text as typed (#1174).
- **wpm**: candidate index sources are the built-in registry plus
  `user_sources` only — a `sources` array declared inside the cached index
  file is no longer merged, so one poisoned fetch can no longer persistently
  inject new download locations; `wpm index update` now records the winning
  source (`last_success_source`) and the SHA-256 of the persisted index
  (`last_index_sha256`) and warns when the index content changes while being
  served from a non-preferred source; the `wpm index update --json` payload
  carries `index_sha256` (#1176).
- **wpm**: the loopback proxy fallback (probing `127.0.0.1:7897/7890/7891/
  7892/7893/10808/10809` after direct failures) is off by default; any
  unprivileged local process could otherwise listen there and serve both
  index and artifacts past the index's own sha256 checks. Opt in via
  `allow_loopback_fallback: true` in `.wpm/config.json`, or configure a
  trusted proxy with `--proxy`/environment variables (#1177).

## [1.1.5] - 2026-10-03

### Fixed — upstream lane wt50 (2026-10-03)

- **yes**: a broken-pipe write death now reports exit status 141 (the
  SIGPIPE emulation other streaming tools use) instead of exit 1, so
  `yes | head -n 3` shows 141 on the producer side exactly like GNU
  coreutils (#1142). Non-pipe write errors keep the fatal exit-1 path.

### Fixed — upstream lane wt48 (2026-10-03)

- **cp**: every stat/open route now goes through the shared API-path
  boundary (`native_path::make_api_path_operand`, the mv/install
  invariant), so POSIX-drive-form operands (`/d/x`, `/cygdrive/d/x`) work
  in any combination with Windows-form operands instead of failing
  `cannot stat ... No such file or directory` at the source-existence,
  destination-directory, `-t`, same-file, symlink, and recursive-child
  gates (#1145, unixwin/niubash#124 Option B). `cp -s` stores the
  dialect-resolved source spelling as link text (a typed `/d/x` link text
  can never resolve on native Windows).
- **ls**: file operands and `-d` directory operands resolve POSIX drive
  forms — `std::filesystem::absolute` used to fold `/d/x` against the
  current drive root (`D:\d\x`) before the boundary could convert it
  (#1145). A bare root operand (`ls /`, `ls -d /`, `ls //`) lists the
  current drive root (the platform's `/` mapping, consistent with
  `cygpath -w /`): the `\\?\` spelling of a drive root is rejected by
  attribute probes, and the root/`\*` enumeration pattern is now built
  with a path-aware join (`GetFullPathNameW` mis-parses the concatenated
  `/\*` form).
- **native_path (shared boundary)**: `normalize_api_operand_w` folds the
  Cygwin drive prefix (`/cygdrive/d/x`, both separators) into the MSYS
  spelling before drive-letter conversion, giving every command that
  already routes through the boundary (cat, cp, install, mv, ...) cygdrive
  support uniformly; `to_extended_path` keeps bare drive roots un-prefixed
  and folds separators before `GetFullPathNameW` (#1145).

### Fixed — upstream lane wt41 (2026-10-02)

- **mv**: operands in MSYS drive form (`/d/x`) are routed through the
  shared API-path boundary like cp/install, so mixing Windows-form and
  POSIX-form operands in one invocation works in any combination (#1140,
  unixwin/niubash#124); GNU coreutils under MSYS accepts either dialect.
  The copy fallback also no longer mislabels regular files as directories,
  actually moves directories across volumes (they used to report success
  while doing nothing), refuses to move a directory into itself
  (`cannot copy a directory, X, into itself, Y`, GNU copy.c:2091), and
  honors a trailing separator on DEST (`failed to access 'DEST': Not a
  directory` instead of silently creating/overwriting the stripped name).
- **mktemp**: the printed name keeps the `-p`/`--tmpdir` operand's dialect
  (`-p /d/...` echoes `/d/.../x.XXXXXX`, `-p /cygdrive/d/...` likewise),
  so shell round-trips that capture the output stay self-consistent with
  POSIX-form variables (#1141); Windows-form operands and the TMPDIR/
  default-temp paths keep the native display form.
- **xargs**: option parsing stops at the utility name; every argument
  after it is passed to the utility verbatim (POSIX xargs operand
  semantics, GNU findutils) — `xargs cat -n` no longer errors on `-n`,
  `xargs wc -l` no longer silently consumes `-l` as `--max-lines`, and
  `xargs echo -- help` keeps the `--` (#1139).

## [1.1.4] - 2026-09-30

### Fixed — issue triage round (2026-09-29)

- **grep -r**: recursive walk rewritten (#1135). pnpm-style crossed NTFS
  junctions are not symlinks to std::filesystem, so
  `recursive_directory_iterator` descended them until the stack died with
  0xC0000409 and zero output — indistinguishable from "no matches". The
  hand-rolled walk skips reparse directories under -r, dedups canonical
  real paths under -R, and warns
  `grep: warning: <dir>: cyclic directory junction; skipped` on loops.
- **hexdump -b/-c**: rows are the GNU-fixed 71 columns — 16 slots of 4
  with only the final trailing space trimmed (#1133); short lines carried
  one extra space.
- **getconf ARG_MAX**: prints the Windows per-process limit (32767,
  CreateProcess command-line cap) instead of falling through to the
  unknown-variable error (#1134).
- **build**: /bigobj for the commands unity TU (176-file merge exceeded
  the default COFF section limit).

## [1.1.3] - 2026-09-24

### Fixed — diff rewritten to GNU diffutils 3.10 output parity

- **diff**: every output format byte-compared against GNU diffutils 3.10
  (25/25 golden cases): normal, unified, context, side-by-side (GNU tab
  gutter layout with the exact half-width/gutter formula), ed script (-e),
  forward ed (-f), RCS (-n), --ifdef, --line-format and the
  --GTYPE-group-format family, --from-file/--to-file.
- **diff**: options that were declared in help but rejected at runtime are
  now implemented: -e/-f/-n, -D/--ifdef, -p/--show-c-function,
  -F/--show-function-line, -r/--recursive directory comparison with
  -x/-X/--exclude-dir/-S filters, -l/--paginate (pr-style 66-line pages),
  --color[=WHEN], --left-column, --horizon-lines, --speed-large-files,
  -d/--minimal accepted (the LCS is already minimal).
- **diff**: -Z rebinding per GNU 3.4+: -Z is now --ignore-trailing-space;
  --strip-trailing-cr keeps its long form; -E/--ignore-tab-expansion added.
- **diff**: hunk grouping distance fixed — the old heuristic never split
  hunks; now measures the common-line gap change-to-change (context 0-3
  outputs match GNU for the first time).
- **help**: the i18n catalog's 112 placeholder strings ("新增选项：x")
  replaced with real translations (synced in winuxcmd-i18n 0.6.13);
  diff help text now matches GNU wording.
- **parser**: glued values now accepted on int options (diff -U1, head
  -n5 style), matching GNU; usage errors (missing/extra operands) exit 2
  as GNU does.

### Added

- **PGO in release CI** (x64): the tag build now runs the instrumented
  build, collects profiles via `scripts/pgo-train.sh`, and relinks with
  `/USEPROFILE` — matching the local `scripts/build-pgo.ps1` pipeline
  (~12% smaller, faster hot paths). ARM64 stays non-PGO: profiles must be
  collected on the target architecture.

### Removed

- **link** command (again): its hardlink-style name shadows the MSVC
  toolchain linker `link.exe` on PATH. Added a CMake reserved-command
  blacklist guard (`WINUXCMD_BANNED_COMMANDS`) that fails configuration
  with the command name and rejection reason if the source ever reappears;
  the rule is also recorded in `AGENTS.md`.

## [1.1.0] - 2026-09-21

### Fixed — GNU/upstream parity (audit rounds 1-2, 178 commands audited)

- **grep**: conflicting matchers are fatal (exit 2); `-q` keeps error
  diagnostics while suppressing output; `-L` exits 0 iff any line was
  selected anywhere; `-Z` NULs only the filename separator; an empty `-f`
  pattern file selects nothing (exit 1); input opens report
  `grep: FILE: <strerror>`.
- **date**: military zone `J` under `-u` resolves "local" to UTC
  (`date -u -d 1024j` = 10:24, matching GNU).
- **find**: `-exec CMD \;` no longer poisons the exit status; `-exec {} +`
  stays true on child failure; `-execdir` passes `./basename` and batches
  per-directory; findutils-default regex dialect; `-printf` width/precision;
  `-daystart`; `-xdev`.
- **sed**: I/O errors exit 2 (usage stays 1); `\L \U \u \l \E` case
  conversion in replacements; `y///` escapes; `r`/`R` diagnostics;
  `sed -i` with stdin is a hard error (exit 4); `m`/`M` flags;
  `--debug`/`--follow-symlinks` accepted.
- **patch**: engine rework — multi-file patches, blank-line context,
  `\ No newline at end of file`, GNU per-hunk reporting and exit codes
  (0/1/2), default `FILE.rej`, backup-if-mismatch, upstream fuzz/offset
  search.
- **findutils family**: xargs `-r`/`-x` semantics; locate GNU option
  surface (`-l LIMIT`, glob/regex modes, exit 1 on no-match); updatedb
  `--localpaths`/`--prunepaths` and atomic database replace.
- **ls**: built-in default color table (gnulib) when `LS_COLORS` is unset.

### Added

- MSVC **PGO build pipeline** (`scripts/build-pgo.ps1`, CMake
  `WINUXCMD_PGO_INSTRUMENT`/`WINUXCMD_PGO_USE`): training workloads ported
  from uutils `build-pgo.sh` plus the differential corpus. Measured:
  `sort` −18%, `nl` −17%, `fold` −12%, binary size −12% (3.95 MB for 180
  commands).
- Differential audit reports for all 178 commands (coreutils 9.7,
  findutils 4.10.0, grep 3.12, sed 4.9, patch 2.7.6, util-linux 2.41,
  procps-ng 4.0.4 sources; wpm audited against its own specification).

### Removed

- `skills/` agent-skill package (superseded by niubash).
- `scaffold` generator and its DSL docs.
- `BUILD_STANDALONE` broken per-command executable path.
- UPX packing integration (AV false-positive risk; see
  `docs/performance-roadmap.md`).
- Dead FFI library and examples.
