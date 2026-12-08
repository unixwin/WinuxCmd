# Gate coverage dashboard — COVERAGE.md

Case counts and mode columns are derived from `cases/*.tsv` — the corpus
`run-gate.sh` actually executes — and every table is claimed by a shard in
`.github/workflows/build-winuxcmd.yml` (the `rust2-gate` aggregate fails on
a case table no shard claims). C++ parity, gate verdicts and vacuous-green
detection come from `target/gate/ledger.tsv` (the last `bash
gate/run-gate.sh` run); no ledger is committed, so those columns read `-`
until the next gate run is published.

Columns:

- **GNU direct** — strict+sorted+exit rows, the share of cases whose stdout
  bytes AND exit status are gated against GNU (`sorted` compares stdout
  after `LC_ALL=C sort` on both sides; the exit status is still compared
  byte-exact).
- **C++ parity** — ledger rows byte/rc-equal on the Rust and C++
  sides (`r=c:yes`); divergence is recorded, not gated.
- **vacuous** — strict/exit rows that passed because BOTH sides were
  command-not-found (rc 127, empty stdout). A vacuous row tests
  nothing; every one is a gate-mechanism bug (see the bracket
  family, fixed 2026-11-10 in run-gate.sh).

> **stderr is NOT gated.** Every percentage in this table covers
> stdout bytes + exit status only. Diagnostics on stderr are never
> compared, so a GREEN row is not evidence that the message wording
> matches GNU — do not read "GNU direct 100%" as "the wording is
> verified". `gate/STDERR-SHADOW.md` measures the gap: a shadow
> byte-compare of stderr (`gate/run-gate.sh` writes
> `target/gate/shadow-stderr.tsv`) found 66 of 1059 currently-green
> rows in the three text shards with differing stderr — 57 of them
> pure ASCII-vs-curly quote glyphs and 6 with real content deltas
> (`tac`, `csplit` x3, `fmt`, `ptx`).

| command | cases | strict | sorted | exit | win | note | GNU direct | C++ parity | gate | vacuous |
|---|---|---|---|---|---|---|---|---|---|---|
| true | 20 | 19 | 0 | 0 | 1 | 0 | 95% | - | - | - |
| false | 20 | 19 | 0 | 0 | 1 | 0 | 95% | - | - | - |
| test | 45 | 42 | 0 | 0 | 2 | 1 | 93% | - | - | - |
| bracket | 26 | 25 | 0 | 0 | 1 | 0 | 96% | - | - | - |
| basename | 30 | 30 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| dirname | 22 | 22 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| printenv | 21 | 15 | 0 | 3 | 3 | 0 | 86% | - | - | - |
| pwd | 12 | 0 | 0 | 2 | 10 | 0 | 17% | - | - | - |
| mkdir | 22 | 22 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| rmdir | 22 | 22 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| readlink | 24 | 8 | 0 | 16 | 0 | 0 | 100% | - | - | - |
| realpath | 22 | 6 | 0 | 15 | 1 | 0 | 95% | - | - | - |
| chmod | 64 | 56 | 0 | 8 | 0 | 0 | 100% | - | - | - |
| chown | 50 | 28 | 0 | 11 | 6 | 5 | 78% | - | - | - |
| df | 108 | 36 | 0 | 54 | 17 | 1 | 83% | - | - | - |
| whoami | 20 | 2 | 0 | 6 | 12 | 0 | 40% | - | - | - |
| nproc | 22 | 8 | 0 | 4 | 10 | 0 | 55% | - | - | - |
| unlink | 22 | 22 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| sleep | 24 | 12 | 0 | 12 | 0 | 0 | 100% | - | - | - |
| base64 | 30 | 30 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| base32 | 24 | 24 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| b2sum | 34 | 33 | 0 | 1 | 0 | 0 | 100% | - | - | - |
| sha224sum | 50 | 49 | 0 | 1 | 0 | 0 | 100% | - | - | - |
| sha384sum | 28 | 27 | 0 | 1 | 0 | 0 | 100% | - | - | - |
| tac | 27 | 27 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| truncate | 30 | 30 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| uname | 22 | 2 | 0 | 4 | 16 | 0 | 27% | - | - | - |
| id | 22 | 10 | 0 | 0 | 12 | 0 | 45% | - | - | - |
| hostname | 22 | 2 | 0 | 5 | 15 | 0 | 32% | - | - | - |
| getconf | 23 | 6 | 0 | 1 | 16 | 0 | 30% | - | - | - |
| seq | 60 | 60 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| fold | 26 | 26 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| paste | 38 | 37 | 0 | 0 | 1 | 0 | 97% | - | - | - |
| tee | 24 | 21 | 0 | 1 | 2 | 0 | 92% | - | - | - |
| fmt | 26 | 25 | 0 | 0 | 1 | 0 | 96% | - | - | - |
| stat | 25 | 10 | 0 | 1 | 13 | 1 | 44% | - | - | - |
| touch | 29 | 28 | 0 | 0 | 1 | 0 | 97% | - | - | - |
| ln | 25 | 19 | 0 | 1 | 1 | 4 | 80% | - | - | - |
| sync | 22 | 0 | 0 | 20 | 2 | 0 | 91% | - | - | - |
| join | 51 | 36 | 0 | 15 | 0 | 0 | 100% | - | - | - |
| tsort | 25 | 17 | 0 | 6 | 2 | 0 | 92% | - | - | - |
| hostid | 20 | 0 | 0 | 11 | 9 | 0 | 55% | - | - | - |
| users | 20 | 0 | 0 | 15 | 4 | 1 | 75% | - | - | - |
| timeout | 41 | 5 | 0 | 33 | 3 | 0 | 93% | - | - | - |
| expand | 30 | 19 | 0 | 11 | 0 | 0 | 100% | - | - | - |
| unexpand | 27 | 22 | 0 | 5 | 0 | 0 | 100% | - | - | - |
| numfmt | 86 | 61 | 0 | 25 | 0 | 0 | 100% | - | - | - |
| head | 57 | 56 | 0 | 0 | 1 | 0 | 98% | - | - | - |
| tail | 106 | 106 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| cut | 48 | 46 | 0 | 0 | 2 | 0 | 96% | - | - | - |
| tr | 46 | 44 | 0 | 0 | 2 | 0 | 96% | - | - | - |
| od | 56 | 54 | 0 | 0 | 2 | 0 | 96% | - | - | - |
| sum | 28 | 26 | 0 | 0 | 2 | 0 | 93% | - | - | - |
| mktemp | 27 | 12 | 0 | 13 | 2 | 0 | 93% | - | - | - |
| nice | 21 | 11 | 0 | 8 | 2 | 0 | 90% | - | - | - |
| nohup | 32 | 19 | 0 | 0 | 11 | 2 | 59% | - | - | - |
| sort | 108 | 107 | 0 | 0 | 1 | 0 | 99% | - | - | - |
| factor | 46 | 41 | 0 | 4 | 1 | 0 | 98% | - | - | - |
| pathchk | 36 | 33 | 0 | 0 | 3 | 0 | 92% | - | - | - |
| ptx | 29 | 20 | 0 | 0 | 9 | 0 | 69% | - | - | - |
| shuf | 50 | 47 | 0 | 1 | 2 | 0 | 96% | - | - | - |
| csplit | 42 | 42 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| groups | 22 | 0 | 0 | 10 | 11 | 1 | 45% | - | - | - |
| who | 26 | 4 | 0 | 0 | 22 | 0 | 15% | - | - | - |
| md5sum | 33 | 29 | 0 | 2 | 2 | 0 | 94% | - | - | - |
| sha1sum | 33 | 29 | 0 | 2 | 2 | 0 | 94% | - | - | - |
| sha256sum | 33 | 29 | 0 | 2 | 2 | 0 | 94% | - | - | - |
| sha512sum | 33 | 29 | 0 | 2 | 2 | 0 | 94% | - | - | - |
| echo | 40 | 38 | 0 | 0 | 2 | 0 | 95% | - | - | - |
| rev | 25 | 20 | 0 | 2 | 3 | 0 | 88% | - | - | - |
| arch | 22 | 0 | 0 | 9 | 11 | 2 | 41% | - | - | - |
| tty | 22 | 22 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| mkfifo | 33 | 31 | 0 | 0 | 2 | 0 | 94% | - | - | - |
| mknod | 38 | 28 | 0 | 0 | 10 | 0 | 74% | - | - | - |
| chcon | 22 | 20 | 0 | 0 | 2 | 0 | 91% | - | - | - |
| runcon | 22 | 20 | 0 | 0 | 2 | 0 | 91% | - | - | - |
| cksum | 74 | 73 | 0 | 1 | 0 | 0 | 100% | - | - | - |
| chgrp | 29 | 22 | 0 | 3 | 2 | 2 | 86% | - | - | - |
| du | 54 | 45 | 0 | 3 | 6 | 0 | 89% | - | - | - |
| date | 56 | 50 | 0 | 5 | 0 | 1 | 98% | - | - | - |
| pinky | 35 | 17 | 0 | 1 | 17 | 0 | 51% | - | - | - |
| clear | 16 | 9 | 0 | 2 | 2 | 3 | 69% | - | - | - |
| reset | 17 | 9 | 0 | 0 | 2 | 6 | 53% | - | - | - |
| env | 64 | 61 | 0 | 1 | 2 | 0 | 97% | - | - | - |
| envsubst | 8 | 4 | 0 | 2 | 2 | 0 | 75% | - | - | - |
| expr | 81 | 79 | 0 | 0 | 2 | 0 | 98% | - | - | - |
| printf | 126 | 122 | 0 | 0 | 3 | 1 | 97% | - | - | - |
| chroot | 23 | 17 | 0 | 0 | 6 | 0 | 74% | - | - | - |
| cygpath | 86 | 0 | 0 | 0 | 85 | 1 | 0% | - | - | - |
| dd | 35 | 24 | 0 | 9 | 2 | 0 | 94% | - | - | - |
| rm | 50 | 50 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| tree | 28 | 0 | 0 | 25 | 0 | 3 | 89% | - | - | - |
| getfacl | 21 | 0 | 0 | 0 | 21 | 0 | 0% | - | - | - |
| install | 51 | 50 | 0 | 1 | 0 | 0 | 100% | - | - | - |
| ldd | 5 | 0 | 0 | 3 | 2 | 0 | 60% | - | - | - |
| locate | 32 | 9 | 0 | 0 | 23 | 0 | 28% | - | - | - |
| patch | 13 | 13 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| split | 20 | 20 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| updatedb | 21 | 7 | 0 | 0 | 9 | 5 | 33% | - | - | - |
| chattr | 5 | 0 | 0 | 3 | 2 | 0 | 60% | - | - | - |
| lsattr | 5 | 0 | 0 | 1 | 4 | 0 | 20% | - | - | - |
| cat | 18 | 15 | 0 | 1 | 2 | 0 | 89% | - | - | - |
| hexdump | 38 | 38 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| uniq | 27 | 20 | 0 | 5 | 2 | 0 | 93% | - | - | - |
| wc | 78 | 64 | 0 | 14 | 0 | 0 | 100% | - | - | - |
| xxd | 53 | 34 | 0 | 0 | 2 | 17 | 64% | - | - | - |
| cal | 10 | 0 | 0 | 2 | 8 | 0 | 20% | - | - | - |
| col | 44 | 33 | 0 | 11 | 0 | 0 | 100% | - | - | - |
| dos2unix | 46 | 46 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| infocmp | 6 | 0 | 0 | 1 | 5 | 0 | 17% | - | - | - |
| nl | 82 | 80 | 0 | 0 | 0 | 2 | 98% | - | - | - |
| pr | 107 | 107 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| strings | 58 | 55 | 0 | 2 | 1 | 0 | 98% | - | - | - |
| tic | 5 | 0 | 0 | 3 | 2 | 0 | 60% | - | - | - |
| toe | 5 | 0 | 0 | 1 | 4 | 0 | 20% | - | - | - |
| tput | 6 | 0 | 0 | 2 | 4 | 0 | 33% | - | - | - |
| unix2dos | 16 | 16 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| comm | 47 | 47 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| basenc | 42 | 40 | 0 | 0 | 0 | 2 | 95% | - | - | - |
| cpio | 19 | 6 | 0 | 12 | 1 | 0 | 95% | - | - | - |
| hmac256 | 6 | 0 | 0 | 2 | 4 | 0 | 33% | - | - | - |
| pidof | 5 | 0 | 0 | 3 | 2 | 0 | 60% | - | - | - |
| pldd | 8 | 0 | 0 | 5 | 3 | 0 | 62% | - | - | - |
| renice | 8 | 0 | 0 | 6 | 2 | 0 | 75% | - | - | - |
| shred | 8 | 6 | 0 | 2 | 0 | 0 | 100% | - | - | - |
| stdbuf | 118 | 114 | 0 | 0 | 0 | 4 | 97% | - | - | - |
| time | 32 | 28 | 0 | 4 | 0 | 0 | 100% | - | - | - |
| top | 52 | 0 | 0 | 21 | 31 | 0 | 40% | - | - | - |
| watch | 42 | 22 | 0 | 19 | 1 | 0 | 98% | - | - | - |
| xargs | 141 | 134 | 0 | 5 | 1 | 1 | 99% | - | - | - |
| free | 9 | 0 | 0 | 2 | 7 | 0 | 22% | - | - | - |
| logname | 30 | 27 | 0 | 0 | 3 | 0 | 90% | - | - | - |
| more | 28 | 24 | 0 | 0 | 4 | 0 | 86% | - | - | - |
| tzset | 6 | 0 | 0 | 0 | 6 | 0 | 0% | - | - | - |
| uptime | 22 | 6 | 0 | 7 | 9 | 0 | 59% | - | - | - |
| w | 22 | 10 | 0 | 0 | 12 | 0 | 45% | - | - | - |
| logger | 43 | 32 | 0 | 3 | 5 | 3 | 81% | - | - | - |
| look | 27 | 16 | 0 | 9 | 2 | 0 | 93% | - | - | - |
| mkgroup | 3 | 0 | 0 | 0 | 3 | 0 | 0% | - | - | - |
| mkpasswd | 6 | 0 | 0 | 0 | 6 | 0 | 0% | - | - | - |
| locale | 176 | 155 | 0 | 0 | 15 | 6 | 88% | - | - | - |
| getopt | 39 | 39 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| sed | 379 | 377 | 0 | 1 | 1 | 0 | 100% | - | - | - |
| diff | 17 | 17 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| diff3 | 3 | 3 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| sdiff | 6 | 6 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| find | 318 | 184 | 119 | 4 | 10 | 1 | 97% | - | - | - |
| stty | 67 | 64 | 0 | 0 | 3 | 0 | 96% | - | - | - |
| man | 15 | 7 | 0 | 0 | 8 | 0 | 47% | - | - | - |
| grep | 142 | 129 | 0 | 10 | 3 | 0 | 98% | - | - | - |
| egrep | 11 | 7 | 0 | 2 | 2 | 0 | 82% | - | - | - |
| fgrep | 9 | 6 | 0 | 1 | 2 | 0 | 78% | - | - | - |
| ls | 146 | 109 | 0 | 9 | 28 | 0 | 81% | - | - | - |
| mv | 158 | 158 | 0 | 0 | 0 | 0 | 100% | - | - | - |
| cp | 107 | 101 | 0 | 0 | 0 | 6 | 94% | - | - | - |
| dir | 11 | 10 | 0 | 1 | 0 | 0 | 100% | - | - | - |
| vdir | 11 | 10 | 0 | 1 | 0 | 0 | 100% | - | - | - |
| less | 51 | 31 | 0 | 1 | 15 | 4 | 63% | - | - | - |
| **total** | **6563** | **5097** | **119** | **575** | **686** | **86** | **88%** | - | - | - |

## Worst 5 by GNU-direct ratio

- **cygpath** — 0% GNU-direct (0/86; win-heavy value-model command)
- **getfacl** — 0% GNU-direct (0/21; win-heavy value-model command)
- **tzset** — 0% GNU-direct (0/6; win-heavy value-model command)
- **mkgroup** — 0% GNU-direct (0/3; win-heavy value-model command)
- **mkpasswd** — 0% GNU-direct (0/6; win-heavy value-model command)

GNU-direct is expected low for Windows value-model commands
(whoami/uname/id/hostname/getconf/pwd/df): their success output is
platform-inherent and gated Rust-vs-C++ instead. The dangerous
direction is GNU-direct falling on byte-platform-independent
commands (digests, encoders) — that is where a dropped `strict`
hides.