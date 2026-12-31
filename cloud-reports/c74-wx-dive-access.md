# Linux access applets in WinuxCmd

**All seven Rust implementations linked and ran in isolation. Every C++ registration failed on `winsock2.h`.** On main, the ownership commands hit stubs for Windows security identifiers (SIDs). The Linux `chmod` probe left group and other write bits set after a request for `0600`. The `getfacl` probe printed a fixed ACL, and the context and root commands deliberately refused the requested operations.

I tested `main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` and the prototype at `8e360645` on `codex/c74-wx-dive-access`. The branch adds a Unix root check and a Linux ownership prototype. I limited builds to isolated modules and their dependencies. The product, dispatcher, FFI library and full command crate were outside the build scope.

## Isolated build evidence

Paths such as `chgrp.rs` and `lib.rs` below are relative to `rust2/crates/winux-cmds/src/`. Source references describe **main** unless marked **branch**. In the wrapper column the three line numbers locate the PCH include, `import rust2_bridge` and the `run_command` call in `src/commands/<name>.cpp`. The Rust column gives the `lib.rs` registration and applet entry point.

| Applet | Wrapper lines | Rust registration → implementation | Rust build before → after | First C++ wrapper error on both | First C++ unit error on both |
|---|---|---|---|---|---|
| chcon | 6, 12, 71 | `lib.rs:302` → `chcon.rs:151` | linked → linked | `winsock2.h` | `Windows.h` |
| chgrp | 8, 14, 80 | `lib.rs:301` → `chgrp.rs:186` | linked → linked | `winsock2.h` | `aclapi.h` |
| chmod | 8, 14, 68 | `lib.rs:224` → `chmod.rs:210` | linked → linked | `winsock2.h` | `Windows.h` |
| chown | 8, 14, 65 | `lib.rs:225` → `chown.rs:1101` | linked → linked | `winsock2.h` | `aclapi.h` |
| chroot | 5, 10, 42 | `lib.rs:402` → `chroot.rs:86` | linked → linked | `winsock2.h` | `Windows.h` |
| getfacl | 8, 13, 59 | `lib.rs:359` → `getfacl.rs:405` | linked → linked | `winsock2.h` | `Windows.h` |
| runcon | 6, 12, 48 | `lib.rs:303` → `runcon.rs:123` | linked → linked | `winsock2.h` | `Windows.h` |

Both the regular Rust builds and the `--test` builds exited 0 for every row. There was no first Rust compile or link error. Each C++ compilation exited 1. The following lines give the first diagnostic for each header in the table.

```text
src/pch/pch.h:18:10: fatal error: winsock2.h: No such file or directory
tests/framework/framework_pch.h:20:10: fatal error: Windows.h: No such file or directory
tests/unit/chgrp/chgrp_unit_test.cpp:4:10: fatal error: aclapi.h: No such file or directory
tests/unit/chown/chown_unit_test.cpp:1:10: fatal error: aclapi.h: No such file or directory
```

### Shared host barrier

`CMakeLists.txt:52–57,74–80,611–619` selects the Rust implementations and drops these registrations when Rust is disabled. `src/pch/pch.h:18–32` also includes `windows.h`, `fileapi.h`, `handleapi.h` and `io.h`. The bridge itself uses `wchar_t*` from `GetEnvironmentStringsW`, `FreeEnvironmentStringsW`, `GetCurrentDirectoryW` and `HANDLE` from `GetStdHandle` (`src/bridge/rust2_bridge.cppm:38–44,52–72,295–297`). CMake defaults to Windows MSVC triples, imports `winuxcmd_ffi.lib` and supplies `advapi32`, `kernel32`, `ws2_32` and other Windows libraries (`CMakeLists.txt:760–766,785–789,798–820`). These downstream dependencies are source findings. Preprocessing stopped before the linker.

A Linux host could select the portable Rust modules and call their `CmdFn` interface with `Ctx` and `Io`, as the probes do. A product port retaining the C++ registrations would need a platform-specific PCH, bridge for environment, cwd and streams, native Rust archive and host link list. Removing the first include alone leaves the other dependencies. The applet work below is required on either route.

## Results of existing tests

The three revision columns show **passed / failed** in the applet's own Rust test module. `615b88bb` includes the root fix (`0381c78c`) and the initial reference implementation. `8e360645` also routes Linux numeric IDs through the ownership backend. All three runs used the same test filters and unmodified existing assertions.

| Applet | main | Reference prototype | Final prototype | TSV invocations per run | Changed exit codes, main → final |
|---|---:|---:|---:|---:|---:|
| chcon | 12 / 0 | 12 / 0 | 12 / 0 | 22 | 0 |
| chgrp | 9 / 3 | 11 / 1 | 10 / 2 | 31 | 2 |
| chmod | 10 / 4 | 11 / 3 | 11 / 3 | 66 | 0 |
| chown | 7 / 5 | 8 / 4 | 4 / 8 | 50 | 22 |
| chroot | 7 / 0 | 7 / 0 | 7 / 0 | 23 | 0 |
| getfacl | 3 / 0 | 3 / 0 | 3 / 0 | 20 | 0 |
| runcon | 7 / 0 | 7 / 0 | 7 / 0 | 22 | 0 |
| **Total** | **55 / 12** | **59 / 8** | **54 / 13** | **234** | **24** |

The higher intermediate count hid a false success. `chgrp -v 0 f` printed `group of 'f' retained as 0` and returned 0, yet `stat` still showed GID 1000 and `strace` saw no ownership syscall. The final version asks the kernel and reports failure for unmapped IDs. Compared with main, both `reference_forms` tests and `chmod::tests::preserve_root_refusal` recovered. Four previously passing `chown` tests expect numeric operations to succeed as Windows no-ops. All four now fail here.

I also replayed the applet side of `rust2/gate/cases/<name>.tsv`. Of 234 tuples of exit code, stdout and stderr, 39 changed (14 for `chgrp`, 25 for `chown`). These counts measure behavior differences. The official gate requires Windows executables and a `wsl.exe` preflight (`rust2/gate/run-gate.sh:130–131,295–311`). This host had no `wsl.exe`. I omitted `cg15-preserve-root` targeting the real `/` and `gf20-acl-modified` requiring `icacls`, and used separate scratch probes for both behaviors. The separate `cases-posix/chmod.tsv` needs the driver's `touch` setup and was outside this isolation run. None of the C++ unit binaries could be run.

## Per-applet findings

### chcon

**Blocked by the assumption that files have no SELinux label.** `chcon.rs:147–149,230–240` classifies a full context by counting colons. At `248–260` an existing reference always produces `No data available`. At `263–296` the file loop checks metadata and selects a hardcoded partial-context or Windows refusal. No label is read or written. Both builds returned 1 for `--reference=ref f`, `-t user_t f` and `u:r:t:s0 f`. The last reported `SELinux file contexts are not supported on Windows`. The passing tests include this refusal (`383–392`).

**Shared fix with runcon.** Add a Linux SELinux backend with capability detection and context parsing. For files it needs follow/no-follow label reads and writes (such as `getfilecon`/`lgetfilecon` and `setfilecon`/`lsetfilecon`), component updates and traversal. This host's `libselinux.so.1` returned 0 from `is_selinux_enabled()`. I could verify refusal behavior here, but could not establish success under an enforcing policy.

### chgrp

**Blocked by chown's SID helpers.** `chgrp.rs:35–42,168–184` imports the ownership functions and resolves group names through `lookup_account`. `246–292` reads a reference group through `get_owner_group`. `723–775` reads the current group even before handling a numeric or empty request. On main that helper returns `Err(1)`, so `0 f` reported `cannot access 'f': Invalid argument`. `root f` reported `invalid group`. The Windows code changes only the group via `SetNamedSecurityInfoW` or the no-follow handle path in `chown.rs`.

**Shared fix.** The branch uses `chown::linux_ownership` and `numeric_id` (`chgrp.rs:173–188,728–733,768–803`), plus the `fsutil` root guard. `--reference=ref f` went from 1 to 0. `-h -v --reference=ref dangling` now reads the link's own group and retained 1000. `-v +1000 f` correctly retained the same group. GID 0 now reaches the setter and fails there. Name lookup still needs a group-specific resolver such as `getgrnam_r`. A passing `h_changes_the_links_own_group` can return early on unavailable Windows accounts (`chgrp.rs:1049–1082` on main).

### chmod

**Blocked by the Windows mode model in `modemap`.** `chmod.rs:175–190,235–239` computes a mode, calls `apply_mode` and reports the computed result. `modemap.rs:337–352` uses CRT `_umask` on Windows and a constant `0022` elsewhere. `current_mode` at `432–459` consults `fs_win::acl_mode_path`, then synthesizes permissions from read-only state, directory type and executable suffix. The Windows implementation reads a DACL via `GetNamedSecurityInfoW` (`fs_win.rs:1637–1645`). On Linux that hook returns `None` (`2012–2017`). `modemap.rs:463–491` skips directories and persists only an owner-write decision via `Permissions::set_readonly`.

**Measured risk on both revisions.** Starting at `0600`, `-v 755 f` reported `0644` → `0755` and exited 0. The file remained `0600` and the trace had no chmod-family call. On a fresh `0600` file, applying `400` then `600` produced `0400` then **`0622`**, granting group and other write access. Avoid using this implementation to restrict Linux permissions.

**Shared fix.** Add Unix mode reads and writes to `modemap` using `MetadataExt::mode` and `PermissionsExt::from_mode` with the correct symlink policy, directory handling and actual umask. Share the metadata reads with the ACL implementation. The branch fixes the separate `fsutil` root check only. Remaining failures are `native_root_floor_refusal` assuming `Q:\` is a volume (`chmod.rs:742–760`), `junction_to_volume_root_is_refused` invoking absent `cmd /C mklink /J` (`816–830`), and `traversal_skips_symlinks_with_verbose_line` creating the link only under `cfg(windows)` before an unconditional assertion (`863–884`).

### chown

**Blocked by the Windows identity and security descriptor model.** `chown.rs:236–335` binds `kernel32` and `advapi32`. `LookupAccountNameW` and `LookupAccountSidW` convert names and SIDs (`343–423`). `GetNamedSecurityInfoW`, `GetLengthSid`, `LocalFree` and `SetNamedSecurityInfoW` read and write owner/group SIDs (`431–509`). No-follow paths open `CreateFileW` handles with `FILE_FLAG_OPEN_REPARSE_POINT` and use `GetSecurityInfo`/`SetSecurityInfo` (`520–625`). Linux compiles the `None` and `Err(1)` substitutes and link delegations (`393–396,425–428,469–472,511–518,571–576,627–634`). `--reference` consequently diagnosed an existing file as missing (`1144–1193`). Numeric `--from` never matched, and numeric targets selected no setter (`988–1042`). On main `0 f` exited 0 without an ownership syscall or change.

**Shared fix with chgrp.** On the branch `chown.rs:634–700,722–733,756–777` uses `MetadataExt::uid/gid`, `metadata` versus `symlink_metadata` and `std::os::unix::fs::{chown,lchown}`. The prototype passes native numeric ID bytes through the existing opaque SID slots. It rejects the all-ones sentinel, which the syscall reserves for an unchanged field. It still needs typed user/group identities, separate user and group lookup (such as `getpwnam_r` and `getgrnam_r`), primary-group handling, native errno handling and a review of recursive link policy. For example, `chown.rs:1307–1315` on main skips a physical recursive command-line link. `root f` still returned 1 as an invalid user.

### chroot

**Blocked by unconditional refusal after validation.** `chroot.rs:64–95,120–154` parses options and checks `--skip-chdir`. `canon.rs:39–40` delegates to the Windows path folds in `rust2/crates/winux-core/src/path.rs:800–813`. `chroot.rs:159–205` checks metadata and then emits the Windows unsupported message even for a valid directory. `jail true` exited 125 on both runs. No `chroot` syscall or child execution followed. The existing test at `254–263` explicitly expects this.

**Shared fix with runcon.** Provide an isolated Linux child launch path. For `chroot` it must implement the root change, working directory, supplementary groups and user/group setup, command or shell execution, and exit-status propagation. Changing the embedding host's root in place would affect subsequent commands. Privileged success remains unverified.

### getfacl

**Blocked by fabricated ACL data.** The Windows `sys` module imports `OsStrExt`, defines `Acl`, `AceHeader` and `AccessAce` and declares `GetNamedSecurityInfoW`, `GetAce`, SID helpers, `LookupAccountSidW` and `LocalFree` (`getfacl.rs:126–195`). It enumerates DACL allow/deny entries at `291–357`. The non-Windows `sys::read_acl` (`361–385`) only checks existence, then returns `root` or `0` and fixed `rwx/r-x/r-x` entries. Several switches are stored in unused fields and output always includes headers (`387–402,426–450`). The numeric test at `468–489` checks the presence of an owner header and leaves its value unchecked.

**Observed on both builds.** For a `0600` file owned by `1000:1000`, `-n f` reported `0:0`. After `/usr/bin/setfacl -m u:1000:r-- f`, `/usr/bin/getfacl -n f` (2.3.2) showed `user:1000:r--` and `mask::r--`. The isolated applet still returned the same fixed entries, and `-c` still printed headers.

**Shared fix.** Use the ownership and mode metadata layers for base entries, then a Linux POSIX ACL reader such as libacl for named entries, masks and directory defaults. Mode bits alone cannot recover the measured named entry. Wire the parsed output and recursion flags to the reader and formatter.

### runcon

**Blocked by unconditional SELinux and execution assumptions.** `runcon.rs:85–89,123–159` parses modifiers. `166–188` substitutes a Windows diagnostic for `getcon`, rejects a lone context, and always exits via the SELinux-kernel error when a command is present. On both builds a bare invocation returned 1 and `u:r:t:s0 true` returned 125 without launching `true`. Tests at `206–247` cover these branches.

**Shared fix.** Use the SELinux backend proposed for `chcon` to read, compute and validate a process context. Use the isolated launcher proposed for `chroot` to set the next execution context (`setexeccon`) and exec the command. The current code makes no runtime SELinux capability check.

## What the prototypes established

**Root identity.** `chmod.rs:337–363`, `chgrp.rs:348–371` and `chown.rs:1281–1306` call the same predicates. On main, `fsutil.rs:407–435,657–676` runs the configured shell root through `winux_core::path::nativeize_base` (`rust2/crates/winux-core/src/path.rs:410–421`). It turns a leading slash into a backslash. Unix then sees a relative path and joins it to the cwd a second time. The branch compares normalized Unix paths directly and still refuses a resolved `/` even if configured as the namespace (`fsutil.rs:424–440,662–687`). The guard checks paths lexically. Windows drive, pseudo-device and shell-tree rewrites still exist in `fsutil.rs:234–273` and `rust2/crates/winux-core/src/path.rs:759–789`.

I set `__RUBASH_SHELL_ROOT` to the scratch cwd and passed `--preserve-root -R` with operand `.`. On main `chmod 755` and `chown 0` returned 0. `chgrp 0` returned 1 with access errors for the directory and its children. On the branch all three returned 1 with `it is dangerous to operate recursively on '.' (same as '/')` and the override hint. I never walked the host root.

**Ownership calls.** Both `/proc/self/uid_map` and `/proc/self/gid_map` read `1000 0 1`. Only ID 1000 was mapped inside this namespace. `strace -f` showed the following on scratch targets. `/usr/bin/true` was a read-only reference operand owned by `65534:65534`.

| Invocation | Main | Final prototype |
|---|---|---|
| `chown --reference=ref f` | 1, missing reference diagnostic | 0, `chown(f, 1000, 1000) = 0` |
| `chown -h --reference=ref dangling` | 1, same diagnostic | 0, `lchown(dangling, 1000, 1000) = 0` |
| `chgrp --reference=ref f` | 1, same diagnostic | 0, equal GIDs skipped the write |
| `chgrp -h --reference=/usr/bin/true dangling` | 1, same diagnostic | 1, `lchown(dangling, -1, 65534)` failed with `EINVAL` |
| `chown --from=1000 0 f` | 0, no write | 1, `chown(f, 0, -1)` failed with `EINVAL` |
| `chown --from=0 0 f` | 0, no write | 0, mismatch skipped the write |
| `chgrp -v 0 f` | 1, current group read failed | 1, `chown(f, -1, 0)` failed with `EINVAL` |

This verifies same-ID operations, link handling, filtering and failure propagation. Both applets rejected `4294967295` with status 1 before a write. The branch translates Linux errors back to the existing Win32 categories (`chown.rs:650–658,722–733` and `fs_win.rs:2091–2115`). This preserves the observed `EINVAL` message but still collapses other errors. A successful transfer to a different ID could not be verified here.

**Remaining ownership test failures.** I traced the failing ownership suites again. `chgrp` failed `numeric_specs_are_silent_noops` and `recursive_combo_and_preserve_root` at branch lines 854 and 921 on GID 0. The latter stops before its root assertions. In `chown.rs`, these branch assertions failed on real writes with `EINVAL`.

| Test | Branch line | Requested IDs | Change from main |
|---|---:|---|---|
| `numeric_and_empty_are_validated_noops` | 1557 | 1234:5678 | Newly failing |
| `missing_file_and_operand` | 1583 | UID 1234 | Newly failing |
| `from_filter` | 1704 | UID 1234 | Previously failed reading ownership |
| `recursive_and_quiet` | 1750 | UID 1234 | Newly failing |
| `preserve_root` | 1767 | UID 1234 | Now stops on the preliminary default walk |
| `dot_spec_alias_and_warning` | 1831 | 0:0 | Newly failing |

The other `chown` failures are `named_owner_resolves_and_self_change_succeeds` at branch line 1655 (`Administrators`) and `group_change_on_owned_file` at 1682 (`:Users`). Both previously stopped at `security info: 1`. No existing assertions were changed.

Separately, the original `fsutil::tests` gave 4 passes and 3 failures on both revisions. `native_floor_predicate`, `preserve_root_operand_raw_and_native_roots` and `preserve_root_operand_shell_namespace` use Windows drive or namespace spellings (`fsutil.rs:763–815,857–925` on main). The two new tests passed separately (`fsutil.rs:773–789` and `chown.rs:702–719` on the branch). They check Unix path identity and a dangling link's UID/GID round trip, including invalid ID rejection.

## Reproduction

Debian GNU/Linux 13, Linux 6.18.64 x86_64, `x86_64-unknown-linux-gnu`, rustc 1.101.0 (4fe83d837), Cargo 1.101.0 (6b5fa4792), g++ 14.2.0 (Debian 14.2.0-19), Python 3.12.14, strace 6.13. The process ran as UID/GID 1000 with umask `0077`. There was no system-shell comparison.

Run the [isolation script](c74-wx-dive-access.py) from the repository root. It builds only `winux-core` with Cargo, generates a separate `#[path]` crate root for each applet and its actual local dependencies, and calls the applet directly. `chgrp` includes `chown` and filters out its tests to avoid double counting. The wrapper and C++ test probes use `g++ -std=c++23 -fmodules-ts -Isrc -Itests -c`. The Rust builds use `rustc --edition=2021 --extern winux_core=…`, with a second `--test` build and `<name>::tests:: --test-threads=1`. The script prints individual statuses, saves logs and TSV results, and continues through expected failures. Its own completion does not mean that the tests passed.

```sh
# From this branch with cargo and rustc on PATH, use fresh output paths.
runner="$PWD/cloud-reports/c74-wx-dive-access.py"
work=$(mktemp -d)
mkdir "$work/main"
git archive 5a7517d4 | tar -x -C "$work/main"
(cd "$work/main" && python3 "$runner" "$work/before")
python3 "$runner" "$work/after"
"$work/after/chown-tests" linux_ownership:: fsutil::tests::unix_namespace --test-threads=1
"$work/after/chmod-tests" fsutil::tests:: --skip fsutil::tests::unix_namespace --test-threads=1
```

For the intermediate run use `615b88bb` in the archive command. For the syscall checks run the generated binaries in a fresh scratch directory containing `f`, `ref`, a directory `jail` and `dangling -> missing`. I traced ownership, mode, xattr, root and process calls, including `chown,lchown,fchown,fchownat,chmod,fchmod,fchmodat,fchmodat2,chroot,execve,execveat`. I also type-checked all seven final isolated Rust roots using `--target x86_64-pc-windows-msvc --emit metadata` and the matching `winux-core` build. All exited 0. No Windows link or execution was tested.
