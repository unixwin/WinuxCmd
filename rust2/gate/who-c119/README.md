# P06 · C119 · GNU who FILE vectors

Use [selectors.jsonl](selectors.jsonl) to judge a reader against **14 selectors × 9 files**.
Each of the 126 rows records one invocation of GNU coreutils 9.4. All returned
0 with empty stderr. There are 52 nonempty and 74 zero-byte stdout results.
[controls.jsonl](controls.jsonl) adds 146 separate checks for reading, formatting
and option combinations. The command and gate classifications are unchanged.

## ID and output map

The [C119 probe at d824d9b7](https://github.com/unixwin/WinuxCmd/blob/d824d9b7a7488e307c49a98cd90f813c07a3f87b/rust2/gate/who-selection-probe.py#L79-L84)
lists options without a separate ID scheme. This pack uses the seven standalone
record selectors and their seven long spellings as IDs. The [main gate](../cases/who.tsv)
has 26 rows, including four of those exact spellings. The gate names below
identify the option overlap only. Every capture here supplies a FILE.

Each link in the first two columns goes to the independently captured result
for `who ID complete.utmp`. The last column gives the unescaped stdout bytes.
Both spellings matched on every file.

| Short ID | Long ID | Main gate spelling | Selected records in [complete.utmp](fixtures/complete.utmp), numbered from 1 | Raw stdout |
|---|---|---|---|---|
| [`-a`](selectors.jsonl#L1) | [`--all`](selectors.jsonl#L2) | wh13-all-view, wh14-all-long | 1–7, 9, 10 in file order | [512 bytes](stdout/all.stdout) |
| [`-b`](selectors.jsonl#L3) | [`--boot`](selectors.jsonl#L4) | wh15-boot-view | 1 · BOOT_TIME | [35 bytes](stdout/boot.stdout) |
| [`-d`](selectors.jsonl#L5) | [`--dead`](selectors.jsonl#L6) | — | 6 · DEAD_PROCESS, PID 104, term 9, exit 3 | [76 bytes](stdout/dead.stdout) |
| [`-p`](selectors.jsonl#L7) | [`--process`](selectors.jsonl#L8) | — | 3 · INIT_PROCESS, PID 101 | [52 bytes](stdout/process.stdout) |
| [`-l`](selectors.jsonl#L9) | [`--login`](selectors.jsonl#L10) | — | 4 · LOGIN_PROCESS, PID 102 | [59 bytes](stdout/login.stdout) |
| [`-r`](selectors.jsonl#L11) | [`--runlevel`](selectors.jsonl#L12) | wh16-runlevel-view | 2 · RUN_LVL, 3 to 5 | [60 bytes](stdout/runlevel.stdout) |
| [`-t`](selectors.jsonl#L13) | [`--time`](selectors.jsonl#L14) | — | 9 · NEW_TIME at 00:08, skipping OLD_TIME at 00:07 | [35 bytes](stdout/time.stdout) |

The key for an individual vector is `(id, argv[-1])`. Run `who` followed by
the exact `argv` array in a directory containing that file. JSON-decode
`stdout` and `stderr` and encode as ASCII to recover the bytes. Preserve every
space, leading blank line and final LF. An empty string means zero bytes.
Compare both streams and `exit` independently.

## Controlled inputs

| Binary FILE | Bytes | Selector rows | Control rows | What the file tests |
|---|---:|---|---|---|
| [complete](fixtures/complete.utmp) | 4992 | [1–14](selectors.jsonl#L1-L14) | [1–15](controls.jsonl#L1-L15) | All selectors have positive results. Three sessions count as `alice bob alice`. A nameless user, ACCOUNTING, EMPTY and OLD_TIME are skipped. |
| [events](fixtures/events.utmp) | 3072 | [15–28](selectors.jsonl#L15-L28) | [16–30](controls.jsonl#L16-L30) | Repeated boots, clock changes, runlevels and deaths retain descending file order. Previous level N prints as S. A zero previous level omits the comment. Four-byte ID `FULL` has no terminator. |
| [mixed](fixtures/mixed.utmp) | 2688 | [29–42](selectors.jsonl#L29-L42) | [31–45](controls.jsonl#L31-L45) | Original seven records. No clock event, so both time selectors are silent. |
| [user](fixtures/user.utmp) | 384 | [43–56](selectors.jsonl#L43-L56) | [46–60](controls.jsonl#L46-L60) | One remote login. Only the all selectors produce rows among the 14. |
| [empty](fixtures/empty.utmp) | 0 | [57–70](selectors.jsonl#L57-L70) | [61–75](controls.jsonl#L61-L75) | No records or inferred boot. Count starts with a blank line. |
| [partial](fixtures/partial.utmp) | 383 | [71–84](selectors.jsonl#L71-L84) | [76–90](controls.jsonl#L76-L90) | A boot record missing its last byte is ignored. |
| [tail](fixtures/tail.utmp) | 2687 | [85–98](selectors.jsonl#L85-L98) | [91–105](controls.jsonl#L91-L105) | Six complete records survive. The incomplete final login for bob is ignored. |
| [garbage](fixtures/garbage.utmp) | 7 | [99–112](selectors.jsonl#L99-L112) | [106–120](controls.jsonl#L106-L120) | Literal `garbage` without LF, the wh22-existing-file-operand payload. |
| [local](fixtures/local.utmp) | 384 | [113–126](selectors.jsonl#L113-L126) | [121–135](controls.jsonl#L121-L135) | Full 32-byte username without a terminator, long line, no host. |

The [original five fixture definitions](https://github.com/unixwin/WinuxCmd/blob/d824d9b7a7488e307c49a98cd90f813c07a3f87b/rust2/gate/who-selection-probe.py#L28-L46)
match mixed, user, empty, partial and tail byte for byte. Replaying the original
probe's `invoke` with GNU 9.4 reproduced all 5 × 29 results.

[The generator](vectors.py) writes little-endian Linux x86-64 glibc utmp records.
A C probe against `<utmp.h>` and `<utmpx.h>` measured 384 bytes for both.
Offsets are type 0, PID 4, line 8, ID 40, user 44, host 76, termination 332,
exit 334, session 336, seconds 340, microseconds 344 and address 348.
Timestamps start at 1704067200 (2024-01-01 UTC). Session, fractional seconds,
addresses, padding and reserved bytes are zero. The high and low bytes of a
runlevel PID hold the previous and current ASCII values respectively.

### Related gate IDs

These controls use the gate options with an explicit fixture. Each link
points to the exact GNU result, including when stdout is empty. The hostless
`--lookup` case avoids DNS. The [`-m -q` control](controls.jsonl#L145) also
shows that count still lists all three sessions with redirected stdin.

| Gate ID | GNU arguments and result |
|---|---|
| wh01-current | [`complete.utmp`](controls.jsonl#L1) |
| wh03-count | [`-q complete.utmp`](controls.jsonl#L3) |
| wh04-heading | [`-H complete.utmp`](controls.jsonl#L136) |
| wh05-heading-long | [`-H -u complete.utmp`](controls.jsonl#L137) |
| wh06-users-long | [`-u complete.utmp`](controls.jsonl#L2) |
| wh07-mesg-w | [`-w complete.utmp`](controls.jsonl#L138) |
| wh08-mesg-T | [`-T complete.utmp`](controls.jsonl#L139) |
| wh10-m-flag | [`-m complete.utmp`](controls.jsonl#L140) |
| wh17-writable-view | [`--writable complete.utmp`](controls.jsonl#L141) |
| wh18-lookup-view | [`--lookup local.utmp`](controls.jsonl#L146) |
| wh22-existing-file-operand | [`garbage.utmp`](controls.jsonl#L106) |
| wh23-short-flag | [`-s complete.utmp`](controls.jsonl#L142) |
| wh24-message-alias | [`--message complete.utmp`](controls.jsonl#L143) |
| wh25-heading-count | [`-H -q complete.utmp`](controls.jsonl#L144) |

## Replay

From this directory on Linux x86-64 with glibc and Python 3.9 or later, run
the relevant commands below. The default checks the installed `/usr/bin/who`.
Use `--selectors-only` to score just the 126 primary results.

```sh
sha256sum -c SHA256SUMS
python3 vectors.py
python3 vectors.py --who /path/to/coreutils-9.4/src/who
python3 vectors.py --driver /path/to/winuxcmd-driver --selectors-only
```

The runner validates the fixture bytes, row coverage and raw snapshots. It
gives each invocation a private copy of its input, stdin from `/dev/null`, two
pipes, a 10-second timeout and only `LC_ALL=C` and `TZ=UTC` in the environment.
The user tty paths must be absent under `/dev` so idle and mesg are stable
`?` values. No system utmp file is read or written by the fixture generator.
GNU [who.c](https://github.com/coreutils/coreutils/blob/v9.4/src/who.c#L567-L633)
scans in file order. Its [explicit FILE path](https://github.com/coreutils/coreutils/blob/v9.4/src/who.c#L814-L826)
bypasses the live PID checks used for the default database.

### Oracle provenance

The reference was [GNU coreutils 9.4](https://ftp.gnu.org/gnu/coreutils/coreutils-9.4.tar.xz)
built with `./configure --disable-nls` and `make -j4` on Debian 13.7,
glibc 2.41 and GCC 14.2.0. The source tarball SHA-256 was
`ea613a4cf44612326e917201bbbcdfbd301de21ffc3b59b6e5c07e040b275e52`.
The local `src/who` SHA-256 was
`fd648d4b86940808c1f8abb7add57cb67481e5b9ca8cbcec1417d42416bce8eb`.
An independent capture reproduced all [18 data hashes](SHA256SUMS).
Debian's GNU coreutils 9.7-3 also matched all 272 results.

To recapture, choose a new output directory. Capture requires the GNU 9.4
banner, checks the three-session count, then replays the newly written pack.

```sh
python3 vectors.py --who /path/to/coreutils-9.4/src/who --capture /path/to/new-pack
(cd /path/to/new-pack && sha256sum -c /path/to/who-c119/SHA256SUMS)
```

## Status on main

Base [5a7517d4](https://github.com/unixwin/WinuxCmd/commit/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f)
has **0 of the 14 selector spellings resolved**. [who.rs](../../crates/winux-cmds/src/who.rs#L567-L622)
rejects all seven option keys before FILE handling. The [operand code](../../crates/winux-cmds/src/who.rs#L652-L674)
checks existence and uses Windows sessions or an empty vector. It never
parses these bytes.

An isolated Linux compile of the unchanged applet with rustc 1.99.1 stopped
at [line 690](../../crates/winux-cmds/src/who.rs#L690) with E0282. To check the
behavior separately, a scratch copy added only the type `Vec<WhoEntry>` to
`entries` at line 663. With the repository's `winux_core::run_contained`,
that diagnostic build failed 126/126 selector comparisons. Each returned
1, empty stdout and `who: option is not supported on Windows: LONG\n` with
the corresponding long spelling. Plain `complete.utmp` gave zero bytes and
`-q` gave `\n# users=0\n`. No product build or source change is part of this pack.

Two related behaviors already have fixes on main. With redirected stdin,
[`am i` and `-m`](https://github.com/unixwin/WinuxCmd/commit/e2d1ce478c04711e3f8f64f3290d5ea2a537edee)
(wh09, wh10) return 0 with empty streams. A [missing FILE](../../crates/winux-cmds/src/who.rs#L756-L761)
also returns 0 with empty streams (wh02), or just
`NAME     LINE         TIME         COMMENT\n` on stdout with `-H` (wh26).
GNU 9.4 and the isolated diagnostic build agreed on these controls.
Neither behavior establishes support for populated FILEs.
