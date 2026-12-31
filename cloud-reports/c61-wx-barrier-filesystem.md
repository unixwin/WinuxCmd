# C61 · WinuxCmd filesystem diagnostics on Linux

**The filesystem build barrier is clear.** On `x86_64-unknown-linux-gnu`, the unmodified `winux-cmds` library produced 24 errors. The prototype produced 18, all present at the same sites in the baseline. The six that disappeared were in `test_cmd.rs`, `du.rs`, and `find/entry.rs`. **The full Linux driver remains blocked** by process handling and system information code.

There were no build errors in `cp/winfs.rs` or `cpio.rs`. On Linux, `cp` used attribute readers that returned `None` or `Err(2)` unconditionally. The shared `fs_win::file_meta` stub used by `cpio` also returned `Err(2)` for every input. An isolated Linux run reproduced both failures and then verified the fixes. All 192 selected tests passed in the prototype harness.

## Reproduction

I verified that the clean checkout, `origin/main`, and the remote main ref all pointed to `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`. I created `codex/c61-wx-barrier-filesystem` from that ref and ran the baseline before editing files. The tested prototype is `c4ce5d561a160aad7c6b49316d521f0d68350d6b`. These are library builds with the default features. The applets share this crate and cannot be selected individually to bypass its compilation errors.

```text
Linux 6.18.64 x86_64 GNU/Linux
rustc 1.101.0 (4fe83d837 2026-12-22)
cargo 1.101.0 (6b5fa4792 2026-12-16)
```

I ran the following in `rust2/` at both revisions, with `$HOME/.cargo/bin` on PATH. I counted primary `error[E…]` diagnostics and compared their codes, messages and source coordinates. Appendix A quotes the six complete baseline errors. The Windows-only trait import and method in `test_cmd.rs` accounted for two. The non-Windows `du` module lacked a local `Path` import in three signatures. The remaining error was an unconditional Windows wide-string conversion in `find`.

| Linux command | Clean main | Prototype |
|---|---:|---:|
| `cargo build -p winux-cmds` | 24 errors, exit 101 | 18 errors, exit 101 |
| `cargo test -p winux-cmds --lib --no-run` | 40 errors, exit 101 | 18 errors, exit 101 |

The additional 16 baseline test-build errors came from the Windows FIFO marker fixture in `test_cmd.rs` (901, 903), Windows attribute tests in `mkfifo.rs` (602, 603, 610, 612, 615), `symlink_file` fixtures in `stat.rs` (1644, 1666), and calls to Windows-only test helpers in `cp/tests.rs` (937, 952, 962, 979, 1005, 1017, 1033). All disappeared. The final library and test builds had identical error sets.

## Remaining Linux errors and ownership

All positions are relative to `rust2/crates/winux-cmds/src/`. The process barrier owns 16 errors. The other two are non-Windows system information fallbacks. Ownership below follows the failing operation.

| Barrier | File | Remaining diagnostics at line and column |
|---|---|---|
| Process launch | `childproc.rs` | E0433 `windows::process::CommandExt` at 43:14. E0599 `raw_arg` at 745:7 and 746:7. |
| Process launch and handles | `nice.rs` | E0433 `AsRawHandle` at 336:18 and `CommandExt` at 337:18. E0599 `creation_flags` at 338:9 and `as_raw_handle` at 361:28. |
| Process launch | `nohup.rs` | E0433 `CommandExt` at 54:14. E0599 `creation_flags` at 377:17. |
| Process launch and handles | `xargs.rs` | E0433 `CommandExt` at 110:14 and `AsRawHandle` at 1810:18 and 1837:26. E0599 `raw_arg` at 1440:23 and 1442:23 and `as_raw_handle` at 1823:30 and 1843:58. |
| System information, session enumeration | `who.rs` | E0282 at 690:19. Empty vectors leave the type of `e` in `e.user` unknown. |
| System information, processor count | `winsys.rs` | E0308 at 539:9. `available_processors` returns `Result<u32, Error>` where `Option<u32>` is required. |

## Design and Windows behavior

The prototype keeps the applet interfaces. It uses the crate's `#[cfg]`-selected `imp` pattern for backends and gates individual expressions where only one operation varies. Unix metadata comes from `std::fs` and Unix extension traits. The adapter converts errors once because callers both branch on numeric codes and format them through shared reason tables. Passing a raw Unix errno into those tables can select a completely different error. No command registration, dependency, translation key, or English fallback changed.

### File tests and FIFOs

- **`test_cmd.rs`** uses `FileTypeExt::is_fifo` on followed metadata on Unix. Neither `-p` nor `-f` opens a pipe, so no writer is needed. A regular file containing `!<fifo>` remains regular. Windows selects the original marker body, including its SYSTEM bit, byte prefix and path handling. On Windows the `-f` guard still evaluates the marker check before `is_file`. The original kernel32 marker fixture now compiles only in Windows tests.
- **`mkfifo.rs` and `mknod.rs`** use Linux libc `mkfifo` for FIFO creation, with a checked C string, the parsed mode and the process umask. This lets the applets produce the pipe the predicate recognizes. The Linux tests inspect the inode type instead of reading pipe contents. Windows still passes the same read-only boolean to the same marker writer. The marker-byte and SYSTEM/read-only assertions remain on Windows. Device-node creation did not change.
- **`stat.rs`** uses the recorded Unix file type to report a FIFO without opening it. Windows retains the existing stdin and marker probes. The Windows tests still create links through `symlink_file`, use the drive-dialect fixture and expect directory resolution for `reg/..`. Unix tests use native symlinks and absolute scratch paths, and require ENOTDIR when traversing through a regular file.

### Metadata, archives and copies

- **`fs_win.rs` and `fs_win/unix.rs`** supply Unix snapshots, hard links and access/modification time updates. `lstat=true` keeps the final link with `symlink_metadata`, including dangling links. Following uses `metadata`. The adapter resolves ordinary operands against the command context, preserves the empty operand, and carries size, links, identity, read-only state, device type and times into the existing record. It translates errors such as ENOENT, EACCES, ENOTDIR and Linux ELOOP to the codes consumed by the applets. The new mode field and backend compile only on Unix. Windows retains its record layout, handle opens, time conversion, reparse handling and error table.
- **`cpio.rs`** now receives a real snapshot for an existing archive input. Unix copy-out uses the mode's type bits so a FIFO, socket or block device cannot enter the regular-file read branch. Pass-through sends special files through the existing device error path. Windows keeps the same type-selection ladder and the device branch still tests exactly `meta.character_device`. Header writers, option handling and message templates are unchanged.
- **`cp/winfs.rs` and `cp/unix.rs`** adapt Unix metadata to the existing attribute mask, symlink tag and `Meta` fields. Attribute probes and directory entries inspect the link itself. When the caller requests dereferencing, the kernel resolves the link chain. The Unix backend supplies the file, directory, link, backup and preservation operations needed after a successful probe. Unix absolute paths avoid verbatim Win32 rewriting. Windows still uses `Path::is_absolute`, the original LX and reparse expansion helpers, Win32 I/O and its own error mapping.
- **`cp.rs` and `cp/tests.rs`** retain the actual Unix source probe error instead of reducing every failure to ENOENT. The Unix probe also enforces a trailing separator. On Windows the original trailing-separator check, followed probe or `lexists` choice, missing-file reason and subsequent directory query run in the same order. The test-only Unix helpers exercise existing assertions with real symlinks. Windows still constructs LX links and junctions.

### Traversal

- **`du.rs`** imports `Path` inside the modules using it. Unix uses device/inode pairs for deduplication, native block counts for allocation, byte lengths for apparent size and the requested native timestamp. Follow and no-follow probes are distinct. As before, a directory contributes zero bytes of its own. Windows ignores the new follow argument in its size and time helpers. The consolidated file-size calls still return one in inode mode, use the same `attributes_data` size or zero in apparent mode, and call the same `allocated` otherwise. The duplicate-entry zero case stays outside that helper. The new directory-link fixtures are Unix-only.
- **`find/entry.rs`** converts the walk's UTF-16 path to a string on non-Windows and uses the existing native link reader. It preserves literal backslashes in a Unix target. Windows keeps the same `OsStringExt::from_wide` conversion, namespace-prefix removal, separator handling and cache. The rest of the Win32 walker is outside this prototype.

## Runtime evidence

I called the applet functions with `ScratchCtx` and `MemIo` in the isolated crate described below. Each run created `a.txt` containing `hello\n` and a symlink `loop` pointing to itself. The first line reports the results of `attributes`, `find_record`, followed `meta` size and `fs_win::file_meta` size with `lstat=true` for that file. The copy lines show the returned status and stderr. Copy-out received `a.txt\n` on stdin and listing received the resulting archive.

**Main with the isolation adjustments**

```text
attributes=None record=Err(2) meta_size=Err(2) file_meta_size=Err(2)
cp a.txt out => 1 "cp: cannot stat 'a.txt': No such file or directory\n"
cp absent out => 1 "cp: cannot stat 'absent': No such file or directory\n"
cp a.txt/child out => 1 "cp: cannot stat 'a.txt/child': No such file or directory\n"
cp loop out => 1 "cp: cannot stat 'loop': No such file or directory\n"
cpio -o -H bin => 2 "cpio: a.txt: Cannot stat: No such file or directory\n1 block\n" bytes=512
cpio -t => 0 stdout=""
```

**Prototype**

```text
attributes=Some(128) record=Ok((128, 0, 6)) meta_size=Ok(6) file_meta_size=Ok(6)
cp a.txt out => 0 ""
cp absent out => 1 "cp: cannot stat 'absent': No such file or directory\n"
cp a.txt/child out => 1 "cp: cannot stat 'a.txt/child': Not a directory\n"
cp loop out => 1 "cp: cannot stat 'loop': Too many levels of symbolic links\n"
cpio -o -H bin => 0 "1 block\n" bytes=512
cpio -t => 0 stdout="a.txt\n"
```

Both archives occupied the same space. Listing the archive revealed the missing member in the baseline. The existing `explicit_bin_roundtrips` test also checks the actual member bytes. The existing `copy_out_errors_and_names` test checks that a genuinely missing operand still reports an error alongside valid files.

## Test scope and results

The full library test binary could not be built. I ran selected source modules in a temporary Cargo crate at each revision, using the repository's unchanged `winux-core` and `winux-regex`. Appendix B contains the exact harness. Both runs omitted unrelated modules and the registry, and stripped the two unconditional Win32 link directives from the copied `find/winfs.rs`. No Windows API was simulated. The prototype applet sources and their tests were otherwise the committed versions.

For the **baseline harness only**, I imported `Path`, replaced the uncompilable marker reader with a false predicate, made the link-path conversion compile, and excluded tests requiring unavailable Windows fixtures. This lets us compare runnable test names. The baseline harness cannot establish native FIFO behavior. Some existing junction tests also return early when setup fails. The clean Cargo diagnostic counts above use none of these adjustments.

| Selected modules | Baseline passed / run | Prototype passed / run |
|---|---:|---:|
| `cp` | 15 / 68 | 76 / 76 |
| `cpio` | 13 / 22 | 23 / 23 |
| `du` | 14 / 30 | 31 / 31 |
| `find` entry, filename matching and regex | 5 / 5 | 6 / 6 |
| `fs_win` | 5 / 5 | 6 / 6 |
| `mkfifo` | 4 / 11 | 12 / 12 |
| `mknod` | 5 / 12 | 12 / 12 |
| `stat` | 2 / 16 | 18 / 18 |
| `test_cmd` including bracket tests | 7 / 7 | 8 / 8 |
| **Total** | **70 / 176** | **192 / 192** |

Comparing test names found no missing baseline tests and no previously passing test that failed. The prototype run included the newly runnable link fixtures and regression cases for FIFO classification and archiving without a writer, distinct source errors, dangling links, hard-link identity and Unix link-target spelling. It did not exercise the full `find` traversal, the registry, or the linked driver.

## Windows checks and limits

I ran the first command on both revisions for each target, and the second on the prototype.

```sh
cargo check -p winux-cmds --tests --target "$target"
cargo build -p winux-cmds --target "$target"
```

| MSVC target | Main test check | Prototype test check | Prototype library build |
|---|---|---|---|
| `x86_64-pc-windows-msvc` | exit 0 | exit 0 | exit 0 |
| `aarch64-pc-windows-msvc` | exit 0 | exit 0 | exit 0 |

The commands emitted warnings. I also extracted the Windows `imp` blocks in `fs_win.rs`, `cp/winfs.rs`, `du.rs` and `mkfifo.rs` from both Git revisions and compared their bytes. All matched. The Windows FIFO reader body in `test_cmd.rs` and link reader expression in `find/entry.rs` also matched. The shared call-site changes are covered above. This Linux host had neither PowerShell nor Wine. Windows execution and the Visual Studio product build remain unverified.

This prototype preserves the existing data model. It still uses a 32-bit volume field, FILETIME precision and string paths. It does not provide full POSIX mode preservation, arbitrary non-UTF-8 names, or atomic no-replace rename for `mv`. Unix time updates reject creation-time and no-follow requests they cannot honor. Native FIFO creation is Linux-specific. The `find` backend still declares unconditional links to `kernel32` and `advapi32`. A Linux executable link remains untested until the other barriers clear.

`git diff --check` passed. The repository's C/C++ formatting script stopped because `clang-format` was unavailable. I ran `rustfmt --edition 2021 --config skip_children=true --check` on the changed Rust files. Only `fs_win.rs` showed differences. Its two formatting hunks in existing Windows code matched the baseline after removing the diff location headers, so I left them untouched.

## Appendix A · Exact Linux build diagnostics

These are the six complete blocks from the clean `cargo build -p winux-cmds` output, in compiler order. Intervening unrelated diagnostics and warnings are omitted.

```text
error[E0433]: cannot find `windows` in `os`
   --> crates/winux-cmds/src/test_cmd.rs:676:18
    |
676 |     use std::os::windows::fs::MetadataExt;
    |                  ^^^^^^^ could not find `windows` in `os`
    |
note: found an item that was configured out
   --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
    |
    = note: the item is gated behind the `windows` feature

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

error[E0433]: cannot find `windows` in `os`
   --> crates/winux-cmds/src/find/entry.rs:253:30
    |
253 |                     std::os::windows::ffi::OsStringExt::from_wide(&self.native);
    |                              ^^^^^^^ could not find `windows` in `os`
    |
note: found an item that was configured out
   --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
    |
    = note: the item is gated behind the `windows` feature
help: consider importing this trait
    |
  6 + use std::os::unix::prelude::OsStringExt;
    |
help: if you import `OsStringExt`, refer to it directly
    |
253 -                     std::os::windows::ffi::OsStringExt::from_wide(&self.native);
253 +                     OsStringExt::from_wide(&self.native);
    |

error[E0599]: no method named `file_attributes` found for struct `Metadata` in the current scope
   --> crates/winux-cmds/src/test_cmd.rs:690:11
    |
690 |     if md.file_attributes() & 0x4 == 0 {
    |           ^^^^^^^^^^^^^^^
    |
help: there is a method `file_type` with a similar name
    |
690 -     if md.file_attributes() & 0x4 == 0 {
690 +     if md.file_type() & 0x4 == 0 {
    |
```

### Cargo summaries in run order

```text
error: could not compile `winux-cmds` (lib) due to 24 previous errors; 121 warnings emitted
error: could not compile `winux-cmds` (lib) due to 18 previous errors; 120 warnings emitted
```

## Appendix B · Repeat the isolated test run

Save the following script outside the checkout. From the repository root, run it once with `5a7517d4` and once with `c4ce5d56` as the first argument. I used a scratch directory under the workspace for `TMPDIR`. The script edits only the extracted copy. The unchanged core and regex dependencies come from the checkout. The baseline test command exited 101 and the prototype exited 0.

```sh
set -eu
root=$PWD/rust2/crates
base=5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f
rev=$(git rev-parse "$1")
dest=$(mktemp -d)
git archive "$rev:rust2/crates/winux-cmds" src | tar xf - -C "$dest"
cd "$dest"
if [ "$rev" = "$base" ]; then
    sed -i '443i\    use std::path::Path;' src/du.rs
    sed -i '675,700c\fn is_fifo_marker(_: \&Ctx, _: \&str) -> bool { false }' src/test_cmd.rs
    sed -i '/^mod fifo_marker_tests/i#[cfg(windows)]' src/test_cmd.rs
    sed -i -E '/^fn (lx_|destination_link_into_source|dangling_directory_link_source|recursive_H)/i#[cfg(windows)]' src/cp/tests.rs
    sed -i -E '/^    fn (create_and_marker_shape|readonly_mode_sets_readonly_attr)/i\    #[cfg(windows)]' src/mkfifo.rs
    sed -i '/^    fn symlink_lstat/i\    #[cfg(windows)]' src/stat.rs
    sed -i '252,253c\                let os = String::from_utf16_lossy(\&self.native);' src/find/entry.rs
fi
sed -i '/^#\[link(name = /d' src/find/winfs.rs
cat > Cargo.toml <<EOF
[package]
name = "probe"
version = "0.1.0"
edition = "2021"
[dependencies]
winux-core = { path = "$root/winux-core" }
winux-regex = { path = "$root/winux-regex" }
EOF
for m in argopt chown cp cpio date du fs_win fsutil glob gnuhelp messages mkfifo mknod modemap stat test_cmd; do
    echo "pub mod $m;"
done >src/lib.rs
echo 'pub mod find { pub mod fnm; pub mod rx; pub mod entry; pub mod winfs; }' >>src/lib.rs
cargo test --lib -- cp:: cpio:: du:: test_cmd:: find:: fs_win:: stat:: mkfifo:: mknod:: --test-threads=1
```

## Appendix C · Repeat the direct applet probes

To reproduce the runtime transcript, use the same temporary crate setup in Appendix B. Replace its final test command with `cargo run --quiet` and place the following in the temporary crate's `src/main.rs` before that command. The program prints each applet's status separately from the probe process status.

```rust
use probe::{cp, cpio, fs_win};
use winux_core::test_support::{os, MemIo, ScratchCtx};
fn main() {
    let sc = ScratchCtx::new("barrier");
    let ctx = sc.ctx();
    std::fs::write(sc.path("a.txt"), b"hello\n").unwrap();
    std::os::unix::fs::symlink("loop", sc.path("loop")).unwrap();
    let p = sc.path("a.txt");
    let p = p.to_str().unwrap();
    println!(
        "attributes={:?} record={:?} meta_size={:?} file_meta_size={:?}",
        cp::winfs::attributes(p),
        cp::winfs::find_record(p),
        cp::winfs::meta(p, true).map(|m| m.size),
        fs_win::file_meta(&ctx, "a.txt", true).map(|m| m.size)
    );
    for src in ["a.txt", "absent", "a.txt/child", "loop"] {
        let mut io = MemIo::new("");
        let rc = cp::cp_cmd(&os(&[src, "out"]), &mut io.split(), &ctx).unwrap();
        println!("cp {src} out => {rc} {:?}", io.err());
    }
    let mut io = MemIo::new("a.txt\n");
    let rc = cpio::cpio_cmd(&os(&["-o", "-H", "bin"]), &mut io.split(), &ctx).unwrap();
    println!(
        "cpio -o -H bin => {rc} {:?} bytes={}",
        io.err(),
        io.output.len()
    );
    let mut list = MemIo::new("");
    list.input = std::io::Cursor::new(io.output);
    let rc = cpio::cpio_cmd(&os(&["-t"]), &mut list.split(), &ctx).unwrap();
    println!("cpio -t => {rc} stdout={:?}", list.out());
}
```
