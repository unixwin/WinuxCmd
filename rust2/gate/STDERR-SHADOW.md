# Shadow stderr comparison — STDERR-SHADOW.md

The differential gate (`gate/run-gate.sh`) decides a row with **stdout bytes +
exit status** only. stderr is captured (`gnu-stderr-samples.txt`,
`rust-failed-stderr.txt`) but never compared, so "the diagnostics match GNU"
has never been a gate claim — and any document that reads a GREEN row as
"wording verified" is overstating what was measured.

This file is the measurement behind that gap: a **shadow** comparison that
byte-compares the Rust side's stderr with GNU's for every non-`win` row,
writes each mismatch to `shadow-stderr.tsv`, and **never touches the verdict**.
The ledger is byte-identical with the comparison on or off (proven below).

Run it yourself:

```sh
# normal gate run; the shadow file lands next to the ledger
GATE_ARTIFACT_DIR="$(pwd)/rust2/target/gate-text-lines" \
  bash rust2/gate/run-gate.sh cat head tail cut tr od paste uniq

# turn the shadow comparison off (GATE_SHADOW_STDERR=0) and the ledger is
# unchanged byte for byte — same rows, same green/red
GATE_SHADOW_STDERR=0 ... bash rust2/gate/run-gate.sh cat head tail cut tr od paste uniq

# summarise the shadow file: per command, counts and an 80-byte sample
python3 gate/shadow-report.py text-lines text-fields
```

## Method

- **Scope**: every non-`win` row (`strict`, `sorted`, `exit`, `note`,
  `posix*`). `win` rows have no GNU comparison by construction.
- **Comparison**: `cmp -s` on `<scratch>/<id>.rust/.err` vs
  `<gnu-mirror>/<id>/.err` — the exact files the gate already captures.
- **Output**: `shadow-stderr.tsv`, one line per differing row:
  `command, id, mode, gate, r_bytes, g_bytes, first_diff, rust_80hex,
  gnu_80hex`. Everything is hex-encoded so quote glyphs, CRLF and cp1252
  skew survive a round trip through a text editor.
- **The `gate` column** is the row's real ledger verdict (`green`, `red`,
  `pending`, `record`, `skipped`). Every row measured here is `green`:
  these are rows the gate passes today.
- **First-diff offset** is the 1-based byte position of the first differing
  octet (`EOF@n` when one side is a strict prefix of the other).
- The comparison is skipped by `GATE_SHADOW_STDERR=0`. `--posix-mode` writes
  its own `shadow-stderr-posix.tsv`.

## Non-interference proof

The shadow layer runs **after** the verdict is decided and only reads the
captured files. Verified by re-running whole shards with the comparison off
and diffing the ledgers:

| shard | rows | ledger diff vs shadow-on |
|---|---|---|
| engines-text (sed) | 379 | 0 lines |
| text-fields | 284 | 0 lines |
| text-lines | 396 | 0 lines |

Same rows, same verdicts. Nothing about today's green/red moved. (All three
control runs were done on per-shard artifact dirs with
`GATE_SHADOW_STDERR=0`, then `diff`ed against the shadow-on ledgers.)

## What one round measured

Three shards, chosen as the ones the stderr surface actually touches (the
`engines-text` lane is sed, whose diagnostics are the reason
`stderr-check.sh` exists; the two text lanes are the densest diagnostic
producers in the corpus). GNU oracle: Ubuntu 24.04.4, coreutils 9.4,
`GATE_GNU_LOCALE` default `C.UTF-8`.

| shard | commands | rows | rows with stderr | differing rows |
|---|---|---|---|---|
| engines-text | sed | 379 | 77 | **0** |
| text-lines | cat head tail cut tr od paste uniq | 396 | 101 | **33** |
| text-fields | expand unexpand fold fmt tac rev seq csplit ptx | 284 | 68 | **33** |
| **total** | 18 | **1059** | **246** | **66** (6.2% of rows, 26.8% of stderr-bearing rows) |

All 66 are rows the gate currently passes. So **a strict "compare stderr"
rule would turn 66 of these 1059 rows red today — 6.2% of the measured rows —
and every one of those is a currently-green row**. sed contributes none; the
mismatches concentrate in `tail` (19), `csplit` (11), `head` (9), `seq` (7).

### Per command

| command | rows | rows w/ stderr | differing | quote-glyph | empty-quote | content |
|---|---|---|---|---|---|---|
| tail | 106 | 46 | 19 | 19 | 0 | 0 |
| csplit | 34 | 16 | 11 | 7 | 1 | 3 |
| head | 57 | 15 | 9 | 9 | 0 | 0 |
| seq | 60 | 9 | 7 | 7 | 0 | 0 |
| expand | 30 | 14 | 4 | 4 | 0 | 0 |
| ptx | 29 | 7 | 4 | 3 | 0 | 1 |
| uniq | 27 | 6 | 3 | 2 | 1 | 0 |
| fold | 26 | 3 | 3 | 3 | 0 | 0 |
| fmt | 26 | 4 | 3 | 2 | 0 | 1 |
| cat | 18 | 2 | 1 | 0 | 1 | 0 |
| od | 56 | 7 | 1 | 1 | 0 | 0 |
| tac | 27 | 3 | 1 | 0 | 0 | 1 |
| **total** | **496** | **132** | **66** | **57** | **3** | **6** |

Zero-diff commands in these shards: `sed` (379 rows, 77 with stderr), `cut`
(48), `tr` (46), `paste` (38), `unexpand` (27), `rev` (25). sed is
byte-perfect on stderr across all 77 diagnostics — the lane that already has
`stderr-check.sh` is exactly the lane that needed it least.

### The three buckets

**A — quote glyph only (57 rows).** Same words, same punctuation, different
apostrophe bytes: GNU emits U+2018/U+2019 (`‘x’`), the Rust side emits ASCII
`'x'`. Fold the glyphs and the bytes are equal. This is *not* a wording bug;
it is a locale convention.

**B — empty-operand quoting (3 rows).** GNU quotes an empty operand as `''`,
the Rust side emits nothing after the colon (`cat: : No such file or
directory`). One-argument convention difference, same sentence.

**C — real content delta (6 rows).** This is the only bucket where the
message itself differs:

| row | Rust | GNU |
|---|---|---|
| `fmt/fm23-goal-gt` | `fmt: invalid width: '20'` | `fmt: invalid width: ‘20’: Numerical result out of range` |
| `tac/ta23-bad-regex` | `tac: Invalid regular expression` | `tac: Unmatched [, [^, [:, [., or [=` |
| `csplit/cs20-invalid-regex` | `csplit: invalid regular expression: Unmatched [ or [^` | `csplit: ‘/[a/’: invalid regular expression: Unmatched [, [^, [:, [., or [=` |
| `csplit/cs24-empty-pattern` | `csplit: invalid pattern` | `csplit: ‘’: invalid pattern` |
| `csplit/cs25-escaped-slash-regex` | `csplit: '/ab\/cd/': match not found` | `csplit: ‘/ab\\/cd/’: match not found` |
| `ptx/px12-missing-file` | `ptx: cannot open 'nofile.txt' for reading: No such file or directory` | `ptx: nofile.txt: No such file or directory` |

Note what bucket C says about the *product*, not just the gate: these six are
genuine consumer-visible diagnostic differences. `tac` loses the regex
library's detail entirely; `csplit` drops the offending pattern from three of
its four messages; `fmt` drops the "Numerical result out of range" tail; `ptx`
uses a different open-failure template. A user piping stderr to a script (or
diffing two toolchains' logs) sees these.

## The locale finding — the more actionable result

Bucket A is worth digging into because it is not random: the glyph depends on
which harness attested the expectation. Re-running the two text shards with
the GNU oracle pinned to `LC_ALL=C` (`GATE_GNU_LOCALE=C`) shows it:

| shard | differing rows at C.UTF-8 | differing rows at LC_ALL=C |
|---|---|---|
| text-lines | 33 | **9** |
| text-fields | 33 | **7** |

24 of 33 and 26 of 33 rows disappear when GNU stops emitting curly quotes —
those rows were glyph skew only. But **seven rows appear that were not in the
C.UTF-8 set at all**, because now it is the *Rust* side that is curly and GNU
that is ASCII (`cut/ct36`, `od/od47`, and five `tr` rows). Net:

```
text-lines    33 -> 9   (2 empty-quote + 7 Rust-curly-vs-ASCII)
text-fields   33 -> 7   (1 empty-quote + 6 content)
```

So `GATE_GNU_LOCALE=C` does not "fix" the skew, it moves it: whichever locale
the oracle is pinned to, the applets whose glyph was hard-coded the other way
become the mismatches. That alone argues for settling the glyph convention in
the product before gating stderr.

### Why the glyph convention never settled

The Rust side is not internally consistent, and the inconsistency reaches
inside a single applet — it is a per-message-site decision, hard-coded, that
does not track `LC_ALL`:

```
$ env LC_ALL=C.UTF-8 driver.exe cut -fx f    -> ‘x’   (U+2018/U+2019)
$ env LC_ALL=C.UTF-8 driver.exe cut -f0 f    -> ASCII (other messages in same file)
$ env LC_ALL=C.UTF-8 driver.exe head -n x f  -> 'x'   (ASCII)
$ env LC_ALL=C     driver.exe cut -fx f      -> ‘x’   (unchanged: locale-ignored)
```

- `head`, `tail`, `fold`, `expand`, `unexpand`, `seq`, `fmt`, `csplit`, `ptx`,
  `uniq`, `cat`, `ls`, `od` — ASCII `'` (the C shape).
- `cut` and `tr` — curly `‘’` (the C.UTF-8 shape), while `cut`'s
  "fields are numbered from 1" in the same file is ASCII.

Both cannot be right against one oracle, and the cause is two harnesses
pinning different oracle locales:

- `tests/differential/runner.sh` sets `ORACLE_LOCALE="${ORACLE_LOCALE:-C}"`
  and exports `LC_ALL`/`LANG` to **both** sides — the C shape. `head.rs:500`
  and `tail.rs:493` cite exactly this runner when they justify ASCII quotes.
- `rust2/gate/run-gate.sh` pins `GATE_GNU_LOCALE:-C.UTF-8` for the GNU side
  only, and never sets the Rust side's locale — so GNU is curly there while
  each Rust applet emits whatever glyph its author hard-coded.

`cut.rs:10` and `tr.rs:10` document "curly quotes" as the probed shape, i.e.
those two were attested under the gate's C.UTF-8 default rather than the
runner's C. The corpus is thus attested under two different stderr conventions
depending on which harness produced the expectation, and since neither harness
compares stderr bytes, nothing ever failed.

There is a second-order trap here: `GATE_GNU_LOCALE=C` makes the **oracle**
ASCII, which makes 24 text-lines rows agree, but it also moves a *stdout*
row red: `ptx/px23-version` (`ptx --version`) fails because the two sides
spell the author differently (`François Pinard` vs `F. Pinard`) — a real
oracle delta that the C.UTF-8 default happened to mask. Pinning the oracle's
locale to make stderr match is therefore not free; it changes the stdout
oracle too. That is why (a) below is the risky option.

## Recommendation

The options, and what this measurement says about each.

**(a) strict rows compare stderr unconditionally.** Cost, measured: 66
currently-green rows go red across these three shards (6.2% of the rows
measured here). Fine if the red wave is wanted as a forcing function, but 57
of the 66 are pure glyph skew, so the first 57 fixes are cosmetic and the
signal for the 6 real ones is buried. Also drags in the locale question:
unless the glyph convention is settled first, "make it green" means "copy
whatever the oracle's locale does", which is churn.

**(b) compare stderr only where the corpus opts in (a new column / new
table).** The shadow file already carries everything needed to seed the opt-in
set: the 6 bucket-C rows are the honest starting rows, the 3 bucket-B rows are
next, the 57 bucket-A rows should stay out until the glyph rule is decided.
Concretely: add a per-row `stderr` column (`strict` / `ignore`, default
`ignore` so no existing row changes meaning) and gate only `strict`-marked
rows. Nothing existing flips.

**(c) don't change the verdict; document the gap loudly.** Cheapest, and
honest: the gate has never measured stderr, and `GATE-REPORT.md` already said
"stderr wording is NEVER gated" — but that sentence sat at the bottom of a
rules list, and `COVERAGE.md`'s "GNU direct" column presents a percentage a
reader will take as "how much is verified". **This option is now in the tree**:
`gate/PROBE-METHODOLOGY.md` opens with a scope note, the coverage generator
(`gen-cases.py --coverage`) emits a blockquote above its table saying the
percentages cover stdout+rc only, and `make-report.sh` states the same at the
top of the gate report. Anyone who reads "GNU direct 100%" now also reads that
stderr was not part of it.

**Suggested path**: (c) is done; take (b) as the mechanics when someone wants
enforced wording, and separately file the 6 bucket-C rows as product
diagnostics bugs (they are real, and `tac`/`csplit` are the ones a user would
notice). Decide the glyph convention before touching any `strict` row, because
it decides whether (a) is 6 reds or 66.

## Limits of this measurement

- One round, three shards, 1059 of the corpus's 4235 rows. The other shards
  (digests, fs, process, system) were not run; their stderr surface is
  untested by this report.
- The 6 bucket-C rows are the *detected* subset, not the total: a message that
  differs only in a case where both sides emit nothing cannot be seen here.
- `win` rows are excluded by construction — no GNU side exists to compare.
- CI has not run this change; the numbers are from this host (Ubuntu 24.04.4,
  coreutils 9.4).

## Reproducing the numbers

```sh
# one shard at a time, never two runs on the same artifact dir
GATE_GNU_REMOTE_ROOT=/tmp/winuxcmd-gate-final-text-lines \
  GATE_ARTIFACT_DIR="$PWD/rust2/target/gate-text-lines" \
  bash rust2/gate/run-gate.sh cat head tail cut tr od paste uniq

# per-command counts + 80-byte samples
python3 gate/shadow-report.py text-lines

# the full appendix table in this file, one row per differing case
python3 gate/shadow-report.py --appendix
```

The tables and the appendix above were generated with
`gate/shadow-report.py` from the artifacts of the final sequential run
(`engines-text` 379 rows, `text-lines` 396, `text-fields` 284, all GREEN).

## Appendix — every differing row (first 80 bytes each)

`off` is the 1-based offset of the first differing octet; `class` is the
bucket from above. `\n` is a literal newline, everything else is verbatim.

| shard | command | case | mode | class | off | rust (<=80B) | gnu (<=80B) |
|---|---|---|---|---|---|---|---|
| text-lines | cat | ct02-stdin | strict | empty | 6 | `cat: : No such file or directory\n` | `cat: '': No such file or directory\n` |
| text-lines | head | hd19-n-x | strict | quote | 32 | `head: invalid number of lines: 'x'\n` | `head: invalid number of lines: ‘x’\n` |
| text-lines | head | hd20-c-x | strict | quote | 32 | `head: invalid number of bytes: 'x'\n` | `head: invalid number of bytes: ‘x’\n` |
| text-lines | head | hd34-invalid-before-digit | strict | quote | 32 | `head: invalid number of lines: 'x'\n` | `head: invalid number of lines: ‘x’\n` |
| text-lines | head | hd35-invalid-before-bogus | strict | quote | 32 | `head: invalid number of lines: 'x'\n` | `head: invalid number of lines: ‘x’\n` |
| text-lines | head | hd36-invalid-before-help | strict | quote | 32 | `head: invalid number of lines: 'x'\n` | `head: invalid number of lines: ‘x’\n` |
| text-lines | head | hd43-obsolete-overflow | strict | quote | 32 | `head: invalid number of lines: '99999999999999999999': Value too large for defin` | `head: invalid number of lines: ‘99999999999999999999’: Value too large for defin` |
| text-lines | head | hd47-count-overflow | strict | quote | 32 | `head: invalid number of lines: '18446744073709551616': Value too large for defin` | `head: invalid number of lines: ‘18446744073709551616’: Value too large for defin` |
| text-lines | head | hd49-trailing-space | strict | quote | 32 | `head: invalid number of lines: '3 '\n` | `head: invalid number of lines: ‘3 ’\n` |
| text-lines | head | hd55-c-elide-off-max | strict | quote | 32 | `head: invalid number of bytes: '18446744073709551615': Value too large for defin` | `head: invalid number of bytes: ‘18446744073709551615’: Value too large for defin` |
| text-lines | tail | tl19-n-x | strict | quote | 32 | `tail: invalid number of lines: 'x'\n` | `tail: invalid number of lines: ‘x’\n` |
| text-lines | tail | tl53-follow-bogus | strict | quote | 24 | `tail: invalid argument 'bogus' for '--follow'\nValid arguments are:\n  - 'descri` | `tail: invalid argument ‘bogus’ for ‘--follow’\nValid arguments are:\n  - ‘descri` |
| text-lines | tail | tl54-follow-empty-ambiguous | strict | quote | 26 | `tail: ambiguous argument '' for '--follow'\nValid arguments are:\n  - 'descripto` | `tail: ambiguous argument ‘’ for ‘--follow’\nValid arguments are:\n  - ‘descripto` |
| text-lines | tail | tl58-s-invalid | strict | quote | 34 | `tail: invalid number of seconds: 'x'\n` | `tail: invalid number of seconds: ‘x’\n` |
| text-lines | tail | tl59-s-negative | strict | quote | 34 | `tail: invalid number of seconds: '-1'\n` | `tail: invalid number of seconds: ‘-1’\n` |
| text-lines | tail | tl60-s-nan | strict | quote | 34 | `tail: invalid number of seconds: 'nan'\n` | `tail: invalid number of seconds: ‘nan’\n` |
| text-lines | tail | tl63-pid-invalid | strict | quote | 20 | `tail: invalid PID: 'x'\n` | `tail: invalid PID: ‘x’\n` |
| text-lines | tail | tl64-pid-negative | strict | quote | 20 | `tail: invalid PID: '-1'\n` | `tail: invalid PID: ‘-1’\n` |
| text-lines | tail | tl65-pid-overflow | strict | quote | 20 | `tail: invalid PID: '99999999999': Value too large for defined data type\n` | `tail: invalid PID: ‘99999999999’: Value too large for defined data type\n` |
| text-lines | tail | tl67-max-unchanged-invalid | strict | quote | 64 | `tail: invalid maximum number of unchanged stats between opens: 'x'\n` | `tail: invalid maximum number of unchanged stats between opens: ‘x’\n` |
| text-lines | tail | tl88-obsolete-overflow | strict | quote | 23 | `tail: invalid number: '-99999999999999999999': Numerical result out of range\n` | `tail: invalid number: ‘-99999999999999999999’: Numerical result out of range\n` |
| text-lines | tail | tl89-obsolete-scale-overflow | strict | quote | 23 | `tail: invalid number: '-9999999999999999999b'\n` | `tail: invalid number: ‘-9999999999999999999b’\n` |
| text-lines | tail | tl90-count-eoverflow | strict | quote | 32 | `tail: invalid number of lines: '9999999999999999999b': Value too large for defin` | `tail: invalid number of lines: ‘9999999999999999999b’: Value too large for defin` |
| text-lines | tail | tl92-count-overflow | strict | quote | 32 | `tail: invalid number of bytes: '18446744073709551616': Value too large for defin` | `tail: invalid number of bytes: ‘18446744073709551616’: Value too large for defin` |
| text-lines | tail | tl93-invalid-before-help | strict | quote | 32 | `tail: invalid number of lines: 'x'\n` | `tail: invalid number of lines: ‘x’\n` |
| text-lines | tail | tl95-invalid-before-digit | strict | quote | 32 | `tail: invalid number of lines: 'x'\n` | `tail: invalid number of lines: ‘x’\n` |
| text-lines | tail | tl96-invalid-before-bogus | strict | quote | 32 | `tail: invalid number of lines: 'x'\n` | `tail: invalid number of lines: ‘x’\n` |
| text-lines | tail | tl97-pid-order-first | strict | quote | 20 | `tail: invalid PID: 'x'\n` | `tail: invalid PID: ‘x’\n` |
| text-lines | tail | tl98-lines-before-pid | strict | quote | 32 | `tail: invalid number of lines: 'x'\n` | `tail: invalid number of lines: ‘x’\n` |
| text-lines | od | od28-bad-type | strict | quote | 42 | `od: invalid character 'q' in type string 'x1zq'\n` | `od: invalid character 'q' in type string ‘x1zq’\n` |
| text-lines | uniq | uq02-stdin | strict | empty | 7 | `uniq: : No such file or directory\n` | `uniq: '': No such file or directory\n` |
| text-lines | uniq | uq22-extra-operand | exit | quote | 21 | `uniq: extra operand 'extra'\nTry 'uniq --help' for more information.\n` | `uniq: extra operand ‘extra’\nTry 'uniq --help' for more information.\n` |
| text-lines | uniq | uq25-argmatch-empty | exit | quote | 26 | `uniq: ambiguous argument '' for '--group'\nValid arguments are:\n  - 'prepend'\n` | `uniq: ambiguous argument ‘’ for ‘--group’\nValid arguments are:\n  - ‘prepend’\n` |
| text-fields | expand | ex13-invalid-chars | exit | quote | 49 | `expand: tab size contains invalid character(s): 'abc'\n` | `expand: tab size contains invalid character(s): ‘abc’\n` |
| text-fields | expand | ex14-too-large | exit | quote | 31 | `expand: tab stop is too large '999999999999999999999'\n` | `expand: tab stop is too large ‘999999999999999999999’\n` |
| text-fields | expand | ex15-slash-not-start | exit | quote | 47 | `expand: '/' specifier not at start of number: '/'\n` | `expand: '/' specifier not at start of number: ‘/’\n` |
| text-fields | expand | ex29-digit-junk | exit | quote | 49 | `expand: tab size contains invalid character(s): 'x'\n` | `expand: tab size contains invalid character(s): ‘x’\n` |
| text-fields | fold | fo23-w0 | strict | quote | 34 | `fold: invalid number of columns: '0': Numerical result out of range\n` | `fold: invalid number of columns: ‘0’: Numerical result out of range\n` |
| text-fields | fold | fo24-wx | strict | quote | 34 | `fold: invalid number of columns: 'x'\n` | `fold: invalid number of columns: ‘x’\n` |
| text-fields | fold | fo25-whuge | strict | quote | 34 | `fold: invalid number of columns: '99999999999999999999': Value too large for def` | `fold: invalid number of columns: ‘99999999999999999999’: Value too large for def` |
| text-fields | fmt | fm22-w2501 | strict | quote | 21 | `fmt: invalid width: '2501': Numerical result out of range\n` | `fmt: invalid width: ‘2501’: Numerical result out of range\n` |
| text-fields | fmt | fm23-goal-gt | strict | content | 21 | `fmt: invalid width: '20'\n` | `fmt: invalid width: ‘20’: Numerical result out of range\n` |
| text-fields | fmt | fm25-wx | strict | quote | 21 | `fmt: invalid width: 'x'\n` | `fmt: invalid width: ‘x’\n` |
| text-fields | tac | ta23-bad-regex | strict | content | 6 | `tac: Invalid regular expression\n` | `tac: Unmatched [, [^, [:, [., or [=\n` |
| text-fields | seq | sq26-extra-operand | strict | quote | 20 | `seq: extra operand '4'\nTry 'seq --help' for more information.\n` | `seq: extra operand ‘4’\nTry 'seq --help' for more information.\n` |
| text-fields | seq | sq27-bad-arg | strict | quote | 39 | `seq: invalid floating point argument: 'abc'\nTry 'seq --help' for more informati` | `seq: invalid floating point argument: ‘abc’\nTry 'seq --help' for more informati` |
| text-fields | seq | sq28-zero-incr | strict | quote | 36 | `seq: invalid Zero increment value: '0'\nTry 'seq --help' for more information.\n` | `seq: invalid Zero increment value: ‘0’\nTry 'seq --help' for more information.\n` |
| text-fields | seq | sq30-fmt-no-directive | strict | quote | 13 | `seq: format 'abc' has no % directive\n` | `seq: format ‘abc’ has no % directive\n` |
| text-fields | seq | sq31-fmt-unknown-d | strict | quote | 13 | `seq: format '%d' has unknown %d directive\n` | `seq: format ‘%d’ has unknown %d directive\n` |
| text-fields | seq | sq32-fmt-pct-pct | strict | quote | 13 | `seq: format '%%g' has no % directive\n` | `seq: format ‘%%g’ has no % directive\n` |
| text-fields | seq | sq33-fmt-too-many | strict | quote | 13 | `seq: format '%f%g' has too many % directives\n` | `seq: format ‘%f%g’ has too many % directives\n` |
| text-fields | csplit | cs08-elide-nomatch | strict | quote | 9 | `csplit: '/nomatch/': match not found\n` | `csplit: ‘/nomatch/’: match not found\n` |
| text-fields | csplit | cs14-match-not-found | strict | quote | 9 | `csplit: '/zzz/': match not found\n` | `csplit: ‘/zzz/’: match not found\n` |
| text-fields | csplit | cs15-out-of-range | strict | quote | 9 | `csplit: '99': line number out of range\n` | `csplit: ‘99’: line number out of range\n` |
| text-fields | csplit | cs17-decreasing-lines | strict | quote | 21 | `csplit: line number '2' is smaller than preceding line number, 4\n` | `csplit: line number ‘2’ is smaller than preceding line number, 4\n` |
| text-fields | csplit | cs18-equal-lines | strict | quote | 30 | `csplit: warning: line number '2' is the same as preceding line number\n` | `csplit: warning: line number ‘2’ is the same as preceding line number\n` |
| text-fields | csplit | cs19-repeat-bad-brace | strict | empty | 9 | `csplit: {1: '}' is required in repeat count\n` | `csplit: ‘{1’: '}' is required in repeat count\n` |
| text-fields | csplit | cs20-invalid-regex | strict | content | 9 | `csplit: invalid regular expression: Unmatched [ or [^\n` | `csplit: ‘/[a/’: invalid regular expression: Unmatched [, [^, [:, [., or [=\n` |
| text-fields | csplit | cs22-no-pattern | strict | quote | 31 | `csplit: missing operand after 'f.txt'\nTry 'csplit --help' for more information.` | `csplit: missing operand after ‘f.txt’\nTry 'csplit --help' for more information.` |
| text-fields | csplit | cs24-empty-pattern | strict | content | 9 | `csplit: invalid pattern\n` | `csplit: ‘’: invalid pattern\n` |
| text-fields | csplit | cs25-escaped-slash-regex | strict | content | 9 | `csplit: '/ab\/cd/': match not found\n` | `csplit: ‘/ab\\/cd/’: match not found\n` |
| text-fields | csplit | cs27-keep-files | strict | quote | 9 | `csplit: '/zzz/': match not found\n` | `csplit: ‘/zzz/’: match not found\n` |
| text-fields | ptx | px08-format-bad | strict | quote | 23 | `ptx: invalid argument 'bad' for '--format'\nValid arguments are:\n  - 'roff'\n  ` | `ptx: invalid argument ‘bad’ for ‘--format’\nValid arguments are:\n  - ‘roff’\n  ` |
| text-fields | ptx | px09-width-bad | strict | quote | 26 | `ptx: invalid line width: 'xyz'\n` | `ptx: invalid line width: ‘xyz’\n` |
| text-fields | ptx | px10-gap-zero | strict | quote | 25 | `ptx: invalid gap width: '0'\n` | `ptx: invalid gap width: ‘0’\n` |
| text-fields | ptx | px12-missing-file | strict | content | 6 | `ptx: cannot open 'nofile.txt' for reading: No such file or directory\n` | `ptx: nofile.txt: No such file or directory\n` |
