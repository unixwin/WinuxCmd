# P03 · C117 FIFO replay on Linux

**All 12 mode checks were blocked and all 14 named failures reproduced on [main at 5a7517d4](https://github.com/unixwin/WinuxCmd/commit/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f).** The original run could not reproduce the permission symptoms because the Linux helper is a stub. Neither command created a FIFO whose permissions could be measured. No item in either set was already resolved on main.

**The original 14-ID mapping could not be verified because the repository contains no C117 ID list.** The [C117 test file](https://github.com/unixwin/WinuxCmd/blob/0dbf54eb16cbb94232f3421682eae2d55ae5d03d/rust2/crates/winuxcmd-driver/tests/fifo_modes.rs#L25-L47) has three named tests covering 12 unnumbered invocations. The [C61 baseline](https://github.com/unixwin/WinuxCmd/blob/55170b6fad389430d19a4655172b2b6b5d789645/cloud-reports/c61-wx-barrier-filesystem.md#L95-L110) has seven failing Rust tests per command. The report treats these as separate sets and uses only source locations and existing test names. All line references in the results tables point to [observations.jsonl](observations.jsonl).

## Why main fails

On non-Windows targets [the helper](../../rust2/crates/winux-cmds/src/mkfifo.rs#L348-L373) always reports no attributes, returns code 1 from `create_fifo` and maps 1 to `Invalid argument`. Both [mkfifo](../../rust2/crates/winux-cmds/src/mkfifo.rs#L535-L551) and [mknod with type p](../../rust2/crates/winux-cmds/src/mknod.rs#L334-L351) call it. The fallback generates this text without consulting Linux errno. The stub dates to `984ed4fa`.

With `umask 022`, `strace` of `mkfifo -m 660 name` on main showed no `mknod` or `mknodat` call. It exited 1 and left no node. On both native prototypes, `mknodat(…, S_IFIFO|0660)` succeeded but the resulting mode was `0640`. The [C117 candidate](https://github.com/unixwin/WinuxCmd/blob/0dbf54eb16cbb94232f3421682eae2d55ae5d03d/rust2/crates/winux-cmds/src/mkfifo.rs#L369-L415) also issued `fchmodat2(…, 0660, AT_SYMLINK_NOFOLLOW)` and produced `0660`. The equivalent trace for `mknod -m a=rw name p` under `077` showed `0600` on the prototypes and `0666` on C117. These other commits are outside main.

## C117 mode checks

Every row below represents two separate invocations in [observations.jsonl](observations.jsonl), using `mkfifo [options] name` and `mknod [options] name p`. All 12 on main returned 1, wrote empty stdout and left no node. Stderr was `mkfifo: cannot create fifo 'name': Invalid argument` or `mknod: name: Invalid argument` followed by LF. Every other side returned 0 with empty streams and created a real FIFO. The numbers below are octal modes from `lstat`.

| Evidence lines, mkfifo / mknod | Options | Umask | GNU 9.4 | C61 and C70 | C117 | Disposition on main |
|---|---|---|---|---|---|---|
| 30 / 36 | `-m 660` | 022 | 0660 | 0640 | 0660 | Blocked before mode check |
| 31 / 37 | `-m 777` | 022 | 0777 | 0755 | 0777 | Blocked before mode check |
| 32 / 38 | `-m 600` | 077 | 0600 | 0600 | 0600 | Blocked before mode check |
| 33 / 39 | `-m a=rw` | 077 | 0666 | 0600 | 0666 | Blocked before mode check |
| 34 / 40 | default | 022 | 0644 | 0644 | 0644 | Blocked before creation |
| 35 / 41 | default | 077 | 0600 | 0600 | 0600 | Blocked before creation |

The two prototypes let the kernel mask explicit modes, which reproduced a permission mismatch on six invocations. Each prototype also passed six controls. The candidate restored the requested bits after creation for explicit modes and preserved default umask behavior. It matched 12/12 here. No candidate code was applied to the report branch.

## Fourteen independently identified failures on main

The [Rust test transcript](main-tests.txt) records 9 passes and 14 failures. Each row is one failing test, with its module's `::tests::` prefix shortened below. The [observations](observations.jsonl) include every command in each test, including later calls skipped by an early failed assertion. The two invocations for the same-name `mknod` test share a directory. All other fixtures are independent. No attempt was made to read marker bytes from a native FIFO.

| Lines | Rust test | Main disposition and evidence | GNU 9.4 |
|---|---|---|---|
| 1 | `mkfifo::attached_short_value` | Creation failed for `-m600 pm`, rc 1 | rc 0, `pm` 0600 |
| 2 | `mkfifo::context_after_dashdash_is_a_name` | Creation failed for `-- --context=x` | Literal `--context=x` 0644 |
| 3–10 | `mkfifo::context_warns_but_creates` | All seven valid forms failed to create. The invalid option matched | Valid forms create 0644, including both names after `-Z` |
| 11 | `mkfifo::empty_operand_is_enoent_not_cwd` | Wrong reason for `''`, rc 1 | rc 1, `No such file or directory` |
| 12–13 | `mkfifo::existing_names_fail_with_rc1` | `p p` failed twice and left no FIFO. Pre-existing `reg` also got the wrong reason | First `p` survives. Both collisions report `File exists` |
| 14 | `mkfifo::missing_parent_is_enoent` | Wrong reason for `nodir/x`, rc 1 | rc 1, `No such file or directory` |
| 15 | `mkfifo::multiple_names_and_mixed_failure` | Three errors, neither valid name created | `ok1` and `ok2` 0644, only `nodir/bad` fails |
| 16–18 | `mknod::context_warn_on_fifo` | All three context forms failed after option processing | `pf`, `pe` and `pb` created individually, 0644 |
| 19–20 | `mknod::create_failure_follows_quotef` | Quoting matched for `nodir/x` and `''`, reason wrong | Both report `No such file or directory` |
| 21 | `mknod::exists_wording_follows_quotef` | Both `mp p` calls returned 1, no collision possible | rc 0 then 1, `mp: File exists` |
| 22 | `mknod::fifo_via_marker` | `mp p` failed before the Windows marker assertion | Native `mp` 0644 |
| 23 | `mknod::missing_parent_enoent` | Wrong reason for `nodir/x p` | rc 1, `No such file or directory` |
| 24 | `mknod::mode_applies_to_fifo` | `-m 600 m6 p` created nothing | `m6` 0600 |
| 25–29 | `mknod::type_first_char_and_check_order` | `pz` and `pp` creation failed. Three invalid argument lists matched | `q1` and `q2` 0644, all three invalid lists rejected |

The four matching validation paths (lines 9 and 27–29) return before FIFO creation. No entire test in this table passes on main. C117 matched GNU for all 29 command fixtures. Its Unix test build excludes `fifo_via_marker` and the marker-byte assertion in `type_first_char_and_check_order`. Native type was checked separately on disk.

## Evidence and verification

Linux 6.18.64 x86_64, Debian 13, Rust 1.99.1, Python 3.12.14. The reference binaries came from [Ubuntu Noble coreutils 9.4-3ubuntu6](https://archive.ubuntu.com/ubuntu/pool/main/c/coreutils/coreutils_9.4-3ubuntu6_amd64.deb) extracted locally. Package SHA-256 `0d19c3e94f04ff1aafde46701fe1783da0a068a4904adc3794c30140f1aaeb8f` matched the Noble amd64 package index.

The full `cargo build --locked --offline -p winuxcmd-driver` from `rust2` on main exited 101 with 24 compilation errors, including unconditional Windows imports in `childproc.rs:43` and `test_cmd.rs:676`. [probe.rs](probe.rs) uses the registered handlers and `winux_core::run_contained` with the original modules from each pinned commit. For the main unit build alone, the temporary copy gated two Windows-only attribute tests as in C61 Appendix B. Both handlers were compiled unmodified for the command comparisons. No Windows build or Windows marker behavior was verified.

| Version | Selected Rust unit tests passed | Command fixtures matching GNU, lines 1–29 | Mode checks matching GNU, lines 30–41 | Strict table rows matching GNU, lines 42–100 |
|---|---|---|---|---|
| Main `5a7517d4` | 9/23 | 4/29 | 0/12 | 24/59 |
| C61 `55170b6f` | 24/24 | 29/29 | 6/12 | 57/59 |
| C70 `674fe1f5` | 25/25 | 29/29 | 6/12 | 57/59 |
| C117 `0dbf54eb` | 22/22 | 29/29 | 12/12 | 59/59 |

The final 59 rows use all `strict` inputs from [mkfifo.tsv](../../rust2/gate/cases/mkfifo.tsv) and [mknod.tsv](../../rust2/gate/cases/mknod.tsv) with mask 022. This Linux comparison also checks stderr and filesystem state. The two prototype differences were `mf04-mode-777` (0755 vs 0777) and `mf05-mode-symbolic` (0444 vs 0446). The 24 matches on main are validation paths. Neither table identifies a C117 subset.

Each input ran twice in fresh directories, reversing the implementation order for the second pass. Each command had `LC_ALL=C`, `TZ=UTC0`, empty stdin and a five-second timeout. All results repeated. Each recorded step contains `[exit status, stdout, stderr, directory entries]`. Entry values contain the file type (`p` FIFO, `-` regular, `d` directory), octal mode and, for regular files, hex contents. A result equal to `"gnu"` reuses the exact GNU observation for that row.

As an independent check, the full driver from `port/linux-rust2-driver` at `4c8d8346` matched the main probe in all 100 rows. Its two FIFO modules are byte-identical to main. In a separate scratch build, overlaying the three C117 files onto that port passed all three `fifo_modes` integration tests and matched the C117 probe on all 100 rows. The driver port and overlay are comparison builds only.

## Repeat the comparisons

Run from the report branch in the repository root with Rust and Python 3.10+. Set `GNU94_BIN` to the directory containing the extracted GNU 9.4 programs. The script reads the revisions pinned in [replay.py](replay.py). Fetch the side branches if the objects are missing.

```sh
git fetch --no-tags origin codex/c61-wx-barrier-filesystem codex/c70-wx-dive-files codex/c117-wx-fifo-modes
report=cloud-reports/p03-fifo-c117
python3 "$report/replay.py" "$GNU94_BIN" > replay.jsonl 2> replay.log
cmp replay.jsonl "$report/observations.jsonl"
```

To repeat the optional full-driver check, use a fresh scratch directory. Building the port requires its locked libc dependency.

```sh
git fetch --no-tags origin port/linux-rust2-driver
s=$(mktemp -d)
git archive 4c8d8346 rust2 PROJECT_VERSION | tar -xC "$s"
cargo build --locked -p winuxcmd-driver --manifest-path "$s/rust2/Cargo.toml"
cp "$s/rust2/target/debug/winuxcmd-driver" "$s/port"
git archive 0dbf54eb rust2/crates/winux-cmds/src/mkfifo.rs rust2/crates/winux-cmds/src/mknod.rs rust2/crates/winuxcmd-driver/tests/fifo_modes.rs | tar -xmC "$s"
cargo test --locked -p winuxcmd-driver --manifest-path "$s/rust2/Cargo.toml" --test fifo_modes
python3 "$report/replay.py" "$GNU94_BIN" --drivers "$s/port" "$s/rust2/target/debug/winuxcmd-driver" > "$s/check.jsonl"
cmp "$s/check.jsonl" "$report/observations.jsonl"
```
