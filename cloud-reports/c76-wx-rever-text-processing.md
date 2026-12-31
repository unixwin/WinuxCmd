# C76 · WinuxCmd text-processing re-verification

**2,350 distinct probes ran twice with identical observations.** There were **1,751 matches, 597 PRODUCT differences and 2 VERSION-SUSPECT differences**. These are probe counts. Repeated byte values and option variants can exercise the same defect.

The most consequential results were a false match in `join`, both a missed cycle and a false cycle in `tsort`, and successful reads of the wrong file in all 12 applets that accept input paths. In **382 PRODUCT probes** both sides returned 0 with empty stderr and different stdout. The output-mode probes exposed a failure to create files in `ptx -G`. No pair of newly created output files was available to demonstrate a mode-only mismatch.

[Full results](c76-wx-rever-text-processing/results.jsonl) · [Minimized cases](c76-wx-rever-text-processing/minimized.jsonl) · [Versions and SHA-256 hashes](c76-wx-rever-text-processing/versions.json) · [Probe definitions](c76-wx-rever-text-processing/cases.py)

## Scope and references

Tested `unixwin/WinuxCmd` at main commit `5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f` on Debian 13, Linux x86_64. This measures the **Rust command library on Linux**. The full gate driver could not compile here because unrelated modules import Windows-only APIs. The [Linux harness](c76-wx-rever-text-processing/harness.py) includes the 13 unchanged applet modules and their helpers by path, keeps their registry entries, lookup and contained dispatch, and uses the driver's `ProcessHost` and `run_direct`. It omits unrelated commands and ABI modes. Windows filesystem behavior, the packaged executable and its C++ dispatcher were outside this run. No product files changed.

- **GNU coreutils 9.7** (installed Debian `9.7-3`) supplied the primary reference for 1,831 probes. I also ran each against GNU coreutils **9.1** (Debian `9.1-1`, extracted locally). The two GNU versions agreed on all observed fields in 1,829 cases.
- **util-linux 2.41.5** supplied the other 519 comparisons. GNU coreutils has no `rev`, `column` or `col`. I used the installed `rev` and extracted the missing `column` and `col` from matching Debian `bsdextrautils 2.41.5-0+deb13u1`. These results are separate from the GNU counts.
- **PRODUCT** means reproducible disagreement with the named reference. For GNU applets both GNU versions agreed on every PRODUCT row. For util-linux applets the label describes parity with the measured util-linux version. A documented compatibility choice can still differ. **VERSION-SUSPECT** means WinuxCmd matched 9.1 exactly while 9.7 differed.
- Only the applets in the table ran as subjects. The expand family and the separately owned headline applets were excluded. Python launched the subjects and references directly. There was no shell comparison.

## Results by applet

The last column counts differences in the isolated `80`–`ff` sweep, with 128 probes per applet. It is a subset of the other columns.

| Applet | Probes | Match | PRODUCT | VERSION-SUSPECT | Sweep differences |
|---|---:|---:|---:|---:|---:|
| cut | 177 | 174 | 3 | 0 | 0 |
| fold | 174 | 167 | 7 | 0 | 0 |
| fmt | 174 | 171 | 3 | 0 | 0 |
| nl | 175 | 170 | 5 | 0 | 0 |
| pr | 174 | 169 | 5 | 0 | 0 |
| tac | 177 | 173 | 4 | 0 | 0 |
| join | 197 | 33 | 162 | 2 | 128 |
| comm | 190 | 181 | 9 | 0 | 0 |
| ptx | 211 | 174 | 37 | 0 | 0 |
| tsort | 182 | 27 | 155 | 0 | 128 |
| **GNU subtotal** | **1,831** | **1,439** | **390** | **2** | **256** |
| rev | 177 | 30 | 147 | 0 | 128 |
| column | 179 | 171 | 8 | 0 | 0 |
| col | 163 | 111 | 52 | 0 | 51 |
| **util-linux subtotal** | **519** | **312** | **207** | **0** | **179** |
| **Total** | **2,350** | **1,751** | **597** | **2** | **435** |

Across the full battery, stdout differed in 549 probes, stderr in 215, exit status in 186 and persistent filesystem changes in 29. These counts overlap. Each paired run compared exact bytes and integer exit statuses, with no trimming, decoding or diagnostic normalization. File snapshots added relative names, file bytes, permission bits and symlink targets. Fixtures were isolated per process. The harness fixed the input mtime, set `TZ=UTC0` and `COLUMNS=80`, and used `LC_ALL=C` or `C.UTF-8`. It passed the same applet basename as the reference program name across GNU versions.

## PRODUCT · Byte preservation and record handling

Every byte from `80` through `ff` was supplied separately on stdin under `C`. The sweep used a matching one-byte file for `join`, an empty second file for `comm`, a second node for `tsort` and an indexable word for `ptx`. Additional cases exercised the whole range in one record, malformed sequences, valid UTF-8, NUL, CRLF, unterminated input, options and named files. All 13 valid UTF-8 controls tagged `utf8-C.UTF-8` matched.

In the byte tables below, ∅ means zero bytes. The input and output examples are hex unless marked as text. In these tables both sides returned 0 with empty stderr unless the row says otherwise. Each group name corresponds to the `group` field in the full results. Each differing row names its exact reduced input and observations through `witness`.

### join

The [line reader](../rust2/crates/winux-cmds/src/join.rs#L958) calls `String::from_utf8_lossy` before field comparison. The replacement bytes `ef bf bd` occur in keys, data and diagnostics. Distinct keys can become equal. In these examples the command is `join [options] - r`, and the inputs are stdin and file `r`.

| Group | Probes | Reduced input | GNU | WinuxCmd |
|---|---:|---|---|---|
| key | 128 | `ff` / `ff` | `ff 0a` | `ef bf bd 0a` |
| false-match | 1 | `ff` / `80` | ∅ | `ef bf bd 0a` |
| field | 19 | `61 20 ff` / `61` | `61 20 ff 0a` | `61 20 ef bf bd 0a` |
| unpaired | 2 | `-a1`, `ff` / ∅ or `-v2`, ∅ / `80` | Original byte then LF | Replacement then LF |
| order | 1 | `--check-order`, `7a 0a 62 ff` / ∅ | Status 1, stderr ends `62 ff 0a` | Status 1, ends `62 ef bf bd 0a` |
| blank | 1 | `0a` / `0a` | `0a` | ∅ |

### tsort

The [tokenizer](../rust2/crates/winux-cmds/src/tsort.rs#L98) converts input lossily and uses Unicode whitespace. A non-UTF-8 node can change graph identity. The ASCII cycle and chain controls both matched.

| Group | Probes | Reduced stdin | GNU | WinuxCmd |
|---|---:|---|---|---|
| node, self | 138 | `ff 20 61` or `ff 20 ff` | Preserves `ff` | Replaces it with `ef bf bd` |
| collapse | 1 | `80 20 ff` | `80 0a ff 0a` | One node, `ef bf bd 0a` |
| hidden-cycle | 2 | `80 20 ff 20 ff 20 80` | Status 1, loop on stderr, `80 0a ff 0a` | Status 0, empty stderr, one replacement node |
| false-cycle | 1 | `80 20 62 20 62 20 ff` | Status 0, `80 0a 62 0a ff 0a` | Status 1, loop on stderr, `62 0a ef bf bd 0a` |
| cycle-text | 1 | `61 20 ff 20 ff 20 61` | Status 1, raw node on both streams | Status 1, replacement on both streams |
| whitespace | 3 | `61`, then `0b`, `0d` or `c2 a0`, then `62` | Status 1, odd token count | Status 0, `61 0a 62 0a` |
| crlf | 1 | `6b 20 78 0d` | `6b 0a 78 0d 0a` | `6b 0a 78 0a` |
| nul, nul-byte | 2 | `6b 20 00` or `ff 20 00` | Empty second node on output | Emits a NUL byte and replaces any `ff` |

### Other byte and locale differences

| Applet and group | Probes | Reduced observation |
|---|---:|---|
| nl · regex | 1 | Under `C.UTF-8`, `nl -bp.` with `ff` gives seven spaces then `ff 0a` on GNU. WinuxCmd numbers the line with five spaces then `31 09 ff 0a`. |
| rev · rev-invalid, rev-valid | 144 | On `ff` util-linux exits 1 with `fgetwc() failed` and empty stdout. WinuxCmd exits 0 and emits `ff`. Under `C`, `c3 a9` also fails on the reference and comes back `a9 c3` on WinuxCmd. Both accept the valid pair under `C.UTF-8`. The [source](../rust2/crates/winux-cmds/src/rev.rs#L9) documents a byte fallback. |
| col · incomplete | 51 | Under `C`, each lone byte `c2`–`f4` at EOF disappears. For `c2` util-linux emits `5c 78 63 32 0a`. Both drop the incomplete lead under `C.UTF-8`. |
| col, column · c-locale | 2 | Under `C`, `c3 a9` produces the ASCII escapes `\xc3\xa9` plus LF on util-linux. WinuxCmd emits `c3 a9 0a`. |
| column · nul | 2 | A lone `00` yields empty stdout on util-linux and `00 0a` on WinuxCmd. |

## PRODUCT · Literal paths and diagnostics

On Linux a backslash can be part of a filename. In this section filenames in code spans are literal. The drive-shaped operand `\f` consists of bytes `5c 66`. The [drive conversion](../rust2/crates/winux-core/src/path.rs#L313) and [operand resolver](../rust2/crates/winux-cmds/src/fsutil.rs#L234) explain why the shape matters.

| Group | Probes | Reduced observation |
|---|---:|---|
| drive-missing | 12 | Create an empty file named `\f` and pass that name. Every file-reading reference succeeds. WinuxCmd exits 1. In the reduced case `pr` reports a directory and the others report a missing file. |
| drive-read | 24 | Also create `F:\` containing `61`. With `fold` and operand `\f`, the reference emits nothing and WinuxCmd emits `61`. Both exit 0. All 12 readers selected the decoy on both `\f` and `\f\x` in the full probes. The latter decoy was `F:\x`. |
| quoting | 8 | Give `fold`, `join`, `comm` or `tsort` a missing file named `\`. Both exit 1. GNU quotes the filename and WinuxCmd leaves it bare. |
| denied-quoting | 3 | With an empty mode `0000` file named `\`, `fold`, `comm` and `tsort` omit the same quotes in the permission error. |
| denied | 4 | For mode `0000` on either `f` or `\`, `join` and `column` report a missing file. Their references report permission denied. `join` also omits quotes for the backslash name. |
| usage-escape | 6 | With just one operand, `\`, `join` and `comm` emit one backslash inside the quoted missing-operand diagnostic. GNU emits two. |
| trailing | 1 | With a missing operand named `\`, `pr` reports a directory. GNU reports no such file. Both exit 1. |

For the reduced drive cases, `cut` needs `-b1`. For all the reduced path cases except usage-escape, give `join` and `comm` a second operand `-` with empty stdin. In drive-read, give `join` stdin `61` to see the decoy match. For `tsort` the decoy contains `61 20 61` to form a complete pair. The other reduced drive cases use no options.

All 12 readers matched on the ASCII controls `d\in`, `d\\in`, `d/a\b`, `e\`, `\foo` and symlink `s` pointing to `d\in`. The mixed and middle cases placed different bytes at the slash spelling. The `ptx` auxiliary break, ignore and only-word files also matched. `col` takes stdin only and rejected the backslash operand on both sides. No generated symlink text was compared in this group. These are operand resolution and output-target tests.

## PRODUCT · Output creation and permissions

`ptx -G INPUT OUTPUT` provides a native output operand. The harness inspected this actual file after execution. Captured stdout and harness-created inputs were excluded from creation counts. GNU wrote `.xx "" "" "a" ""` followed by LF for stdin `61`. The same modes were observed for each of the three names `o`, `d\o` and `d/o\x`.

| Process umask | GNU 9.7 and 9.1 mode | WinuxCmd |
|---|---|---|
| `000` | `0666` | Absent, status 1 |
| `002` | `0664` | Absent, status 1 |
| `022` | `0644` | Absent, status 1 |
| `027` | `0640` | Absent, status 1 |
| `077` | `0600` | Absent, status 1 |
| `777` | `0000` | Absent, status 1 |

The [positional argument loop](../rust2/crates/winux-cmds/src/ptx.rs#L501) reads the destination as another source. This explains all three output-operand groups. The failures on plain names also rule out a backslash-only explanation.

| Group | Probes | Reduced observation |
|---|---:|---|
| create | 22 | `ptx -G - o`, empty stdin, absent `o`, umask `022`. GNU creates an empty `0644` file and returns 0. WinuxCmd reports `ptx: o: No such file or directory` and returns 1. The full cases include a dangling symlink to `d\o` and a slash decoy. |
| overwrite | 7 | Same invocation with `o` containing `61`. GNU truncates it. WinuxCmd leaves it intact and prints a padded `a` line. Both exit 0. Existing writable targets retained modes `0600`, `0644` and `0750` on GNU. With a symlink, GNU updates the referent and WinuxCmd leaves it intact. |
| readonly | 2 | Same invocation with an empty `0400` target. GNU returns 1 with permission denied. WinuxCmd succeeds silently. |
| traditional | 2 | `ptx -G` with just stdin `61` or `ff` gives a traditional `.xx` directive on GNU and a space-padded line on WinuxCmd. |

The other commands were tested as stream filters. The three `tac` pipe cases with `TMPDIR=d\tmp` matched with no persistent output. Snapshots cover files remaining at exit and cannot determine modes of private, already unlinked temporary files.

## PRODUCT · Remaining diagnostics

- **locale-quotes, 4 probes.** With empty stdin under `C.UTF-8`, `fold -w0`, `nl -w0`, `pr -l0` and `ptx -g0` all exit 1. GNU quotes the zero with `e2 80 98` and `e2 80 99`. WinuxCmd uses `27` on each side.
- **regex-error, 1 probe.** With empty stdin and the single argument `-rs[`, `tac` reports `Invalid regular expression` on GNU and `Unmatched [, [^, [:, [., or [=` on WinuxCmd. Both exit 1.

## VERSION-SUSPECT · join -z

Only `join/check-0` and `join/nul-lf` differed between the two GNU versions. Both reduce to `join/min-nul-lf`. For `join -z - r` with stdin `61 0a` and file `r` containing `61`, **GNU 9.7 emits `61 00`**. **GNU 9.1 and WinuxCmd both emit `61 20 00`**. All exit 0 with empty stderr. The `join/nul-clean` control with `61 00` on both sides matches across all three executions. No high byte is needed to expose this difference.

## Evidence and replay

Each JSONL row stores the literal argument list, fixture setup, exit statuses and a before/after file delta. File contents, stdin, stdout and stderr use hex. `ref` denotes the current reference, `wx` the Linux command host and `gnu91` the second GNU run where applicable. JSON string escaping doubles literal backslashes. A missing file in the delta means no change from setup, and an empty hex string denotes zero bytes.

[Classification and reduction](c76-wx-rever-text-processing/classify.py) required byte-identical full run logs. The 599 differing probes map to **545 PRODUCT witnesses and one VERSION-SUSPECT witness**. Each witness ran twice. Related cases share a witness when the trigger is the same. Each isolated failing byte retains its own reproducer. The 1,393 additional deletion checks removed one stdin or fixture byte, or one whole argument, at a time. None preserved the verdict, status pair and differing fields together with the same usage-error class and, for valid UTF-8 controls, validity. This is local minimization with fixed fixture names and modes. Replay, witness and deletion runs are excluded from the probe count. An independent clean rebuild and full replay reproduced both JSONL files byte for byte.

From the checkout, run `python3 cloud-reports/c76-wx-rever-text-processing/verify.py` to check the saved records, coverage, raw log hashes and witness links offline. For live replay use an unprivileged Linux account, Python 3.12 and Rust on PATH, the installed reference versions above and a fresh scratch directory. The Debian archives are extracted only. Their hashes are recorded in `versions.json`.

```sh
set -e
cd cloud-reports/c76-wx-rever-text-processing
D=$(python3 -c 'import tempfile; print(tempfile.mkdtemp())')
curl -fsSL https://deb.debian.org/debian/pool/main/c/coreutils/coreutils_9.1-1_amd64.deb -o "$D/coreutils.deb"
curl -fsSL https://deb.debian.org/debian/pool/main/u/util-linux/bsdextrautils_2.41.5-0+deb13u1_amd64.deb -o "$D/bsdextrautils.deb"
python3 - "$D" <<'PY'
import hashlib, json, pathlib, sys
v = json.loads(pathlib.Path("versions.json").read_text())
for pkg in ("coreutils", "bsdextrautils"):
    archive = pathlib.Path(sys.argv[1]) / (pkg + ".deb")
    assert hashlib.sha256(archive.read_bytes()).hexdigest() == v[pkg + "_deb"]["sha256"]
PY
dpkg-deb -x "$D/coreutils.deb" "$D/gnu91"
dpkg-deb -x "$D/bsdextrautils.deb" "$D/bsd"
python3 harness.py "$D/host"
python3 verify.py --work "$D" join/min-false-match tsort/min-false-cycle fold/min-drive-read ptx/create-literal-027
python3 run.py "$D" "$D/a.jsonl"
python3 run.py "$D" "$D/b.jsonl"
python3 classify.py "$D/a.jsonl" "$D/b.jsonl" "$D" "$D/processed"
cmp results.jsonl "$D/processed/results.jsonl"
cmp minimized.jsonl "$D/processed/minimized.jsonl"
```
