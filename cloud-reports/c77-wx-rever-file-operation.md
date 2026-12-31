# C77 file operations — WinuxCmd re-verification

**661 distinct probes against GNU coreutils 9.7 (Debian 9.7-3)** yielded **371 matches, 286 PRODUCT and 4 VERSION-SUSPECT**. The most consequential results were successful commands operating on a different file. With two names differing only by raw `ff` versus UTF-8 `ef bf bd`, `shred` and `truncate` modified the second file when asked for the first. With empty siblings `a` and `a\b`, `rmdir -p 'a\b'` removed both.

These are Linux observations of the Rust applets from [main at 5a7517d4](https://github.com/unixwin/WinuxCmd/commit/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f). **124 PRODUCT rows involve WinuxCmd's own fixed non-Windows results** for operations such as metadata lookup. They establish a Linux parity gap and give no verdict on the corresponding Windows implementation. The other 162 PRODUCT rows include intentional Windows spelling and permission conventions where those conflict with GNU on Linux. Counts refer to probes. Several probes exercise the same behavior.

[Per-probe verdicts and short witnesses](c77-wx-rever-file-operation/triage.tsv) · [Raw observations](c77-wx-rever-file-operation/results.jsonl) · [Reduced PRODUCT fixtures and results](c77-wx-rever-file-operation/minimized.jsonl) · [Probe definitions](c77-wx-rever-file-operation/cases.py)

## Results

**Process** counts any difference in stdout, stderr or exit status. **Tree only** counts additional differences invisible on all three channels. All 55 of these had two zero exits and empty streams. **Quiet** includes every differing probe where both commands exited zero with empty stderr, including changed stdout. **Host** is the subset of PRODUCT described above.

| Applet | Probes | Match | PRODUCT | Host | VERSION-SUSPECT | Process | Tree only | Quiet |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| cp | 31 | 4 | 25 | 25 | 2 | 27 | 0 | 0 |
| mv | 28 | 5 | 21 | 21 | 2 | 23 | 0 | 0 |
| rm | 21 | 3 | 18 | 18 | 0 | 16 | 2 | 2 |
| ln | 24 | 4 | 20 | 20 | 0 | 20 | 0 | 0 |
| install | 80 | 59 | 21 | 2 | 0 | 3 | 18 | 18 |
| mkdir | 64 | 33 | 31 | 0 | 0 | 6 | 25 | 27 |
| rmdir | 33 | 20 | 13 | 0 | 0 | 11 | 2 | 3 |
| touch | 23 | 3 | 20 | 20 | 0 | 18 | 2 | 2 |
| stat | 20 | 2 | 18 | 18 | 0 | 18 | 0 | 0 |
| readlink | 95 | 38 | 57 | 0 | 0 | 57 | 0 | 52 |
| realpath | 51 | 26 | 25 | 0 | 0 | 25 | 0 | 21 |
| shred | 43 | 41 | 2 | 0 | 0 | 1 | 1 | 1 |
| truncate | 36 | 34 | 2 | 0 | 0 | 0 | 2 | 2 |
| dd | 112 | 99 | 13 | 0 | 0 | 10 | 3 | 12 |
| Total | 661 | 371 | 286 | 124 | 4 | 235 | 55 | 140 |

The overlapping channel counts were 119 stdout, 145 stderr and 139 exit status. GNU 9.7 and 9.1 agreed on 653 probes. Of those, 284 differed from WinuxCmd. The eight GNU disagreements were all `cp` or `mv` option cases, checked separately below.

## PRODUCT — successful operations on wrong names or bytes

In these examples `F` denotes the one-byte filename `ff` and `R` the three-byte filename `ef bf bd` (U+FFFD). They are distinct directory entries. The runner passes raw POSIX arguments directly. The quoted examples show argument boundaries. Each example starts from a fresh directory. Hex pairs represent bytes.

| Probe and setup | GNU 9.7 | WinuxCmd |
|---|---|---|
| `truncate.raw-pair` · `F=x`, `R=y`, `truncate -s 0 F` | Empties F, keeps R | Keeps F, empties R |
| `shred.raw-pair` · same files, `shred -n0 -zx F` | F becomes `00`, R retains `79` | F retains `78`, R becomes `00` |
| `rmdir.pair` · F and R empty directories, `rmdir F` | Leaves R | Leaves F |
| `dd.from-pair` and `install.from-pair` · `F=x`, `R=y`, read F | Emits or copies `78` | Emits or copies `79` |
| `dd.into-pair` and `install.into-pair` · only R exists at destination, write `78` to F | Creates F and preserves R | Replaces R, leaves F absent |
| `readlink.pair` · F points to `a`, R to `b`, `readlink F` | `61 0a` | `62 0a` |
| `mkdir.ff-only` · `mkdir F` in an empty directory | Creates F | Creates R |
| `readlink.raw-ff` · `l` stores byte `ff`, `readlink l` | `ff 0a` | `ef bf bd 0a` |
| `dd.record-ff` · stdin `ff`, `dd conv=ascii cbs=1 status=none` | `ff 0a` | `ff 8e` |
| `dd.record-space` · same command, stdin `40` (EBCDIC space) | `0a` | `20 8e` |

All rows above exited zero on both sides with empty stderr. Without R, attempts to read F with `install` or `dd` fail in WinuxCmd, and `truncate -s 0 F` creates a new R beside the untouched F. `mkdir` and `rmdir` replace malformed argv bytes as well. At 85 copies of `ff` the replacement spelling still fits. At 86, the applets report `Invalid argument` while GNU succeeds. Under `LC_ALL=C` the separate `mkdir.utf8` and `rmdir.utf8` controls with valid `é` match on disk but differ on verbose quoting. GNU emits `''$'\303\251'` and WinuxCmd emits raw UTF-8 inside single quotes.

**Byte coverage.** 261 probes contained the complete ascending `0x80` through `0xFF` sequence in an argument, fixture, link text or stdin. In `readlink.raw-high`, GNU stdout was 129 bytes including LF versus 385 in WinuxCmd. The `-n` and `-z` variants retain the replacement behavior. Plain `dd` transferred the full range correctly from stdin and files and into output files. Of 78 probes with the full range on stdin, only `dd.conv-ascii` and `dd.record-many` differed.

The `dd` conversion changes the **record delimiter** even for single input byte `00`. With `ff` and no `cbs`, both output `ff`. Adding `of=b` to the one-byte record probe moves the difference into the file with both streams empty (`dd.record-out`). [CopyState](../rust2/crates/winux-cmds/src/dd.rs#L1709) takes the newline and space through the translation table even for conversion to ASCII. This is distinct from UTF-8 replacement in [readlink](../rust2/crates/winux-cmds/src/readlink.rs#L147).

## PRODUCT — generated paths and canonical names

104 probes included a literal backslash in a name, target, path argument or backup suffix. Of these, 78 differed. No separator normalization was applied in the comparison. In the table `W` abbreviates the absolute working directory `/workspace/scratch/wx-case`. The same directory name was reused for each side.

| Short witness | GNU 9.7 | WinuxCmd |
|---|---|---|
| `rmdir.sibling-bs` · empty `a` and `a\b`, `rmdir -p 'a\b'` | Removes only `a\b` | Removes both, exit 0 |
| `rmdir.p-backslash` · same command without sibling `a` | Removes target, exit 0 | Removes target, then fails trying `a`, exit 1 |
| `install.dir-bs` · `install -d 'a\b'` | Creates only `a\b` | Also creates `a` |
| `install.short-base` · file `a\b` and directory `d`, `install 'a\b' d` | Creates `d/a\b` | Creates `d/b` |
| `install.name-conflict` · regular file `a`, `install -D a 'a\b/b'` | Creates `a\b/b` | Fails with `Not a directory` |
| `readlink.raw-solo` · `l` stores `5c`, `readlink l` | `5c 0a` | `2f 0a` |
| `readlink.short-drive` · `l` stores `C:\` | `C:\` plus LF | `/c/` plus LF |
| `realpath.short-slash` and `readlink.short-slash` · absent `a\b`, default `realpath` or `readlink -f` | `W/a\b` | `W/a/b` |
| `realpath.normal-end` · regular file named `a\` | Resolves the literal name | Fails with `Not a directory` |
| `realpath.normal-regular-slash` · regular file `a`, `realpath a/` | Fails with `Not a directory` | Prints `W/a`, exit 0 |
| `realpath.normal-dangling` · `l` points to absent `a` | `W/a` | `WW/a`, duplicating the absolute prefix |
| `realpath.lex-dangling` · same fixture, `realpath -m l` | `W/a` | `W/l` |

The canonical path cases also have `readlink` counterparts. With `-e`, the existing `a\` fails lookup in WinuxCmd. With `-m` its last backslash is dropped. The `short-link` cases isolate a link to an existing raw `ff` filename and show U+FFFD in the rendered canonical path. The `exist-ff` cases instead pass that byte as the operand and fail lookup. See [rmdir's parent scan](../rust2/crates/winux-cmds/src/rmdir.rs#L79), [install's directory scan](../rust2/crates/winux-cmds/src/install.rs#L228) and [basename selection](../rust2/crates/winux-cmds/src/install.rs#L982), [canonicalization](../rust2/crates/winux-cmds/src/canon.rs#L151) and [shell display](../rust2/crates/winux-core/src/path.rs#L727).

## PRODUCT — creation modes

File and directory modes come from `lstat` after execution. There were 31 mode-only differences, 22 in `mkdir` and 9 in `install`. Two additional rows included a mode difference alongside other changes (`mv.overwrite` and `install.into-pair`).

| Probe family | GNU 9.7 | WinuxCmd |
|---|---|---|
| `mkdir.short-owner` · `mkdir -m700 a`, mask `022` | `0700` | `0755` |
| `mkdir.short-mode` · `mkdir -m0 a`, mask `022` | `0000` | `0555` |
| `mkdir.leaf-022` · `mkdir -p -m 750 d/e` | `d` is `0755`, `e` is `0750` | Both `0755` |
| `install.short-parent` · `install -D a d/b`, mask `000` | Parent `0755` | Parent `0777` |
| `install.d-mask-077` · `install -d d/e`, mask `077` | Both `0755` | Parent `0700`, leaf `0755` |

In the 18-mode `mkdir` sweep 16 differed. Only `755` and `a=rx` matched. The Linux path through [apply_creation_mode](../rust2/crates/winux-cmds/src/modemap.rs#L395) changes writability and the non-Windows ACL function returns an error. All 36 explicit valid `install -m` file and directory cases matched. Intermediate `install -D` and `install -d` directories differed at masks `000`, `002`, `027` and `077`, with `022` matching.

For masks `000 002 022 027 077` in order, both implementations created ordinary `dd` and `truncate` files as `0666 0664 0644 0640 0600` and default `mkdir` directories as `0777 0775 0755 0750 0700`. The WinuxCmd `cp`, `mv` and `touch` creation sweeps produced no destination, so no mode was inferred for those missing paths.

## PRODUCT — limits of the Linux host

The `host` entries in the ledger isolate cases involving the non-Windows branches in [cp/winfs.rs](../rust2/crates/winux-cmds/src/cp/winfs.rs#L964), [fs_win.rs](../rust2/crates/winux-cmds/src/fs_win.rs#L1922) and [install.rs](../rust2/crates/winux-cmds/src/install.rs#L479). The original helpers were used unchanged. The following reductions show why full-range payloads, backslashes and permissions in these rows cannot be taken as proof of corruption or mode changes on Windows.

| Witnesses | Reproduced difference |
|---|---|
| `cp.empty`, `mv.empty` | With empty `a`, run `cp a b` or `mv a b`. GNU creates `b`, WinuxCmd reports `cannot stat 'a'` and exits 1. Existing directory targets, same-file checks and backups also hit lookup failures. |
| `cp.target-dir`, `cp.short-parents` | Missing `-t x` reports `Invalid argument` versus GNU's `No such file or directory`. With `--parents` an existing directory is rejected. |
| `rm.file`, `rm.short-force`, `rm.short-ask` | Existing `a` looks absent. `rm -f a` silently leaves it in place. `rm -i a` reports a missing file instead of prompting. |
| `ln.hard`, `ln.symbolic-plain`, `ln.short-force` | Hard link, ordinary symlink and replacement fail with `Operation not permitted`. In `ln.one` the generated diagnostic path is `.\a` versus GNU `./a`. |
| `touch.create-022`, `touch.short-fixed`, `touch.short-utc` | Creation fails. `touch -c -d @0 a` silently leaves both times at 1600000000 seconds instead of 0. `-t 01010000` is rejected. |
| `stat.short` | `stat -c %n a` on an empty file gives `61 0a` and exit 0 in GNU, empty stdout with `cannot statx` and exit 1 in WinuxCmd. |
| `install.short-preserve` | `install -p a b` succeeds on both sides. Only GNU preserves the fixed source modification time. |

## VERSION-SUSPECT — update policy

The four rows are `cp.update`, `cp.parser-fail`, `mv.update` and `mv.parser-fail`. With `--update=none-fail` and an existing destination, GNU 9.7 reports `not replacing 'b'`. Without operands it reports a missing operand. WinuxCmd rejects the value in both cases. **GNU 9.4 (Ubuntu 9.4-3ubuntu6) matched WinuxCmd byte for byte on all four**, including stderr and status. GNU 9.1 (Debian 9.1-1) rejects any argument to `--update`.

For the other four controls, GNU 9.4 agreed with 9.7. The `parser-none` rows match WinuxCmd too. Both `update-skip` rows are PRODUCT because WinuxCmd accepts `--update=none`, then fails to find the source. The lookup failure persists without that option. [Eight control reruns](c77-wx-rever-file-operation/update-9.4.jsonl) are excluded from the probe count.

## Method and reproduction

- Tested project version `1.2.11` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` on Debian 13.7, Linux 6.18.64 x86_64, overlay filesystem, uid 1000. All 14 `/usr/bin` executables reported coreutils 9.7. The runner used Python 3.12.14 and rustc 1.101.0 (4fe83d837 2026-12-22). System GNU bash **5.2.37(1)-release (x86_64-pc-linux-gnu), UNCALIBRATED**, served only for orchestration. No Bash behavior was used as an oracle.
- The full Rust gate driver failed to compile on Linux, including unconditional `std::os::windows` imports. [driver.py](c77-wx-rever-file-operation/driver.py) builds a separate offline probe crate. It symlinks the unmodified applets and helpers, uses `winux-core` directly, selects the 14 registry rows and copies the original `run`, `ProcessHost` and `run_direct` logic. Abort-only guards satisfy unused Windows dependencies for `install --strip` and `truncate -o`. Neither path was exercised. The experiment covers the direct Rust library on Linux. It does not cover the Windows executable, WPM, FFI or a shell dispatcher. No relative `ln` mode or out-of-group applet was probed.
- [run.py](c77-wx-rever-file-operation/run.py) passes a byte-preserving argument vector and binary stdin, with matching bare GNU command names in `argv[0]`. Both sides receive `LC_ALL=C`, `TZ=UTC0`, `PATH=/usr/bin:/bin`, the same process umask and matching `__RUBASH_UMASK`. Each invocation uses a new fixture at the same absolute path. Each case runs GNU 9.7, WinuxCmd and GNU 9.1, then repeats in reverse order. A timeout, signal, host failure or unstable result stops the run.
- Compare raw stdout, raw stderr and integer exit status without filtering. Compare the complete final tree by path, type, permission and special bits, regular-file bytes, link counts and symlink target bytes. Mode is captured before granting any access needed to inspect a result. `shred` cases use disposable regular files, zero random passes and deterministic final states. Only explicit timestamp cases compare times. Fixed-time `touch` probes record nanoseconds. Preservation probes test whether the destination mtime equals the source's initial 1600000000 seconds. Wall-clock times, inode numbers and transient writes are outside the comparison.
- [triage.py](c77-wx-rever-file-operation/triage.py) requires a reviewed finding and a reproducing witness for every difference. PRODUCT means a repeatable contradiction of the system GNU behavior. VERSION-SUSPECT means observed version drift plausibly explains the discrepancy. [minimize.py](c77-wx-rever-file-operation/minimize.py) also reduces each PRODUCT independently by testing fixture, payload and selected option deletions or simplifications. It retains the exit pair, exact stderr bytes, stdout presence and set of differing fields. All 286 final fixtures were rerun on all three executables. 130 shrank further under these rules. These are local reductions with a separate short witness per finding, without a claim of global minimality.
- In the JSON lines `gnu` means 9.7, `wx` means the Linux applet and `legacy` means 9.1 in the main file or 9.4 in the control file. The string `"gnu"` reuses an identical observation. Streams, file data and symlink targets are hex. Recover byte names in tree keys with Python `os.fsencode` after JSON decoding. In `minimized.jsonl`, argv excludes the applet and uses hex. Nodes are `[name_hex, kind, octal_mode, data_hex]`, where `f/d/l` denote file, directory and symlink. `"original"` refers to the observation with that ID in `results.jsonl`.

### Replay from the checkout root

Use an unused scratch directory for `s` and an absent path for `work`. The recorded absolute `work` path is required for exact comparison of absolute output bytes. The two extra GNU packages are extracted locally. A fresh rebuild and replay reproduced all four evidence files byte for byte. To run one probe, add `--id rmdir.sibling-bs` or another ledger ID to the first `run.py` command and choose a separate output file. The triage and reduction commands expect the full run.

```sh
set -eu
export PATH="$HOME/.cargo/bin:$PATH"
cd cloud-reports/c77-wx-rever-file-operation
s=/workspace/scratch/c77-file-replay-$$
mkdir "$s"
work=/workspace/scratch/wx-case
curl -fsSL https://deb.debian.org/debian/pool/main/c/coreutils/coreutils_9.1-1_amd64.deb -o "$s/91.deb"
curl -fsSL https://archive.ubuntu.com/ubuntu/pool/main/c/coreutils/coreutils_9.4-3ubuntu6_amd64.deb -o "$s/94.deb"
echo "61038f857e346e8500adf53a2a0a20859f4d3a3b51570cc876b153a2d51a3091  $s/91.deb" | sha256sum -c -
echo "0d19c3e94f04ff1aafde46701fe1783da0a068a4904adc3794c30140f1aaeb8f  $s/94.deb" | sha256sum -c -
dpkg-deb -x "$s/91.deb" "$s/91"
dpkg-deb -x "$s/94.deb" "$s/94"
python3 driver.py "$s/build"
wx="$s/build/target/debug/wx-file-probe"
python3 run.py "$wx" "$s/91" "$s/results.jsonl" --work "$work"
python3 run.py "$wx" "$s/94" "$s/update-9.4.jsonl" --work "$work" \
  --id cp.update --id cp.parser-fail --id cp.update-skip --id cp.parser-none \
  --id mv.update --id mv.parser-fail --id mv.update-skip --id mv.parser-none
python3 triage.py "$s/results.jsonl" "$s/update-9.4.jsonl" > "$s/triage.tsv"
python3 minimize.py "$wx" "$s/91" "$work" "$s/results.jsonl" "$s/minimized.jsonl"
for f in results.jsonl update-9.4.jsonl triage.tsv minimized.jsonl
do
  cmp "$f" "$s/$f"
done
```
