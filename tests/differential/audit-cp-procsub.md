# P07 · Bare cp and process substitution (C113)

**Four of the five C113 cases still fail on Rubash main.** With a closed
source descriptor, main already reports the GNU error and the consumer
receives EOF. C113 matches GNU in all five cases. Across the
[full results](results-cp-procsub.tsv), main matched 5 of 20 cases.
C113 matched 15 in process and delegated the other five to GNU cp.

## Revisions and ownership

* WinuxCmd main was [5a7517d4](https://github.com/unixwin/WinuxCmd/commit/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f).
* Rubash main was [305f14c0d](https://github.com/unixwin/rubash/commit/305f14c0d43e6380fdd6825da6b3515f0367f0a2).
  It is the sole parent of [C113, e554ac444](https://github.com/unixwin/rubash/commit/e554ac444ce948f22ac5df7d0a6fe20283f40c04).
  Both builds used clean source trees and separate Cargo target directories.

Rubash [dispatches bare cp](https://github.com/unixwin/rubash/blob/305f14c0d43e6380fdd6825da6b3515f0367f0a2/src/executor/external_file_builtins/mod.rs#L205)
to its own implementation. Main reads descriptor sources through the shell
but [writes to a filesystem path](https://github.com/unixwin/rubash/blob/305f14c0d43e6380fdd6825da6b3515f0367f0a2/src/executor/external_file_builtins/cp_rm.rs#L476-L606).
The displayed destination may exist only in the shell's descriptor table.
[C113](https://github.com/unixwin/rubash/blob/e554ac444ce948f22ac5df7d0a6fe20283f40c04/src/executor/external_file_builtins/cp_rm.rs#L332-L345)
recognizes a process substitution and appends through its active binding
for descriptor bytes and regular files. The shell retains control of EOF.

The [WinuxCmd dispatcher](../../src/commands/cp.cpp#L206) runs a separate
Rust command. A probe against WinuxCmd main's [path module](../../rust2/crates/winux-core/src/path.rs#L150-L203)
returned `Some(1)` and `Some("CONOUT$")` from `pseudo_device_std_fd` and
`resolve_pseudo_device` for `/dev/fd/1`. Both returned `None` for
`/dev/fd/8`, `/dev/fd/62`, `/dev/fd/63` and `/proc/self/fd/8`.
The device table test passed. The wider path suite passed 15 of 16 tests.
The unrelated [temporary directory test](../../rust2/crates/winux-core/src/path.rs#L1134-L1144)
requires a Windows drive letter and saw Linux `/tmp`. No Windows executable
was exercised. The differential measures the shell that owns these bindings.

## Five C113 cases

Entries give the script exit status and stdout as escaped bytes.
The first four GNU and C113 runs had empty stderr. For those rows, main
printed `cp: cannot create regular file 'PATH': No such file or directory\n`
with the path in the last column.

| Case | GNU 9.4 and C113 | Rubash main | Main diagnostic |
| --- | --- | --- | --- |
| `cp <(echo x) >(cat)` | 0, `x\n` | 1, empty | `/dev/fd/62` |
| File containing `x\n` to `>(cat)` | 0, `x\n` | 1, empty | `/dev/fd/63` |
| Bytes `61 00 ff 62` to `>(cat; echo eof; exit 7)` | 0, `a\x00\xffbeof\n` | 1, `eof\n` | `/dev/fd/62` |
| Write a, copy x, write y, close fd 8 and wait | 0, `a\nx\ny\neof\n` | 0, `a\ny\neof\n` | `/dev/fd/8` |
| `cp /dev/fd/8 >(cat; echo eof) 8<&-` | 1, `eof\n` | 1, `eof\n` | Same on all three |

For the closed source, all three wrote exactly
`cp: cannot stat '/dev/fd/8': No such file or directory\n` to stderr.
The persistent writer's final `wait` masks the failed copy on main.
Saving `$?` immediately after `cp` gave 1 on main and 0 on GNU and C113.

## Additional evidence

* Saving the copy status also exposed the dropped file bytes when the
  destination was `/dev/fd/8` or `/proc/self/fd/8`. GNU and C113 preserved
  both surrounding writes and delivered a single EOF marker in each case.
* Waiting for the consumer by PID gave consumer/copy statuses of 7/1 on
  main and 7/0 on GNU and C113. The 262,400-byte file reached GNU and C113
  consumers intact. Main delivered zero bytes. Copying from `/dev/null`
  also failed on main and succeeded on GNU and C113.
* Main already matched GNU for missing and directory sources, and for
  both a descriptor and a regular file copied to an ordinary file.
  The latter two created exactly `x\n`. C113 retained all four results.
* With multiple sources, `-t`, `-R`, `-u` and `--remove-destination`, C113
  executed the pinned external GNU cp exactly once per case. Main handled
  each internally and differed in all five. These rows verify delegation.
  The TSV records the complete diagnostics for each case.

## Reproduction

The reference used native x86-64 Linux, GNU Bash 5.3.20 built from
[Rubash's pinned source](https://github.com/caomengxuan666/bash-source-mirror/commit/9c465866b7d849378369ef700cbe2965aa9691e3)
and upstream [GNU coreutils 9.4](https://ftp.gnu.org/gnu/coreutils/coreutils-9.4.tar.xz)
(archive SHA-256 `ea613a4cf44612326e917201bbbcdfbd301de21ffc3b59b6e5c07e040b275e52`).
Bash's `subst.c:6362 process_substitute` exposes the pipe through
`subst.c:6333 make_dev_fd_filename`. The child launched by
`execute_cmd.c:5771 execute_disk_command` can open it in coreutils
`src/copy.c:1235 copy_reg`. The [replay script](cp-procsub.py) checks the
9.4 banners for both cp and cat and restricts PATH to that build.

Build each Rubash revision with `cargo build --locked --bin rubash` in
its own checkout. From WinuxCmd, run with Python 3.9+ and strace on Linux.

```sh
python3 tests/differential/cp-procsub.py \
  --gnu-bin /path/to/coreutils-9.4/src --bash /path/to/bash-5.3.20/bash \
  --main /path/to/rubash-main/target/debug/rubash \
  --c113 /path/to/rubash-c113/target/debug/rubash > replay.tsv
```

Each script ran in a fresh directory under `LC_ALL=C` with a ten-second
timeout. The runner compares exit status, stdout, stderr and output file
bytes before shortening the large payload to its digest. It records main
differences and fails on a C113 mismatch or unexpected execution route.
Three complete runs produced identical TSVs. Five additional untraced runs
of the original five scripts reproduced all three engines' results.
C113's own `cargo test --locked --test cli_tests dev_fd_operands::cp_`
also passed all five tests.
