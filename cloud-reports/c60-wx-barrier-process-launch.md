# Linux process launch in `winux-cmds`

**The process-launch barrier is clear on Linux.** The full crate still fails
to build. Comparing each Rust error's code, message and primary file, line and
column shows that exactly the 16 launch errors disappeared, with zero new
errors. The implementation is in `8c6c02ab`, with regression tests in
`943539f9`. No registry entries, dependencies or other applets were removed
or disabled.

| Linux command from `rust2/` | Clean main | Prototype | Launch errors left |
| --- | ---: | ---: | ---: |
| `cargo build -p winux-cmds` | 24 errors | 8 errors | 0 |
| `cargo test -p winux-cmds --lib --no-run` | 40 errors | 24 errors | 0 |

The build and test compilation each exited 101 on both revisions.
In a separate Linux harness, every one of the 164 passing control tests
passed again. The prototype's broad run had 173 passes and 33 failures,
all 33 also present in the control. The test section below explains the
isolation and gives both reproduction commands.

The prototype build ended with

```text
error: could not compile `winux-cmds` (lib) due to 8 previous errors; 121 warnings emitted
```

## What still blocks Linux

Each row identifies a separate owner by the code that needs a platform
implementation or correction. Paths are relative to `rust2/crates/winux-cmds/src`.

| Barrier | Remaining build errors | Cause |
| --- | --- | --- |
| FIFO metadata in `test` | `test_cmd.rs:676:18` E0433 and `:690:11` E0599 | `is_fifo_marker` imports Windows `MetadataExt` and calls `file_attributes()` to require the system bit. |
| Disk usage fallback | `du.rs:453:30`, `:459:32`, `:462:32` E0425 | The non-Windows `imp` lacks `Path` in the signatures of `allocated`, `file_handle` and `link_handle`. |
| Native path conversion in `find` | `find/entry.rs:253:30` E0433 | `link_target` uses Windows `OsStringExt::from_wide` for a symlink path. |
| Session enumeration | `who.rs:690:19` E0282 | Both non-Windows paths build untyped empty vectors. Rust cannot infer the element type at `e.user`. |
| System information | `winsys.rs:539:9` E0308 | The non-Windows `available_processors` promises `Option<u32>` but maps a `Result` from `available_parallelism()`. |

The test build adds 16 errors in Windows-only filesystem fixtures. The
junction and LX symlink helpers are unavailable in `cp/tests.rs` (E0425 at
937, 952, 962, 979, 1005, 1017, 1033). The metadata import or attribute
reads fail in `mkfifo.rs` (602, 603, 610, 612, 615) and `test_cmd.rs` (901,
903) with E0433/E0599. The `symlink_file` references in `stat.rs` (1644,
1666) give E0433. Filtering the full crate's test names cannot bypass
compilation of these modules.

## Platform design and Windows review

I followed the local `split.rs` pattern for command construction and the
`time.rs` pattern for platform-specific process code. Rust removes unavailable
imports, foreign declarations and calls with `#[cfg]`. Ordinary `cfg!` boolean
conditions only select values or predicates that type-check on both targets.
The existing `ChildLaunch`, `ChildResolve`, `Ctx` and `Command` interfaces stay
in place. There is no new dependency or ABI change.

### Shared resolution and argv

* **Unix.** [`childproc.rs`](../rust2/crates/winux-cmds/src/childproc.rs)
  resolves explicit paths from the injected cwd and
  bare names against the injected PATH. It uses `/bin:/usr/bin` only when
  PATH is absent, resolves relative entries under that cwd, and searches
  past non-executable shadows. The Windows resolver would rewrite separators
  and look for PE images. A Unix script is handed to the kernel as a direct
  launch. The existing shebang parser checks for a missing interpreter so
  callers can still report 127. The Linux format check preserves the
  applets' 126 bad-format diagnostics. Batch suffixes have no special syntax.
  Arguments stay separate, and `env_clear()` precedes application of the
  injected environment.
* **Windows.** The resolver still calls `resolve_chain(name, ctx, 0)`. Drive
  normalization, PATH/PATHEXT order, PE detection, shell mapping and
  interpreter recursion are unchanged. The original `batch_command` still
  quotes once and calls `raw_arg` for COMSPEC's `/d /s /c` and the quoted
  command. This includes batch interpreters of scripts. Windows skips
  `env_clear()`, retaining the old environment overlay, pseudo-variable
  filter, cwd and stdio behavior.

### Priority and hangup handling

* **[`nice.rs`](../rust2/crates/winux-cmds/src/nice.rs).**
  Unix reads the caller's priority and sets the child's
  clamped priority in `pre_exec`. The command cannot run ahead of the
  adjustment. If it fails, a byte on a close-on-exec pipe tells the parent
  to issue the existing translated warning while the child continues. The
  parent drops its copy of the writer before reading. On Windows the same
  kernel32 declarations, priority mapping, `CREATE_SUSPENDED` flag, spawn
  error branch, class setting and verification, thread resume, kill on
  resume failure and exit-code fallback still run in the same order. The
  extracted `warn_niceness` writes the identical key and fallback to the same
  writer. The Windows test still normalizes the process class and asserts
  zero. Only the Unix assertion uses the current Unix priority.
* **[`nohup.rs`](../rust2/crates/winux-cmds/src/nohup.rs).**
  Unix opens `/dev/null` write-only for terminal input and
  sets SIGHUP to ignored in the child before exec. The parent never changes
  its signal disposition. Windows still opens `NUL` and applies
  `CREATE_NEW_PROCESS_GROUP` before the same spawn. The file cloning,
  stderr pipe, pump, failure diagnostics and wait are unchanged.

### Parallel children in [`xargs.rs`](../rust2/crates/winux-cmds/src/xargs.rs)

* **Arguments.** Off Windows all commands receive ordinary argv, including
  programs named `cmd`. Unix uses `/dev/tty`. On Windows the two new
  `cfg!(windows)` conditions are true, leaving the original image test, size
  budget, quoting up to `/c`, caret escaping thereafter and raw argument
  writes intact. The console path is still `CONIN$`.
* **Wait.** The Unix path polls owned children with `try_wait` and sleeps
  between scans. A completed status is cached for `wait`. A probe error
  returns the index for collection instead of spinning. On Windows the
  mutable slice at the call site coerces to the unchanged shared slice in
  `wait_any`. Both `WaitForMultipleObjects` and the existing single-handle
  polling fallback retain their original handle order, limits and timeouts.
* **Status.** Both reaping paths now pass the wait result to `child_done`.
  Unix uses `ExitStatusExt::signal` to distinguish an actual signal from
  an ordinary numeric exit. Windows still converts `code()` to `u32`,
  substitutes `0x8000_0000` for an absent code or wait error, checks zero
  and 255 first, then uses the unchanged NTSTATUS mapping. Slot release,
  fatal cleanup and ordinary nonzero handling remain in place.

The changes introduce no new user-facing messages, options or catalog keys.
The regression tests use existing output or test fixture data.

## Windows compilation

On the Linux host, I ran the following from `rust2/` on clean main and on
the prototype.

```sh
cargo check -p winux-cmds --tests --target x86_64-pc-windows-msvc
cargo check -p winux-cmds --tests --target aarch64-pc-windows-msvc
```

Both targets exited 0 on both revisions. The x86-64 test build emitted
249 warnings in each run and arm64 emitted 250 in each.

I also built the prototype library for both Windows targets.

```sh
cargo build -p winux-cmds --target x86_64-pc-windows-msvc
cargo build -p winux-cmds --target aarch64-pc-windows-msvc
```

Both commands exited 0 and produced `libwinux_cmds.rlib`. These are Rust
library builds from Linux. I did not link the Visual Studio product or
execute Windows tests. The Windows behavior assessment above rests on the
diff review and the cross-target compilation checks.

## Linux test evidence

To exercise the applet bodies despite the build failures, I used two scratch
copies of `rust2`. Each had a temporary `lib.rs` containing only the Launch
modules, `childproc`, and their dependencies. The registry and unrelated test
modules were outside this harness. The prototype used the branch's applet
sources and tests unchanged. I checked the edited sources against the files
used in the harness with `cmp`.

The **control** is a measurement of which tests could already run in
isolation. It is distinct from the clean build above. In the copy of main,
I removed the unavailable imports and Windows FFI and made the blocked
operations panic with `unimplemented!` if reached. This covered batch
command construction, the priority query, suspended launch and Windows
test setup, the process-group flag, the raw cmd tail and multi-child wait.
This cannot simulate a successful Windows launch. Both runs used the same
module list and test filters.

| Module | Control pass | Prototype pass, existing | Prototype fail, existing | New tests passed |
| --- | ---: | ---: | ---: | ---: |
| `diff3` | 5 | 5 | 0 | 0 |
| `env` | 15 | 16 | 0 | 0 |
| `install` | 19 | 19 | 0 | 0 |
| `nice` | 6 | 7 | 1 | 1 |
| `nohup` | 3 | 4 | 12 | 1 |
| `patch` | 28 | 28 | 0 | 0 |
| `sdiff` | 16 | 16 | 0 | 0 |
| `sed` | 21 | 21 | 1 | 0 |
| `split` | 14 | 14 | 0 | 0 |
| `stdbuf` | 5 | 5 | 0 | 0 |
| `time` | 2 | 2 | 0 | 0 |
| `timeout` | 2 | 3 | 7 | 0 |
| `watch` | 2 | 2 | 0 | 0 |
| `xargs` | 20 | 20 | 3 | 2 |
| `childproc` | 6 | 6 | 9 | 1 |
| **Total** | 164 | 168 | 33 | 5 |

The broad runs both exited 101. I replayed the two recipes below from
fresh Git archives. All 201 control results and all 206 prototype results
matched their original runs by name and outcome. The first runs gave
these summaries.

```text
test result: FAILED. 164 passed; 37 failed; 0 ignored; 0 measured; 81 filtered out; finished in 0.46s
test result: FAILED. 173 passed; 33 failed; 0 ignored; 0 measured; 81 filtered out; finished in 0.70s
```

I compared fully qualified names. **Every control pass remained a pass.**
All 33 failing names also failed in the control. Nine `childproc` cases expect
PE, PATHEXT or mapped Windows interpreter fixtures. The failing `nice`,
`nohup`, `timeout` and `xargs` tests use `cmd`, a Windows drive root or
System32's `ping.exe`. The remaining failure,
`sed::tests::in_place_with_backup_and_attributes`, is the same
`perm.readonly()` assertion at `sed.rs:669` in both copies. No failing test was
removed from the broad run.

I reran the following three sets by exact name on the prototype, using
`cargo test -p winux-cmds --lib -- --exact --test-threads=4` followed by
the names from the comparison. Each invocation exited 0.

* All 164 control passes, including 158 applet tests and six resolver tests.
* Four additional existing passes. The plain-text test in `env` and the
  non-PE diagnostics tests in `nohup` and `timeout` now reach their expected
  errors. The `nice` no-command test can query priority without Win32 setup.
* Five new tests. They launch real children to check a PATH shadow and
  literal argv, the child's priority versus the parent's, hangup immunity,
  the index and cached status of a later child finishing first, and the
  difference between death by SIGTERM and exiting 143.

```text
test result: ok. 164 passed; 0 failed; 0 ignored; 0 measured; 123 filtered out; finished in 0.73s
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 283 filtered out; finished in 0.01s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 282 filtered out; finished in 0.07s
```

As a control for the hangup test, I ran
`subprocess.run(["/bin/sh", "-c", "kill -HUP $$; exit 7"])` from Python.
The direct child died by SIGHUP (return code -1). Through the applet it
reached exit 7. Here `/bin/sh` resolved to `/usr/bin/dash`.

### Reproduce the prototype harness

Run from the checkout root. The temporary root module is written only in the
new copy. For a focused run of the added tests, substitute `::tests::unix_`
for the module filters. The broad command includes the known failures above.

```sh
scratch=$(mktemp -d)
git archive 943539f9 rust2 | tar -x -C "$scratch"
cd "$scratch/rust2" || exit 1
for m in diff3 env install nice nohup patch sdiff sed split stdbuf time timeout \
         watch xargs childproc argopt echo fsutil modemap chown gnuhelp glob \
         fs_win diff_engine messages
do
    printf 'pub mod %s;\n' "$m"
done > crates/winux-cmds/src/lib.rs
cargo test -p winux-cmds --lib -- diff3:: env:: install:: nice:: nohup:: \
    patch:: sdiff:: sed:: split:: stdbuf:: time:: timeout:: watch:: xargs:: \
    childproc:: --test-threads=4
```

<details>
<summary>Reproduce the scratch control used to identify runnable tests</summary>

From the checkout root, run this in a separate shell. This shows every
substitution in the control, including the explicit panic in the
Windows-specific priority test setup.

```sh
scratch=$(mktemp -d)
git archive 5a7517d4 rust2 | tar -x -C "$scratch"
cd "$scratch/rust2" || exit 1
python3 - control <<'PY'
from pathlib import Path
import sys
src=Path("crates/winux-cmds/src")
modules = "diff3 env install nice nohup patch sdiff sed split stdbuf time timeout watch xargs childproc argopt echo fsutil modemap chown gnuhelp glob fs_win diff_engine messages"
(src/"lib.rs").write_text("".join("pub mod "+name+";\n" for name in modules.split()))
if sys.argv[1]=="control":
    def replace(file,start,end,new):
        p=src/(file+".rs")
        data=p.read_text()
        a=data.index(start)
        b=data.index(end,a+len(start))
        p.write_text(data[:a]+new+data[b:])
    for file in ['childproc','nohup','xargs']:
        replace(file,'use std::os::windows::process::CommandExt as _;', '\n','')
    replace('childproc','    c.raw_arg("/d")','\n}', '    unimplemented!("COMSPEC")')
    replace('nice','#[link(name = "kernel32")]','// priority classes','')
    replace('nice','    unsafe { niceness_from_priority_class','\n}', '    unimplemented!("GetPriorityClass")')
    replace('nice','fn resume_child_main_thread','// `--help`','')
    replace('nice','    // CREATE_SUSPENDED so','\n}', '    unimplemented!("CREATE_SUSPENDED")')
    replace('nice','        unsafe {\n            SetPriorityClass','\n        let (r, out, err)', '        unimplemented!("SetPriorityClass");')
    replace('nohup','            cmd.creation_flags','\n            match cmd.spawn', '            unimplemented!("CREATE_NEW_PROCESS_GROUP");')
    replace('xargs','            let mut c = build_child_command(launch, &[], self.ctx);','\n        } else {','            unimplemented!("cmd /c")')
    replace('xargs','    use std::os::windows::io::AsRawHandle;','\n}', '    unimplemented!("WaitForMultipleObjects")')
PY
cargo test -p winux-cmds --lib -- diff3:: env:: install:: nice:: nohup:: \
    patch:: sdiff:: sed:: split:: stdbuf:: time:: timeout:: watch:: xargs:: \
    childproc:: --test-threads=4
```

</details>

## Scope and limits

This prototype addresses shared launch compilation and exercises individual
Unix launch paths. It does not establish full applet parity. In particular,
`env::spawn_ordered` still returns its existing non-Windows 127 fallback,
`time` still has placeholder non-Windows metrics, and `xargs` retains
conservative command-size accounting. The existing `nice` option parser
consumed the child's `-c` on the first test attempt. The committed test uses
`--` before the child, leaving parsing unchanged.

The Unix resolver uses the existing string interface and checks mode bits
before spawn. It cannot represent every Unix filename or decide effective
access through ACLs. Linux header checks cover ELF and shebangs, with
other registered binary formats outside the prototype. The OS still
enforces execution permissions. Only Linux was exercised for the Unix FFI
and native wait behavior. No shell was used as a reference implementation.

## Reproduction on main

The clean checkout and remote `main` both pointed to
`5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` when I created
`codex/c60-wx-barrier-process-launch`. The host was Debian GNU/Linux 13,
`x86_64-unknown-linux-gnu`, with `rustc 1.101.0 (4fe83d837 2026-12-22)`
and `cargo 1.101.0 (6b5fa4792 2026-12-16)`. I ran the following from
the repository root before editing any file. The log path is abbreviated.

```sh
cd rust2
cargo build -p winux-cmds >before.log 2>&1
echo "$?"
```

Cargo exited 101. The final line was

```text
error: could not compile `winux-cmds` (lib) due to 24 previous errors; 121 warnings emitted
```

The command registry builds all modules together. The launch group accounts
for 16 errors in four files. Seven are unavailable Windows trait imports
(E0433). The other nine are calls to those traits (E0599).

| Module | Imports | `raw_arg` | `creation_flags` | `as_raw_handle` | Total |
| --- | ---: | ---: | ---: | ---: | ---: |
| `childproc.rs` | 1 | 2 | 0 | 0 | 3 |
| `nice.rs` | 2 | 0 | 1 | 1 | 4 |
| `nohup.rs` | 1 | 0 | 1 | 0 | 2 |
| `xargs.rs` | 3 | 2 | 0 | 2 | 7 |

## Original launch diagnostics

These are the complete launch error blocks from the Linux build in compiler
order. The intervening diagnostics concern other modules.

```text
error[E0433]: cannot find `windows` in `os`
  --> crates/winux-cmds/src/childproc.rs:43:14
   |
43 | use std::os::windows::process::CommandExt as _;
   |              ^^^^^^^ could not find `windows` in `os`
   |
note: found an item that was configured out
  --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
   |
   = note: the item is gated behind the `windows` feature

error[E0433]: cannot find `windows` in `os`
   --> crates/winux-cmds/src/nice.rs:336:18
    |
336 |     use std::os::windows::io::AsRawHandle;
    |                  ^^^^^^^ could not find `windows` in `os`
    |
note: found an item that was configured out
   --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
    |
    = note: the item is gated behind the `windows` feature

error[E0433]: cannot find `windows` in `os`
   --> crates/winux-cmds/src/nice.rs:337:18
    |
337 |     use std::os::windows::process::CommandExt;
    |                  ^^^^^^^ could not find `windows` in `os`
    |
note: found an item that was configured out
   --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
    |
    = note: the item is gated behind the `windows` feature

error[E0433]: cannot find `windows` in `os`
  --> crates/winux-cmds/src/nohup.rs:54:14
   |
54 | use std::os::windows::process::CommandExt as _;
   |              ^^^^^^^ could not find `windows` in `os`
   |
note: found an item that was configured out
  --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
   |
   = note: the item is gated behind the `windows` feature

error[E0433]: cannot find `windows` in `os`
   --> crates/winux-cmds/src/xargs.rs:110:14
    |
110 | use std::os::windows::process::CommandExt as _;
    |              ^^^^^^^ could not find `windows` in `os`
    |
note: found an item that was configured out
   --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
    |
    = note: the item is gated behind the `windows` feature

error[E0433]: cannot find `windows` in `os`
    --> crates/winux-cmds/src/xargs.rs:1810:18
     |
1810 |     use std::os::windows::io::AsRawHandle;
     |                  ^^^^^^^ could not find `windows` in `os`
     |
note: found an item that was configured out
    --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
     |
     = note: the item is gated behind the `windows` feature

error[E0433]: cannot find `windows` in `os`
    --> crates/winux-cmds/src/xargs.rs:1837:26
     |
1837 |             use std::os::windows::io::AsRawHandle as _;
     |                          ^^^^^^^ could not find `windows` in `os`
     |
note: found an item that was configured out
    --> /rustc/4fe83d837d4fb63f0c49e9bf5c74ea07cb8ced25/library/std/src/os/mod.rs:62:4
     |
     = note: the item is gated behind the `windows` feature

error[E0599]: no method named `raw_arg` found for struct `Command` in the current scope
   --> crates/winux-cmds/src/childproc.rs:745:7
    |
745 |     c.raw_arg("/d").raw_arg("/s").raw_arg("/c");
    |       ^^^^^^^ method not found in `Command`

error[E0599]: no method named `raw_arg` found for struct `Command` in the current scope
   --> crates/winux-cmds/src/childproc.rs:746:7
    |
746 |     c.raw_arg(format!("\"{inner}\""));
    |       ^^^^^^^ method not found in `Command`

error[E0599]: no method named `creation_flags` found for struct `Command` in the current scope
   --> crates/winux-cmds/src/nice.rs:338:9
    |
338 |     cmd.creation_flags(CREATE_SUSPENDED);
    |         ^^^^^^^^^^^^^^ method not found in `Command`

error[E0599]: no method named `as_raw_handle` found for struct `Child` in the current scope
   --> crates/winux-cmds/src/nice.rs:361:28
    |
361 |         let handle = child.as_raw_handle() as *mut core::ffi::c_void;
    |                            ^^^^^^^^^^^^^ method not found in `Child`

error[E0599]: no method named `creation_flags` found for struct `Command` in the current scope
   --> crates/winux-cmds/src/nohup.rs:377:17
    |
377 |             cmd.creation_flags(0x00000200 /* CREATE_NEW_PROCESS_GROUP */);
    |                 ^^^^^^^^^^^^^^ method not found in `Command`

error[E0599]: no method named `raw_arg` found for struct `Command` in the current scope
    --> crates/winux-cmds/src/xargs.rs:1440:23
     |
1440 |                     c.raw_arg(cmd_escape_arg(a));
     |                       ^^^^^^^ method not found in `Command`

error[E0599]: no method named `raw_arg` found for struct `Command` in the current scope
    --> crates/winux-cmds/src/xargs.rs:1442:23
     |
1442 |                     c.raw_arg(quote_windows_arg(a));
     |                       ^^^^^^^ method not found in `Command`

error[E0599]: no method named `as_raw_handle` found for struct `Child` in the current scope
    --> crates/winux-cmds/src/xargs.rs:1823:30
     |
1823 |             .map(|r| r.child.as_raw_handle() as *mut core::ffi::c_void)
     |                              ^^^^^^^^^^^^^ method not found in `Child`

error[E0599]: no method named `as_raw_handle` found for struct `Child` in the current scope
    --> crates/winux-cmds/src/xargs.rs:1843:58
     |
1843 |             let s = unsafe { WaitForSingleObject(r.child.as_raw_handle() as *mut _, 0) };
     |                                                          ^^^^^^^^^^^^^ method not found in `Child`
```
