# C62 · Linux fallback type errors in WinuxCmd

**All five fallback diagnostics cleared.** The Linux `winux-cmds` build went from 24 errors to 19. Windows-only standard library calls and imports still block the driver. In isolation the prototype kept all 80 passing tests from a minimally repaired control. The same 24 tests failed in both runs with the identity fixture.

## Reproduction

I created `codex/c62-wx-barrier-fallback` from `origin/main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`. The remote main ref matched the checkout and the working tree was clean. The first build preceded any edits. The source change is commit `4c1601d3`.

The host reported `Linux 6.18.64 x86_64`, `rustc 1.101.0 (4fe83d837 2026-12-22)`, host triple `x86_64-unknown-linux-gnu`, and `cargo 1.101.0 (6b5fa4792 2026-12-16)`. I used Cargo directly for the Rust crate. The Visual Studio project script requires Windows. No system shell comparison was made.

```sh
cd rust2
cargo build -p winux-cmds --locked --color never
cargo test -p winux-cmds --locked --lib --color never -- --test-threads=4
```

| Linux invocation | Clean main | Prototype |
| --- | --- | --- |
| Library build | exit 101, 24 errors, 121 warnings | exit 101, 19 errors, 121 warnings |
| Library tests | exit 101, 40 compile errors | exit 101, 35 compile errors |

I compared the sets of diagnostic codes, messages and primary source locations. The library and test builds each lost exactly the [five diagnostics quoted below](#verbatim-diagnostics-from-the-clean-linux-library-build) and gained none. On the prototype, `cargo build -p winuxcmd-driver --locked --color never` also exited 101 with the same 19 errors in its `winux-cmds` dependency. Neither full test build ran a test.

## Design and Windows behavior

The crate registers the applets together in `rust2/crates/winux-cmds/src/lib.rs`. Rust checks the entire library before the driver can dispatch a command. Of the applets, only `nproc` calls `available_processors()` directly. Both `getconf` and `nproc --all` use `num_processors()`. The same `winsys` module supplies machine, host or account data to `arch`, `groups`, `hostname`, `id`, `logname`, `pinky`, `uname`, `whoami` and the two entry points in `mkpasswd.rs` (`mkgroup` and `mkpasswd`).

The existing paired `#[cfg(windows)]` and `#[cfg(not(windows))]` definitions already provide the platform boundary. Keeping one signature for each operation lets Rust check the contract at its definition and keeps the applet callers independent of the target.

| Change under `winux-cmds/src` | Linux cause and repair | Why Windows behavior stays the same |
| --- | --- | --- |
| [winsys.rs](../rust2/crates/winux-cmds/src/winsys.rs) | Mapping the parallelism query preserved its `Result`. Convert with `.ok()` before mapping the nonzero count to `u32`. An error becomes `None`, so the existing `nproc` fallback still runs. The non-optional helper now uses the same query and retains its default of one. | Both changes are inside `cfg(not(windows))`. Windows continues to use the process affinity mask for available CPUs and `GetNativeSystemInfo` for the total. Neither Win32 implementation nor any caller changed. |
| [who.rs](../rust2/crates/winux-cmds/src/who.rs) | Both Linux branches constructed an untyped empty vector. Call the existing platform-selected `enumerate_entries(include_idle) -> Vec<WhoEntry>` when records are allowed. Its non-Windows body returns an empty vector. | The same `no_records` branch skips enumeration. Otherwise Windows still queries WTS with the same argument. A Windows-only block takes ownership of that vector and retains the current session under exactly `my_line_only && !short_list`. The move preserves order and contents. Rendering is untouched. |
| [du.rs](../rust2/crates/winux-cmds/src/du.rs) | The nested fallback module could not see the parent's `Path` import. Import `std::path::Path` there for `allocated`, `file_handle` and `link_handle`. Their bodies stay unchanged. | The import is in `cfg(not(windows))`. The separate Windows module already imports `Path` and keeps its allocation and handle probes. |

No command text, options, catalog keys or dependencies changed. No translation update was needed.

### Windows compile checks

From `rust2`, I ran `cargo check -p winux-cmds --tests --locked --target TARGET --color never` on both revisions and `cargo check -p winuxcmd-driver --locked --target TARGET --color never` on the prototype.

| MSVC target | Applet tests on main | Applet tests on prototype | Driver on prototype |
| --- | --- | --- | --- |
| `x86_64-pc-windows-msvc` | exit 0, 249 warnings | exit 0, 249 warnings | exit 0 |
| `aarch64-pc-windows-msvc` | exit 0, 250 warnings | exit 0, 250 warnings | exit 0 |

The warning titles and their frequencies matched for each test target. These are cross-target type checks from Linux. I did not link or execute Windows binaries.

## Remaining Linux barriers

These locations are relative to `rust2/crates/winux-cmds/src`. E0433 reports that `std::os::windows` is unavailable. The E0599 errors follow from the missing `CommandExt`, `AsRawHandle` and `MetadataExt` traits.

| Owning barrier | File | E0433 lines | E0599 lines and missing method |
| --- | --- | --- | --- |
| Child process command line | `childproc.rs` | 43 | 745, 746 `raw_arg` |
| Process creation and child handles | `nice.rs` | 336, 337 | 338 `creation_flags`, 361 `as_raw_handle` |
| Process creation | `nohup.rs` | 54 | 377 `creation_flags` |
| Child command line and wait handles | `xargs.rs` | 110, 1810, 1837 | 1440, 1442 `raw_arg`, 1823, 1843 `as_raw_handle` |
| Windows file attributes | `test_cmd.rs` | 676 | 690 `file_attributes` |
| Windows wide path conversion | `find/entry.rs` | 253 (`OsStringExt::from_wide`) | — |

That accounts for 9 E0433 and 10 E0599 errors. The test build adds 16 diagnostics from Windows-specific tests and fixtures.

- Metadata tests use Windows imports at `mkfifo.rs:602,610` and `test_cmd.rs:901` (E0433), then `file_attributes` at `mkfifo.rs:603,612,615` and `test_cmd.rs:903` (E0599).
- Symlink tests use Windows APIs at `stat.rs:1644,1666` (E0433). The copy tests call unavailable helpers in `cp/tests.rs`, with `create_lx_symlink` at 937, 952, 962, 979 and `create_junction` at 1005, 1017, 1033 (E0425).

**Check for errors hidden by the dependency failure.** In a disposable copy of the prototype I redirected the six files' Windows extension imports to local traits for `Command`, `Child`, `Metadata` and `OsString`. The five methods above had matching return types and `unimplemented!()` bodies. With those definitions only in that copy, `cargo check -p winuxcmd-driver --locked --color never` reached `winuxcmd-ffi` and `winuxcmd-driver` and exited 0. This exposed no further fallback type errors. The probe did not link or run, and the branch contains no substitute Windows APIs.

## Existing applet tests on Linux

To run the existing unit tests despite unrelated compilation failures, I compiled just the affected modules and their helpers against the checkout's `winux-core` in a temporary crate. I left the tests and assertions intact and selected all tests in each affected module. The shared `mkpasswd` test exercises both entry points. The temporary crate excludes the registry, CLI and ABI.

Clean main cannot run these tests as a group. The **control** was a separate copy of main with just enough type information to compile. It used an explicit success/error match in `winsys`, a `Vec<WhoEntry>` annotation in `who` and fully qualified `Path` types in `du`. It retained the original independent CPU query, empty-vector branches and filesystem stubs. The prototype used the committed modules directly.

| Environment | Control | Prototype | Changed results by test name |
| --- | --- | --- | --- |
| Host defaults, `USERNAME` and `COMPUTERNAME` unset | 76 passed, 28 failed | 76 passed, 28 failed | 0 |
| `USERNAME=agent COMPUTERNAME=wx-host` | 80 passed, 24 failed | 80 passed, 24 failed | 0 |

Each run selected 104 tests, ignored none, filtered out 54 helper tests and exited 101. I also reran the fixture control's passing names with `--exact` on the prototype. All 80 passed, exit 0. The separate rerun covers only the passing subset. The table below includes the failures.

| Module or applets | Passed with fixture | Failed with fixture | Shared failure or limitation |
| --- | ---: | ---: | --- |
| `arch` | 3 | 0 | — |
| `getconf` | 7 | 1 | `known_variables` expects positive physical pages. The stub reports zero. |
| `groups` | 3 | 2 | `self_line_shape` and `option_grammar` expect a successful self lookup. The stub always returns user not found. |
| `hostname` | 5 | 0 | — |
| `id` | 4 | 1 | `only_selectors` expects space-separated IDs for `-G`. The fallback has a single entry. |
| `logname` | 7 | 0 | — |
| `nproc` | 6 | 0 | — |
| `pinky` | 14 | 0 | — |
| `uname` | 3 | 2 | `all_prints_every_field_in_gnu_order` and `single_flags_hold_positions` expect `x86_64`. The stub reports `unknown`. |
| `whoami` | 5 | 0 | — |
| `mkpasswd` and `mkgroup` | 1 | 0 | Shared formatting and error-path test. |
| `who` | 8 | 2 | `heading_shape` and `long_form_columns` expect a session row. The non-Windows list is empty. |
| `du` | 14 | 16 | The fallback returns no file data and zero allocation. Four directory-link tests create their fixture only under `cfg(windows)`. |

With the host defaults, the extra failures were `id::tests::default_format_shape`, `id::tests::zero_and_operands`, `logname::tests::prints_nonempty_login_name` and `whoami::tests::prints_user_name`. The fallback reads `USERNAME`. This change leaves all of those platform data sources as they were.

### Direct checks of the fallback contracts

I used the temporary crate with `ScratchCtx` and `MemIo` to check command return codes and output separately from the existing tests. The three additional checks passed with the fixture.

- The real host query yielded `Some(4)`. Default `nproc`, `nproc --all` and `getconf NPROCESSORS_ONLN` each wrote `4` followed by a newline and returned 0.
- `who -q` returned 0 and wrote `\n# users=0\n`.
- `mkpasswd --current` returned 0 for `agent`. `mkgroup --local` returned 0 with `users:*:100:`. `mkgroup --current` returned 1 with empty output because the fallback provides no supplementary group.

For a separate failure-path test I replaced only the `std::thread::available_parallelism()` expression in a scratch copy with `Err::<std::num::NonZeroUsize, _>(std::io::Error::other("probe error"))`. The test passed. The optional helper returned `None`. The required count was 1, and all three processor commands printed `1` with exit 0. The real host did not produce that error.

## Verbatim diagnostics from the clean Linux library build

The following excerpts are from the initial `cargo build` stderr, in compiler order.

```text
error[E0425]: cannot find type `Path` in this scope
   --> crates/winux-cmds/src/du.rs:453:30
    |
453 |     pub fn allocated(_path: &Path) -> u64 {
    |                              ^^^^ not found in this scope
    |
help: consider importing one of these structs
    |
443 +     use crate::du::Path;
    |
443 +     use std::path::Path;
    |

error[E0425]: cannot find type `Path` in this scope
   --> crates/winux-cmds/src/du.rs:459:32
    |
459 |     pub fn file_handle(_path: &Path) -> Option<(u64, u64)> {
    |                                ^^^^ not found in this scope
    |
help: consider importing one of these structs
    |
443 +     use crate::du::Path;
    |
443 +     use std::path::Path;
    |

error[E0425]: cannot find type `Path` in this scope
   --> crates/winux-cmds/src/du.rs:462:32
    |
462 |     pub fn link_handle(_path: &Path) -> Option<(u64, u64)> {
    |                                ^^^^ not found in this scope
    |
help: consider importing one of these structs
    |
443 +     use crate::du::Path;
    |
443 +     use std::path::Path;
    |

error[E0282]: type annotations needed for `&_`
   --> crates/winux-cmds/src/who.rs:690:19
    |
690 |             .map(|e| e.user.as_str())
    |                   ^  ------ type must be known at this point
    |
help: consider giving this closure parameter an explicit type, where the type for type parameter `T` is specified
    |
690 |             .map(|e: &T| e.user.as_str())
    |                    ++++

error[E0308]: mismatched types
   --> crates/winux-cmds/src/winsys.rs:539:9
    |
538 |     pub fn available_processors() -> Option<u32> {
    |                                      ----------- expected `Option<u32>` because of return type
539 |         std::thread::available_parallelism().map(|n| n.get() as u32)
    |         ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^ expected `Option<u32>`, found `Result<u32, Error>`
    |
    = note: expected enum `Option<u32>`
               found enum `Result<u32, std::io::Error>`
```

## Replaying the isolated test comparison

Run this from the checkout root at the prototype revision. The command prints the temporary directory containing the logs and sorted results. The final diff was empty here. For the host-default comparison, remove both environment assignments on the Cargo line and leave those variables unset.

```sh
set -eu
base=5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f
work=$(mktemp -d)
echo "$work"
mods="arch getconf groups hostname id logname nproc pinky uname whoami mkpasswd who du"
set --
for m in $mods; do set -- "$@" "$m::"; done
for run in control prototype; do
    h=$work/$run
    mkdir "$h"
    cat > "$h/Cargo.toml" <<MANIFEST
[package]
name = "fallback-check"
version = "0.0.0"
edition = "2021"
[lib]
path = "lib.rs"
[dependencies]
winux-core = { path = "$PWD/rust2/crates/winux-core" }
MANIFEST
    for m in argopt date fs_win fsutil gnuhelp messages winsys $mods; do
        file=rust2/crates/winux-cmds/src/$m.rs
        if [ "$run" = control ]; then git show "$base:$file" > "$h/$m.rs"
        else cp "$file" "$h/$m.rs"; fi
        echo "pub mod $m;" >> "$h/lib.rs"
    done
    if [ "$run" = control ]; then
        sed -i '539c\        match std::thread::available_parallelism() { Ok(n) => Some(n.get() as u32), Err(_) => None }' "$h/winsys.rs"
        sed -i '663s/let mut entries/let mut entries: Vec<WhoEntry>/' "$h/who.rs"
        sed -i '441,465s/: \&Path/: \&std::path::Path/' "$h/du.rs"
    fi
    status=0
    (cd "$h" && USERNAME=agent COMPUTERNAME=wx-host cargo test --offline --lib \
        --color never -- --test-threads=4 "$@") > "$h/log" 2>&1 || status=$?
    echo "$run exit $status"
    grep '^test result:' "$h/log"
    grep '^test .* \.\.\. ' "$h/log" | sort > "$h/results"
done
diff -u "$work/control/results" "$work/prototype/results"
```
