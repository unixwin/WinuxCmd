# Conditional Windows library links in winux-cmds

**The reduced Linux driver now links and runs.** The full Linux build still stops with the same 24 Rust errors before linking.

I branched `codex/c63-wx-barrier-windows` from a clean `origin/main` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`. The prototype comprises `97e65bc5` and `ca6a5ddb`. I ran Cargo from `rust2/` on Debian 13, `x86_64-unknown-linux-gnu`, glibc 2.41, rustc 1.101.0 (4fe83d837) and Cargo 1.101.0 (6b5fa4792). Build output went to separate scratch target directories. All comparisons below use this checkout, the compiler or host filesystem APIs.

## Reproducing the failure

On the unmodified checkout, `cargo build -p winux-cmds` exited 101. The first diagnostic and final summary were

```text
error[E0433]: cannot find `windows` in `os`
  --> crates/winux-cmds/src/childproc.rs:43:14
   |
43 | use std::os::windows::process::CommandExt as _;
   |              ^^^^^^^ could not find `windows` in `os`
```

```text
error: could not compile `winux-cmds` (lib) due to 24 previous errors; 121 warnings emitted
```

There was no linker diagnostic in that log. The crate normally produces an rlib. A native `#[link]` request travels to a downstream link even when that program never calls the declaring module. A successful rlib build alone would miss this failure.

I used scratch archives of each revision to isolate this stage. I reduced only the module list and registry in `winux-cmds/src/lib.rs`, keeping `true`, `df`, `truncate`, `wincon` and the dependencies needed by the original driver and FFI. The checkout retains the full registry. No fake libraries, replacement Windows symbols or linker overrides were used.

With the original driver, `cargo build -p winux-cmds -p winuxcmd-driver` exited 101 on the reduced baseline. Verbatim diagnostic lines with the long linker command and warnings omitted follow.

```text
error: linking with `cc` failed: exit status: 1
  = note: rust-lld: error: unable to find library -lkernel32
          collect2: error: ld returned 1 exit status
error: could not compile `winuxcmd-driver` (bin "winuxcmd-driver") due to 1 previous error; 1 warning emitted
```

I also added a scratch-only binary to the reduced package to force a final link with exactly `cargo build -p winux-cmds`. It exited 101 with these lines.

```text
error: linking with `cc` failed: exit status: 1
  = note: rust-lld: error: unable to find library -lkernel32
          collect2: error: ld returned 1 exit status
error: could not compile `winux-cmds` (bin "link_probe") due to 1 previous error
```

Each named file independently caused the failure. I removed the other two modules and their registry rows for each isolation run. For a separate probe I imported `find/winfs.rs` by path, without registering `find`. That exposed another Windows library.

```text
  = note: rust-lld: error: unable to find library -lkernel32
          rust-lld: error: unable to find library -ladvapi32
          collect2: error: ld returned 1 exit status
```

| Linux probe | Baseline | Prototype |
| --- | --- | --- |
| Driver with only `df` of the three | 101, `-lkernel32` | 0 |
| Driver with only `truncate` | 101, `-lkernel32` | 0 |
| Driver with only `wincon` (no console calls) | 101, `-lkernel32` | 0 |
| Driver with only the extra `find/winfs.rs` module | 101, both libraries | 0 |
| Driver with all three | 101, `-lkernel32` | 0 |
| Driver with all three plus `find/winfs.rs` | 101, both libraries | 0 |
| Package binary `link_probe` | 101, `-lkernel32` | 0, also ran with exit 0 |

On the reduced prototype, `cargo rustc -p winuxcmd-driver -- --print link-args` showed only `-lgcc_s -lutil -lrt -lpthread -lm -ldl -lc`. The driver's `true` returned 0.

## Design and Windows behavior

I checked the enclosing target gates as well as the link attributes. From the checkout, `git grep -nF '#[link(' origin/main -- rust2/crates` found 91 declarations in `winux-cmds`, 2 in `winux-core` and 5 in the driver. Most already sit inside Windows-only code. The following table covers every declaration that survived Linux configuration. Locations refer to main under `rust2/crates/winux-cmds/src/`.

| Site | Platform boundary | Why Windows keeps its behavior |
| --- | --- | --- |
| `df.rs:288` | Gate the extern block, drive helpers and Windows operand handling with `#[cfg(windows)]`. Non-Windows operands use `ctx.cwd.join` and a separate `df/mounts.rs` provider. | Same kernel32 declarations, UTF-16 conversion, path normalization, drive enumeration, UNC fallback and remote timeout. The new module is absent. The existing Windows assertions and filter inputs are unchanged. |
| `truncate.rs:459` | Gate the declarations, constant, UTF-16 helper and block-size query together. Unix reads `MetadataExt::blksize` from the file or its parent. Other unsupported targets and failed queries use 512. | Same `GetVolumePathNameW` and `GetDiskFreeSpaceW` calls, multiplication and fallback. No change to sizing or file writes. |
| `wincon.rs:60` | Gate only the extern block. The layouts and their test stay portable. `ls`, `stty` and `who` already use these imports inside Windows gates. | Same ABI, exported declarations, handles, constants and struct layouts. |
| `find/winfs.rs:125,175` | Use `cfg_attr(windows, link(...))` for kernel32 and advapi32. | Both attributes expand to their original form. Filesystem and account calls are untouched. |
| `nice.rs:46` and `xargs.rs:1811,1838` | Apply the same conditional attribute to the priority and wait declarations. | Windows gets the same kernel32 imports and the same priority, thread and wait logic. |
| `test_cmd.rs:913` | Gate the FIFO marker test module with `all(test, windows)`. It needs Windows metadata and `SetFileAttributesW`. | The test still compiles on Windows with its setup and assertions intact. Production code is unchanged. |

Gating the link attribute alone leaves an extern declaration in scope. That is sufficient for the **library request** in the still-unported `find`, `nice` and `xargs` modules. Their filesystem and process barriers must also replace or gate the Win32 calls before those applets can run on Linux. Reaching those calls would still require the corresponding symbols. For the runnable `df` and `truncate` paths, the prototype removes the calls as well as the link request.

No dependencies, dispatch entries, command messages or translation keys changed.

## Verification

### Target configuration

I inspected the compiler's expanded source with the following commands, adding `--target <triple>` before the final `--` for the MSVC runs. The diagnostic flag was used only for inspection. Ordinary builds and tests used stable Cargo without it.

```sh
RUSTC_BOOTSTRAP=1 cargo rustc -p winux-cmds --lib -- -Zunpretty=expanded
RUSTC_BOOTSTRAP=1 cargo rustc -p winux-cmds --lib --profile test -- -Zunpretty=expanded
```

| Target | Active `#[link]` in library, before → after | In test build, before → after | Build evidence |
| --- | --- | --- | --- |
| `x86_64-unknown-linux-gnu` | 8 → 0 | 9 → 0 | Both commands emitted expanded source and exited 101 on resolution errors. Reduced driver and tests linked. |
| `x86_64-pc-windows-msvc` | 88 → 88 | 91 → 91 | Library build and test check exited 0. |
| `aarch64-pc-windows-msvc` | 88 → 88 | 91 → 91 | Library build and test check exited 0. |

Linux library expansion with `--all-features` also had zero link attributes. The Linux expansions of `winux-core`, `winux-regex`, `winuxcmd-ffi` and `winuxcmd-driver` in the reduced workspace each had zero.

For **both MSVC targets**, `cmp` found byte-identical expanded library source before and after. Test expansions matched after excluding only generated `start_line` and `end_line` fields. I ran `cargo check -p winux-cmds --tests --target <triple>` on both revisions and `cargo build -p winux-cmds --target <triple>` on the prototype. These cross-builds emitted warnings. Windows execution and the Visual Studio product link were outside the Linux run.

### Linux tests and runtime checks

* The reduced baseline's libtest link failed with `rust-lld: error: unable to find library -lkernel32`. The corresponding prototype run passed 16 existing `df` tests, 8 `truncate` tests and the `wincon` layout test. Both new mount parsing and selection tests passed too. The combined replay produced
  ```text
  test result: ok. 27 passed; 0 failed; 0 ignored; 0 measured; 183 filtered out; finished in 0.01s
  ```
* The first Linux run exposed an assumption in `df::tests::type_filters`. Excluding the first filesystem type left rows of another type on this host (overlay and tmpfs). The Linux check now passes the selected mount explicitly and still requires the empty-result error. `mount_point_resolution` checks an absolute Unix target here and retains the drive/UNC checks on Windows.
* The Linux `df` prototype uses `/proc/self/mounts` and glibc's LP64 `statvfs`. A C probe against `<sys/statvfs.h>` and a Rust probe using the new struct agreed on size 112, alignment 8 and offsets 0, 8, 16, 24 and 32 for the first five fields. The reduced driver's `df -B1 --output=target,size` matched Python `os.statvfs` for `/workspace` and `/tmp` (33,770,192,896 bytes each) and `/dev/shm` (9,441,316,864 bytes). This provider needs readable procfs and UTF-8 mount records. It retains the existing mount-root display model, uses a source-name heuristic for remote mounts and does no bind-mount deduplication. Other non-Windows ABIs have no volume statistics yet.
* On a new scratch file, `truncate -o -s 2` produced 8,192 bytes. A subsequent `-o -s +1` produced 12,288. Each matched the expected multiple of the parent or file's `st_blksize`.
* A separate reduced test crate kept `argopt fs_win fsutil glob gnuhelp modemap ls stty find::fnm` from main. I compared its results without `wincon` to the same modules with the gated `wincon`. Exactly the same 31 tests passed in both runs (18 `stty`, 10 `ls`, 3 `find::fnm`). **One pre-existing failure** also matched. `ls::tests::issue1922_listing_output_is_identical_across_names` at `ls.rs:6021` listed `Cargo.toml`, `src` and `tests` from the crate directory instead of the scratch files. The non-Windows directory handling is independent of the console imports.

### Remaining Linux barriers

I reran `cargo build -p winux-cmds` against the **full** checkout. Exit 101, the 24 error messages and source locations, and the 121-warning summary matched the baseline. The table groups every observed build error by the code that needs a platform boundary. Paths are relative to `rust2/crates/winux-cmds/src/`.

| Barrier | Diagnostics and sites |
| --- | --- |
| Child process arguments and creation flags | E0433 importing Windows `CommandExt` at `childproc.rs:43`, `nice.rs:337`, `nohup.rs:54`, `xargs.rs:110`. E0599 for `raw_arg` at `childproc.rs:745,746` and `xargs.rs:1440,1442`, and for `creation_flags` at `nice.rs:338` and `nohup.rs:377`. |
| Child handles and wait APIs | E0433 importing `AsRawHandle` at `nice.rs:336` and `xargs.rs:1810,1837`. E0599 for `as_raw_handle` at `nice.rs:361` and `xargs.rs:1823,1843`. |
| Windows file metadata and wide paths | E0433 for `MetadataExt` at `test_cmd.rs:676` and `OsStringExt` at `find/entry.rs:253`. E0599 for `file_attributes` at `test_cmd.rs:690`. |
| Non-Windows fallback implementations | E0425 for missing `Path` at `du.rs:453,459,462`. E0282 for untyped session entries at `who.rs:690`. E0308 at `winsys.rs:539` returns `Result<u32, Error>` where `Option<u32>` is required. |

Full `cargo test -p winux-cmds --lib -- df::tests:: truncate::tests:: wincon::tests::` also stops before the filters can run. The diagnostic count fell from 40 to 38 when the Windows FIFO fixture stopped compiling on Linux (`test_cmd.rs:901,903`). The remaining test-only errors belong to Windows filesystem fixtures. They are missing `create_lx_symlink` at `cp/tests.rs:937,952,962,979`, missing `create_junction` at `cp/tests.rs:1005,1017,1033`, unavailable Windows metadata imports and methods at `mkfifo.rs:602,603,610,612,615`, and Windows symlink calls at `stat.rs:1644,1666`. These blockers preclude a full Linux test verdict.

## Replay the reduced build

Run this from the repository root with Cargo on PATH. The script uses separate Git archives and leaves the working tree untouched. The baseline commands are expected to fail. I ran this sequence against the two commits shown.

```sh
for ref in 5a7517d4 ca6a5ddb; do
    work=$(mktemp -d)
    git archive "$ref" rust2 | tar -xf - -C "$work"
    (
        cd "$work/rust2" || exit 1
        export CARGO_TARGET_DIR="$work/target"
        python3 - <<'PY'
from pathlib import Path
p = Path("crates/winux-cmds/src/lib.rs")
src = p.read_text()
keep = set("""argopt df digest digestsum fs_win fsutil glob gnuhelp grep
messages truefalse truncate col_unicode less pager_key more wincon""".split())
mods = [s for s in src.splitlines() if s.removeprefix("pub ").startswith("mod ")
        and s.split()[-1].rstrip(";") in keep]
rows = [s for s in src.splitlines()
        if s.startswith(('    ("true",', '    ("df",', '    ("truncate",'))]
p.write_text("\n".join(mods) + "\n\n" +
             src[src.index("use std::ffi::OsString;"):src.index('    ("sync"')] +
             "\n".join(rows) + "\n" + src[src.index("];\n\n/// Every library"):])
PY
        cargo build -p winux-cmds -p winuxcmd-driver
        cargo test -p winux-cmds --lib -- df:: truncate::tests:: wincon::tests::
        mkdir -p crates/winux-cmds/src/bin
        cat > crates/winux-cmds/src/bin/link_probe.rs <<'RS'
fn main() {
    assert!(winux_cmds::lookup("df").is_some());
    assert!(winux_cmds::lookup("truncate").is_some());
}
RS
        cargo build -p winux-cmds
    )
done
```
