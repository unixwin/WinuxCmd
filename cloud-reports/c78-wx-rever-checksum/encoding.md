# WinuxCmd checksum and encoding re-verification

**WinuxCmd can return success for a checksum of the wrong file.** With a raw `ff` byte in a checksum list's filename, all seven standalone digest applets and `cksum` opened the file named by UTF-8 `ef bf bd` instead. With `--status` the only visible difference was success (0) in place of failure (1). This reproduced on Linux using the Rust applets at [main 5a7517d4](https://github.com/unixwin/WinuxCmd/commit/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f).

The direct high-byte payload checks passed. Backslash differences involved checksum record escaping, parsing and a missing-file diagnostic. The output-file probes found **no mode or destination mismatch**.

## Scorecard

Each probe ran twice in fresh directories. The totals count each distinct probe once and exclude version checks and reductions. A match includes matching errors. Of 2,769 matches, 78 had a nonzero exit status.

| Applet | Probes | Match | PRODUCT | VERSION-SUSPECT |
|---|---:|---:|---:|---:|
| md5sum | 190 | 178 | 12 | 0 |
| sha1sum | 190 | 178 | 12 | 0 |
| sha224sum | 190 | 178 | 12 | 0 |
| sha256sum | 190 | 178 | 12 | 0 |
| sha384sum | 190 | 178 | 12 | 0 |
| sha512sum | 190 | 178 | 12 | 0 |
| b2sum | 197 | 184 | 12 | 1 |
| cksum | 225 | 204 | 17 | 4 |
| sum | 179 | 179 | 0 | 0 |
| base32 | 187 | 184 | 0 | 3 |
| base64 | 187 | 185 | 0 | 2 |
| basenc | 197 | 194 | 2 | 1 |
| od | 182 | 182 | 0 | 0 |
| **GNU coreutils 9.7 subtotal** | **2,494** | **2,380** | **103** | **11** |
| hexdump (util-linux) | 173 | 172 | 1 | 0 |
| xxd (Vim) | 217 | 217 | 0 | 0 |
| **Total** | **2,884** | **2,769** | **104** | **11** |

The [difference index](encoding/differences.tsv) classifies all 115 differing pairs. Their differing fields were stdout alone (72), stderr alone (4), status alone (8), status and stderr (3), or all three (28). The minimum column maps every PRODUCT row to one of [72 reduced witnesses](encoding/minimal.jsonl). Several probes exercise the same behavior.

## Three targeted checks

**High bytes.** Every applet saw each byte from `0x80` through `0xff` alone on stdin. All 1,920 pairs matched and exited 0. The 30 baseline cases that passed the whole ascending range through stdin or a file named `f` also matched and exited 0. For `basenc` these used `--base64`. Other probes covered NUL, CRLF, truncated UTF-8, block boundaries, decode errors, wrapping and raw output. The filename conversion in P1 is specific to verification input. P4 is a separate binary output format error.

**Literal backslashes.** Of 172 probes with a backslash in an operand or fixture name, 116 matched, 55 were PRODUCT and one was VERSION-SUSPECT. In the 15 collision probes, `d\f` contained the high-byte range and `d/f` contained `wrong`. The seven differing records had the correct digest for `d\f` and the wrong escaping. The other eight pairs matched. All 16 zero-terminated digest cases matched. The standalone verifiers accepted escaped names. See P2, P3, P7 and V1.

**File permissions.** Only `xxd` in this group takes an output-file operand. The child itself created the file. Each mask was tested with `-p` and `-r -p`, each writing to `out` and literal `d\out` with a separate `d/keep` present. All 28 creations matched Vim's `xxd` in path, bytes and mode. All 12 pre-existing outputs retained their initial modes of `0600`, `0640` or `0755` under umask `077`. No other file changes differed.

| Child umask | 000 | 002 | 022 | 027 | 077 | 277 | 777 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Both observed modes | 0666 | 0664 | 0644 | 0640 | 0600 | 0400 | 0000 |

## PRODUCT findings and reductions

The examples below use Python byte-literal notation where needed. Each reduction reproduced twice with the original pair of exit statuses and the same differing fields. Cases sharing a cause can reuse a witness within the same applet. The SM3 reduction drops the optional encoding flags.

### P1 · Lossy verification filenames (24 probes)

For `b2sum -c`, supply exactly `b"2e \xff"` with **one raw byte** after the space and no final newline. Its hex is `32 65 20 ff`. The digest is for empty input at the length inferred from the record. Filenames in the table are hex bytes.

| Files and arguments | GNU 9.7 | WinuxCmd |
|---|---|---|
| Empty file `ff` alone, `-c` | OK, exit 0 | Failed open or read, exit 1. The diagnostic names `ef bf bd`. |
| `ff` contains `x`, `ef bf bd` is empty, `-c` | FAILED, exit 1 | OK, exit 0 |
| Same two files, `-c --status` | Empty streams, exit 1 | Empty streams, exit 0 |

The same three outcomes occurred for each standalone digest and `cksum`. The standalone commands echoed the original `ff` on stdout even when opening the replacement name. `cksum` echoed the replacement. Its reduced record is `b"BLAKE2b-8(\xff)=2e"`. For MD5 and SHA, use the empty digest in ASCII hex, one space and byte `ff`. All eight controls naming the actual UTF-8 replacement character matched. The conversion sites are [digestsum.rs](../../rust2/crates/winux-cmds/src/digestsum.rs#L1937) and [cksum.rs](../../rust2/crates/winux-cmds/src/cksum.rs#L1004).

### P2 · Unescaped names in digest output (68 probes)

Give a standalone digest command or `cksum -amd5` an empty file whose entire name is byte `5c`, `0d` or `0a`. GNU prefixes the record with `5c` and writes the name as `5c 5c`, `5c 72` or `5c 6e`, respectively. WinuxCmd omits the prefix and writes the original byte. A newline in a name therefore splits the output across lines. Both return 0 with empty stderr. The same escaping error occurred with `-b`, `--tag` and `cksum -a md5 --untagged`. See [digest emission](../../rust2/crates/winux-cmds/src/digestsum.rs#L714) and [cksum emission](../../rust2/crates/winux-cmds/src/cksum.rs#L300).

### P3 · Escaped tagged records rejected (2 probes)

Create an empty file named byte `5c`. Give `cksum -c` the literal record below without a final newline. Its first backslash is the escape marker and the pair in parentheses encodes the name.

```text
\BLAKE2b-8(\\)=2e
```

GNU verifies the file and exits 0. WinuxCmd prints `no properly formatted checksum lines found` on stderr and exits 1. The original cases used MD5. GNU 9.1 also verified both records, although its status lines escaped the names differently. The [tag parser](../../rust2/crates/winux-cmds/src/cksum.rs#L903) tries to identify the tag before decoding the leading marker.

### P4–P8 · Other reproducible differences

| Group | Probes | Reduced input | Reference | WinuxCmd |
|---|---:|---|---|---|
| P4 | 2 | `cksum -absd --raw` or `cksum -asysv --raw`, empty stdin | Two NUL bytes, exit 0 | Text `b"00000     0\n"` (five spaces) or `b"0 0\n"`, exit 0 |
| P5 | 3 | `cksum -asm3`, empty stdin | Prints the SM3 digest, exit 0 | Rejects `sm3` while listing it as valid, exit 1. Removing `--raw` or `--base64` retains the error. |
| P6 | 2 | `cksum -c`, empty stdin, or `cksum -cw` with byte `?` | Names `'standard input'` on stderr, exit 1 | Names `-` on stderr, exit 1 |
| P7 | 2 | `basenc --base64 x` with absent `x`, or absent filename byte `5c` | For `x`, stderr reads `basenc: x: No such file or directory`, exit 1 | `basenc: cannot open 'x' for reading: No such file or directory`, exit 1 |
| P8 | 1 | `hexdump -s1` with byte `x` from a pipe | Both util-linux versions report `hexdump: stdin: Illegal seek`, empty stdout, exit 1 | Prints `b"0000001\n"`, empty stderr, exit 0. The original skip/count case matched with a regular file. |

## VERSION-SUSPECT findings

In every row WinuxCmd matched an older GNU executable exactly. This labels version dependence without assuming which release the product should follow.

| Group | Probes | Observation |
|---|---:|---|
| V1 | 1 | `cksum -c` accepted a tagged record containing literal `d\f` on every side. WinuxCmd and 9.1 printed the raw name. 9.4 and 9.7 escaped it on the OK line. |
| V2 | 1 | `b2sum -l 520` on the high range gave the same stdout as `-l 512` and exited 0 on 9.7. WinuxCmd, 9.1 and 9.4 rejected 520 with exit 1. |
| V3 | 3 | `cksum -a crc32b`, also with `--raw` or `--base64`, succeeded on 9.7. WinuxCmd, 9.1 and 9.4 rejected the algorithm. |
| V4 | 5 | On 9.7, base32 `74` and base64 `/w` decoded to `ff` with exit 0. Both older versions and WinuxCmd exited 1, emitting `ff` only for base64. With `AB======` and `AB==`, respectively, all emitted NUL, but only 9.7 rejected the nonzero padding bits. With base32 `QCA` plus NUL, all exited 1 and only 9.7 emitted `80`. |
| V5 | 1 | `basenc --base16 -d` decoded lowercase `ff80` on 9.7. WinuxCmd, 9.1 and 9.4 reported invalid input with exit 1. |

## Scope and method

- The host was Debian GNU/Linux 13.7 x86-64, Python 3.12.14 and rustc 1.101.0 (4fe83d837 2026-12-22). Each of the 13 system executables in `/usr/bin` reported **GNU coreutils 9.7**, Debian package `9.7-3`. The system shell was never a comparison target.
- Neither `hexdump` nor `xxd` belongs to coreutils. Both were absent from the system path. Their separate references were `hexdump from util-linux 2.41.5` (Debian bsdextrautils `2.41.5-0+deb13u1`) and `xxd 2024-12-07 by Juergen Weigert et al.` (Debian xxd `2:9.1.1230-2+deb13u2`). P8 uses the util-linux reference.
- The full Rust driver could not compile on Linux because unrelated modules import Windows-only APIs. The [report host](encoding/host.rs) links the unmodified [wired applets](../../DOCS/2.0-inventory.tsv) and their dependencies by source path. It passes process arguments, locked streams, cwd and `ProcessEnv` through `winux_core::run_contained` with the default pipe host. This establishes Linux library behavior only. Windows dispatch, native path semantics and ACLs remain untested.
- [The runner](encoding/run.py) invoked executables directly with `LC_ALL=C`, `TZ=UTC`, `PATH=/usr/bin:/bin` and piped stdin. It compared raw stdout, raw stderr, integer status and filesystem changes including names, contents and permission bits. It recorded the mode before adding owner-read permission to inspect an unreadable result. No normalization or output filtering was applied. The [corpus](encoding/corpus.py) specifies the exact arguments, input bytes, files and masks.
- For each GNU mismatch the runner also executed Debian coreutils **9.1** (`9.1-1`) and Ubuntu coreutils **9.4** (`9.4-3ubuntu6`). For the hexdump mismatch it ran Ubuntu util-linux **2.39.3** (`2.39.3-9ubuntu6`). A full match to either older GNU release justified VERSION-SUSPECT. Every GNU PRODUCT case also reproduced against 9.4. Both util-linux references agreed on P8. In six GNU PRODUCT rows, 9.1 either lacked a later option or rendered different status text. It matched neither side exactly in those rows.
- [Results](encoding/results.jsonl) store `[status, stdout, stderr, file changes]`. On matches, `ref` represents both sides. Byte strings are hex, with length and SHA-256 for long matching buffers after direct byte comparison. Differences retain both sides in full. `wx` is WinuxCmd, `old` is 9.1 and `pinned` is 9.4 or 2.39.3. The TSV columns ending in `_like` show exact equality to a side. In [minimal.jsonl](encoding/minimal.jsonl), `stdin`, the input filenames and their contents are hex. The [reduction script](encoding/triage.py) verifies the mapping and rejects unclassified differences.

## Replay

From the checkout root, use an empty scratch directory outside the checkout. [refs.sh](encoding/refs.sh) downloads, checks and extracts the supplemental packages there without replacing any system tools.

```sh
cd cloud-reports/c78-wx-rever-checksum/encoding
refs=/workspace/scratch/replay
sh refs.sh "$refs"
python3 -B run.py --refs "$refs" > "$refs/results.jsonl"
python3 -B triage.py --refs "$refs" --results "$refs/results.jsonl" --out "$refs"
cmp results.jsonl "$refs/results.jsonl"
cmp differences.tsv "$refs/differences.tsv"
cmp minimal.jsonl "$refs/minimal.jsonl"
```

The complete replay produced byte-identical copies of all three files. To inspect one original pair, add `--only b2sum/check-alias-status` to the runner and omit the redirection. The triage script expects the full run.
