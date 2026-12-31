# C79 · WinuxCmd utility re-verification

**1,297 distinct probes · 1,191 exact matches · 105 PRODUCT · 1 VERSION-SUSPECT**

The highest-impact result was **silent redirection to a different file name**. With a one-byte `0xff` output name, `uniq` and stable `sort` both returned success and could truncate an existing file named `ef bf bd`. The same conversion selected the wrong input for `head`, `tail`, `uniq` and `sort`. All 512 isolated high-byte **record data** checks passed.

**Permission bits agreed** across the creation and overwrite tests. Masking out the owner write bit still broke `sort` because it reopened the newly created file. **Backslashes** survived the output-path tests, including symlink targets. `namei` split a literal backslash in a file operand and failed to follow symlink targets.

[Per-probe verdicts](c79-wx-rever-utility/verdicts.tsv) · [Corpus](c79-wx-rever-utility/cases.py) · [Full observations](c79-wx-rever-utility/results.jsonl) · [Reduced inputs](c79-wx-rever-utility/minima.py) · [Reduced observations](c79-wx-rever-utility/minima.jsonl)

## Scope and counts

Tested `unixwin/WinuxCmd` at `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f`, the `main` base for `codex/c79-wx-rever-utility`. The subject was the Rust command library on Linux. The Windows executable and Windows ACL behavior remain untested. Only stable or keyed `sort` invocations were in scope.

| Applet | Probes | Match | PRODUCT | VERSION-SUSPECT |
|---|---:|---:|---:|---:|
| date | 50 | 44 | 6 | 0 |
| seq | 29 | 27 | 2 | 0 |
| expr | 38 | 32 | 6 | 0 |
| factor | 28 | 21 | 7 | 0 |
| sleep | 20 | 19 | 1 | 0 |
| yes | 14 | 2 | 12 | 0 |
| true | 11 | 11 | 0 | 0 |
| false | 11 | 11 | 0 | 0 |
| echo | 24 | 21 | 3 | 0 |
| printf | 41 | 32 | 8 | 1 |
| printenv | 21 | 18 | 3 | 0 |
| env | 28 | 25 | 3 | 0 |
| dirname | 34 | 33 | 1 | 0 |
| basename | 41 | 38 | 3 | 0 |
| pathchk | 32 | 26 | 6 | 0 |
| head | 190 | 188 | 2 | 0 |
| tail | 190 | 188 | 2 | 0 |
| uniq | 215 | 210 | 5 | 0 |
| sort | 256 | 245 | 11 | 0 |
| **GNU coreutils 9.7 subtotal** | **1,273** | **1,191** | **81** | **1** |
| namei (util-linux 2.41.5) | 24 | 0 | 24 | 0 |
| **Total** | **1,297** | **1,191** | **105** | **1** |

Counts are by input, so variants of the same behavior count separately. Stdout differed in 65 probes, stderr in 35, process termination in 34 and filesystem results in 8. These overlap. **102** differed on at least one stream or termination, and **4** more differed only on disk. Ten `yes` probes differed solely in how the producer terminated. Removing the isolated byte sweep leaves 785 probes.

**PRODUCT** means a repeatable contradiction with the installed reference, including diagnostics, explicit Windows conventions and Linux host behavior. It does not imply a defect on every platform. **VERSION-SUSPECT** means the same input gave the WinuxCmd result on the earlier GNU release. Each of the 106 differences maps to a verified reproduction in the ledger. The probe totals exclude the 78 PRODUCT reproductions and the single VERSION-SUSPECT reproduction. Reductions remove unnecessary input while retaining the observed behavior, differing fields and status pair. Related variants share a witness.

## What changed with the GNU version

I ran the 1,273 GNU cases against both the installed **GNU coreutils 9.7** (Debian `9.7-3`) and a separately unpacked **GNU coreutils 9.1** (Debian `9.1-1`, amd64). I checked each executable's version. `namei` is supplied by **util-linux 2.41.5** (Debian `2.41.5-0+deb13u1`) and has only the installed reference. All invocations used external binaries. No shell builtins served as references.

* **VERSION-SUSPECT** · `printf.integer02` → `printf.empty`. With argv `["%u", ""]`, all three print the single byte `30`. WinuxCmd and 9.1 exit 0 with empty stderr. 9.7 exits 1 with `printf: '': expected a numeric value\n`.
* **PRODUCT** · `pathchk.name13`, `name25` and `name26`. The GNU spelling changed from `nonportable` to `non-portable`. Both releases still escape the offending byte the same way. WinuxCmd's escaping disagrees with both.
* The other eight reference changes match 9.7 on WinuxCmd. `factor.arg15–16` accept exponent output, `printf.integer00–01` accept binary prefixes, `env.argv000–001` recognize the argv-zero option and report the missing command, and `pathchk.name18` and `name30` use the hyphenated wording. These are matches in the current battery.

## PRODUCT findings

The examples below use hex for raw bytes. `FF` and `80` in operand examples mean one raw byte each, including when attached to a prefix. `R` denotes the three UTF-8 bytes `ef bf bd` for U+FFFD. Output strings use `\n` for LF. In path examples `a\b` contains one literal backslash. The ledger identifies the exact replay ID for every input.

### File names and stream data

| Minimal input or fixture | Installed reference | WinuxCmd |
|---|---|---|
| `uniq - FF` or `sort -s -o FF`, empty stdin, absent file named `ff` | Creates empty `ff`, mode `0644` | Creates empty `R`, mode `0644` |
| Same, with `R` initially containing `x` | Preserves `R` and creates `ff` | Truncates `R`, leaves `ff` absent |
| `head FF`, `tail FF`, `uniq FF` or `sort -s FF`, only `ff` contains `x` | Reads `x` successfully, with LF added by `uniq` and `sort` | Reports missing `R`, exits 1 for the first three and 2 for `sort` |
| Same, with empty `ff` and `R` containing `x` | Empty stdout | Reads `x` from `R`, with the same LF rules |
| `sort -s --files0-from=-`, stdin `ff 00`, same two files | Empty stdout | `x\n` |
| `sort -s -t FF -k1`, stdin `0a` | `0a`, exit 0 | Reports a multi-character tab, exits 2 |

The create, truncate and wrong-file reads above all return 0 and emit no diagnostic. The full collision probes used different nonempty payloads. For example, `sort.raw-list` printed `a\n` on GNU and `b\n` on WinuxCmd. This case enters through a NUL-delimited list on stdin, independently of the host's handling of raw argv. See the [file-list conversion](../rust2/crates/winux-cmds/src/sort.rs#L801) and the operand conversions in [head](../rust2/crates/winux-cmds/src/head.rs#L717), [tail](../rust2/crates/winux-cmds/src/tail.rs#L1019), [uniq](../rust2/crates/winux-cmds/src/uniq.rs#L359) and [sort](../rust2/crates/winux-cmds/src/sort.rs#L1019).

**Passing controls.** Every byte from `0x80` through `0xff` ran separately through `head -c1`, `tail -c1`, duplicate records in `uniq` and equal first-field keys in `sort -s -k1,1`. Each applet matched 128/128. All 52 `sort.key*` and `sort.sep*` cases matched, including character positions, start/end modifiers and numeric, version and month keys. `sort.files` preserved `k z`, `k c`, `k b`, `k a` in that order across files. No tied-record reordering was observed.

### Created files and permissions

The 84 permission tests covered `uniq` and stable keyed `sort`. They included plain `out`, literal `out\file`, nested `d/o\ut`, existing files and a symlink `s` targeting `a\b`. The harness measured mode with `lstat` before adding read permission to disposable unreadable files for the content check.

| Creation umask | 0000 | 0002 | 0022 | 0027 | 0077 | 0137 | 0777 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Observed mode on both sides | 0666 | 0664 | 0644 | 0640 | 0600 | 0640 | 0000 |

**Four `sort` failures.** For all three spellings under `0777`, GNU wrote 261 bytes and exited 0. WinuxCmd left zero bytes, printed `Permission denied` and exited 2. The isolated `0200` mask also failed, with a 12-byte GNU output and an empty WinuxCmd file, both mode `0466`. The reduction `sort.owner-write` needs just `sort -s -o o`, umask `0200` and one LF on stdin. GNU writes `0a`. WinuxCmd writes nothing and reports `sort: open failed: o: Permission denied`. The [initial open](../rust2/crates/winux-cmds/src/sort.rs#L3615) creates the file, then the [second open](../rust2/crates/winux-cmds/src/sort.rs#L3839) needs write permission again.

Controls under `0400` and `0577` succeeded at modes `0266` and `0200`. All 18 overwrites of `0600`, `0640` and `0755` files matched. Both symlink runs created the literal `a\b` target with mode `0644` and 261 bytes. Both utilities matched on existing writable files under `0777` and on pre-existing `0444` files. `uniq` matched every permission test.

### Backslashes and path inspection

`dirname` and `basename` preserved the tested literal backslashes. `sort.backsep` also matched with a backslash field separator. These failures concern path inspection and diagnostics.

| Reduced input | Observed difference |
|---|---|
| `namei a\b` with only a literal file `a\b` | util-linux lists one file, exit 0. WinuxCmd reports missing `a`, exit 1. With a directory `d` present, `namei d\f` additionally shows the split into `d` and `f` even when statuses agree. |
| `namei s` with `s` pointing to `a\b` or `f` | Both print the target text. util-linux follows it and prints the target row. WinuxCmd stops after the symlink, marking it `s` where util-linux prints `l`. `-n` still differs in formatting. |
| `namei s` with a missing target `a\b` or `x` | util-linux returns 1. WinuxCmd returns 0. A broken `s` → `x` also yields 1 versus 0 under `-n`. |
| `namei /`, `namei .` or `namei f` | util-linux starts with `f: PATH`. WinuxCmd starts with a blank line and the operand, expands relative walks through the absolute cwd and marks regular files with `f` where util-linux prints `-`. Layout also differs under `-v`, `-m` and `-x`. |
| `namei -m f` on a `0600` file, `-o f` or `-l f` | WinuxCmd shows `-rw-r--r--` and reports `root root`. The respective util-linux results are `-rw-------` and `agent agent`. This is displayed metadata. The file mode stayed unchanged. |
| `namei x`, `namei f/x` with regular `f`, or no operand | Missing-path layout differs. WinuxCmd reports a missing entry for `f/x` where util-linux reports `Not a directory`. With no args, `missing operand` replaces `pathname argument is missing`. |
| `pathchk *` or `pathchk CON` passed literally | GNU accepts these. WinuxCmd rejects both as invalid Windows names, exit 1. |
| `pathchk -p` with one backslash, `é` or `ff` | GNU quotes the offending byte as `\\`, `\303` or `\377`. WinuxCmd prints a single backslash, `é` or `R`. The quoted file name differs too for the high bytes. |
| `pathchk` with 256 `x` bytes | Both exit 1. GNU says `File name too long` and WinuxCmd uses lowercase `file`. At 255 bytes both succeed. |
| `uniq` on a missing single-backslash name | GNU single-quotes the operand in stderr. WinuxCmd omits the quotes. Both exit 1. |

The [namei walker](../rust2/crates/winux-cmds/src/namei.rs#L87) treats both separators alike. Its [non-Windows metadata path](../rust2/crates/winux-cmds/src/namei.rs#L347) supplies fixed owners. The [pathchk implementation](../rust2/crates/winux-cmds/src/pathchk.rs#L27) documents its Windows naming rules. These facts limit portability of the findings.

### Other byte and command behavior

| Reduced input | Installed reference → WinuxCmd |
|---|---|
| `date -f -` with stdin `ff` | Invalid date quoted as `\377`, exit 1 → empty stderr, exit 125. Prefixing `@0\n` makes the loss of valid output visible. |
| `date -f f` with bytes `40 30 0a ff` | Prints the epoch and diagnoses the bad line → no output and `Invalid argument`, both exit 1. In the full mixed input, both stdin and file lost the valid `0\n1\n` output. See [whole-input UTF-8 reads](../rust2/crates/winux-cmds/src/date.rs#L2838). |
| `date -d FF`, `factor FF`, `factor` reading `ff`, or `sleep FF` | Diagnostics quote `\377` → emit `R`. All exit 1. |
| `date +FF`, `echo FF`, `expr FF`, `basename FF` or `dirname FF/x` | `ff 0a` → `ef bf bd 0a`, exit 0. |
| `seq -s FF 2` or `seq -f '%%%g' 1` | Separator `ff` → `R`. Escaped percent before a conversion gives `%1\n` → `%%1\n`. |
| `expr length é` and `expr substr é 1 1` in the C locale | `2\n` → `1\n` and `c3 0a` → `c3 a9 0a`. |
| `expr index FF 80` and `expr 80 = FF` | Distinct bytes collapse to the same replacement character. Both give `0\n`, exit 1 → `1\n`, exit 0. |
| `expr '' : '['` | `Invalid regular expression` → `Unmatched [, [^, [:, [., or [=`, both exit 2. |
| `factor` with stdin `31 00` | `1:\n`, exit 0 → invalid integer containing NUL, exit 1. With CR or vertical tab alone, GNU escapes the control character and WinuxCmd writes it literally to stderr. |
| `yes`, then `yes FF` with a bounded consumer | GNU dies from SIGPIPE (Python `-13`). WinuxCmd exits normally with `141`. The conventional `128 + 13` value agrees. Raw termination differs. The raw operand also changes repeated `ff 0a` to `ef bf bd 0a`. |
| `printf FF`, `printf %s FF`, `printf %b 80` or `printf %c FF` | GNU emits the supplied byte. WinuxCmd emits `R`, except `%c` emits just `ef`. ASCII hex and octal escape controls in `printf` and `echo -e` produced the intended `80 ff` bytes on both sides. |
| `printf %d 08` and literal `printf '\u00e9'` | `value not completely converted` → `expected a numeric value`, both exit 1. The Unicode escape gives literal ASCII `\u00E9` → bytes `c3 a9` in the C locale. |
| `printenv X` with `X=FF`, `env` inheriting it or `env -i X=FF` | Raw value `ff` → `R`, exit 0. |
| `printenv FF` with byte-names `80=a` then `ff=b` | `b\n` → `a\n`, exit 0. The [environment lookup](../rust2/crates/winux-core/src/lib.rs#L505) compares lossy names. |
| `sort -k1,` | Both exit 2. The diagnostic ends in `invalid count at start of ''` → `invalid count at start of '1,'`. |

## Method and replay

The host was Debian 13.7, Linux 6.18.64 x86_64, uid 1000, Python 3.12.14 and rustc 1.101.0. The full Rust gate driver failed to compile on Linux because of Windows-only imports such as `std::os::windows::process::CommandExt`. [driver.py](c79-wx-rever-utility/driver.py) builds a temporary Linux test crate. It symlinks the unmodified applets, selects their registry entries and uses the repository's `run`, `run_contained`, `ProcessHost` and `run_direct`. It omits the unused Windows batch/spawn tail and import from a scratch copy of `childproc.rs`, along with unrelated commands and ABI modes. `env` probes cover listings, assignments, splitting and validation. No child execution was tested.

[run.py](c79-wx-rever-utility/run.py) uses the bare applet name as `argv[0]` for the reference with absolute executable paths, `LC_ALL=C`, `TZ=UTC0`, `PATH=/usr/bin:/bin` and only the listed fixture overrides. It passes raw bytes through subprocess pipes and compares stdout, stderr and Python return codes exactly. For infinite `yes` it reads up to 256 bytes then closes the pipe. All other stdout is complete. No decoding, line-ending conversion, diagnostic filtering or signal normalization precedes comparison. Each invocation gets a fresh exclusive `/workspace/scratch/c79-work`. The runner compares changed file names, types, permission bits, payloads and symlink text. A timeout or a disagreement on the second pass aborts the run. An independent rebuild and replay also produced byte-identical full and reduced JSONL files.

Each JSONL row stores the installed `system` observation. `wx` is present when WinuxCmd differs. With the 9.1 reference enabled, `gnu91` is present only when that release differs from the system. Streams, file-name keys and file contents are hex. File tuples give type, octal mode and content for regular files. `diff` lists the differing fields. The [verifier](c79-wx-rever-utility/verify.py) checks exact ID coverage, stream and file differences, statuses, verdicts and the mapping to reductions.

Run from `cloud-reports/c79-wx-rever-utility/` as an unprivileged user. The single-case commands need only the installed references. The working directory printed by `namei` and the account names are observable.

```sh
python3 verify.py
python3 driver.py /workspace/scratch/c79-driver
python3 run.py /workspace/scratch/c79-driver --id sort.raw-list
python3 run.py /workspace/scratch/c79-driver --minimal --id sort.owner-write
```

For the complete replay I unpacked the [Debian 9.1-1 package](https://deb.debian.org/debian/pool/main/c/coreutils/coreutils_9.1-1_amd64.deb) under `/workspace/scratch/reference`. Its SHA-256 below was checked against Bookworm's authenticated package index. Use the same scratch layout to compare the saved records.

```sh
set -e
cd /workspace/scratch
curl -fsSL https://deb.debian.org/debian/pool/main/c/coreutils/coreutils_9.1-1_amd64.deb -o coreutils.deb
echo '61038f857e346e8500adf53a2a0a20859f4d3a3b51570cc876b153a2d51a3091  coreutils.deb' | sha256sum -c -
dpkg-deb -x coreutils.deb reference
cd /workspace/WinuxCmd/cloud-reports/c79-wx-rever-utility
python3 run.py /workspace/scratch/c79-driver --old /workspace/scratch/reference > /workspace/scratch/full.jsonl
python3 run.py /workspace/scratch/c79-driver --old /workspace/scratch/reference --minimal > /workspace/scratch/reduced.jsonl
cmp results.jsonl /workspace/scratch/full.jsonl
cmp minima.jsonl /workspace/scratch/reduced.jsonl
```
