# Linux process launch in `winux-cmds`

## Reproduction on main

The clean checkout and remote `main` both pointed to
`5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` when I created
`codex/c60-wx-barrier-process-launch`. The host was Debian GNU/Linux 13,
`x86_64-unknown-linux-gnu`, with `rustc 1.101.0 (4fe83d837 2026-12-22)`
and `cargo 1.101.0 (6b5fa4792 2026-12-16)`. I ran the following from
the repository root before editing any file.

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
