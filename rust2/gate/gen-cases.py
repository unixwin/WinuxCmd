#!/usr/bin/env python3
"""Generate gate/cases/<cmd>.tsv from explicit case tuples.

Tab-separated case tables hand-edited in an editor silently mis-align; this
generator is the single source of truth. Case tuple:

    (id, mode, setup, env, stdin, [args...])

mode: strict | exit | win   (see run-gate.sh header)
env : comma-separated K=V assignments
args: "@EMPTY@" encodes a literal empty-string argument (handled by harness)

Per-row provenance comments live in ROW_NOTES: case id -> comment lines
emitted immediately before that row, so the notes that the committed
tables carry survive regeneration. A comment attached to a row id that is
not in the table is an error (emit() raises), which keeps notes from
rotting silently.

Run from anywhere: python gate/gen-cases.py
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CASES_DIR = os.path.join(HERE, "cases")


HERE = os.path.dirname(os.path.abspath(__file__))
LEDGER = os.path.join(HERE, "..", "target", "gate", "ledger.tsv")

# Per-table provenance comments preserved on regeneration (appended after the
# two standard header lines). Keys are case-table stems.
TABLE_NOTES = {
    "cp": [
        "# cp gate cases (WP-J, rust2) — TAB-separated",
        "# junction rows: GNU side `ln -s`, exe sides `cmd /c mklink /J`",
        "# cp88-cp90 are note/SKIP: file symlinks need Windows Developer Mode",
    ],
    "chmod": [
        "# chmod gate cases (#1488 wave1 deepening) — TAB-separated",
        "# NOTE: this WSL oracle was built with preserve-root DISABLED by default,",
        "# so NO case runs `chmod -R` on '/'; preserve-root is covered by unit tests",
        "# and the explicit --preserve-root form only.",
    ],
    "chown": [
        "# chown gate cases (#1488 wave1 deepening) — TAB-separated",
        "# GNU side runs as root: numeric specs really change; named POSIX accounts",
        "# do not exist on Windows, so named-account cases are win/value-model.",
    ],
    # wave-W2 wire (#1488): cut/tr/od/sum. The dispatcher keeps the
    # WinuxCmd-branded --help/--version interception (REPLACEMENT-RECIPE §1),
    # so those rows are `win` (Rust vs C++ status only) exactly like
    # rev/echo/grep; the wired product's bytes for them are covered by the
    # old-vs-new matrix (gate c), not by the GNU oracle.
    "cut": [
        "# cut gate cases (#1488 wave4a + wave-W2 wire)",
        "# ct32/ct33 --help/--version are win: brand interception stays C++",
    ],
    "tr": [
        "# tr gate cases (#1488 wave4a + wave-W2 wire)",
        "# tr36/tr37 --help/--version are win: brand interception stays C++",
    ],
    "od": [
        "# od gate cases (#1488 wave4a + wave-W2 wire)",
        "# od35/od36 --help/--version are win: brand interception stays C++",
        "# od37+ cover the wire: -j/-N absolute addresses, -S/--strings, the",
        "# old-style [FILE] [[+]OFFSET] [[+]LABEL] operand form",
    ],
    "sum": [
        "# sum gate cases (#1488 wave4a + wave-W2 wire)",
        "# sm18/sm19 --help/--version are win: brand interception stays C++",
    ],
    "mkfifo": [
        "# mkfifo gate cases (wave-W4 wiring, #1488) — TAB-separated",
        "# Probed against WSL coreutils 9.4 with",
        "# rust2/target/probe/w4-mkfifo-mknod.sh (GNU side creates REAL fifos;",
        "# the Windows sides create the #1038 !<fifo> marker, so stdout/rc are",
        "# comparable but the on-disk node type is checked by the unit tests).",
        "# mf20/mf21 are win: the wired product answers the sole",
        "# --help/--version with the WinuxCmd-branded dispatcher surface",
        "# (suite-wide help convention, wave6 precedent), not GNU text.",
    ],
    "top": [
        "# top gate cases (#1488 top lane) - TAB-separated",
        "# Oracle: procps-ng 4.0.4 in WSL (LC_ALL=C.UTF-8). top reads /proc,",
        "# Windows has none, so this port's data source is its own and the live",
        "# NUMBERS are not comparable. Every remaining win row therefore names",
        "# what it pins (a header layout, a sort ordering, a documented",
        "# divergence) rather than saying 'not comparable'. Rows that could only",
        "# assert 'it printed something' are deliberately absent.",
        "# STATUS: every argument-parse rule is `exit`, i.e. the Rust driver is",
        "# scored against GNU directly. An earlier revision classified them `win`",
        "# on the belief that GNU exits 0 after a usage diagnostic; that was",
        "# measured wrongly (through a shell pipeline / $(), which report the",
        "# wrong process). Reading the child's own status shows GNU exits 1 for",
        "# all of them, and so does the port. Method note:",
        "#   wsl -- bash -c 'c; echo $?'",
        "# pre-expands the inner $?, so the status it prints is not the child's;",
        "# only a real child-process status is trustworthy.",
        "# tp16 is the one REAL divergence left, and it is `win` so the row",
        "# records both sides rather than scoring it: with -E e GNU accepts the",
        "# scale and then dies in tty setup on a non-tty (rc 1, empty stdout,",
        "# 'top: failed tty get'), while the port renders frames and exits 0.",
        "# That is the interactive/no-tty boundary, not an argument-parse rule;",
        "# a gate cannot score it without pinning one side's tty model.",
        "# tp25/tp26 pin -n 0, which GNU rejects and the port now rejects too.",
        "# The batch-frame and -O/help rows stay win: their stdout is a live",
        "# sample or the product's own branded text, so Rust-vs-C++ status is the",
        "# meaningful comparison.",
    ],
    "pr": [
        "# pr gate cases (#1488 pr lane) - TAB-separated",
        "# Oracle: WSL coreutils 9.4 (LC_ALL=C.UTF-8); every header row pins",
        "# -D to a literal because the default format is the file mtime.",
    ],
    "mknod": [
        "# mknod gate cases (wave-W4 wiring, #1488) — TAB-separated",
        "# Probed against WSL coreutils 9.4 (rust2/target/probe/w4-mkfifo-mknod.sh).",
        "# Device-node rows are win because the WSL oracle runs as ROOT and",
        "# really creates block/char nodes (probed rdev=1:3 etc.); Windows has",
        "# no device-node type, so both Windows sides report EPERM and only",
        "# Rust-vs-C++ can be compared. mn20/mn21 are win for the sole",
        "# --help/--version branded product surface (mkfifo precedent).",
    ],
    "expr": [
        "# expr gate cases (rust2 port, #1946) — TAB-separated",
        "# Probed against WSL GNU coreutils 9.4 under LC_ALL=C.UTF-8; every",
        "# row is a strict byte/status comparison except xp80/xp81.",
        "# Exit-status contract: GNU pins 0 (true/non-null), 1 (null/0),",
        "# 2 (invalid expression: syntax, division by zero, non-integer,",
        "# regex compile), and 3 (EXPR_FAILURE, an internal-error path via",
        "# error(EXPR_FAILURE, ...) on ERANGE / matcher failure that argv",
        "# cannot reach). 0/1/2 each get named rows here; 3 is documented,",
        "# not row-tested, because no argument string drives it.",
        "# xp80/xp81 are win: the wired product answers a sole --help/--version",
        "# with the WinuxCmd-branded dispatcher surface (suite-wide convention",
        "# on cat/cut/tr/uniq), not GNU text; Rust-vs-C++ status only.",
    ],
    "man": [
        "# man gate cases (rust2 port, #1488 man lane) - TAB-separated",
        "# Probed against man-db 2.12.0 (rust2/target/probe/man-strict.sh).",
        "# Strict rows are the faces man-db also words and are name-source-",
        "# independent: unknown page/keyword (rc 16, unprefixed), option grammar",
        "# (man's own Try line), [DIFFERS] options, and no-operand. Win rows are",
        "# the page body, -w's synthetic path, -l (product-only [EXT]), -k over",
        "# 178 names vs man-db's 7313-page index, and --version/-V (branded).",
    ],
    "mv": [
        "# mv gate cases (rust2 mv lane, WP-J) — TAB-separated",
        "# Probed against WSL coreutils 9.4 via rust2/target/probe/mv-probe*.sh.",
        "# junction rows: GNU side `ln -s`, exe sides `cmd /c mklink /J`;",
        "# LX rows build the DrvFs reparse tag with `wsl.exe ln -s`.",
        "# mv151-mv158 (#1764 reland): the GNU 9.4 contracts behind the 12",
        "# gtest cases — subdirectory-of-itself wording, trailing-slash dest,",
        "# --interactive takes no argument, literal wildcard, empty operands.",
        "# --exchange stays [DIFFERS]: GNU 9.4 rejects it (mv59), 9.5 added it.",
    ],
    "dd": [
        "# dd gate cases (rust2 port, #1488) — GNU coreutils 9.4, LC_ALL=C.UTF-8",
        "# dd writes DATA to stdout and its SUMMARY to stderr; the harness gates",
        "# stdout bytes + status, so a data row (if=FILE, of omitted) is strict.",
        "# Rows whose only observable is stderr (operand diagnostics, the",
        "# summary line, the transfer rate) are `exit`: status only.",
        "# dd24-of-file is `win`: with of=FILE the bytes land in the file, so",
        "# only the Rust-vs-C++ status is compared.",
    ],
    "unix2dos": [
        "# unix2dos gate cases (#1972 on the #1969 rust2 port) — TAB-separated",
        "# ORACLE: upstream unix2dos 7.5.4 on the WSL PATH (not coreutils).",
    ],
    "stty": [
        "# stty gate cases (rust2 port, #1981; help/version owned by the verb",
        "# since #1985 item 9) — TAB-separated",
        "# Probed against WSL coreutils 9.4 (rust2/target/probe/stty-gate-candidates.sh).",
        "# The harness redirects every stream, so no row has a terminal: each strict",
        "# row is the non-tty contract (option/setting grammar + the diagnostics that",
        "# precede the device read) and stdout is empty on all of them. The console",
        "# faces (-a/-g/bare listings, rows/cols, mode writes) are unit-tested in",
        "# winux-cmds and probed under ConPTY (rust2/target/probe/conpty_*.py).",
        "# st38/st52/st53 are strict: the verb owns --help/--version (the dispatcher",
        "# own-help group hands the tokens over, so product and driver both print",
        "# the probed 9.4 blocks) and the sole-spelling bytes equal the oracle's.",
    ],
    "nl": [
        "# nl gate cases (#2029 port + wire) — TAB-separated",
        "# Every row is `strict` except the two closed-stdin `note` rows: this",
        "# oracle's bytes are platform-independent (no device names, no",
        "# directory order, no account rendering), and the driver serves GNU's",
        "# own --help/--version text, so even the help surface compares",
        "# byte-for-byte.",
        "# Probed against WSL coreutils 9.4 with argv handed over by Python",
        "# subprocess (the channel that never lets an MSYS layer rewrite an",
        "# operand), setup run in each side's scratch dir.",
        "# nl50-nl55 pin `line number overflow`: the overflowing line still",
        "# prints and the run dies on the NEXT numbered line (rc 1).",
        "# nl67 pins GNU's in-place `-d` C buffer (`-d ABC -d X` -> \"XBC\").",
        "# The 2 GiB-field width case (-w 2147483647) is deliberately absent:",
        "# GNU itself needs >10 s to emit that field, past the harness's",
        "# per-case timeout, so it cannot be gated here.",
        "# stderr: of the 82 rows, 68 are byte-identical, 12 differ only in the",
        "# value-quoting style below, and nl81/nl82 differ by the recorded",
        "# closed-stdin deviation (GNU's doubled EBADF pair vs none). Note that",
        "# `bash gate/stderr-check.sh nl` visits only 14 rows on a MSYS host:",
        "# its DIFF branch runs `head|od|tr|head` through PATH, the product",
        "# applets resolve first, and they swallow the enclosing loop's table",
        "# stream - so its printed total is a truncated count, not 82.",
        "# The 12 quoting diffs are nl14/nl16/nl28/nl31/nl32/nl34/nl41/nl42/",
        "# nl47/nl48/nl55/nl56: GNU quotes the rejected value with the locale's",
        "# curly marks (U+2018/U+2019), while these fallbacks keep straight",
        "# quotes because the keys are shared with the C++ catalog and",
        "# i18n_rust's merge requires identical literal shapes. That is the",
        "# same stderr-only divergence the cut/tr value-quoting keys carry;",
        "# stdout and rc still gate strictly.",
    ],
    "dos2unix": [
        "# dos2unix gate cases (#1972 on the #1969 rust2 port) — TAB-separated",
        "# ORACLE: upstream dos2unix 7.5.4 on the WSL PATH (not coreutils; see",
        "# the gen-cases.py comment). Inputs are printf-built files read with -O.",
    ],
    "basenc": [
        '# basenc gate cases (#1488, gate-unclaimed lane) - TAB-separated',
        '# Oracle: WSL coreutils 9.4 (LC_ALL=C.UTF-8), probed 2026-12-05 with',
        '# rc and exact stdout bytes recorded per row and replayed against the',
        '# Rust driver on this tree.',
        '# be41/be42 are note: --base58 is a coreutils 9.8 feature and the 9.4',
        '# oracle rejects it as an unrecognized option, so it cannot gate yet',
        '# (same class as mv59 --exchange). Registered in note-registry.tsv.',
    ],
    "cpio": [
        '# cpio gate cases (#1958) — GNU cpio 2.15, LC_ALL=C',
        '# cp14/cp15 are strict: --version/--help are the GNU cpio blocks the',
        "# rust2 body embeds, compared byte-for-byte (find's fd001/fd003",
        '# precedent). cp15-help pins the help body through a pager-free pipe.',
        '# Archive-image rows are exit because a newc header embeds',
        '# inode/mode, which are filesystem-derived and not byte-comparable',
        '# across hosts; copy-pass rows stay strict because no archive is',
        '# written.',
        "# cp09 passes -H newc on both sides: GNU's default writer is `bin`",
        '# (070707), so it cannot append to the newc image the fixture builds',
        "# unless the row names the format. Both default to binary.",
        '# See DOCS/cpio-default-format.md.',
        '# cp07-cp10 measure the fatal-error status (GNU 2), now matched.',
    ],
    "cygpath": [
        '# cygpath gate cases (#176 table-completion) - TAB-separated',
        '# cygpath is a Windows-only path converter with NO GNU coreutils',
        '# equivalent, so there is no GNU oracle to score against. The oracle',
        '# here is the preserved C++ body (src/commands/cygpath.cpp plus its',
        '# CYGPATH_OPTIONS registration) that the rust2 port replaced: every',
        "# row is `win` mode, i.e. the Rust driver's exit status vs the C++",
        "# dispatcher's, and stdout is recorded but not compared.",
        '#   * cg86-h-short is the one `note`: `-h` is absent from the C++',
        '#     option table (only --help is documented), so the dispatcher',
        "#     pre-pass rejects it (rc 1) while rust2's argopt maps bare `-h`",
        '#     to --help (rc 0). Real pre-existing divergence, recorded in',
        '#     gate/note-registry.tsv, not gated.',
        '#   * --version is `win` and not note: both faces exit 0; only the text',
        '#     differs (GNU banner vs the 1.x WinuxCmd banner), and win mode',
        '#     does not compare stdout.',
    ],
    "env": [
        '# env gate cases (#1488 env lane) — TAB-separated',
        '# Probed against WSL coreutils 9.4 (env.c read directly; every row',
        '# re-runs against the distro binary).',
        '# Every row controls the environment with -i: an uncontrolled dump is',
        '# platform-dependent (the inherited block differs per host), so a',
        '# whole-environment row would never compare. Rows whose child is the',
        '# product exe on PATH use printenv (wired, order-preserving) as the',
        '# observable child; `sh -c` rows stay exit because the Windows sides',
        '# have no POSIX sh.',
        '# ev60/ev61 --help/--version are win: the branded dispatcher',
        '# interception stays C++ (printenv/echo precedent).',
        '# ev62/ev63 keep -v in a strict row because strict compares stdout',
        '# only; the trace lines are recorded, not gated.',
        '# The -u rows observe the removal through `printenv NAME` (one',
        '# controlled value or rc 1), never a bare `printenv` dump: the',
        '# inherited block is platform-dependent and cannot compare.',
        '# The 126/127 rows are rc-only in practice (both sides print empty',
        "# stdout; each side's diagnostic bytes are captured in the gate's",
        '# gnu-stderr-samples file). That is the established nohup/nice',
        '# shape (nh04/nh26/nh28, nc06/nc07), not a vacuous row: the status',
        '# and the resolver path really run.',
    ],
    "less": [
        '# less gate cases (#1997 R2) — TAB-separated',
        '# less is a pager, standalone upstream (Mark Nudelman), not coreutils/',
        '# util-linux/procps. The port keeps two faces, and the rows split the',
        '# same way:',
        '#',
        '#   strict — the NON-TTY face. With stdout redirected GNU less is a',
        '#     byte passthrough (`less FILE` == `cat FILE`), and every documented',
        '#     option is accepted but has no non-tty effect. These rows compare',
        '#     stdout bytes AND rc against the WSL oracle, so the passthrough',
        '#     contract (raw bytes, CRLF, 0xFF, NUL, no trailing newline, -NUM,',
        '#     -z shapes, --rscroll, --line-num-width, the whole option set) is',
        '#     really gated. ls01-ls31 pass today; ls32 is the only non-strict',
        '#     non-note row: GNU prints the option AFTER a file operand as a',
        '#     second file name (the port permutes it), recorded as `exit`: the',
        "#     rc still matches, only the stray '-N: No such file' line differs.",
        '#     The -n/-N line-number polarity (#1999 item 1, fixed: numbers OFF',
        '#     by default, -N on, -n suppress) is a TTY-only face and therefore',
        '#     unit-pinned in less.rs, not row-pinned here: with stdout',
        '#     redirected every flag shape is the same passthrough bytes.',
        '#',
        '#   win — the INSIDE-pager faces and the metadata surface, where no GNU',
        '#     comparison exists:',
        '#       * --help / --version print the less 710 blocks (R3a/R3b). The',
        '#         WSL oracle is less 590, a DIFFERENT release, so its bytes are',
        '#         not comparable; the Rust-vs-C++ pair IS the contract (the',
        '#         product path must render the same 710 text), and the 710',
        '#         bytes themselves are pinned by less.rs unit tests.',
        '#       * `--help=1`/`--version=1`: since the #1999 fix the Rust face',
        '#         follows GNU (warn "should not be followed by =", continue,',
        '#         rc 0), which the 590 oracle shares on stdout+rc, so ls38/',
        '#         ls39 are strict now; the C++ face still errors rc 1.',
        '#   strict — the ERROR faces, GNU-shaped since the #1999 fix (items',
        '#     3-9, 11): missing files and directory operands carry GNU',
        '#     wording, multi-operand runs never abort (rc 0 when any file',
        '#     shows; pre-success diagnostics on stderr, later ones appended',
        '#     to stdout), unknown options and bad numbers warn and continue.',
        '#     stderr is shadow-compared only, so the rows gate stdout+rc;',
        '#     the exact diagnostic bytes are unit-pinned in less.rs. The',
        '#     C++ face keeps the predecessor wording and abort-on-error',
        '#     behaviour — a documented Rust-ahead divergence, so these rows',
        '#     left `win` with the fix. Four of them (ls40, ls41, ls52,',
        '#     ls53) cannot be strict either: the gate oracle is less 590,',
        '#     whose non-tty error face routes every diagnostic to stdout',
        '#     and exits 0 even when all operands fail, while 710 (and the',
        '#     port) routes pre-success diagnostics to stderr and exits 1',
        '#     when nothing could be shown. Those four are notes, like',
        '#     ls50/ls51; the rows where a success comes first (ls42,',
        '#     ls54) agree across versions and are strict, as are the',
        '#     warning-only faces (ls43-ls47, ls55-ls57).',
        '#   note — three shapes where the two oracles themselves disagree and',
        "#     the port follows 710 (the review's oracle): `-z` and `--rscroll`",
        "#     with no value exit 1 on 710 but 0 on the distro's 590, and bare",
        "#     `-h` is argopt's framework -h->--help hijack (#1970 R3e, named",
        '#     in the review and deliberately not fixed in less.rs). Recorded',
        '#     via gate/note-registry.tsv, never gated.',
        '#',
        '# Probed 2026-12-06: Rust driver at target/debug/winuxcmd-driver.exe,',
        '# C++ dispatcher build-vs/usr/bin/winuxcmd.exe, GNU less 590 in the',
        "# gate's Ubuntu-24.04 distro.",
    ],
    "locale": [
        '# locale gate cases (#2003) — TAB-separated, generated by locale_rows',
        "# `locale` is a glibc program, not coreutils: the oracle is glibc's",
        '# /usr/bin/locale (WSL Ubuntu 24.04, GLIBC 2.39), probed 2026-12-06.',
        '# The corpus rows were authored against coreutils 9.4 for the rest of',
        "# the tables; locale's OWN text is glibc's, so this file is the one",
        "# place the oracle's --version banner is glibc's too.",
        '#',
        '# THE ENVIRONMENT IS PART OF THE INPUT. `locale` prints the locale',
        '# environment (LANG/LANGUAGE/LC_*), and every item value comes from the',
        '# locale named by LC_ALL > LC_<category> > LANG > POSIX fallback (#2005:',
        '# the port resolves the fallback like glibc now, but the GNU side still',
        '# reads C.UTF-8 pinned by run-gate.sh, GATE_GNU_LOCALE). So',
        '# every row that can be env-dependent pins the whole set in the env',
        "# column instead of inheriting either side's default.",
        '#',
        '# Rows that WOULD be env-dependent without the pinned env column:',
        '#   lo01-lo04  the default report — LANG/LANGUAGE/LC_ALL plus all 12',
        '#              LC_* lines are literally the environment echoed back.',
        '#   lo05-lo16  the 12 category dumps — the values are the fields of the',
        '#              locale each category resolves to; without a pinned',
        '#              LC_ALL they are whatever the host happens to select.',
        '#   lo-k-*     the keyword lookups — same, one field each.',
        '#   lo17       `locale -a` sorts with strcoll under LC_COLLATE, so even',
        '#              the ORDER changes with the locale (probed: C order !=',
        '#              en_US.UTF-8 order on the same host).',
        '#   lo18-lo19  `locale -m` is env-independent (charmap dir listing), but',
        '#              is pinned anyway so the row cannot inherit a stray',
        '#              LC_ALL that changes nothing and hides a change that does.',
        '#',
        '# Live diagnostics: `locale: unknown name "X"` is glibc\'s (error(1, 0,',
        '# ...) in locale-spec.c) and is what the port prints, so lo29-lo40 are',
        '# strict (including the `NAME=VALUE` shape, which glibc does NOT accept',
        '# as an assignment: lo39/lo40 pin the unknown-name rejection). The',
        '# `--help`/`--usage`/`--version` bodies are NOT byte-equal —',
        '# the port still carries the 1.x wording and a coreutils banner (review',
        '# R3(a)/(b) own that fix) — so lo53-lo56 are `win` (Rust-vs-C++ status),',
        '# exactly like the other wired commands whose brand block stays C++.',
        "# `-?` is GNU's alias for --help and this port's argopt does not map it",
        '# (R3(f)), so lo57 is `win` for the same reason: the status the two',
        '# Windows sides must share, not the glibc text they do not.',
        '# `-h` is rejected by glibc (rc 64) and hijacked to --help by this',
        "# port's argopt (rc 0) while the C++ body rejects it (rc 1) — a live",
        '# Rust-vs-C++ divergence, so lo58 is a registered `note`, not a `win`.',
        '#',
        '# `-a` is `win`, not `strict`, by construction: glibc enumerates the',
        "# host's /usr/lib/locale + locale-archive (5 entries on this distro),",
        '# while the port enumerates Win32 NLS locales via EnumSystemLocalesEx',
        '# (100+ entries). The two catalogues are different by design — no env',
        '# value makes them agree — so the row pins only that both sides exit 0',
        '# and the port matches the C++ predecessor it replaced.',
        '# `-m` is `win` for the same catalogue reason: glibc lists 236 charmap',
        '# files from the charmap dir, the port answers its hardcoded set',
        '# (R3(d) owns restoring EnumSystemCodePagesW).',
        '# The default-report QUOTING divergences (#2005 items 3-4: glibc',
        '# prints a category line UNQUOTED when it comes from its own LC_*',
        '# with LC_ALL empty, and shell-escapes specials) and the three',
        '# C.UTF-8 value-model gaps are registered `note` rows: they record',
        '# live divergences instead of gating a claim the port does not keep',
        '# (see below and gate/note-registry.tsv). The fallback-NAME',
        '# divergence (#2005 item 1) is FIXED in the port — the POSIX',
        '# fallback answer is pinned by the locale.rs unit test — while its',
        '# row expression stays a note, because the env column cannot unset',
        '# a variable (see the note rows below).',
    ],
    "locate": [
        '# locate gate cases (#1488) - TAB-separated',
        '# Oracle note (this table is deliberately split): the port implements',
        '# mlocate 0.26 semantics over a PLAIN-LINE database (one path per line),',
        '# which is the format its replaced C++ body used. The only locate the',
        "# gate's Ubuntu-24.04 distro ships is plocate 1.1.19, a different",
        '# implementation: it reads a BINARY database, exposes a smaller option',
        '# set, and prints its own help/version text. Neither plocate nor the',
        '# Debian mlocate 0.26 binary can read a plain-line database, so NO',
        '# search row can be compared with a real locate oracle.',
        '#',
        '# What that leaves honestly gateable:',
        '#   loc01-loc09 are strict. They are the getopt diagnostics that plocate',
        '#     and the port word identically and that exit before any database is',
        '#     opened (missing pattern, unknown/ambiguous option, an option that',
        '#     forbids an argument, an invalid/negative limit, an unreadable -d',
        '#     database). stdout is empty on both sides and the status matches,',
        '#     which is exactly the strict contract.',
        "#   loc10-loc13 are win. --help/-h/--version/-V print this port's",
        "#     mlocate-shaped text, which is not plocate's, so there is no GNU",
        '#     comparison; the rows compare the Rust driver against the C++',
        '#     dispatcher (echo.tsv ec29/ec30 precedent for a surface the oracle',
        '#     cannot speak to).',
        '#   loc14+ are win: the documented option surface run over a plain-line',
        '#     database the setup column builds. They exist to prove every',
        '#     documented flag is accepted and reaches the same status through',
        '#     both product faces; the search SEMANTICS are pinned by the',
        '#     locate.rs unit tests, not here, because no oracle can share the',
        '#     plain-line format.',
    ],
    "pldd": [
        '# pldd gate cases (#1488 rust2 port) — TAB-separated',
        '# Oracle is glibc pldd 2.39 (argp), NOT coreutils: exit 1 for a bad or',
        '# unopenable PID, 64 for an unknown option. -n is predecessor WinuxCmd',
        '# surface with no glibc counterpart, so every -n row is win (Rust vs',
        '# C++ status); the positive -n row names @SELF_PID@, a helper the',
        "# harness parks in each side's own process table.",
    ],
    "printf": [
        '# printf gate cases (rust2 port, #1990) — TAB-separated',
        '# Probed against WSL GNU coreutils 9.4 under LC_ALL=C.UTF-8; every row',
        '# is a strict byte/status comparison except pf112/pf113.',
        '# Row map:',
        '#   pf01-pf20  the conversions: %s %d %i %u %x %X %o %c %% and the',
        '#              numeric argument forms (char constant, octal, hex,',
        "#              strtoimax's longest-prefix stop at garbage)",
        '#   pf21-pf44  width/precision: right/left, zero-pad, +/-/space/#,',
        '#              precision-on-int, float/e/g precision, and the four',
        '#              `*` dynamic forms (width, negative width, precision,',
        '#              both) plus a zero `*` width',
        '#   pf45-pf60  escapes: \\n \\t \\\\ \\0 \\NNN \\xHH \\uHHHH \\UHHHHHHHH,',
        "#              GNU's echo-the-backslash fallback (\\q), the fatal",
        '#              \\x-with-no-digit and surrogate \\u, and \\c',
        '#   pf61-pf70  b vs s argument reuse: the format is re-run while',
        '#              arguments remain, so %s and %b mix per iteration',
        '#   pf71-pf76  missing arguments: empty string / zero defaults',
        '#   pf77-pf83  %q shell quoting',
        '#   pf84-pf91  invalid directives: rc 1, no stdout, the whole',
        "#              directive quoted (%.0c, %5b, %#s, %0s, %'x)",
        '#   pf92-pf99  `--` handling, `-` as an operand, and the leading',
        '#              `-v VAR` extension WinuxCmd declares',
        '#   pf100-pf111 the rest of the probe surface: ERANGE, inf/nan,',
        '#              glibc %a, -0, length modifiers, a 100000-wide field',
        '#   pf114-pf124 the long double (Ext80) decimal face: the 65-bit',
        '#              quotient normalisation, clone-rem-before-shift, exact',
        '#              digit rendering, an umax %Lf, 2^16384 and a',
        '#              2^-16445 subnormal (GNU ERANGE). No prior row ever',
        '#              fed printf a long double.',
        '#   pf125-pf127 the `*` operand validated as int: above INT_MAX is',
        "#              fatal with GNU's invalid-width/precision diagnostic.",
        '#   pf128 is note: the R3-h allocation cap - GNU attempts the',
        '#              printf(3) field and dies with a write error, the port',
        '#              caps at 1e6 and prints. Registered in note-registry.tsv,',
        '#              never gated (stdbuf note-row precedent).',
        '# pf112/pf113 are win: the sole --help/--version go through the',
        '# branded dispatcher in the product, so only Rust-vs-C++ status is',
        '# comparable (echo ec29/ec30 precedent).',
    ],
    "time": [
        '# time gate cases (#1488) - TAB-separated',
        '# Oracle: WSL GNU time 1.9 (LC_ALL=C.UTF-8), probed 2026-12-05.',
        '# time writes its resource report to STDERR, so a strict row compares',
        "# the timed command's stdout PLUS the process status; the report body",
        '# (user/system/elapsed seconds) is timing-varying and never enters the',
        '# comparison. Rows whose child prints nothing still gate rc, which is',
        '# what every diagnostic moves: -h and --posix are rejections (rc 125),',
        '# a missing program / unrecognized option / missing option argument',
        "# are rc 125, an unresolvable command is rc 127, and the child's own",
        '# status propagates (1, 3, 7).',
        '#',
        "# -h is DOCUMENTED in time's --help table (`-h,  --help`) but absent",
        '# from its optstring "af:o:pqvV", so GNU rejects a bare -h as',
        '# "invalid option -- \'h\'" while --help/--h work. That asymmetry is',
        "# real and is gated (tm04 vs tm01/tm02). -V is version and --version's",
        '# long form; -h is NOT --help.',
        '#',
        '# The report selector is last-wins over -p/-f in argv order and any -v',
        '# prints the verbose block (tm18-tm20); the report is on stderr, so the',
        "# row's stdout is still only the child's output.",
    ],
    "tree": [
        '# tree gate cases (#1949) — TAB-separated',
        "# `tree` is Steve Baker's Linux tree, NOT a coreutils applet: there is",
        '# no coreutils equivalent. Two oracles were probed for this table:',
        "#   * the distro's tree 2.1.1-2ubuntu3.24.04.2 (WSL Ubuntu 24.04). CI",
        '#     must install it: it is universe/optional and the base image does',
        '#     not ship it, so preflight would report MISSING without the apt',
        '#     step in the gate shard job.',
        "#   * the C++ body this port replaced (main's src/commands/tree.cpp,",
        '#     rebuilt as build-vs) for the Rust-vs-predecessor status.',
        '# No row is `strict`: the two sides cannot agree byte-for-byte, for two',
        '# structural reasons that are not port defects:',
        '#   * the root header echoes a different spelling — upstream repeats the',
        '#     operand as typed, the Windows sides echo the absolute native path;',
        '#   * the report counts differently — upstream counts the listed root as',
        '#     a directory (`3 directories, 3 files`), the predecessor and the',
        '#     port print `2 directories, 3 files` for the same fixture.',
        '# So each row pins what the two oracles CAN share:',
        "#   * `exit` — the port's status equals upstream's. That is real",
        '#     upstream parity for the depth/pattern/missing-operand surface even',
        '#     though the bytes are platform-form-bound.',
        '#   * `note` — a documented status divergence, registered in',
        '#     gate/note-registry.tsv, never gated. Two classes remain: options',
        '#     upstream has and this port does not (--noreport, -i), and a missing',
        '#     operand, where upstream exits 2 and the port exits 1.',
        '# `-h` and `-L 0` were promoted out of `note` once the port matched',
        '# upstream: -h/--human-readable is a real option now, and -L 0 takes',
        "# upstream's own `n >= 1` bound. -C keys off the INJECTED isatty(1)",
        '# (tree_with_meta), and the gate always redirects, so its row is the',
        '# uncoloured-stream exit row the harness can actually observe.',
    ],
    "wc": [
        '# wc gate cases (rust2 port, #1488) — GNU coreutils 9.4, LC_ALL=C.UTF-8',
        '# strict: stdout bytes + status gated; exit: status only (the operand',
        '# diagnostics are stderr, which this harness records rather than gates).',
        '# The full --help/--version surface IS strict: it is the probed oracle',
        '# text byte for byte (sha256-identical to the WSL 9.4 output).',
        '# Shell-escaped names (spaces, quotes, newlines) live in the unit',
        '# tests: the setup column is a bare sh snippet and NTFS refuses some',
        '# of those names, while the quoting renderer is what the rows use.',
    ],
    "xxd": [
        '# xxd gate cases (rust2 port #1888; #1950 face completion)',
        '# Oracle: the GNU leg of this gate - WSL Ubuntu 24.04 vim-common',
        '# 9.1.0016, self-reporting "xxd 2023-10-25 by Juergen Weigert',
        '# et al.". NOT coreutils: `xxd -h`/`--help` exit 1 with the usage',
        '# block on stderr, and a missing operand exits 2 - both differ from',
        '# the WinuxCmd dispatcher answer. Issue #1950 names a newer oracle',
        '# (vim 9.2.1417, "xxd 2026-06-16"); the two builds were probed',
        '# side by side and disagree on a fixed set of faces (-e gutter',
        '# spacing since vim #15899, the -v/-h text, mixed type flags, -t,',
        '# -R always, -o >= 2^63 with -d). For -e, Vim 9.2 moves the',
        '# ASCII gutter one column closer. The four new -e success rows',
        '# compare status against 9.1. Rust unit tests pin 9.2 output.',
        '# strict = probed byte-identical: the dump/plain/include/reverse',
        '#         cores plus every #1950 face - -b bits, -e little-endian,',
        '#         -a autoskip, -d decimal addresses, -v version (stderr,',
        '#         rc 0), -s address advance with abs/+rel/-from-end and',
        '#         strtol base-0 spellings (incl. the rc 4 of -s +-N),',
        '#         -c 0/garbage re-default, the 256-column cap and the',
        '#         (int) truncation of the strtol value, -g 0/negative',
        '#         clamps, -u data-face-only upper case (0X include',
        '#         prefix), -r addressed through the OUTPUT seek: a gap',
        '#         NUL-pads a fresh stdout file and leaves no trace past',
        '#         the last write, a backwards address rewinds and',
        '#         overwrites with rc 0, rc 5 only for a negative target,',
        '#         rc 255 cannot-revert, infile rc 2, outfile rc 3, and',
        '#         the outfile operand for every dump type (the gate',
        '#         scores stdout+rc; the patched outfile bytes are pinned',
        '#         by the rust2 unit tests and the lane probe set). The',
        '#         -r outfile rows xx76-xx79, xx91, xx92 run the',
        '#         two-operand form `xxd -r [opts] - pre`; there only the',
        '#         rc 5 rows (xx79, xx91) and the rc 3 row (xx92) differ',
        '#         from the 7a9bcdc6 base on stdout+rc; the patched',
        '#         bytes are pinned by the rust2 unit tests only.',
        '# win   = --help/--version keep the branded dispatcher answer.',
    ],
}


# The two dispatcher-surface notes repeat across every brand-intercepted
# --help/--version row; keep them as named constants so ROW_NOTES stays
# readable and the wording cannot drift between tables.
WIN_HELP_BARE = (
    "# [win] bare --help/--version: the dispatcher intercepts the whole token "
    "and prints the WinuxCmd brand text (echo.tsv ec29/ec30 precedent; product "
    "design, not a GNU comparison).")
WIN_HELP_PREFIX = (
    "# [win] help/version token reached the dispatcher (prefix/extra-arg "
    "form): it prints the WinuxCmd brand text, and old C++ == new was "
    "measured, so this row is a product-design comparison, not GNU "
    "(echo.tsv ec29/ec30 precedent).")

ROW_NOTES = {
    'regtool': {
        'rg03-help-short': [
            "# [note] -h is help in the Rust body (rc 0) but the C++ dispatcher's",
            "# option table does not know the short spelling and rejects it",
            "# (rc 1, \"invalid option -- 'h'\"). Recorded, never gated: the",
            "# divergence is on the legacy C++ side, so a win row would be red",
            "# for a C++ quirk the Rust port already fixed.",
        ],
    },
    'arch': {
        'ar02-help': [
            WIN_HELP_BARE,
        ],
        'ar03-version': [
            WIN_HELP_BARE,
        ],
        'ar04-abbrev': [
            WIN_HELP_PREFIX,
        ],
        'ar05-abbrev-hel': [
            WIN_HELP_PREFIX,
        ],
        'ar08-operand-then-help': [
            WIN_HELP_PREFIX,
        ],
        'ar19-version-extra': [
            WIN_HELP_PREFIX,
        ],
        'ar20-help-extra': [
            WIN_HELP_PREFIX,
        ],
        'ar21-help-version': [
            WIN_HELP_PREFIX,
        ],
        'ar22-version-help': [
            WIN_HELP_PREFIX,
        ],
    },
    'chown': {
        'cw50-from-nomatch-verbose': [
            '# [note] owner/group names are SID-qualified on Windows (§6 ownership), so',
            '# the GNU "retained as root" text is platform-bound; the ctest pins it.',
        ],
        'cw51-group-only-verbose': [
            '# [note] group-only -v keeps the ownership noun; the account name differs.',
        ],
    },
    'df': {
        'df07-c-drive': [
            '# [win] native drive-letter operands: GNU on WSL cannot stat a native Windows spelling (it sees a relative name), so this is a platform-surface row; the ctest pins the product behavior (native `C:\\` resolves to its volume).',
        ],
    },
    'groups': {
        'gr08-help': [
            WIN_HELP_BARE,
        ],
        'gr09-version': [
            WIN_HELP_BARE,
        ],
        'gr10-version-help': [
            WIN_HELP_PREFIX,
        ],
        'gr20-help-extra': [
            WIN_HELP_PREFIX,
        ],
        'gr21-version-extra': [
            WIN_HELP_PREFIX,
        ],
    },
    'nohup': {
        'nh09-help': [
            WIN_HELP_BARE,
        ],
        'nh10-version': [
            WIN_HELP_BARE,
        ],
        'nh18-lead-version-extra': [
            WIN_HELP_PREFIX,
        ],
        'nh24-version-then-help': [
            WIN_HELP_PREFIX,
        ],
    },
    'pinky': {
        'pk01-help': [
            WIN_HELP_BARE,
        ],
        'pk02-version': [
            WIN_HELP_BARE,
        ],
        'pk03-help-abbrev': [
            WIN_HELP_PREFIX,
        ],
        'pk04-version-abbrev': [
            WIN_HELP_PREFIX,
        ],
        'pk05-help-then-bogus': [
            WIN_HELP_PREFIX,
        ],
        'pk07-version-then-bogus': [
            WIN_HELP_PREFIX,
        ],
        'pk08-help-with-user': [
            WIN_HELP_PREFIX,
        ],
    },
    'who': {
        'wh20-help': [
            WIN_HELP_BARE,
        ],
        'wh21-version': [
            WIN_HELP_BARE,
        ],
    },
}


def emit(name, rows):
    path = os.path.join(CASES_DIR, name + ".tsv")
    lines = [
        "# generated by gate/gen-cases.py — do not hand-edit tab columns",
        "# id<TAB>mode<TAB>setup<TAB>env<TAB>stdin<TAB>args... (@EMPTY@ = empty arg)",
    ] + TABLE_NOTES.get(name, [])
    notes = ROW_NOTES.get(name, {})
    seen_notes = set()
    for r in rows:
        cid, mode, setup, env, stdin = r[:5]
        if cid in notes:
            lines.extend(notes[cid])
            seen_notes.add(cid)
        args = r[5]
        fields = [cid, mode, setup, env, stdin] + list(args)
        lines.append("\t".join(fields))
    stale = set(notes) - seen_notes
    if stale:
        raise SystemExit(
            "ROW_NOTES[%s] names unknown case ids: %s"
            % (name, ", ".join(sorted(stale))))
    with open(path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + "\n")
    print(f"wrote {path} ({len(rows)} cases)")


TRUE_FALSE_ARGS = [
    [],
    ["extra", "args", "here"],
    ["--bogus"],
    ["--"],
    ["-"],
    ["--help", "extra"],
    ["--version"],
    [],
    ["---"],
    ["--qui"],
    ["-z"],
    ["/dev/null"],
    [],
    ["--version", "extra"],
    ["--Help"],
    [" "],
    ["--", "--"],
    ["-h"],
    ["0", "1", "-1", "--", "+x"],
    ["two words"],
]

true_rows = [
    (f"t{i:02d}-{tag}", mode, "", "", "", args)
    for i, (tag, mode, args) in enumerate(
        [
            ("plain", "strict", TRUE_FALSE_ARGS[0]),
            ("extra", "strict", TRUE_FALSE_ARGS[1]),
            ("bogus-long", "strict", TRUE_FALSE_ARGS[2]),
            ("dashdash", "strict", TRUE_FALSE_ARGS[3]),
            ("dash", "strict", TRUE_FALSE_ARGS[4]),
            # not-sole --help/--version are operands (true.c argc == 2):
            # silent, so stdout is byte-gated (promoted from win in the
            # #1488 wiring wave once truefalse.rs honored the sole rule).
            ("help-extra", "strict", TRUE_FALSE_ARGS[5]),
            # sole --version: text is product-branded ("(WinuxCmd)"), rc only.
            ("version", "win", TRUE_FALSE_ARGS[6]),
            ("stdin-ignored", "strict", TRUE_FALSE_ARGS[7]),
            ("triple-dash", "strict", TRUE_FALSE_ARGS[8]),
            ("abbrev-unknown", "strict", TRUE_FALSE_ARGS[9]),
            ("short-unknown", "strict", TRUE_FALSE_ARGS[10]),
            ("operand-looking", "strict", TRUE_FALSE_ARGS[11]),
            ("env-irrelevant", "strict", TRUE_FALSE_ARGS[12]),
            ("version-extra", "strict", TRUE_FALSE_ARGS[13]),
            ("case-sensitive", "strict", TRUE_FALSE_ARGS[14]),
            ("space-arg", "strict", TRUE_FALSE_ARGS[15]),
            ("double-dashdash", "strict", TRUE_FALSE_ARGS[16]),
            ("short-h", "strict", TRUE_FALSE_ARGS[17]),
            ("many", "strict", TRUE_FALSE_ARGS[18]),
            ("arg-with-space", "strict", TRUE_FALSE_ARGS[19]),
        ],
        start=1,
    )
]
# t13 env-irrelevant needs an env assignment
true_rows[12] = ("t13-env-irrelevant", "strict", "", "FOO=bar", "", [])

false_rows = [
    (f"f{i:02d}-{tag}", mode, "", "", "", args)
    for i, (tag, mode, args) in enumerate(
        [
            ("plain", "strict", TRUE_FALSE_ARGS[0]),
            ("extra", "strict", TRUE_FALSE_ARGS[1]),
            ("bogus-long", "strict", TRUE_FALSE_ARGS[2]),
            ("dashdash", "strict", TRUE_FALSE_ARGS[3]),
            ("dash", "strict", TRUE_FALSE_ARGS[4]),
            # These three were `note` while the pilot returned 0 for
            # `false --help/--version` and printed help for non-sole
            # positions; with the sole-argument rule they match GNU
            # (false.c keeps EXIT_FAILURE after printing), see truefalse.rs.
            ("help-extra", "strict", TRUE_FALSE_ARGS[5]),
            ("version", "win", TRUE_FALSE_ARGS[6]),
            ("stdin-ignored", "strict", TRUE_FALSE_ARGS[7]),
            ("triple-dash", "strict", TRUE_FALSE_ARGS[8]),
            ("abbrev-unknown", "strict", TRUE_FALSE_ARGS[9]),
            ("short-unknown", "strict", TRUE_FALSE_ARGS[10]),
            ("operand-looking", "strict", TRUE_FALSE_ARGS[11]),
            ("env-irrelevant", "strict", TRUE_FALSE_ARGS[12]),
            ("version-extra", "strict", TRUE_FALSE_ARGS[13]),
            ("case-sensitive", "strict", TRUE_FALSE_ARGS[14]),
            ("space-arg", "strict", TRUE_FALSE_ARGS[15]),
            ("double-dashdash", "strict", TRUE_FALSE_ARGS[16]),
            ("short-h", "strict", TRUE_FALSE_ARGS[17]),
            ("many", "strict", TRUE_FALSE_ARGS[18]),
            ("arg-with-space", "strict", TRUE_FALSE_ARGS[19]),
        ],
        start=1,
    )
]
false_rows[12] = ("f13-env-irrelevant", "strict", "", "FOO=bar", "", [])
# stdin-ignored rows carry stdin data
true_rows[7] = ("t08-stdin-ignored", "strict", "", "", "hello-data", [])
false_rows[7] = ("f08-stdin-ignored", "strict", "", "", "hello-data", [])

test_rows = [
    ("ts01-0arg", "strict", "", "", "", []),
    ("ts02-1str", "strict", "", "", "", ["x"]),
    ("ts03-1empty", "strict", "", "", "", ["@EMPTY@"]),
    ("ts04-neg-empty", "strict", "", "", "", ["!", "@EMPTY@"]),
    ("ts05-neg-z-empty", "strict", "", "", "", ["!", "-z", "@EMPTY@"]),
    ("ts06-eq", "strict", "", "", "", ["1", "-eq", "1"]),
    ("ts07-and", "strict", "", "", "", ["1", "-lt", "2", "-a", "2", "-lt", "3"]),
    ("ts08-or", "strict", "", "", "", ["1", "-eq", "1", "-o", "x", "=", "y"]),
    ("ts09-paren", "strict", "", "", "", ["(", "1", "-eq", "1", ")"]),
    ("ts10-paren-str", "strict", "", "", "", ["(", "x", ")"]),
    ("ts11-negint", "strict", "", "", "", ["-1", "-eq", "-1"]),
    ("ts12-badint", "strict", "", "", "", ["1x", "-eq", "1"]),
    ("ts13-3noop", "strict", "", "", "", ["a", "b", "c"]),
    ("ts14-neg-eq", "strict", "", "", "", ["!", "a", "=", "b"]),
    ("ts15-str0", "strict", "", "", "", ["0"]),
    ("ts16-f-file", "strict", "touch f", "", "", ["-f", "f"]),
    ("ts17-e-dot", "strict", "", "", "", ["-e", "."]),
    ("ts18-s-file", "strict", "printf xy > f2", "", "", ["-s", "f2"]),
    ("ts19-c-dev", "win", "", "", "", ["-c", "/dev/null"]),
    ("ts20-b-reg", "strict", "printf xy > f2", "", "", ["-b", "f2"]),
    ("ts21-tty0", "strict", "", "", "", ["-t", "0"]),
    ("ts22-x-dir", "strict", "mkdir d", "", "", ["-x", "d"]),
    ("ts23-nt-same", "strict", "printf xy > f2", "", "", ["f2", "-nt", "f2"]),
    ("ts24-ef-same", "strict", "printf xy > f2", "", "", ["f2", "-ef", "f2"]),
    ("ts25-and-false", "strict", "", "", "", ["1", "-eq", "1", "-a", "1", "-eq", "2"]),
    ("ts26-dneg", "strict", "", "", "", ["!", "!", "x"]),
    ("ts27-n-empty", "strict", "", "", "", ["-n", "@EMPTY@"]),
    ("ts28-eqeq", "strict", "", "", "", ["=", "="]),
    ("ts29-ne", "strict", "", "", "", ["a", "!=", "b"]),
    ("ts30-unclosed", "strict", "", "", "", ["(", "1", "-eq", "1"]),
    ("ts31-stray-rparen", "strict", "", "", "", [")"]),
    ("ts32-2plain", "strict", "", "", "", ["a", "b"]),
    ("ts33-unary-unknown", "strict", "", "", "", ["-q", "x"]),
    ("ts34-missing-rhs", "strict", "", "", "", ["1", "="]),
    ("ts35-or-prec", "strict", "", "", "", ["0", "-o", "1", "-a", "@EMPTY@"]),
    ("ts36-not-a", "strict", "", "", "", ["!", "x", "-a", "x"]),
    ("ts37-and-fail", "strict", "", "", "", ["1", "-eq", "1", "-a", "1", "-eq", "2"]),
    ("ts38-tty99", "strict", "", "", "", ["-t", "99"]),
    ("ts39-L-link", "win", "touch t9; ln -s t9 flink 2>/dev/null || true", "", "", ["-L", "flink"]),
    ("ts40-G-group", "strict", "printf xy > f2", "", "", ["-G", "f2"]),
    ("ts41-O-owner", "strict", "printf xy > f2", "", "", ["-O", "f2"]),
    ("ts42-x-file", "strict", "printf xy > f2", "", "", ["-x", "f2"]),
    # The 1.x applet prints the WinuxCmd-branded help for the sole
    # --help (dispatcher interception, asserted by the C++ unit tests);
    # GNU test prints nothing (rc 0). The wired exe inherits the product
    # contract, so the row is record-only (r=c parity holds).
    ("ts43-help-flag", "note", "", "", "", ["--help"]),
    ("ts44-lt10", "strict", "", "", "", ["2", "-lt", "10"]),
    ("ts45-gt10", "strict", "", "", "", ["2", "-gt", "10"]),
]

bracket_rows = [
    ("br01-num", "strict", "", "", "", ["1", "]"]),
    ("br02-empty", "strict", "", "", "", ["]"]),
    ("br03-eq", "strict", "", "", "", ["x", "=", "x", "]"]),
    ("br04-extra", "strict", "", "", "", ["x", "=", "x", "y", "]"]),
    ("br05-missing-close", "strict", "", "", "", ["1"]),
    ("br06-neg-false", "strict", "", "", "", ["!", "1", "-eq", "2", "]"]),
    ("br07-paren", "strict", "", "", "", ["(", "x", ")", "]"]),
    ("br08-e-dot", "strict", "", "", "", ["-e", ".", "]"]),
    ("br09-f-file", "strict", "touch f", "", "", ["-f", "f", "]"]),
    ("br10-s-file", "strict", "printf xy > f2", "", "", ["-s", "f2", "]"]),
    ("br11-badint", "strict", "", "", "", ["1x", "-eq", "1", "]"]),
    ("br12-empty-str", "strict", "", "", "", ["@EMPTY@", "]"]),
    ("br13-n", "strict", "", "", "", ["-n", "x", "]"]),
    ("br14-z-empty", "strict", "", "", "", ["-z", "@EMPTY@", "]"]),
    ("br15-str0", "strict", "", "", "", ["0", "]"]),
    ("br16-ne", "strict", "", "", "", ["a", "!=", "b", "]"]),
    ("br17-lt", "strict", "", "", "", ["2", "-lt", "10", "]"]),
    ("br18-ge", "strict", "", "", "", ["5", "-ge", "5", "]"]),
    ("br19-tty", "strict", "", "", "", ["-t", "0", "]"]),
    ("br20-e-missing", "strict", "", "", "", ["-e", "missingxyz", "]"]),
    ("br21-neg-e-missing", "strict", "", "", "", ["!", "-e", "missingxyz", "]"]),
    ("br22-3noop", "strict", "", "", "", ["a", "b", "c", "]"]),
    ("br23-missing-rhs", "strict", "", "", "", ["1", "=", "]"]),
    ("br24-stray-rparen", "strict", "", "", "", [")", "]"]),
    ("br25-L-link", "win", "touch t9; ln -s t9 flink 2>/dev/null || true", "", "", ["-L", "flink", "]"]),
    ("br26-help-flag", "strict", "", "", "", ["--help", "]"]),
]

basename_rows = [
    ("bn01-simple", "strict", "", "", "", ["a/b/c"]),
    ("bn02-no-slash", "strict", "", "", "", ["abc"]),
    ("bn03-root", "strict", "", "", "", ["/"]),
    ("bn04-double-slash", "strict", "", "", "", ["//"]),
    ("bn05-triple-slash", "strict", "", "", "", ["///"]),
    ("bn06-inner-double", "strict", "", "", "", ["a//b//"]),
    ("bn07-trailing", "strict", "", "", "", ["a/b/"]),
    ("bn08-dot", "strict", "", "", "", ["."]),
    ("bn09-dotdot", "strict", "", "", "", [".."]),
    ("bn10-dotdot-comp", "strict", "", "", "", ["a/.."]),
    ("bn11-trailing1", "strict", "", "", "", ["foo/"]),
    ("bn12-trailing2", "strict", "", "", "", ["foo//"]),
    ("bn13-suffix-dot", "strict", "", "", "", ["foo.txt", ".txt"]),
    ("bn14-suffix-plain", "strict", "", "", "", ["foo.txt", "txt"]),
    ("bn15-suffix-eq-name", "strict", "", "", "", ["ab", "ab"]),
    ("bn16-suffix-long", "strict", "", "", "", ["a.b.c", ".b.c"]),
    ("bn17-empty-operand", "strict", "", "", "", ["@EMPTY@"]),
    ("bn18-multi-a", "strict", "", "", "", ["-a", "x/y", "z/w"]),
    ("bn19-multi-s", "strict", "", "", "", ["-s", ".txt", "a.txt", "b.txt"]),
    ("bn20-extra-operand", "strict", "", "", "", ["x", "y", "z"]),
    ("bn21-missing", "strict", "", "", "", []),
    ("bn22-z-suffix", "strict", "", "", "", ["-z", "foo.txt", ".txt"]),
    ("bn23-s-single", "strict", "", "", "", ["-s", ".txt", "a/b.txt"]),
    ("bn24-dash-operand", "strict", "", "", "", ["-"]),
    ("bn25-dashdash", "strict", "", "", "", ["--", "a/b"]),
    ("bn26-empty-suffix", "strict", "", "", "", ["foo.txt", "@EMPTY@"]),
    ("bn27-multi-z", "strict", "", "", "", ["-a", "-z", "x/y", "z/w"]),
    ("bn28-deep", "strict", "", "", "", ["a/b/c/d/e"]),
    ("bn29-lead-double", "strict", "", "", "", ["//a/b"]),
    ("bn30-suffix-noext", "strict", "", "", "", ["hello", "llo"]),
]

dirname_rows = [
    ("dn01-root", "strict", "", "", "", ["/"]),
    ("dn02-double", "strict", "", "", "", ["//"]),
    ("dn03-triple", "strict", "", "", "", ["///"]),
    ("dn04-bare", "strict", "", "", "", ["a"]),
    ("dn05-simple", "strict", "", "", "", ["a/b"]),
    ("dn06-inner-double", "strict", "", "", "", ["a//b"]),
    ("dn07-trailing", "strict", "", "", "", ["a/b/"]),
    ("dn08-trailing2", "strict", "", "", "", ["a/b//"]),
    ("dn09-dot", "strict", "", "", "", ["."]),
    ("dn10-dotdot", "strict", "", "", "", [".."]),
    ("dn11-abs", "strict", "", "", "", ["/a"]),
    ("dn12-empty", "strict", "", "", "", ["@EMPTY@"]),
    ("dn13-deep", "strict", "", "", "", ["a/b/c"]),
    ("dn14-deeper", "strict", "", "", "", ["x/y/z"]),
    ("dn15-multi", "strict", "", "", "", ["a/b", "c"]),
    ("dn16-z", "strict", "", "", "", ["-z", "a/b", "c/d"]),
    ("dn17-missing", "strict", "", "", "", []),
    ("dn18-dashdash", "strict", "", "", "", ["--", "a/b"]),
    ("dn19-trailing1", "strict", "", "", "", ["a//"]),
    ("dn20-lead-double", "strict", "", "", "", ["//a/b"]),
    ("dn21-comp-dotdot", "strict", "", "", "", ["a/b/../c"]),
    ("dn22-many", "strict", "", "", "", ["p/q/r", "s/t"]),
]

    # --help/--version rows are strict: the rust2 driver prints the probed
    # WSL-oracle help/version bytes byte-for-byte (#1488 help-surface wave;
    # see crates/winux-cmds/src/gnuhelp.rs), so the rows gate the text
    # against GNU instead of only comparing rc with the branded C++ text.
printenv_rows = [
    ("pe01-found", "strict", "", "GFoo=bar", "", ["GFoo"]),
    ("pe02-found-plus-missing", "strict", "", "GFoo=bar", "", ["GFoo", "NOPE"]),
    ("pe03-missing-only", "strict", "", "GFoo=bar", "", ["NOPE"]),
    ("pe04-missing-first", "strict", "", "GFoo=bar", "", ["NOPE", "GFoo"]),
    ("pe05-empty-value", "strict", "", "GEmpty=", "", ["GEmpty"]),
    ("pe06-two-found", "strict", "", "GFoo=bar,GEmpty=", "", ["GFoo", "GEmpty"]),
    ("pe07-unknown-option", "strict", "", "", "", ["--bogus"]),
    ("pe08-empty-name", "strict", "", "GFoo=bar", "", ["@EMPTY@"]),
    ("pe09-dup-names", "strict", "", "GFoo=bar", "", ["GFoo", "GFoo"]),
    ("pe10-lowercase", "strict", "", "GFoo=bar", "", ["gfoo"]),
    ("pe11-spaces-value", "strict", "", "GSp=a b c", "", ["GSp"]),
    ("pe12-eq-in-value", "strict", "", "GEq=a=b", "", ["GEq"]),
    ("pe13-dashdash", "strict", "", "GFoo=bar", "", ["--", "GFoo"]),
    ("pe14-full-dump", "win", "", "GFoo=bar,AAA=1", "", []),
    ("pe15-full-dump-gnu-exit", "exit", "", "GFoo=bar", "", []),
    ("pe16-path-exists", "exit", "", "", "", ["PATH"]),
    ("pe17-order", "strict", "", "A=1,B=2,C=3", "", ["C", "A"]),
    ("pe18-found-missing-mix", "strict", "", "A=1,B=2", "", ["A", "NOPE", "B"]),
    ("pe19-help-flag", "win", "", "", "", ["--help"]),
    ("pe20-dash-alone", "exit", "", "GFoo=bar", "", ["-"]),
    # printenv is a WIRED command: the product exe shows the branded
    # dispatcher text for the sole flag (true/false "version" precedent),
    # so these rows stay rc-parity (win), not byte-strict.
    ("pe21-version", "win", "", "", "", ["--version"]),
]

pwd_rows = [
    ("pw01-plain", "win", "", "", "", []),
    ("pw02-physical", "win", "", "", "", ["-P"]),
    ("pw03-logical", "win", "", "", "", ["-L"]),
    ("pw04-l-with-pwd", "win", "", "PWD=/mnt/d/repo/wc-20rust/rust2", "", ["-L"]),
    ("pw05-l-bad-pwd", "win", "", "PWD=/definitely/not/here", "", ["-L"]),
    ("pw06-posixly-physical", "win", "", "POSIXLY_CORRECT=1", "", ["-P"]),
    ("pw07-posixly-default", "win", "", "POSIXLY_CORRECT=1", "", []),
    ("pw08-extra-arg", "exit", "", "", "", ["extra_arg"]),
    ("pw09-bad-option", "exit", "", "", "", ["--bogus"]),
    ("pw10-both-last-p", "win", "", "", "", ["-L", "-P"]),
    ("pw11-both-last-l", "win", "", "", "", ["-P", "-L"]),
    ("pw12-posixly-no-pwd", "win", "", "POSIXLY_CORRECT=1,PWD=", "", ["-L"]),
]

mkdir_rows = [
    ("mk01-simple", "strict", "", "", "", ["nd1"]),
    ("mk02-exists", "strict", "mkdir nd1", "", "", ["nd1"]),
    ("mk03-parents", "strict", "", "", "", ["-p", "a/b/c"]),
    ("mk04-parents-existing", "strict", "mkdir -p a", "", "", ["-p", "a"]),
    ("mk05-missing-parent", "strict", "", "", "", ["x/y"]),
    ("mk06-parents-file-comp", "strict", "touch f1", "", "", ["-p", "f1/z"]),
    ("mk07-verbose", "strict", "", "", "", ["-v", "v1"]),
    ("mk08-verbose-parents", "strict", "", "", "", ["-v", "-p", "p/q/r"]),
    ("mk09-empty-name", "strict", "", "", "", ["@EMPTY@"]),
    ("mk10-mode-octal", "strict", "", "", "", ["-m", "755", "moded"]),
    ("mk11-mode-invalid", "strict", "", "", "", ["-m", "badmode", "mm"]),
    ("mk12-multi", "strict", "", "", "", ["n3", "n4"]),
    ("mk13-trailing-slash", "strict", "", "", "", ["nd5/"]),
    ("mk14-dashdash", "strict", "", "", "", ["--", "nd6"]),
    ("mk15-dot-parents", "strict", "", "", "", ["-p", "."]),
    ("mk16-dotdot-parents", "strict", "", "", "", ["-p", ".."]),
    ("mk17-file-exists", "strict", "touch f2", "", "", ["f2"]),
    ("mk18-parents-file-final", "strict", "touch f3", "", "", ["-p", "f3"]),
    ("mk19-verbose-multi", "strict", "", "", "", ["-v", "va", "vb"]),
    ("mk20-parents-deep", "strict", "", "", "", ["-p", "x1/x2/x3/x4"]),
    ("mk21-missing-operand", "strict", "", "", "", []),
    ("mk22-mode-symbolic", "strict", "", "", "", ["-m", "u+rwx", "ms1"]),
]

rmdir_rows = [
    ("rd01-simple", "strict", "mkdir d", "", "", ["d"]),
    ("rd02-missing", "strict", "mkdir d; rmdir d", "", "", ["d"]),
    ("rd03-nonempty", "strict", "mkdir d1; touch d1/x", "", "", ["d1"]),
    ("rd04-ignore-nonempty", "strict", "mkdir d1; touch d1/x", "", "", ["--ignore-fail-on-non-empty", "d1"]),
    ("rd05-parents", "strict", "mkdir -p a/b/c", "", "", ["-p", "a/b/c"]),
    ("rd06-parents-ancestor-fail", "strict", "mkdir -p x/y; touch x/keep", "", "", ["-p", "x/y"]),
    ("rd07-parents-missing", "strict", "", "", "", ["-p", "nonexist/deeper"]),
    ("rd08-verbose", "strict", "mkdir moded", "", "", ["-v", "moded"]),
    ("rd09-empty-name", "strict", "", "", "", ["@EMPTY@"]),
    ("rd10-mixed", "strict", "mkdir n1; mkdir n2", "", "", ["n1", "missingdir", "n2"]),
    ("rd11-not-dir", "strict", "touch f1", "", "", ["f1"]),
    ("rd12-parents-trailing", "strict", "mkdir -p a2/b2", "", "", ["-p", "a2/b2/"]),
    ("rd13-long-form", "strict", "mkdir d3", "", "", ["--parents", "d3"]),
    ("rd14-dashdash", "strict", "mkdir d4", "", "", ["--", "d4"]),
    ("rd15-verbose-multi", "strict", "mkdir v1; mkdir v2", "", "", ["-v", "v1", "v2"]),
    ("rd16-ignore-with-missing", "strict", "", "", "", ["--ignore-fail-on-non-empty", "neverexisted"]),
    ("rd17-parents-ignore-nonempty", "strict", "mkdir -p w/w2; touch w/keep", "", "", ["-p", "--ignore-fail-on-non-empty", "w/w2"]),
    ("rd18-deep-chain", "strict", "mkdir -p a/b/c/d", "", "", ["-p", "a/b/c/d"]),
    ("rd19-missing-operand", "strict", "", "", "", []),
    ("rd20-verbose-missing", "strict", "", "", "", ["-v", "ghost"]),
    ("rd21-parents-single", "strict", "mkdir s1", "", "", ["-p", "s1"]),
    ("rd22-ignore-long", "strict", "mkdir d5; touch d5/x", "", "", ["--ignore-fail-on-non-empty", "d5"]),
]

rm_rows = [
    ("rm01-simple", "strict", "touch f", "", "", ["f"]),
    ("rm02-multi", "strict", "touch f1; touch f2", "", "", ["f1", "f2"]),
    ("rm03-f-missing", "strict", "", "", "", ["-f", "missing"]),
    ("rm04-missing", "strict", "", "", "", ["missing"]),
    # -f also silences a missing operand AFTER a real removal (rc stays 0),
    # while the same operand pair without -f (rm04/rm35 style) keeps rc 1.
    # -v makes the successful part visible.
    ("rm05-f-then-missing", "strict", "touch f", "", "", ["-vf", "f", "missing"]),
    # stdin answers the prompt. -v makes the removal itself visible on
    # stdout, so the declined pair really gates survival: a port that ignored
    # stdin would print "removed 'f'" here and fail, and the accepted twin
    # below proves that -v does print on a real removal.
    ("rm06-i-declined", "strict", "touch f", "", "n", ["-iv", "f"]),
    ("rm07-i-accepted", "strict", "touch f", "", "y", ["-iv", "f"]),
    ("rm08-i-accept-then-decline", "strict", "touch a; touch b", "", "yn",
     ["-iv", "a", "b"]),
    ("rm09-r-tree", "strict", "mkdir -p d/sub; touch d/sub/x", "", "", ["-r", "d"]),
    ("rm10-R-tree", "strict", "mkdir -p d/sub; touch d/sub/x", "", "", ["-R", "d"]),
    ("rm11-rv-tree", "strict", "mkdir -p d/sub; touch d/sub/x", "", "",
     ["-rv", "d"]),
    # -i on a recursive walk prompts for the descend and for every entry.
    # 'n' at the first descend keeps the whole tree. -v makes the outcome
    # observable: a port that ignored stdin would print the removed entries.
    ("rm12-ri-descend-declined", "strict", "mkdir -p d/sub; touch d/sub/x", "",
     "n", ["-rvi", "d"]),
    ("rm13-d-empty", "strict", "mkdir e", "", "", ["-d", "e"]),
    ("rm14-d-nonempty", "strict", "mkdir d; touch d/x", "", "", ["-d", "d"]),
    ("rm15-isadir", "strict", "mkdir d", "", "", ["d"]),
    ("rm16-isadir-slash", "strict", "mkdir d", "", "", ["d/"]),
    ("rm17-dashdash", "strict", "touch f", "", "", ["--", "f"]),
    ("rm18-dashdash-hyphen", "strict", "touch -- -foo", "", "", ["--", "-foo"]),
    # without --, a dash-named operand is parsed as options: GNU echoes
    # "invalid option -- 'o'" plus the `rm ./-foo` hint (stderr-check row).
    ("rm19-hyphen-option", "strict", "touch -- -foo", "", "", ["-foo"]),
    ("rm20-lone-hyphen", "strict", "", "", "", ["-"]),
    ("rm21-verbose", "strict", "touch f", "", "", ["-v", "f"]),
    ("rm22-verbose-multi", "strict", "touch f1; touch f2", "", "", ["-v", "f1", "f2"]),
    ("rm23-verbose-dir", "strict", "mkdir e", "", "", ["-dv", "e"]),
    ("rm24-no-operand", "strict", "", "", "", []),
    ("rm25-f-no-operand", "strict", "", "", "", ["-f"]),
    ("rm26-empty-operand", "strict", "", "", "", ["@EMPTY@"]),
    ("rm27-f-empty-operand", "strict", "", "", "", ["-f", "@EMPTY@"]),
    ("rm28-bogus-option", "strict", "", "", "", ["--bogus"]),
    ("rm29-r-plain-file", "strict", "touch f", "", "", ["-r", "f"]),
    ("rm30-rf-tree", "strict", "mkdir -p d/s; touch d/s/x", "", "", ["-rf", "d"]),
    ("rm31-rv-empty-dir", "strict", "mkdir e", "", "", ["-rv", "e"]),
    ("rm32-d-slash", "strict", "mkdir e", "", "", ["-d", "e/"]),
    ("rm33-missing-parent", "strict", "", "", "", ["nodir/f"]),
    ("rm34-dot-r", "strict", "", "", "", ["-r", "."]),
    ("rm35-v-missing", "strict", "", "", "", ["-v", "ghost"]),
    ("rm36-one-file-system", "strict", "mkdir -p d/s; touch d/s/x", "", "",
     ["-rv", "--one-file-system", "d"]),
    ("rm37-I-four-declined", "strict", "touch a; touch b; touch c; touch d", "",
     "n", ["-vI", "a", "b", "c", "d"]),
    ("rm38-I-four-accepted", "strict", "touch a; touch b; touch c; touch d", "",
     "y", ["-vI", "a", "b", "c", "d"]),
    # --interactive=WHEN overrides the short flags (last wins on the command
    # line, argument form included).
    ("rm39-interactive-never", "strict", "touch f", "", "",
     ["--interactive=never", "-v", "f"]),
    ("rm40-interactive-always", "strict", "touch f", "", "n",
     ["--interactive=always", "-v", "f"]),
    # -i cannot make rm remove a directory; it is still EISDIR without -r.
    ("rm41-i-nonrec-dir", "strict", "mkdir d", "", "y", ["-i", "d"]),
    ("rm42-space-name", "strict", "touch 'a b'", "", "", ["a b"]),
    ("rm43-I-two-silent", "strict", "touch a; touch b", "", "", ["-I", "a", "b"]),
    ("rm44-dotdot-r", "strict", "mkdir sub", "", "", ["-r", ".."]),
    # last-wins prompt state machine: -f after -i silences the missing operand
    # (rc 0), -i after -f does not (rc 1 + diagnostic). Both are rc-observable.
    ("rm45-i-then-f-missing", "strict", "", "", "", ["-i", "-f", "missing"]),
    ("rm46-f-then-i-missing", "strict", "", "", "", ["-f", "-i", "missing"]),
    # The rust2 help/version surface is the probed GNU 9.4 text (gnuhelp),
    # so both are strict like head/ls/sed. This row caught a real product
    # bug: the constant was a `"..\`-continued literal, which strips the
    # leading indent of every continued line (details in rm.rs).
    ("rm47-help", "strict", "", "", "", ["--help"]),
    ("rm48-version", "strict", "", "", "", ["--version"]),
    ("rm49-help-before-bogus", "strict", "", "", "", ["--help", "--bogus"]),
    ("rm50-interactive-bogus", "strict", "touch f", "", "",
     ["--interactive=bogus", "f"]),
]

readlink_rows = [
    ("rl01-no-operand", "strict", "", "", "", []),
    ("rl02-regular-file", "strict", "printf x > f", "", "", ["f"]),
    ("rl03-f-exists", "exit", "printf x > f", "", "", ["-f", "f"]),
    ("rl04-f-sub", "exit", "mkdir sub; printf x > sub/f", "", "", ["-f", "sub/f"]),
    ("rl05-f-missing-last", "exit", "", "", "", ["-f", "missing_last"]),
    ("rl06-f-missing-parent", "strict", "", "", "", ["-f", "nodir/last"]),
    ("rl07-m-missing-all", "exit", "", "", "", ["-m", "nodir/last/deeper"]),
    ("rl08-e-exists", "exit", "printf x > f", "", "", ["-e", "f"]),
    ("rl09-e-missing-last", "strict", "", "", "", ["-e", "missing_last"]),
    ("rl10-e-missing-parent", "strict", "", "", "", ["-e", "nodir/last"]),
    ("rl11-f-dotdot", "exit", "mkdir sub; printf x > sub/f", "", "", ["-f", "sub/../f"]),
    ("rl12-e-multi", "exit", "mkdir sub", "", "", ["-e", "sub", "f"]),
    ("rl13-f-multi-one-bad", "exit", "printf x > f", "", "", ["-f", "f", "nodir/last"]),
    ("rl14-v-f-missing-parent", "strict", "", "", "", ["-v", "-f", "nodir/last"]),
    ("rl15-v-default-regular", "strict", "printf x > f", "", "", ["-v", "f"]),
    ("rl16-n-m", "exit", "", "", "", ["-n", "-m", "a/b/c"]),
    ("rl17-z-f", "exit", "", "", "", ["-z", "-f", "missing_last"]),
    ("rl18-empty-operand", "exit", "", "", "", ["@EMPTY@"]),
    ("rl19-two-canonicalize", "exit", "printf x > f", "", "", ["-f", "-e", "f"]),
    ("rl20-m-never-fails", "exit", "", "", "", ["-m", "a/b/c/d/e"]),
    ("rl21-operand-dir", "exit", "mkdir sub", "", "", ["sub"]),
    ("rl22-f-dot", "exit", "", "", "", ["-f", "."]),
    ("rl23-e-dot", "exit", "", "", "", ["-e", "."]),
    ("rl24-f-flag-only", "strict", "", "", "", ["-f"]),
]

realpath_rows = [
    ("rp01-exists", "exit", "printf x > f", "", "", ["f"]),
    ("rp02-missing-last", "exit", "", "", "", ["missing_last"]),
    ("rp03-missing-parent", "strict", "", "", "", ["nodir/last"]),
    ("rp04-m-all-missing", "exit", "", "", "", ["-m", "nodir/last/deeper"]),
    ("rp05-e-exists", "exit", "printf x > f", "", "", ["-e", "f"]),
    ("rp06-e-missing-last", "strict", "", "", "", ["-e", "missing_last"]),
    ("rp07-q-missing-parent", "strict", "", "", "", ["-q", "nodir/last"]),
    ("rp08-q-exists", "exit", "printf x > f", "", "", ["-q", "f"]),
    ("rp09-s-strip", "exit", "mkdir sub", "", "", ["-s", "sub/../sub"]),
    ("rp10-relative-to", "exit", "mkdir a/b; printf x > a/b/f", "", "", ["--relative-to=a", "a/b/f"]),
    ("rp11-relative-to-inner", "exit", "mkdir a/b; printf x > a/b/f", "", "", ["--relative-to=a", "b/f"]),
    ("rp12-z", "exit", "printf x > f", "", "", ["-z", "f"]),
    ("rp13-empty-operand", "strict", "", "", "", ["@EMPTY@"]),
    ("rp14-no-operand", "strict", "", "", "", []),
    ("rp15-e-missing-parent", "strict", "", "", "", ["-e", "nodir/last"]),
    ("rp16-symlink", "win", "touch t9; ln -s t9 flink 2>/dev/null || true", "", "", ["flink"]),
    ("rp17-dot", "exit", "", "", "", ["."]),
    ("rp18-dotdot-strip", "exit", "mkdir sub", "", "", ["sub/.."]),
    ("rp19-e-dot", "exit", "", "", "", ["-e", "."]),
    ("rp20-m-deep", "exit", "", "", "", ["-m", "a/b/c/d/e/f"]),
    ("rp21-multi-exists", "exit", "printf a > f1; printf b > f2", "", "", ["f1", "f2"]),
    ("rp22-relative-to-unrelated", "exit", "mkdir a; printf x > f2", "", "", ["--relative-to=a", "f2"]),
]

chmod_rows = [
    ("cm01-octal", "strict", "touch f", "", "", ["644", "f"]),
    ("cm02-octal-exec", "strict", "touch f", "", "", ["700", "f"]),
    ("cm03-symbolic-u", "strict", "touch f", "", "", ["u+x", "f"]),
    ("cm04-symbolic-go", "strict", "touch f", "", "", ["go-w", "f"]),
    ("cm05-symbolic-a", "strict", "touch f", "", "", ["a=r", "f"]),
    ("cm06-bad-mode", "strict", "touch f", "", "", ["badmode", "f"]),
    ("cm07-missing-file", "strict", "", "", "", ["644", "missingfile"]),
    ("cm08-missing-then-good", "strict", "touch f", "", "", ["644", "missingfile", "f"]),
    ("cm09-bad-octal-digit", "strict", "touch f", "", "", ["8oo", "f"]),
    ("cm10-symbolic-addx", "strict", "touch f", "", "", ["+x", "f"]),
    ("cm11-recursive", "strict", "mkdir sub; touch sub/x", "", "", ["-R", "755", "sub"]),
    ("cm12-missing-operand", "strict", "touch f", "", "", ["644"]),
    ("cm13-zero-mode", "strict", "touch f", "", "", ["0000", "f"]),
    ("cm14-reference", "strict", "touch f; touch f2", "", "", ["--reference=f2", "f"]),
    ("cm15-verbose", "exit", "touch f", "", "", ["-v", "644", "f"]),
    ("cm16-multi-clause", "strict", "touch f", "", "", ["u+rwx,go+rx", "f"]),
    ("cm17-copy-form", "strict", "touch f", "", "", ["u=g", "f"]),
    ("cm18-cap-x-file", "strict", "touch f", "", "", ["u+X", "f"]),
    ("cm19-invalid-symbolic", "strict", "touch f", "", "", ["zz", "f"]),
    ("cm20-single-operand", "strict", "", "", "", ["f"]),
    ("cm21-comma-apply", "strict", "touch f", "", "", ["a=r,u+w", "f"]),
    ("cm22-octal-4digit", "strict", "touch f", "", "", ["0755", "f"]),
    # cm23-cm45 transcribed from the wave1-deepening chmod.tsv (the generator
    # and the committed table had drifted; this restores generator-backedness).
    ("cm23-multi-op-one-clause", "strict", "touch f", "", "", ["u+r-w", "f"]),
    ("cm24-cap-x-dir", "strict", "mkdir d", "", "", ["+X", "d"]),
    ("cm25-g-t-silent-noop", "strict", "touch f", "", "", ["g+t", "f"]),
    ("cm26-u-s-setuid", "strict", "touch f", "", "", ["u+s", "f"]),
    ("cm27-a-eq-st", "strict", "touch f", "", "", ["a=st", "f"]),
    ("cm28-octal-suid", "strict", "touch f", "", "", ["4755", "f"]),
    ("cm29-octal-sgid-sticky", "strict", "touch f", "", "", ["7755", "f"]),
    ("cm30-5digit-invalid", "strict", "touch f", "", "", ["077777", "f"]),
    ("cm31-leading-zeros-ok", "strict", "touch f", "", "", ["00000644", "f"]),
    ("cm32-empty-perms-noop", "strict", "touch f", "", "", ["u+", "f"]),
    ("cm33-bare-equals", "strict", "touch f", "", "", ["=", "f"]),
    ("cm34-u-equals", "strict", "touch f", "", "", ["u=", "f"]),
    ("cm35-trailing-comma", "strict", "touch f", "", "", ["u+r,", "f"]),
    ("cm36-preserve-root-flag", "strict", "mkdir d", "", "",
     ["-R", "--preserve-root", "755", "d"]),
    ("cm37-no-preserve-root", "strict", "mkdir d", "", "",
     ["-R", "--no-preserve-root", "700", "d"]),
    ("cm38-quiet-missing", "exit", "", "", "", ["-f", "644", "missingfile"]),
    ("cm39-changes-only", "exit", "touch f", "", "", ["-c", "755", "f"]),
    ("cm40-recursive-verbose-order", "exit", "mkdir sub; touch sub/aa", "", "",
     ["-vR", "700", "sub"]),
    ("cm41-reference-missing", "strict", "touch f", "", "",
     ["--reference=nonexist", "f"]),
    ("cm42-ref-mode-is-file-operand", "strict", "touch f; touch rf", "", "",
     ["644", "--reference=rf", "f"]),
    ("cm43-dash-operand", "strict", "touch f", "", "", ["644", "-"]),
    ("cm44-o-equals", "strict", "touch f", "", "", ["o=", "f"]),
    ("cm45-g-copy-o", "strict", "touch f", "", "", ["g=o", "f"]),
    # A1 preserve-root closure / dash-mode surfaces (probed WSL coreutils 9.4,
    # 2026-11-14; rows only where GNU's own umask does not enter the
    # comparison — the dash-mode "new permissions are ..." warning is a
    # separate gate gap, see DOCS/2.0-a1-wiring-plan.md).
    ("cm46-dash-R755-invalid", "strict", "touch f", "", "", ["-R755", "f"]),
    ("cm47-dash-invalid-short", "strict", "touch f", "", "", ["-Q", "f"]),
    ("cm48-dash-mode-demotes-operand", "strict", "touch f", "", "",
     ["644", "-w", "f"]),
    ("cm49-preserve-last-wins", "strict", "mkdir d", "", "",
     ["-R", "--preserve-root", "--no-preserve-root", "755", "d"]),
    ("cm50-preserve-reverse-last", "strict", "mkdir d", "", "",
     ["-R", "--no-preserve-root", "--preserve-root", "755", "d"]),
    ("cm51-preserve-nonrecursive", "strict", "mkdir d", "", "",
     ["--preserve-root", "755", "d"]),
    ("cm52-empty-long-ambiguous", "strict", "touch f", "", "", ["--=v", "f"]),
    ("cm53-f-invalid-mode", "strict", "touch f", "", "", ["-f", "999", "f"]),
    ("cm54-dash-X-noop", "strict", "touch f", "", "", ["-X", "f"]),
    ("cm55-recursive-symlink-entry", "exit", "mkdir d; touch d/x; ln -s x d/s",
     "", "", ["-Rv", "600", "d"]),
    # #2007: a dangling command-line symlink fails with its own
    # diagnostic (rc is the gated surface; the wording is unit-pinned
    # in chmod.rs dangling_symlink_operand_is_its_own_diagnostic).
    ("cm56-dangling-operand", "exit", "ln -s gone dangling",
     "", "", ["755", "dangling"]),
    ("cm57-dangling-verbose", "exit", "ln -s gone dangling",
     "", "", ["-v", "755", "dangling"]),
    ("cm58-recursive-zero", "exit", "mkdir -p d/s", "", "", ["-R", "000", "d"]),
    ("cm59-mode-triple-clause", "strict", "touch f", "", "",
     ["u=r,g=w,o=x", "f"]),
    ("cm60-dash-X-dir", "strict", "mkdir d", "", "", ["-X", "d"]),
    ("cm61-recursive-multi-clause", "exit", "mkdir -p d/s", "", "",
     ["-R", "u=rwx,go=rx", "d"]),
    ("cm62-symbolic-restrictive", "exit", "touch f", "", "", ["a-rwx", "f"]),
    # chmod symbolic copy grammar: `u+ug` copies mode bits (not the u/g
    # letters), `u+g` with no op character is "copy of g" while `+g` alone
    # is an add-op. cm66 rejects the mode before it ever stats the operand.
    ("cm63-copy-mixed-copy", "strict", "touch f", "", "", ["u+ug", "f"]),
    ("cm64-copy-mixed-rwx", "strict", "touch f", "", "", ["g+ur", "f"]),
    ("cm65-copy-alone", "strict", "touch f", "", "", ["u+g", "f"]),
    ("cm66-invalid-before-file", "strict", "", "", "", ["u+gr", "missingfile"]),
]

chown_rows = [
    ("cw01-numeric", "strict", "touch f", "", "", ["1234:5678", "f"]),
    ("cw02-numeric-plain", "strict", "touch f", "", "", ["0", "f"]),
    ("cw03-numeric-group", "strict", "touch f", "", "", [":0", "f"]),
    ("cw04-empty-spec", "strict", "touch f", "", "", ["@EMPTY@", "f"]),
    ("cw05-named-root", "win", "touch f", "", "", ["root", "f"]),
    ("cw06-named-colon", "win", "touch f", "", "", ["root:root", "f"]),
    ("cw07-missing-file", "strict", "", "", "", ["root", "missingfile"]),
    ("cw08-missing-operand", "strict", "touch f", "", "", ["root"]),
    ("cw09-invalid-group", "strict", "touch f", "", "", [":nosuchgroup", "f"]),
    ("cw10-named-unknown", "win", "touch f", "", "", ["nosuchuser", "f"]),
    ("cw11-named-colon-unknown", "win", "touch f", "", "", ["nosuchuser:grp", "f"]),
    ("cw12-numeric-two-files", "strict", "touch f; touch g", "", "", ["0", "f", "g"]),
    ("cw13-numeric-trailing-colon", "strict", "touch f", "", "", ["1234:", "f"]),
    ("cw14-recursive", "strict", "mkdir d; touch d/x", "", "", ["-R", "0", "d"]),
    ("cw15-empty-missing", "strict", "", "", "", ["@EMPTY@", "missingfile"]),
    ("cw16-high-ids", "strict", "touch f", "", "", ["99999:99999", "f"]),
    # cw17-cw36 + cw25b transcribed from the wave1-deepening chown.tsv (the
    # generator and the committed table had drifted; this restores
    # generator-backedness). Order matches the committed file byte-for-byte.
    ("cw17-bare-colon", "strict", "touch f", "", "", [":", "f"]),
    ("cw18-zero-trailing-colon", "win", "touch f", "", "", ["0:", "f"]),
    ("cw19-two-colons", "strict", "touch f", "", "", ["a:b:c", "f"]),
    ("cw20-alnum-invalid", "strict", "touch f", "", "", ["1234x", "f"]),
    ("cw21-recursive-verbose", "exit", "mkdir d; touch d/x", "", "",
     ["-vR", "1234", "d"]),
    ("cw22-from-self-match", "strict", "touch f", "", "", ["--from=0", "0", "f"]),
    ("cw23-from-other-nomatch", "strict", "touch f", "", "", ["--from=1", "0", "f"]),
    ("cw24-from-invalid-user", "strict", "touch f", "", "",
     ["--from=nosuchu", "0", "f"]),
    ("cw25-reference-os-denied", "note", "touch f; touch g", "", "",
     ["--reference=f", "g"]),
    ("cw26-reference-missing", "strict", "touch f", "", "",
     ["--reference=nonexist", "f"]),
    ("cw27-ref-spec-is-file-operand", "strict", "touch f; touch rf", "", "",
     ["root", "--reference=rf", "f"]),
    ("cw28-named-numeric-mix", "strict", "touch f", "", "", ["nosuchu:0", "f"]),
    ("cw29-h-symlink", "note", "touch f; ln -s f s", "", "", ["-h", "0", "s"]),
    ("cw30-quiet-missing", "exit", "", "", "", ["-f", "0", "missingfile"]),
    ("cw31-P-flag", "exit", "touch f", "", "", ["-P", "0", "f"]),
    ("cw32-H-flag", "exit", "touch f", "", "", ["-H", "0", "f"]),
    ("cw33-L-flag", "exit", "touch f", "", "", ["-L", "0", "f"]),
    ("cw34-v-group-numeric", "note", "touch f", "", "", ["-v", ":5678", "f"]),
    ("cw35-v-numeric", "note", "touch f", "", "", ["-v", "1234", "f"]),
    ("cw36-dereference-long", "exit", "touch f", "", "", ["--dereference", "0", "f"]),
    ("cw25b-from-reference-noapply", "strict", "touch f; touch g", "", "",
     ["--from=1", "--reference=f", "g"]),
    # A1 preserve-root closure surfaces (probed WSL coreutils 9.4, 2026-11-14):
    # BSD dot-spec alias, dereference machine, preserve-root parse/order,
    # reference-vs-positional grammar. Windows ownership changes are no-ops,
    # so rc-0 mutators stay exit where GNU stdout is root-only.
    ("cw37-dot-spec-warning", "strict", "touch f", "", "", ["0.0", "f"]),
    ("cw38-dot-two-invalid", "strict", "touch f", "", "", ["1.1.2", "f"]),
    ("cw39-deref-combo", "strict", "touch f", "", "",
     ["-R", "--dereference", "0", "f"]),
    ("cw40-deref-with-H", "exit", "touch f", "", "",
     ["-R", "--dereference", "-H", "0", "f"]),
    ("cw41-preserve-flag", "exit", "mkdir d", "", "",
     ["-R", "--preserve-root", "0", "d"]),
    ("cw42-preserve-last-wins", "exit", "mkdir d", "", "",
     ["-R", "--preserve-root", "--no-preserve-root", "0", "d"]),
    ("cw43-h-with-R", "exit", "mkdir d; touch d/x", "", "", ["-hR", "0", "d"]),
    ("cw44-from-dot-spec", "strict", "touch f", "", "",
     ["--from=0.0", "0", "f"]),
    ("cw47-ref-makes-spec-operand", "strict", "touch f; touch rf", "", "",
     ["--reference=rf", "0", "f"]),
    ("cw48-dot-named-spec", "win", "touch f", "", "", ["root.root", "f"]),
    # BSD dot-spec alias with a trailing separator and no group part
    ("cw49-dot-trailing-numeric", "strict", "touch f", "", "", ["1001.", "f"]),
    ("cw50-from-nomatch-verbose", "exit", "touch f", "", "",
     ["--from=1", "-v", "0", "f"]),
    ("cw51-group-only-verbose", "note", "touch f", "", "", ["-v", ":5678", "f"]),
]

# ---------------------------------------------------------------------------
# df rows transcribed from the wave1-deepening df.tsv (the generator and
# the committed table had drifted; this restores generator-backedness).
# Value model: GNU prints device names over mounts; Windows prints drive
# letters / UNC roots and has no inode counts — no-operand listings stay
# `win`. Operand rows are strict: GNU df stats each operand as given
# (df.c), so drive-letter forms take the quotef'd missing-path branch
# (rc 1, empty stdout) — see df.rs `is_drive_letter_form`.
# NOTE rows (df24/df33) are documented in gate/note-registry.tsv.
df_rows = [
    ('df01-missing-path', 'strict', '', '', '', ['/definitely-missing-xyz']),
    ('df02-two-missing', 'strict', '', '', '', ['/definitely-missing-xyz', '/also-missing-abc']),
    ('df03-bad-option', 'strict', '', '', '', ['--bogus']),
    ('df04-listing', 'win', '', '', '', []),
    ('df05-human', 'win', '', '', '', ['-h']),
    ('df06-posix', 'win', '', '', '', ['-P']),
    ('df07-c-drive', 'win', '', '', '', ['C:\\']),
    ('df08-dot', 'exit', '', '', '', ['.']),
    ('df09-h-drive', 'win', '', '', '', ['-h', 'C:\\']),
    ('df10-si', 'win', '', '', '', ['-H']),
    ('df11-all-flag', 'win', '', '', '', ['-a']),
    ('df12-output-all-columns', 'win', '', '', '', ['--output']),
    ('df13-drive-path', 'win', '', '', '', ['C:\\Windows']),
    ('df14-relative-deep', 'exit', 'mkdir -p sub/deep', '', '', ['sub/deep']),
    ('df15-block-size-k', 'win', '', '', '', ['-k', 'C:\\']),
    ('df16-output-unknown-field', 'strict', '', '', '', ['--output=bogus']),
    ('df17-output-dup-field', 'strict', '', '', '', ['--output=source,source']),
    ('df18-output-empty-list', 'strict', '', '', '', ['--output=']),
    ('df19-i-with-output', 'strict', '', '', '', ['-i', '--output=source']),
    ('df20-P-with-output', 'strict', '', '', '', ['-P', '--output=source']),
    ('df21-total', 'exit', '', '', '', ['--total', '.']),
    ('df22-t-no-match', 'strict', '', '', '', ['-t', 'bogusfs', '.']),
    ('df23-t-gnu-fstype', 'win', '', '', '', ['-t', 'ext4', '.']),
    # df24 promoted note -> exit (NOTE-QC round 2, 2026-11-12): rc parity
    # 0==0 stable across 3 probes (`df -x ntfs .`), stdout is the
    # platform-inherent listing (GNU's ext4 mount table vs the Windows
    # volume listing) — exactly the exit-mode contract, so the row gates on
    # exit status again and no registry entry is needed.
    ('df24-x-case-sensitive', 'exit', '', '', '', ['-x', 'ntfs', '.']),
    ('df25-B-invalid-suffix', 'strict', '', '', '', ['-B', 'c', '.']),
    ('df26-file-operand', 'exit', 'touch f', '', '', ['f']),
    ('df27-two-same-fs-dedup', 'exit', 'touch f', '', '', ['f', '.']),
    ('df28-output-fields', 'exit', '', '', '', ['--output=source,fstype', '.']),
    ('df29-target-and-file', 'exit', '', '', '', ['--output=target,file', '.']),
    ('df30-B-2048', 'win', '', '', '', ['-B', '2048', '.']),
    ('df31-i-view', 'win', '', '', '', ['-i', '.']),
    ('df32-mixed-missing', 'exit', '', '', '', ['/nope-xyz', '.']),
    ('df33-symlink-operand', 'note', 'ln -s . l', '', '', ['l']),
    ('df34-kP-combined', 'exit', '', '', '', ['-kP', '.']),
    ('df35-output-total', 'exit', '', '', '', ['--output=size,used,avail,pcent', '--total', '.']),
    ("df36-output-source-drive", "win", "", "", "", ["--output=source", 'C:\\']),
    # ---- wave: option-depth + #1657 byte-shape rows (probed on WSL
    # GNU coreutils 9.4, 2026-11; df-9.4.c + probes 6-9) ----
    # #1657 byte shape: --output=file is the ONLY df output byte-stable
    # across platforms — the file column echoes the operand verbatim and
    # the left-aligned last column must emit UNPADDED bytes (df.c:397
    # MBA_NO_RIGHT_PAD). Any trailing pad on File/target fails strict.
    ('df37-output-file-shape', 'strict', '', '', '', ['--output=file', '.']),
    # no operand dedup: `df . .` -> two identical rows (probed) — gates
    # the dedup-removal fix, byte-exact
    ('df38-output-file-two-rows', 'strict', '', '', '', ['--output=file', '.', '.']),
    ('df39-output-file-total', 'strict', '', '', '', ['--output=file', '--total', '.']),
    ('df40-output-file-three', 'strict', 'touch f; mkdir -p d', '', '', ['--output=file', 'f', 'd', '.']),
    # a missing operand still prints the valid row + rc 1, byte-exact
    ('df41-output-file-missing', 'strict', '', '', '', ['--output=file', '/nope-xyz', '.']),
    ('df42-output-file-missing-last', 'strict', '', '', '', ['--output=file', '.', '/nope-xyz']),
    # -i/-P/-T vs --output mutex: named pair is argv-order dependent
    # (probed all directions; GNU checks -i then -P then -T at --output)
    ('df43-mutex-i-P-order', 'strict', '', '', '', ['-i', '-P', '--output=source']),
    ('df44-mutex-P-i-order', 'strict', '', '', '', ['-P', '-i', '--output=source']),
    ('df45-mutex-T-P-order', 'strict', '', '', '', ['-T', '-P', '--output=source']),
    ('df46-mutex-i-T-order', 'strict', '', '', '', ['-i', '-T', '--output=source']),
    ('df47-mutex-out-first-i', 'strict', '', '', '', ['--output=source', '-i']),
    ('df48-mutex-out-first-P', 'strict', '', '', '', ['--output=source', '-P']),
    ('df49-mutex-out-first-T', 'strict', '', '', '', ['--output=source', '-T']),
    # mutex fires before --help is reached (probed rc 1)
    ('df50-mutex-before-help', 'strict', '', '', '', ['-i', '--output=source', '--help']),
    # -t/-x same type: hard error before statting (df.c:1749-1767)
    ('df51-type-sel-excl', 'strict', '', '', '', ['-t', 'ext4', '-x', 'ext4']),
    ('df52-type-excl-sel', 'strict', '', '', '', ['-x', 'ext4', '-t', 'ext4']),
    # -F is the -t synonym; "ntfs" never matches a live fstype on either
    # side (case-sensitive) -> both report no file systems processed
    ('df53-F-ntfs-nomatch', 'strict', '', '', '', ['-F', 'ntfs', '.']),
    ('df54-t-ntfs-nomatch', 'strict', '', '', '', ['-t', 'ntfs', '.']),
    ('df55-B-empty', 'strict', '', '', '', ['-B', '@EMPTY@']),
    ('df56-B-1X-suffix', 'strict', '', '', '', ['-B', '1X']),
    # field names are case-sensitive (probed 'SOURCE' -> unknown)
    ('df57-output-field-case', 'strict', '', '', '', ['--output=SOURCE']),
    ('df58-output-trailing-comma', 'strict', '', '', '', ['--output=source,']),
    # field decode happens at the --output argv position AFTER the mutex
    # check: bogus-first names the field, i-first names the pair
    # (probed; both produce empty stdout + rc 1 either way)
    ('df59-output-bogus-then-i', 'strict', '', '', '', ['--output=bogus', '-i']),
    ('df60-i-then-output-bogus', 'strict', '', '', '', ['-i', '--output=bogus']),
    # -t values are NOT comma-split: "ext4,ext4" is one bogus type
    ('df61-t-comma-type', 'strict', '', '', '', ['-t', 'ext4,ext4', '.']),
    ('df62-output-empty-field-first', 'strict', '', '', '', ['--output=,source']),
    # --- rc-parity rows for the newly covered option surface (values
    # are machine-bound; every probe ran on WSL GNU 9.4) ---
    ('df63-m-flag', 'exit', '', '', '', ['-m', '.']),
    ('df64-mP-combined', 'exit', '', '', '', ['-mP', '.']),
    ('df65-T-print-type', 'exit', '', '', '', ['-T', '.']),
    ('df66-Ti-combined', 'exit', '', '', '', ['-Ti', '.']),
    ('df67-TP-combined', 'exit', '', '', '', ['-TP', '.']),
    ('df68-l-local', 'exit', '', '', '', ['-l']),
    ('df69-l-operand', 'exit', '', '', '', ['-l', '.']),
    ('df70-v-ignored', 'exit', '', '', '', ['-v', '.']),
    ('df71-sync', 'exit', '', '', '', ['--sync', '.']),
    ('df72-no-sync', 'exit', '', '', '', ['--no-sync', '.']),
    ('df73-sync-then-nosync', 'exit', '', '', '', ['--sync', '--no-sync', '.']),
    # last size option wins, either direction (probed)
    ('df74-order-h-B', 'exit', '', '', '', ['-h', '-B', '2048', '.']),
    ('df75-order-B-h', 'exit', '', '', '', ['-B', '2048', '-h', '.']),
    ('df76-order-k-m', 'exit', '', '', '', ['-k', '-m', '.']),
    ('df77-order-h-k', 'exit', '', '', '', ['-h', '-k', '.']),
    # suffix-only -B specs suffix the data cells (probed K/KiB/kB)
    ('df78-B-suffix-K', 'exit', '', '', '', ['-B', 'K', '.']),
    ('df79-B-suffix-KiB', 'exit', '', '', '', ['-B', 'KiB', '.']),
    ('df80-B-suffix-kB', 'exit', '', '', '', ['-B', 'kB', '.']),
    ('df81-B-digit-1KiB', 'exit', '', '', '', ['-B', '1KiB', '.']),
    ('df82-B-human-readable', 'exit', '', '', '', ['-B', 'human-readable', '.']),
    ('df83-B-si', 'exit', '', '', '', ['-B', 'si', '.']),
    ('df84-B-hex', 'exit', '', '', '', ['-B', '0x400', '.']),
    # env: POSIXLY_CORRECT defaults 512 even without -P; DF_BLOCK_SIZE /
    # BLOCK_SIZE chain; -P ignores the env specs (all probed)
    ('df85-posixly', 'exit', '', 'POSIXLY_CORRECT=1', '', ['.']),
    ('df86-posixly-P', 'exit', '', 'POSIXLY_CORRECT=1', '', ['-P', '.']),
    ('df87-dfblocksize', 'exit', '', 'DF_BLOCK_SIZE=1M', '', ['.']),
    ('df88-dfblocksize-bad', 'exit', '', 'DF_BLOCK_SIZE=bad', '', ['.']),
    ('df89-dfblocksize-human', 'exit', '', 'DF_BLOCK_SIZE=human-readable', '', ['.']),
    ('df90-P-ignores-env', 'exit', '', 'DF_BLOCK_SIZE=1M', '', ['-P', '.']),
    ('df91-blocksize-env', 'exit', '', 'BLOCK_SIZE=1M', '', ['.']),
    ('df92-dfb-wins-over-blocksize', 'exit', '', 'DF_BLOCK_SIZE=1K,BLOCK_SIZE=1M', '', ['.']),
    # --output: bare + list accumulate; bare contributes nothing; last
    # --output does NOT win (probed --output --output=target -> Mounted on)
    ('df93-output-abbrev', 'exit', '', '', '', ['--out=source', '.']),
    ('df94-output-accum', 'exit', '', '', '', ['--output=source', '--output=target', '.']),
    ('df95-output-bare-plus-list', 'exit', '', '', '', ['--output', '--output=target', '.']),
    ('df96-output-file-target', 'exit', 'touch f', '', '', ['--output=file,target', 'f']),
    ('df97-output-ipcent', 'exit', '', '', '', ['--output=ipcent', '.']),
    ('df98-iP-combined', 'exit', '', '', '', ['-iP', '.']),
    ('df99-ih-combined', 'exit', '', '', '', ['-ih', '.']),
    ('df100-i-BK', 'exit', '', '', '', ['-i', '-B', 'K', '.']),
    ('df101-x-bogus', 'exit', '', '', '', ['-x', 'bogusfs', '.']),
    ('df102-help-then-mutex', 'exit', '', '', '', ['--help', '-T', '--output=source']),
    ('df103-total-T', 'exit', '', '', '', ['--total', '-T', '.']),
    ('df104-sync-i', 'exit', '', '', '', ['--sync', '-i', '.']),
    ('df105-two-dots', 'exit', '', '', '', ['.', '.']),
    # fstype-positive rows can only be C++-parity: the GNU scratch is
    # ext4/9p while Windows volumes are NTFS/FAT32 — both sides of `win`
    # agree only on "type not selected -> rc 1"
    ('df106-F-ext4', 'win', '', '', '', ['-F', 'ext4', '.']),
    ('df107-t-ext4-vfat', 'win', '', '', '', ['-t', 'ext4', '-t', 'vfat', '.']),
    ('df108-hT-combined', 'win', '', '', '', ['-hT', '.']),
]

# ---------------------------------------------------------------------------
# wiring wave1 remainder (#1488): sync
# ---------------------------------------------------------------------------
sync_rows = [
    # sync: FlushFileBuffers semantics, probed against WSL coreutils 9.4.
    # probed against WSL coreutils 9.4.
    ("sy01-plain", "exit", "", "", "", []),
    ("sy02-file", "exit", "printf x > st", "", "", ["st"]),
    ("sy03-dir", "exit", "mkdir -p sdir", "", "", ["sdir"]),
    ("sy04-missing", "exit", "", "", "", ["missing-xyz"]),
    ("sy05-d-alone", "exit", "", "", "", ["-d"]),
    ("sy06-d-file", "exit", "printf x > st", "", "", ["-d", "st"]),
    ("sy07-f-alone", "exit", "", "", "", ["-f"]),
    ("sy08-f-file", "exit", "printf x > st", "", "", ["-f", "st"]),
    ("sy09-d-f", "exit", "", "", "", ["-d", "-f"]),
    ("sy10-long-d-f", "exit", "", "", "", ["--data", "--file-system"]),
    ("sy11-help", "win", "", "", "", ["--help"]),
    ("sy12-version", "win", "", "", "", ["--version"]),
    ("sy13-help-extra", "exit", "", "", "", ["--help", "x"]),
    ("sy14-bogus", "exit", "", "", "", ["--bogus"]),
    ("sy15-z", "exit", "", "", "", ["-z"]),
    ("sy16-dashdash", "exit", "", "", "", ["--"]),
    ("sy17-dash", "exit", "", "", "", ["-"]),
    ("sy18-mixed-missing", "exit", "printf x > st", "", "", ["st", "missing-xyz"]),
    ("sy19-d-missing", "exit", "", "", "", ["-d", "missing-xyz"]),
    ("sy20-f-missing", "exit", "", "", "", ["-f", "missing-xyz"]),
    ("sy21-wildcard-literal", "exit", "", "", "", ["st*"]),
    ("sy22-f-dir", "exit", "mkdir -p sd2", "", "", ["-f", "sd2"]),
]

# ---------------------------------------------------------------------------
# wave2 (#1488 second batch): whoami nproc unlink sleep base64 base32 b2sum
# sha224sum sha384sum tac truncate uname id hostname getconf
# ---------------------------------------------------------------------------

whoami_rows = [
    ("wa01-plain", "win", "", "", "", []),
    ("wa02-extra", "exit", "", "", "", ["extra"]),
    ("wa03-bogus", "win", "", "", "", ["--bogus"]),
    ("wa04-dashdash", "win", "", "", "", ["--"]),
    ("wa05-help", "strict", "", "", "", ["--help"]),
    ("wa06-version", "strict", "", "", "", ["--version"]),
    ("wa07-stdin-ignored", "win", "", "", "hello-data", []),
    ("wa08-two-operands", "exit", "", "", "", ["a", "b"]),
    ("wa09-dashdash-extra", "exit", "", "", "", ["--", "extra"]),
    ("wa10-env-irrelevant", "win", "", "FOO=bar", "", []),
    ("wa11-dash-operand", "win", "", "", "", ["-"]),
    ("wa12-short-h", "win", "", "", "", ["-h"]),
    ("wa13-long-bogus", "win", "", "", "", ["--no-such-option"]),
    ("wa14-empty-arg", "exit", "", "", "", ["@EMPTY@"]),
    ("wa15-case-opt", "win", "", "", "", ["--Help"]),
    ("wa16-bogus-short", "win", "", "", "", ["-z"]),
    ("wa17-space-arg", "exit", "", "", "", [" "]),
    ("wa18-three-operands", "exit", "", "", "", ["a", "b", "c"]),
    ("wa19-dash-after", "win", "", "", "", ["-", "-"]),
    ("wa20-plain-again", "win", "", "", "", []),
]

nproc_rows = [
    ("np01-plain", "win", "", "", "", []),
    ("np02-all", "win", "", "", "", ["--all"]),
    ("np03-ignore2", "win", "", "", "", ["--ignore=2"]),
    ("np04-ignore99999", "win", "", "", "", ["--ignore=99999"]),
    ("np05-ignore0", "win", "", "", "", ["--ignore=0"]),
    ("np06-ignore-plus", "win", "", "", "", ["--ignore=+1"]),
    ("np07-ignore-bad", "exit", "", "", "", ["--ignore", "bad"]),
    ("np08-extra", "exit", "", "", "", ["extra"]),
    ("np09-bogus", "exit", "", "", "", ["--bogus"]),
    ("np10-help", "strict", "", "", "", ["--help"]),
    ("np11-omp3", "strict", "", "OMP_NUM_THREADS=3", "", []),
    ("np12-omp-huge", "strict", "", "OMP_NUM_THREADS=99999", "", []),
    ("np13-omp3-ignore1", "strict", "", "OMP_NUM_THREADS=3", "", ["--ignore=1"]),
    ("np14-omp-leading-zero", "strict", "", "OMP_NUM_THREADS=007", "", []),
    ("np15-omp-blanks", "strict", "", "OMP_NUM_THREADS= 5 ", "", []),
    ("np16-omp-limit", "strict", "", "OMP_NUM_THREADS=99,OMP_THREAD_LIMIT=5", "", []),
    ("np17-omp-limit-only", "win", "", "OMP_THREAD_LIMIT=2", "", []),
    ("np18-omp-bad", "win", "", "OMP_NUM_THREADS=bad", "", []),
    ("np19-omp-zero", "win", "", "OMP_NUM_THREADS=0", "", []),
    ("np20-omp3-all", "win", "", "OMP_NUM_THREADS=3", "", ["--all"]),
    ("np21-version", "strict", "", "", "", ["--version"]),
    ("np22-ignore-missing-val", "exit", "", "", "", ["--ignore"]),
]

unlink_rows = [
    ("ul01-touch-remove", "strict", "touch f", "", "", ["f"]),
    ("ul02-missing", "strict", "", "", "", ["missing"]),
    ("ul03-directory", "strict", "mkdir d", "", "", ["d"]),
    ("ul04-no-operand", "strict", "", "", "", []),
    ("ul05-dashdash-only", "strict", "", "", "", ["--"]),
    ("ul06-two-operands", "strict", "touch f; touch g", "", "", ["f", "g"]),
    ("ul07-dashdash-file", "strict", "touch f", "", "", ["--", "f"]),
    ("ul08-bogus", "strict", "", "", "", ["--bogus"]),
    ("ul09-nested", "strict", "mkdir -p p/q; touch p/q/f", "", "", ["p/q/f"]),
    ("ul10-empty-operand", "strict", "", "", "", ["@EMPTY@"]),
    ("ul11-after-remove", "strict", "touch f; rm -f f", "", "", ["f"]),
    ("ul12-file-in-cwd", "strict", "touch a1", "", "", ["a1"]),
    ("ul13-second-file", "strict", "touch a2", "", "", ["a2"]),
    ("ul14-space-name", "strict", "touch 'a b'", "", "", ["a b"]),
    ("ul15-dot", "strict", "", "", "", ["."]),
    ("ul16-dotdot", "strict", "", "", "", [".."]),
    ("ul17-readonly", "strict", "touch ro1; chmod 444 ro1", "", "", ["ro1"]),
    ("ul18-deep-path", "strict", "mkdir -p x/y/z; touch x/y/z/f", "", "", ["x/y/z/f"]),
    ("ul19-dash-operand", "strict", "", "", "", ["-"]),
    ("ul20-dir-after-missing", "strict", "mkdir d2", "", "", ["missing", "d2"]),
    ("ul21-lowercase-opt", "strict", "touch f", "", "", ["-x", "f"]),
    ("ul22-double-slash", "strict", "touch f", "", "", ["f//"]),
]

sleep_rows = [
    ("sl01-zero", "strict", "", "", "", ["0"]),
    ("sl02-dashdash", "strict", "", "", "", ["--"]),
    ("sl03-milli", "strict", "", "", "", ["0.001"]),
    ("sl04-sci", "strict", "", "", "", ["1e-3"]),
    ("sl05-dot", "strict", "", "", "", [".001"]),
    ("sl06-plus", "strict", "", "", "", ["+0"]),
    ("sl07-hex", "strict", "", "", "", ["0x0"]),
    ("sl08-suffix", "strict", "", "", "", ["0.001s"]),
    ("sl09-multi", "strict", "", "", "", ["0", "0.001"]),
    ("sl10-dashdash-num", "strict", "", "", "", ["--", "0.001"]),
    ("sl11-invalid", "exit", "", "", "", ["xx"]),
    ("sl12-suffix-junk", "exit", "", "", "", ["1x"]),
    ("sl13-nan", "exit", "", "", "", ["NaN"]),
    ("sl14-empty", "exit", "", "", "", ["@EMPTY@"]),
    ("sl15-negative", "exit", "", "", "", ["--", "-1"]),
    ("sl16-bogus-opt", "exit", "", "", "", ["--bogus"]),
    ("sl17-short-opt", "exit", "", "", "", ["-1"]),
    ("sl18-two-invalid", "exit", "", "", "", ["xx", "yy"]),
    ("sl19-upper-suffix", "exit", "", "", "", ["0.001S"]),
    ("sl20-no-operand", "exit", "", "", "", []),
    ("sl21-mixed", "exit", "", "", "", ["0.001", "zz"]),
    ("sl22-hex-frac", "strict", "", "", "", ["0x1p-12"]),
    ("sl23-suffix-m", "strict", "", "", "", ["0s"]),
    ("sl24-blank-lead", "exit", "", "", "", [" 0.001"]),
]

base64_rows = [
    ("b64a01-encode", "strict", "", "", "foobar", []),
    ("b64a02-wrap2", "strict", "", "", "foobar", ["-w", "2"]),
    ("b64a03-wrap0", "strict", "", "", "foobar", ["-w", "0"]),
    ("b64a04-wrap1", "strict", "", "", "foobar", ["-w", "1"]),
    ("b64a05-wrap76", "strict", "", "", "foobar", ["-w", "76"]),
    ("b64a06-wrap-bad", "strict", "", "", "foobar", ["-w", "bad"]),
    ("b64a07-wrap-neg", "strict", "", "", "foobar", ["-w", "-1"]),
    ("b64a08-wrap-overflow", "strict", "", "", "foobar", ["-w", "99999999999999999999"]),
    ("b64a09-wrap-eq", "strict", "", "", "foobar", ["--wrap=3"]),
    ("b64a10-decode", "strict", "", "", "Zm9vYmFy", ["-d"]),
    ("b64a11-decode-f", "strict", "", "", "Zg==", ["-d"]),
    ("b64a12-decode-foob", "strict", "", "", "Zm9vYg==", ["-d"]),
    ("b64a13-decode-trunc", "strict", "", "", "Zm9vYmF", ["-d"]),
    ("b64a14-decode-3char", "strict", "", "", "Zm9", ["-d"]),
    ("b64a15-decode-1char", "strict", "", "", "Z", ["-d"]),
    ("b64a16-decode-padeq", "strict", "", "", "Z===", ["-d"]),
    ("b64a17-only-pads", "strict", "", "", "====", ["-d"]),
    ("b64a18-midpad", "strict", "", "", "Zm=v", ["-d"]),
    ("b64a19-quantum2", "strict", "", "", "ZgZm8=", ["-d"]),
    ("b64a20-ignore-garbage", "strict", "", "", "Z***g==", ["-d", "-i"]),
    ("b64a21-trail-space", "strict", "", "", "Zg== ", ["-d"]),
    ("b64a22-lead-space", "strict", "", "", " Zg==", ["-d"]),
    ("b64a23-ignore-trail", "strict", "", "", "Zg== ", ["-d", "-i"]),
    ("b64a24-extra-operand", "strict", "printf foobar > b1; printf xy > b2", "", "", ["b1", "b2"]),
    ("b64a25-missing-file", "strict", "", "", "", ["nosuchfile"]),
    ("b64a26-encode-file", "strict", "printf foobar > b3", "", "", ["b3"]),
    ("b64a27-decode-file", "strict", "printf Zm9vYmFy > b4", "", "", ["-d", "b4"]),
    ("b64a28-help", "strict", "", "", "", ["--help"]),
    ("b64a29-version", "strict", "", "", "", ["--version"]),
    ("b64a30-binary", "strict", "", "", "Zm9vYmFy", ["-d"]),
]

base32_rows = [
    ("b32a01-encode", "strict", "", "", "foobar", []),
    ("b32a02-encode-f", "strict", "", "", "f", []),
    ("b32a03-wrap4", "strict", "", "", "foobar", ["-w", "4"]),
    ("b32a04-wrap0", "strict", "", "", "foobar", ["-w", "0"]),
    ("b32a05-decode", "strict", "", "", "MZXW6YTBOI======", ["-d"]),
    ("b32a06-decode-f", "strict", "", "", "MY======", ["-d"]),
    ("b32a07-decode-foob", "strict", "", "", "MZXW6YQ=", ["-d"]),
    ("b32a08-decode-foo", "strict", "", "", "MZXW6===", ["-d"]),
    ("b32a09-decode-canonical", "strict", "", "", "MZXW6YTB", ["-d"]),
    ("b32a10-decode-2char", "strict", "", "", "MZ", ["-d"]),
    ("b32a11-decode-7char", "strict", "", "", "MZXW6YQ", ["-d"]),
    ("b32a12-short-pad", "strict", "", "", "MY=", ["-d"]),
    ("b32a13-4char-pad", "strict", "", "", "MZXW=", ["-d"]),
    ("b32a14-one-pad", "strict", "", "", "AA=", ["-d"]),
    ("b32a15-six-pad", "strict", "", "", "MZ======", ["-d"]),
    ("b32a16-mf6pad", "strict", "", "", "MF======", ["-d"]),
    ("b32a17-trailing-pads", "strict", "", "", "MZXW6YTB===", ["-d"]),
    ("b32a18-wrap-bad", "strict", "", "", "foobar", ["-w", "bad"]),
    ("b32a19-extra-operand", "strict", "printf foobar > c1; printf xy > c2", "", "", ["c1", "c2"]),
    ("b32a20-missing-file", "strict", "", "", "", ["nosuchfile"]),
    ("b32a21-encode-file", "strict", "printf foobar > c3", "", "", ["c3"]),
    ("b32a22-decode-file", "strict", "printf MZXW6YTBOI====== > c4", "", "", ["-d", "c4"]),
    ("b32a23-help", "strict", "", "", "", ["--help"]),
    ("b32a24-version", "strict", "", "", "", ["--version"]),
]

b2sum_rows = [
    ("b2a01-stdin", "strict", "", "", "abc", []),
    ("b2a02-empty-stdin", "strict", "", "", "", []),
    ("b2a03-len8", "strict", "", "", "abc", ["-l", "8"]),
    ("b2a04-len128", "strict", "", "", "abc", ["-l", "128"]),
    ("b2a05-len256", "strict", "", "", "abc", ["-l", "256"]),
    ("b2a06-len-last-wins", "strict", "", "", "abc", ["-l", "512", "-l", "128"]),
    ("b2a07-len7", "strict", "", "", "abc", ["-l", "7"]),
    ("b2a08-len520", "strict", "", "", "abc", ["-l", "520"]),
    ("b2a09-len-junk", "strict", "", "", "abc", ["-l", "xyz"]),
    ("b2a10-tag", "strict", "", "", "abc", ["--tag"]),
    ("b2a11-binary", "strict", "", "", "abc", ["-b"]),
    ("b2a12-binary-then-text", "strict", "", "", "abc", ["-b", "-t"]),
    ("b2a13-zero", "strict", "", "", "abc", ["-z"]),
    ("b2a14-missing", "strict", "printf abc > d1", "", "", ["missing"]),
    ("b2a15-directory", "strict", "mkdir d2", "", "", ["d2"]),
    ("b2a16-two-files", "strict", "printf abc > d3; printf de > d4", "", "", ["d3", "d4"]),
    ("b2a17-file", "strict", "printf abc > d5", "", "", ["d5"]),
    ("b2a18-bogus", "exit", "", "", "", ["--bogus"]),
    ("b2a19-help", "strict", "", "", "", ["--help"]),
    ("b2a20-len328", "strict", "", "", "abc", ["-l", "328"]),
    ("b2a21-text", "strict", "", "", "abc", ["-t"]),
    ("b2a22-dash-operand", "strict", "", "", "abc", ["-"]),
    ("b2a23-version", "strict", "", "", "", ["--version"]),
    # --check machinery (#1488 wave2 follow-up; digests are fixed constants
    # so both sides see byte-identical check files)
    ("b2c01-ok", "strict",
     "printf abc > f; printf 'ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c02-fail", "strict",
     "printf de > g; printf 'ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923  g\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c03-tag128-rt", "strict",
     "printf abc > f; printf 'BLAKE2b-128 (f) = cf4ab791c62b8d2b2109c90275287816\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c04-tag-plain-short-digest", "strict",
     "printf abc > f; printf 'BLAKE2b (f) = cf4ab791c62b8d2b2109c90275287816\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c05-auto-len128", "strict",
     "printf abc > f; printf 'cf4ab791c62b8d2b2109c90275287816  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c06-tiny8", "strict",
     "printf abc > f; printf '6b f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c07-l512-with-tag128", "strict",
     "printf abc > f; printf 'BLAKE2b-128 (f) = cf4ab791c62b8d2b2109c90275287816\\n' > ck",
     "", "", ["-l", "512", "-c", "ck"]),
    ("b2c08-tag-len-bad", "strict",
     "printf abc > f; printf 'BLAKE2b-130 (f) = cf4ab791c62b8d2b2109c90275287816\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c09-tag-rt-full", "strict",
     "printf abc > f; printf 'BLAKE2b (f) = ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923\\n' > ck",
     "", "", ["-c", "ck"]),
    ("b2c10-warn-garbage", "strict",
     "printf 'garbage\\n' > ck",
     "", "", ["-c", "-w", "ck"]),
    ("b2c11-missing-target", "strict",
     "printf 'ba80a53f981c4d0d6a2797b69f12f6e94c212f14685ac4b74b12bb6fdbffa2d17d87c5392aab792dc252d5de4533cc9518d38aa8dbf1925ab92386edd4009923  nope\\n' > ck",
     "", "", ["-c", "ck"]),

]

sha224_rows = [
    ("s224a01-stdin", "strict", "", "", "abc", []),
    ("s224a02-empty", "strict", "", "", "", []),
    ("s224a03-file", "strict", "printf abc > e1", "", "", ["e1"]),
    ("s224a04-two-files", "strict", "printf abc > e2; printf de > e3", "", "", ["e2", "e3"]),
    ("s224a05-missing", "strict", "", "", "", ["missing"]),
    ("s224a06-directory", "strict", "mkdir e4", "", "", ["e4"]),
    ("s224a07-tag", "strict", "", "", "abc", ["--tag"]),
    ("s224a08-binary", "strict", "", "", "abc", ["-b"]),
    ("s224a09-zero", "strict", "", "", "abc", ["-z"]),
    ("s224a10-text", "strict", "", "", "abc", ["-t"]),
    ("s224a11-bogus", "exit", "", "", "", ["--bogus"]),
    ("s224a12-help", "strict", "", "", "", ["--help"]),
    ("s224a13-dash", "strict", "", "", "abc", ["-"]),
    ("s224a14-multi-with-missing", "strict", "printf abc > e5", "", "", ["missing", "e5"]),
    ("s224a15-binary-file", "strict", "printf abc > e6", "", "", ["-b", "e6"]),
    ("s224a16-tag-file", "strict", "printf abc > e7", "", "", ["--tag", "e7"]),
    ("s224a17-longer-input", "strict", "", "", "The quick brown fox jumps over the lazy dog", []),
    ("s224a18-stdb-then-t", "strict", "", "", "abc", ["-b", "-t"]),
    ("s224a19-version", "strict", "", "", "", ["--version"]),
    ("s224a20-empty-file", "strict", "printf '' > e8", "", "", ["e8"]),
    # --check machinery (#1488 wave2 follow-up)
    ("s224c01-ok", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c02-fail", "strict",
     "printf de > g; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  g\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c03-missing", "strict",
     "printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  nope\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c04-quiet-fail", "strict",
     "printf de > g; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  g\\n' > ck",
     "", "", ["-c", "--quiet", "ck"]),
    ("s224c05-quiet-ok", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck",
     "", "", ["-c", "--quiet", "ck"]),
    ("s224c06-status-fail", "strict",
     "printf de > g; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  g\\n' > ck",
     "", "", ["-c", "--status", "ck"]),
    ("s224c07-status-ok", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck",
     "", "", ["-c", "--status", "ck"]),
    ("s224c08-empty-checkfile", "strict",
     "printf '' > ck",
     "", "", ["-c", "ck"]),
    ("s224c09-garbage", "strict",
     "printf 'garbage\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c10-okplusgarbage", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\ngarbage\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c11-strict", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\ngarbage\\n' > ck",
     "", "", ["-c", "--strict", "ck"]),
    ("s224c12-warn", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\ngarbage\\n' > ck",
     "", "", ["-c", "-w", "ck"]),
    ("s224c13-binary-star", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7 *f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c14-crlf", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\r\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c15-uppercase", "strict",
     "printf abc > f; printf '23097D223405D8228642A477BDA255B32AADBCE4BDA0B3F7E36C9DA7  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c16-badlength", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9d  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c17-bsd-reversed", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7 f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c18-bsd-then-standard", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7 f\\n23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c19-tag-rt", "strict",
     "printf abc > f; printf 'SHA224 (f) = 23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c20-tag-openssl", "strict",
     "printf abc > f; printf 'SHA224(f) = 23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c21-comment", "strict",
     "printf abc > f; printf '# comment\\n\\n23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s224c22-ignore-missing", "strict",
     "printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  nope\\n' > ck",
     "", "", ["-c", "--ignore-missing", "ck"]),
    ("s224c23-ignore-missing-mixed", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  nope\\n23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck",
     "", "", ["-c", "--ignore-missing", "ck"]),
    ("s224c24-two-files", "strict",
     "printf abc > f; printf de > g; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck1; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  g\\n' > ck2",
     "", "", ["-c", "ck1", "ck2"]),
    ("s224c25-bflag-with-check", "strict",
     "printf abc > f",
     "", "", ["-b", "-c", "f"]),
    ("s224c26-quiet-no-check", "strict",
     "printf abc > f",
     "", "", ["--quiet", "f"]),
    ("s224c27-zero-with-check", "strict",
     "printf abc > f; printf '23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f\\n' > ck",
     "", "", ["-z", "-c", "ck"]),
    ("s224c28-tag-with-check", "strict",
     "printf abc > f",
     "", "", ["--tag", "-c", "f"]),
    ("s224c29-status-warn-garbage", "strict",
     "printf 'garbage\\n' > ck",
     "", "", ["-c", "--status", "-w", "ck"]),
    ("s224c30-check-stdin", "strict",
     "printf abc > f",
     "", "23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7  f", ["-c", "-"]),
]

sha384_rows = [
    ("s384a01-stdin", "strict", "", "", "abc", []),
    ("s384a02-empty", "strict", "", "", "", []),
    ("s384a03-file", "strict", "printf abc > g1", "", "", ["g1"]),
    ("s384a04-two-files", "strict", "printf abc > g2; printf de > g3", "", "", ["g2", "g3"]),
    ("s384a05-missing", "strict", "", "", "", ["missing"]),
    ("s384a06-directory", "strict", "mkdir g4", "", "", ["g4"]),
    ("s384a07-tag", "strict", "", "", "abc", ["--tag"]),
    ("s384a08-binary", "strict", "", "", "abc", ["-b"]),
    ("s384a09-zero", "strict", "", "", "abc", ["-z"]),
    ("s384a10-text", "strict", "", "", "abc", ["-t"]),
    ("s384a11-bogus", "exit", "", "", "", ["--bogus"]),
    ("s384a12-help", "strict", "", "", "", ["--help"]),
    ("s384a13-dash", "strict", "", "", "abc", ["-"]),
    ("s384a14-multi-with-missing", "strict", "printf abc > g5", "", "", ["missing", "g5"]),
    ("s384a15-binary-file", "strict", "printf abc > g6", "", "", ["-b", "g6"]),
    ("s384a16-tag-file", "strict", "printf abc > g7", "", "", ["--tag", "g7"]),
    ("s384a17-longer-input", "strict", "", "", "The quick brown fox jumps over the lazy dog", []),
    ("s384a18-stdb-then-t", "strict", "", "", "abc", ["-b", "-t"]),
    ("s384a19-version", "strict", "", "", "", ["--version"]),
    ("s384a20-empty-file", "strict", "printf '' > g8", "", "", ["g8"]),
    # --check machinery (#1488 wave2 follow-up)
    ("s384c01-ok", "strict",
     "printf abc > f; printf 'cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7  f\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s384c02-fail", "strict",
     "printf de > g; printf 'cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7  g\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s384c03-tag-rt", "strict",
     "printf abc > f; printf 'SHA384 (f) = cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s384c04-wrong-len-tag", "strict",
     "printf abc > f; printf 'SHA384 (f) = 23097d223405d8228642a477bda255b32aadbce4bda0b3f7e36c9da7\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s384c05-min-boundary", "strict",
     "printf 'cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7 x\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s384c06-min-below", "strict",
     "printf 'cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a x\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s384c07-crlf", "strict",
     "printf abc > f; printf 'cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7  f\\r\\n' > ck",
     "", "", ["-c", "ck"]),
    ("s384c08-mixed-multi", "strict",
     "printf abc > f; printf 'cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7  f\\ncb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed8086072ba1e7cc2358baeca134c825a7  nope\\n' > ck",
     "", "", ["-c", "ck"]),
]

tac_rows = [
    ("ta01-file", "strict", "printf '1\\n2\\n3\\n' > t1", "", "", ["t1"]),
    ("ta02-file-no-trailing", "strict", "printf '1\\n2\\n3' > t2", "", "", ["t2"]),
    ("ta03-empty-file", "strict", "printf '' > t3", "", "", ["t3"]),
    ("ta04-before", "strict", "printf '1\\n2\\n3\\n' > t4", "", "", ["-b", "t4"]),
    ("ta05-sep-x", "strict", "", "", "aXbXc", ["-sX"]),
    ("ta06-sep-x-detached", "strict", "", "", "aXbXc", ["-s", "X"]),
    ("ta07-sep-empty", "strict", "", "", "aXbXc", ["-s", ""]),
    ("ta08-before-sep-x", "strict", "", "", "aXbXc", ["-b", "-sX"]),
    ("ta09-sep-two-char", "strict", "", "", "aABbC", ["-s", "AB"]),
    ("ta10-stdin-dash", "strict", "", "", "x1x2", ["-"]),
    ("ta11-regex-dot", "strict", "printf abc > t5", "", "", ["-r", "-s", ".", "t5"]),
    ("ta12-regex-x", "strict", "", "", "aXbYc", ["-r", "-s", "X"]),
    ("ta13-regex-pipe-literal", "strict", "", "", "aXbYc", ["-r", "-s", "X|Y"]),
    ("ta14-regex-digits", "strict", "", "", "a1b22c333", ["-r", "-s", "[0-9]+"]),
    ("ta15-regex-class", "strict", "", "", "aXbYc", ["-r", "-s", "[XY]"]),
    ("ta16-regex-star", "strict", "", "", "aXbYc", ["-r", "-s", "X*Y"]),
    ("ta17-regex-quest", "strict", "", "", "aXbXc", ["-r", "-s", "X?"]),
    ("ta18-regex-plus", "strict", "", "", "abbbc", ["-r", "-s", "b+"]),
    ("ta19-regex-two-class", "strict", "", "", "a12b34c", ["-r", "-s", "[0-9][0-9]"]),
    ("ta20-regex-before", "strict", "", "", "a1b22c333", ["-r", "-b", "-s", "[0-9]+"]),
    ("ta21-missing-file", "strict", "printf q\\n > t6", "", "", ["missing", "t6"]),
    ("ta22-regex-empty-sep", "strict", "", "", "abc", ["-r", "-s", ""]),
    ("ta23-bad-regex", "strict", "printf abc > t7", "", "", ["-r", "-s", "[a", "t7"]),
    ("ta24-help", "strict", "", "", "", ["--help"]),
    ("ta25-two-files", "strict", "printf '1\\n2\\n' > t8; printf '3\\n4\\n' > t9", "", "", ["t8", "t9"]),
    ("ta26-regex-anchor", "strict", "printf abcbc > ta", "", "", ["-r", "-s", "^b", "ta"]),
    ("ta27-version", "strict", "", "", "", ["--version"]),
]

truncate_rows = [
    ("tr01-create", "strict", "", "", "", ["-s", "10", "n1"]),
    ("tr02-shrink", "strict", "printf 0123456789ABCDEF > r1", "", "", ["-s", "4", "r1"]),
    ("tr03-grow", "strict", "printf abc > r2", "", "", ["-s", "6", "r2"]),
    ("tr04-same", "strict", "printf abc > r3", "", "", ["-s", "3", "r3"]),
    ("tr05-grow-rel", "strict", "printf abc > r4", "", "", ["-s", "+2", "r4"]),
    ("tr06-shrink-rel", "strict", "printf 0123456789 > r5", "", "", ["-s", "-2", "r5"]),
    ("tr07-shrink-past", "strict", "printf abc > r6", "", "", ["-s", "-10", "r6"]),
    ("tr08-unit-k", "strict", "printf abc > r7", "", "", ["-s", "1K", "r7"]),
    ("tr09-unit-kib", "strict", "printf abc > r8", "", "", ["-s", "1KiB", "r8"]),
    ("tr10-unit-kb", "strict", "printf abc > r9", "", "", ["-s", "1kB", "r9"]),
    ("tr11-round-up", "strict", "printf 0123456789ABCDEF > ra", "", "", ["-s", "%5", "ra"]),
    ("tr12-round-down", "strict", "printf 0123456789ABCDEF > rb", "", "", ["-s", "/5", "rb"]),
    ("tr13-at-least", "strict", "printf 0123456789ABCDEF > rc", "", "", ["-s", ">10", "rc"]),
    ("tr14-at-most", "strict", "printf 0123456789ABCDEF > rd", "", "", ["-s", "<20", "rd"]),
    ("tr15-at-least-1k", "strict", "printf 0123456789ABCDEF > re", "", "", ["-s", ">1K", "re"]),
    ("tr16-nocreate-missing", "strict", "", "", "", ["-c", "-s", "5", "never1"]),
    ("tr17-nocreate-existing", "strict", "printf abc > rf", "", "", ["-c", "-s", "5", "rf"]),
    ("tr18-div-zero-up", "strict", "printf abc > rg", "", "", ["-s", "%0", "rg"]),
    ("tr19-div-zero-down", "strict", "printf abc > rh", "", "", ["-s", "/0", "rh"]),
    ("tr20-invalid", "strict", "printf abc > ri", "", "", ["-s", "xyz", "ri"]),
    ("tr21-empty-size", "strict", "printf abc > rj", "", "", ["-s", "", "rj"]),
    ("tr22-plus-pct", "strict", "printf abc > rk", "", "", ["-s", "+50%", "rk"]),
    ("tr23-no-size", "strict", "printf abc > rl", "", "", ["rl"]),
    ("tr24-no-operand", "strict", "", "", "", ["-s", "1"]),
    ("tr25-missing-parent", "strict", "", "", "", ["-s", "1", "nodirxx/f"]),
    ("tr26-reference", "strict", "printf 01234567 > rm; printf abc > rn", "", "", ["--reference=rm", "rn"]),
    ("tr27-reference-missing", "strict", "printf abc > ro", "", "", ["--reference=zzznope", "ro"]),
    ("tr28-two-files", "strict", "printf abc > rp; printf abcd > rq", "", "", ["-s", "1", "rp", "rq"]),
    ("tr29-dir-operand", "strict", "mkdir rrr", "", "", ["-s", "1", "rrr"]),
    ("tr30-size-twice", "strict", "printf abc > rs", "", "", ["-s", "9", "-s", "2", "rs"]),
]

uname_rows = [
    ("un01-plain", "win", "", "", "", []),
    ("un02-all", "win", "", "", "", ["-a"]),
    ("un03-s", "win", "", "", "", ["-s"]),
    ("un04-n", "win", "", "", "", ["-n"]),
    ("un05-r", "win", "", "", "", ["-r"]),
    ("un06-v", "win", "", "", "", ["-v"]),
    ("un07-m", "win", "", "", "", ["-m"]),
    ("un08-p", "win", "", "", "", ["-p"]),
    ("un09-i", "win", "", "", "", ["-i"]),
    ("un10-o", "win", "", "", "", ["-o"]),
    ("un11-extra", "exit", "", "", "", ["extra"]),
    ("un12-bogus", "exit", "", "", "", ["--bogus"]),
    ("un13-invalid-short", "exit", "", "", "", ["-Z"]),
    ("un14-sysname", "win", "", "", "", ["--sysname"]),
    ("un15-release", "win", "", "", "", ["--release"]),
    ("un16-sn", "win", "", "", "", ["-s", "-n"]),
    ("un17-help", "strict", "", "", "", ["--help"]),
    ("un18-version", "strict", "", "", "", ["--version"]),
    ("un19-cluster", "win", "", "", "", ["-srvm"]),
    ("un20-flag-operand", "exit", "", "", "", ["-s", "extra"]),
    ("un21-kernel-name-long", "win", "", "", "", ["--kernel-name"]),
    ("un22-all-short", "win", "", "", "", ["-as"]),
]

id_rows = [
    ("id01-plain", "win", "", "", "", []),
    ("id02-u", "win", "", "", "", ["-u"]),
    ("id03-g", "win", "", "", "", ["-g"]),
    ("id04-G", "win", "", "", "", ["-G"]),
    ("id05-un", "win", "", "", "", ["-un"]),
    ("id06-gn", "win", "", "", "", ["-gn"]),
    ("id07-Gn", "win", "", "", "", ["-Gn"]),
    ("id08-u-real", "win", "", "", "", ["-u", "-r"]),
    ("id09-a", "win", "", "", "", ["-a"]),
    ("id10-n-default", "strict", "", "", "", ["-n"]),
    ("id11-zero-default", "strict", "", "", "", ["--zero"]),
    ("id12-context", "strict", "", "", "", ["-Z"]),
    ("id13-two-only", "strict", "", "", "", ["-u", "-g"]),
    ("id14-nosuchuser", "strict", "", "", "", ["nosuchuser123"]),
    ("id15-nosuch-u", "strict", "", "", "", ["-u", "nosuchuser123"]),
    ("id16-bogus", "strict", "", "", "", ["--bogus"]),
    ("id17-Gn-zero", "win", "", "", "", ["-Gn", "--zero"]),
    ("id18-help", "strict", "", "", "", ["--help"]),
    ("id19-named-user", "win", "", "", "", ["cmx"]),
    ("id20-z-short", "win", "", "", "", ["-G", "-z"]),
    ("id21-real-only", "strict", "", "", "", ["-r"]),
    ("id22-version", "strict", "", "", "", ["--version"]),
]

hostname_rows = [
    ("hn01-plain", "win", "", "", "", []),
    ("hn02-short", "win", "", "", "", ["-s"]),
    ("hn03-fqdn", "win", "", "", "", ["-f"]),
    ("hn04-ip", "win", "", "", "", ["-i"]),
    ("hn05-domain", "win", "", "", "", ["-d"]),
    ("hn06-yp", "win", "", "", "", ["-y"]),
    ("hn07-alias", "win", "", "", "", ["-a"]),
    ("hn08-boot", "win", "", "", "", ["-b"]),
    ("hn09-long-short", "win", "", "", "", ["--short"]),
    ("hn10-bogus", "win", "", "", "", ["--bogus"]),
    ("hn11-set-operand", "win", "", "", "", ["newname"]),
    ("hn12-two-operands", "win", "", "", "", ["a", "b"]),
    ("hn13-file-valid", "exit", "printf myhost\\n > hf1", "", "", ["-F", "hf1"]),
    ("hn14-file-missing", "exit", "", "", "", ["-F", "nosuchfile"]),
    ("hn15-file-invalid", "exit", "printf -- '-bad\\n' > hf2", "", "", ["-F", "hf2"]),
    ("hn16-file-operand", "win", "printf myhost\\n > hf3", "", "", ["-F", "hf3", "extra"]),
    ("hn17-file-comments", "exit", "printf '# only\\n' > hf4", "", "", ["-F", "hf4"]),
    ("hn18-file-too-long", "exit", "printf '%s\\n' aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa > hf5", "", "", ["-F", "hf5"]),
    ("hn19-help", "strict", "", "", "", ["--help"]),
    ("hn20-version", "strict", "", "", "", ["--version"]),
    ("hn21-all-fqdns", "win", "", "", "", ["-A"]),
    ("hn22-all-ips", "win", "", "", "", ["-I"]),
]

getconf_rows = [
    ("gc01-argmax", "win", "", "", "", ["ARG_MAX"]),
    ("gc02-pathmax", "win", "", "", "", ["PATH_MAX"]),
    ("gc03-namemax", "win", "", "", "", ["NAME_MAX"]),
    ("gc04-nproc", "win", "", "", "", ["NPROCESSORS_ONLN"]),
    ("gc05-pagesize", "win", "", "", "", ["PAGESIZE"]),
    ("gc06-physpages", "win", "", "", "", ["PHYS_PAGES"]),
    ("gc07-lowercase", "win", "", "", "", ["path_max"]),
    ("gc08-unknown", "strict", "", "", "", ["NOSUCHVAR"]),
    ("gc09-unknown-lower", "strict", "", "", "", ["nosuchvar"]),
    ("gc10-no-args", "win", "", "", "", []),  # GNU usage rc 2, C++ rc 1
    ("gc11-all", "win", "", "", "", ["-a"]),
    ("gc12-v-spec", "win", "", "", "", ["-v", "POSIX", "ARG_MAX"]),
    ("gc13-pathconf-dot", "win", "", "", "", ["PATH_MAX", "."]),
    ("gc14-pathconf-missing", "win", "", "", "", ["PATH_MAX", "nosuchpathxyz"]),
    ("gc15-argmax-path", "strict", "", "", "", ["ARG_MAX", "."]),
    ("gc16-argmax-nonpath", "strict", "", "", "", ["ARG_MAX", "nosuchpathxyz"]),
    ("gc17-two-unknown", "strict", "", "", "", ["FOO", "BAR"]),
    ("gc18-bogus", "win", "", "", "", ["--bogus"]),
    ("gc19-help", "strict", "", "", "", ["--help"]),
    ("gc20-underscore", "win", "", "", "", ["_POSIX_PATH_MAX"]),
    ("gc21-name-max-path", "win", "", "", "", ["NAME_MAX", "."]),
    ("gc22-avphys", "win", "", "", "", ["AVPHYS_PAGES"]),
    # --version is exit-gated, not byte-gated: getconf echoes the glibc
    # banner of the oracle it mirrors, which embeds the Ubuntu PACKAGE
    # revision (2.39-0ubuntu8.9 when the Rust text was captured vs .8.12 on
    # the current distro). Byte equality would red the gate on a package
    # bump — the exit status is the stable contract; the text itself is a
    # product decision tracked separately.
    ("gc23-version", "exit", "", "", "", ["--version"]),
]

seq_rows = [
    ("sq01-basic", "strict", "", "", "", ["5"]),
    ("sq02-from-to", "strict", "", "", "", ["2", "5"]),
    ("sq03-step", "strict", "", "", "", ["1", "2", "10"]),
    ("sq04-negstep", "strict", "", "", "", ["10", "-2", "1"]),
    ("sq05-empty-neg", "strict", "", "", "", ["-1"]),
    ("sq06-empty-range", "strict", "", "", "", ["3", "1"]),
    ("sq07-zero-last", "strict", "", "", "", ["0"]),
    ("sq08-width", "strict", "", "", "", ["-w", "1", "3", "10"]),
    ("sq09-width-2", "strict", "", "", "", ["-w", "8", "10"]),
    ("sq10-width-float", "strict", "", "", "", ["-w", "9", "0.5", "11"]),
    ("sq11-sep-comma", "strict", "", "", "", ["-s,", "1", "5"]),
    ("sq12-sep-dashdash", "strict", "", "", "", ["-s", "--", "1", "3"]),
    ("sq13-fmt-f2", "strict", "", "", "", ["-f", "%.2f", "1", "3"]),
    ("sq14-fmt-w51", "strict", "", "", "", ["-f", "%5.1f", "1", "3"]),
    ("sq15-fmt-g", "strict", "", "", "", ["-f", "%g", "1.5", "0.5", "3"]),
    ("sq16-float-step", "strict", "", "", "", ["1.5", "0.2", "2.5"]),
    ("sq17-float-down", "strict", "", "", "", ["0", "-0.1", "-0.3"]),
    ("sq18-float-quarter", "strict", "", "", "", ["1.0", "0.25", "2"]),
    ("sq19-rounding-fixup", "strict", "", "", "", ["0", "0.000001", "0.000003"]),
    ("sq20-sci-int", "strict", "", "", "", ["1e1", "1e1"]),
    ("sq21-lead-zeros", "strict", "", "", "", ["09", "10"]),
    ("sq22-big-int", "strict", "", "", "",
     ["100000000000000000000", "100000000000000000010"]),
    ("sq23-big-step200", "strict", "", "", "",
     ["1000000000000000000000", "200", "1000000000000000002200"]),
    ("sq24-dashdash-neg", "strict", "", "", "", ["--", "-3", "1"]),
    ("sq25-no-args", "strict", "", "", "", []),
    ("sq26-extra-operand", "strict", "", "", "", ["1", "2", "3", "4"]),
    ("sq27-bad-arg", "strict", "", "", "", ["abc"]),
    ("sq28-zero-incr", "strict", "", "", "", ["1", "0", "3"]),
    ("sq29-w-f-conflict", "strict", "", "", "", ["-w", "-f", "%.2f", "1", "2"]),
    ("sq30-fmt-no-directive", "strict", "", "", "", ["-f", "abc", "1", "3"]),
    ("sq31-fmt-unknown-d", "strict", "", "", "", ["-f", "%d", "1", "3"]),
    ("sq32-fmt-pct-pct", "strict", "", "", "", ["-f", "%%g", "1", "2"]),
    ("sq33-fmt-too-many", "strict", "", "", "", ["-f", "%f%g", "1", "2"]),
    ("sq34-hexfloat", "strict", "", "", "", ["0x1p3"]),
    ("sq35-hexfloat-p", "strict", "", "", "", ["0x1.8p3"]),
    ("sq36-hexf-fmt-a", "strict", "", "", "", ["-f", "%.1a", "1", "2"]),
    ("sq37-hexf-fmt-A", "strict", "", "", "", ["-f", "%A", "1.5", "2.5"]),
    ("sq38-sign-flags", "strict", "", "", "", ["-f", "%+.1f", "1", "3"]),
    ("sq39-space-flag", "strict", "", "", "", ["-f", "% f", "1", "3"]),
    ("sq40-alt-flag", "strict", "", "", "", ["-f", "%#.0f", "1", "3"]),
    ("sq41-e-conv", "strict", "", "", "", ["-f", "%.0e", "1", "3"]),
    ("sq42-E-conv", "strict", "", "", "", ["-f", "%E", "1234", "1", "1235"]),
    ("sq43-G-conv", "strict", "", "", "", ["-f", "%.3G", "1234567", "1", "1234570"]),
    ("sq44-zero-pad", "strict", "", "", "", ["-f", "%08.3f", "1", "3"]),
    ("sq45-left-pad", "strict", "", "", "", ["-f", "%-8.2f|", "1", "3"]),
    ("sq46-suffix", "strict", "", "", "", ["-f", "x%g", "1", "2"]),
    ("sq47-suffix-space", "strict", "", "", "", ["-f", "%g ", "1", "2"]),
    ("sq48-d-dot", "strict", "", "", "", ["1.", "2"]),
    ("sq49-dot-lead", "strict", "", "", "", [".5", "2"]),
    ("sq50-plus-signs", "strict", "", "", "", ["+2", "+1", "+6"]),
    # exact-decimal stepping (borrow-algo #1488); all probed vs GNU 9.4
    ("sq51-exact-audit", "strict", "", "", "",
     ["0.9999999999999999999", "1.0000000000000000002"]),
    ("sq52-exact-audit-w", "strict", "", "", "",
     ["-w", "0.9999999999999999999", "1.0000000000000000002"]),
    ("sq53-exact-subulp", "strict", "", "", "",
     ["0.9999999999999999999", "0.0000000000000000001",
      "1.0000000000000000002"]),
    ("sq54-exact-sci23", "strict", "", "", "", ["1e23", "1e23"]),
    ("sq55-exact-drift1k", "strict", "", "", "", ["0", "0.001", "1"]),
    ("sq56-exact-18grid", "strict", "", "", "",
     ["0.000000000000000001", "0.00000000000000001"]),
    ("sq57-exact-19grid", "strict", "", "", "",
     ["0", "0.0000000000000000001", "0.0000000000000000003"]),
    ("sq58-exact-negzero", "strict", "", "", "", ["-0.0", "0.2", "0.4"]),
    ("sq59-exact-ld-boundary", "strict", "", "", "",
     ["0.99999999999999999999", "2"]),
    ("sq60-exact-boundary2", "strict", "", "", "",
     ["2", "2.0000000000000000001", "2.0000000000000000005"]),
]



fold_setup = r"printf 'aaa bbb ccc\naaa bbb ccc ddd\n' > f4"
fmt_setup = r"printf 'aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm nnn\n' > f1"
paste_setup = (
    r"printf 'a\nb\nc\n' > f1; printf '1\n2\n3\n4\n' > f2; "
    r"printf 'x\n' > f3; printf 'l1\tl2\nm1\tm2\n' > ft; "
    r"printf 'no-newline-end' > fn; printf 'a\n\nb\n' > fe; "
    r"printf '' > fz"
)
tee_setup = r"printf 'seed\n' > pre1"
stat_setup = r"printf 'abc' > reg; mkdir dir; ln reg hard"
touch_setup = r"touch reg"
ln_setup = (
    r"printf 'A1' > tgt; printf 'x' > f; printf 'a' > a; printf 'b' > b; "
    r"mkdir dd"
)

fold_rows = [
    ("fo01-w4", "strict", "", "", "aaa bbb ccc", ["-w", "4"]),
    ("fo02-w10", "strict", "", "", "aaa bbb ccc", ["-w", "10"]),
    ("fo03-file", "strict", fold_setup, "", "", ["-w", "4", "f4"]),
    ("fo04-file-noNL", "strict", r"printf 'abcdefghij' > f5", "", "",
     ["-w", "4", "f5"]),
    ("fo05-s6", "strict", "", "", "hello world foo bar", ["-s", "-w", "6"]),
    ("fo06-s5", "strict", "", "", "hello world foo bar", ["-s", "-w", "5"]),
    ("fo07-s3", "strict", "", "", "aaa bbb", ["-s", "-w", "3"]),
    ("fo08-s2", "strict", "", "", "a b c", ["-s", "-w", "2"]),
    ("fo09-s4-blanks", "strict", "", "", "a  b", ["-s", "-w", "4"]),
    ("fo10-s10-spaces", "strict", "", "", "x     y", ["-s", "-w", "10"]),
    ("fo11-s4-break", "strict", "", "", "aaa bbbb", ["-s", "-w", "4"]),
    ("fo12-w8-tab", "strict", r"printf 'a\tb\n' > t1", "", "", ["-w", "8", "t1"]),
    ("fo13-w4-tab", "strict", r"printf 'tab\there\n' > t2", "", "",
     ["-w", "4", "t2"]),
    ("fo14-tab-s", "strict", r"printf 'a\tb\n' > t3", "", "",
     ["-s", "-w", "3", "t3"]),
    ("fo15-tab-mid", "strict", r"printf 'a\tb c\n' > t4", "", "",
     ["-w", "4", "t4"]),
    ("fo16-cr", "strict", r"printf 'ab\rcd\n' > t5", "", "", ["-w", "4", "t5"]),
    ("fo17-bs", "strict", r"printf 'abc\bd\n' > t6", "", "", ["-w", "4", "t6"]),
    ("fo18-utf8", "strict", r"printf 'h\xc3\xa9llo w\xc3\xb6rld\n' > u1", "", "",
     ["-w", "3", "u1"]),
    ("fo19-utf8-b", "strict", r"printf 'h\xc3\xa9llo\n' > u2", "", "",
     ["-b", "-w", "3", "u2"]),
    ("fo20-noargs", "strict", "", "", "abc", []),
    ("fo21-digit4", "strict", "", "", "abcdefghij", ["-4"]),
    ("fo22-digit40", "strict", "", "", "abcdefgh", ["-40"]),
    ("fo23-w0", "strict", "", "", "abc", ["-w", "0"]),
    ("fo24-wx", "strict", "", "", "abc", ["-w", "x"]),
    ("fo25-whuge", "strict", "", "", "abc", ["-w", "99999999999999999999"]),
    ("fo26-empty", "strict", "", "", "", ["-w", "4"]),
]

paste_rows = [
    ("pa01-f1-f2", "strict", paste_setup, "", "", ["f1", "f2"]),
    ("pa02-f1-f3", "strict", paste_setup, "", "", ["f1", "f3"]),
    ("pa03-f2-f1", "strict", paste_setup, "", "", ["f2", "f1"]),
    ("pa04-f1-f1", "strict", paste_setup, "", "", ["f1", "f1"]),
    ("pa05-d-colon", "strict", paste_setup, "", "", ["-d:", "f1", "f2"]),
    ("pa06-d-cycle", "strict", paste_setup, "", "", ["-dxy", "f1", "f2"]),
    ("pa07-d-tab", "strict", paste_setup, "", "", ["-d", r"\t", "f1", "f2"]),
    ("pa08-d-newline", "strict", paste_setup, "", "", ["-d", r"\n", "f1", "f2"]),
    ("pa09-d-at-pct", "strict", paste_setup, "", "", ["-d@%", "f1", "f2"]),
    ("pa10-d-3files", "strict", paste_setup, "", "", ["-dabc", "f1", "f2", "f3"]),
    ("pa11-d-empty", "strict", paste_setup, "", "", ["-d", "@EMPTY@", "f1", "f2"]),
    ("pa12-d-nul-esc", "strict", paste_setup, "", "", ["-d", r"\0", "f1", "f2"]),
    ("pa13-s-basic", "strict", paste_setup, "", "", ["-s", "f1"]),
    ("pa14-s-colon", "strict", paste_setup, "", "", ["-s", "-d:", "f1", "f2"]),
    ("pa15-s-2files", "strict", paste_setup, "", "", ["-s", "f1", "f2"]),
    ("pa16-s-cycle", "strict", paste_setup, "", "", ["-s", "-dxy", "f1", "f2"]),
    ("pa17-tabs-in", "strict", paste_setup, "", "", ["ft"]),
    ("pa18-tabs-d", "strict", paste_setup, "", "", ["-d,", "ft"]),
    ("pa19-fn-first", "strict", paste_setup, "", "", ["fn", "f1"]),
    ("pa20-fn-second", "strict", paste_setup, "", "", ["f1", "fn"]),
    ("pa21-empty-line", "strict", paste_setup, "", "", ["fe", "f1"]),
    ("pa22-blank-file", "strict", paste_setup, "", "", ["fz", "f1"]),
    ("pa23-single", "strict", paste_setup, "", "", ["f1"]),
    ("pa24-null-file", "win", paste_setup, "", "", ["/dev/null", "f1"]),
    ("pa25-3files", "strict", paste_setup, "", "", ["f1", "f2", "f3"]),
    ("pa26-stdin-dash", "strict", r"printf 'q\nr\n' > qin", "", "",
     ["-", "f1", "qin"]),
    ("pa27-stdin-2dash", "strict", r"printf 'q\nr\n' > qin", "", "",
     ["-", "-", "qin"]),
    ("pa28-stdin-only", "strict", paste_setup, "", "hi", []),
    ("pa29-s-empty", "strict", paste_setup, "", "", ["-s", "fz", "f1"]),
    ("pa30-s-nonl", "strict", paste_setup, "", "", ["-s", "fn"]),
    ("pa31-d-long", "strict", paste_setup, "", "", ["-d1234", "f1", "f2"]),
    ("pa32-dashdash", "strict", paste_setup, "", "", ["--", "f1"]),
    ("pa33-z", "strict", r"printf 'a\0b\n' > z2", "", "", ["-z", "z2"]),
    ("pa34-z-digits", "strict", paste_setup, "", "", ["-z", "f1"]),
    ("pa35-missing", "strict", paste_setup, "", "", ["f1", "missing"]),
    ("pa36-s-missing", "strict", paste_setup, "", "", ["-s", "missing", "f1"]),
    ("pa37-d-trail-bs", "strict", paste_setup, "", "", ["-d", "x\\", "f1"]),
    ("pa38-d-needs-arg", "strict", paste_setup, "", "", ["-d"]),
]

tee_rows = [
    ("te01-stdin-only", "strict", "", "", "abc", []),
    ("te02-one-file", "strict", "", "", "hello", ["out1"]),
    ("te03-two-files", "strict", "", "", "xy", ["out1", "out2"]),
    ("te04-append", "strict", tee_setup, "", "zz", ["-a", "pre1", "out2"]),
    ("te05-truncate", "strict", tee_setup, "", "ww", ["pre1"]),
    ("te06-dash-file", "strict", "", "", "z", ["out1", "-", "out2"]),
    ("te07-bad-dir", "strict", "", "", "q", ["missing-dir/out", "ok1"]),
    ("te08-dashdash", "strict", "", "", "q", ["--", "out1"]),
    ("te09-ignore-int", "strict", "", "", "q", ["-i", "out1"]),
    ("te10-p", "strict", "", "", "q", ["-p", "out1"]),
    ("te11-long", "strict", "", "",
     "0123456789012345678901234567890123456789012345678901234567890123456789",
     ["out1"]),
    ("te12-multi-line", "strict", r"printf 'l1\nl2\nl3\n' > in1", "", "",
     ["out1", "in1"]),
    ("te13-bogus", "exit", "", "", "", ["--bogus"]),
    ("te14-help", "win", "", "", "", ["--help"]),
    ("te15-long-append", "strict", tee_setup, "", "more",
     ["--append", "pre1", "out2"]),
    ("te16-long-ignore", "strict", "", "", "q", ["--ignore-interrupts", "out1"]),
    ("te17-output-warn-nopipe", "strict", "", "", "q",
     ["--output-error=warn-nopipe", "out1"]),
    ("te18-output-exit-nopipe", "strict", "", "", "q",
     ["--output-error=exit-nopipe", "out1"]),
    ("te19-p-bad-dir", "strict", "", "", "q", ["-p", "missing-dir/x", "ok2"]),
    ("te20-empty-stdin", "strict", "", "", "", ["out1"]),
    ("te21-three-files", "strict", "", "", "q", ["out1", "out2", "out3"]),
    ("te22-dash-only", "strict", "", "", "q", ["-"]),
    ("te23-repeated", "strict", "", "", "q", ["out1", "out1"]),
    ("te24-version", "win", "", "", "", ["--version"]),
]

fmt_rows = [
    ("fm01-default", "strict", "", "",
     "The quick brown fox jumps over the lazy dog.", []),
    ("fm02-w20", "strict", "", "", "aaa bbb ccc ddd eee fff ggg", ["-w", "20"]),
    ("fm03-w10", "strict", "", "",
     "aaa bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm nnn ooo ppp qqq rrr sss ttt uuu",
     ["-w", "10"]),
    ("fm04-file", "strict", fmt_setup, "", "", ["-w", "20", "f1"]),
    ("fm05-split", "strict", r"printf 'short line\nalso short\n' > s1", "", "",
     ["-s", "s1"]),
    ("fm06-split-w20", "strict", fmt_setup, "", "", ["-s", "-w", "20", "f1"]),
    ("fm07-uniform", "strict", "", "", "aaa   bbb     ccc ddd", ["-u", "-w", "20"]),
    ("fm08-crown", "strict",
     r"printf 'aaa bbb ccc ddd eee fff ggg hhh iii jjj\n  second line indent two aaa bbb ccc ddd\n' > c1",
     "", "", ["-c", "c1"]),
    ("fm09-tagged", "strict",
     r"printf 'aaa bbb ccc ddd eee fff ggg hhh\n    tagged indent four bbb ccc ddd eee\n' > g1",
     "", "", ["-t", "g1"]),
    ("fm10-paras", "strict",
     r"printf 'para one words here\ncontinuing the paragraph with more words to fill it up nicely\n\npara two after blank\n' > p1",
     "", "", ["p1"]),
    ("fm11-blank-sep", "strict", r"printf 'word\n\nanother\n' > p2", "", "",
     ["-w", "15", "p2"]),
    ("fm12-w0", "strict", "", "", "abc", ["-w", "0"]),
    ("fm13-indent", "strict",
     r"printf '  indented paragraph first line\n  more indent same two spaces bbb ccc ddd eee fff ggg hhh iii jjj kkk lll mmm\n' > i1",
     "", "", ["i1"]),
    ("fm14-sentences", "strict", "", "",
     "one. two. three. four. five. six. seven. eight. nine. ten. eleven. twelve. thirteen.",
     ["-w", "30"]),
    ("fm15-dbl-space", "strict", "", "",
     "first sentence ends here.  Second sentence follows immediately with more text to wrap around.",
     ["-w", "30"]),
    ("fm16-sent-mix", "strict", "", "",
     "aaa bbb.  ccc ddd.  eee fff.  ggg hhh iii jjj kkk lll mmm nnn ooo.",
     ["-w", "25"]),
    ("fm17-longword", "strict", "", "",
     "supercalifragilisticexpialidociousandthenmorelettersgoeshere", ["-w", "20"]),
    ("fm18-goal", "strict", fmt_setup, "", "", ["-g", "5", "-w", "20", "f1"]),
    ("fm19-paren", "strict", "", "",
     "a (parenthesized thing) b c d e f g h i j k l m n o p q r s t u v w x",
     ["-w", "20"]),
    ("fm20-w12", "strict", "", "",
     "aaaaaaaaaa bb cc dd ee ff gg hh ii jj kk ll mm nn oo pp", ["-w", "12"]),
    ("fm21-oldw", "strict", "", "", "aaa bbb ccc ddd eee fff ggg", ["-20"]),
    ("fm22-w2501", "strict", "", "", "abc", ["-w", "2501"]),
    ("fm23-goal-gt", "strict", "", "", "abc", ["-w", "10", "-g", "20"]),
    ("fm24-digits-late", "strict", "", "", "abc", ["-w", "20", "-3"]),
    ("fm25-wx", "strict", "", "", "abc", ["-w", "x"]),
    ("fm26-help", "win", "", "", "", ["--help"]),
]

stat_rows = [
    ("st01-default-reg", "win", stat_setup, "", "", ["reg"]),
    ("st02-default-dir", "win", stat_setup, "", "", ["dir"]),
    ("st03-c-F", "win", stat_setup, "", "", ["-c", "%F", "reg", "dir"]),
    ("st04-c-mode", "win", stat_setup, "", "", ["-c", "%A|%a|%f", "reg", "dir"]),
    ("st05-c-size", "win", stat_setup, "", "", ["-c", "%s|%b|%B|%o", "reg"]),
    ("st06-c-ug", "win", stat_setup, "", "", ["-c", "%u|%g|%U|%G", "reg"]),
    ("st07-c-dev", "win", stat_setup, "", "", ["-c", "%D|%d|%i|%h", "reg"]),
    ("st08-c-times-epoch", "win", stat_setup, "", "", ["-c", "%X|%Y|%Z|%W", "reg"]),
    ("st09-c-times-str", "win", stat_setup, "", "", ["-c", "%x|%y|%z|%w", "reg"]),
    ("st10-c-C", "note", stat_setup, "", "", ["-c", "%C", "reg"]),
    ("st11-terse", "win", stat_setup, "", "", ["-t", "reg"]),
    ("st12-L-hard", "win", stat_setup, "", "", ["-L", "-c", "%n|%h|%F", "hard"]),
    ("st13-missing", "strict", stat_setup, "", "", ["missing"]),
    ("st14-no-args", "strict", stat_setup, "", "", []),
    ("st15-unknown-dir", "strict", stat_setup, "", "", ["-c", "%q", "reg"]),
    ("st16-nNpct", "strict", stat_setup, "", "", ["-c", "%n %n%", "reg"]),
    ("st17-two-files", "strict", stat_setup, "", "", ["-c", "%n", "reg", "dir"]),
    ("st18-bogus", "exit", stat_setup, "", "", ["--bogus"]),
    ("st19-printf", "strict", stat_setup, "", "", ["--printf", "%n", "reg"]),
    ("st20-printf-nl", "strict", stat_setup, "", "", ["--printf", "%n\\n", "reg"]),
    ("st21-c-h-links", "strict", r"printf 'abc' > reg2; ln reg2 h2", "", "",
     ["-c", "%h", "reg2"]),
    ("st22-missing-f", "strict", stat_setup, "", "", ["-c", "%n", "gone"]),
    # #1572: a bare name whose only on-disk form is `<name>.exe` stats like
    # the engine's `test -e/-x` already answers it (Git Bash resolves it
    # transparently); the display keeps the operand as typed. win-gated: the
    # completion is Windows exec resolution, which GNU stat does not do (the
    # WSL oracle answers ENOENT), and the 1.x dispatcher already behaved this
    # way — so the row gates Rust-vs-C++ status, not bytes against GNU.
    ("st23-bare-exe", "win", r"printf 'x' > java.exe", "", "",
     ["-c", "%n|%F", "java"]),
    ("st24-bare-exe-L", "win", r"printf 'x' > java.exe", "", "",
     ["-L", "-c", "%n|%F", "java"]),
    # An explicit extension is never completed: `java.txt` must not resolve
    # to `java.txt.exe` or to `java.exe`.
    ("st25-bare-exe-explicit-ext", "strict", r"printf 'x' > java.exe", "", "",
     ["-c", "%n", "java.txt"]),
]

touch_rows = [
    ("to01-plain", "strict", touch_setup, "", "", ["reg"]),
    ("to02-create", "strict", "", "", "", ["new1"]),
    ("to03-c-missing", "strict", "", "", "", ["-c", "never1"]),
    ("to04-a", "strict", touch_setup, "", "", ["-a", "reg"]),
    ("to05-m", "strict", touch_setup, "", "", ["-m", "reg"]),
    ("to06-a-m", "strict", touch_setup, "", "", ["-a", "-m", "reg"]),
    ("to07-d-iso", "strict", touch_setup, "", "",
     ["-d", "2004-02-29 16:21:42", "reg"]),
    ("to08-d-epoch", "strict", touch_setup, "", "", ["-d", "@1000000000", "reg"]),
    ("to09-t-12", "strict", touch_setup, "", "", ["-t", "200402291621", "reg"]),
    ("to10-t-ss", "strict", touch_setup, "", "", ["-t", "200402291621.30", "reg"]),
    ("to11-t-short", "strict", touch_setup, "", "", ["-t", "021621", "reg"]),
    ("to12-t-2dig", "strict", touch_setup, "", "", ["-t", "99", "reg"]),
    ("to13-d-garbage", "strict", touch_setup, "", "", ["-d", "garbage-date", "reg"]),
    ("to14-d-empty", "strict", touch_setup, "", "", ["-d", "@EMPTY@", "reg"]),
    ("to15-r", "strict", touch_setup, "", "", ["-r", "reg", "newref"]),
    ("to16-r-missing", "strict", touch_setup, "", "", ["-r", "missing3", "reg"]),
    ("to17-c-with-d", "strict", touch_setup, "", "",
     ["-c", "-d", "2004-02-29 16:21:42", "reg", "never4"]),
    ("to18-two-files", "strict", "", "", "", ["new1", "new2"]),
    ("to19-d-T-sep", "strict", touch_setup, "", "",
     ["-d", "2004-02-29T16:21:42", "reg"]),
    ("to20-d-offset", "strict", touch_setup, "", "",
     ["-d", "2004-02-29 16:21:42 +0100", "reg"]),
    ("to21-long-date", "strict", touch_setup, "", "",
     ["--date=2004-02-29", "reg"]),
    ("to22-time-access", "strict", touch_setup, "", "", ["--time=access", "reg"]),
    ("to23-time-mtime", "strict", touch_setup, "", "", ["--time=mtime", "reg"]),
    ("to24-time-bogus", "strict", touch_setup, "", "", ["--time=bogus", "reg"]),
    ("to25-refile", "strict", touch_setup, "", "", ["--refile=reg"]),
    ("to26-nodir", "strict", touch_setup, "", "", ["nodir/f", "ok1"]),
    ("to27-long-nocreate", "strict", "", "", "", ["--no-create", "never2"]),
    ("to28-t-dst-frac", "strict", touch_setup, "", "", ["-t", "200402291621.99", "reg"]),
    ("to29-help", "win", "", "", "", ["--help"]),
]

ln_rows = [
    ("ln01-basic", "strict", ln_setup, "", "", ["tgt", "lnk"]),
    ("ln02-missing-src", "strict", ln_setup, "", "", ["nosuch", "lnk2"]),
    ("ln03-into-dir", "strict", ln_setup, "", "", ["f", "dd"]),
    ("ln04-dst-exists", "strict", ln_setup, "", "", ["a", "b"]),
    ("ln05-f-replace", "strict", ln_setup, "", "", ["-f", "a", "b"]),
    ("ln06-dir-hard", "strict", ln_setup, "", "", ["dd", "dirhard"]),
    ("ln07-three-args", "strict", ln_setup, "", "", ["a", "b", "c"]),
    ("ln08-verbose", "strict", ln_setup, "", "", ["-v", "tgt", "lv"]),
    ("ln09-vf", "strict", ln_setup, "", "", ["-vf", "a", "b"]),
    ("ln10-i-n", "strict", ln_setup, "", "n", ["-i", "a", "b"]),
    ("ln11-i-y", "strict", ln_setup, "", "y", ["-i", "a", "b"]),
    ("ln12-i-fresh", "strict", ln_setup, "", "", ["-i", "a", "fresh"]),
    ("ln13-dashdash", "strict", ln_setup, "", "", ["--", "tgt", "afterdash"]),
    ("ln14-t-dir", "strict", ln_setup, "", "", ["-t", "dd", "tgt"]),
    ("ln15-t-nodir", "strict", ln_setup, "", "", ["-t", "tgt", "a"]),
    ("ln16-T-dir-dst", "strict", ln_setup, "", "", ["-T", "a", "dd"]),
    ("ln17-T-extra", "strict", ln_setup, "", "", ["-T", "a", "b", "c"]),
    ("ln18-backup", "strict", ln_setup, "", "", ["-b", "a", "b"]),
    ("ln19-no-operand", "strict", "", "", "", []),
    ("ln20-bogus", "exit", ln_setup, "", "", ["--bogus"]),
    ("ln21-help", "win", "", "", "", ["--help"]),
    # symlink paths: GNU succeeds, the Windows sides need Developer Mode.
    # Rust matches GNU rc+bytes where the capability exists (probed on the
    # wave3a wiring, 2026-11-11); the 1.x C++ refusal is the recorded
    # deviation. ln23-sf-replace was re-derived win -> note at wiring time
    # (recipe §4: promote/re-derive once the premise is gone — its -sf
    # replace is itself a symlink creation, so without Developer Mode even
    # the wired exe fails and only C++ parity gated it before).
    ("ln22-s", "note", ln_setup, "", "", ["-s", "tgt", "sl"]),
    ("ln23-sf-replace", "note",
     r"printf 'A1' > t2; ln -s t2 pre 2>/dev/null || ln -f t2 pre", "", "",
     ["-sf", "tgt", "pre"]),
    ("ln24-s-dir", "note", ln_setup, "", "", ["-s", "dd", "sldd"]),
    ("ln25-b-s", "note", ln_setup, "", "", ["-b", "-s", "tgt", "bt"]),
]


JOIN_SETUP1 = "printf 'a 1\\nb 2\\n' > jf1; printf 'a X\\nb Y\\n' > jf2"
JOIN_SETUP2 = "printf 'a,1\\nb,2\\n' > jc1; printf 'a,X\\nb,Y\\n' > jc2"
join_rows = [
    ("jo01-basic", "strict", JOIN_SETUP1, "", "", ["jf1", "jf2"]),
    ("jo02-o-fields", "strict", JOIN_SETUP1, "", "", ["-o", "1.2 2.2", "jf1", "jf2"]),
    ("jo03-o-key", "strict", JOIN_SETUP1, "", "", ["-o", "0,1.2", "jf1", "jf2"]),
    ("jo04-o-auto", "strict", JOIN_SETUP1, "", "", ["-o", "auto", "jf1", "jf2"]),
    ("jo05-o-key-twice", "strict", JOIN_SETUP1, "", "", ["-o", "0 0", "jf1", "jf2"]),
    ("jo06-o-space-list", "strict", JOIN_SETUP1, "", "", ["-o", "1.1 2.1", "jf1", "jf2"]),
    ("jo07-o-beyond-empty", "strict", JOIN_SETUP1, "", "", ["-o", "2.9", "jf1", "jf2"]),
    ("jo08-t-comma", "strict", JOIN_SETUP2, "", "", ["-t", ",", "jc1", "jc2"]),
    ("jo09-t-empty-whole-line", "strict", "printf 'a 1\\nb 2\\n' > jw1; printf 'a 1\\nb 2\\n' > jw2", "", "", ["-t", "", "jw1", "jw2"]),
    ("jo10-t-nul-z", "strict", "printf 'k\\01\\0' > jz1; printf 'k\\0X\\0' > jz2", "", "", ["-t", "\\0", "-z", "jz1", "jz2"]),
    ("jo11-t-multibyte", "exit", JOIN_SETUP1, "", "", ["-t", "\u4e2d", "jf1", "jf2"]),
    ("jo12-t-twice-incompatible", "exit", JOIN_SETUP2, "", "", ["-t", ",", "-t", ":", "jc1", "jc2"]),
    ("jo13-j2", "strict", "printf 'a 1\\n' > jg1; printf '1 x\\n' > jg2", "", "", ["-j", "2", "jg1", "jg2"]),
    ("jo14-j-01", "strict", JOIN_SETUP1, "", "", ["-j", "01", "jf1", "jf2"]),
    ("jo15-1-2-2-1", "strict", "printf 'a 1\\n' > jg1; printf '1 x\\n' > jg2", "", "", ["-1", "2", "-2", "1", "jg1", "jg2"]),
    ("jo16-a1", "strict", "printf 'a 1\\nc 3\\n' > ju1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-a", "1", "ju1", "jf2"]),
    ("jo17-a1-a2", "strict", "printf 'a 1\\nc 3\\n' > ju1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-a", "1", "-a", "2", "ju1", "jf2"]),
    ("jo18-v1", "strict", "printf 'a 1\\nc 3\\n' > ju1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-v", "1", "ju1", "jf2"]),
    ("jo19-v1-a2", "strict", "printf 'a 1\\nc 3\\n' > ju1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-v", "1", "-a", "2", "ju1", "jf2"]),
    ("jo20-a3-invalid", "exit", JOIN_SETUP1, "", "", ["-a", "3", "jf1", "jf2"]),
    ("jo21-e-EMP", "strict", "printf 'a\\nc\\n' > je1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-a", "1", "-e", "EMP", "-o", "0 1.2 2.2", "je1", "jf2"]),
    ("jo22-e-no-o", "strict", "printf 'a\\nc\\n' > je1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-a", "1", "-e", "EMP", "je1", "jf2"]),
    ("jo23-e-auto", "strict", "printf 'a 1\\nc 3\\n' > ju1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-a", "1", "-e", "EMP", "-o", "auto", "ju1", "jf2"]),
    ("jo24-e-conflict", "exit", JOIN_SETUP1, "", "", ["-e", "a", "-e", "b", "-o", "0", "jf1", "jf2"]),
    ("jo25-header", "strict", JOIN_SETUP1, "", "", ["--header", "jf1", "jf2"]),
    ("jo26-header-o", "strict", JOIN_SETUP1, "", "", ["--header", "-o", "0 1.2 2.2", "jf1", "jf2"]),
    ("jo27-header-empty-side", "strict", "printf 'a 1\\nb 2\\n' > jf1; printf '' > jp1", "", "", ["--header", "jf1", "jp1"]),
    ("jo28-i", "strict", "printf 'A 1\\n' > ji1; printf 'a X\\n' > ji2", "", "", ["-i", "ji1", "ji2"]),
    ("jo29-dup-keys-product", "strict", "printf 'a 1\\na 2\\n' > jd1; printf 'a X\\na Y\\n' > jd2", "", "", ["-o", "0 1.2 2.2", "jd1", "jd2"]),
    ("jo30-unsorted-default", "strict", "printf 'b 2\\na 1\\n' > js1; printf 'a X\\nb Y\\n' > jf2", "", "", ["js1", "jf2"]),
    ("jo31-check-order-fatal", "strict", "printf 'b 2\\na 1\\n' > js1; printf 'a X\\nb Y\\n' > jf2", "", "", ["--check-order", "js1", "jf2"]),
    ("jo32-nocheck-order", "strict", "printf 'b 2\\na 1\\n' > js1; printf 'a X\\nb Y\\n' > jf2", "", "", ["--nocheck-order", "js1", "jf2"]),
    ("jo33-nocheck-a1", "strict", "printf 'b 2\\na 1\\n' > js1; printf 'a X\\nb Y\\n' > jf2", "", "", ["--nocheck-order", "-a", "1", "js1", "jf2"]),
    ("jo34-default-a1-warn", "strict", "printf 'b 2\\na 1\\n' > js1; printf 'a X\\nb Y\\n' > jf2", "", "", ["-a", "1", "js1", "jf2"]),
    ("jo35-check-order-tail", "strict", "printf 'a 1\\nc 3\\nb 2\\n' > js2; printf 'a X\\nb Y\\n' > jf2", "", "", ["--check-order", "js2", "jf2"]),
    ("jo36-keyless-never-pair", "strict", "printf 'a\\n' > jb1; printf 'a\\n' > jb2", "", "", ["-1", "3", "jb1", "jb2"]),
    ("jo37-keyless-unpaired", "strict", "printf 'a\\n' > jb1; printf 'a X Y\\n' > jb2", "", "", ["-1", "3", "-a", "1", "-a", "2", "jb1", "jb2"]),
    ("jo38-blank-delim", "strict", "printf 'a    1\\n' > jk1; printf 'a\\tX\\n' > jk2", "", "", ["jk1", "jk2"]),
    ("jo39-stdin-dash", "strict", JOIN_SETUP1, "", "a 1\\nb 2\\n", ["-", "jf2"]),
    ("jo40-missing-file", "exit", JOIN_SETUP1, "", "", ["jf1", "jnosuch"]),
    ("jo41-missing-operand", "exit", "", "", "", ["jf1"]),
    ("jo42-no-operands", "exit", "", "", "", []),
    ("jo43-extra-operand", "exit", JOIN_SETUP1, "", "", ["jf1", "jf2", "jf1"]),
    ("jo44-both-stdin", "exit", "", "", "a 1\\n", ["-", "-"]),
    ("jo45-o-trailing-comma", "exit", JOIN_SETUP1, "", "", ["-o", "0,", "jf1", "jf2"]),
    ("jo46-o-bad-spec", "exit", JOIN_SETUP1, "", "", ["-o", "1x", "jf1", "jf2"]),
    ("jo47-j-conflict", "exit", JOIN_SETUP1, "", "", ["-j", "3", "-1", "2", "jf1", "jf2"]),
    ("jo48-field-zero", "exit", JOIN_SETUP1, "", "", ["-1", "0", "jf1", "jf2"]),
    ("jo49-field-nonnum", "exit", JOIN_SETUP1, "", "", ["-1", "x", "jf1", "jf2"]),
    ("jo50-bogus-long", "exit", JOIN_SETUP1, "", "", ["--bogus", "jf1", "jf2"]),
    ("jo51-z-nul-records", "strict", "printf 'h1 h\\0a 1\\0' > jh1; printf 'h2 h\\0a X\\0' > jh2", "", "", ["-z", "--header", "jh1", "jh2"]),
]
tsort_rows = [
    ("ts01-chain", "strict", "", "", "a b\\nb c\\n", []),
    ("ts02-empty", "strict", "", "", "", []),
    ("ts03-dup-edges", "strict", "", "", "a b\\na b\\n", []),
    ("ts04-self-loop", "strict", "", "", "a a\\n", []),
    ("ts05-cycle2", "strict", "", "", "a b\\nb a\\n", []),
    ("ts06-odd-tokens", "exit", "", "", "a b c\\n", []),
    ("ts07-single-token", "exit", "", "", "a\\n", []),
    ("ts08-cycle3", "strict", "", "", "a b\\nb c\\nc a\\n", []),
    ("ts09-successor-order", "strict", "", "", "m a\\nm z\\n", []),
    ("ts10-disconnected", "strict", "", "", "a b\\nc d\\n", []),
    ("ts11-bfs-order", "strict", "", "", "r s\\nr t\\ns u\\nt v\\n", []),
    ("ts12-drain-before-loop", "strict", "", "", "z w\\na b\\nb c\\nc a\\n", []),
    ("ts13-extra-operand", "exit", "printf 'a b\\n' > tf1", "", "", ["tf1", "tf1"]),
    ("ts14-missing-file", "exit", "", "", "", ["tnosuch"]),
    ("ts15-dash-stdin", "strict", "", "", "a b\\n", ["-"]),
    ("ts16-whitespace-pairs", "strict", "", "", "  a   b \\n\\n c  d\\n", []),
    ("ts17-two-loops", "strict", "", "", "a b\\nb a\\nc d\\nd c\\n", []),
    ("ts18-dir-operand", "exit", "mkdir tdd", "", "", ["tdd"]),
    ("ts19-file-operand", "strict", "printf 'a b\\n' > tf1", "", "", ["tf1"]),
    ("ts20-unknown-short", "exit", "", "", "a b\\n", ["-q"]),
    ("ts21-help", "win", "", "", "", ["--help"]),
    ("ts22-version", "win", "", "", "", ["--version"]),
    ("ts23-cycle-with-tail", "strict", "", "", "a b\\nb c\\nc a\\nz w\\n", []),
    ("ts24-reverse-cycle", "strict", "", "", "b a\\na b\\n", []),
    ("ts25-dup-then-chain", "strict", "", "", "a b\\na b\\nb c\\n", []),
]
hostid_rows = [
    ("ho01-plain", "win", "", "", "", []),
    ("ho02-extra-operand", "exit", "", "", "", ["xyz"]),
    ("ho03-bogus-short", "exit", "", "", "", ["-Z"]),
    ("ho04-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("ho05-help", "win", "", "", "", ["--help"]),
    ("ho06-version", "win", "", "", "", ["--version"]),
    ("ho07-two-operands", "exit", "", "", "", ["a", "b"]),
    ("ho08-empty-operand", "exit", "", "", "", ["@EMPTY@"]),
    ("ho09-help-extra", "win", "", "", "", ["--help", "xyz"]),
    ("ho10-version-extra", "win", "", "", "", ["--version", "xyz"]),
    ("ho11-dash-operand", "exit", "", "", "", ["-"]),
    ("ho12-short-help", "win", "", "", "", ["-h"]),
    ("ho13-short-version", "win", "", "", "", ["-V"]),
    ("ho14-double-dash-help", "win", "", "", "", ["--", "--help"]),
    ("ho15-bogus-after-operand", "exit", "", "", "", ["xyz", "--bogus"]),
    ("ho16-numeric-operand", "exit", "", "", "", ["12345"]),
    # ho17: `--` ends options, so hostid takes the same success path as
    # ho01 — printing the machine id, a platform-bound value (win, like
    # wa04-dashdash/gr02-dashdash-self). The GNU leg cannot score it in
    # CI anyway: a fresh WSL distro lacks /etc/hostid, gethostid() falls
    # back to gethostbyname_r() and the name-resolution stall exceeds the
    # 10s timeout wrapper (g_rc=124, run 43679496077 ho01/ho17). The
    # workflow seeds /etc/hostid for oracle honesty, but the row's gate
    # is rust<->cpp parity on the `--` handling.
    ("ho17-flagish-operand", "win", "", "", "", ["--"]),
    ("ho18-path-operand", "exit", "", "", "", ["/no/such/file"]),
    ("ho19-bogus-eq", "exit", "", "", "", ["--bogus=1"]),
    ("ho20-upper-operand", "exit", "", "", "", ["HOST"]),
]
users_rows = [
    ("us01-plain", "win", "", "", "", []),
    ("us02-missing-file", "exit", "", "", "", ["unosuch123"]),
    ("us03-extra-operand", "exit", "", "", "", ["a", "b"]),
    ("us04-help", "win", "", "", "", ["--help"]),
    ("us05-version", "win", "", "", "", ["--version"]),
    ("us06-bogus-short", "exit", "", "", "", ["-Z"]),
    ("us07-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("us08-devnull-file", "exit", "", "", "", ["/dev/null"]),
    ("us09-three-operands", "exit", "", "", "", ["a", "b", "c"]),
    ("us10-help-extra", "win", "", "", "", ["--help", "x"]),
    ("us11-dash-operand", "exit", "", "", "", ["-"]),
    ("us12-empty-operand", "exit", "", "", "", ["@EMPTY@"]),
    ("us13-bogus-eq", "exit", "", "", "", ["--bogus=1"]),
    ("us14-utmp-path", "exit", "", "", "", ["/var/run/utmp"]),
    ("us15-double-dash", "exit", "", "", "", ["--", "a"]),
    ("us16-two-missing", "exit", "", "", "", ["nosuch1", "nosuch2"]),
    ("us17-short-help", "note", "", "", "", ["-h"]),
    ("us18-path-operand", "exit", "", "", "", ["/no/such/file"]),
    ("us19-bogus-then-operand", "exit", "", "", "", ["--bogus", "x"]),
    ("us20-upper-operand", "exit", "", "", "", ["UTMP"]),
]

# `uptime` (procps-ng 4.0.4, NOT coreutils). Oracle: WSL Ubuntu 24.04's
# /usr/bin/uptime, probed 2026-12-05 with `/usr/bin/env uptime` (the distro's
# /root/.atuin/bin/env shadow swallows a child's stdout, see the workaround
# note in the PR report).
#
# What is gateable and what is not:
#   * the default line, -p and -s all carry the machine's clock/boot time, so
#     their bytes differ between the Windows sides and the oracle by
#     construction -> `win` (both Windows sides must agree on rc; the text is
#     recorded, never compared).
#   * the pretty-format BOUNDARIES are oracle-owned and deterministic, but the
#     running uptime cannot be forced to a value through the harness (the
#     gate's env column is a plain K=V export; there is no fake-clock
#     channel in uptime.rs today), so they are pinned in the unit test
#     `uptime::tests::format_pretty_boundaries` against the literal procps
#     output instead of an unrunnable TSV row. Do not add a "strict" row here
#     that would really compare two live clocks.
#   * the help/version/diagnostic bodies are byte-stable. They are gated
#     strictly, which is what makes this table non-vacuous: at the time of
#     writing, up05/up06/up15/up16 still differ from the port because of the
#     open reviewer items R3 (-V prints the coreutils block instead of
#     `uptime from procps-ng 4.0.4`) and R6 (usage body indentation/blank
#     line), so these four rows are the honest red the gate should show;
#     up04/up12/up13/up14/up18 gate the diagnostic SHAPE via exit status
#     (stdout is empty both sides; stderr is not compared by the gate, see
#     gate/stderr-check.sh for the byte-level stderr pass).
uptime_rows = [
    ("up01-default", "win", "", "", "", []),
    ("up02-pretty", "win", "", "", "", ["-p"]),
    ("up03-since", "win", "", "", "", ["-s"]),
    ("up04-extra-operand", "exit", "", "", "", ["extra"]),
    ("up05-help", "strict", "", "", "", ["--help"]),
    ("up06-version", "strict", "", "", "", ["-V"]),
    ("up07-pretty-then-since", "win", "", "", "", ["-p", "-s"]),
    ("up08-since-then-pretty", "win", "", "", "", ["-s", "-p"]),
    ("up09-clumped-ps", "win", "", "", "", ["-ps"]),
    ("up10-since-then-version", "win", "", "", "", ["-sV"]),
    ("up11-prefix-longs", "win", "", "", "", ["--pre", "--si"]),
    ("up12-bogus-short", "exit", "", "", "", ["-Z"]),
    ("up13-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("up14-noarg-pretty", "exit", "", "", "", ["--pretty=1"]),
    ("up15-help-prefix", "strict", "", "", "", ["--he"]),
    ("up16-version-long", "strict", "", "", "", ["--version"]),
    ("up17-double-dash-only", "win", "", "", "", ["--"]),
    ("up18-operand-after-dd", "exit", "", "", "", ["--", "extra"]),
    ("up19-version-prefix", "strict", "", "", "", ["--ver"]),
    ("up20-help-alias-h", "strict", "", "", "", ["-h"]),
    ("up21-dash-only-operand", "exit", "", "", "", ["-"]),
    ("up22-help-after-operand", "exit", "", "", "", ["extra", "--help"]),
]
TM_CHILD3_SETUP = "printf '#!/bin/sh\\nexit 3\\n' > cmd; chmod +x cmd; export PATH=\"$PWD:$PATH\""
TM_SHEBANG_SETUP = "printf '#!/bin/sh\\nexit 3\\n' > hi.sh; chmod +x hi.sh"
TM_SHEBANG_ECHO_SETUP = "printf '#!/bin/sh\\necho hi\\n' > hi.sh; chmod +x hi.sh"
TM_SHEBANG_USR_SETUP = "printf '#!/usr/bin/sh\\nexit 4\\n' > hi.sh; chmod +x hi.sh"
TM_SHEBANG_BAD_INTERP_SETUP = "printf '#!/bin/no-such-interp-xyz\\necho never\\n' > bad.sh; chmod +x bad.sh"
TM_PRECHO_SETUP = "printf '#!/bin/echo\\n' > precho.sh; chmod +x precho.sh"
TM_PRECHON_SETUP = "printf '#!/bin/echo -n\\n' > prechon.sh; chmod +x prechon.sh"
TM_PLAIN_SETUP = "printf 'not a script\\n' > plain.txt; chmod +x plain.txt"
TM_EMPTY_SETUP = ": > empty.bin; chmod +x empty.bin"
TM_CMDSHIM_SETUP = "printf '@echo off\\r\\necho shim-cmd\\r\\n' > agent-browser.cmd; export PATH=\"$PWD:$PATH\""
timeout_rows = [
    # children resolve on both platforms natively: sleep exists as a GNU
    # external and as the winuxcmd sleep.exe; the child-status case uses a
    # PATH-prepended sh shim named `cmd` (execvp'd on GNU) while Windows
    # PATH resolution prefers cmd.exe (real cmd, same exit status).
    ("tm01-completes", "exit", "", "", "", ["10", "sleep", "0"]),
    ("tm02-child-status", "exit", TM_CHILD3_SETUP, "", "", ["10", "cmd", "/c", "exit", "3"]),
    ("tm03-times-out", "exit", "", "", "", ["1", "sleep", "30"]),
    ("tm04-preserve-timeout", "exit", "", "", "", ["--preserve-status", "1", "sleep", "30"]),
    ("tm05-preserve-normal", "exit", TM_CHILD3_SETUP, "", "", ["--preserve-status", "10", "cmd", "/c", "exit", "3"]),
    ("tm06-kill-after-fires-first", "exit", "", "", "", ["-k", "1", "1", "sleep", "30"]),
    ("tm07-signal-term", "exit", "", "", "", ["-s", "TERM", "1", "sleep", "30"]),
    ("tm08-signal-kill", "exit", "", "", "", ["-s", "KILL", "1", "sleep", "30"]),
    ("tm09-signal-numeric9", "exit", "", "", "", ["-s", "9", "1", "sleep", "30"]),
    ("tm10-signal-lowercase", "exit", "", "", "", ["-s", "kill", "1", "sleep", "30"]),
    ("tm11-signal-sigterm", "exit", "", "", "", ["-s", "SIGTERM", "1", "sleep", "30"]),
    ("tm12-signal-invalid", "exit", "", "", "", ["-s", "BOGUS", "1", "sleep", "0"]),
    ("tm13-interval-invalid", "exit", "", "", "", ["xyz", "sleep", "0"]),
    ("tm14-missing-command", "exit", "", "", "", ["5"]),
    ("tm15-no-args", "exit", "", "", "", []),
    ("tm16-not-found", "exit", "", "", "", ["10", "nosuchcmd123"]),
    ("tm17-bogus-option", "exit", "", "", "", ["--bogus", "10", "sleep", "0"]),
    ("tm18-inf", "exit", "", "", "", ["inf", "sleep", "0"]),
    ("tm19-hex", "exit", "", "", "", ["0x1", "sleep", "0"]),
    ("tm20-leading-blank", "exit", "", "", "", [" 1", "sleep", "0"]),
    ("tm21-verbose", "exit", "", "", "", ["-v", "1", "sleep", "30"]),
    ("tm22-k-bad", "exit", "", "", "", ["-k", "xyz", "10", "sleep", "0"]),
    ("tm23-foreground", "exit", "", "", "", ["--foreground", "10", "sleep", "0"]),
    ("tm24-rt-signal-35", "exit", "", "", "", ["-s", "35", "10", "sleep", "0"]),
    ("tm25-preserve-kill", "exit", "", "", "", ["--preserve-status", "-s", "KILL", "1", "sleep", "30"]),
    ("tm26-two-suffixes", "exit", "", "", "", ["1m30s", "sleep", "0"]),
    ("tm27-nan", "exit", "", "", "", ["nan", "sleep", "0"]),
    ("tm28-upper-suffix", "exit", "", "", "", ["5S", "sleep", "0"]),
    ("tm29-duration-0", "exit", "", "", "", ["0", "sleep", "0"]),
    ("tm30-negative-option", "exit", "", "", "", ["-5", "sleep", "0"]),
    # ---- #1587: non-PE child resolution (shebang / no-magic files) ----
    # A shebang script child launches through its interpreter like
    # binfmt_script.c (it used to exit 126 silently). stdout is empty on
    # both sides here, so strict gates the status byte-for-byte.
    ("tm31-shebang-exit", "strict", TM_SHEBANG_SETUP, "", "", ["5", "./hi.sh"]),
    ("tm32-shebang-echo", "strict", TM_SHEBANG_ECHO_SETUP, "", "", ["5", "./hi.sh"]),
    # a POSIX-prefix interpreter (/usr/bin/sh) resolves through the
    # shell-namespace mapper on a root host, or the leaf name on PATH
    ("tm33-shebang-posix-prefix", "strict", TM_SHEBANG_USR_SETUP, "", "", ["5", "./hi.sh"]),
    # a MISSING shebang interpreter is the kernel's ENOENT: GNU reports
    # 127 "No such file or directory" against the script operand (probed)
    ("tm34-shebang-missing-interp", "strict", TM_SHEBANG_BAD_INTERP_SETUP, "", "", ["5", "./bad.sh"]),
    # binfmt_script argv shape [interp, arg?, script]: /bin/echo prints the
    # script path — platform-spelled, so only the status gates (rc 0)
    ("tm35-shebang-echo-interp", "exit", TM_PRECHO_SETUP, "", "", ["5", "./precho.sh"]),
    ("tm36-shebang-echo-arg", "exit", TM_PRECHON_SETUP, "", "", ["5", "./prechon.sh"]),
    # a found file with no image magic and no #! is the ENOEXEC analog:
    # 126 "Exec format error" (win mode — glibc execvp would sh-fallback)
    ("tm37-nonpe-badformat", "win", TM_PLAIN_SETUP, "", "", ["5", "./plain.txt"]),
    ("tm38-nonpe-empty", "win", TM_EMPTY_SETUP, "", "", ["5", "./empty.bin"]),
    # a directory operand is EACCES: 126 "Permission denied" (probed GNU)
    ("tm39-dir-operand", "strict", "", "", "", ["5", "."]),
    # an absolute POSIX-spelled child resolves through the mapper/leaf
    ("tm40-absolute-posix-child", "exit", "", "", "", ["5", "/bin/echo", "abs-hi"]),
    # the issue's bare-name-PATH-.cmd shape: PATHEXT completion launches the
    # batch shim (win mode: GNU would sh-fallback the ENOEXEC file)
    ("tm41-bare-name-cmd-shim", "win", TM_CMDSHIM_SETUP, "", "", ["5", "agent-browser"]),
]
expand_rows = [
    ("ex01-default", "strict", "", "", "a\\tb\\n", []),
    ("ex02-t4", "strict", "", "", "a\\tb\\tc\\n", ["-t", "4"]),
    ("ex03-t4-8", "strict", "", "", "ab\\tcd\\tef\\n", ["-t", "4,8"]),
    ("ex04-t-space-list", "strict", "", "", "ab\\tcd\\tef\\n", ["-t", "4 8"]),
    ("ex05-t-repeat-slash", "strict", "", "", "ab\\tc\\td\\n", ["-t", "/4"]),
    ("ex06-t-after-last", "strict", "", "", "ab\\tc\\td\\te\\n", ["-t", "2,6,+4"]),
    ("ex07-initial", "strict", "", "", "  \\tword\\ttail\\n", ["-i"]),
    ("ex08-initial-boundary", "strict", "", "", "  \\tX\\n", ["-i", "-t", "4,8"]),
    ("ex09-obsolescent-8", "strict", "", "", "a\\tb\\n", ["-8"]),
    ("ex10-obsolescent-4-8", "strict", "", "", "ab\\tcd\\n", ["-4,8"]),
    ("ex11-t-zero", "exit", "", "", "a\\tb\\n", ["-t", "0"]),
    ("ex12-descending", "exit", "", "", "ab\\tc\\n", ["-t", "8,4"]),
    ("ex13-invalid-chars", "exit", "", "", "", ["-t", "abc"]),
    ("ex14-too-large", "exit", "", "", "a\\t\\n", ["-t", "999999999999999999999"]),
    ("ex15-slash-not-start", "exit", "", "", "", ["-t", "4/"]),
    ("ex16-slash-plus", "exit", "", "", "", ["-t", "/4,+2"]),
    ("ex17-repeat-not-last", "exit", "", "", "a\\tb\\n", ["-t", "/4,8"]),
    ("ex18-repeat-zero-ignored", "strict", "", "", "a\\tb\\n", ["-t", "/0"]),
    ("ex19-missing-file", "strict", "", "", "", ["exnosuch"]),
    ("ex20-two-files-one-missing", "strict", "printf 'a\\tb\\n' > eok", "", "", ["exnosuch", "eok"]),
    ("ex21-dir-operand", "strict", "mkdir edd", "", "", ["edd"]),
    ("ex22-unterminated", "strict", "", "", "a\\tb", ["-t", "4"]),
    ("ex23-tab-at-end", "strict", "", "", "\\t\\n", []),
    ("ex24-backspace", "strict", "", "", "ab\\tc\\b\\tz\\n", ["-t", "4"]),
    ("ex25-two-t-accumulate", "strict", "", "", "ab\\tcd\\n", ["-t", "4", "-t", "8"]),
    ("ex26-tabs-long", "strict", "", "", "ab\\tcd\\n", ["--tabs=4"]),
    ("ex27-mixed-fatal", "exit", "", "", "ab\\tcd\\n", ["-8", "-t", "4"]),
    ("ex28-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("ex29-digit-junk", "exit", "", "", "ab\\tcd\\n", ["-4x"]),
    ("ex30-minus-zero", "exit", "", "", "a\\tb\\n", ["-0"]),
]
unexpand_rows = [
    ("ue01-leading-default", "strict", "", "", "        ab\\n", []),
    ("ue02-t4", "strict", "", "", "    ab\\n", ["-t", "4"]),
    ("ue03-a-mid", "strict", "", "", "ab      cd\\n", ["-a"]),
    ("ue04-a-t4-cross", "strict", "", "", "ab    cd\\n", ["-a", "-t", "4"]),
    ("ue05-tabs-pass", "strict", "", "", "\\t x\\n", ["-a"]),
    ("ue06-obsolescent-8", "strict", "", "", "        x\\n", ["-8"]),
    ("ue07-first-only-a", "strict", "", "", "ab      cd\\n", ["-a", "--first-only"]),
    ("ue08-a-first-only", "strict", "", "", "ab      cd\\n", ["--first-only", "-a"]),
    ("ue09-past-last-stop", "strict", "", "", "ab  cd\\n", ["-a", "-t", "2,3"]),
    ("ue10-mixed-run", "strict", "", "", "a \\t b\\n", ["-a"]),
    ("ue11-trailing-flush", "strict", "", "", "ab  ", ["-a"]),
    ("ue12-t-zero", "exit", "", "", "", ["-t", "0"]),
    ("ue13-descending", "exit", "", "", "", ["-t", "8,4"]),
    ("ue14-t-t-descending", "exit", "", "", "", ["-t", "8", "-t", "4"]),
    ("ue15-pending-then-t", "strict", "", "", "a         b\\n", ["-8", "-t", "4"]),
    ("ue16-digit-comma-list", "strict", "", "", "                    ab\\n", ["-4,8,12"]),
    ("ue17-repeat-zero", "strict", "", "", "        ab\\n", ["-t", "/0"]),
    ("ue18-after-last", "strict", "", "", "a\\tb\\n", ["-t", "4,/3"]),
    ("ue19-blank-line", "strict", "", "", "\\n", ["-a"]),
    ("ue20-single-blank", "strict", "", "", "a b c\\n", ["-a", "-t", "2,4"]),
    ("ue21-finite-list", "strict", "", "", "ab  c  d  e\\n", ["-a", "-t", "2,6,+4"]),
    ("ue22-missing-file", "strict", "", "", "", ["uenosuch"]),
    ("ue23-dir-operand", "strict", "mkdir uedd", "", "", ["uedd"]),
    ("ue24-digit-junk", "exit", "", "", "", ["-4x"]),
    ("ue25-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("ue26-mid-default", "strict", "", "", "ab      cd\\n", []),
    ("ue27-digit-form-not-all", "strict", "", "", "a        b\\n", ["-4"]),
]
numfmt_rows = [
    ("nf01-to-si", "strict", "", "", "1000\\n", ["--to=si"]),
    ("nf02-to-iec", "strict", "", "", "2048\\n", ["--to=iec"]),
    ("nf03-to-iec-i", "strict", "", "", "4096\\n", ["--to=iec-i"]),
    ("nf04-from-si", "strict", "", "", "1K\\n", ["--from=si"]),
    ("nf05-from-iec", "strict", "", "", "1K\\n", ["--from=iec"]),
    ("nf06-from-iec-i", "strict", "", "", "1Ki\\n", ["--from=iec-i"]),
    ("nf07-from-auto-ki", "strict", "", "", "1Ki\\n", ["--from=auto"]),
    ("nf08-from-auto-k", "strict", "", "", "1K\\n", ["--from=auto"]),
    ("nf09-to-si-999", "strict", "", "", "999\\n", ["--to=si"]),
    ("nf10-to-si-carry", "strict", "", "", "999.95\\n", ["--to=si"]),
    ("nf11-to-si-9995", "strict", "", "", "999.5\\n", ["--to=si"]),
    ("nf12-negative", "strict", "", "", "-1500\\n", ["--to=si"]),
    ("nf13-zero", "strict", "", "", "0\\n", ["--to=si"]),
    ("nf14-from-si-plain", "strict", "", "", "5\\n", ["--from=si"]),
    ("nf15-padding", "strict", "", "", "42\\n", ["--padding=8"]),
    ("nf16-padding-negative", "strict", "", "", "42\\n", ["--padding=-8"]),
    ("nf17-padding-to", "strict", "", "", "1000\\n", ["--to=si", "--padding=8"]),
    ("nf18-padding-suffix", "strict", "", "", "1000\\n", ["--to=si", "--suffix=B", "--padding=10"]),
    ("nf19-format-width", "strict", "", "", "42\\n", ["--format", "%10f"]),
    ("nf20-format-left", "strict", "", "", "42\\n", ["--format", "%-10f"]),
    ("nf21-format-zero", "strict", "", "", "42\\n", ["--format", "%010f"]),
    ("nf22-format-precision", "strict", "", "", "42\\n", ["--format", "%.3f"]),
    ("nf23-format-literal", "strict", "", "", "42\\n", ["--format", "x%fy"]),
    ("nf24-format-dot-f", "strict", "", "", "42\\n", ["--format", "%.f"]),
    ("nf25-grouping-c-locale", "strict", "", "", "1234567\\n", ["--grouping"]),
    ("nf26-header", "strict", "", "", "size\\n1024\\n", ["--header", "--to=iec"]),
    ("nf27-header-n", "strict", "", "", "a\\nb\\n1024\\n", ["--header=2", "--to=iec"]),
    ("nf28-header-args", "strict", "", "", "", ["--header", "--to=iec", "1024"]),
    ("nf29-field-2", "strict", "", "", "a 1000 b\\n", ["--field", "2", "--to=si"]),
    ("nf30-field-range", "strict", "", "", "a 1000 2000 c\\n", ["--field", "2-3", "--to=si"]),
    ("nf31-field-open", "strict", "", "", "1000 2000\\n", ["--field", "-2", "--to=si"]),
    ("nf32-field-comma", "strict", "", "", "1 1000 3 2000 5\\n", ["--field", "2,4", "--to=si"]),
    ("nf33-delimiter", "strict", "", "", "a,1000\\n", ["-d,", "--field", "2", "--to=si"]),
    ("nf34-delimiter-empty", "strict", "", "", "a 1000\\n", ["-d", "@EMPTY@", "--field", "2", "--to=si"]),
    ("nf35-invalid-warn", "strict", "", "", "", ["--invalid=warn", "--to=si", "1000", "xyz", "2000"]),
    ("nf36-invalid-fail", "strict", "", "", "", ["--invalid=fail", "--to=si", "1000", "xyz", "2000"]),
    ("nf37-invalid-abort", "strict", "", "", "", ["--to=si", "1000", "xyz", "2000"]),
    ("nf38-round-nearest", "strict", "", "", "1.5\\n", ["--format", "%.0f", "--round=nearest"]),
    ("nf39-round-down", "strict", "", "", "1.5\\n", ["--format", "%.0f", "--round=down"]),
    ("nf40-round-towards-zero", "strict", "", "", "1.5\\n", ["--format", "%.0f", "--round=towards-zero"]),
    ("nf41-round-negative", "strict", "", "", "-1.5\\n", ["--format", "%.0f", "--round=from-zero"]),
    ("nf42-to-unit-ki", "strict", "", "", "4096\\n", ["--to-unit", "Ki"]),
    ("nf43-from-unit-ki-to-iec", "strict", "", "", "4\\n", ["--from-unit", "Ki", "--to=iec"]),
    ("nf44-18-digits", "strict", "", "", "999999999999999999\\n", []),
    ("nf45-unterminated", "strict", "", "", "1000", ["--to=si"]),
    ("nf46-debug-warning", "strict", "", "", "1000\\n", ["--debug"]),
    ("nf47-to-si-carry-10004", "strict", "", "", "1000.4\\n", ["--to=si"]),
    ("nf48-format-grouping-flag", "strict", "", "", "1234567\\n", ["--format", "%'f"]),
    ("nf49-header-zero", "exit", "", "", "1000\\n", ["--header=0", "--to=si"]),
    ("nf50-field-zero", "exit", "", "", "1000\\n", ["--field", "0"]),
    ("nf51-field-twice", "exit", "", "", "1000 2000\\n", ["--field", "1", "--field", "2"]),
    ("nf52-delimiter-multi", "exit", "", "", "a 1000\\n", ["-d", "ab"]),
    ("nf53-to-auto", "exit", "", "", "1000\\n", ["--to=auto"]),
    ("nf54-from-bad", "exit", "", "", "1K\\n", ["--from=bad"]),
    ("nf55-padding-zero", "exit", "", "", "42\\n", ["--padding=0"]),
    ("nf56-round-bad", "exit", "", "", "42\\n", ["--round=bad"]),
    ("nf57-invalid-bad", "exit", "", "", "42\\n", ["--invalid=bad"]),
    ("nf58-grouping-vs-format", "exit", "", "", "1234567\\n", ["--grouping", "--format", "%f"]),
    ("nf59-grouping-vs-to", "exit", "", "", "1234567\\n", ["--grouping", "--to=si"]),
    ("nf60-missing-i", "exit", "", "", "1K\\n", ["--from=iec-i"]),
    ("nf61-suffix-tail", "exit", "", "", "1Ki\\n", ["--from=iec"]),
    ("nf62-fraction-point", "exit", "", "", "5.\\n", []),
    ("nf63-suffix-rejected", "exit", "", "", "1K\\n", []),
    ("nf64-lowercase-k", "exit", "", "", "1k\\n", ["--from=si"]),
    ("nf65-format-no-directive", "exit", "", "", "42\\n", ["--format", "xyz"]),
    ("nf66-format-percent-s", "exit", "", "", "42\\n", ["--format", "%s"]),
    ("nf67-format-ends-percent", "exit", "", "", "42\\n", ["--format", "x%"]),
    ("nf68-format-two-directives", "exit", "", "", "42\\n", ["--format", "%f %f"]),
    ("nf69-unit-size-zero", "exit", "", "", "2\\n", ["--from-unit", "0"]),
    ("nf70-unit-size-lowercase", "exit", "", "", "2\\n", ["--from-unit", "k"]),
    ("nf71-21-digits", "exit", "", "", "999999999999999999999\\n", []),
    ("nf72-bogus-option", "exit", "", "", "", ["--bogus"]),
    ("nf73-suffix-without-from", "exit", "", "", "1K\\n", []),
    ("nf74-pad-conflicts-format", "strict", "", "", "42\\n", ["--format", "%6f", "--padding=3"]),
    # --field line reassembly keeps the original field width under
    # auto-padding (borrow-algo #1488); all probed vs GNU 9.4
    ("nf75-field-align-audit", "strict", "", "", "plain 1048576 line\\n",
     ["--field", "2", "--to=iec"]),
    ("nf76-field-align-f3", "strict", "", "", "1 2 1048576",
     ["--field", "3", "--to=iec"]),
    ("nf77-field-align-range", "strict", "", "", "x 1000000 2097152 y\\n",
     ["--field", "2-3", "--to=iec"]),
    ("nf78-field-align-narrow", "strict", "", "", "a 999999 b\\n",
     ["--field", "2", "--to=si"]),
    ("nf79-field-align-all", "strict", "", "", "1048576 2000000 3000000",
     ["--field", "-", "--to=iec"]),
    ("nf80-field-align-warn", "strict", "", "", "plain 1048576 xyz 3000000",
     ["--field", "4", "--invalid=warn", "--to=iec"]),
    ("nf81-field-align-wider", "strict", "", "", "a 1K b\\n",
     ["--field", "2", "--from=si"]),
    ("nf82-field1-nopad", "strict", "", "", "1048576 2000000\\n",
     ["--field", "1", "--to=iec"]),
    ("nf83-field-align-delimiter", "strict", "", "", "plain 1048576 line\\n",
     ["-d", " ", "--field", "2", "--to=iec"]),
    ("nf84-field-align-padding", "strict", "", "", "plain 1048576 line\\n",
     ["--padding=10", "--field", "2", "--to=iec"]),
    ("nf85-field-align-suffix", "strict", "", "", "x 1048576 y\\n",
     ["--field", "2", "--to=iec", "--suffix=B"]),
    ("nf86-field-align-format", "strict", "", "", "a 1048576 b\\n",
     ["--field", "2", "--format", "%.2f|", "--to=iec"]),
]

# ---------------------------------------------------------------------------
# wave4a (#1488): head / tail / cut / tr / od / sum / mktemp / nice.
# Line-oriented inputs go through setup files (the stdin column carries a
# single line only); random-output commands (mktemp creations, nice child
# runs) use exit/win rows so only statuses gate.
# ---------------------------------------------------------------------------

HEAD_TAIL_FILE = "printf '1\\n2\\n3\\n4\\n5\\n' > f"

# Same five lines, different bytes: hd30+ pin the -c/-n interaction, which is
# LAST-WINS in GNU head. On the `1..5` fixture both orders emit the same bytes,
# so those rows would gate nothing; here the byte and line splits differ.
HEAD_ORDER_FILE = "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f"

head_rows = [
    ("hd01-default", "strict", "", "", "abc", []),
    ("hd02-n2", "strict", HEAD_TAIL_FILE, "", "", ["-n", "2", "f"]),
    ("hd03-n-minus-2", "strict", HEAD_TAIL_FILE, "", "", ["-n", "-2", "f"]),
    ("hd04-n-plus-2", "strict", HEAD_TAIL_FILE, "", "", ["-n", "+2", "f"]),
    ("hd05-n-0", "strict", HEAD_TAIL_FILE, "", "", ["-n", "0", "f"]),
    ("hd06-n-99", "strict", HEAD_TAIL_FILE, "", "", ["-n", "99", "f"]),
    ("hd07-c2", "strict", "", "", "abcde", ["-c", "2"]),
    ("hd08-c-minus-2", "strict", "", "", "abcde", ["-c", "-2"]),
    ("hd09-c-plus-2", "strict", "", "", "abcde", ["-c", "+2"]),
    ("hd10-c-0", "strict", "", "", "abcde", ["-c", "0"]),
    ("hd11-c-1b", "strict", "", "", "abcde", ["-c", "1b"]),
    ("hd12-n-1b", "strict", HEAD_TAIL_FILE, "", "", ["-n", "1b", "f"]),
    ("hd13-v-stdin", "strict", "", "", "x", ["-v"]),
    ("hd14-q-two-files", "strict", HEAD_TAIL_FILE, "", "", ["-q", "f", "f"]),
    ("hd15-two-files", "strict", HEAD_TAIL_FILE, "", "", ["f", "f"]),
    ("hd16-v-single", "strict", HEAD_TAIL_FILE, "", "", ["-v", "f"]),
    ("hd17-missing-then-file", "strict", "printf 'b\\n' > f2", "", "",
     ["missing", "f2"]),
    ("hd18-dir-operand", "strict", "mkdir d", "", "", ["d"]),
    ("hd19-n-x", "strict", HEAD_TAIL_FILE, "", "", ["-n", "x", "f"]),
    ("hd20-c-x", "strict", "", "", "abc", ["-c", "x"]),
    ("hd21-zero-terminated", "strict", "printf 'a\\0b\\0c\\0' > f", "", "",
     ["-z", "-n", "2", "f"]),
    ("hd22-obsolescent-3", "strict", HEAD_TAIL_FILE, "", "", ["-3", "f"]),
    ("hd23-dashdash", "strict", HEAD_TAIL_FILE, "", "", ["--", "f"]),
    ("hd24-neg-zero", "strict", HEAD_TAIL_FILE, "", "", ["-n", "-0", "f"]),
    ("hd25-c-neg-zero", "strict", "", "", "ab", ["-c", "-0"]),
    ("hd26-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("hd27-mixed-stdin-last", "strict", "printf 'f1a\\nf1b\\n' > f1", "", "s",
     ["-q", "f1", "-"]),
    ("hd28-help", "strict", "", "", "", ["--help"]),
    ("hd29-version", "strict", "", "", "", ["--version"]),
    # --help/--version stop option processing where GNU does (head.c):
    # an invalid count before the help token still errors, an earlier
    # --help wins over a later bad count.
    ("hd30-cn-lines-win", "strict", HEAD_ORDER_FILE, "", "",
     ["-c", "5", "-n", "2", "f"]),
    # -c/-n are LAST-WINS (not bytes-dominates): reverse order flips the
    # mode. HEAD_ORDER_FILE is required here because on the old `1..5`
    # fixture both orders happen to emit the same bytes.
    ("hd31-nc-bytes-win", "strict", HEAD_ORDER_FILE, "", "",
     ["-n", "2", "-c", "5", "f"]),
    ("hd32-elide-sign-last", "strict", HEAD_ORDER_FILE, "", "",
     ["-n", "-2", "-c", "3", "f"]),
    ("hd33-elide-sign-last2", "strict", HEAD_ORDER_FILE, "", "",
     ["-c", "3", "-n", "-2", "f"]),
    ("hd34-invalid-before-digit", "strict", HEAD_ORDER_FILE, "", "",
     ["-n", "x", "-2", "f"]),
    ("hd35-invalid-before-bogus", "strict", HEAD_ORDER_FILE, "", "",
     ["-n", "x", "--bogus", "f"]),
    ("hd36-invalid-before-help", "strict", HEAD_ORDER_FILE, "", "",
     ["-n", "x", "--help"]),
    ("hd37-help-before-invalid", "strict", HEAD_ORDER_FILE, "", "",
     ["--help", "-n", "x"]),
    # obsolete -<count><letter[s]> spelling (head accepts the historic
    # -2c / -2bl / -2bc forms; -2x is a getopt diagnostic)
    ("hd38-obsolete-c", "strict", HEAD_ORDER_FILE, "", "", ["-2c", "f"]),
    ("hd39-obsolete-bl", "strict", HEAD_ORDER_FILE, "", "", ["-2bl", "f"]),
    ("hd40-obsolete-bc", "strict", HEAD_ORDER_FILE, "", "", ["-2bc", "f"]),
    ("hd41-obsolete-then-c", "strict", HEAD_ORDER_FILE, "", "",
     ["-2", "-c", "3", "f"]),
    ("hd42-obsolete-bad-letter", "strict", HEAD_ORDER_FILE, "", "",
     ["-2x", "f"]),
    ("hd43-obsolete-overflow", "strict", HEAD_ORDER_FILE, "", "",
     ["-99999999999999999999", "f"]),
    ("hd44-digit-not-argv1", "strict", HEAD_ORDER_FILE, "", "",
     ["f", "-2"]),
    ("hd45-qv-last-wins", "strict", HEAD_ORDER_FILE, "", "",
     ["-q", "-v", "f", "f"]),
    ("hd46-vq-last-wins", "strict", HEAD_ORDER_FILE, "", "",
     ["-v", "-q", "f", "f"]),
    ("hd47-count-overflow", "strict", HEAD_ORDER_FILE, "", "",
     ["-n", "18446744073709551616", "f"]),
    ("hd48-suffix-K", "strict", HEAD_ORDER_FILE, "", "", ["-n", "K", "f"]),
    # a trailing blank inside the count operand is rejected by xstrtol
    ("hd49-trailing-space", "strict", HEAD_ORDER_FILE, "", "",
     ["-n", "3 ", "f"]),
    ("hd50-elide-incomplete-line", "strict", "printf 'a\\nb' > f", "", "",
     ["-n", "-1", "f"]),
    ("hd51-elide-incomplete-lines", "strict", "printf 'l1\\nl2\\nl3\\nl4' > f",
     "", "", ["-n", "-2", "f"]),
    ("hd52-c-elide-short", "strict", "", "", "abc", ["-c", "-4"]),
    ("hd53-c-dev-zero", "strict", "", "", "", ["-c", "8", "/dev/zero"]),
    ("hd54-wildcard", "win",
     "printf 'line1\\nline2\\nline3\\n' > file1.txt; "
     "printf 'line4\\nline5\\nline6\\n' > file2.txt; "
     "printf 'log1\\nlog2\\n' > other.log", "", "", ["-n", "1", "*.txt"]),
    ("hd55-c-elide-off-max", "strict", "", "", "",
     ["-c", "-18446744073709551615"]),
    ("hd56-z-elide-incomplete", "strict", "printf 'a\\0b' > f", "", "",
     ["-z", "-n", "-1", "f"]),
    ("hd57-n-elide-only-fragment", "strict", "printf 'a' > f", "", "",
     ["-n", "-1", "f"]),
]

tail_rows = [
    ("tl01-default", "strict", "", "", "abc", []),
    ("tl02-n2", "strict", HEAD_TAIL_FILE, "", "", ["-n", "2", "f"]),
    ("tl03-n-minus-2", "strict", HEAD_TAIL_FILE, "", "", ["-n", "-2", "f"]),
    ("tl04-n-plus-2", "strict", HEAD_TAIL_FILE, "", "", ["-n", "+2", "f"]),
    ("tl05-n-plus-0", "strict", HEAD_TAIL_FILE, "", "", ["-n", "+0", "f"]),
    ("tl06-n-minus-0", "strict", HEAD_TAIL_FILE, "", "", ["-n", "-0", "f"]),
    ("tl07-n-0", "strict", HEAD_TAIL_FILE, "", "", ["-n", "0", "f"]),
    ("tl08-c2", "strict", "", "", "abcde", ["-c", "2"]),
    ("tl09-c-plus-2", "strict", "", "", "abcde", ["-c", "+2"]),
    ("tl10-c-minus-0", "strict", "", "", "abcde", ["-c", "-0"]),
    ("tl11-c-plus-0", "strict", "", "", "abcde", ["-c", "+0"]),
    ("tl12-c-plus-99", "strict", "", "", "ab", ["-c", "+99"]),
    ("tl13-two-files", "strict", HEAD_TAIL_FILE, "", "", ["f", "f"]),
    ("tl14-q-two-files", "strict", HEAD_TAIL_FILE, "", "", ["-q", "f", "f"]),
    ("tl15-v-single", "strict", HEAD_TAIL_FILE, "", "", ["-v", "f"]),
    ("tl16-v-dash", "strict", "", "", "x", ["-v", "-"]),
    ("tl17-missing-mixed", "strict", "printf '1\\n2\\n3\\n' > f1; printf '4\\n5\\n' > f2", "", "",
     ["f1", "missing", "f2"]),
    ("tl18-dir-operand", "strict", "mkdir d", "", "", ["d"]),
    ("tl19-n-x", "strict", HEAD_TAIL_FILE, "", "", ["-n", "x", "f"]),
    ("tl20-zero-terminated", "strict", "printf 'a\\0b\\0c\\0' > f", "", "",
     ["-z", "-n", "2", "f"]),
    ("tl21-obsolescent-2", "strict", HEAD_TAIL_FILE, "", "", ["-2", "f"]),
    ("tl22-single-line", "strict", "", "", "onlyone", []),
    ("tl23-n-plus-1", "strict", HEAD_TAIL_FILE, "", "", ["-n", "+1", "f"]),
    ("tl24-c-1b", "strict", "printf 'abcdefghij' > f", "", "", ["-c", "1b", "f"]),
    ("tl25-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("tl26-help", "strict", "", "", "", ["--help"]),
    ("tl27-version", "strict", "", "", "", ["--version"]),
    # follow mode (#1488 tail-follow lane): rows that TERMINATE on their
    # own — a dead --pid (2147483647: ESRCH on Linux, no such process on
    # Windows) ends the follow after one re-read, "no files remaining" and
    # option errors end it before. The live scenarios (append, truncate,
    # rotate, --retry, headers) are gate/wire/tail-follow.sh.
    ("tl28-f-pid-dead", "strict", HEAD_TAIL_FILE, "", "", ["-f", "--pid=2147483647", "f"]),
    ("tl29-f-pid-dead-two", "strict", "printf 'a\\nb\\n' > f; printf 'x\\n' > g", "", "",
     ["-f", "--pid=2147483647", "f", "g"]),
    ("tl30-f-missing-no-files", "strict", "", "", "", ["-f", "missing"]),
    ("tl31-f-missing-plus-file", "strict", HEAD_TAIL_FILE, "", "",
     ["-f", "--pid=2147483647", "missing", "f"]),
    ("tl32-F-missing-plus-file", "strict", HEAD_TAIL_FILE, "", "",
     ["-F", "--pid=2147483647", "missing", "f"]),
    ("tl33-F-missing-only", "strict", "", "", "", ["-F", "--pid=2147483647", "missing"]),
    ("tl34-follow-name-missing-plus-file", "strict", HEAD_TAIL_FILE, "", "",
     ["--follow=name", "--pid=2147483647", "missing", "f"]),
    ("tl35-f-retry-descriptor", "strict", HEAD_TAIL_FILE, "", "",
     ["-f", "--retry", "--pid=2147483647", "missing", "f"]),
    ("tl36-retry-without-follow", "strict", HEAD_TAIL_FILE, "", "", ["--retry", "f"]),
    ("tl37-pid-without-follow", "strict", HEAD_TAIL_FILE, "", "", ["--pid=5", "f"]),
    ("tl38-f-dir", "strict", "mkdir d", "", "", ["-f", "--pid=2147483647", "d"]),
    ("tl39-F-dir-plus-file", "strict", "mkdir d; " + HEAD_TAIL_FILE, "", "",
     ["-F", "--pid=2147483647", "d", "f"]),
    ("tl40-f-dir-plus-file", "strict", "mkdir d; " + HEAD_TAIL_FILE, "", "",
     ["-f", "--pid=2147483647", "d", "f"]),
    ("tl41-F-dash", "strict", "", "", "x", ["-F", "-"]),
    ("tl42-follow-name-dash", "strict", HEAD_TAIL_FILE, "", "x", ["--follow=name", "f", "-"]),
    ("tl43-f-stdin-file", "strict", "", "", "stdin-bytes", ["-f", "--pid=2147483647"]),
    ("tl44-f-stdin-dash-file", "strict", "", "", "stdin-bytes", ["-f", "--pid=2147483647", "-"]),
    ("tl45-f-v-single", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-v", "--pid=2147483647", "f"]),
    ("tl46-f-q-two", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-q", "--pid=2147483647", "f", "f"]),
    ("tl47-f-n-plus-2", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-n", "+2", "--pid=2147483647", "f"]),
    ("tl48-f-c-plus-2", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-c", "+2", "--pid=2147483647", "f"]),
    ("tl49-f-c-plus-99-truncated", "strict", HEAD_TAIL_FILE, "", "",
     ["-f", "-c", "+99", "--pid=2147483647", "f"]),
    ("tl50-f-n-0", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-n", "0", "--pid=2147483647", "f"]),
    ("tl51-n-0-missing-no-open", "strict", "", "", "", ["-n", "0", "missing"]),
    ("tl52-f-n-0-missing", "strict", "", "", "", ["-f", "-n", "0", "--pid=2147483647", "missing"]),
    ("tl53-follow-bogus", "strict", HEAD_TAIL_FILE, "", "", ["--follow=bogus", "f"]),
    ("tl54-follow-empty-ambiguous", "strict", HEAD_TAIL_FILE, "", "", ["--follow=", "f"]),
    ("tl55-follow-abbrev-n", "strict", HEAD_TAIL_FILE, "", "", ["--follow=n", "--pid=2147483647", "f"]),
    ("tl56-follow-abbrev-d", "strict", HEAD_TAIL_FILE, "", "", ["--follow=d", "--pid=2147483647", "f"]),
    ("tl57-follow-bare-no-value", "strict", HEAD_TAIL_FILE, "", "", ["--follow", "--pid=2147483647", "f"]),
    ("tl58-s-invalid", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-s", "x", "f"]),
    ("tl59-s-negative", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-s", "-1", "f"]),
    ("tl60-s-nan", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-s", "nan", "f"]),
    ("tl61-s-hex", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-s", "0x1", "--pid=2147483647", "f"]),
    ("tl62-s-fraction", "strict", HEAD_TAIL_FILE, "", "", ["-f", "-s", "0.1", "--pid=2147483647", "f"]),
    ("tl63-pid-invalid", "strict", HEAD_TAIL_FILE, "", "", ["-f", "--pid=x", "f"]),
    ("tl64-pid-negative", "strict", HEAD_TAIL_FILE, "", "", ["-f", "--pid=-1", "f"]),
    ("tl65-pid-overflow", "strict", HEAD_TAIL_FILE, "", "", ["-f", "--pid=99999999999", "f"]),
    ("tl66-pid-zero-then-dead", "strict", HEAD_TAIL_FILE, "", "",
     ["-f", "--pid=0", "--pid=2147483647", "f"]),
    ("tl67-max-unchanged-invalid", "strict", HEAD_TAIL_FILE, "", "",
     ["-f", "--max-unchanged-stats=x", "f"]),
    ("tl68-max-unchanged-ok", "strict", HEAD_TAIL_FILE, "", "",
     ["-F", "--max-unchanged-stats=3", "--pid=2147483647", "f"]),
    ("tl69-F-then-f-warns", "strict", HEAD_TAIL_FILE, "", "", ["-F", "-f", "--pid=2147483647", "f"]),
    ("tl70-f-zero-terminated", "strict", "printf 'a\\0b\\0c\\0' > f", "", "",
     ["-z", "-n", "2", "-f", "--pid=2147483647", "f"]),
    ("tl71-partial-last-line", "strict", "printf 'a\\nb' > p", "", "", ["-n", "1", "p"]),
    ("tl72-dir-header-no-follow", "strict", "mkdir d; " + HEAD_TAIL_FILE, "", "", ["d", "f"]),
    # WP-I option-order pins (#1811). The TSV carried these rows without
    # the generator (that lane edited the TSV directly); backfilled here
    # so regenerating the table is lossless.
    ("tl73-cn-lines-win", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-c", "5", "-n", "1", "f"]),
    ("tl74-nc-bytes-win", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "1", "-c", "5", "f"]),
    ("tl75-nc-lines-win", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "2", "-c", "3", "f"]),
    ("tl76-cn-lines-win2", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-c", "3", "-n", "2", "f"]),
    ("tl77-fromstart-sticky", "strict", "printf 'abcdefg' > b", "", "", ["-n", "+3", "-c", "2", "b"]),
    ("tl78-fromstart-then-lines", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-c", "+3", "-n", "2", "f"]),
    ("tl79-plus-sticky-clear", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "+2", "-n", "1", "f"]),
    ("tl80-n1-then-plus2", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "1", "-n", "+2", "f"]),
    ("tl81-obsolete-c", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "", ["-3c", "f"]),
    ("tl82-obsolete-b", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "", ["-3b", "f"]),
    ("tl83-obsolete-l", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "", ["-3l", "f"]),
    ("tl84-obsolete-dashdash", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "--", "f"]),
    ("tl85-obsolete-plus", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "", ["+2", "f"]),
    ("tl86-invalid-context", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "-c", "3", "f"]),
    ("tl87-invalid-context2", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f; printf 'x\\n' > g", "", "",
     ["-5", "f", "g"]),
    ("tl88-obsolete-overflow", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-99999999999999999999", "f"]),
    ("tl89-obsolete-scale-overflow", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-9999999999999999999b", "f"]),
    ("tl90-count-eoverflow", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "9999999999999999999b", "f"]),
    ("tl91-count-max-ok", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-c", "18446744073709551615", "f"]),
    ("tl92-count-overflow", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-c", "18446744073709551616", "f"]),
    ("tl93-invalid-before-help", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "x", "--help"]),
    ("tl94-help-before-invalid", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["--help", "-n", "x"]),
    ("tl95-invalid-before-digit", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "x", "-2", "f"]),
    ("tl96-invalid-before-bogus", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "x", "--bogus", "f"]),
    ("tl97-pid-order-first", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["--pid=x", "-n", "1", "f"]),
    ("tl98-lines-before-pid", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "x", "--pid=1", "f"]),
    ("tl99-qv-last-wins", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-q", "-v", "f", "f"]),
    ("tl100-vq-last-wins", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-v", "-q", "f", "f"]),
    # 1.x follow-diagnostic extensions retired: coreutils 9.4
    # tail.c:237 long_options[] has neither --debug nor --use-polling
    # (probed WSL 9.4: unrecognized option, rc 1).
    ("tl101-debug-retired", "strict", HEAD_TAIL_FILE, "", "", ["--debug", "-n", "1", "f"]),
    ("tl102-use-polling-retired", "strict", HEAD_TAIL_FILE, "", "",
     ["--use-polling", "-n", "1", "f"]),
    # follow mode is ASSIGNED in argv order (tail.c:2185-2193): -F sets
    # name+retry, a later --follow=descriptor re-selects descriptor.
    ("tl103-F-then-follow-descriptor", "strict", HEAD_TAIL_FILE, "", "",
     ["-F", "--follow=descriptor", "--pid=2147483647", "f"]),
    ("tl104-follow-descriptor-then-F", "strict", HEAD_TAIL_FILE, "", "",
     ["--follow=descriptor", "-F", "--pid=2147483647", "f"]),
    # descriptor-mode --retry on a file that never appears: GNU keeps the
    # initial-open failure as the run status (tail.c main's `ok`).
    ("tl105-f-retry-missing-only", "strict", "", "", "",
     ["-f", "--retry", "--pid=2147483647", "missing"]),
    # GNU tail never globs: '*.txt' stays a literal operand and fails
    # with cannot-open (probed WSL 9.4, p-tail-glob.sh).
    ("tl106-wildcard-literal", "strict",
     "printf 'l1\\nl2\\nl3\\n' > file1.txt; printf 'l4\\nl5\\nl6\\n' > file2.txt",
     "LC_ALL=C", "", ["-n", "1", "*.txt"]),
    ("tl107-obsolete-leading-count", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "f"]),
    ("tl108-invalid-context-lines-separated", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "-n", "3", "f"]),
    ("tl109-invalid-context-bytes-attached", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "-c3", "f"]),
    ("tl110-invalid-context-lines-long", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "--lines=3", "f"]),
    ("tl111-invalid-context-unit-then-option", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5c", "-q", "f"]),
    ("tl112-invalid-context-help", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "--help", "f"]),
    ("tl113-obsolete-leading-c", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5c", "f"]),
    ("tl114-modern-counts-legal", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-n", "5", "-c", "3", "f"]),
    ("tl115-invalid-context-version", "strict", "printf 'h1\\nh2\\nh3\\nh4\\nh5\\n' > f", "", "",
     ["-5", "--version", "f"]),
]

cut_rows = [
    ("ct01-f2", "strict", "", "", "1:2:3:4:5", ["-d", ":", "-f", "2"]),
    ("ct02-f1-3", "strict", "", "", "1:2:3:4:5", ["-d", ":", "-f", "1,3"]),
    ("ct03-f3-open", "strict", "", "", "1:2:3:4:5", ["-d", ":", "-f", "3-"]),
    ("ct04-f-to-3", "strict", "", "", "1:2:3:4:5", ["-d", ":", "-f", "-3"]),
    ("ct05-f2-4", "strict", "", "", "1:2:3:4:5", ["-d", ":", "-f", "2-4"]),
    ("ct06-f-dup", "strict", "", "", "1:2:3", ["-d", ":", "-f", "2,2,2"]),
    ("ct07-c2", "strict", "", "", "abcde", ["-c", "2"]),
    ("ct08-c2-4", "strict", "", "", "abcde", ["-c", "2-4"]),
    ("ct09-c2-open", "strict", "", "", "abcde", ["-c", "2-"]),
    ("ct10-c-to-3", "strict", "", "", "abcde", ["-c", "-3"]),
    ("ct11-c-past-end", "strict", "", "", "abc", ["-c", "99"]),
    ("ct12-b-sparse", "strict", "", "", "abcdef", ["-b", "2,5"]),
    ("ct13-tab-field", "strict", "printf 'a\\tb\\tc\\n' > f", "", "", ["-f", "2", "f"]),
    ("ct14-nodelim", "strict", "", "", "abc", ["-f", "2"]),
    ("ct15-nodelim-s", "strict", "", "", "abc", ["-f", "2", "-s"]),
    ("ct16-mixed-s", "strict", "printf 'a:b\\nx\\ny:z\\n' > f", "", "",
     ["-d", ":", "-f", "2", "-s", "f"]),
    ("ct17-complement-f", "strict", "", "", "a:b:c", ["-d", ":", "-f", "1,3", "--complement"]),
    ("ct18-complement-c", "strict", "", "", "abcdef", ["-c", "2-3", "--complement"]),
    ("ct19-outdelim", "strict", "", "", "a:b:c", ["-d", ":", "-f", "1-2", "--output-delimiter=XY"]),
    ("ct20-nul-delimiter", "strict", "printf 'a\\0b\\0c\\n' > f", "", "",
     ["-d", "", "-f", "2", "f"]),
    ("ct21-d-multibyte", "strict", "", "", "abc", ["-d", "ab", "-f", "1"]),
    ("ct22-f0", "strict", "", "", "1:2", ["-d", ":", "-f", "0"]),
    ("ct23-decreasing", "strict", "", "", "1:2", ["-d", ":", "-f", "2-1"]),
    ("ct24-n-ignored", "strict", "", "", "ab", ["-n", "-c", "1"]),
    ("ct25-list-space", "strict", "", "", "abc", ["-c", "1 3"]),
    ("ct26-two-lists", "strict", "", "", "a", ["-f", "1", "-c", "1"]),
    ("ct27-no-list", "strict", "", "", "a", ["-d", ":"]),
    ("ct28-zero-terminated", "strict", "printf 'a:b\\0c:d\\0' > f", "", "",
     ["-d", ":", "-f", "1", "-z", "f"]),
    ("ct29-missing-file", "strict", "", "", "", ["-c", "1", "nosuch"]),
    ("ct30-bytes-utf8", "strict", "", "", "\u00fcnxc", ["-b", "2"]),
    ("ct31-overlap", "strict", "", "", "a:b", ["-c", "1-2,1"]),
    ("ct32-help", "win", "", "", "", ["--help"]),
    ("ct33-version", "win", "", "", "", ["--version"]),

    # wave-W2 wire (#1488): shapes the wired product must keep byte-exact —
    # multi/empty output delimiters, list diagnostics, -s/--complement
    # combinations, an unterminated -z tail.
    ("ct34-outdelim-multi", "strict", "", "", "a:b:c",
     ["-d", ":", "-f", "1-2", "--output-delimiter=XY"]),
    ("ct35-outdelim-empty", "strict", "", "", "a:b:c",
     ["-d", ":", "-f", "1,3", "--output-delimiter="]),
    ("ct36-bad-list-x", "strict", "", "", "abc", ["-f", "3x"]),
    ("ct37-list-bare-dash", "strict", "", "", "abc", ["-f", "-"]),
    ("ct38-delim-multichar", "strict", "", "", "a:b", ["-d", "ab", "-f", "1"]),
    ("ct39-s-on-bytes", "strict", "", "", "abc", ["-s", "-c", "1"]),
    ("ct40-both-lists", "strict", "", "", "abc", ["-b", "1", "-c", "1"]),
    ("ct41-z-unterminated", "strict", "printf 'a:b\\0c:d' > zt", "", "",
     ["-z", "-d", ":", "-f", "2", "zt"]),
    ("ct42-f-past-end", "strict", "", "", "a:b", ["-d", ":", "-f", "5"]),
    ("ct43-complement-delim", "strict", "", "", "a:b:c",
     ["-d", ":", "-f", "1,2", "--complement"]),
    ("ct44-trailing-delim", "strict", "", "", "a:b:", ["-d", ":", "-f", "2"]),
    ("ct45-open-start-complement", "strict", "", "", "a:b:c",
     ["-d", ":", "-f", "-2", "--complement"]),
    # -z with -d '' : field delimiter == record delimiter (cut.c
    # cut_fields; #1511) — the whole input is one record.
    ("ct46-zero-empty-delim", "strict", "printf 'a\\0b\\0c\\0' > zn", "", "",
     ["-z", "-d", "", "-f", "2", "zn"]),
    ("ct47-zero-empty-delim-complement", "strict",
     "printf 'a\\0b\\0c\\0' > zn", "", "",
     ["-z", "--complement", "-d", "", "-f", "2", "zn"]),
    ("ct48-zero-empty-delim-suppress", "strict", "printf 'abc' > plain", "", "",
     ["-z", "-s", "-d", "", "-f", "1", "plain"]),
]

tr_rows = [
    ("tr01-lower-upper", "strict", "", "", "hello", ["a-z", "A-Z"]),
    ("tr02-upper-lower", "strict", "", "", "HELLO", ["A-Z", "a-z"]),
    ("tr03-delete", "strict", "", "", "hello world", ["-d", "l"]),
    ("tr04-squeeze-one", "strict", "", "", "aaabbb", ["-s", "a"]),
    ("tr05-squeeze-two", "strict", "", "", "aabbcc", ["-s", "ab"]),
    ("tr06-delete-complement", "strict", "", "", "abcabc", ["-dc", "a"]),
    ("tr07-complement-translate", "strict", "", "", "abc", ["-c", "a", "x"]),
    ("tr08-complement-squeeze", "strict", "", "", "abc", ["-cs", "a", "xy"]),
    ("tr09-truncate", "strict", "", "", "abc", ["-t", "abc", "xy"]),
    ("tr10-truncate-single", "strict", "", "", "aaa", ["-t", "a", "x"]),
    ("tr11-repeat", "strict", "", "", "abc", ["a", "[b*3]"]),
    ("tr12-repeat-fill", "strict", "", "", "abcde", ["[a-c]", "[x*]"]),
    ("tr13-repeat-zero", "strict", "", "", "abcd", ["a", "[b*0]"]),
    ("tr14-repeat-octal", "strict", "", "", "abc", ["a", "[b*04]"]),
    ("tr15-classes", "strict", "", "", "hello", ["[:lower:]", "[:upper:]"]),
    ("tr16-class-delete", "strict", "", "", "a1b2", ["-d", "[:digit:]"]),
    ("tr17-blank-class", "strict", "", "", "a b c", ["[:blank:]", "_"]),
    ("tr18-alpha-digit-set1", "strict", "", "", "abc", ["[:alpha:][:digit:]", "aXY"]),
    ("tr19-equivalence", "strict", "", "", "ab", ["[=a=]", "X"]),
    ("tr20-backslash-escape", "strict", "", "", "a\\b", ["\\\\", "-"]),
    ("tr21-octal-escape", "strict", "", "", "aAb", ["\\101", "Z"]),
    ("tr22-bad-class", "strict", "", "", "abc", ["[:bogus:]", "X"]),
    ("tr23-bad-repeat", "strict", "", "", "abc", ["[a*b]", "X"]),
    ("tr24-class-set2", "strict", "", "", "ABC", ["a-z", "[:digit:]"]),
    ("tr25-misaligned", "strict", "", "", "ab", ["a-z", "[:upper:]"]),
    ("tr26-one-operand", "strict", "", "", "a", ["a"]),
    ("tr27-no-operand", "strict", "", "", "a", []),
    ("tr28-complement-last", "strict", "", "", "abcde", ["-c", "a", "xyz"]),
    ("tr29-delete-squeeze", "strict", "", "", "ab", ["-ds", "a", "b"]),
    ("tr30-delete-squeeze-1op", "strict", "", "", "a", ["-ds", "a"]),
    ("tr31-bracket-range", "strict", "", "", "abc", ["[a-c]", "[B-D]"]),
    ("tr32-unknown-escape", "strict", "", "", "z", ["\\z", "X"]),
    ("tr33-d-without-s-2ops", "strict", "", "", "ab", ["-d", "a", "b"]),
    ("tr34-plain-range", "strict", "", "", "abcd", ["a-d", "1234"]),
    ("tr35-range-partial", "strict", "", "", "a[b", ["a-", "XY"]),
    ("tr36-help", "win", "", "", "", ["--help"]),
    ("tr37-version", "win", "", "", "", ["--version"]),

    # wave-W2 wire (#1488): -A is GNU's undocumented no-op (the library
    # rejected it before the wire), plus the clustered/complement forms the
    # wired body must keep byte-exact.
    ("tr38-undocumented-A", "strict", "", "", "abc", ["-A", "a-z", "A-Z"]),
    ("tr39-C-complement", "strict", "", "", "abc", ["-C", "a", "x"]),
    ("tr40-squeeze-space", "strict", "", "", "a  b   c", ["-s", " "]),
    ("tr41-cd-digit", "strict", "", "", "a1b2", ["-cd", "[:digit:]"]),
    ("tr42-ds-two-sets", "strict", "", "", "aabb", ["-ds", "a", "b"]),
    ("tr43-range-lower", "strict", "", "", "HELLO", ["A-Z", "a-z"]),
    ("tr44-nested-class", "strict", "", "", "a1b2", ["[[:digit:]]", "x"]),
    ("tr45-truncate-short", "strict", "", "", "abcd", ["-t", "abcd", "xy"]),
    # tr.c validate(): [=c=] in string2 while translating is fatal.
    ("tr46-equiv-string2", "strict", "", "", "aba", ["a", "[=a=]"]),
]

od_rows = [
    ("od01-default", "strict", "", "", "abc", []),
    ("od02-char", "strict", "", "", "abc", ["-c"]),
    ("od03-an-c", "strict", "", "", "abc", ["-An", "-c"]),
    ("od04-tx1", "strict", "", "", "abc", ["-An", "-tx1"]),
    ("od05-tx4-partial", "strict", "", "", "abc", ["-An", "-tx4"]),
    ("od06-td1-signed", "strict", "", "", "a", ["-An", "-td1"]),
    ("od07-tu1", "strict", "", "", "a", ["-An", "-tu1"]),
    ("od08-td2", "strict", "", "", "hi", ["-An", "-td2"]),
    ("od09-to2", "strict", "", "", "hi", ["-An", "-to2"]),
    ("od10-tx2", "strict", "", "", "hi", ["-An", "-tx2"]),
    ("od11-tf4", "strict", "", "", "abc", ["-An", "-f"]),
    ("od12-named", "strict", "", "", "abc", ["-An", "-a"]),
    ("od13-octal-bytes", "strict", "", "", "abc", ["-An", "-b"]),
    ("od14-A-d", "strict", "", "", "abc", ["-A", "d"]),
    ("od15-A-x", "strict", "", "", "abc", ["-A", "x"]),
    ("od16-A-n", "strict", "", "", "abc", ["-A", "n"]),
    ("od17-v-dump", "strict", "", "", "abcabc", ["-v", "-An", "-c"]),
    ("od18-N-limit", "strict", "", "", "abc", ["-An", "-N", "2", "-c"]),
    ("od19-j-skip", "strict", "", "", "abcd", ["-An", "-j", "2", "-c"]),
    ("od20-w4", "strict", "", "", "abc", ["-An", "-w4", "-c"]),
    ("od21-dup-star", "strict", "", "", "aaaaaaaaaaaaaaaa", ["-An", "-c"]),
    ("od22-empty-input", "strict", "", "", "", []),
    ("od23-N-zero", "strict", "", "", "abc", ["-N", "0"]),
    ("od24-j-past-end", "strict", "", "", "abc", ["-j", "99"]),
    ("od25-x1z", "strict", "", "", "abc", ["-t", "x1z"]),
    ("od26-two-files", "strict", "printf 'abc' > f1; printf 'def' > f2", "", "",
     ["-An", "-c", "f1", "f2"]),
    ("od27-classic-d", "strict", "", "", "hi", ["-An", "-d"]),
    ("od28-bad-type", "strict", "", "", "abc", ["-t", "x1zq"]),
    ("od29-endian-big", "strict", "", "", "hi", ["--endian=big", "-An", "-td2"]),
    ("od30-td8", "strict", "", "", "abcdefgh", ["-An", "-td8"]),
    ("od31-c-b-multi", "strict", "", "", "abc", ["-c", "-b"]),
    ("od32-width3-hex", "strict", "", "", "abcde", ["-An", "-w3", "-tx1"]),
    ("od33-long-forms", "strict", "", "", "abc", ["--format=o2", "--address-radix=d"]),
    ("od34-dir-operand", "strict", "mkdir d", "", "", ["-An", "-c", "d"]),
    ("od35-help", "win", "", "", "", ["--help"]),
    ("od36-version", "win", "", "", "", ["--version"]),

    # wave-W2 wire (#1488): -j/-N print addresses in the combined input's
    # coordinate space, plus the -S/--strings and old-style operand forms
    # the 1.x body carried (od.c dump_strings / parse_old_offset).
    ("od37-j-address", "strict", "", "", "abcd", ["-j", "2", "-c"]),
    ("od38-N-address", "strict", "", "", "abcd", ["-N", "2", "-c"]),
    ("od39-strings", "strict", "printf 'xxhello\\0world\\n' > s1", "", "",
     ["-An", "-S5", "s1"]),
    ("od40-strings-address", "strict", "printf 'xxhello\\0' > s2", "", "",
     ["-S5", "s2"]),
    ("od41-strings-type-conflict", "strict", "", "", "abc", ["-S5", "-tx1"]),
    ("od42-trad-offset", "strict", "", "", "abcdef", ["--traditional", "2"]),
    ("od43-trad-label", "strict", "", "", "abcdef",
     ["--traditional", "2", "3"]),
    ("od44-trad-label-an", "strict", "", "", "abcdef",
     ["-An", "--traditional", "2", "16"]),
    ("od45-strings-N", "strict", "printf 'hello\\0wo' > s3", "", "",
     ["-An", "-S3", "-N8", "s3"]),
    ("od46-trad-file-offset", "strict", "printf 'abcdefghij' > g1", "", "",
     ["g1", "2"]),
    ("od47-trad-two-files", "strict",
     "printf 'abc' > g1; printf 'def' > g2", "", "",
     ["--traditional", "g1", "g2"]),
    ("od48-strings-default", "strict", "printf 'xxhello\\0' > s4", "", "",
     ["--strings", "s4"]),
    ("od49-strings-invalid", "strict", "", "", "x", ["-Sabc"]),
    # od.c main(): every operand failing to open skips dump() entirely.
    ("od50-missing-file", "strict", "", "", "", ["nosuch"]),
    # obsolescent CASE_OLD_ARG letters and the multi-spec pad/order rules
    # (differential regressions 79/80); the `z` trailer belongs to the spec
    # it is spelled on.
    ("od51-legacy-letters", "strict", "printf 'abcdefgh' > g5", "", "",
     ["-D", "-e", "-H", "-O", "g5"]),
    ("od52-legacy-cluster", "strict", "printf 'abcdefgh' > g5", "", "",
     ["-bc", "g5"]),
    ("od53-spec-order", "strict", "printf 'ab' > g6", "", "",
     ["-t", "x1", "-b", "g6"]),
    ("od54-z-per-type", "strict", "printf 'ab' > g6", "", "",
     ["-tx1z", "-to1", "g6"]),
    ("od55-multi-pad", "strict", "printf 'abcd' > g6", "", "",
     ["-An", "-t", "x1", "-t", "o1", "g6"]),
    ("od56-named-char", "strict", "printf 'ab' > g6", "", "",
     ["-a", "-c", "g6"]),
]

sum_rows = [
    ("sm01-default-file", "strict", "printf 'abcdef' > f", "", "", ["f"]),
    ("sm02-r-file", "strict", "printf 'abcdef' > f", "", "", ["-r", "f"]),
    ("sm03-s-file", "strict", "printf 'abcdef' > f", "", "", ["-s", "f"]),
    ("sm04-empty", "strict", ": > e", "", "", ["e"]),
    ("sm05-s-empty", "strict", ": > e", "", "", ["-s", "e"]),
    ("sm06-stdin", "strict", "", "", "abc", []),
    ("sm07-s-stdin", "strict", "", "", "abc", ["-s"]),
    ("sm08-dash-stdin", "strict", "", "", "ab", ["-"]),
    ("sm09-two-files", "strict", "printf 'abc' > f1; printf 'ab' > f2", "", "",
     ["f1", "f2"]),
    ("sm10-missing", "strict", "", "", "", ["nosuch"]),
    ("sm11-missing-mixed", "strict", "printf 'abc' > f1", "", "", ["nosuch", "f1"]),
    ("sm12-bsd-blocks", "strict",
     "printf '%s' 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' > f", "", "", ["f"]),
    ("sm13-sysv-blocks", "strict",
     "printf '%s' 'aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa' > f", "", "", ["-s", "f"]),
    ("sm14-sysv-1500", "strict",
     "printf '%s' 'bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb' > f", "", "", ["-s", "f"]),
    ("sm15-both-flags", "strict", "", "", "abc", ["-r", "-s"]),
    ("sm16-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("sm17-dir-operand", "strict", "mkdir d", "", "", ["d"]),
    ("sm18-help", "win", "", "", "", ["--help"]),
    ("sm19-version", "win", "", "", "", ["--version"]),
    ("sm20-newlines", "strict", "printf '1\\n2\\n3\\n4\\n5\\n' > f", "", "", ["f"]),

    # wave-W2 wire (#1488): clustered algorithm flags keep GNU's
    # last-one-wins, the SysV path past one 512-byte block, and the
    # stdin/multi-operand shapes the wired body must keep byte-exact.
    ("sm21-clustered-rs", "strict", "printf 'abcdef' > f", "", "", ["-rs", "f"]),
    ("sm22-clustered-sr", "strict", "printf 'abcdef' > f", "", "", ["-sr", "f"]),
    ("sm23-sysv-700", "strict",
     "i=0; while [ $i -lt 70 ]; do printf 'abcdefghij'; i=$((i+1)); done > f; :",
     "", "", ["-s", "f"]),
    ("sm24-two-dash-stdin", "strict", "", "", "ab", ["-", "-"]),
    ("sm25-sysv-dir", "strict", "mkdir d", "", "", ["-s", "d"]),
    ("sm26-bsd-1025", "strict",
     "i=0; while [ $i -lt 102 ]; do printf 'abcdefghij'; i=$((i+1)); done > f; printf 'abcde' >> f",
     "", "", ["f"]),
    ("sm27-long-sysv", "strict", "printf 'abcdef' > f", "", "", ["--sysv", "f"]),
    ("sm28-empty-dash", "strict", "", "", "", ["-"]),
]

mktemp_rows = [
    ("mk01-create-file", "exit", "", "", "", ["tpl.XXXXXX"]),
    ("mk02-create-dir", "exit", "", "", "", ["-d", "dir.XXXXXX"]),
    ("mk03-suffix", "exit", "", "", "", ["--suffix=.txt", "tpXXXXXX"]),
    ("mk04-suffix-slash", "strict", "", "", "", ["--suffix=/x", "tpXXXXXX"]),
    ("mk05-tail-slash", "strict", "", "", "", ["XXXXXX/a"]),
    ("mk06-few-x-one", "strict", "", "", "", ["X"]),
    ("mk07-few-x-lower", "strict", "", "", "", ["xxx"]),
    ("mk08-four-x", "exit", "", "", "", ["XXXX"]),
    ("mk09-three-x", "exit", "", "", "", ["XXX"]),
    ("mk10-two-x", "strict", "", "", "", ["XX"]),
    ("mk11-no-x", "strict", "", "", "", ["abc"]),
    ("mk12-suffix-x", "exit", "", "", "", ["--suffix=X", "tpXXXXXX"]),
    ("mk13-suffix-empty-bad", "strict", "", "", "", ["--suffix=", "XXXXXX."]),
    ("mk14-suffix-empty-ok", "exit", "", "", "", ["--suffix=", "XXXXXX"]),
    ("mk15-two-templates", "strict", "", "", "", ["a.XXXXXX", "b.XXXXXX"]),
    ("mk16-p-dir", "exit", "", "", "", ["-p", "/tmp", "mkp.XXXXXX"]),
    ("mk17-tmpdir-flag", "exit", "", "", "", ["--tmpdir", "mkt.XXXXXX"]),
    ("mk18-p-absolute", "strict", "", "", "", ["-p", "/tmp", "/abs.XXXXXX"]),
    ("mk19-default-template", "exit", "", "", "", []),
    ("mk20-dry-run", "exit", "", "", "", ["-u", "u.XXXXXX"]),
    ("mk21-quiet-bad-dir", "strict", "", "", "", ["-q", "nosuchdir/xXXXXXX"]),
    ("mk22-bad-dir", "strict", "", "", "", ["nosuchdir/xXXXXXX"]),
    ("mk23-dir-quiet", "exit", "", "", "", ["-d", "-q", "d.XXXXXX"]),
    ("mk24-tmpdir-env", "exit", "TMPDIR=/tmp", "", "", ["--tmpdir", "mte.XXXXXX"]),
    ("mk25-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("mk26-help", "win", "", "", "", ["--help"]),
    ("mk27-version", "win", "", "", "", ["--version"]),
]

NICE_CHILD_SETUP = (
    "printf '#!/bin/sh\\nexit 3\\n' > cmd; chmod +x cmd; "
    "export PATH=\"$PWD:$PATH\""
)

# ---------------------------------------------------------------------------
# wave6 (#1488): md5sum sha1sum sha256sum sha512sum echo rev factor arch
# groups. Digest values below are the probed coreutils 9.4 digests of the
# fixed input `abc` (all four algorithms probed 2026-11-12), so check-file
# rows construct OK/FAILED/uppercase/tag variants from one verified value
# per algorithm. The --check machinery's deep rows (bsd_reversed latch,
# --ignore-missing, invalid-tag variants) are gated on sha224sum/b2sum in
# wave2; these tables cover the algorithm-specific surface.
# ---------------------------------------------------------------------------

MD5_ABC = "900150983cd24fb0d6963f7d28e17f72"
SHA1_ABC = "a9993e364706816aba3e25717850c26c9cd0d89d"
SHA256_ABC = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
SHA512_ABC = (
    "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a"
    "2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
)


def digest_rows(prefix, prog, hex_abc, tag):
    """Shared per-algorithm table. `tag` is the --tag header (MD5/SHA1/...)."""
    short = prefix
    ck_setup = f"printf abc > f; printf '{hex_abc}  f\\n' > ck"
    rows = [
        (f"{short}a01-stdin", "strict", "", "", "abc", []),
        (f"{short}a02-empty-stdin", "strict", "", "", "", []),
        (f"{short}a03-file", "strict", "printf abc > f1", "", "", ["f1"]),
        (f"{short}a04-two-files", "strict",
         "printf abc > f2; printf de > f3", "", "", ["f2", "f3"]),
        (f"{short}a05-missing", "strict", "printf abc > f4", "", "", ["missing"]),
        (f"{short}a06-directory", "strict", "mkdir d1", "", "", ["d1"]),
        (f"{short}a07-tag", "strict", "", "", "abc", ["--tag"]),
        (f"{short}a08-binary", "strict", "", "", "abc", ["-b"]),
        (f"{short}a09-text", "strict", "", "", "abc", ["-t"]),
        (f"{short}a10-b-then-t", "strict", "", "", "abc", ["-b", "-t"]),
        (f"{short}a11-zero", "strict", "", "", "abc", ["-z"]),
        (f"{short}a12-tag-file", "strict", "printf abc > f5", "", "",
         ["--tag", "f5"]),
        (f"{short}a13-binary-file", "strict", "printf abc > f6", "", "",
         ["-b", "f6"]),
        (f"{short}a14-dash-operand", "strict", "", "", "abc", ["-"]),
        (f"{short}a15-mixed-missing", "strict", "printf abc > f7", "", "",
         ["missing", "f7"]),
        (f"{short}a16-bogus-short", "exit", "", "", "", ["-q"]),
        (f"{short}a17-bogus-long", "exit", "", "", "", ["--bogus"]),
        # #1488 wiring wave6: the wired product intercepts sole
        # --help/--version at the dispatcher with the WinuxCmd-branded
        # metadata text (the suite-wide help surface), so the GNU bytes
        # leave the gate and the rows pin new-vs-old rc parity instead
        # (win); the driver (library) rows that gated the GNU help bytes
        # were green pre-wiring (ledger 2026-11-14).
        (f"{short}a18-help", "win", "", "", "", ["--help"]),
        (f"{short}a19-version", "win", "", "", "", ["--version"]),
        (f"{short}a20-multi-stdin", "strict", "", "",
         "The quick brown fox jumps over the lazy dog", []),
        (f"{short}c01-ok", "strict", ck_setup, "", "", ["-c", "ck"]),
        (f"{short}c02-fail", "strict",
         f"printf de > g; printf '{hex_abc}  g\\n' > ck", "", "",
         ["-c", "ck"]),
        (f"{short}c03-missing-target", "strict",
         f"printf '{hex_abc}  nope\\n' > ck", "", "", ["-c", "ck"]),
        (f"{short}c04-tag-ok", "strict",
         f"printf abc > f; printf '{tag} (f) = {hex_abc}\\n' > ck", "", "",
         ["-c", "ck"]),
        (f"{short}c05-uppercase", "strict",
         f"printf abc > f; printf '{hex_abc.upper()}  f\\n' > ck", "", "",
         ["-c", "ck"]),
        (f"{short}c06-binary-star", "strict",
         f"printf abc > f; printf '{hex_abc} *f\\n' > ck", "", "",
         ["-c", "ck"]),
        (f"{short}c07-crlf", "strict",
         f"printf abc > f; printf '{hex_abc}  f\\r\\n' > ck", "", "",
         ["-c", "ck"]),
        (f"{short}c08-bsd-reversed", "strict",
         f"printf abc > f; printf '{hex_abc} f\\n' > ck", "", "",
         ["-c", "ck"]),
        (f"{short}c09-badlength", "strict",
         f"printf abc > f; printf '{hex_abc[:-2]}  f\\n' > ck", "", "",
         ["-c", "ck"]),
        (f"{short}c10-quiet-fail", "strict",
         f"printf de > g; printf '{hex_abc}  g\\n' > ck", "", "",
         ["-c", "--quiet", "ck"]),
        (f"{short}c11-status-ok", "strict", ck_setup, "", "",
         ["-c", "--status", "ck"]),
        (f"{short}c12-warn-garbage", "strict",
         "printf 'garbage\\n' > ck", "", "", ["-c", "-w", "ck"]),
        (f"{short}c13-empty-checkfile", "strict",
         "printf '' > ck", "", "", ["-c", "ck"]),
    ]
    return rows


md5sum_rows = digest_rows("m5", "md5sum", MD5_ABC, "MD5")
sha1sum_rows = digest_rows("s1", "sha1sum", SHA1_ABC, "SHA1")
sha256sum_rows = digest_rows("s256", "sha256sum", SHA256_ABC, "SHA256")
sha512sum_rows = digest_rows("s512", "sha512sum", SHA512_ABC, "SHA512")

# `echo` — GNU hand-rolled option scan (no getopt): leading args of only
# n/e/E chars are flags; `--` is an OPERAND; sole --help/--version only in
# GNU mode. POSIXLY_CORRECT rows (env column) pin the System V surface:
# escapes default on, only an exact leading `-n` enables options at all.
# Operand texts carry literal backslashes, matching the shell
# single-quoted probes.
echo_rows = [
    ("ec01-plain", "strict", "", "", "ignored", ["hello"]),
    ("ec02-two-args", "strict", "", "", "", ["a", "b"]),
    ("ec03-empty-operand", "strict", "", "", "", ["@EMPTY@", "x"]),
    ("ec04-noargs", "strict", "", "", "", []),
    ("ec05-n", "strict", "", "", "", ["-n", "hello"]),
    ("ec06-n-alone", "strict", "", "", "", ["-n"]),
    ("ec07-dashdash", "strict", "", "", "", ["--", "-n", "x"]),
    ("ec08-dash", "strict", "", "", "", ["-"]),
    ("ec09-dash-0", "strict", "", "", "", ["-0", "x"]),
    ("ec10-nn-n", "strict", "", "", "", ["-nn", "-n", "z"]),
    ("ec11-e-decodes", "strict", "", "", "", ["-e", "a\\tb"]),
    ("ec12-eE-literal", "strict", "", "", "", ["-eE", "a\\tb"]),
    ("ec13-Ee-decodes", "strict", "", "", "", ["-Ee", "a\\tb"]),
    ("ec14-E-literal", "strict", "", "", "", ["-E", "a\\tb"]),
    ("ec15-escapes-table", "strict", "", "", "",
     ["-e", "\\a\\b\\e\\f\\n\\r\\t\\v\\\\"]),
    ("ec16-octal-0101", "strict", "", "", "", ["-e", "\\0101"]),
    ("ec17-octal-0777", "strict", "", "", "", ["-e", "\\0777"]),
    ("ec18-octal-08", "strict", "", "", "", ["-e", "\\08"]),
    ("ec19-octal-410", "strict", "", "", "", ["-e", "\\410"]),
    ("ec20-octal-123", "strict", "", "", "", ["-e", "\\123"]),
    ("ec21-hex", "strict", "", "", "", ["-e", "\\x41\\x42"]),
    ("ec22-hex-short", "strict", "", "", "", ["-e", "a\\xb"]),
    ("ec23-hex-nodigit", "strict", "", "", "", ["-e", "\\xZ"]),
    ("ec24-unknown-escape", "strict", "", "", "", ["-e", "a\\qb"]),
    ("ec25-trailing-bslash", "strict", "", "", "", ["-e", "a\\"]),
    ("ec26-c-stops", "strict", "", "", "", ["-e", "abc\\c"]),
    ("ec27-c-later-operands", "strict", "", "", "", ["-e", "a\\cb", "more"]),
    ("ec28-u-not-escape", "strict", "", "", "", ["-e", "\\u0041"]),
    # #1488 wiring wave6: sole --help/--version are intercepted by the
    # wired product's dispatcher (WinuxCmd-branded metadata, the suite-wide
    # help surface; POSIX literal mode keeps them data) — win rows pin
    # new-vs-old rc parity; the GNU bytes were green on the driver
    # pre-wiring (ledger 2026-11-14).
    ("ec29-help", "win", "", "", "", ["--help"]),
    ("ec30-version", "win", "", "", "", ["--version"]),
    ("ec31-help-extra", "strict", "", "", "", ["--help", "extra"]),
    ("ec32-n-version", "strict", "", "", "", ["-n", "--version"]),
    ("ec33-n-then-nonflag", "strict", "", "", "", ["-n-", "x"]),
    ("ec34-posix-decodes-by-default", "strict", "", "POSIXLY_CORRECT=1", "",
     ["a\\tb"]),
    ("ec35-posix-nn-verbatim", "strict", "", "POSIXLY_CORRECT=1", "",
     ["-nn", "-n", "x"]),
    ("ec36-posix-eE-operand", "strict", "", "POSIXLY_CORRECT=1", "",
     ["-e", "-E", "a\\tb"]),
    ("ec37-posix-n-enables-options", "strict", "", "POSIXLY_CORRECT=1", "",
     ["-n", "-e", "q\\tr"]),
    ("ec38-posix-help-operand", "strict", "", "POSIXLY_CORRECT=1", "",
     ["--help"]),
    ("ec39-posix-version-operand", "strict", "", "POSIXLY_CORRECT=1", "",
     ["--version"]),
    ("ec40-posix-empty-value", "strict", "", "POSIXLY_CORRECT=", "",
     ["a\\tb"]),
]

# `rev` — util-linux rev (the WSL oracle), not coreutils. UTF-8 rows pin
# LC_ALL because the Windows side has no inherited locale and the Rust
# implementation reads LC_ALL/LC_CTYPE/LANG like setlocale(). NUL-separated
# records need a setup file (stdin cannot carry NUL through the harness).
# GNU rev 2.39.3 HANGS on invalid byte sequences and directory operands
# (probed rc 124 under timeout) — no gate rows can cover those honestly;
# the Rust byte-fallback is unit-tested instead.
REV_Z_SETUP = "printf 'ab\\0cd\\0' > rec"
REV_Z_NOMID_SETUP = "printf 'ab\\0cd' > rec2"
rev_rows = [
    ("rv01-multiline", "strict",
     "printf 'abc\\n\\nxy z\\n' > r0", "", "", ["r0"]),
    ("rv02-empty-stdin", "strict", "", "", "", []),
    ("rv03-no-trailing-nl", "strict", "printf 'ab' > r0b", "", "", ["r0b"]),
    ("rv04-file", "strict", "printf 'hello\\n' > r1", "", "", ["r1"]),
    ("rv05-two-files", "strict",
     "printf 'aa\\n' > r2; printf 'bb\\n' > r3", "", "", ["r2", "r3"]),
    ("rv06-missing", "strict", "printf 'aa\\n' > r4", "", "", ["missing"]),
    ("rv07-mixed-missing", "strict",
     "printf 'aa\\n' > r5", "", "", ["missing", "r5"]),
    ("rv08-dash-operand", "strict", "printf 'aa\\n' > r6", "", "", ["-", "r6"]),
    ("rv09-crlf", "strict", "printf 'ab\\r\\n' > r7", "", "", ["r7"]),
    ("rv10-zero-sep", "strict", REV_Z_SETUP, "", "", ["-0", "rec"]),
    ("rv11-zero-long", "strict", REV_Z_SETUP, "", "", ["--zero", "rec"]),
    ("rv12-zero-nomid", "strict", REV_Z_NOMID_SETUP, "", "",
     ["-0", "rec2"]),
    # #1488 wiring wave6: --help/--version LONG tokens (sole or first) go
    # through the wired product's dispatcher interception (WinuxCmd-branded
    # metadata) instead of the util-linux text the library prints, so those
    # rows become win (new-vs-old rc parity; GNU bytes were green on the
    # driver pre-wiring, ledger 2026-11-14). The SHORT spellings stay
    # strict: rev's permissive-unknown-shorts option policy (#1488 wiring,
    # command_context.cppm) classifies them as operands, so `-h`/`-V`
    # reach the wired body and print the probed util-linux bytes — GNU-exact
    # (rv16/rv17 ledger r=g:yes; rv14 also fixes a 1.x deviation, where the
    # old exe answered a C++ "invalid option -- 'h'" parse error, rc 1,
    # recorded by the ledger's r=c:no and never gated).
    ("rv13-help", "win", "", "", "", ["--help"]),
    ("rv14-help-short", "strict", "", "", "", ["-h"]),
    ("rv15-version", "win", "", "", "", ["--version"]),
    ("rv16-version-short", "strict", "", "", "", ["-V"]),
    ("rv17-version-extra", "strict", "", "", "", ["-V", "extra"]),
    ("rv18-help-extra", "win", "", "", "", ["--help", "extra"]),
    ("rv19-bogus-short", "exit", "", "", "", ["-q"]),
    ("rv20-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("rv21-dashdash", "strict", "printf 'zz\\n' > r8", "", "", ["--", "r8"]),
    ("rv22-locale-c-ascii", "strict", "printf 'ab\\n' > r9",
     "LC_ALL=C", "", ["r9"]),
    ("rv23-locale-utf8", "strict", "printf 'ab\\xc3\\xa9\\n' > r10",
     "LC_ALL=C.UTF-8", "", ["r10"]),
    ("rv24-locale-lc-ctype", "strict", "printf 'ab\\n' > r11",
     "LC_CTYPE=C", "", ["r11"]),
    ("rv25-default-ascii", "strict", "printf 'xyz\\n' > r12", "", "",
     ["r12"]),
]

# ---------------------------------------------------------------------------
# `grep` (#1488 grep wave) — GNU grep 3.11 (WSL oracle) byte-for-byte.
# BRE/ERE compile through winux-regex; -F is literal; -P is NOT gated here
# (the C++ PCRE2 path owns it — the wired dispatcher routes -P before the
# rust2 library runs, so a -P row would compare the routing error against
# real PCRE2 output). Binary files, recursion order (one file per dir /
# chains only — readdir order is platform-owned), diagnostics and the
# --color SGR bytes are all strict rows.
# ---------------------------------------------------------------------------

GREP_T_SETUP = "printf 'foo bar\\nbaz\\nfoofoo\\n' > t.txt"
GREP_C_SETUP = (
    "printf 'l1 no\\nl2 fox\\nl3 no\\nl4 no\\nl5 fox\\nl6 no\\n' > c.txt"
)
GREP_BIN_SETUP = "printf 'abc\\0def\\nfox here\\n' > bin.txt"

grep_rows = [
    ("gp01-plain", "strict", GREP_T_SETUP, "", "", ["foo", "t.txt"]),
    ("gp02-nomatch", "strict", GREP_T_SETUP, "", "", ["zzz", "t.txt"]),
    ("gp03-stdin", "strict", "", "", "foo bar\\nbaz\\n", ["foo"]),
    ("gp04-stdin-empty", "strict", "", "", "", ["foo"]),
    ("gp05-two-files", "strict",
     GREP_T_SETUP + "; printf 'bar\\nfoo\\n' > u.txt", "", "",
     ["foo", "t.txt", "u.txt"]),
    ("gp06-h-two-files", "strict",
     GREP_T_SETUP + "; printf 'foo\\n' > u.txt", "", "",
     ["-h", "foo", "t.txt", "u.txt"]),
    ("gp07-H-single", "strict", GREP_T_SETUP, "", "",
     ["-H", "foo", "t.txt"]),
    ("gp08-c-single", "strict", GREP_T_SETUP, "", "", ["-c", "foo", "t.txt"]),
    ("gp09-c-multifile", "strict",
     GREP_T_SETUP + "; cp t.txt u.txt", "", "", ["-c", "foo", "t.txt", "u.txt"]),
    ("gp10-c-v", "strict", GREP_T_SETUP, "", "", ["-c", "-v", "foo", "t.txt"]),
    ("gp11-c-empty-file", "strict", ": > e.txt", "", "",
     ["-c", "foo", "e.txt"]),
    ("gp12-l-match", "strict", GREP_T_SETUP, "", "", ["-l", "foo", "t.txt"]),
    ("gp13-l-nomatch", "strict", GREP_T_SETUP, "", "", ["-l", "zzz", "t.txt"]),
    ("gp14-L-match", "strict", GREP_T_SETUP, "", "", ["-L", "foo", "t.txt"]),
    ("gp15-L-nomatch", "strict", GREP_T_SETUP, "", "", ["-L", "zzz", "t.txt"]),
    ("gp16-q-match", "strict", GREP_T_SETUP, "", "", ["-q", "foo", "t.txt"]),
    ("gp17-q-nomatch", "strict", GREP_T_SETUP, "", "", ["-q", "zzz", "t.txt"]),
    ("gp18-q-missing-match", "strict", GREP_T_SETUP, "", "",
     ["-q", "foo", "missing.txt", "t.txt"]),
    ("gp19-q-missing-nomatch", "strict", GREP_T_SETUP, "", "",
     ["-q", "zzz", "missing.txt", "t.txt"]),
    ("gp20-missing-single", "strict", GREP_T_SETUP, "", "",
     ["foo", "missing.txt"]),
    ("gp21-missing-middle", "strict",
     "printf 'foo\\n' > u.txt", "", "",
     ["foo", "missing.txt", "u.txt"]),
    ("gp22-missing-s", "strict", GREP_T_SETUP, "", "",
     ["-s", "foo", "missing.txt", "t.txt"]),
    ("gp23-missing-nomatch-s", "strict", GREP_T_SETUP, "", "",
     ["-s", "zzz", "missing.txt", "t.txt"]),
    ("gp24-n", "strict", GREP_T_SETUP, "", "", ["-n", "foo", "t.txt"]),
    ("gp25-b", "strict", GREP_T_SETUP, "", "", ["-b", "foo", "t.txt"]),
    ("gp26-n-b", "strict", "printf 'abc\\nfox\\n' > nb.txt", "", "",
     ["-n", "-b", "fox", "nb.txt"]),
    ("gp27-T-n-b", "strict", "printf 'abc\\nfox\\n' > nb.txt", "", "",
     ["-T", "-n", "-b", "fox", "nb.txt"]),
    ("gp28-o-basic", "strict", GREP_T_SETUP, "", "", ["-o", "foo", "t.txt"]),
    ("gp29-o-b", "strict", "printf 'aa fox\\nbb fox\\n' > bo.txt", "", "",
     ["-b", "-o", "fox", "bo.txt"]),
    ("gp30-o-empty", "strict", GREP_T_SETUP, "", "", ["-o", "", "t.txt"]),
    ("gp31-o-i", "strict", "printf 'FoO fOo\\n' > io.txt", "", "",
     ["-i", "-o", "foo", "io.txt"]),
    ("gp32-o-w", "strict", "printf 'fox foxes firefox afox\\n' > w.txt", "", "",
     ["-o", "-w", "fox", "w.txt"]),
    ("gp33-o-leftmost-longest", "strict",
     "printf 'foobar here\\n' > m.txt", "", "",
     ["-o", "-e", "foo", "-e", "foobar", "m.txt"]),
    ("gp34-o-bre-interval", "strict", "printf 'sooooo\\n' > s.txt", "", "",
     ["-o", "o\\{2,3\\}", "s.txt"]),
    ("gp35-o-v", "strict", GREP_T_SETUP, "", "", ["-v", "-o", "foo", "t.txt"]),
    ("gp36-i", "strict", "printf 'FOO foo Foo\\n' > i.txt", "", "",
     ["-i", "foo", "i.txt"]),
    ("gp37-w", "strict", "printf 'fox foxes firefox afox\\n' > w.txt", "", "",
     ["-w", "fox", "w.txt"]),
    ("gp38-x", "strict", "printf 'foo\\nfoo bar\\nxfoox\\n' > x.txt", "", "",
     ["-x", "foo", "x.txt"]),
    ("gp39-x-E-alt", "strict", "printf 'foo\\nfoo bar\\nbaz\\n' > x.txt", "", "",
     ["-x", "-E", "foo|baz", "x.txt"]),
    ("gp40-x-empty", "strict", "printf 'a\\n\\nb\\n' > x.txt", "", "",
     ["-c", "-x", "", "x.txt"]),
    ("gp41-v", "strict", GREP_T_SETUP, "", "", ["-v", "foo", "t.txt"]),
    ("gp42-v-empty", "strict", GREP_T_SETUP, "", "", ["-v", "", "t.txt"]),
    ("gp43-v-m1", "strict", GREP_C_SETUP, "", "", ["-v", "-m1", "no", "c.txt"]),
    ("gp44-m1", "strict",
     "printf 'foo\\nbar\\nfoo\\nfoo\\n' > m2.txt", "", "",
     ["-m1", "foo", "m2.txt"]),
    ("gp45-m2", "strict",
     "printf 'foo\\nbar\\nfoo\\nfoo\\n' > m2.txt", "", "",
     ["-m2", "foo", "m2.txt"]),
    ("gp46-m0", "strict", GREP_T_SETUP, "", "", ["-m0", "foo", "t.txt"]),
    ("gp47-m0-missing", "strict", GREP_T_SETUP, "", "",
     ["-m0", "foo", "missing.txt"]),
    ("gp48-m-beyond", "strict", GREP_T_SETUP, "", "",
     ["-m5", "foo", "t.txt"]),
    ("gp49-m-c", "strict", GREP_T_SETUP, "", "", ["-m1", "-c", "foo", "t.txt"]),
    ("gp50-m-invalid", "exit", GREP_T_SETUP, "", "", ["-m", "x", "foo", "t.txt"]),
    ("gp51-E-alt", "strict", GREP_T_SETUP, "", "", ["-E", "foo|baz", "t.txt"]),
    ("gp52-E-interval", "strict", "printf 'sooooo\\nso\\n' > s.txt", "", "",
     ["-E", "-o", "o{2,3}", "s.txt"]),
    ("gp53-BRE-alt", "strict", GREP_T_SETUP, "", "",
     ["\\(foo\\|baz\\)", "t.txt"]),
    ("gp54-BRE-plus", "strict", "printf 'sooooo\\nso\\n' > s.txt", "", "",
     ["-o", "o\\+", "s.txt"]),
    ("gp55-BRE-qmark", "strict", "printf 'color\\ncolour\\n' > q.txt", "", "",
     ["colou\\?r", "q.txt"]),
    ("gp56-BRE-backref", "strict", "printf 'abcabc\\nabcx\\n' > r.txt", "", "",
     ["\\(abc\\)\\1", "r.txt"]),
    ("gp57-ERE-backref", "strict", "printf 'aa\\nab\\n' > r.txt", "", "",
     ["-E", "(a)\\1", "r.txt"]),
    ("gp58-class", "strict", GREP_T_SETUP, "", "",
     ["-o", "[[:alpha:]]\\+", "t.txt"]),
    ("gp59-F-metachars", "strict", "printf 'f.o\\nfoo\\n' > fm.txt", "", "",
     ["-F", "f.o", "fm.txt"]),
    ("gp60-fixed-regexp", "strict", "printf 'f.o\\nfoo\\n' > fm.txt", "", "",
     ["--fixed-regexp", "f.o", "fm.txt"]),
    ("gp61-A1", "strict", GREP_C_SETUP, "", "", ["-A1", "fox", "c.txt"]),
    ("gp62-B1", "strict", GREP_C_SETUP, "", "", ["-B1", "fox", "c.txt"]),
    ("gp63-C1-merge", "strict", GREP_C_SETUP, "", "", ["-C1", "fox", "c.txt"]),
    ("gp64-A2", "strict", GREP_C_SETUP, "", "", ["-A2", "fox", "c.txt"]),
    ("gp65-C1-groupsep", "strict",
     "printf 'l1 no\\nl2 fox\\nl3 no\\nl4 gap\\nl5 fox\\nl6 no\\n' > c.txt",
     "", "", ["-C1", "--group-separator=%%", "fox", "c.txt"]),
    ("gp66-nogroupsep", "strict",
     "printf 'l1 no\\nl2 fox\\nl3 no\\nl4 gap\\nl5 fox\\nl6 no\\n' > c.txt",
     "", "", ["-A1", "--no-group-separator", "fox", "c.txt"]),
    ("gp67-2digit", "strict", "printf 'a\\nfox\\nb\\n' > d.txt", "", "",
     ["-2", "fox", "d.txt"]),
    ("gp68-m-context", "strict",
     "printf 'l1\\nfox\\nl3\\nl4\\nfox\\nl6\\n' > am.txt", "", "",
     ["-m1", "-A1", "fox", "am.txt"]),
    ("gp69-bin-match", "strict", GREP_BIN_SETUP, "", "", ["fox", "bin.txt"]),
    ("gp70-bin-c", "strict", GREP_BIN_SETUP, "", "", ["-c", "fox", "bin.txt"]),
    ("gp71-bin-l", "strict", GREP_BIN_SETUP, "", "", ["-l", "fox", "bin.txt"]),
    ("gp72-bin-q", "exit", GREP_BIN_SETUP, "", "", ["-q", "fox", "bin.txt"]),
    ("gp73-bin-I", "strict", GREP_BIN_SETUP, "", "", ["-I", "fox", "bin.txt"]),
    ("gp74-bin-a", "strict", GREP_BIN_SETUP, "", "", ["-a", "fox", "bin.txt"]),
    ("gp75-bin-without", "strict", GREP_BIN_SETUP, "", "",
     ["--binary-files=without-match", "fox", "bin.txt"]),
    ("gp76-bin-stdin", "strict", GREP_BIN_SETUP, "", "", ["fox", "-"]),
    ("gp77-z-c", "strict", "printf 'a\\0b\\nc\\0b\\n' > z.bin", "", "",
     ["-c", "-z", "b", "z.bin"]),
    ("gp78-r-one-file", "strict",
     "mkdir -p sub; printf 'fox sub\\n' > sub/b1.txt", "", "",
     ["-r", "fox", "sub"]),
    ("gp79-r-missing", "strict", "", "", "", ["-r", "fox", "nodir"]),
    ("gp80-r-include", "strict",
     "mkdir -p sub; printf 'fox s\\n' > sub/b1.txt; printf 'fox l\\n' > a.log",
     "", "", ["-r", "--include=*.log", "fox", "."]),
    ("gp81-r-exclude", "strict",
     "mkdir -p w/sub; printf 'fox s\\n' > w/sub/b1.txt; printf 'fox l\\n' > w/a.log",
     "", "", ["-r", "--exclude=*.log", "fox", "w"]),
    ("gp82-r-exclude-dir", "strict",
     "mkdir -p w/sub; printf 'fox s\\n' > w/sub/b1.txt; printf 'fox t\\n' > w/a1.txt",
     "", "", ["-r", "--exclude-dir=sub", "fox", "w"]),
    ("gp83-r-explicit-deep", "strict",
     "mkdir -p d1/d2; printf 'fox d2\\n' > d1/d2/f.txt", "", "",
     ["-r", "fox", "d1"]),
    ("gp84-r-h", "strict",
     "mkdir -p sub; printf 'fox s\\n' > sub/b1.txt", "", "",
     ["-r", "-h", "fox", "sub"]),
    ("gp85-r-c", "strict",
     "mkdir -p sub; printf 'fox s\\n' > sub/b1.txt", "", "",
     ["-r", "-c", "fox", "sub"]),
    ("gp86-r-chain", "strict",
     "mkdir -p s1/s2; printf 'fox deep\\n' > s1/s2/c1.txt", "", "",
     ["-r", "fox", "s1"]),
    ("gp87-exclude-operand", "strict", "printf 'fox\\n' > a1.txt", "", "",
     ["--exclude=a1.txt", "fox", "a1.txt"]),
    ("gp88-include-operand", "strict", "printf 'fox\\n' > a1.txt", "", "",
     ["--include=*.log", "fox", "a1.txt"]),
    ("gp89-label-stdin", "strict", "", "", "foo\\nbar\\n",
     ["--label=LAB", "-H", "foo"]),
    ("gp90-label-file", "strict", GREP_T_SETUP, "", "",
     ["--label=LAB", "-H", "foo", "t.txt"]),
    ("gp91-Z-H", "strict", GREP_T_SETUP, "", "", ["-Z", "-H", "foo", "t.txt"]),
    ("gp92-u-warning", "strict", "printf 'fox\\n' > t.txt", "", "",
     ["-u", "-n", "fox", "t.txt"]),
    ("gp93-U", "strict", "printf 'fox\\n' > t.txt", "", "",
     ["-U", "fox", "t.txt"]),
    ("gp94-line-buffered", "strict", GREP_T_SETUP, "", "",
     ["--line-buffered", "foo", "t.txt"]),
    ("gp95-color", "strict", GREP_T_SETUP, "", "",
     ["--color=always", "foo", "t.txt"]),
    ("gp96-color-n", "strict", GREP_T_SETUP, "", "",
     ["--color=always", "-n", "foo", "t.txt"]),
    ("gp97-color-never", "strict", GREP_T_SETUP, "", "",
     ["--color=never", "foo", "t.txt"]),
    ("gp98-color-bogus", "exit", GREP_T_SETUP, "", "",
     ["--color=bogus", "foo", "t.txt"]),
    ("gp99-d-bogus", "exit", GREP_T_SETUP, "", "",
     ["-d", "bogus", "foo", "t.txt"]),
    ("gp100-D-bogus", "exit", GREP_T_SETUP, "", "", ["-D", "bogus", "foo"]),
    ("gp101-binaryfiles-bogus", "exit", GREP_T_SETUP, "", "",
     ["--binary-files=bogus", "foo"]),
    ("gp102-d-skip-dir", "strict",
     "mkdir -p dd; printf 'fox\\n' > dd/f.txt", "", "",
     ["-d", "skip", "fox", "dd"]),
    ("gp103-d-read-dir", "strict", "mkdir -p dd", "", "", ["foo", "dd"]),
    ("gp104-A-invalid", "exit", GREP_T_SETUP, "", "", ["-A", "-1", "foo"]),
    ("gp105-invalid-regex", "strict", GREP_T_SETUP, "", "", ["[", "t.txt"]),
    ("gp106-invalid-regex-s", "strict", GREP_T_SETUP, "", "",
     ["-s", "[", "t.txt"]),
    ("gp107-no-pattern", "strict", GREP_T_SETUP, "", "", []),
    ("gp108-e-missing-arg", "exit", GREP_T_SETUP, "", "", ["-e"]),
    ("gp109-ex-ambiguous", "exit", GREP_T_SETUP, "", "", ["--ex", "x"]),
    ("gp110-posixly-correct", "strict", GREP_T_SETUP, "POSIXLY_CORRECT=1", "",
     ["foo", "t.txt", "--bogus"]),
    ("gp111-dashdash", "strict", GREP_T_SETUP, "", "", ["--", "-n", "t.txt"]),
    ("gp112-e-dash-pattern", "strict", "printf '-n ok\\n' > d.txt", "", "",
     ["-e", "-n", "d.txt"]),
    ("gp113-f-file", "strict",
     "printf 'fox\\n\\nplain\\n' > pats.txt; printf 'plain\\n' > n.txt",
     "", "", ["-f", "pats.txt", "n.txt"]),
    ("gp114-f-empty", "strict", ": > ep.txt; printf 'foo\\n' > t.txt", "", "",
     ["-f", "ep.txt", "t.txt"]),
    ("gp115-f-empty-v", "strict", ": > ep.txt; printf 'foo\\n' > t.txt", "", "",
     ["-v", "-f", "ep.txt", "t.txt"]),
    ("gp116-f-missing", "strict", GREP_T_SETUP, "", "", ["-f", "missing.txt", "t.txt"]),
    ("gp117-f-stdin", "strict", "printf 'plain\\n' > n.txt", "", "",
     ["-f", "-", "n.txt"]),
    ("gp118-utf8-dot", "strict",
     "printf 'caf\\xc3\\xa9 next\\ncafe next\\n' > u.txt", "",
     "", ["-o", ".", "u.txt"]),
    ("gp119-crlf-match", "strict", "printf 'bar\\r\\nfoo\\n' > cr.txt", "", "",
     ["bar", "cr.txt"]),
    ("gp120-crlf-anchor", "strict", "printf 'bar\\r\\nfoo\\n' > cr.txt", "", "",
     ["-c", "bar$", "cr.txt"]),
    ("gp121-help", "win", GREP_T_SETUP, "", "", ["--help"]),
    ("gp122-version", "win", GREP_T_SETUP, "", "", ["--version"]),
    ("gp123-V", "win", GREP_T_SETUP, "", "", ["-V"]),
    ("gp124-y-alias", "strict", "printf 'FOO\\n' > t.txt", "", "",
     ["-y", "foo", "t.txt"]),
    ("gp125-regexp-long", "strict", GREP_T_SETUP, "", "",
     ["--regexp=foo", "t.txt"]),
    ("gp126-max-count-long", "strict",
     "printf 'foo\\nbar\\nfoo\\n' > m2.txt", "", "",
     ["--max-count=2", "foo", "m2.txt"]),
    ("gp127-D-read-devnull", "strict", "", "", "", ["-D", "skip", "foo", "/dev/null"]),
    ("gp128-conflict", "exit", GREP_T_SETUP, "", "", ["-E", "-F", "foo", "t.txt"]),
    ("gp129-same-matcher-twice", "strict", GREP_T_SETUP, "", "",
     ["-E", "-E", "foo|baz", "t.txt"]),
    ("gp130-no-ignore-case", "strict", "printf 'FOO\\n' > t.txt", "", "",
     ["-i", "--no-ignore-case", "foo", "t.txt"]),
    ("gp131-o-with-A1", "strict", GREP_C_SETUP, "", "", ["-o", "-A1", "fox", "c.txt"]),
    ("gp132-empty-e", "strict", GREP_T_SETUP, "", "", ["-c", "-e", "", "t.txt"]),
    ("gp133-z-line-numbers", "strict", "printf 'a\\0b\\nc\\0b\\n' > z.bin", "", "",
     ["-n", "-z", "b", "z.bin"]),
    # review-lane additions (2026-11-14, all probed vs WSL GNU 3.11 on both
    # sides — see target/grep-review/probe2*.txt)
    ("gp134-c-Z-multifile", "strict", GREP_T_SETUP + "; printf 'fox\\n' > u.txt",
     "", "", ["-c", "-Z", "foo", "t.txt", "u.txt"]),
    # bare `grep -r fox` (no operand) is probe-verified only: the gate
    # scratch always holds the harness's own run.sh, which a bare -r
    # sweeps and whose presence differs per side — not gateable here
    # (target/grep-review/probe2.txt f2-bare-r-dot, byte-identical).
    ("gp136-R-plain", "strict",
     "mkdir -p sub; printf 'fox sub\\n' > sub/b1.txt", "", "",
     ["-R", "fox", "sub"]),
    ("gp137-F-f-lits", "strict",
     "printf 'foo\\nbaz\\n' > pats.txt; printf 'fox\\nplain\\nbar\\n' > n.txt",
     "", "", ["-F", "-f", "pats.txt", "n.txt"]),
    ("gp138-A1-eof", "strict",
     "printf 'l1 no\\nl2 fox\\nl3 no\\nl4 no\\nl5 fox\\nl6 no\\n' > e.txt",
     "", "", ["-A1", "l6", "e.txt"]),
    # gp141: a recursive walk's line order is the filesystem's (ext4 hash
    # order emits b.log before a.log, NTFS emits name order), so its fixture
    # keeps exactly ONE surviving line. The single .log file still exercises
    # the include-after-exclude polarity: without --include it is hidden.
    # The other strict -r rows already emit zero or one line (gp139's c.txt
    # has no match and is never printed).
    ("gp139-exclude-from", "strict",
     "printf 'b.log\\n' > ex.txt; mkdir -p w; printf 'fox l\\n' > w/a.log;"
     " printf 'fox b\\n' > w/b.log; printf 'no c\\n' > w/c.txt",
     "", "", ["-r", "--exclude-from=ex.txt", "fox", "w"]),
    ("gp140-inc-exc-order", "strict",
     "mkdir -p m; printf 'fox a\\n' > m/a.log; printf 'fox b\\n' > m/b.log",
     "", "",
     ["-r", "--include=*.log", "--exclude=*.log", "fox", "m"]),
    ("gp141-exc-inc-order", "strict",
     "mkdir -p m; printf 'fox a\\n' > m/a.log",
     "", "",
     ["-r", "--exclude=*.log", "--include=*.log", "fox", "m"]),
    ("gp142-w-x", "strict", GREP_T_SETUP, "", "", ["-w", "-x", "fox", "t.txt"]),
    ("gp143-bf-text-long", "strict", "printf 'fox\\n' > n.txt", "", "",
     ["--binary-files=text", "-c", "fox", "n.txt"]),
    # #1907/#1909/#1910 multibyte regex cluster
    ("gp144-mb-neg-class-o", "strict", "printf '可开=T\\n' > mb.txt", "", "",
     ["-o", "可[^：]*", "mb.txt"]),
    ("gp145-mb-neg-class-c", "strict", "printf '可开=T\\n' > mb.txt", "", "",
     ["-c", "可[^：]*=", "mb.txt"]),
    ("gp146-mb-neg-anchor-1", "strict", "printf '开\\n' > mb.txt", "", "",
     ["-c", "^[^x]$", "mb.txt"]),
    ("gp147-mb-neg-anchor-3", "strict", "printf '开\\n' > mb.txt", "", "",
     ["-c", "^[^x][^x][^x]$", "mb.txt"]),
    ("gp148-mb-pos-class-o", "strict", "printf 'a：b\\n' > mb.txt", "", "",
     ["-o", "[：]", "mb.txt"]),
    ("gp149-ic-cyrillic-oi", "strict", "printf 'ЖУК\\n' > mb.txt", "", "",
     ["-oi", "жук", "mb.txt"]),
    ("gp150-ic-sigma-ci", "strict", "printf 'ς\\n' > mb.txt", "", "",
     ["-ci", "Σ", "mb.txt"]),
    ("gp151-ic-fixed-ciF", "strict", "printf 'É\\n' > mb.txt", "", "",
     ["-ciF", "é", "mb.txt"]),
    ("gp152-ic-backref-longs", "strict", "printf 'sſ\\n' > mb.txt", "", "",
     ["-ci", "\\(s\\)\\1", "mb.txt"]),
    ("gp153-mb-quant-plus", "strict", "printf 'xééy\\n' > mb.txt", "", "",
     ["-oE", "é+", "mb.txt"]),
    ("gp154-mb-quant-interval", "strict", "printf 'xééy\\n' > mb.txt", "", "",
     ["-c", "é\\{2\\}", "mb.txt"]),
    ("gp155-mb-quant-lone-byte", "strict", "printf '\\xc3\\xa9\\xa9\\n' > mb.bin", "", "",
     ["-aoE", "é+", "mb.bin"]),
]

# `egrep` — Ubuntu's `exec grep -E "$@"` wrapper: help/version text says
# "grep", an explicit second matcher conflicts (egrep -P probed conflict).
egrep_rows = [
    ("eg01-default-ere", "strict", GREP_T_SETUP, "", "", ["foo|baz", "t.txt"]),
    ("eg02-P-conflict", "exit", GREP_T_SETUP, "", "", ["-P", "f.o", "t.txt"]),
    ("eg03-E-ok", "strict", GREP_T_SETUP, "", "", ["-E", "foo|baz", "t.txt"]),
    ("eg04-G-conflict", "exit", GREP_T_SETUP, "", "", ["-G", "foo", "t.txt"]),
    ("eg05-help", "win", GREP_T_SETUP, "", "", ["--help"]),
    ("eg06-version", "win", GREP_T_SETUP, "", "", ["--version"]),
    ("eg07-no-pattern", "strict", GREP_T_SETUP, "", "", []),
    ("eg08-c", "strict", GREP_T_SETUP, "", "", ["-c", "foo", "t.txt"]),
    # review-lane additions (2026-11-14)
    ("eg09-o-leftmost", "strict", GREP_T_SETUP, "", "",
     ["-o", "foo(bar)?|foo", "t.txt"]),
    ("eg10-C1", "strict", GREP_C_SETUP, "", "", ["-C1", "l2", "c.txt"]),
    ("eg11-w", "strict", "printf 'foxes firefox afox\\n' > w.txt", "", "",
     ["-w", "fox", "w.txt"]),
]

# `fgrep` — `exec grep -F "$@"`.
fgrep_rows = [
    ("fg01-default-fixed", "strict", "printf 'f.o\\nfoo\\n' > fm.txt", "", "",
     ["f.o", "fm.txt"]),
    ("fg02-E-conflict", "exit", GREP_T_SETUP, "", "", ["-E", "foo", "t.txt"]),
    ("fg03-F-ok", "strict", "printf 'f.o\\nfoo\\n' > fm.txt", "", "",
     ["-F", "f.o", "fm.txt"]),
    ("fg04-help", "win", GREP_T_SETUP, "", "", ["--help"]),
    ("fg05-version", "win", GREP_T_SETUP, "", "", ["--version"]),
    ("fg06-i", "strict", "printf 'FoO\\n' > i.txt", "", "",
     ["-i", "foo", "i.txt"]),
    ("fg07-x", "strict", "printf 'foo bar\\nfoo\\n' > t.txt", "", "",
     ["-x", "foo bar", "t.txt"]),
    # review-lane additions (2026-11-14)
    ("fg08-w", "strict", "printf 'foxes firefox afox\\n' > w.txt", "", "",
     ["-w", "fox", "w.txt"]),
    ("fg09-c-f-multilits", "strict",
     "printf 'foo\\nbaz\\n' > pats.txt; printf 'fox\\nplain\\nbar\\n' > n.txt",
     "", "", ["-c", "-f", "pats.txt", "n.txt"]),
]

# `factor` — operand grammar and u64 factorizations (all values probed
# against WSL coreutils 9.4). Multi-line stdin cannot pass through the
# case harness (stdin column is a single printf %s token), so stdin rows
# are single-line and the multi-line rules (blank-line skip, CR invalid,
# junk-continue) are pinned by unit tests; operand rows cover the rest.
factor_rows = [
    ("fa01-12", "strict", "", "", "", ["12"]),
    ("fa02-zero", "strict", "", "", "", ["0"]),
    ("fa03-one", "strict", "", "", "", ["1"]),
    ("fa04-prime", "strict", "", "", "", ["1000003"]),
    ("fa05-two-primes", "strict", "", "", "", ["2147483647", "4294967291"]),
    ("fa06-u64max", "strict", "", "", "", ["18446744073709551615"]),
    ("fa07-mixed", "strict", "", "", "", ["123456789012345678"]),
    ("fa08-4611", "strict", "", "", "", ["4611686018427387905"]),
    ("fa09-semiprime", "strict", "", "", "", ["4295109041"]),
    ("fa10-square", "strict", "", "", "", ["1000006000009"]),
    ("fa11-two-args", "strict", "", "", "", ["6", "10"]),
    ("fa12-combined", "strict", "", "", "", ["12", "0", "1", "49"]),
    ("fa13-dashdash-num", "strict", "", "", "", ["--", "12"]),
    ("fa14-dashdash-negative", "exit", "", "", "", ["--", "-5"]),
    ("fa15-junk", "strict", "", "", "", ["xyz"]),
    ("fa16-junk-continue", "strict", "", "", "", ["xyz", "6"]),
    ("fa17-empty-operand", "strict", "", "", "", ["@EMPTY@"]),
    ("fa18-trailing-junk", "strict", "", "", "", ["12x"]),
    ("fa19-trailing-space", "strict", "", "", "", ["12 "]),
    ("fa20-leading-space", "strict", "", "", "", [" 12"]),
    ("fa21-plus", "strict", "", "", "", ["+12"]),
    ("fa22-leading-zero", "strict", "", "", "", ["010"]),
    ("fa23-leading-tab", "strict", "", "", "", ["\t12"]),
    # beyond u64::MAX: GNU factors it via GMP (rc 0, big-int output); the
    # rust2 BigUint path must match byte-for-byte, so this row gates.
    ("fa24-beyond-u64", "strict", "", "", "", ["18446744073709551616"]),
    ("fa25-exponents", "strict", "", "", "", ["-h", "12"]),
    ("fa26-exponents-long", "strict", "", "", "", ["--exponents", "8"]),
    ("fa27-exponents-prime", "strict", "", "", "", ["-h", "7"]),
    ("fa28-exponents-two", "strict", "", "", "", ["-h", "4", "9"]),
    ("fa29-stdin-one-line", "strict", "", "", "18", ["-h"]),
    ("fa30-stdin-plain", "strict", "", "", "8", []),
    ("fa31-help", "strict", "", "", "", ["--help"]),
    ("fa32-version", "strict", "", "", "", ["--version"]),
    ("fa33-help-extra", "strict", "", "", "", ["--help", "extra"]),
    ("fa34-version-extra", "strict", "", "", "", ["--version", "extra"]),
    ("fa35-exponents-inline-value", "exit", "", "", "",
     ["--exponents=8", "12"]),
    ("fa36-bogus-short", "exit", "", "", "", ["-q", "12"]),
    ("fa37-bogus-long", "exit", "", "", "", ["--bogus", "12"]),
    # A5: factor.c readtoken delim is "\n\t " (several tokens per line).
    ("fa38-stdin-multi-space", "strict", "", "", "6 10 15", []),
    ("fa39-stdin-mixed-junk", "strict", "", "", "6 x 10", []),
    ("fa40-stdin-padded", "strict", "", "", "   6    10   ", []),
    # A5 promoted to strict with the BigUint path (GNU/GMP shape).
    ("fa41-stdin-beyond-u64", "strict", "", "", "18446744073709551616", []),
    # Arbitrary-precision operands (GNU 9.4 probes, 2026-11-17).
    ("fa42-beyond-u64-semiprime", "strict", "", "", "",
     ["18446744073709551617"]),
    ("fa43-beyond-u64-composite", "strict", "", "", "",
     ["99999999999999999999999"]),
    # GNU getopt_long abbreviation of --exponents.
    ("fa44-exponents-abbrev", "strict", "", "", "", ["--expo", "8"]),
    # 1.x documented -e alias (GNU has no -e; the shipped help keeps it).
    ("fa45-e-alias", "win", "", "", "", ["-e", "8"]),
    ("fa46-beyond-u64-exponents", "strict", "", "", "",
     ["-h", "18446744073709551616"]),
]

# `arch` — value rows are win (the machine name is platform-inherent);
# rc-only grammar rows are exit. help/version rows are win too: the
# dispatcher intercepts the brand token before arch sees it (ruling B,
# echo.tsv ec29/ec30 precedent), so there is no GNU text to compare.
arch_rows = [
    ("ar01-plain", "win", "", "", "", []),
    ("ar02-help", "win", "", "", "", ["--help"]),
    ("ar03-version", "win", "", "", "", ["--version"]),
    ("ar04-abbrev", "win", "", "", "", ["--ver"]),
    ("ar05-abbrev-hel", "win", "", "", "", ["--hel"]),
    ("ar06-extra-operand", "exit", "", "", "", ["foo"]),
    ("ar07-two-operands", "exit", "", "", "", ["a", "b"]),
    ("ar08-operand-then-help", "win", "", "", "", ["foo", "--help"]),
    ("ar09-bogus-short", "exit", "", "", "", ["-x"]),
    ("ar10-h-invalid", "note", "", "", "", ["-h"]),
    ("ar11-V-invalid", "note", "", "", "", ["-V"]),
    ("ar12-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("ar13-dashdash", "win", "", "", "", ["--"]),
    ("ar14-dashdash-help", "exit", "", "", "", ["--", "--help"]),
    ("ar15-dashdash-operand", "exit", "", "", "", ["--", "foo"]),
    ("ar16-dash-operand", "exit", "", "", "", ["-"]),
    ("ar17-empty-operand", "exit", "", "", "", ["@EMPTY@"]),
    ("ar18-bogus-eq", "exit", "", "", "", ["--bogus=1"]),
    ("ar19-version-extra", "win", "", "", "", ["--version", "extra"]),
    ("ar20-help-extra", "win", "", "", "", ["--help", "extra"]),
    ("ar21-help-version", "win", "", "", "", ["--help", "--version"]),
    ("ar22-version-help", "win", "", "", "", ["--version", "--help"]),
]

# `groups` — membership content is platform-inherent (NetUserGetGroups on
# both Windows sides), so value rows are win; unknown-user rows are exit
# (GNU rc 1 with matching wording on stderr). help/version rows are win as
# well: the dispatcher intercepts the brand token (ruling B, echo.tsv
# ec29/ec30 precedent).

NICE_CHILD_OK_SETUP = (
    "printf '#!/bin/sh\\nexit 0\\n' > cmd; chmod +x cmd; "
    "export PATH=\"$PWD:$PATH\""
)

nice_rows = [
    # nc01: bare nice prints the current niceness — a platform-bound value
    # (the Windows sides report the priority-class mapping, so a hosted
    # runner at BelowNormal prints 10 where the WSL oracle prints 0;
    # run 43679496077). rc is a stable GNU signal (always 0), so exit mode
    # keeps the oracle gate like mk19-default-template's random path.
    ("nc01-bare", "exit", "", "", "", []),
    ("nc02-n-no-command", "strict", "", "", "", ["-n", "2"]),
    ("nc03-n-empty-child", "strict", "", "", "", ["-n", "", "true"]),
    ("nc04-n-abc-child", "strict", "", "", "", ["-n", "abc", "true"]),
    ("nc05-n-x-child", "strict", "", "", "", ["-n", "x", "true"]),
    ("nc06-not-found", "strict", "", "", "", ["nosuchcmd123"]),
    ("nc07-not-found-adjusted", "strict", "", "", "", ["-n", "3", "nosuchcmd123"]),
    ("nc08-adjustment-long", "strict", "", "", "", ["--adjustment=5"]),
    ("nc09-child-exit3", "exit", NICE_CHILD_SETUP, "", "",
     ["-n", "5", "cmd", "/c", "exit", "3"]),
    ("nc10-child-plain", "exit", NICE_CHILD_OK_SETUP, "", "",
     ["cmd", "/c", "exit", "0"]),
    ("nc11-child-negative", "exit", NICE_CHILD_OK_SETUP, "", "",
     ["-n", "-5", "cmd", "/c", "exit", "0"]),
    ("nc12-child-clamped", "exit", NICE_CHILD_OK_SETUP, "", "",
     ["-n", "999", "cmd", "/c", "exit", "0"]),
    ("nc13-child-dashdash", "exit", NICE_CHILD_OK_SETUP, "", "",
     ["--", "cmd", "/c", "exit", "0"]),
    ("nc14-child-exit7", "exit", "printf '#!/bin/sh\\nexit 7\\n' > cmd; chmod +x cmd; export PATH=\"$PWD:$PATH\"",
     "", "", ["cmd", "/c", "exit", "7"]),
    ("nc15-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("nc16-n-50", "strict", "", "", "", ["-n", "50"]),
    ("nc17-n-minus-50", "strict", "", "", "", ["-n", "-50"]),
    ("nc18-n-plus", "strict", "", "", "", ["-n", "+3"]),
    ("nc19-help", "win", "", "", "", ["--help"]),
    ("nc20-version", "win", "", "", "", ["--version"]),
    ("nc21-child-eq1", "exit", "printf '#!/bin/sh\\nexit 1\\n' > cmd; chmod +x cmd; export PATH=\"$PWD:$PATH\"",
     "", "", ["cmd", "/c", "exit", "1"]),
]

# ---------------------------------------------------------------------------
# wave4b (#1488): sort — GNU sort.c (coreutils 9.4) semantics. The C shape
# contract is enforced by pinning LC_ALL=C in every row's env column (the
# GNU oracle side otherwise runs under the host locale). Multi-line inputs
# come from setup-created files (the stdin column cannot carry newlines);
# stdin rows are single-line only. The -R row is `win`: GNU shuffles with a
# per-run seeded MD5, the Rust side uses a fixed FNV-1a-64, so the ORDER
# differs from GNU by design while identical keys stay grouped (documented
# deviation in sort.rs); rc parity with the 1.x dispatcher is the gate.
# Every strict row mirrors a probed WSL oracle case
# (rust2/target/sort-probe/p1..p6.sh).
sort_rows = [
    ("so01-plain", "strict", "printf 'b\\na  c\\nab\\n' > s1", "LC_ALL=C", "", ["s1"]),
    ("so02-numeric-mixed", "strict",
     "printf '10\\n9\\n100\\n-1\\n+5\\n 7\\n  3x\\n\\nabc\\n' > s2", "LC_ALL=C", "", ["-n", "s2"]),
    ("so03-numeric-blanks", "strict", "printf ' 7\\n3\\n' > s3", "LC_ALL=C", "", ["-n", "s3"]),
    ("so04-numeric-decimals", "strict", "printf '1.5\\n1.\\n.5\\n-.5\\n' > s4", "LC_ALL=C", "", ["-n", "s4"]),
    ("so05-numeric-sci", "strict", "printf '1e2\\n99\\n' > s5", "LC_ALL=C", "", ["-n", "s5"]),
    ("so06-numeric-hex", "strict", "printf '0x10\\n2\\n' > s6", "LC_ALL=C", "", ["-n", "s6"]),
    ("so07-g-nan-inf", "strict", "printf 'NaN\\n1\\nnan\\n-inf\\ninf\\n' > s7", "LC_ALL=C", "", ["-g", "s7"]),
    ("so08-g-conv-error", "strict", "printf 'abc\\n2\\n' > s8", "LC_ALL=C", "", ["-g", "s8"]),
    ("so09-g-hex", "strict", "printf '0x10\\n2\\n' > s9", "LC_ALL=C", "", ["-g", "s9"]),
    ("so10-h-units", "strict",
     "printf '1K\\n2000\\n999M\\n1G\\n1023K\\n-1M\\n1R\\n1Q\\n1Y\\n' > s10", "LC_ALL=C", "", ["-h", "s10"]),
    ("so11-h-blanks-frac", "strict", "printf ' 2K\\n1.5M\\n' > s11", "LC_ALL=C", "", ["-h", "s11"]),
    ("so12-month-unknown", "strict",
     "printf 'dec\\nJan\\nJANX\\napril\\nmar\\nfoooo\\n\\nmar\\n' > s12", "LC_ALL=C", "", ["-M", "s12"]),
    ("so13-month-full", "strict", "printf 'JUNE\\nmay\\njuly\\n' > s13", "LC_ALL=C", "", ["-M", "s13"]),
    ("so14-dictionary", "strict", "printf 'a1\\nA2\\nB!\\nb\\n' > s14", "LC_ALL=C", "", ["-d", "s14"]),
    ("so15-fold", "strict", "printf 'b\\nA\\na\\nB\\n' > s15", "LC_ALL=C", "", ["-f", "s15"]),
    ("so16-nonprinting", "strict", "printf 'ab\\x01\\naab\\n' > s16", "LC_ALL=C", "", ["-i", "s16"]),
    ("so17-df", "strict", "printf 'A!\\na\\n' > s17", "LC_ALL=C", "", ["-df", "s17"]),
    ("so18-unique-lines", "strict", "printf 'b\\na\\nB\\na\\nc\\n' > s18", "LC_ALL=C", "", ["-u", "s18"]),
    ("so19-unique-fold", "strict", "printf 'b\\na\\nB\\na\\nc\\n' > s19", "LC_ALL=C", "", ["-u", "-f", "s19"]),
    ("so20-stable-key", "strict", "printf 'b 2\\na 2\\na 1\\n' > s20", "LC_ALL=C", "", ["-k1,1", "-s", "s20"]),
    ("so21-last-resort", "strict", "printf 'a 2\\nb 1\\na 1\\n' > s21", "LC_ALL=C", "", ["-k1,1", "s21"]),
    ("so22-reverse-key-inherit", "strict", "printf 'a 2\\nb 1\\na 1\\n' > s22", "LC_ALL=C", "", ["-k1,1", "-r", "s22"]),
    ("so23-reverse-global", "strict", "printf 'a 2\\nb 1\\na 1\\n' > s23", "LC_ALL=C", "", ["-r", "s23"]),
    ("so24-k2", "strict", "printf 'a b\\na  c\\nab\\n' > s24", "LC_ALL=C", "", ["-k2", "s24"]),
    ("so25-k2-comma", "strict", "printf 'a b\\na  c\\nab\\n' > s25", "LC_ALL=C", "", ["-k2,2", "s25"]),
    ("so26-k2b", "strict", "printf 'a b\\na  c\\nab\\n' > s26", "LC_ALL=C", "", ["-k2b,2b", "s26"]),
    ("so27-k-char", "strict", "printf 'ab\\naa\\n' > s27", "LC_ALL=C", "", ["-k1.2", "s27"]),
    ("so28-k1-blanks", "strict", "printf '  x y\\nz w\\n q  r\\n' > s28", "LC_ALL=C", "", ["-k1", "s28"]),
    ("so29-k1b", "strict", "printf '  x y\\nz w\\n q  r\\n' > s29", "LC_ALL=C", "", ["-k1b", "s29"]),
    ("so30-tab-numeric", "strict", "printf 'a:2\\na:10\\nb:1\\n' > s30", "LC_ALL=C", "", ["-t:", "-k2n", "s30"]),
    ("so31-tab-byte", "strict", "printf 'a:2\\na:10\\nb:1\\n' > s31", "LC_ALL=C", "", ["-t:", "-k2,2", "s31"]),
    ("so32-tab-empty-field", "strict", "printf '::a\\nb::c\\n' > s32", "LC_ALL=C", "", ["-t:", "-k1", "s32"]),
    ("so33-multi-key", "strict", "printf 'b a 1\\na b 0\\n' > s33", "LC_ALL=C", "", ["-k1,1", "-k3", "s33"]),
    ("so34-z", "strict", "printf 'b\\0a\\0' > s34", "LC_ALL=C", "", ["-z", "s34"]),
    ("so35-merge", "strict", "printf '1\\n3\\n5\\n' > m1; printf '2\\n4\\n6\\n' > m2", "LC_ALL=C", "",
     ["-m", "m1", "m2"]),
    ("so36-merge-u", "strict", "printf '1\\n1\\n3\\n' > m1; printf '1\\n2\\n' > m2", "LC_ALL=C", "",
     ["-m", "-u", "m1", "m2"]),
    ("so37-check-ok", "strict", "printf 'a\\nb\\nc\\n' > ck", "LC_ALL=C", "", ["-c", "ck"]),
    ("so38-check-disorder", "strict", "printf 'a\\nc\\nb\\n' > ck", "LC_ALL=C", "", ["-c", "ck"]),
    ("so39-check-quiet", "strict", "printf 'a\\nc\\nb\\n' > ck", "LC_ALL=C", "", ["-C", "ck"]),
    ("so40-check-u-dup", "strict", "printf 'a\\na\\n' > ck", "LC_ALL=C", "", ["-c", "-u", "ck"]),
    ("so41-check-reverse", "strict", "printf 'c\\na\\nb\\n' > ck", "LC_ALL=C", "", ["-c", "-r", "ck"]),
    ("so42-check-stable", "strict", "printf 'a 2\\na 1\\nb\\n' > ck", "LC_ALL=C", "",
     ["-c", "-s", "-k1,1", "ck"]),
    ("so43-check-two-files", "strict", "printf 'a\\n' > c1; printf 'a\\n' > c2", "LC_ALL=C", "",
     ["-c", "c1", "c2"]),
    ("so44-check-with-o", "strict", "printf 'a\\n' > ck", "LC_ALL=C", "", ["-c", "-o", "out", "ck"]),
    ("so45-check-cC", "strict", "", "LC_ALL=C", "", ["-cC"]),
    ("so46-o-inplace", "strict", "printf 'b\\na\\n' > io1", "LC_ALL=C", "", ["-o", "io1", "io1"]),
    ("so47-o-missing-dir", "strict", "printf 'a\\n' > oin", "LC_ALL=C", "", ["-o", "nodirxx/out", "oin"]),
    ("so48-missing-file", "strict", "", "LC_ALL=C", "", ["nosuchfile"]),
    ("so49-dir-operand", "strict", "mkdir -p sdir", "LC_ALL=C", "", ["sdir"]),
    ("so50-two-files", "strict", "printf 'b\\n' > f1; printf 'a\\n' > f2", "LC_ALL=C", "", ["f1", "f2"]),
    ("so51-noeol", "strict", "printf 'b\\na' > s51", "LC_ALL=C", "", ["s51"]),
    ("so52-k-missing-field", "strict", "printf 'a\\nb\\n' > s52", "LC_ALL=C", "", ["-k9,9", "s52"]),
    ("so53-pluspos", "strict", "printf '5\\n3\\n' > s53", "LC_ALL=C", "", ["+0", "s53"]),
    ("so54-pluspos-n", "strict", "printf 'x10\\nx9\\n' > s54", "LC_ALL=C", "", ["+0n", "s54"]),
    ("so55-pluspos-end", "strict", "printf '5 6\\n3 4\\n7\\n' > s55", "LC_ALL=C", "", ["+1", "-1", "s55"]),
    ("so56-pluspos-invalid-file", "strict", "", "LC_ALL=C", "", ["+0x"]),
    ("so57-k0-error", "strict", "", "LC_ALL=C", "", ["-k0"]),
    ("so58-kchar0-error", "strict", "", "LC_ALL=C", "", ["-k1.0"]),
    ("so59-kcomma0-error", "strict", "", "LC_ALL=C", "", ["-k1,0"]),
    ("so60-tab-empty-error", "strict", "", "LC_ALL=C", "", ["-t", "@EMPTY@"]),
    ("so61-tab-multi-error", "strict", "", "LC_ALL=C", "", ["-txx"]),
    ("so62-nd-error", "strict", "", "LC_ALL=C", "", ["-nd"]),
    ("so63-per-key-ok", "strict", "printf 'a b\\n' > s63", "LC_ALL=C", "", ["-k1n", "-k2M", "s63"]),
    ("so64-sort-word", "strict", "printf '10\\n9\\n' > s64", "LC_ALL=C", "", ["--sort=numeric", "s64"]),
    ("so65-sort-word-bad", "strict", "", "LC_ALL=C", "", ["--sort=bogus"]),
    ("so66-check-word-bad", "strict", "", "LC_ALL=C", "", ["--check=bogus"]),
    ("so67-V", "strict", "printf 'a5\\na1\\na10\\na2\\n' > s67", "LC_ALL=C", "", ["-V", "s67"]),
    ("so68-V-tilde", "strict", "printf '1.0~\\n1.0\\n' > s68", "LC_ALL=C", "", ["-V", "s68"]),
    ("so69-S-valid", "strict", "printf 'b\\na\\n' > s69", "LC_ALL=C", "", ["-S100k", "s69"]),
    ("so70-S-bad-suffix", "strict", "", "LC_ALL=C", "", ["-S1X"]),
    ("so71-parallel-zero", "strict", "", "LC_ALL=C", "", ["--parallel=0"]),
    ("so72-batch-size-zero", "strict", "", "LC_ALL=C", "", ["--batch-size=0"]),
    ("so73-y-detached-file", "strict", "", "LC_ALL=C", "", ["-y", "zz"]),
    ("so74-y-attached", "strict", "printf 'b\\na\\n' > s74", "LC_ALL=C", "", ["-y100", "s74"]),
    ("so75-debug-with-c", "strict", "printf 'a\\n' > ck", "LC_ALL=C", "", ["--debug", "-c", "ck"]),
    ("so76-random-source-missing", "strict", "printf 'b\\na\\n' > s76", "LC_ALL=C", "",
     ["-R", "--random-source=nope-rs", "s76"]),
    ("so77-tab-nul", "strict", "printf 'a\\0z\\nb\\0y\\n' > s77", "LC_ALL=C", "",
     ["-t", "\\0", "-k2", "s77"]),
    ("so78-key-empty-error", "strict", "", "LC_ALL=C", "", ["--key="]),
    ("so79-check-stdin-sorted", "strict", "", "LC_ALL=C", "", ["-c"]),
    ("so80-random", "win", "printf 'b\\na\\na\\nc\\n' > s80", "LC_ALL=C", "", ["-R", "s80"]),
    ("so81-help", "strict", "", "LC_ALL=C", "", ["--help"]),
    ("so82-version", "strict", "", "LC_ALL=C", "", ["--version"]),
    ("so83-unknown-opt", "strict", "", "LC_ALL=C", "", ["--bogus"]),
    ("so84-stdin-ignored-flag", "strict", "", "LC_ALL=C", "zz", ["--parallel=2"]),
    ("so85-files0-basic", "strict",
     "printf 'c\\na\\n' > a.txt; printf 'b\\nd\\n' > b.txt; "
     "printf 'a.txt\\0b.txt\\0' > l.bin", "LC_ALL=C", "", ["--files0-from", "l.bin"]),
    ("so86-files0-empty", "strict", "printf '' > l.bin", "LC_ALL=C", "", ["--files0-from", "l.bin"]),
    ("so87-files0-zero-name", "strict", "printf '\\0' > l.bin", "LC_ALL=C", "",
     ["--files0-from", "l.bin"]),
    ("so88-files0-dash-name", "strict", "printf -- '-\\0' > l.bin", "LC_ALL=C", "",
     ["--files0-from", "l.bin"]),
    ("so89-files0-with-operand", "strict",
     "printf 'a\\n' > a.txt; printf 'a.txt\\0' > l.bin", "LC_ALL=C", "",
     ["--files0-from", "l.bin", "a.txt"]),
    ("so90-files0-missing-list", "strict", "", "LC_ALL=C", "", ["--files0-from", "nosuch.bin"]),
    ("so91-files0-tail-no-nul", "strict",
     "printf 'c\\na\\n' > a.txt; printf 'b\\nd\\n' > b.txt; "
     "printf 'a.txt\\0b.txt' > l.bin", "LC_ALL=C", "", ["--files0-from", "l.bin"]),
    ("so92-files0-mid-zero-name", "strict",
     "printf 'c\\na\\n' > a.txt; printf 'a.txt\\0\\0a.txt\\0' > l.bin", "LC_ALL=C", "",
     ["--files0-from", "l.bin"]),
    ("so93-files0-repeat-last-wins", "strict",
     "printf 'c\\na\\n' > a.txt; printf 'b\\nd\\n' > b.txt; "
     "printf 'a.txt\\0' > l1.bin; printf 'b.txt\\0' > l2.bin", "LC_ALL=C", "",
     ["--files0-from", "l1.bin", "--files0-from", "l2.bin"]),
    ("so94-random-source-order", "strict",
     "printf 'fixed random source\\n' > seed.bin; "
     "printf 'alpha 1\\nbravo 1\\nalpha 2\\ncharlie 1\\nbravo 2\\n' > r.txt",
     "LC_ALL=C", "", ["-R", "--random-source=seed.bin", "-k1,1", "r.txt"]),
    ("so95-random-source-reverse", "strict",
     "printf 'fixed random source\\n' > seed.bin; "
     "printf 'alpha\\nbravo\\ncharlie\\ndelta\\necho\\nfoxtrot\\n' > r2.txt",
     "LC_ALL=C", "", ["--random-sort", "--random-source", "seed.bin", "-r", "r2.txt"]),
    ("so96-random-source-short", "strict",
     "printf '0123456789abcde' > s15.bin; printf 'a\\nb\\n' > r.txt", "LC_ALL=C", "",
     ["-R", "--random-source=s15.bin", "r.txt"]),
    ("so97-random-source-dir", "strict",
     "mkdir sd; printf 'a\\nb\\n' > r.txt", "LC_ALL=C", "",
     ["-R", "--random-source=sd", "r.txt"]),
    ("so98-random-source-duplicate", "strict",
     "printf '0123456789abcdef' > s16.bin; printf '0123456789abcdeX' > s16b.bin; "
     "printf 'a\\nb\\n' > r.txt", "LC_ALL=C", "",
     ["-R", "--random-source=s16.bin", "--random-source=s16b.bin", "r.txt"]),
    ("so99-batch-size-too-large", "strict", "", "LC_ALL=C", "", ["--batch-size=99999"]),
    ("so100-buffer-size-iec", "strict", "printf 'b\\na\\n' > b.txt", "LC_ALL=C", "",
     ["--buffer-size=2MiB", "b.txt"]),
    ("so101-buffer-size-bad", "strict", "", "LC_ALL=C", "", ["--buffer-size=bad"]),
    ("so102-compress-program-empty", "strict", "printf 'b\\na\\n' > b.txt", "LC_ALL=C", "",
     ["--compress-program=", "b.txt"]),
    ("so103-temporary-directory-unused", "strict", "printf 'b\\na\\n' > b.txt", "LC_ALL=C", "",
     ["--temporary-directory=missing", "b.txt"]),
    # --debug annotation is still a tracked gap (no GNU shape yet); keep the
    # record-only row until the annotation port lands.
    ("so76-debug-annotation", "strict", "printf 'b\\na\\n' > sdg", "LC_ALL=C", "", ["--debug", "sdg"]),
    # --debug over the key shapes: a numeric key narrows the underline to the
    # numeric span (so104), the obsolescent +POS -POS key form (so105) and -u
    # suppressing the last-resort whole-line underline (so106).
    ("so104-debug-key-numeric", "strict",
     "printf 'b 2\\na 10\\na 1\\n' > dn.txt", "LC_ALL=C", "",
     ["--debug", "-k1,1n", "dn.txt"]),
    ("so105-debug-obsolescent", "strict",
     "printf 'b 2\\na 10\\na 1\\n' > do.txt", "LC_ALL=C", "",
     ["--debug", "+1", "-2", "do.txt"]),
    ("so106-debug-unique", "strict",
     "printf 'b 2\\na 2\\na 1\\n' > du.txt", "LC_ALL=C", "",
     ["--debug", "-u", "-k1,1", "du.txt"]),
    # GNU sort opens operands verbatim: '*.txt' is not expanded by the
    # program (probed WSL 9.4), it reaches open() as a literal name.
    ("so107-wildcard-literal", "strict",
     "printf 'cherry\\napple\\n' > file1.txt; "
     "printf 'banana\\ndate\\n' > file2.txt", "LC_ALL=C", "", ["*.txt"]),
]

CSPLIT_F = "printf 'a\\nb\\n--\\nc\\nd\\n--\\ne\\n' > f.txt"

CSPLIT_G = "printf 'Header\\nl1\\nl2\\nFooter\\nl3\\nHeader\\nl4\\n' > g.txt"

PK_SETUP_REG = "touch regfile; mkdir -p missingdir/inner"

PTX_SETUP_HW = "printf 'hello world\\n' > hw.txt; printf 'one\\n' > o.txt"

SHUF_SETUP = ("printf 'a\\nb\\nc\\nd\\ne\\n' > f5.txt; "
    "printf '1\\n2\\n3\\n4\\n5\\n6\\n7\\n8\\n9\\n10\\n11\\n12\\n13\\n14\\n15\\n16\\n17\\n18\\n19\\n20\\n' > n20.txt; "
    "printf '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef' > seed.bin")


groups_rows = [
    ("gr01-self", "win", "", "", "", []),
    ("gr02-dashdash-self", "win", "", "", "", ["--"]),
    ("gr03-named-missing", "exit", "", "", "", ["nosuchuser123"]),
    ("gr04-empty-named", "exit", "", "", "", ["@EMPTY@"]),
    ("gr05-two-missing", "exit", "", "", "", ["nosuch1", "nosuch2"]),
    ("gr06-named-win-parity", "win", "", "", "", ["Administrator"]),
    ("gr07-named-win-two", "win", "", "", "", ["Administrator", "cmx"]),
    ("gr08-help", "win", "", "", "", ["--help"]),
    ("gr09-version", "win", "", "", "", ["--version"]),
    ("gr10-version-help", "win", "", "", "", ["--version", "--help"]),
    ("gr11-bogus-short", "exit", "", "", "", ["-x"]),
    ("gr12-h-note", "note", "", "", "", ["-h"]),
    ("gr13-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("gr14-dashdash-named", "exit", "", "", "", ["--", "nosuch123"]),
    ("gr15-bogus-eq", "exit", "", "", "", ["--bogus=1"]),
    ("gr16-dash-operand", "exit", "", "", "", ["-"]),
    ("gr17-mixed-first-ok", "win", "", "", "", ["cmx", "nosuch123"]),
    ("gr18-upper-operand", "exit", "", "", "", ["NOSUCH123"]),
    ("gr19-self-extra-env", "win", "", "", "", []),
    ("gr20-help-extra", "win", "", "", "", ["--help", "x"]),
    ("gr21-version-extra", "win", "", "", "", ["--version", "x"]),
    ("gr22-numeric-operand", "exit", "", "", "", ["12345"]),
]

NH_SHEBANG_SETUP = "printf '#!/bin/sh\\nexit 6\\n' > hi.sh; chmod +x hi.sh"
NH_SHEBANG_BAD_INTERP_SETUP = "printf '#!/bin/no-such-interp-xyz\\necho never\\n' > bad.sh; chmod +x bad.sh"
NH_PLAIN_SETUP = "printf 'not a script\\n' > plain.txt; chmod +x plain.txt"
nohup_rows = [
    # Windows has no standalone true.exe image for a child spawn;
    # GNU rc 0, Rust/C++ 127 (parity) -> win
    ("nh01-run-true", "win", "", "", "", ["true"]),
    ("nh02-run-false", "win", "", "", "", ["false"]),
    ("nh03-run-echo", "strict", "", "", "", ["echo", "hi"]),
    ("nh04-not-found", "strict", "", "", "", ["nosuchcmd123"]),
    ("nh05-missing-operand", "strict", "", "", "", []),
    ("nh06-posixly-correct", "strict", "", "POSIXLY_CORRECT=1", "", []),
    ("nh07-empty-command", "strict", "", "", "", [""]),
    ("nh08-child-rc-seven", "strict", "", "", "", ["sh", "-c", "exit 7"]),
    ("nh09-help", "win", "", "", "", ["--help"]),
    ("nh10-version", "win", "", "", "", ["--version"]),
    ("nh11-short-h", "strict", "", "", "", ["-h"]),
    # GNU nohup parses LEADING options only (optstring "+"): --bogus after
    # the command is the child's argument. The C++ dispatcher's option
    # grammar may differ -> win (rc parity with the product exe).
    ("nh12-unknown-long", "strict", "", "", "", ["--bogus", "true"]),
    ("nh13-child-cmd-exe", "win", "", "", "", ["cmd", "/c", "exit", "5"]),
    ("nh14-extra-child-args", "win", "", "", "", ["true", "extra", "args"]),
    ("nh15-dashdash-consumed", "win", "", "", "", ["--", "true"]),
    ("nh16-dashdash-only", "strict", "", "", "", ["--"]),
    ("nh17-invalid-short", "strict", "", "", "", ["-5", "true"]),
    ("nh18-lead-version-extra", "win", "", "", "", ["--version", "extra"]),
    ("nh19-child-exit-zero", "strict", "", "", "", ["sh", "-c", "exit 0"]),
    ("nh20-child-echo-abc", "strict", "", "", "", ["sh", "-c", "echo abc"]),
    ("nh21-child-dashdash-arg", "win", "", "", "", ["true", "--", "x"]),
    ("nh22-posixly-empty", "strict", "", "POSIXLY_CORRECT=", "", []),
    ("nh23-short-h-with-cmd", "strict", "", "", "", ["-h", "true"]),
    ("nh24-version-then-help", "win", "", "", "", ["--version", "--help"]),
    # ---- #1587: non-PE child resolution (same spawn family as timeout) ----
    # a shebang script child launches through its interpreter (strict:
    # empty stdout both sides, the status gates)
    ("nh25-shebang-exit", "strict", NH_SHEBANG_SETUP, "", "", ["./hi.sh"]),
    # a missing shebang interpreter is the kernel's ENOENT -> 127 wording
    ("nh26-shebang-missing-interp", "strict", NH_SHEBANG_BAD_INTERP_SETUP, "", "", ["./bad.sh"]),
    # a found file with no image magic and no #! is the ENOEXEC analog:
    # 126 "Exec format error" (win mode: glibc execvp would sh-fallback)
    ("nh27-nonpe-badformat", "win", NH_PLAIN_SETUP, "", "", ["./plain.txt"]),
    # a directory operand is EACCES: 126 "Permission denied" (probed GNU)
    ("nh28-dir-operand", "strict", "", "", "", ["."]),
    # ---- terminal faces (StdioMeta injection lane) ----
    # The harness always redirects all three streams (< .stdin > .out
    # 2> .err), so no pty exists on ANY side and GNU takes the same
    # no-redirect path: the classification probes are strict. The
    # face-dependent shapes stay `note` records — the host cannot
    # allocate a pty in-harness; real console evidence is the ConPTY
    # probe (rust2/gate/conpty-nohup.py) mirrored by WSL `script`
    # typescripts (target/probe/nohup-tty.sh).
    ("nh29-tty-class-probe", "strict", "", "", "",
     ["sh", "-c",
      "for f in 0 1 2; do [ -t $f ] && echo \"$f tty\" || echo \"$f notty\"; done"]),
    ("nh30-nohup-out-absent", "strict", "", "", "",
     ["sh", "-c", "ls nohup.out 2>/dev/null || echo absent"]),
    # under a real console GNU feeds the child /dev/null: the read sees
    # EOF instead of the piped "zz" bytes — record-only here.
    ("nh31-stdin-read-record", "note", "", "", "zz",
     ["sh", "-c", "read x; echo \"read=$x\""]),
    # under a real console stdout is a tty: GNU appends to nohup.out and
    # notices on stderr instead of passing "hi" through — record-only.
    ("nh32-append-face-record", "note", "", "", "",
     ["sh", "-c", "echo hi"]),
]

pathchk_rows = [
    ("pk01-ok", "strict", "", "", "", ["ok.txt"]),
    ("pk02-missing-chain", "strict", "", "", "", ["nosuch/name.txt"]),
    ("pk03-enotdir", "strict", PK_SETUP_REG, "", "", ["regfile/file"]),
    ("pk04-missing-dir-ok", "strict", PK_SETUP_REG, "", "", ["missingdir/inner/x"]),
    ("pk05-empty-default", "strict", "", "", "", [""]),
    ("pk06-empty-p", "strict", "", "", "", ["-p", ""]),
    ("pk07-empty-P", "strict", "", "", "", ["-P", ""]),
    ("pk08-dash-start", "strict", "", "", "", ["-P", "--", "-x"]),
    ("pk09-dash-mid", "strict", "", "", "", ["-P", "a/-b"]),
    ("pk10-256-comp", "strict", "", "", "", ["a" * 256]),
    ("pk11-255-comp", "strict", "", "", "", ["a" * 255]),
    ("pk12-p-255", "strict", "", "", "", ["-p", "a" * 255]),
    ("pk13-p-14-ok", "strict", "", "", "", ["-p", "a" * 14]),
    ("pk14-p-15", "strict", "", "", "", ["-p", "a" * 15]),
    ("pk15-p-space", "strict", "", "", "", ["-p", "a b"]),
    ("pk16-p-colon", "strict", "", "", "", ["-p", "a:b"]),
    ("pk17-p-portable-set", "strict", "", "", "", ["-p", "a9._-b/c"]),
    ("pk18-no-operand", "strict", "", "", "", []),
    ("pk19-reserved-con", "win", "", "", "", ["CON"]),
    ("pk20-p-con-posix", "strict", "", "", "", ["-p", "CON"]),
    ("pk21-star-char", "win", "", "", "", ["a*b"]),
    ("pk22-portability-two", "strict", "", "", "", ["--portability", "x?", ""]),
    ("pk23-trailing-slash", "strict", "", "", "", ["a/b/"]),
    ("pk24-dot", "strict", "", "", "", ["."]),
    ("pk25-dotdot", "strict", "", "", "", [".."]),
    ("pk26-P-dash-only", "strict", "", "", "", ["-P", "-"]),
    ("pk27-help", "strict", "", "", "", ["--help"]),
    ("pk28-version", "strict", "", "", "", ["--version"]),
    ("pk29-two-one-bad", "strict", PK_SETUP_REG, "", "", ["okname", "regfile/file"]),
    ("pk30-reserved-stem", "win", "", "", "", ["con.txt"]),
    ("pk31-short-h-rejected", "strict", "", "", "", ["-h"]),
]

ptx_rows = [
    ("px01-dumb-two-words", "strict", PTX_SETUP_HW, "", "", ["hw.txt"]),
    ("px02-dumb-one-word", "strict", PTX_SETUP_HW, "", "", ["o.txt"]),
    ("px03-roff", "strict", PTX_SETUP_HW, "", "", ["-O", "hw.txt"]),
    ("px04-tex", "strict", PTX_SETUP_HW, "", "", ["-T", "hw.txt"]),
    ("px05-macro-rename", "strict", PTX_SETUP_HW, "", "", ["-M", "zz", "-O", "hw.txt"]),
    ("px06-format-r-abbrev", "strict", PTX_SETUP_HW, "", "", ["--format=r", "hw.txt"]),
    ("px07-format-t-abbrev", "strict", PTX_SETUP_HW, "", "", ["--format=t", "hw.txt"]),
    ("px08-format-bad", "strict", PTX_SETUP_HW, "", "", ["--format=bad", "hw.txt"]),
    ("px09-width-bad", "strict", PTX_SETUP_HW, "", "", ["-w", "xyz", "hw.txt"]),
    ("px10-gap-zero", "strict", PTX_SETUP_HW, "", "", ["-g", "0", "hw.txt"]),
    ("px11-empty-input", "strict", "printf '' > empty.txt", "", "", ["empty.txt"]),
    ("px12-missing-file", "strict", "", "", "", ["nofile.txt"]),
    ("px13-dir-operand", "strict", "", "", "", ["."]),
    ("px14-stdin", "strict", "", "", "x y\\n", []),
    ("px15-auto-ref", "win", PTX_SETUP_HW, "", "", ["-A", "o.txt"]),
    ("px16-right-refs", "win", PTX_SETUP_HW, "", "", ["-R", "-A", "hw.txt"]),
    ("px17-traditional-format", "win", PTX_SETUP_HW, "", "", ["-G", "hw.txt"]),
    ("px18-multiline-wrap", "win",
     "printf 'The quick brown fox\\njumps over the lazy dog\\n' > t1.txt", "", "", ["t1.txt"]),
    ("px19-narrow-grid", "win",
     "printf 'aaa bbb ccc ddd\\n' > ab.txt", "", "", ["-w", "40", "ab.txt"]),
    ("px20-ignore-case-plain", "strict", PTX_SETUP_HW, "", "", ["-f", "hw.txt"]),
    # WinuxCmd -C extension: GNU rejects, C++ prints banner rc 0 -> win
    ("px21-copyright-ext", "win", "", "", "", ["-C"]),
    ("px22-help", "strict", "", "", "", ["--help"]),
    ("px23-version", "strict", "", "", "", ["--version"]),
    ("px24-ignore-file", "strict",
     PTX_SETUP_HW + "; printf 'hello' > ig.txt", "", "", ["-i", "ig.txt", "hw.txt"]),
    ("px25-only-file", "strict",
     PTX_SETUP_HW + "; printf 'hello' > on.txt", "", "", ["-o", "on.txt", "hw.txt"]),
    ("px26-trunc-flag-narrow", "win",
     "printf 'aaa bbb ccc ddd\\n' > ab.txt", "", "", ["-F", "...", "-w", "20", "ab.txt"]),
    ("px27-gap-one-narrow", "win",
     "printf 'aaa bbb ccc ddd\\n' > ab.txt", "", "", ["-g", "1", "-w", "40", "ab.txt"]),
    ("px28-two-files", "win", PTX_SETUP_HW, "", "", ["o.txt", "hw.txt"]),
    ("px29-short-h-rejected", "strict", "", "", "", ["-h"]),
]

shuf_rows = [
    ("su01-rs-file", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "f5.txt"]),
    ("su02-rs-head", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "5", "n20.txt"]),
    ("su03-rs-range", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-i", "1-10"]),
    ("su04-rs-range-head", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-i", "0-9", "-n", "3"]),
    ("su05-rs-repeat-echo", "strict", SHUF_SETUP, "", "",
     ["--random-source=seed.bin", "-r", "-n", "6", "-e", "a", "b", "c"]),
    ("su06-rs-zero-term", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-z", "-i", "1-5"]),
    ("su07-rs-output-file", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-o", "out.txt", "-i", "1-5"]),
    ("su08-rs-head-over-pop", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "100", "-i", "1-3"]),
    ("su09-rs-head-over-lines", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "10", "f5.txt"]),
    ("su10-rs-dup-records", "strict",
     "printf 'a\\na\\nb\\n' > d.txt; printf 'abc' > seed.bin", "", "",
     ["--random-source=seed.bin", "d.txt"]),
    ("su11-rs-head-two", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "2", "f5.txt"]),
    ("su12-empty-file", "strict", "printf '' > empty.txt; printf 'x' > seed.bin", "", "",
     ["--random-source=seed.bin", "empty.txt"]),
    ("su13-repeat-empty", "strict", "printf '' > empty.txt", "", "", ["-r", "-n", "2", "empty.txt"]),
    ("su14-missing-file", "strict", "", "", "", ["nosuch-shuf-file"]),
    ("su15-range-reversed", "strict", "", "", "", ["-i", "5-1"]),
    ("su16-range-alpha", "strict", "", "", "", ["-i", "abc"]),
    ("su17-range-overflow", "strict", "", "", "", ["-i", "1-99999999999999999999999"]),
    ("su18-echo-with-range", "strict", "", "", "", ["-e", "-i", "1-3"]),
    ("su19-range-extra", "strict", "", "", "", ["-i", "1-3", "extra"]),
    ("su20-two-files", "strict", "printf 'a\\n' > f1", "", "", ["f1", "f1"]),
    ("su21-count-bad", "strict", "", "", "", ["-n", "xyz", "-i", "1-5"]),
    ("su22-count-zero", "strict", "", "", "", ["-n", "0", "-i", "1-5"]),
    ("su23-count-zero-output", "strict", "", "", "", ["-n", "0", "-o", "o.txt", "-i", "1-5"]),
    ("su24-multiple-ranges", "strict", "", "", "", ["-i", "1-2", "-i", "3-4"]),
    ("su25-output-same-twice", "strict", "", "", "", ["-o", "o1", "-o", "o1", "-i", "1-2"]),
    ("su26-output-diff", "strict", "", "", "", ["-o", "a", "-o", "b", "-i", "1-2"]),
    # WinuxCmd --random-seed extension: GNU rejects the option, C++ accepts
    ("su27-seed-ext", "win", "", "", "", ["--random-seed", "x", "-i", "1-5"]),
    # seed+source mutual exclusion: GNU dies on --random-seed unrecognized
    # (rc 1, empty stdout) = Rust/C++ rc -> strict
    ("su28-seed-source-exclusive", "strict",
     "printf 'abc' > seed.bin", "", "",
     ["--random-seed", "x", "--random-source=seed.bin", "-i", "1-2"]),
    ("su29-short-h-rejected", "strict", "", "", "", ["-h"]),
    ("su30-help", "strict", "", "", "", ["--help"]),
    ("su31-version", "strict", "", "", "", ["--version"]),
    # GNU xstrtoumax tolerates the space; the C++/Rust value model rejects
    ("su32-range-space", "win", "", "", "", ["-i", " 1-3"]),
    ("su33-rs-stdin-dash", "strict", SHUF_SETUP, "", "p\\nq\\n", ["--random-source=seed.bin", "-"]),
    ("su34-rs-no-trailing-nl", "strict", SHUF_SETUP, "", "x\\ny", ["--random-source=seed.bin", "-"]),
    ("su35-rs-exhausted-shuffle", "strict",
     "printf '\\001' > one.bin; printf '1\\n2\\n3\\n4\\n' > 4l.txt", "", "",
     ["--random-source=one.bin", "4l.txt"]),
    ("su36-echo-empty-arg", "strict", "", "", "", ["-e", ""]),
    # default-RNG order is nondeterministic on both sides -> exit
    ("su37-zero-term-echo", "exit", "", "", "", ["-z", "-e", "a", "b"]),
    ("su38-dir-operand", "strict", "mkdir d1", "", "", ["d1"]),
    ("su39-source-missing", "strict", "", "", "", ["--random-source=nosuch.bin", "-i", "1-3"]),
    ("su40-unknown-long", "strict", "", "", "", ["--bogus", "-i", "1-2"]),
]

who_rows = [
    # session content is the Windows WTS value model
    ("wh01-current", "win", "", "", "", []),
    ("wh02-missing-file-silent", "strict", "", "", "", ["who-nosuch-utmp"]),
    ("wh03-count", "win", "", "", "", ["-q"]),
    ("wh04-heading", "win", "", "", "", ["-H"]),
    ("wh05-heading-long", "win", "", "", "", ["-H", "-u"]),
    ("wh06-users-long", "win", "", "", "", ["-u"]),
    ("wh07-mesg-w", "win", "", "", "", ["-w"]),
    ("wh08-mesg-T", "win", "", "", "", ["-T"]),
    ("wh09-am-i", "win", "", "", "", ["am", "i"]),
    ("wh10-m-flag", "win", "", "", "", ["-m"]),
    ("wh11-extra-operand", "strict", "", "", "", ["a", "b", "c"]),
    ("wh12-unknown-long", "strict", "", "", "", ["--bogus"]),
    ("wh13-all-view", "win", "", "", "", ["-a"]),
    ("wh14-all-long", "win", "", "", "", ["--all"]),
    ("wh15-boot-view", "win", "", "", "", ["-b"]),
    ("wh16-runlevel-view", "win", "", "", "", ["--runlevel"]),
    ("wh17-writable-view", "win", "", "", "", ["--writable"]),
    ("wh18-lookup-view", "win", "", "", "", ["--lookup"]),
    ("wh19-short-h", "strict", "", "", "", ["-h"]),
    ("wh20-help", "strict", "", "", "", ["--help"]),
    ("wh21-version", "strict", "", "", "", ["--version"]),
    ("wh22-existing-file-operand", "win", "printf 'garbage' > utmp.file", "", "", ["utmp.file"]),
    ("wh23-short-flag", "win", "", "", "", ["-s"]),
    ("wh24-message-alias", "win", "", "", "", ["--message"]),
    ("wh25-heading-count", "win", "", "", "", ["-H", "-q"]),
    ("wh26-heading-missing-file", "win", "", "", "", ["-H", "who-nosuch-utmp"]),
]
csplit_rows = [
    ("cs01-regex-split", "strict", CSPLIT_F, "", "", ["f.txt", "/--/"]),
    ("cs02-line-splits", "strict", CSPLIT_F, "", "", ["f.txt", "2", "4"]),
    ("cs03-regex-empty-first", "strict", CSPLIT_G, "", "", ["g.txt", "/Header/"]),
    ("cs04-percent-skip", "strict", CSPLIT_G, "", "", ["g.txt", "%Header%"]),
    ("cs05-repeat-star", "strict", CSPLIT_G, "", "", ["g.txt", "/Header/", "{*}"]),
    ("cs06-repeat-one", "strict", CSPLIT_F, "", "", ["f.txt", "/--/", "{1}"]),
    ("cs07-suppress-matched", "strict", CSPLIT_G, "", "",
     ["--suppress-matched", "g.txt", "/Header/"]),
    ("cs08-elide-nomatch", "strict", CSPLIT_G, "", "", ["-z", "g.txt", "/nomatch/", "/Header/"]),
    ("cs09-prefix-digits-quiet", "strict", CSPLIT_F, "", "", ["-f", "ch", "-n", "3", "-s", "f.txt", "/--/"]),
    ("cs10-suffix-d02d", "strict", CSPLIT_F, "", "", ["-b", "%02d", "f.txt", "/--/"]),
    ("cs11-suffix-octal", "strict", CSPLIT_F, "", "", ["-b", "%03o", "-s", "f.txt", "/--/"]),
    ("cs12-offset-plus", "strict", CSPLIT_G, "", "", ["g.txt", "/l1/", "/Header/+1"]),
    ("cs13-offset-minus", "strict", CSPLIT_G, "", "", ["g.txt", "/l1/", "/Header/-1"]),
    ("cs14-match-not-found", "strict", CSPLIT_F, "", "", ["f.txt", "/zzz/"]),
    ("cs15-out-of-range", "strict", CSPLIT_F, "", "", ["f.txt", "99"]),
    ("cs16-line-zero", "strict", CSPLIT_F, "", "", ["f.txt", "0"]),
    ("cs17-decreasing-lines", "strict", CSPLIT_F, "", "", ["f.txt", "4", "2"]),
    ("cs18-equal-lines", "strict", CSPLIT_F, "", "", ["f.txt", "2", "2"]),
    ("cs19-repeat-bad-brace", "strict", CSPLIT_F, "", "", ["f.txt", "/--/", "{1"]),
    ("cs20-invalid-regex", "strict", CSPLIT_F, "", "", ["f.txt", "/[a/"]),
    ("cs21-no-operands", "strict", "", "", "", []),
    ("cs22-no-pattern", "strict", CSPLIT_F, "", "", ["f.txt"]),
    ("cs23-missing-file", "strict", "", "", "", ["nosuch.txt", "1"]),
    ("cs24-empty-pattern", "strict", CSPLIT_F, "", "", ["f.txt", ""]),
    ("cs25-escaped-slash-regex", "strict", CSPLIT_F, "", "", ["f.txt", "/ab\\/cd/"]),
    ("cs26-suppress-offset", "strict", CSPLIT_G, "", "",
     ["--suppress-matched", "g.txt", "/l1/", "/Header/+1"]),
    ("cs27-keep-files", "strict", CSPLIT_F, "", "", ["-k", "f.txt", "/zzz/"]),
    ("cs28-quiet", "strict", CSPLIT_F, "", "", ["-q", "f.txt", "/--/"]),
    ("cs29-stdin-input", "strict", CSPLIT_F, "", "a\\nb\\n--\\nc\\nd\\n--\\ne\\n", ["-", "/--/"]),
    ("cs30-digits-3", "strict", CSPLIT_F, "", "", ["-n", "3", "f.txt", "/--/"]),
    ("cs31-empty-prefix", "strict", CSPLIT_F, "", "", ["-f", "", "f.txt", "/--/"]),
    ("cs32-crlf-bytes", "strict", "printf 'x\\r\\n--\\r\\ny\\r\\n' > w.txt", "", "",
     ["w.txt", "/--/"]),
    ("cs33-short-h-rejected", "strict", "", "", "", ["-h"]),
    # GNU csplit opens FILE verbatim: '*.txt' is not a glob (9.4 probe:
    # "cannot open '*.txt' for reading: No such file or directory", rc 1).
    ("cs34-wildcard-literal", "strict",
     "printf 'line1\\nseparator\\n' > a.txt; printf 'line2\\nseparator\\n' > b.txt",
     "", "", ["*.txt", "/separator/"]),
    # ---- BRE dialect: `+`/`?` are LITERALS, `\+`/`\?` are the operators ----
    # (issue #187). csplit passes POSIX BRE; the shared bre engine speaks the
    # gnulib/tac dialect (bare `+`/`?` are operators), so csplit translates
    # before compiling. Every row below is GNU-probed 9.4 with NO offset on
    # the input a\nxxx\nb\n (8 bytes) and would have caught the inverted
    # operator:
    #   bare +/? literal   -> no literal "x+"/"x?" on any line -> not found
    #   escaped \+/\? op    -> quantifier -> sizes 2 6 (\+) / 0 8 (\?)
    #   class then bare +, anchored \+, star
    #
    # Transport (run-gate.sh MSYS channel, PROBE-METHODOLOGY.md): a
    # `/…/`-delimited operand carrying a LONE backslash (`/x\+/`) is rewritten
    # to a Windows path (X:\+\) before the native driver sees it, so the
    # escaped-operator rows use the `%…%` skip delimiter — GNU treats the
    # delimiter interchangeably and the BRE dialect is identical (probed:
    # `%x\+%` still matches a run of x) while `%` survives MSYS intact. An
    # anchored `/^x\+/` is safe because a leading `/^` is not a drive spelling.
    ("cs35-bre-plus-literal", "strict", "printf 'a\\nxxx\\nb\\n' > b1.txt", "", "",
     ["b1.txt", "/x+/"]),
    ("cs36-bre-escaped-plus", "strict", "printf 'a\\nxxx\\nb\\n' > b1.txt", "", "",
     ["b1.txt", "%x\\+%"]),
    ("cs37-bre-question-literal", "strict", "printf 'a\\nxxx\\nb\\n' > b1.txt", "", "",
     ["b1.txt", "/x?/"]),
    ("cs38-bre-escaped-question", "strict", "printf 'a\\nxxx\\nb\\n' > b1.txt", "", "",
     ["b1.txt", "%x\\?%"]),
    ("cs39-bre-class-then-literal-plus", "strict", "printf 'a\\nxxx\\nb\\n' > b1.txt",
     "", "", ["b1.txt", "/[x]+/"]),
    ("cs40-bre-anchored-escaped-plus", "strict", "printf 'a\\nxxx\\nb\\n' > b1.txt",
     "", "", ["b1.txt", "/^x\\+/"]),
    ("cs41-bre-bare-plus-then-x", "strict",
     "printf 'a\\nxxx\\nx+x\\nb\\n' > b2.txt", "", "", ["b2.txt", "/x+x/"]),
    # `*` is the quantifier in BOTH dialects (an empty match on line 1 here);
    # guards against a normalizer that over-reaches onto `*`.
    ("cs42-bre-star-operand", "strict", "printf 'a\\nxxx\\nb\\n' > b1.txt", "", "",
     ["b1.txt", "/x*/"]),
]



pathchk_rows = [
    ("pk01-ok", "strict", "", "", "", ["ok.txt"]),
    ("pk02-missing-chain", "strict", "", "", "", ["nosuch/name.txt"]),
    ("pk03-enotdir", "strict", PK_SETUP_REG, "", "", ["regfile/file"]),
    ("pk04-missing-dir-ok", "strict", PK_SETUP_REG, "", "", ["missingdir/inner/x"]),
    ("pk05-empty-default", "strict", "", "", "", [""]),
    ("pk06-empty-p", "strict", "", "", "", ["-p", ""]),
    ("pk07-empty-P", "strict", "", "", "", ["-P", ""]),
    ("pk08-dash-start", "strict", "", "", "", ["-P", "--", "-x"]),
    ("pk09-dash-mid", "strict", "", "", "", ["-P", "a/-b"]),
    ("pk10-256-comp", "strict", "", "", "", ["a" * 256]),
    ("pk11-255-comp", "strict", "", "", "", ["a" * 255]),
    ("pk12-p-255", "strict", "", "", "", ["-p", "a" * 255]),
    ("pk13-p-14-ok", "strict", "", "", "", ["-p", "a" * 14]),
    ("pk14-p-15", "strict", "", "", "", ["-p", "a" * 15]),
    ("pk15-p-space", "strict", "", "", "", ["-p", "a b"]),
    ("pk16-p-colon", "strict", "", "", "", ["-p", "a:b"]),
    ("pk17-p-portable-set", "strict", "", "", "", ["-p", "a9._-b/c"]),
    ("pk18-no-operand", "strict", "", "", "", []),
    ("pk19-reserved-con", "win", "", "", "", ["CON"]),
    ("pk20-p-con-posix", "strict", "", "", "", ["-p", "CON"]),
    ("pk21-star-char", "win", "", "", "", ["a*b"]),
    ("pk22-portability-two", "strict", "", "", "", ["--portability", "x?", ""]),
    ("pk23-trailing-slash", "strict", "", "", "", ["a/b/"]),
    ("pk24-dot", "strict", "", "", "", ["."]),
    ("pk25-dotdot", "strict", "", "", "", [".."]),
    ("pk26-P-dash-only", "strict", "", "", "", ["-P", "-"]),
    ("pk27-help", "strict", "", "", "", ["--help"]),
    ("pk28-version", "strict", "", "", "", ["--version"]),
    ("pk29-two-one-bad", "strict", PK_SETUP_REG, "", "", ["okname", "regfile/file"]),
    ("pk30-reserved-stem", "win", "", "", "", ["con.txt"]),
    ("pk31-short-h-rejected", "strict", "", "", "", ["-h"]),
    # R4: GNU pathchk has no long form for -p/-P (pathchk.c longopts holds
    # only --portability); both invented spellings must be "unrecognized
    # option" rc 1 (probed against coreutils 9.4).
    ("pk32-long-posix-portable-rejected", "strict", "", "", "",
     ["--posix-portable", "ok.txt"]),
    ("pk33-long-extra-portability-rejected", "strict", "", "", "",
     ["--extra-portability", "ok.txt"]),
    # --port is the real abbreviation path for --portability (GNU accepts
    # it, rc 0); pinning it keeps the short-only -p change from swallowing
    # the long resolution.
    ("pk34-portability-abbrev", "strict", "", "", "", ["--port", "ok.txt"]),
    # R3 (round-2 regression): repeated separators must collapse in the
    # existence probe instead of failing with a Win32 os-error leak.
    # GNU 9.4: rc 0, silent, in both modes.
    ("pk35-repeated-separators-P", "strict", "", "", "",
     ["-P", "safe//nested///path/"]),
    ("pk36-repeated-separators-default", "strict", "", "", "",
     ["safe//nested///path/"]),
]

ptx_rows = [
    ("px01-dumb-two-words", "strict", PTX_SETUP_HW, "", "", ["hw.txt"]),
    ("px02-dumb-one-word", "strict", PTX_SETUP_HW, "", "", ["o.txt"]),
    ("px03-roff", "strict", PTX_SETUP_HW, "", "", ["-O", "hw.txt"]),
    ("px04-tex", "strict", PTX_SETUP_HW, "", "", ["-T", "hw.txt"]),
    ("px05-macro-rename", "strict", PTX_SETUP_HW, "", "", ["-M", "zz", "-O", "hw.txt"]),
    ("px06-format-r-abbrev", "strict", PTX_SETUP_HW, "", "", ["--format=r", "hw.txt"]),
    ("px07-format-t-abbrev", "strict", PTX_SETUP_HW, "", "", ["--format=t", "hw.txt"]),
    ("px08-format-bad", "strict", PTX_SETUP_HW, "", "", ["--format=bad", "hw.txt"]),
    ("px09-width-bad", "strict", PTX_SETUP_HW, "", "", ["-w", "xyz", "hw.txt"]),
    ("px10-gap-zero", "strict", PTX_SETUP_HW, "", "", ["-g", "0", "hw.txt"]),
    ("px11-empty-input", "strict", "printf '' > empty.txt", "", "", ["empty.txt"]),
    ("px12-missing-file", "strict", "", "", "", ["nofile.txt"]),
    ("px13-dir-operand", "strict", "", "", "", ["."]),
    ("px14-stdin", "strict", "", "", "x y\\n", []),
    ("px15-auto-ref", "win", PTX_SETUP_HW, "", "", ["-A", "o.txt"]),
    ("px16-right-refs", "win", PTX_SETUP_HW, "", "", ["-R", "-A", "hw.txt"]),
    ("px17-traditional-format", "win", PTX_SETUP_HW, "", "", ["-G", "hw.txt"]),
    ("px18-multiline-wrap", "win",
     "printf 'The quick brown fox\\njumps over the lazy dog\\n' > t1.txt", "", "", ["t1.txt"]),
    ("px19-narrow-grid", "win",
     "printf 'aaa bbb ccc ddd\\n' > ab.txt", "", "", ["-w", "40", "ab.txt"]),
    ("px20-ignore-case-plain", "strict", PTX_SETUP_HW, "", "", ["-f", "hw.txt"]),
    # WinuxCmd -C extension: GNU rejects, C++ prints banner rc 0 -> win
    ("px21-copyright-ext", "win", "", "", "", ["-C"]),
    ("px22-help", "strict", "", "", "", ["--help"]),
    ("px23-version", "strict", "", "", "", ["--version"]),
    ("px24-ignore-file", "strict",
     PTX_SETUP_HW + "; printf 'hello' > ig.txt", "", "", ["-i", "ig.txt", "hw.txt"]),
    ("px25-only-file", "strict",
     PTX_SETUP_HW + "; printf 'hello' > on.txt", "", "", ["-o", "on.txt", "hw.txt"]),
    ("px26-trunc-flag-narrow", "win",
     "printf 'aaa bbb ccc ddd\\n' > ab.txt", "", "", ["-F", "...", "-w", "20", "ab.txt"]),
    ("px27-gap-one-narrow", "win",
     "printf 'aaa bbb ccc ddd\\n' > ab.txt", "", "", ["-g", "1", "-w", "40", "ab.txt"]),
    ("px28-two-files", "win", PTX_SETUP_HW, "", "", ["o.txt", "hw.txt"]),
    ("px29-short-h-rejected", "strict", "", "", "", ["-h"]),
]



# top gate cases (#1488 top lane). Oracle: procps-ng 4.0.4 in WSL.
#
# `top` is the one command in this corpus whose data cannot match the oracle:
# GNU reads /proc, Windows has none, so the port samples Toolhelp32 /
# GlobalMemoryStatusEx itself. A `strict` row would therefore be meaningless,
# and a `win` row that only asserts "it printed something" would be worse
# than no row. Every row below names the deterministic thing it pins.
#
# `exit` rows compare the Rust driver's status against GNU's. Where the two
# legitimately differ, the row says so and is `win` instead (Rust vs C++
# status), because that is the comparison the product actually has to win.
TOP_TXT = "printf 'a\\nb\\nc\\n' > t.txt"

top_rows = [
    # --- -O: the field list -o validates against, one per line, in order ---
    # This is the only fully deterministic stdout top produces; the field set
    # is the Windows data source's, which is why it is narrower than procps'
    # ~70 names and why the row is `win` (the C++ product is the reference).
    ("tp01-list-fields", "win", "", "", "", ["-O"]),
    ("tp02-list-fields-long", "win", "", "", "", ["--list-fields"]),

    # --- version/help surface: the product brands its own, so `win` ---
    ("tp03-version-short", "win", "", "", "", ["-V"]),
    ("tp04-version-long", "win", "", "", "", ["--version"]),
    ("tp05-version-legacy-v", "win", "", "", "", ["-v"]),
    ("tp06-help", "win", "", "", "", ["--help"]),

    # --- unknown options: both sides reject, so `exit` pins the status ---
    ("tp07-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("tp08-bogus-short", "exit", "", "", "", ["-Z"]),

    # --- argument validation: `exit` rows, so the Rust driver is scored
    # against GNU's own status. Each was probed with the child's status
    # (subprocess), never through a pipeline or $(). ---
    ("tp09-bad-delay", "exit", "", "", "", ["-d", "abc"]),
    ("tp10-bad-delay-fraction", "exit", "", "", "", ["-d", "1.2.3"]),
    ("tp11-bad-pid", "exit", "", "", "", ["-p", "abc"]),
    ("tp12-bad-pid-signed", "exit", "", "", "", ["-p", "+4"]),
    ("tp13-unknown-field", "exit", "", "", "", ["-o", "BOGUS"]),
    ("tp14-bad-summary-scale", "exit", "", "", "", ["-E", "x"]),
    ("tp15-bad-task-scale", "exit", "", "", "", ["-e", "q"]),
    # -E e: GNU accepts the scale, then fails tty setup non-tty (rc 1, empty
    # stdout); the port renders and exits 0. `win` compares Rust-vs-C++ status,
    # which is all a no-tty frame can be scored on.
    ("tp16-summary-scale-e-allowed", "win", "", "", "", ["-E", "e"]),
    ("tp17-task-scale-e-rejected", "exit", "", "", "", ["-e", "e"]),
    ("tp18-bad-iterations", "exit", "", "", "", ["-n", "abc"]),
    ("tp19-bad-rows", "exit", "", "", "", ["--rows", "abc"]),
    ("tp20-p-with-u-conflict", "exit", "", "", "", ["-p", "4", "-u", "x"]),
    ("tp21-p-with-U-conflict", "exit", "", "", "", ["-p", "4", "-U", "x"]),
    # -w is an ATTACHED-only optional value: a separate word is an operand,
    # so `-w 40` must NOT set the width (the row pins that grammar rule).
    ("tp22-width-detached-is-operand", "exit", "", "", "", ["-w", "40", "-b", "-n", "0"]),
    ("tp23-width-attached", "exit", "", "", "", ["-w40", "-b", "-n", "0"]),
    ("tp24-width-bad", "exit", "", "", "", ["-wxyz", "-b", "-n", "0"]),

    # --- -n 0: GNU REJECTS it (top.c:4331 gates on mkfloat(...,1) and
    # `1.0 > tmp`, so rc 1 with "bad iterations argument '0'"). The port used
    # to accept it silently; it now rejects it too, so these are `exit` rows
    # that would catch a regression back to the silent form. ---
    ("tp25-batch-zero-iterations", "exit", "", "", "", ["-b", "-n", "0"]),
    ("tp26-batch-zero-long", "exit", "", "", "", ["--batch-mode", "--iterations", "0"]),

    # --- one batch frame: pins the 5-line summary block, the two blank
    # separator lines and the task header, because the row asserts "exactly
    # one Tasks: line and exactly one top - line". ---
    ("tp27-batch-one-frame", "win", "", "", "", ["-b", "-n", "1", "--rows", "1"]),
    ("tp28-batch-threads-header", "win", "", "", "", ["-b", "-n", "1", "-H", "--rows", "1"]),
    ("tp29-batch-cmdline", "win", "", "", "", ["-b", "-n", "1", "-c", "--rows", "1"]),
    ("tp30-batch-idle-off", "win", "", "", "", ["-b", "-n", "1", "-i", "--rows", "1"]),
    ("tp31-batch-single-cpu", "win", "", "", "", ["-b", "-n", "1", "-1", "--rows", "1"]),
    ("tp32-batch-secure", "win", "", "", "", ["-b", "-n", "1", "-s", "--rows", "1"]),
    ("tp33-batch-accum-time", "win", "", "", "", ["-b", "-n", "1", "-S", "--rows", "1"]),

    # --- sort keys: the row pins the ORDERING (natural direction per field),
    # which is deterministic even though the percentages are not. ---
    ("tp34-sort-pid", "win", "", "", "", ["-b", "-n", "1", "-o", "PID", "--rows", "5"]),
    ("tp35-sort-pid-reversed", "win", "", "", "", ["-b", "-n", "1", "-o", "-PID", "--rows", "5"]),
    ("tp36-sort-pid-natural", "win", "", "", "", ["-b", "-n", "1", "-o", "+PID", "--rows", "5"]),
    ("tp37-sort-command", "win", "", "", "", ["-b", "-n", "1", "-o", "COMMAND", "--rows", "5"]),
    ("tp38-sort-cpu", "win", "", "", "", ["-b", "-n", "1", "-o", "%CPU", "--rows", "5"]),
    ("tp39-sort-mem", "win", "", "", "", ["-b", "-n", "1", "-o", "%MEM", "--rows", "5"]),
    ("tp40-sort-res", "win", "", "", "", ["-b", "-n", "1", "-o", "RES", "--rows", "5"]),
    ("tp41-sort-virt", "win", "", "", "", ["-b", "-n", "1", "-o", "VIRT", "--rows", "5"]),
    ("tp42-sort-time", "win", "", "", "", ["-b", "-n", "1", "-o", "TIME+", "--rows", "5"]),
    ("tp43-sort-last-wins", "win", "", "", "", ["-b", "-n", "1", "-o", "PID", "-o", "COMMAND", "--rows", "5"]),
    ("tp44-sort-long-form", "win", "", "", "", ["-b", "-n", "1", "--sort-override", "PID", "--rows", "5"]),

    # --- -p selection: pins that the filter is applied (self-pid form 0) ---
    ("tp45-pid-self", "win", "", "", "", ["-b", "-n", "1", "-p", "0"]),
    ("tp46-pid-list", "win", "", "", "", ["-b", "-n", "1", "-p", "0,4", "--rows", "5"]),

    # --- -E/-e scale: pins the unit LABEL in the summary / task columns ---
    ("tp47-summary-scale-k", "win", "", "", "", ["-b", "-n", "1", "-E", "k", "--rows", "1"]),
    ("tp48-task-scale-k", "win", "", "", "", ["-b", "-n", "1", "-e", "k", "--rows", "1"]),
    ("tp49-scale-both", "win", "", "", "", ["-b", "-n", "1", "-E", "g", "-e", "k", "--rows", "1"]),

    # --- operands and `--` are ignored by procps top ---
    ("tp50-stray-operand", "exit", "", "", "", ["-b", "-n", "0", "t.txt"]),
    ("tp51-dashdash", "exit", "", "", "", ["-b", "-n", "0", "--"]),

    # --- the frame is emitted to STDOUT, quoted here so a regression that
    # sends it to stderr would break the row's stdout floor ---
    ("tp52-frame-stdout", "win", "", "", "", ["-b", "-n", "1", "--rows", "1"]),
]


# pr gate cases (#1488 pr lane). Oracle: WSL coreutils 9.4, LC_ALL=C.UTF-8.
#
# Every header row pins `-D` to a literal: GNU's default format is the file
# mtime, which is not reproducible across sides, and the wired product
# formats it from the same clock. `-D ""` is the empty-format row that proves
# the Option-vs-unset distinction (an unset -D takes the default).
#
# Fixtures stay fixed-width ASCII (no locale case folding, no wide chars) and
# tiny: a failing row must be a layout bug, not an environment difference.
PR_TXT = "printf 'a\\nb\\nc\\nd\\ne\\nf\\ng\\nh\\n' > f8.txt"
PR_THREE = "printf 'alpha\\nbeta\\ngamma\\n' > f3.txt"
PR_LONG = "printf 'aaaaaaaaaa\\nbbbbbbbbbb\\n' > fl.txt"
PR_TAB = "printf 'x\\ty\\nz\\n' > ft.txt"
PR_FF = "printf 'p1\\np2\\n\\fp3\\np4\\n' > ff.txt"
PR_NOEOL = "printf 'no-newline' > fn.txt"
PR_EMPTY = "printf '' > fe.txt"
PR_MERGE = "printf 'one\\ntwo\\n' > m1.txt; printf 'r\\ns\\n' > m2.txt"
PR_BLANKLINES = "printf 'a\\n\\nb\\n' > fb.txt"

pr_rows = [
    # --- page shape: 5 header lines, 5 trailer lines, the centred header ---
    ("pr01-default", "strict", PR_THREE, "", "", ["-D", "X", "f3.txt"]),
    ("pr02-header", "strict", PR_THREE, "", "", ["-D", "FIXED", "-h", "HDR", "f3.txt"]),
    ("pr03-empty-header", "strict", PR_THREE, "", "", ["-D", "X", "-h", "", "f3.txt"]),
    ("pr04-empty-date", "strict", PR_THREE, "", "", ["-D", "", "f3.txt"]),
    ("pr05-date-literal", "strict", PR_THREE, "", "", ["-D", "2020-01-02 03:04", "f3.txt"]),
    ("pr06-margin", "strict", PR_THREE, "", "", ["-D", "FIXED", "-o", "4", "f3.txt"]),
    ("pr07-margin-8", "strict", PR_THREE, "", "", ["-D", "X", "-o", "8", "f3.txt"]),
    # --- -t / -T: extents off; -t keeps an input form feed, -T drops it ---
    ("pr08-omit-header", "strict", PR_THREE, "", "", ["-D", "X", "-t", "f3.txt"]),
    ("pr09-omit-pagination", "strict", PR_THREE, "", "", ["-D", "X", "-T", "f3.txt"]),
    ("pr10-input-ff-keep", "strict", PR_FF, "", "", ["-D", "X", "-t", "ff.txt"]),
    ("pr11-input-ff-drop", "strict", PR_FF, "", "", ["-D", "X", "-T", "ff.txt"]),
    ("pr12-input-ff-page", "strict", PR_FF, "", "", ["-D", "X", "ff.txt"]),
    # --- -l: body = length - 10, <=10 implies -t, 0/abc/negative are fatal ---
    ("pr13-length-12", "strict", PR_TXT, "", "", ["-D", "X", "-l", "12", "f8.txt"]),
    ("pr14-length-11", "strict", PR_TXT, "", "", ["-D", "X", "-l", "11", "f8.txt"]),
    ("pr15-length-10", "strict", PR_TXT, "", "", ["-D", "X", "-l", "10", "f8.txt"]),
    ("pr16-length-5", "strict", PR_TXT, "", "", ["-D", "X", "-l", "5", "f8.txt"]),
    ("pr17-length-zero", "strict", PR_TXT, "", "", ["-D", "X", "-l", "0", "f8.txt"]),
    ("pr18-length-word", "strict", PR_TXT, "", "", ["-D", "X", "-l", "abc", "f8.txt"]),
    ("pr19-length-neg", "strict", PR_TXT, "", "", ["-D", "X", "-l", "-3", "f8.txt"]),
    ("pr20-length-overflow", "strict", PR_TXT, "", "", ["-D", "X", "-l", "3000000000", "f8.txt"]),
    # --- -w / -W: the column layout and truncation ---
    ("pr21-w20-2col", "strict", PR_TXT, "", "", ["-D", "X", "-w", "20", "-2", "f8.txt"]),
    ("pr22-w20-3col", "strict", PR_TXT, "", "", ["-D", "X", "-w", "20", "-3", "f8.txt"]),
    ("pr23-w20-3across", "strict", PR_TXT, "", "", ["-D", "X", "-w", "20", "-3", "-a", "f8.txt"]),
    ("pr24-W20-1col", "strict", PR_TXT, "", "", ["-D", "X", "-W", "20", "f8.txt"]),
    ("pr25-w10-2col", "strict", PR_TXT, "", "", ["-D", "X", "-w", "10", "-2", "f8.txt"]),
    ("pr26-truncate-2col", "strict", PR_LONG, "", "", ["-D", "X", "-t", "-2", "-w", "10", "fl.txt"]),
    ("pr27-narrow", "strict", PR_TXT, "", "", ["-D", "X", "-w", "2", "-2", "f8.txt"]),
    ("pr28-W-zero", "strict", PR_TXT, "", "", ["-D", "X", "-W", "0", "f8.txt"]),
    ("pr29-w-zero", "strict", PR_TXT, "", "", ["-D", "X", "-w", "0", "f8.txt"]),
    # --- -COLUMN grammar: -3, -3 -2 accumulates, -a3, -30, --columns ---
    ("pr30-3col-down", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-3", "f8.txt"]),
    ("pr31-3col-across", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-3", "-a", "f8.txt"]),
    ("pr32-digits-accumulate", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-3", "-2", "f8.txt"]),
    ("pr33-across-attached", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-a3", "f8.txt"]),
    ("pr34-columns-30", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-30", "f8.txt"]),
    ("pr35-columns-12", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-12", "f8.txt"]),
    ("pr36-columns-long", "strict", PR_TXT, "", "", ["-D", "X", "-t", "--columns=2", "f8.txt"]),
    ("pr37-columns-zero", "strict", PR_TXT, "", "", ["-D", "X", "-0", "f8.txt"]),
    ("pr38-columns-word", "strict", PR_TXT, "", "", ["-D", "X", "--columns=x", "f8.txt"]),
    # --- -s / -S: the separator grammar ---
    ("pr39-sep-comma", "strict", PR_TXT, "", "", ["-D", "X", "-s,", "-2", "f8.txt"]),
    ("pr40-sep-bare", "strict", PR_TXT, "", "", ["-D", "X", "-s", "-2", "f8.txt"]),
    ("pr41-sep-string", "strict", PR_TXT, "", "", ["-D", "X", "-S|", "-2", "f8.txt"]),
    ("pr42-sep-string-two", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-S", "::", "-3", "f8.txt"]),
    ("pr43-sep-string-empty", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-S", "", "-2", "f8.txt"]),
    ("pr44-sep-with-w", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-w", "20", "-s,", "-2", "f8.txt"]),
    # --- -n / -N: numbering and the starting line ---
    ("pr45-number", "strict", PR_THREE, "", "", ["-D", "X", "-t", "-n", "f3.txt"]),
    ("pr46-number-sep", "strict", PR_THREE, "", "", ["-D", "X", "-t", "-n:3", "f3.txt"]),
    ("pr47-number-long", "strict", PR_THREE, "", "", ["-D", "X", "-t", "--number-lines=:3", "f3.txt"]),
    ("pr48-first-line-number", "strict", PR_THREE, "", "", ["-D", "X", "-t", "-n", "-N", "10", "f3.txt"]),
    ("pr49-number-2col", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-n", "-2", "f8.txt"]),
    ("pr50-number-3across", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-n", "-3", "-a", "f8.txt"]),
    ("pr51-first-line-bad", "strict", PR_THREE, "", "", ["-D", "X", "-N", "abc", "f3.txt"]),
    # --- -d, -F/-f, -o, -i ---
    ("pr52-double-space", "strict", PR_THREE, "", "", ["-D", "X", "-t", "-d", "f3.txt"]),
    ("pr53-double-space-page", "strict", PR_TXT, "", "", ["-D", "X", "-l", "14", "-d", "f8.txt"]),
    ("pr54-form-feed", "strict", PR_THREE, "", "", ["-D", "X", "-F", "f3.txt"]),
    ("pr55-form-feed-lower", "strict", PR_THREE, "", "", ["-D", "X", "-f", "f3.txt"]),
    ("pr56-form-feed-2col", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-2", "f8.txt"]),
    ("pr57-indent-columns", "strict", PR_THREE, "", "", ["-D", "X", "-o", "8", "-2", "f3.txt"]),
    ("pr58-output-tabs", "strict", PR_TXT, "", "", ["-D", "X", "-t", "-i4", "-2", "f8.txt"]),
    ("pr59-indent-neg", "strict", PR_THREE, "", "", ["-D", "X", "-o", "-1", "f3.txt"]),
    # --- tab input: -e expansion, unexpanded single column ---
    ("pr60-tab-single", "strict", PR_TAB, "", "", ["-D", "X", "-t", "ft.txt"]),
    ("pr61-tab-2col", "strict", PR_TAB, "", "", ["-D", "X", "-t", "-2", "ft.txt"]),
    ("pr62-expand-tabs", "strict", PR_TAB, "", "", ["-D", "X", "-t", "-e4", "ft.txt"]),
    # --- -m merge mode ---
    ("pr63-merge", "strict", PR_MERGE, "", "", ["-D", "X", "-m", "m1.txt", "m2.txt"]),
    ("pr64-merge-omit", "strict", PR_MERGE, "", "", ["-D", "X", "-t", "-m", "m1.txt", "m2.txt"]),
    ("pr65-merge-number", "strict", PR_MERGE, "", "", ["-D", "X", "-t", "-m", "-n", "m1.txt", "m2.txt"]),
    ("pr66-merge-missing", "strict", PR_MERGE, "", "", ["-D", "X", "-m", "m1.txt", "nosuch", "m2.txt"]),
    ("pr67-merge-missing-r", "strict", PR_MERGE, "", "", ["-D", "X", "-m", "-r", "m1.txt", "nosuch"]),
    ("pr68-merge-columns-conflict", "strict", PR_MERGE, "", "", ["-D", "X", "-m", "-2", "m1.txt"]),
    ("pr69-merge-across-conflict", "strict", PR_MERGE, "", "", ["-D", "X", "-m", "-a", "m1.txt"]),
    # --- +FIRST[:LAST] / --pages ---
    ("pr70-plus-page", "strict", PR_TXT, "", "", ["-D", "X", "-l", "12", "+2", "f8.txt"]),
    ("pr71-plus-range", "strict", PR_TXT, "", "", ["-D", "X", "-l", "12", "+2:3", "f8.txt"]),
    ("pr72-plus-beyond", "strict", PR_THREE, "", "", ["-D", "X", "+5", "f3.txt"]),
    ("pr73-plus-bad", "strict", PR_THREE, "", "", ["-D", "X", "+x", "f3.txt"]),
    ("pr74-plus-empty", "strict", PR_THREE, "", "", ["-D", "X", "+", "f3.txt"]),
    ("pr75-plus-zero", "strict", PR_THREE, "", "", ["-D", "X", "+0", "f3.txt"]),
    ("pr76-pages", "strict", PR_TXT, "", "", ["-D", "X", "-l", "12", "--pages=2", "f8.txt"]),
    ("pr77-pages-range", "strict", PR_TXT, "", "", ["-D", "X", "-l", "12", "--pages=2:2", "f8.txt"]),
    ("pr78-pages-bad", "strict", PR_THREE, "", "", ["-D", "X", "--pages=x", "f3.txt"]),
    ("pr79-pages-zero", "strict", PR_THREE, "", "", ["-D", "X", "--pages=0", "f3.txt"]),
    ("pr80-pages-backwards", "strict", PR_THREE, "", "", ["-D", "X", "--pages=2:1", "f3.txt"]),
    # --- operands: stdin, "-", missing, directory, empty, no final newline ---
    ("pr81-stdin", "strict", "", "", "q\\nr\\n", ["-D", "X", "-t"]),
    ("pr82-dash-operand", "strict", "", "", "q\\nr\\n", ["-D", "X", "-t", "-"]),
    ("pr83-missing-file", "strict", "", "", "", ["-D", "X", "nosuch"]),
    ("pr84-missing-quiet", "strict", "", "", "", ["-D", "X", "-r", "nosuch"]),
    ("pr85-dir-operand", "strict", "mkdir d1", "", "", ["-D", "X", "d1"]),
    ("pr86-empty-file", "strict", PR_EMPTY, "", "", ["-D", "X", "fe.txt"]),
    ("pr87-no-final-newline", "strict", PR_NOEOL, "", "", ["-D", "X", "fn.txt"]),
    ("pr88-two-files", "strict", PR_THREE + "; printf 'one\\ntwo\\n' > f2.txt", "", "",
     ["-D", "X", "f3.txt", "f2.txt"]),
    ("pr89-blank-lines", "strict", PR_BLANKLINES, "", "", ["-D", "X", "-t", "-2", "fb.txt"]),
    ("pr90-dashdash", "strict", PR_THREE, "", "", ["-D", "X", "-t", "--", "f3.txt"]),
    # --- option grammar ---
    ("pr91-option-after-operand", "strict", PR_TXT, "", "", ["-D", "X", "-t", "f8.txt", "-2"]),
    ("pr92-abbrev-columns", "strict", PR_THREE, "", "", ["-D", "X", "-t", "--col", "2", "f3.txt"]),
    ("pr93-abbrev-ambiguous", "strict", PR_THREE, "", "", ["--o", "x", "f3.txt"]),
    ("pr94-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("pr95-missing-value", "strict", "", "", "", ["-l"]),
    ("pr96-pages-no-value", "strict", "", "", "", ["--pages"]),
    ("pr97-expand-empty", "strict", PR_TAB, "", "", ["--expand-tabs=", "ft.txt"]),
    ("pr98-out-tabs-zero", "strict", PR_TAB, "", "", ["-i0", "ft.txt"]),
    ("pr99-number-zero", "strict", PR_THREE, "", "", ["-n0", "f3.txt"]),
    ("pr100-unknown-short", "strict", "", "", "", ["-Z"]),
    # --- help/version: the probed GNU 9.4 text, byte for byte ---
    ("pr101-help", "strict", "", "", "", ["--help"]),
    ("pr102-version", "strict", "", "", "", ["--version"]),
    ("pr103-help-before-bogus", "strict", "", "", "", ["--help", "--bogus"]),
    ("pr104-bogus-before-help", "strict", "", "", "", ["--bogus", "--help"]),
    # --- a deeper page walk: the balance / store path over several pages ---
    ("pr105-2col-pages", "strict",
     "printf '1\\n2\\n3\\n4\\n5\\n6\\n7\\n8\\n9\\n10\\n11\\n12\\n13\\n14\\n15\\n16\\n17\\n18\\n' > n18.txt",
     "", "", ["-D", "X", "-2", "-l", "20", "n18.txt"]),
    ("pr106-2col-balance", "strict",
     "printf '1\\n2\\n3\\n4\\n5\\n6\\n7\\n' > n7.txt", "", "",
     ["-D", "X", "-2", "-l", "20", "n7.txt"]),
    ("pr107-3col-balance", "strict",
     "printf '1\\n2\\n3\\n4\\n5\\n6\\n7\\n8\\n9\\n10\\n11\\n' > n11.txt", "", "",
     ["-D", "X", "-3", "-l", "20", "n11.txt"]),
]

shuf_rows = [
    ("su01-rs-file", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "f5.txt"]),
    ("su02-rs-head", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "5", "n20.txt"]),
    ("su03-rs-range", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-i", "1-10"]),
    ("su04-rs-range-head", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-i", "0-9", "-n", "3"]),
    ("su05-rs-repeat-echo", "strict", SHUF_SETUP, "", "",
     ["--random-source=seed.bin", "-r", "-n", "6", "-e", "a", "b", "c"]),
    ("su06-rs-zero-term", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-z", "-i", "1-5"]),
    ("su07-rs-output-file", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-o", "out.txt", "-i", "1-5"]),
    ("su08-rs-head-over-pop", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "100", "-i", "1-3"]),
    ("su09-rs-head-over-lines", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "10", "f5.txt"]),
    ("su10-rs-dup-records", "strict",
     "printf 'a\\na\\nb\\n' > d.txt; printf 'abc' > seed.bin", "", "",
     ["--random-source=seed.bin", "d.txt"]),
    ("su11-rs-head-two", "strict", SHUF_SETUP, "", "", ["--random-source=seed.bin", "-n", "2", "f5.txt"]),
    ("su12-empty-file", "strict", "printf '' > empty.txt; printf 'x' > seed.bin", "", "",
     ["--random-source=seed.bin", "empty.txt"]),
    ("su13-repeat-empty", "strict", "printf '' > empty.txt", "", "", ["-r", "-n", "2", "empty.txt"]),
    ("su14-missing-file", "strict", "", "", "", ["nosuch-shuf-file"]),
    ("su15-range-reversed", "strict", "", "", "", ["-i", "5-1"]),
    ("su16-range-alpha", "strict", "", "", "", ["-i", "abc"]),
    ("su17-range-overflow", "strict", "", "", "", ["-i", "1-99999999999999999999999"]),
    ("su18-echo-with-range", "strict", "", "", "", ["-e", "-i", "1-3"]),
    ("su19-range-extra", "strict", "", "", "", ["-i", "1-3", "extra"]),
    ("su20-two-files", "strict", "printf 'a\\n' > f1", "", "", ["f1", "f1"]),
    ("su21-count-bad", "strict", "", "", "", ["-n", "xyz", "-i", "1-5"]),
    ("su22-count-zero", "strict", "", "", "", ["-n", "0", "-i", "1-5"]),
    ("su23-count-zero-output", "strict", "", "", "", ["-n", "0", "-o", "o.txt", "-i", "1-5"]),
    ("su24-multiple-ranges", "strict", "", "", "", ["-i", "1-2", "-i", "3-4"]),
    ("su25-output-same-twice", "strict", "", "", "", ["-o", "o1", "-o", "o1", "-i", "1-2"]),
    ("su26-output-diff", "strict", "", "", "", ["-o", "a", "-o", "b", "-i", "1-2"]),
    # WinuxCmd --random-seed extension: GNU rejects the option, C++ accepts
    ("su27-seed-ext", "win", "", "", "", ["--random-seed", "x", "-i", "1-5"]),
    # seed+source mutual exclusion: GNU dies on --random-seed unrecognized
    # (rc 1, empty stdout) = Rust/C++ rc -> strict
    ("su28-seed-source-exclusive", "strict",
     "printf 'abc' > seed.bin", "", "",
     ["--random-seed", "x", "--random-source=seed.bin", "-i", "1-2"]),
    ("su29-short-h-rejected", "strict", "", "", "", ["-h"]),
    ("su30-help", "strict", "", "", "", ["--help"]),
    ("su31-version", "strict", "", "", "", ["--version"]),
    # GNU xstrtoumax tolerates the space; the C++/Rust value model rejects
    ("su32-range-space", "win", "", "", "", ["-i", " 1-3"]),
    ("su33-rs-stdin-dash", "strict", SHUF_SETUP, "", "p\\nq\\n", ["--random-source=seed.bin", "-"]),
    ("su34-rs-no-trailing-nl", "strict", SHUF_SETUP, "", "x\\ny", ["--random-source=seed.bin", "-"]),
    ("su35-rs-exhausted-shuffle", "strict",
     "printf '\\001' > one.bin; printf '1\\n2\\n3\\n4\\n' > 4l.txt", "", "",
     ["--random-source=one.bin", "4l.txt"]),
    ("su36-echo-empty-arg", "strict", "", "", "", ["-e", ""]),
    # default-RNG order is nondeterministic on both sides -> exit
    ("su37-zero-term-echo", "exit", "", "", "", ["-z", "-e", "a", "b"]),
    ("su38-dir-operand", "strict", "mkdir d1", "", "", ["d1"]),
    ("su39-source-missing", "strict", "", "", "", ["--random-source=nosuch.bin", "-i", "1-3"]),
    ("su40-unknown-long", "strict", "", "", "", ["--bogus", "-i", "1-2"]),
    # random-source exhaustion: a source shorter than the shuffle needs is
    # refused (fresh entropy is never substituted), including the zero-count
    # short-circuit and an EMPTY source file.
    ("su41-rs-empty-source", "strict",
     "printf '' > empty.bin; printf '1\\n2\\n3\\n' > f3.txt", "", "",
     ["--random-source=empty.bin", "f3.txt"]),
    ("su42-rs-one-byte-five", "strict",
     "printf 'x' > one.bin; printf '1\\n2\\n3\\n4\\n5\\n' > f5.txt", "", "",
     ["--random-source=one.bin", "f5.txt"]),
    ("su43-rs-one-byte-six", "strict",
     "printf 'x' > one.bin; printf '1\\n2\\n3\\n4\\n5\\n6\\n' > f6.txt", "", "",
     ["--random-source=one.bin", "f6.txt"]),
    ("su44-rs-empty-head0", "strict",
     "printf '' > empty.bin; printf '1\\n2\\n3\\n' > f3.txt", "", "",
     ["-n", "0", "--random-source=empty.bin", "f3.txt"]),
    # quotef'd diagnostics: an operand with a space stays one operand
    ("su45-missing-input-quoted", "strict", "", "", "", ["no such"]),
    ("su46-output-is-dir", "strict", "mkdir odir", "", "",
     ["-o", "odir", "-i", "1-2"]),
    ("su47-random-source-is-dir", "strict", "mkdir sdir", "", "",
     ["--random-source=sdir", "-i", "1-2"]),
    ("su48-missing-source-quoted", "strict", "", "", "",
     ["--random-source=no such", "-i", "1-2"]),
    # reservoir sampling (-n reads the whole input): an exhausted short
    # random source is detected at the end (su49); a source long enough for
    # the draws is fine (su50).
    ("su49-reservoir-eof", "strict",
     "pad=$(printf 'x%.0s' $(seq 1000)); "
     "for i in $(seq 1 9000); do printf 'L%04d-%s\\n' \"$i\" \"$pad\"; done > big.txt; "
     "printf '0123456789abcdef0123456789abcdef' > short.bin", "", "",
     ["--random-source=short.bin", "-n", "3", "big.txt"]),
    ("su50-reservoir-sample", "strict",
     "pad=$(printf 'x%.0s' $(seq 1000)); "
     "for i in $(seq 1 9000); do printf 'L%04d-%s\\n' \"$i\" \"$pad\"; done > big.txt; "
     "yes a | head -c 400000 > long.bin", "", "",
     ["--random-source=long.bin", "-n", "3", "big.txt"]),
]

who_rows = [
    # session content is the Windows WTS value model
    ("wh01-current", "win", "", "", "", []),
    ("wh02-missing-file-silent", "strict", "", "", "", ["who-nosuch-utmp"]),
    ("wh03-count", "win", "", "", "", ["-q"]),
    ("wh04-heading", "win", "", "", "", ["-H"]),
    ("wh05-heading-long", "win", "", "", "", ["-H", "-u"]),
    ("wh06-users-long", "win", "", "", "", ["-u"]),
    ("wh07-mesg-w", "win", "", "", "", ["-w"]),
    ("wh08-mesg-T", "win", "", "", "", ["-T"]),
    ("wh09-am-i", "win", "", "", "", ["am", "i"]),
    ("wh10-m-flag", "win", "", "", "", ["-m"]),
    ("wh11-extra-operand", "strict", "", "", "", ["a", "b", "c"]),
    ("wh12-unknown-long", "strict", "", "", "", ["--bogus"]),
    ("wh13-all-view", "win", "", "", "", ["-a"]),
    ("wh14-all-long", "win", "", "", "", ["--all"]),
    ("wh15-boot-view", "win", "", "", "", ["-b"]),
    ("wh16-runlevel-view", "win", "", "", "", ["--runlevel"]),
    ("wh17-writable-view", "win", "", "", "", ["--writable"]),
    ("wh18-lookup-view", "win", "", "", "", ["--lookup"]),
    ("wh19-short-h", "strict", "", "", "", ["-h"]),
    ("wh20-help", "win", "", "", "", ["--help"]),
    ("wh21-version", "win", "", "", "", ["--version"]),
    ("wh22-existing-file-operand", "win", "printf 'garbage' > utmp.file", "", "", ["utmp.file"]),
    ("wh23-short-flag", "win", "", "", "", ["-s"]),
    ("wh24-message-alias", "win", "", "", "", ["--message"]),
    ("wh25-heading-count", "win", "", "", "", ["-H", "-q"]),
    ("wh26-heading-missing-file", "win", "", "", "", ["-H", "who-nosuch-utmp"]),
]




# ---------------------------------------------------------------------------
# wave5 (#1488): tty / mkfifo / mknod / chcon / runcon / cksum / chgrp /
# du / date — GNU semantics probed under WSL coreutils 9.4
# (rust2/target/probe/w5-*.sh); modes follow the run-gate.sh contract:
# strict rows byte-compare stdout+rc against GNU, exit rows compare rc,
# win rows compare Rust vs the 1.x C++ Debug build only (documented
# platform-inherent divergences: console-stdin answer, fifo marker
# semantics, NTFS directory allocation, SELinux absence, wall-clock).
# ---------------------------------------------------------------------------

tty_rows = [
    ("ty01-default", "strict", "", "", "", []),
    ("ty02-silent", "strict", "", "", "", ["-s"]),
    ("ty03-long-silent", "strict", "", "", "", ["--silent"]),
    ("ty04-long-quiet", "strict", "", "", "", ["--quiet"]),
    ("ty05-silent-rc-only", "strict", "", "", "x", ["-s"]),
    ("ty06-extra-operand", "strict", "", "", "", ["extra"]),
    ("ty07-dash-operand", "strict", "", "", "", ["-"]),
    ("ty08-dashdash-only", "strict", "", "", "", ["--"]),
    ("ty09-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("ty10-bogus-short", "strict", "", "", "", ["-z"]),
    ("ty11-help", "strict", "", "", "", ["--help"]),
    ("ty12-version", "strict", "", "", "", ["--version"]),
    ("ty13-help-extra", "strict", "", "", "", ["--help", "extra"]),
    ("ty14-help-abbrev", "strict", "", "", "", ["--hel"]),
    ("ty15-quiet-abbrev", "strict", "", "", "", ["--qui"]),
    ("ty16-silent-abbrev", "strict", "", "", "x", ["--silen"]),
    ("ty17-two-operands", "strict", "", "", "", ["a", "b"]),
    ("ty18-dashdash-operand", "strict", "", "", "", ["--", "x"]),
    ("ty19-silent-then-bogus", "strict", "", "", "", ["-s", "--bogus"]),
    ("ty20-bogus-then-silent", "strict", "", "", "", ["--bogus", "-s"]),
    ("ty21-empty-arg", "strict", "", "", "", ["@EMPTY@"]),
    ("ty22-operand-after-dashdash", "strict", "", "", "", ["--", "-", "x"]),
]

# `man` gate rows (rust2 port, #1488 man lane).
#
# Probed against man-db 2.12.0. The strict rows are the faces man-db also
# words, and they are name-source-independent by construction: the driver
# answers from the rust2 registry and the product from REGISTER, but an
# unknown name is unknown to both.
#
# The `win` rows are the ones whose bytes cannot equal the oracle's:
#   * `page-known` — the body is `format_man_text`'s output, not a groff
#     render of /usr/share/man (different title, NAME, SYNOPSIS, width);
#   * `where-known` — the product's synthetic path is deliberately not a
#     real /usr/share/man path (it would be unopenable on Windows);
#   * `list` — product-only [EXT], no GNU meaning (`man -l` is --local-file
#     in man-db);
#   * `apropos-known` — man-db searches an index of 7313 pages, the product
#     its 178 registered names: different questions;
#   * `version`/`version-V` — the product prints its branded block; printing
#     `man 2.12.0` would be a false claim about which program this is.
man_rows = [
    # strict: man-db's own wording, unprefixed, rc 16
    ("ma01-unknown-page", "strict", "", "", "", ["nosuchcommand"]),
    ("ma02-unknown-page-w", "strict", "", "", "", ["-w", "nosuchcommand"]),
    ("ma03-unknown-keyword", "strict", "", "", "", ["-k", "zzzznokeyword"]),
    ("ma04-unknown-keyword-2", "strict", "", "", "", ["-k", "qqqq"]),
    # strict: option grammar, incl. man's own Try line (not coreutils')
    ("ma05-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("ma06-missing-arg-C", "strict", "", "", "", ["-C"]),
    ("ma07-no-operand", "strict", "", "", "", []),
    # win: a [DIFFERS] option. GNU man-db actually renders these (groff is
    # present on the distro), so the product's refusal cannot equal it; the
    # row records the product's owned behaviour, not a comparison.
    ("ma08-differs-troff", "win", "", "", "", ["-t", "cat"]),
    ("ma09-differs-ditroff", "win", "", "", "", ["--ditroff", "cat"]),
    # win: page/index/brand faces, by construction
    ("ma10-page-known", "win", "", "", "", ["cat"]),
    ("ma11-where-known", "win", "", "", "", ["-w", "cat"]),
    ("ma12-list", "win", "", "", "", ["-l"]),
    ("ma13-apropos-known", "win", "", "", "", ["-k", "cat"]),
    ("ma14-version", "win", "", "", "", ["--version"]),
    ("ma15-version-V", "win", "", "", "", ["-V"]),
]
mkfifo_rows = [
    ("mf01-plain", "strict", "printf x > reg", "", "", ["p"]),
    ("mf02-mode-600", "strict", "", "", "", ["-m", "600", "p"]),
    ("mf03-mode-000", "strict", "", "", "", ["-m", "000", "p"]),
    ("mf04-mode-777", "strict", "", "", "", ["-m", "777", "p"]),
    ("mf05-mode-symbolic", "strict", "", "", "", ["-m", "ug=r", "p"]),
    ("mf06-mode-attached", "strict", "", "", "", ["-m600", "p"]),
    ("mf07-mode-bogus", "strict", "", "", "", ["-m", "bogus", "p"]),
    ("mf08-mode-special-bits", "strict", "", "", "", ["-m", "1777", "p"]),
    ("mf09-mode-setuid", "strict", "", "", "", ["-m", "4755", "p"]),
    ("mf10-exists-file", "strict", "printf x > reg", "", "", ["reg"]),
    ("mf11-missing-dir", "strict", "", "", "", ["nodir/x"]),
    ("mf12-no-operand", "strict", "", "", "", []),
    ("mf13-Z-bare", "strict", "", "", "", ["-Z", "p"]),
    ("mf14-Z-with-value", "strict", "", "", "", ["-Z", "ctx", "pz"]),
    ("mf15-context-eq", "strict", "", "", "", ["--context=cval", "pz3"]),
    ("mf16-context-bare", "strict", "", "", "", ["--context", "pz4"]),
    ("mf17-Z-attached-invalid", "strict", "", "", "", ["-Zctx2", "pz2"]),
    ("mf18-context-after-dashdash", "strict", "", "", "", ["--", "--context=x"]),
    ("mf19-two-names", "strict", "", "", "", ["pa", "pb"]),
    # sole --help/--version are the product's branded dispatcher surface
    # (wave6 convention); the GNU help body is pinned by the rust2 unit
    # test help_version_surface instead.
    ("mf20-help", "win", "", "", "", ["--help"]),
    ("mf21-version", "win", "", "", "", ["--version"]),
    ("mf22-mixed-failure", "strict", "", "", "", ["ok", "nodir/bad", "ok2"]),
    ("mf23-missing-value", "strict", "", "", "", ["-m"]),
    ("mf24-bogus-long", "strict", "", "", "", ["--bogus"]),
    # wave-W4 additions (probed w4-mkfifo-mknod.sh)
    ("mf25-mode-long-eq", "strict", "", "", "", ["--mode=644", "p"]),
    ("mf26-mode-last-wins", "strict", "", "", "", ["-m", "600", "-m", "640", "p"]),
    ("mf27-mode-empty-value", "strict", "", "", "", ["-m", "", "p"]),
    ("mf28-mode-combined", "strict", "", "", "", ["-m", "u=rw,go=r", "p"]),
    # --context= (empty PRESENT value) warns; bare --context does not
    ("mf29-context-empty-value", "strict", "", "", "", ["--context=", "pz5"]),
    # getopt_long unambiguous abbreviation, expanded by the dispatcher and
    # accepted by the library scan alike
    ("mf30-context-abbrev", "strict", "", "", "", ["--con=cval", "pz6"]),
    ("mf31-context-abbrev-bare", "strict", "", "", "", ["--c", "pz7"]),
    ("mf32-dashdash-operand", "strict", "", "", "", ["--", "-m"]),
    # empty NAME is ENOENT, not "the cwd" (probed GNU 9.4)
    ("mf33-empty-name", "strict", "", "", "", ["@EMPTY@"]),
]

mknod_rows = [
    ("mn01-fifo", "strict", "", "", "", ["mp", "p"]),
    ("mn02-fifo-mode", "strict", "", "", "", ["-m", "600", "m6", "p"]),
    # #1767: fixture is a plain file, not mkfifo — the MSYS fifo emulation
    # keeps the pipe outside the filesystem path, so the rust mknod's
    # GetFileAttributesW EEXIST check never saw the fixture on the CI
    # runner (GNU mknod: EEXIST for ANY existing node type, probed
    # 2026-11-15 on plain file and fifo alike).
    ("mn03-fifo-exists", "strict", "printf x > mp", "", "", ["mp", "p"]),
    # GNU-as-root creates device nodes (probed); Windows cannot — Rust
    # vs C++ only (the documented boundary in mknod.rs)
    ("mn04-char-dev", "win", "", "", "", ["mc", "c", "1", "3"]),
    ("mn05-block-dev", "win", "", "", "", ["mb", "b", "7", "0"]),
    ("mn06-u-dev", "win", "", "", "", ["mu", "u", "1", "5"]),
    ("mn07-bad-type", "strict", "", "", "", ["mx", "x", "1", "3"]),
    ("mn08-no-operand", "strict", "", "", "", []),
    ("mn09-one-operand", "strict", "", "", "", ["onlyname"]),
    ("mn10-special-requires-numbers", "strict", "", "", "", ["n2", "c"]),
    ("mn11-fifo-extra-operand", "strict", "", "", "", ["mf", "p", "1", "3"]),
    ("mn12-extra-operand", "strict", "", "", "", ["me", "c", "1", "3", "extra"]),
    ("mn13-bad-major", "strict", "", "", "", ["mj", "c", "xyz", "3"]),
    ("mn14-bad-minor", "strict", "", "", "", ["mj2", "c", "1", "zz"]),
    ("mn15-hex-dev", "win", "", "", "", ["mh", "c", "0x1", "0x3"]),
    ("mn16-octal-dev", "win", "", "", "", ["mo", "c", "01", "03"]),
    ("mn17-context-warn-fifo", "strict", "", "", "", ["--context=c", "pf", "p"]),
    ("mn18-Z-bare-fifo", "strict", "", "", "", ["-Z", "pz", "p"]),
    ("mn19-missing-parent", "strict", "", "", "", ["nodir/x", "p"]),
    # sole --help/--version: branded product surface (mkfifo mf20/mf21)
    ("mn20-help", "win", "", "", "", ["--help"]),
    ("mn21-version", "win", "", "", "", ["--version"]),
    ("mn22-mode-rejected-before-operands", "strict", "", "", "", ["-m", "bogus", "n", "p"]),
    ("mn23-missing-mode-value", "strict", "", "", "", ["-m"]),
    ("mn24-bogus-long", "strict", "", "", "", ["--bogus"]),
    # wave-W4 additions (probed w4-mkfifo-mknod.sh): an EMPTY device
    # number is "invalid ... ''" in GNU, never "missing"
    ("mn25-empty-major", "strict", "", "", "", ["n", "c", "", "3"]),
    ("mn26-empty-minor", "strict", "", "", "", ["n", "c", "1", ""]),
    # strtoumax accepts '+' and 0x/0-prefixed numbers; device creation is
    # root-only on the oracle, so these stay win (Rust vs C++ status)
    ("mn27-plus-major", "win", "", "", "", ["mp", "c", "+1", "3"]),
    ("mn28-dev-zero", "win", "", "", "", ["mz", "c", "0", "0"]),
    ("mn29-fifo-mode-empty", "strict", "", "", "", ["-m", "", "n2", "p"]),
    # --context= (empty present value) warns; bare --context is silent
    ("mn30-context-empty", "strict", "", "", "", ["--context=", "pe", "p"]),
    ("mn31-context-abbrev", "strict", "", "", "", ["--con=c", "pf2", "p"]),
    ("mn32-context-abbrev-bare", "strict", "", "", "", ["--c", "pb2", "p"]),
    ("mn33-exists-dir", "strict", "mkdir dd", "", "", ["dd", "p"]),
    # empty NAME: GNU quotes it and reports ENOENT (probed)
    ("mn34-empty-name", "strict", "", "", "", ["@EMPTY@", "p"]),
    # TYPE is classified by its FIRST character (probed: pz/pp are fifos,
    # bz/cx/uz block/char); trailing junk is ignored like GNU
    ("mn35-type-suffix-fifo", "strict", "", "", "", ["mzs", "pz"]),
    ("mn36-type-suffix-block", "win", "", "", "", ["mzb", "bz", "1", "2"]),
    # operand-count errors precede TYPE validation (probed shape)
    ("mn37-two-operand-bogus-type", "strict", "", "", "", ["xo", "x"]),
    ("mn38-bad-type-before-minor", "strict", "", "", "", ["xo2", "x", "1", "zz"]),
]

chcon_rows = [
    ("cc01-noargs", "strict", "printf x > f", "", "", []),
    ("cc02-one-operand", "strict", "printf x > f", "", "", ["f"]),
    ("cc03-partial-on-file", "strict", "printf x > f", "", "", ["-t", "user_t", "f"]),
    ("cc04-user-form", "strict", "printf x > f", "", "", ["-u", "user_u", "f"]),
    ("cc05-role-form", "strict", "printf x > f", "", "", ["-r", "role_r", "f"]),
    ("cc06-range-form", "strict", "printf x > f", "", "", ["-l", "s0", "f"]),
    ("cc07-access-first", "strict", "", "", "", ["-t", "type_t", "nosuch"]),
    ("cc08-bogus-opt", "strict", "printf x > f", "", "", ["--bogus", "f"]),
    ("cc09-ref-unlabeled", "strict", "printf x > ref; printf x > f", "", "",
     ["--reference=ref", "f"]),
    ("cc10-ref-missing", "strict", "printf x > f", "", "", ["--reference=nosuch", "f"]),
    ("cc11-ref-preempts-files", "strict", "printf x > ref", "", "",
     ["--reference=ref", "nosuchfile"]),
    ("cc12-ctx-operand-permuted", "strict", "printf x > f", "", "",
     ["ctx:user:role:s0", "-t", "type_t", "f"]),
    # full-context application succeeds on the WSL oracle (xattr accepted,
    # rc 0) and cannot on Windows — Rust vs C++ only (chcon.rs boundary)
    ("cc13-full-context", "win", "printf x > f", "", "",
     ["sys_u:role_r:type_t:s0", "f"]),
    ("cc14-full-verbose", "win", "printf x > f", "", "",
     ["-v", "sys_u:role_r:type_t:s0", "f"]),
    ("cc15-help", "strict", "", "", "", ["--help"]),
    ("cc16-version", "strict", "", "", "", ["--version"]),
    ("cc17-h-flag", "strict", "printf x > f", "", "", ["-h", "-t", "type_t", "f"]),
    ("cc18-preserve-root-flag-parse", "strict", "printf x > f", "", "",
     ["--preserve-root", "-t", "type_t", "f"]),
    ("cc19-missing-file-operand", "strict", "printf x > f", "", "", ["-t", "type_t"]),
    ("cc20-R-flag-parse", "strict", "mkdir d; printf x > d/f", "", "",
     ["-R", "-t", "type_t", "d"]),
    ("cc21-v-partial", "strict", "printf x > f", "", "",
     ["-v", "-t", "type_t", "f"]),
    ("cc22-help-abbrev", "strict", "", "", "", ["--hel"]),
]

runcon_rows = [
    ("rc01-ctx-no-command", "strict", "", "", "", ["ctx"]),
    ("rc02-single-word-cmd-is-ctx", "strict", "", "", "", ["true"]),
    ("rc03-ctx-true", "strict", "", "", "", ["ctx", "true"]),
    ("rc04-t-modifier", "strict", "", "", "", ["-t", "type_t", "true"]),
    ("rc05-c-modifier", "strict", "", "", "", ["-c", "true"]),
    ("rc06-c-u-modifiers", "strict", "", "", "", ["-c", "-u", "u", "true"]),
    ("rc07-u-value-form", "strict", "", "", "", ["--user=u", "true"]),
    ("rc08-type-value-form", "strict", "", "", "", ["--type=type_t", "true"]),
    ("rc09-l-modifier", "strict", "", "", "", ["-l", "s0", "true"]),
    ("rc10-r-modifier", "strict", "", "", "", ["-r", "role_r", "true"]),
    ("rc11-all-modifiers", "strict", "", "", "",
     ["-c", "-u", "user_u", "-r", "role_r", "-t", "type_t", "-l", "s0", "true"]),
    ("rc12-ctx-with-args", "strict", "", "", "",
     ["ctx", "/bin/sh", "-c", "echo hi"]),
    ("rc13-bogus-opt", "strict", "", "", "", ["--bogus"]),
    # bare (and modifier-only) runs print the CURRENT context on GNU
    # (getcon -> "kernel", rc 0); Windows has no context — Rust vs C++
    ("rc14-bare", "win", "", "", "", []),
    ("rc15-t-only", "win", "", "", "", ["-t", "type_t"]),
    ("rc16-help", "strict", "", "", "", ["--help"]),
    ("rc17-version", "strict", "", "", "", ["--version"]),
    ("rc18-bogus-short", "strict", "", "", "", ["-Q"]),
    ("rc19-missing-type-value", "strict", "", "", "", ["-t"]),
    ("rc20-help-abbrev", "strict", "", "", "", ["--hel"]),
    ("rc21-dashdash-then-ctx", "strict", "", "", "", ["--", "ctx", "true"]),
    ("rc22-ctx-nosuchcmd", "strict", "", "", "", ["ctx", "nosuchcmd"]),
]

cksum_rows = [
    ("ck01-crc-file", "strict", "printf '123456789' > ck9", "", "", ["ck9"]),
    ("ck02-crc-stdin", "strict", "", "", "123456789", []),
    ("ck03-crc-dash", "strict", "", "", "123456789", ["-"]),
    ("ck04-crc-empty", "strict", ": > e", "", "", ["e"]),
    ("ck05-crc-empty-stdin", "strict", "", "", "", []),
    ("ck06-two-files", "strict", "printf abc > a; printf ab > b", "", "", ["a", "b"]),
    ("ck07-missing", "strict", "", "", "", ["nosuch"]),
    ("ck08-missing-then-good", "strict", "printf abc > f", "", "", ["nosuch", "f"]),
    ("ck09-dir-operand", "strict", "mkdir d", "", "", ["d"]),
    ("ck10-bsd-named", "strict", "printf '123456789' > ck9", "", "", ["-a", "bsd", "ck9"]),
    ("ck11-bsd-stdin", "strict", "", "", "123456789", ["-a", "bsd"]),
    ("ck12-sysv-named", "strict", "printf '123456789' > ck9", "", "", ["-a", "sysv", "ck9"]),
    ("ck13-sysv-empty", "strict", ": > e", "", "", ["-a", "sysv", "e"]),
    ("ck14-sha256-tag", "strict", "printf '123456789' > ck9", "", "", ["-a", "sha256", "ck9"]),
    ("ck15-sha224-tag", "strict", "printf '123456789' > ck9", "", "", ["-a", "sha224", "ck9"]),
    ("ck16-sha512-tag", "strict", "printf '123456789' > ck9", "", "", ["-a", "sha512", "ck9"]),
    ("ck17-blake2b-tag", "strict", "printf '123456789' > ck9", "", "", ["-a", "blake2b", "ck9"]),
    ("ck18-blake2b-l256", "strict", "printf '123456789' > ck9", "", "",
     ["-a", "blake2b", "-l", "256", "ck9"]),
    ("ck19-untagged-sha256", "strict", "printf '123456789' > ck9", "", "",
     ["--untagged", "-a", "sha256", "ck9"]),
    ("ck20-untagged-crc", "strict", "printf '123456789' > ck9", "", "",
     ["--untagged", "ck9"]),
    ("ck21-z-named", "strict", "printf '123456789' > ck9", "", "", ["-z", "ck9"]),
    ("ck22-base64-sha256", "strict", "printf '123456789' > ck9", "", "",
     ["--base64", "-a", "sha256", "ck9"]),
    ("ck23-raw-crc", "strict", "printf '123456789' > ck9", "", "", ["--raw", "ck9"]),
    ("ck24-raw-sha256", "strict", "printf '123456789' > ck9", "", "",
     ["--raw", "-a", "sha256", "ck9"]),
    ("ck25-algo-bogus", "strict", "printf '123456789' > ck9", "", "", ["-a", "bogus", "ck9"]),
    ("ck26-algo-case-sensitive", "strict", "printf '123456789' > ck9", "", "",
     ["-a", "CRC", "ck9"]),
    ("ck27-algo-no-abbrev", "strict", "printf '123456789' > ck9", "", "", ["-a", "s", "ck9"]),
    ("ck28-l-not-blake", "strict", "printf '123456789' > ck9", "", "",
     ["-a", "sha256", "-l", "128", "ck9"]),
    ("ck29-l-invalid", "strict", "printf '123456789' > ck9", "", "",
     ["-a", "blake2b", "-l", "7", "ck9"]),
    ("ck30-l-over-max", "strict", "printf '123456789' > ck9", "", "",
     ["-a", "blake2b", "-l", "520", "ck9"]),
    ("ck31-tag-explicit", "strict", "printf '123456789' > ck9", "", "", ["--tag", "ck9"]),
    # #1767: -c fixtures are printf literals, never host-`cksum` output.
    # The Windows gate sides resolve `cksum` to whatever is on PATH — on
    # the CI runner that is Git Bash's coreutils 8.32, which rejects
    # -a/--base64, so ok.lst/bad.lst/gone.lst/b64.lst/u.lst came out EMPTY
    # there while WSL GNU 9.4 wrote real lines; both Windows impls then
    # correctly rejected the empty lists (r_rc=1 vs g_rc=0/1 on
    # ck32/33/34/36/46, ledger run 43679496077). Literal fixtures are
    # byte-identical on every side; the constants are the probed GNU 9.4
    # outputs (sha256('123456789')=15e2...eb225, its base64 form
    # FeKw...siU=, crc=930766865 — oracle-verified 2026-11-15).
    ("ck32-check-ok", "strict",
     "printf '123456789' > ck9; printf 'SHA256 (ck9) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\\n' > ok.lst", "", "", ["-c", "ok.lst"]),
    ("ck33-check-failed", "strict",
     "printf '123456789' > ck9; printf 'SHA256 (ck9) = 0000000000000000000000000000000000000000000000000000000000000000\\n' > bad.lst", "", "",
     ["-c", "bad.lst"]),
    ("ck34-check-missing", "strict",
     "printf '123456789' > ck9; printf 'SHA256 (gone) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\\n' > gone.lst", "", "",
     ["-c", "gone.lst"]),
    # ck35 keeps mode=exit but the fixture is now a WELL-FORMED wrong
    # digest (was `sed s/<sha>/00/` -> `= 00`, a malformed line GNU rejects
    # as improperly formatted; the row's name says FAILED, and GNU 9.4
    # verifies ZERO64 as a real mismatch: --status stays fully silent,
    # rc 1 — probed).
    ("ck35-check-status-failed", "exit",
     "printf '123456789' > ck9; printf 'SHA256 (ck9) = 0000000000000000000000000000000000000000000000000000000000000000\\n' > bad.lst", "", "",
     ["--status", "-c", "bad.lst"]),
    ("ck36-check-quiet-ok", "strict",
     "printf '123456789' > ck9; printf 'SHA256 (ck9) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\\n' > ok.lst", "", "",
     ["--quiet", "-c", "ok.lst"]),
    ("ck37-check-ignore-missing", "strict",
     "printf '123456789' > ck9; printf 'SHA256 (gone) = 15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225\\n' > gone.lst", "", "",
     ["--ignore-missing", "-c", "gone.lst"]),
    ("ck38-check-crc-lines-rejected", "strict",
     "printf '123456789' > ck9; printf '930766865 9 ck9\\n' > crc.lst", "", "", ["-c", "crc.lst"]),
    ("ck39-check-untagged-rejected", "strict",
     "printf '123456789' > ck9; printf '15e2b0d3c33891ebb0f1ef609ec419420c20e320ce94c65fbc8c3312448eb225  ck9\\n' > u.lst", "", "",
     ["-c", "u.lst"]),
    ("ck40-check-garbage", "strict", "printf 'garbage\\n' > g.lst", "", "", ["-c", "g.lst"]),
    ("ck41-check-empty-list", "strict", ": > none.lst", "", "", ["-c", "none.lst"]),
    ("ck42-help", "strict", "", "", "", ["--help"]),
    ("ck43-version", "strict", "", "", "", ["--version"]),
    ("ck44-blake2b-l8", "strict", "printf '123456789' > ck9", "", "",
     ["-a", "blake2b", "-l", "8", "ck9"]),
    ("ck45-multi-two-files-sha", "strict", "printf abc > a; printf ab > b", "", "",
     ["-a", "sha256", "a", "b"]),
    ("ck46-check-base64-ok", "strict",
     "printf '123456789' > ck9; printf 'SHA256 (ck9) = FeKw08M4keuw8e9gnsQZQgwg4yDOlMZfvIwzEkSOsiU=\\n' > b64.lst", "", "",
     ["-c", "b64.lst"]),
    ("ck47-md5-tagged", "strict", "printf 'abc' > f", "", "", ["-a", "md5", "f"]),
    ("ck48-sha1-tagged", "strict", "printf 'abc' > f", "", "", ["-a", "sha1", "f"]),
    ("ck49-md5-untagged", "strict", "printf 'abc' > f", "", "",
     ["-a", "md5", "--untagged", "f"]),
    ("ck50-check-md5-ok", "strict",
     "printf 'abc' > f; printf 'MD5 (f) = 900150983cd24fb0d6963f7d28e17f72\\n' > m.lst", "", "",
     ["-c", "m.lst"]),
    ("ck51-check-sha1-ok", "strict",
     "printf 'abc' > f; printf 'SHA1 (f) = a9993e364706816aba3e25717850c26c9cd0d89d\\n' > s.lst", "", "",
     ["-c", "s.lst"]),
    ("ck52-check-md5-failed", "strict",
     "printf 'abc' > f; printf 'MD5 (f) = 00000000000000000000000000000000\\n' > b.lst", "", "",
     ["-c", "b.lst"]),
    ("ck53-check-md5-lower-tag", "strict",
     "printf 'abc' > f; printf 'md5 (f) = 900150983cd24fb0d6963f7d28e17f72\\n' > l.lst", "", "",
     ["-c", "l.lst"]),
    ("ck54-md5-base64", "strict", "printf 'abc' > f", "", "",
     ["-a", "md5", "--base64", "f"]),
    # ---- 2026-11-17 parity lane (GNU digest.c 9.4 probes) ----
    # #1752/#1362/#1411: check malformed summaries, base64 digest validation,
    # text/binary and tag/untagged last-wins, untagged check lines under -a.
    ("ck55-check-malformed-default", "strict",
     "printf 'hello' > good.txt; printf 'bad-line\\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\\n' > mixed.lst", "", "",
     ["-c", "mixed.lst"]),
    ("ck56-check-malformed-warn", "strict",
     "printf 'hello' > good.txt; printf 'bad-line\\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\\n' > mixed.lst", "", "",
     ["--warn", "-c", "mixed.lst"]),
    ("ck57-check-malformed-strict", "strict",
     "printf 'hello' > good.txt; printf 'bad-line\\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\\n' > mixed.lst", "", "",
     ["--strict", "-c", "mixed.lst"]),
    ("ck58-check-malformed-status", "strict",
     "printf 'hello' > good.txt; printf 'bad-line\\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\\n' > mixed.lst", "", "",
     ["--status", "-c", "mixed.lst"]),
    ("ck59-check-malformed-plural", "strict",
     "printf 'hello' > good.txt; printf 'bad-line\\nbad-two\\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\\n' > mixed2.lst", "", "",
     ["--strict", "-c", "mixed2.lst"]),
    ("ck60-check-comments-empty", "strict",
     "printf 'hello' > good.txt; printf '# note\\n\\nMD5 (good.txt) = 5d41402abc4b2a76b9719d911017c592\\n' > comments.lst", "", "",
     ["-c", "comments.lst"]),
    ("ck61-check-base64-bad-padding", "strict",
     "printf 'hello' > good.txt; printf 'SHA256 (good.txt) = LPJNul+wow4m6DsqxbninhsWHlwfp0JecwQzYpOLmCQX\\n' > pad.lst", "", "",
     ["-c", "pad.lst"]),
    ("ck62-check-base64-tamper", "strict",
     "printf 'hello' > good.txt; printf 'SHA256 (good.txt) = XXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXXX=\\n' > tamper.lst", "", "",
     ["-c", "tamper.lst"]),
    ("ck65-text-binary-last-wins-tagged", "strict", "printf 'data\\n' > f", "", "",
     ["-a", "md5", "-t", "-b", "f"]),
    ("ck66-text-binary-last-wins-untagged", "strict", "printf 'data\\n' > f", "", "",
     ["-a", "md5", "--untagged", "-t", "-b", "f"]),
    ("ck67-binary-text-last-wins-untagged", "strict", "printf 'data\\n' > f", "", "",
     ["-a", "md5", "--untagged", "-b", "-t", "f"]),
    ("ck68-text-tagged-conflict", "strict", "printf 'data\\n' > f", "", "",
     ["-a", "md5", "-b", "-t", "f"]),
    ("ck69-tag-untagged-last-wins", "strict", "printf 'data\\n' > f", "", "",
     ["-a", "md5", "--tag", "--untagged", "f"]),
    ("ck70-untagged-tag-last-wins", "strict", "printf 'data\\n' > f", "", "",
     ["-a", "md5", "--untagged", "--tag", "f"]),
    ("ck71-crc-text-tagged-conflict", "strict", "printf 'data\\n' > f", "", "",
     ["-t", "f"]),
    ("ck72-crc-untagged-text", "strict", "printf 'data\\n' > f", "", "",
     ["--untagged", "-t", "f"]),
    ("ck78-warn-without-check", "strict", "printf 'data\\n' > f", "", "", ["--warn", "f"]),
    ("ck79-check-binary-error", "strict",
     "printf 'data\\n' > f; printf 'MD5 (f) = 6137cde4893c59f76f005a8123d8e8e6\\n' > l.lst", "", "",
     ["-c", "-b", "l.lst"]),
    ("ck80-check-crc-algo-error", "strict",
     "printf 'data\\n' > f; printf 'MD5 (f) = 6137cde4893c59f76f005a8123d8e8e6\\n' > l.lst", "", "",
     ["-a", "crc", "-c", "l.lst"]),
    ("ck81-base64-raw-conflict", "strict", "printf 'data\\n' > f", "", "",
     ["--base64", "--raw", "f"]),
]

chgrp_rows = [
    ("cg01-numeric-0", "strict", "printf x > f", "", "", ["0", "f"]),
    ("cg02-numeric-plus", "strict", "printf x > f", "", "", ["+1", "f"]),
    ("cg03-empty-group", "strict", "printf x > f", "", "", ["", "f"]),
    ("cg04-numeric-huge", "strict", "printf x > f", "", "", ["99999999999", "f"]),
    ("cg05-unknown-group", "strict", "printf x > f", "", "", ["nosuchgrp", "f"]),
    ("cg06-colon-syntax", "strict", "printf x > f", "", "", [":0", "f"]),
    ("cg07-missing-file", "strict", "", "", "", ["0", "nosuchfile"]),
    ("cg08-extra-operand", "strict", "printf x > f; printf x > g", "", "", ["0", "f", "g"]),
    ("cg09-no-operand", "strict", "", "", "", []),
    ("cg10-one-operand", "strict", "", "", "", ["root"]),
    ("cg11-ref-missing", "strict", "printf x > f", "", "", ["--reference=nosuch", "f"]),
    ("cg12-ref-ok", "strict", "printf x > ref; printf x > f", "", "",
     ["--reference=ref", "f"]),
    ("cg13-ref-then-missing-file", "strict", "printf x > ref", "", "",
     ["--reference=ref", "nosuchfile"]),
    ("cg14-recursive-combo-error", "strict", "printf x > f", "", "",
     ["-R", "--dereference", "0", "f"]),
    ("cg15-preserve-root", "strict", "", "", "", ["--preserve-root", "-R", "0", "/"]),
    ("cg16-f-invalid-group", "strict", "printf x > f", "", "", ["-f", "nosuchgrp", "f"]),
    ("cg17-minus-1-option", "strict", "", "", "", ["-1"]),
    ("cg18-from-unrecognized", "strict", "printf x > f", "", "",
     ["--from=bad", "root", "f"]),
    # named-group changes embed Windows group names — Rust vs C++ only
    ("cg19-named-group-verbose", "win", "printf x > f", "", "",
     ["-v", "Everyone", "f"]),
    ("cg20-named-group-silent", "win", "printf x > f", "", "", ["Everyone", "f"]),
    # Numeric group: GNU accepts a gid operand; the 1.x C++ applet rejects
    # it outright ("invalid group"), the rust2 port accepts with the
    # documented mapped-SID no-op face ("retained as <rid>"). The C++
    # deviation is inherited-not-fixed -> record-only note.
    ("cg21-numeric-verbose", "note", "printf x > f", "", "", ["-v", "1", "f"]),
    ("cg22-help", "strict", "", "", "", ["--help"]),
    ("cg23-version", "strict", "", "", "", ["--version"]),
    ("cg24-numeric-two-files", "strict", "printf x > a; printf x > b", "", "",
     ["0", "a", "b"]),
    # A1 preserve-root closure surfaces (probed WSL coreutils 9.4, 2026-11-14):
    # dereference state machine, preserve-root parse/order, dot spec refusal.
    # Named mutators stay exit/note (Windows group database, not GNU gid).
    ("cg26-deref-with-H", "exit", "printf x > f", "", "",
     ["-R", "--dereference", "-H", "0", "f"]),
    ("cg28-preserve-flag", "exit", "mkdir d", "", "",
     ["-R", "--preserve-root", "0", "d"]),
    ("cg29-preserve-last-wins", "exit", "mkdir d", "", "",
     ["-R", "--preserve-root", "--no-preserve-root", "0", "d"]),
    ("cg32-dot-spec", "strict", "printf x > f", "", "", ["1.2", "f"]),
    ("cg34-v-retained", "note", "printf x > f", "", "", ["-v", "0", "f"]),
    # #2007: dangling-link shapes. The rc is the gated surface here;
    # the message wording and the real link-group change are pinned
    # by the chgrp.rs unit tests (stderr is never gated, and named
    # groups are Windows-side names).
    ("cg35-dangling-deref", "exit", "ln -s gone dangling", "", "",
     ["0", "dangling"]),
    ("cg36-dangling-h", "exit", "ln -s gone dangling", "", "",
     ["-h", "0", "dangling"]),
    ("cg37-recursive-dangling", "exit", "ln -s gone dangling", "", "",
     ["-R", "0", "dangling"]),
]

du_rows = [
    ("du01-file-default", "strict", "printf '12345' > f5", "", "", ["f5"]),
    ("du02-file-empty", "strict", ": > empty", "", "", ["empty"]),
    ("du03-bytes", "strict", "printf '12345' > f5", "", "", ["-b", "f5"]),
    ("du04-apparent", "strict", "printf '12345' > f5", "", "",
     ["--apparent-size", "f5"]),
    ("du05-B1", "strict", "printf '12345' > f5", "", "", ["-B1", "f5"]),
    ("du06-human", "strict", "printf '12345' > f5", "", "", ["-h", "f5"]),
    ("du07-si", "strict", "printf '12345' > f5", "", "", ["--si", "f5"]),
    ("du08-k", "strict", "printf '12345' > f5", "", "", ["-k", "f5"]),
    ("du09-B1M", "strict", "printf '12345' > f5", "", "", ["-B1M", "f5"]),
    ("du10-two-files", "strict", "printf a > a; printf b > b", "", "", ["a", "b"]),
    ("du11-total-files", "strict", "printf a > a; printf b > b", "", "", ["-c", "a", "b"]),
    ("du12-missing", "strict", "", "", "", ["nosuch"]),
    ("du13-missing-then-file", "strict", "printf a > a", "", "", ["nosuch", "a"]),
    ("du14-inodes-file", "strict", "printf a > a", "", "", ["--inodes", "a"]),
    ("du15-bytes-4097", "strict",
     "awk 'BEGIN{for(i=0;i<4097;i++)printf \"x\"}' > f4k1", "", "", ["-b", "f4k1"]),
    ("du16-human-4097", "strict",
     "awk 'BEGIN{for(i=0;i<4097;i++)printf \"x\"}' > f4k1", "", "", ["-h", "f4k1"]),
    ("du17-inodes-dir", "strict",
     "mkdir -p d1/d2; printf a > d1/x; printf b > d1/d2/y", "", "", ["--inodes", "d1"]),
    ("du18-inodes-dir-sub", "strict",
     "mkdir -p d1/d2; printf a > d1/x; printf b > d1/d2/y", "", "", ["--inodes", "d1/d2"]),
    ("du19-bytes-dir-apparent", "win",
     "mkdir -p d1/d2; printf a > d1/x; printf b > d1/d2/y", "", "", ["-b", "d1"]),
    ("du20-default-dir", "win",
     "mkdir -p d1/d2; printf a > d1/x; printf b > d1/d2/y", "", "", ["d1"]),
    ("du21-exclude", "strict",
     "mkdir -p d1/d2; printf a > d1/x; printf b > d1/d2/y", "", "",
     ["-b", "-a", "--exclude=x", "d1"]),
    ("du22-threshold", "strict",
     "mkdir -p d1/d2; printf a > d1/x; printf b > d1/d2/y", "", "",
     ["-b", "-a", "-t", "20", "d1"]),
    ("du23-max-depth-0", "strict", "mkdir d; printf a > d/x", "", "", ["-b", "-d0", "d"]),
    ("du24-summarize", "strict", "mkdir d; printf a > d/x", "", "", ["-b", "-s", "d"]),
    # Fixture via absolute epoch seconds (as dt39): GNU `touch -t` reads
    # the stamp in local time, the C++ 1.x touch in UTC, so a -t fixture
    # lands 8h apart across sides on this host. @seconds is TZ-independent,
    # leaving du --time + TZ conversion as the only variable.
    ("du25-time-pinned", "strict",
     "printf '12345' > f5; touch -d @1577836800 f5", "TZ=UTC", "", ["--time", "-b", "f5"]),
    ("du26-time-atime", "strict",
     "printf '12345' > f5; touch -d @1577836800 f5", "TZ=UTC", "",
     ["--time=atime", "-b", "f5"]),
    ("du27-null-term", "strict", "printf '12345' > f5", "", "", ["-b", "-0", "f5"]),
    # --files0-from (du.c process_file_list, probed w5 probe-du-f0f*.sh)
    ("du30-f0f-rows", "strict",
     "printf 'd1\\0d1/d2\\0' > list.nul; mkdir -p d1/d2", "", "",
     ["--files0-from=list.nul", "-b"]),
    ("du31-f0f-missing-list", "strict", "", "", "", ["--files0-from=nosuch.nul", "-b"]),
    ("du32-f0f-empty-list", "strict", ": > empty.nul", "", "",
     ["--files0-from=empty.nul", "-b"]),
    ("du33-f0f-combined-operand", "strict", "printf 'd1\\0' > list.nul; mkdir -p d1", "", "",
     ["--files0-from=list.nul", "-b", "d1"]),
    ("du34-f0f-bad-name", "exit",
     "printf 'd1\\0\\0d1/d2\\0' > bad.nul; mkdir -p d1/d2", "", "",
     ["--files0-from=bad.nul", "-b"]),
    # repeated operands: one process-wide already-counted hash (du.c
    # hash_ins/seen_file), -l bypasses it (probed w5 probe-du-dedupe.sh)
    ("du35-repeated-dir", "strict", "mkdir -p d1/d2; echo x > d1/f", "", "",
     ["-b", "d1", "d1"]),
    ("du36-repeated-dir-l", "strict", "mkdir -p d1/d2; echo x > d1/f", "", "",
     ["-lb", "d1", "d1"]),
    ("du37-repeated-file", "strict", "printf '12345' > f5", "", "",
     ["-b", "f5", "f5"]),
    ("du38-repeated-file-l", "strict", "printf '12345' > f5", "", "",
     ["-lb", "f5", "f5"]),
    ("du39-nested-operand", "strict", "mkdir -p d1/d2; echo x > d1/f", "", "",
     ["-b", "d1", "d1/d2"]),
    ("du40-repeated-zero-size", "strict", ": > f0", "", "", ["-b", "f0", "f0"]),
    ("du28-help", "win", "", "", "", ["--help"]),
    ("du29-version", "win", "", "", "", ["--version"]),
    ("du30-noargs", "win", "mkdir -p d; printf a > d/x", "", "", ["-b"]),
    ("du31-block-size-bogus", "strict", "printf a > a", "", "",
     ["--block-size=bogus", "a"]),
    ("du32-d0-file", "strict", "printf a > a", "", "", ["-b", "-d", "0", "a"]),
    # -L/-H operand liveness (#1656, old-exe parity rows for the 1.x fix
    # landed in d6614d2f): a LIVE directory link is walked under the OPERAND
    # spelling; a DANGLING link reports "cannot access" with no errno text
    # and rc 1. `-b` keeps the value platform-free (apparent bytes: dir 0,
    # file content only). Symlink fixtures need SeCreateSymbolicLinkPrivilege
    # on the Windows sides, so a host without it reports these SKIPped.
    ("du41-deref-all-link-bytes", "strict",
     "mkdir -p d1; printf ab > d1/f; ln -s d1 dlink", "", "",
     ["-L", "-b", "dlink"]),
    ("du42-deref-args-link-bytes", "strict",
     "mkdir -p d1; printf ab > d1/f; ln -s d1 dlink", "", "",
     ["-H", "-b", "dlink"]),
    ("du43-deref-long-form-link-bytes", "strict",
     "mkdir -p d1; printf ab > d1/f; ln -s d1 dlink", "", "",
     ["--dereference", "-b", "--summarize", "dlink"]),
    ("du44-deref-dangling-link", "exit",
     "printf x > gone; ln -s gone dangle; rm gone", "", "", ["-L", "dangle"]),
    ("du45-deref-args-dangling-link", "exit",
     "printf x > gone; ln -s gone dangle; rm gone", "", "", ["-H", "dangle"]),
    # Without -L/-H du lstats the link; the VALUE is platform-bound (ext4
    # stores short link targets inline at 0 blocks, NTFS/junction records
    # differ), so the row is win-mode: Rust vs C++ status only.
    ("du46-noderef-link-value", "win",
     "mkdir -p d1; printf ab > d1/f; ln -s d1 dlink", "", "",
     ["-b", "dlink"]),
    # #1670 (PR #1730) followed-operand identity: GNU hashes `-L` entries by
    # (st_dev, st_ino), so the same file reached through a link spelling and
    # its real name counts once, under the spelling that arrived first; -l
    # disables the dedup. File links keep the row strict-comparable (dir
    # totals carry the platform's own directory allocation). Symlink
    # fixtures need SeCreateSymbolicLinkPrivilege on the Windows sides ->
    # SKIPped on hosts without it, exercised on CI.
    ("du47-deref-file-operand-dedup", "strict",
     "printf ab > f; ln -s f flink", "", "", ["-L", "-s", "flink", "f"]),
    ("du48-deref-file-operand-dedup-reversed", "strict",
     "printf ab > f; ln -s f flink", "", "", ["-L", "-s", "f", "flink"]),
    ("du49-deref-args-count-links-keeps-both", "strict",
     "printf ab > f; ln -s f flink", "", "", ["-L", "-l", "-s", "flink", "f"]),
    # #1748: -L must descend through a directory link that appears INSIDE
    # the walked tree, and a link operand must show its children under -a
    # (du41-49 only used `-b`, whose single total row masked the missing
    # walk). The exe sides build the DrvFs LX reparse point with `wsl.exe
    # ln`, which needs no SeCreateSymbolicLinkPrivilege.
    ("du50-deref-child-dir-link", "strict",
     'mkdir -p d1; printf ab > d1/f; mkdir tree; if [ "$(uname -s)" = Linux ]; then ln -s ../d1 tree/rel; else wsl.exe ln -s ../d1 tree/rel; fi',
     "", "", ["-a", "-b", "-L", "tree"]),
    ("du51-deref-link-operand-children", "strict",
     'mkdir -p d1; printf ab > d1/f; if [ "$(uname -s)" = Linux ]; then ln -s d1 dlink; else wsl.exe ln -s d1 dlink; fi',
     "", "", ["-a", "-b", "-L", "dlink"]),
]

date_rows = [
    ("dt01-default-iso", "strict", "", "TZ=UTC", "", ["-d", "2020-01-02 03:04:05 UTC"]),
    ("dt02-F", "strict", "", "TZ=UTC", "", ["-d", "2020-01-02 03:04:05 UTC", "+%F"]),
    ("dt03-ymdhms", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-02 03:04:05 UTC", "+%Y%m%d%H%M%S"]),
    ("dt04-epoch-s", "strict", "", "TZ=UTC", "", ["-d", "@1234567890", "+%s"]),
    ("dt05-epoch-default", "strict", "", "TZ=UTC", "", ["-u", "-d", "@1234567890"]),
    ("dt06-s-of-date", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-02 03:04:05 UTC", "+%s"]),
    ("dt07-R", "strict", "", "TZ=UTC", "", ["-R", "-d", "2020-01-02 03:04:05 UTC"]),
    ("dt08-rfc3339-seconds", "strict", "", "TZ=UTC", "",
     ["--rfc-3339=seconds", "-d", "2020-01-02 03:04:05 UTC"]),
    ("dt09-rfc3339-date", "strict", "", "TZ=UTC", "",
     ["--rfc-3339=date", "-d", "2020-01-02 03:04:05 UTC"]),
    ("dt10-rfc3339-ns", "strict", "", "TZ=UTC", "",
     ["--rfc-3339=ns", "-d", "2020-01-02 03:04:05 UTC"]),
    ("dt11-I", "strict", "", "TZ=UTC", "", ["-I", "-d", "2020-01-02 03:04:05 UTC"]),
    ("dt12-Iseconds", "strict", "", "TZ=UTC", "",
     ["-Iseconds", "-d", "2020-01-02 03:04:05 UTC"]),
    ("dt13-iso-minutes", "strict", "", "TZ=UTC", "",
     ["--iso-8601=minutes", "-u", "-d", "2020-01-02 03:04:05"]),
    ("dt14-iso-date", "strict", "", "TZ=UTC", "",
     ["--iso-8601=date", "-d", "2020-01-02 03:04:05"]),
    ("dt15-rfc-email", "strict", "", "TZ=UTC", "",
     ["--rfc-email", "-d", "2020-01-02 03:04:05 UTC"]),
    ("dt16-week-fields", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-02", "+%A|%B|%e|%j|%U|%W|%V|%G|%C|%y"]),
    ("dt17-am-pm", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-02 03:04:05", "+%N|%n|%t|%%|%p|%P|%k|%l"]),
    ("dt18-rel-day", "strict", "", "TZ=UTC", "", ["-d", "2020-01-31 + 1 day", "+%F"]),
    ("dt19-rel-month-roll", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-31 + 1 month", "+%F"]),
    ("dt20-rel-minus-day", "strict", "", "TZ=UTC", "", ["-d", "2020-03-01 - 1 day", "+%F"]),
    ("dt21-tz-offset-pos", "strict", "", "TZ=XYZ+5:30", "",
     ["-d", "2020-01-02 03:04:05 UTC", "+%F_%T_%z_%Z"]),
    ("dt22-tz-offset-neg", "strict", "", "TZ=GMT-8", "",
     ["-d", "2020-01-02 03:04:05 UTC", "+%T_%z"]),
    ("dt23-tz-dst-summer", "strict", "", "TZ=EST5EDT", "",
     ["-d", "2020-07-01 03:04:05 UTC", "+%F_%T_%z_%Z"]),
    ("dt24-tz-dst-winter", "strict", "", "TZ=EST5EDT", "",
     ["-d", "2020-01-02 03:04:05 UTC", "+%F_%T_%z_%Z"]),
    ("dt25-epoch-zero", "strict", "", "TZ=UTC", "", ["-u", "-d", "@0", "+%F_%T"]),
    ("dt26-epoch-negative", "strict", "", "TZ=UTC", "", ["-u", "-d", "@-1", "+%F_%T"]),
    ("dt27-leap-day", "strict", "", "TZ=UTC", "",
     ["-d", "2020-02-29 12:00:00 UTC", "+%s"]),
    ("dt28-half-word-time", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-02 03:04", "+%F_%T"]),
    ("dt29-year-9999", "strict", "", "TZ=UTC", "",
     ["-d", "9999-12-31 23:59:59", "+%F_%T"]),
    ("dt30-invalid-date", "strict", "", "TZ=UTC", "", ["-d", "not a date", "+%F"]),
    ("dt31-bogus-opt", "strict", "", "", "", ["--bogus"]),
    ("dt32-missing-d-arg", "strict", "", "", "", ["-d"]),
    ("dt33-unknown-conversion", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-02", "+%Q"]),
    ("dt34-nonplus-operand", "strict", "", "TZ=UTC", "",
     ["-d", "2020-01-02 03:04:05", "%F", "-d", "2020-02-02"]),
    ("dt35-empty-format", "strict", "", "TZ=UTC", "", ["-d", "2020-01-02", ""]),
    ("dt36-long-date-form", "strict", "", "TZ=UTC", "",
     ["--date=2020-01-02 03:04:05", "+%F"]),
    ("dt37-tz-est-winter-zone-suffix", "strict", "", "TZ=EST5EDT", "",
     ["-d", "2020-01-02 03:04:05 UTC", "+%F_%T_%z"]),
    # -s refuses on the Windows sides (product boundary: a compat layer must
    # not mutate the machine clock; the 1.x C++ applet refuses too, rc 1).
    # The WSL oracle host runs as root, so GNU ACCEPTS and sets its clock —
    # the strict premise only holds on a non-root oracle host, so this row
    # is a recorded note, never gated.
    ("dt38-set-refused", "note", "", "", "", ["-s", "2020-01-02 03:04:05"]),
    # Fixture via absolute epoch seconds: GNU `touch -t` reads the stamp in
    # local time while the C++ 1.x touch reads UTC, so a -t fixture lands
    # 8h apart across sides on this host and poisons the row. @seconds is
    # TZ-independent, leaving date -r + TZ conversion as the only variable.
    ("dt39-ref-file", "strict", "touch -d @1577836800 ref", "TZ=UTC", "",
     ["-r", "ref", "+%F_%T"]),
    ("dt40-help", "strict", "", "", "", ["--help"]),
    ("dt41-version", "strict", "", "", "", ["--version"]),
    ("dt42-debug-flag-parse", "strict", "", "TZ=UTC", "",
     ["--debug", "-d", "2020-01-02 03:04:05 UTC", "+%F"]),
    ("dt43-permute-operand", "strict", "", "TZ=UTC", "",
     ["+%F_%T", "-d", "2020-01-02 03:04:05 UTC"]),
    # Time-of-day operand forms (GNU parse_datetime): the military suffix
    # letters, the bare HHMM, the colon form and the lowercase meridian all
    # land in the same day. 102400 is six digits, which is NOT a valid
    # HHMMSS (seconds field overflows) and is rejected.
    ("dt44-time-hhmm-military-t", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "1024t", "+%H:%M:%S"]),
    ("dt45-time-hhmm", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "1024", "+%H:%M:%S"]),
    ("dt46-time-colon", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "17:24:00", "+%H:%M:%S"]),
    ("dt47-time-meridian", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "3:04pm", "+%H:%M:%S"]),
    ("dt48-time-military-z", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "1024z", "+%H:%M:%S"]),
    ("dt49-time-military-n", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "1024n", "+%H:%M:%S"]),
    ("dt50-iso-t-separator", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "2020-01-02T03:04:05", "+%F_%T"]),
    ("dt51-time-six-digits-invalid", "strict", "", "TZ=UTC", "",
     ["-u", "-d", "102400", "+%F"]),
    # Relative-date wording: the committed row ties only the exit status to
    # GNU (the rendered time is platform-bound), hence exit not strict.
    ("dt52-relative-plus-day-rc", "exit", "", "TZ=UTC", "",
     ["-u", "-d", "+1 day", "+%s"]),
    ("dt53-relative-tomorrow-rc", "exit", "", "TZ=UTC", "",
     ["-u", "-d", "tomorrow", "+%F"]),
    ("dt54-relative-next-week-rc", "exit", "", "TZ=UTC", "",
     ["-u", "-d", "next week", "+%F"]),
    ("dt55-relative-chain-rc", "exit", "", "TZ=UTC", "",
     ["-u", "-d", "+1 day +2 hours", "+%s"]),
    ("dt56-relative-month-rc", "exit", "", "TZ=UTC", "",
     ["-u", "-d", "+1 month", "+%s"]),
]

pinky_rows = [
    # Help/version surface: the dispatcher intercepts these tokens and prints
    # the WinuxCmd brand text, so the rows are win (ruling B, echo.tsv
    # ec29/ec30 precedent). pk06-bogus-then-help stays strict: --bogus is
    # seen first and is a real GNU-comparable diagnostic.
    ("pk01-help", "win", "", "", "", ["--help"]),
    ("pk02-version", "win", "", "", "", ["--version"]),
    ("pk03-help-abbrev", "win", "", "", "", ["--hel"]),
    ("pk04-version-abbrev", "win", "", "", "", ["--vers"]),
    ("pk05-help-then-bogus", "win", "", "", "", ["--help", "--bogus"]),
    ("pk06-bogus-then-help", "strict", "", "", "", ["--bogus", "--help"]),
    ("pk07-version-then-bogus", "win", "", "", "", ["--version", "-Z"]),
    ("pk08-help-with-user", "win", "", "", "", ["--help", "nosuchuser99"]),
    # Usage failures: empty stdout + rc 1 on every side (getopt diagnostics,
    # pinky.c usage(EXIT_FAILURE) without a -l user).
    ("pk09-invalid-short", "strict", "", "", "", ["-Z"]),
    ("pk10-invalid-bundled", "strict", "", "", "", ["-lZ", "root"]),
    ("pk11-unrecognized-long", "strict", "", "", "", ["--lookup", "root"]),
    ("pk12-long-needs-user", "strict", "", "", "", ["-l"]),
    ("pk13-long-needs-user-b", "strict", "", "", "", ["-l", "-b"]),
    ("pk14-bogus-with-operands", "strict", "", "", "", ["--bogus", "a", "b"]),
    ("pk15-bogus-before-user", "strict", "", "", "", ["-l", "--bogus", "root"]),
    # Short format with a filter matching nothing: byte-identical empty.
    ("pk16-f-filtered-empty", "strict", "", "", "", ["-f", "nosuchuser99"]),
    ("pk17-qf-filtered-empty", "strict", "", "", "", ["-q", "-f", "nosuchuser99"]),
    ("pk18-bundled-qf-empty", "strict", "", "", "", ["-qf", "nosuchuser99"]),
    # Long format, unresolved user: GNU's getpwnam-fail face (" ???" block,
    # early return) is byte-identical across the three sides.
    ("pk19-s-l-unknown", "strict", "", "", "", ["-s", "-l", "nosuchuser99"]),
    ("pk20-l-unknown", "strict", "", "", "", ["-l", "nosuchuser99"]),
    ("pk21-lb-unknown", "strict", "", "", "", ["-lb", "nosuchuser99"]),
    ("pk22-lh-lp-unknown", "strict", "", "", "",
     ["-l", "-h", "-p", "nosuchuser99"]),
    ("pk23-l-two-unknowns", "strict", "", "", "",
     ["-l", "nosuchuser1", "nosuchuser2"]),
    ("pk24-l-empty-operand", "strict", "", "", "", ["-l", "@EMPTY@"]),
    # Heading/row shapes: platform-inherent. The oracle host runs a hard
    # LC_TIME locale (When field width 16, ISO time) and reads utmp, which
    # has no entries under WSL; the Windows sides print the C++ 1.x
    # width-12 When and the WTS session row. Rust vs C++ rc (stdout
    # equality recorded in the ledger).
    ("pk25-default", "win", "", "", "", []),
    ("pk26-f", "win", "", "", "", ["-f"]),
    ("pk27-w", "win", "", "", "", ["-w"]),
    ("pk28-i", "win", "", "", "", ["-i"]),
    ("pk29-q", "win", "", "", "", ["-q"]),
    ("pk30-filtered-current-user", "win", "", "", "", ["cmx"]),
    ("pk31-ls-last-wins", "win", "", "", "", ["-l", "-s", "nosuchuser99"]),
    ("pk32-permute-option-after-user", "win", "", "", "", ["nosuchuser99", "-q"]),
    ("pk33-dashdash-user", "win", "", "", "", ["--", "root"]),
    ("pk34-l-current-user", "win", "", "", "", ["-l", "cmx"]),
    # -l with an unknown user succeeds on all sides; only the byte face of
    # the current-user block is platform-bound elsewhere, so rc-only here.
    ("pk35-l-unknown-exit", "exit", "", "", "", ["-l", "nosuchuser99"]),
]

# ---------------------------------------------------------------------------
# sed (#1488 sed lane): GNU sed 4.9 oracle (WSL, C.UTF-8).
#
# Conventions:
# * A script that starts with `/` is written with ONE leading blank (sed
#   skips it): the niubash harness channel rewrites a leading-slash argv
#   token for native children (`/a/d` -> `A:\d`, measured; see
#   PROBE-METHODOLOGY.md channel 1), the blank defeats that and is
#   semantically neutral on every side.
# * -i rows observe the edit with sed itself: `w /dev/stdout` echoes each
#   record as written into the in-place output, and listing the backup /
#   the edited file again as later operands shows their on-disk content
#   (operands open lazily, after the previous file's rename).
# * Error rows are strict on stdout+rc; their stderr bytes are compared
#   by gate/stderr-check.sh (GATE-REPORT.md "sed stderr").
SED_F5 = "printf 'one\\ntwo\\nthree\\nfour\\nfive\\n' > f"
SED_F10 = "seq 10 > f"
SED_AB = "printf 'ab\\ncd\\n' > f"
SED_NONL = "printf 'a\\nb' > f"
SED_TWO = "printf 'x1\\nx2\\n' > f1; printf 'y1\\ny2\\n' > f2"
sed_rows = [
    # --- options -----------------------------------------------------------
    ("sd001-print-default", "strict", SED_F5, "", "", ["p", "f"]),
    ("sd002-n-p", "strict", SED_F5, "", "", ["-n", "2p", "f"]),
    ("sd003-quiet-long", "strict", SED_F5, "", "", ["--quiet", "3p", "f"]),
    ("sd004-silent-long", "strict", SED_F5, "", "", ["--silent", "$p", "f"]),
    ("sd005-e-e-joined", "strict", SED_F5, "", "", ["-n", "-e", "1p", "-e", "3p", "f"]),
    ("sd006-e-a-continuation", "strict", SED_F5, "", "", ["-e", "1a\\", "-e", "added", "f"]),
    ("sd007-f-script", "strict", SED_F5 + "; printf '2d\\ns/e/E/g\\n' > s.sed", "", "", ["-f", "s.sed", "f"]),
    ("sd008-f-stdin-script", "strict", SED_F5, "", "1d", ["-f", "-", "f"]),
    ("sd009-expression-long", "strict", SED_F5, "", "", ["--expression=s/o/0/g", "f"]),
    ("sd010-file-long", "strict", SED_F5 + "; printf '$d\\n' > s.sed", "", "", ["--file=s.sed", "f"]),
    ("sd011-e-and-f-order", "strict", SED_F5 + "; printf 's/t/T/\\n' > s.sed", "", "", ["-e", "s/T/X/", "-f", "s.sed", "-e", "s/T/Y/", "f"]),
    ("sd012-E-groups", "strict", "", "", "abcabc", ["-E", "s/(b)(c)/\\2\\1/g"]),
    ("sd013-r-plus", "strict", "", "", "aaab", ["-r", "s/a+/X/"]),
    ("sd014-regexp-extended-long", "strict", "", "", "a|b", ["--regexp-extended", "s/a|b/X/g"]),
    ("sd015-E-after-e-ignored", "strict", "", "", "a+b", ["-e", "s/a+/X/", "-E"]),
    ("sd016-s-last-each", "strict", SED_TWO, "", "", ["-s", "-n", "$p", "f1", "f2"]),
    ("sd017-separate-long-lines", "strict", SED_TWO, "", "", ["--separate", "=", "f1", "f2"]),
    ("sd018-concat-stream", "strict", SED_TWO, "", "", ["-n", "$p;1p", "f1", "f2"]),
    ("sd019-i-noback", "strict", SED_AB, "", "", ["-i", "-e", "s/b/B/", "-e", "w /dev/stdout", "f", "f"]),
    ("sd020-i-suffix", "strict", SED_AB, "", "", ["-i.bak", "-e", "w /dev/stdout", "-e", "s/a/A/", "f", "f.bak", "f"]),
    ("sd021-i-star-suffix", "strict", SED_AB, "", "", ["-iold_*", "-e", "w /dev/stdout", "-e", "s/c/C/", "f", "old_f", "f"]),
    ("sd022-in-place-long", "strict", SED_AB, "", "", ["--in-place=.orig", "-e", "w /dev/stdout", "-e", "s/d/D/", "f", "f.orig", "f"]),
    ("sd023-i-no-files", "strict", "", "", "", ["-i", "p"]),
    ("sd024-i-stdin-dash", "strict", "", "", "x", ["-i", "p", "-"]),
    ("sd025-i-missing-file", "strict", SED_AB, "", "", ["-i", "-e", "w /dev/stdout", "nosuch", "f"]),
    ("sd026-i-separate-numbers", "strict", SED_TWO, "", "", ["-i", "-n", "-e", "$w /dev/stdout", "-e", "p", "f1", "f2"]),
    ("sd027-i-q-truncates", "strict", SED_F5, "", "", ["-i", "-e", "2q", "f", "-e", "w /dev/stdout"]),
    ("sd028-i-dir", "strict", "mkdir d", "", "", ["-i", "p", "d"]),
    ("sd029-z-null-data", "strict", "printf 'a\\0b\\0c' > f", "", "", ["-z", "s/^./X/", "f"]),
    ("sd030-z-N-anchor", "strict", "printf 'a\\0b\\0' > f", "", "", ["-z", "N;s/\\n/+/;s/a$/A/M", "f"]),
    ("sd031-null-data-long", "strict", "printf 'a\\0b\\0' > f", "", "", ["--null-data", "-n", "$=", "f"]),
    ("sd032-u-unbuffered", "strict", SED_F5, "", "", ["-u", "-n", "2,3p", "f"]),
    ("sd033-l-length", "strict", "", "", "abcdefghij", ["-l", "4", "-n", "l"]),
    ("sd034-line-length-long", "strict", "", "", "abcdefghij", ["--line-length=6", "-n", "l"]),
    ("sd035-l-zero-nowrap", "strict", "", "", "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz", ["-l", "0", "-n", "l"]),
    ("sd036-l-default-70", "strict", "", "", "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz", ["-n", "l"]),
    ("sd037-cols-env", "strict", "", "COLS=11", "abcdefghijklmnopqrstuvwxyz", ["-n", "l"]),
    ("sd038-posix-rejects-I", "strict", "", "", "a", ["--posix", "s/a/b/I"]),
    ("sd039-posix-rejects-oneliner", "strict", "", "", "a", ["--posix", "a foo"]),
    ("sd040-posix-classic-ok", "strict", "", "", "a", ["--posix", "a\\\nfoo"]),
    ("sd041-posix-no-plus-addr", "strict", SED_F5, "", "", ["--posix", "-n", "2,+1p", "f"]),
    ("sd042-posixly-correct-N", "strict", SED_F5, "POSIXLY_CORRECT=1", "", ["N;s/\\n/-/", "f"]),
    ("sd043-gnu-N-last-prints", "strict", SED_F5, "", "", ["N;s/\\n/-/", "f"]),
    ("sd044-debug-program", "strict", "", "", "abc", ["--debug", "s/b/X/;2d"]),
    ("sd045-debug-blocks", "strict", SED_AB, "", "", ["--debug", "-n", " /a/{h;x;G;p};$!N;l 3;y/abc/xyz/"]),
    ("sd046-debug-labels", "strict", SED_AB, "", "", ["--debug", ":top\ns/c/C/;t top\nb end\n:end\n=;F"]),
    ("sd047-follow-symlinks-regular", "strict", SED_AB, "", "", ["--follow-symlinks", "-i", "-e", "s/a/Z/", "-e", "w /dev/stdout", "f"]),
    ("sd048-sandbox-rejects-w", "strict", "", "", "a", ["--sandbox", "w out"]),
    ("sd049-sandbox-rejects-e", "strict", "", "", "a", ["--sandbox", "s/a/b/e"]),
    ("sd050-sandbox-rejects-r", "strict", "", "", "a", ["--sandbox", "r x"]),
    ("sd051-sandbox-allows-p", "strict", "", "", "a", ["--sandbox", "p"]),
    ("sd052-hash-n-first-line", "strict", SED_F5, "", "", ["#n\n2p", "f"]),
    ("sd053-hash-n-not-first", "strict", SED_F5, "", "", [" #n\n2p", "f"]),
    ("sd054-binary-noop", "strict", "printf 'a\\r\\nb\\r\\n' > f", "", "", ["-b", "s/$/|/", "f"]),
    ("sd055-help", "strict", "", "", "", ["--help"]),
    ("sd056-version", "win", "", "", "", ["--version"]),
    ("sd057-unknown-short", "strict", "", "", "", ["-k", "p"]),
    ("sd058-unknown-long", "strict", "", "", "", ["--bogus", "p"]),
    ("sd059-ambiguous-long", "strict", "", "", "", ["--s", "p"]),
    ("sd060-missing-e-arg", "strict", "", "", "", ["-e"]),
    ("sd061-no-script", "strict", "", "", "", []),
    ("sd062-long-abbrev", "strict", SED_F5, "", "", ["--qui", "--expr=3p", "f"]),
    ("sd063-options-after-operands", "strict", SED_F5, "", "", ["2p", "f", "-n"]),
    ("sd064-dashdash", "strict", SED_F5, "", "", ["-n", "--", "4p", "f"]),
    # --- s command --------------------------------------------------------------
    ("sd070-s-g", "strict", "", "", "hello world", ["s/o/0/g"]),
    ("sd071-s-nth", "strict", "", "", "aaaa", ["s/a/X/3"]),
    ("sd072-s-nth-g", "strict", "", "", "aaaa", ["s/a/X/2g"]),
    ("sd073-s-p-n", "strict", SED_F5, "", "", ["-n", "s/o/O/p", "f"]),
    ("sd074-s-w-stdout", "strict", SED_F5, "", "", ["s/e/E/w /dev/stdout", "f"]),
    ("sd075-s-I", "strict", "", "", "Hello HELLO", ["s/hello/x/Ig"]),
    ("sd076-s-i-lower", "strict", "", "", "ABC", ["s/b/x/i"]),
    ("sd077-s-M-anchors", "strict", SED_AB, "", "", ["N;s/^/>/Mg;s/$/</Mg", "f"]),
    ("sd078-s-m-dot", "strict", SED_AB, "", "", ["N;s/b.c/X/m", "f"]),
    ("sd079-s-backrefs", "strict", "", "", "abcd", ["s/\\(a\\)\\(b\\)\\(c\\)\\(d\\)/\\4\\3\\2\\1/"]),
    ("sd080-s-amp", "strict", "", "", "abc", ["s/b/[&]/"]),
    ("sd081-s-escaped-amp", "strict", "", "", "abc", ["s/b/\\&/"]),
    ("sd082-s-newline-escape", "strict", "", "", "a,b", ["s/,/\\n/"]),
    ("sd083-s-newline-literal", "strict", "", "", "a,b", ["s/,/\\\n/"]),
    ("sd084-s-upper-lower", "strict", "", "", "hello world", ["s/\\(hello\\) \\(world\\)/\\U\\1\\E \\u\\2/"]),
    ("sd085-s-L-l", "strict", "", "", "HELLO World", ["s/\\(.*\\) \\(.*\\)/\\L\\1 \\l\\2/"]),
    ("sd086-s-u-carry", "strict", "", "", "baaac", ["s/\\(\\)\\([a-z]\\)/\\u\\1\\2/"]),
    ("sd087-s-u-then-L", "strict", "", "", "baaac", ["s/\\(b\\)\\(a*\\)/\\u\\L\\2\\1/"]),
    ("sd088-s-U-amp-l", "strict", "", "", "baaac", ["s/a\\+/\\U&x\\lYZ/"]),
    ("sd089-s-delim-comma", "strict", "", "", "/usr/bin", ["s,/usr,/opt,"]),
    ("sd090-s-delim-escaped", "strict", "", "", "a/b", ["s/\\//|/"]),
    ("sd091-s-delim-pipe-literal", "strict", "", "", "a|b", ["s|a\\|b|X|"]),
    ("sd092-s-empty-regex-reuse", "strict", SED_F5, "", "", ["-n", " /o/s//0/gp", "f"]),
    ("sd093-s-empty-match-g", "strict", "", "", "abc", ["s/x*/-/g"]),
    ("sd094-s-star-after-match", "strict", "", "", "baaac", ["s/a*/x/g"]),
    ("sd095-s-empty-nth", "strict", "", "", "baaac", ["s/a*/x/2"]),
    ("sd096-s-caret-g", "strict", "", "", "aaa", ["s/^a/X/g"]),
    ("sd097-s-dollar", "strict", "", "", "abc", ["s/$/!/"]),
    ("sd098-s-e-flag", "strict", "", "", "echo from-e", ["s/x*//e"]),
    ("sd099-s-hex-dec-oct", "strict", "", "", "abc", ["s/b/[\\d65\\o102\\x43]/"]),
    ("sd100-s-x26-literal-amp", "strict", "", "", "abc", ["s/b/\\x26/"]),
    ("sd101-s-cX", "strict", "", "", "abc", ["s/b/<\\cA>/"]),
    ("sd102-s-tab-escape", "strict", "", "", "a b", ["s/ /\\t/"]),
    ("sd103-s-1496-nesting", "strict", "", "", "xxxx", ["s/^\\(\\(x\\)*\\)*$/[\\1|[\\2]]/"]),
    ("sd104-s-1496-ere", "strict", "", "", "xxxx", ["-E", "s/^((x)*)*$/[\\1|\\2]/"]),
    ("sd105-s-1496-min-count", "strict", "", "", "abcabc", ["s/^\\(.*\\)\\{2,\\}$/[\\1]/"]),
    ("sd106-s-1496-bounded", "strict", "", "", "aaa", ["s/^\\(a*\\)\\{2,3\\}$/[\\1]/"]),
    ("sd107-s-1496-alt", "strict", "", "", "abcd", ["s/^\\(a\\|ab\\)\\(c\\|bcd\\)\\(d*\\)$/[\\1|\\2|\\3]/"]),
    ("sd108-s-1495-nested-star", "strict", "", "", "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaab", ["s/\\(a*\\)*b/[\\1]/"]),
    ("sd109-s-leftmost-longest", "strict", "", "", "xabcx", ["-E", "s/a|ab|abc/<&>/"]),
    ("sd110-s-utf8-dot", "strict", "", "", "héllo", ["s/h.l/X/"]),
    ("sd111-s-utf8-upper", "strict", "", "", "éa", ["s/.*/\\U&/"]),
    # --- y ---------------------------------------------------------------------------
    ("sd120-y-basic", "strict", "", "", "hello", ["y/elo/ELO/"]),
    ("sd121-y-newline", "strict", SED_AB, "", "", ["N;y/\\n/ /", "f"]),
    ("sd122-y-escaped-delim", "strict", "", "", "a/b", ["y/a\\/b/x|y/"]),
    ("sd123-y-utf8", "strict", "", "", "héé", ["y/é/e/"]),
    ("sd124-y-length-error", "strict", "", "", "abc", ["y/abc/xy/"]),
    ("sd125-y-backslash", "strict", "printf 'a\\\\b\\n' > f", "", "", ["y/\\\\/|/", "f"]),
    # --- a i c -------------------------------------------------------------------------
    ("sd130-a-oneliner", "strict", SED_F5, "", "", ["2a  appended", "f"]),
    ("sd131-i-oneliner", "strict", SED_F5, "", "", ["$i inserted", "f"]),
    ("sd132-c-oneliner", "strict", SED_F5, "", "", ["3c changed", "f"]),
    ("sd133-a-classic", "strict", SED_F5, "", "", ["1a\\\n  kept-indent\\\nsecond", "f"]),
    ("sd134-a-backslash-space", "strict", "", "", "x", ["a\\  lead"]),
    ("sd135-a-escapes", "strict", "", "", "x", ["a   foo\\tbar\\q"]),
    ("sd136-c-range", "strict", SED_F5, "", "", ["2,4c\\\nREPL", "f"]),
    ("sd137-c-negated", "strict", SED_F5, "", "", ["$!c X", "f"]),
    ("sd138-a-then-q", "strict", SED_F5, "", "", ["1{a after\nq}", "f"]),
    ("sd139-a-missing-newline", "strict", SED_NONL, "", "", ["$a end", "f"]),
    ("sd140-i-before-n", "strict", SED_F5, "", "", ["1i head", "f"]),
    ("sd141-a-r-order", "strict", SED_F5 + "; printf 'R\\n' > r", "", "", ["1r r\n1a A", "f"]),
    ("sd142-a-empty-backslash", "strict", "", "", "x", ["a\\"]),
    ("sd143-a-trailing-backslash", "strict", "", "", "x", ["a foo\\"]),
    ("sd144-a-in-block-eats-brace", "strict", "", "", "x", ["1{a foo}"]),
    # --- other commands ----------------------------------------------------------------
    ("sd150-d", "strict", SED_F5, "", "", ["2d", "f"]),
    ("sd151-D-window", "strict", SED_F5, "", "", ["$!N;P;D", "f"]),
    ("sd152-n-next", "strict", SED_F5, "", "", ["n;d", "f"]),
    ("sd153-n-at-eof", "strict", SED_F5, "", "", ["-n", "$!{n;p}", "f"]),
    ("sd154-N-join", "strict", SED_F5, "", "", ["N;N;s/\\n/,/g", "f"]),
    ("sd155-P-first-line", "strict", SED_AB, "", "", ["-n", "N;P", "f"]),
    ("sd156-hold-reverse", "strict", SED_F5, "", "", ["-n", "1!G;h;$p", "f"]),
    ("sd157-H-g", "strict", SED_F5, "", "", ["-n", "H;${g;p}", "f"]),
    ("sd158-x-swap", "strict", SED_F5, "", "", ["x", "f"]),
    ("sd159-x-nonl-hold", "strict", SED_NONL, "", "", ["x", "f"]),
    ("sd160-b-label", "strict", SED_F5, "", "", [":a;N;$!ba;s/\\n/+/g", "f"]),
    ("sd161-b-end", "strict", SED_F5, "", "", ["2b;s/./X/", "f"]),
    ("sd162-t-loop", "strict", "", "", "1234567", [":a;s/\\B[0-9]\\{3\\}\\>/,&/;ta"]),
    ("sd163-T-branch", "strict", SED_F5, "", "", ["s/o/O/;T;s/$/!/", "f"]),
    ("sd164-equals", "strict", SED_F5, "", "", ["-n", "$=", "f"]),
    ("sd165-equals-each", "strict", SED_AB, "", "", ["=", "f"]),
    ("sd166-l-escapes", "strict", "printf 'a\\tb\\\\c\\001\\n' > f", "", "", ["-n", "l", "f"]),
    ("sd167-l-utf8-octal", "strict", "", "", "é", ["-n", "l"]),
    ("sd168-l-arg", "strict", "", "", "abcdef", ["-n", "l 3"]),
    ("sd169-l-1", "strict", "", "", "abc", ["l 1"]),
    ("sd170-q-exit", "strict", SED_F5, "", "", ["2q5", "f"]),
    ("sd171-Q-exit", "strict", SED_F5, "", "", ["2Q 7", "f"]),
    ("sd172-q-default", "strict", SED_F5, "", "", ["3q", "f"]),
    ("sd173-r-file", "strict", SED_F5 + "; printf 'INS\\n' > ins", "", "", ["2r ins", "f"]),
    ("sd174-r-missing-ok", "strict", SED_F5, "", "", ["2r nosuch", "f"]),
    ("sd175-0r-prepend", "strict", SED_F5 + "; printf 'TOP\\n' > ins", "", "", ["0r ins", "f"]),
    ("sd176-R-lines", "strict", SED_F5 + "; printf 'r1\\nr2\\n' > rr", "", "", ["R rr", "f"]),
    ("sd177-R-nonl", "strict", SED_AB + "; printf 'x' > rx", "", "", ["R rx", "f"]),
    ("sd178-w-stdout", "strict", SED_F5, "", "", ["-n", "2,3w /dev/stdout", "f"]),
    ("sd179-W-first-line", "strict", SED_AB, "", "", ["-n", "N;W /dev/stdout", "f"]),
    ("sd180-z-zap", "strict", SED_F5, "", "", ["2z", "f"]),
    ("sd181-F-stdin", "strict", "", "", "x", ["F"]),
    ("sd182-F-file", "strict", SED_AB, "", "", ["-n", "1F", "f"]),
    ("sd183-e-command", "strict", "", "", "x", ["1e echo hi"]),
    ("sd184-v-ok", "strict", "", "", "x", ["v 4.2"]),
    ("sd185-v-newer", "strict", "", "", "x", ["v 9.0"]),
    ("sd186-block-nested", "strict", SED_F5, "", "", ["-n", "2,4{/t/{p}}", "f"]),
    ("sd187-comments", "strict", SED_F5, "", "", ["-n", "# comment\n2p # trailing\n3p", "f"]),
    ("sd188-semicolons-braces", "strict", SED_F5, "", "", ["-n", "2{p;p};4p;", "f"]),
    ("sd189-b-label-space-stops", "strict", SED_F5, "", "", ["-n", "b x\n:x\n1p", "f"]),
    ("sd190-L-internal-error", "exit", "", "", "a", ["L"]),
    ("sd191-addr-w-stdout", "strict", SED_F5, "", "", ["-n", " /o/w /dev/stdout", "f"]),
    # --- addresses ----------------------------------------------------------------------
    ("sd200-addr-num", "strict", SED_F10, "", "", ["-n", "7p", "f"]),
    ("sd201-addr-last", "strict", SED_F10, "", "", ["-n", "$p", "f"]),
    ("sd202-addr-regex", "strict", SED_F5, "", "", ["-n", " /^t/p", "f"]),
    ("sd203-addr-custom-delim", "strict", SED_F5, "", "", ["-n", "\\%o%p", "f"]),
    ("sd204-addr-I", "strict", SED_F5, "", "", ["-n", " /ONE/Ip", "f"]),
    ("sd205-addr-M", "strict", SED_AB, "", "", ["-n", "N; /^cd/Mp", "f"]),
    ("sd206-addr-empty-last-regex", "strict", SED_F5, "", "", ["-n", " /o/{//p}", "f"]),
    ("sd207-addr-step", "strict", SED_F10, "", "", ["-n", "0~3p", "f"]),
    ("sd208-addr-first-step", "strict", SED_F10, "", "", ["-n", "2~4p", "f"]),
    ("sd209-addr-plus", "strict", SED_F10, "", "", ["-n", " /4/,+2p", "f"]),
    ("sd210-addr-tilde", "strict", SED_F10, "", "", ["-n", "2,~4p", "f"]),
    ("sd211-addr-tilde-multiple", "strict", SED_F10, "", "", ["-n", "4,~4p", "f"]),
    ("sd212-addr-zero-regex", "strict", SED_F5, "", "", ["-n", "0,/o/p", "f"]),
    ("sd213-addr-one-regex", "strict", SED_F5, "", "", ["-n", "1,/o/p", "f"]),
    ("sd214-addr-bang-space", "strict", SED_F5, "", "", ["-n", "2,4 ! p", "f"]),
    ("sd215-addr-reverse-range", "strict", SED_F5, "", "", ["-n", "4,2p", "f"]),
    ("sd216-addr-regex-range", "strict", SED_F10, "", "", ["-n", " /3/,/5/p", "f"]),
    ("sd217-addr-range-restart", "strict", "printf 'a\\nb\\na\\nb\\n' > f", "", "", ["-n", " /a/,/b/=", "f"]),
    ("sd218-addr-last-across-files", "strict", SED_TWO + "; : > empty", "", "", ["-n", "$p", "f1", "f2", "empty"]),
    ("sd219-addr-plus-zero", "strict", SED_F5, "", "", ["-n", " /t/,+0p", "f"]),
    ("sd220-addr-step-zero", "strict", SED_F5, "", "", ["-n", "2~0p", "f"]),
    ("sd221-addr-num-regex-same-line", "strict", SED_F5, "", "", ["-n", "2,/t/p", "f"]),
    # --- regex GNU extensions ---------------------------------------------------------------
    ("sd230-re-bre-plus-q", "strict", "", "", "aaab", ["s/a\\+b\\?/X/"]),
    ("sd231-re-bre-alt", "strict", "", "", "cat dog", ["s/cat\\|dog/X/g"]),
    ("sd232-re-word", "strict", "", "", "foo_bar baz", ["s/\\w\\+/W/g"]),
    ("sd233-re-nonword", "strict", "", "", "a, b", ["s/\\W/_/g"]),
    ("sd234-re-space", "strict", "printf 'a b\\tc\\n' > f", "", "", ["s/\\s/_/g", "f"]),
    ("sd235-re-nonspace", "strict", "", "", "a b", ["s/\\S/x/g"]),
    ("sd236-re-boundary", "strict", "", "", "cat concat", ["s/\\bcat\\b/X/g"]),
    ("sd237-re-nonboundary", "strict", "", "", "cat concat", ["s/\\Bcat/X/g"]),
    ("sd238-re-word-start-end", "strict", "", "", "foo bar", ["s/\\<b/B/;s/o\\>/O/"]),
    ("sd239-re-buffer-anchors", "strict", SED_AB, "", "", ["N;s/\\`/[/;s/\\'/]/;s/^/</Mg", "f"]),
    ("sd240-re-classes", "strict", "", "", "aB3 _", ["s/[[:upper:]]/U/;s/[[:digit:]]/D/;s/[[:space:]]/S/"]),
    ("sd241-re-escape-newline", "strict", SED_AB, "", "", ["N;s/b\\nc/-/", "f"]),
    ("sd242-re-bracket-newline", "strict", SED_AB, "", "", ["N;s/[\\n]/-/", "f"]),
    ("sd243-re-tab-escape", "strict", "printf 'a\\tb\\n' > f", "", "", ["s/\\t/<T>/", "f"]),
    ("sd244-re-hex-escape", "strict", "", "", "abc", ["s/\\x62/X/"]),
    ("sd245-re-dec-oct", "strict", "", "", "abc", ["s/\\d97\\o142/X/"]),
    ("sd246-re-cX", "strict", "printf 'a\\001b\\n' > f", "", "", ["s/\\cA/^A/", "f"]),
    ("sd247-re-x2e-is-dot", "strict", "", "", "abc", ["s/\\x2e/X/"]),
    ("sd248-re-ere-interval", "strict", "", "", "aaaa", ["-E", "s/a{2,3}/X/"]),
    ("sd249-re-bre-interval", "strict", "", "", "aaaa", ["s/a\\{2\\}/X/g"]),
    ("sd250-re-backref-pattern", "strict", "", "", "abab xyxz", ["-E", "s/(..)\\1/<&>/g"]),
    ("sd251-re-M-dot-no-newline", "strict", SED_AB, "", "", ["N;s/b.c/X/M", "f"]),
    ("sd252-re-M-hat-list", "strict", SED_AB, "", "", ["N;s/[^a]*/[&]/M", "f"]),
    ("sd253-re-icase-class", "strict", "", "", "ABC", ["s/[a-b]*/x/I"]),
    ("sd254-re-star-literal-bre", "strict", "", "", "a*b", ["s/*b/X/"]),
    ("sd255-re-utf8-invalid-dot", "strict", "printf 'a\\377b\\n' > f", "", "", ["s/a.b/X/", "f"]),
    # --- parse errors (stdout+rc strict; stderr via stderr-check.sh) -------------------------
    ("sd300-err-unterminated-s", "strict", "", "", "a", ["s/a"]),
    ("sd301-err-unterminated-s2", "strict", "", "", "a", ["s/a/b"]),
    ("sd302-err-unknown-s-opt", "strict", "", "", "a", ["s/a/b/k"]),
    ("sd303-err-unmatched-brace", "strict", "", "", "a", ["{p"]),
    ("sd304-err-unexpected-brace", "strict", "", "", "a", ["p;}"]),
    ("sd305-err-extra-chars", "strict", "", "", "a", ["p x"]),
    ("sd306-err-missing-command", "strict", "", "", "a", ["1"]),
    ("sd307-err-invalid-ref", "strict", "", "", "a", ["s/a/\\1/"]),
    ("sd308-err-invalid-ref-ere", "strict", "", "", "a", ["-E", "s/(a)/\\2/"]),
    ("sd309-err-unknown-command", "strict", "", "", "a", ["k"]),
    ("sd310-err-multiple-bang", "strict", "", "", "a", ["1!!p"]),
    ("sd311-err-unexpected-comma", "strict", "", "", "a", ["1,p"]),
    ("sd312-err-line-zero", "strict", "", "", "a", ["0p"]),
    ("sd313-err-plus-first", "strict", "", "", "a", ["+1p"]),
    ("sd314-err-expected-backslash", "strict", "", "", "a", ["a"]),
    ("sd315-err-brace-addr", "strict", "", "", "a", ["{p};1}"]),
    ("sd316-err-colon-addr", "strict", "", "", "a", ["1:a"]),
    ("sd317-err-colon-no-label", "strict", "", "", "a", [": "]),
    ("sd318-err-comment-addr", "strict", "", "", "a", ["1# x"]),
    ("sd319-err-one-addr", "strict", "", "", "a", ["1,2q"]),
    ("sd320-err-unterminated-addr", "strict", "", "", "a", [" /a"]),
    ("sd321-err-unterminated-y", "strict", "", "", "a", ["y/a/"]),
    ("sd322-err-multiple-p", "strict", "", "", "a", ["s/a/b/pp"]),
    ("sd323-err-multiple-g", "strict", "", "", "a", ["s/a/b/gg"]),
    ("sd324-err-multiple-number", "strict", "", "", "a", ["s/a/b/2g3"]),
    ("sd325-err-zero-number", "strict", "", "", "a", ["s/a/b/0"]),
    ("sd326-err-missing-filename", "strict", "", "", "a", ["r"]),
    ("sd327-err-no-label", "strict", "", "", "a", ["b nowhere"]),
    ("sd328-err-no-previous-regex", "strict", "", "", "a", ["s//x/"]),
    ("sd329-err-modifier-empty-regex", "strict", "", "", "a", ["s//x/I"]),
    ("sd330-err-regex-paren", "strict", "", "", "a", ["s/\\(/x/;p"]),
    ("sd331-err-regex-bracket", "strict", "", "", "a", ["s/[a/x/"]),
    ("sd332-err-regex-badrpt-ere", "strict", "", "", "a", ["-E", "s/*a/x/"]),
    ("sd333-err-regex-interval", "strict", "", "", "a", ["s/a\\{x\\}/X/"]),
    ("sd334-err-regex-ere-brace", "strict", "", "", "a", ["-E", "s/a{1/X/"]),
    ("sd335-err-class-syntax", "strict", "", "", "a", ["s/[:alpha:]/X/"]),
    ("sd336-err-recursive-c", "strict", "", "", "a", ["s/\\c\\d/x/"]),
    ("sd337-err-f-missing", "strict", "", "", "a", ["-f", "nosuch.sed"]),
    ("sd338-err-f-line", "strict", "printf 'p\\n{\\np\\n' > s.sed", "", "a", ["-f", "s.sed"]),
    ("sd339-err-f-line-junk", "strict", "printf 'p\\n\\nq x\\n' > s.sed", "", "a", ["-f", "s.sed"]),
    ("sd340-err-second-expression", "strict", "", "", "a", ["-e", "p", "-e", "s/x"]),
    ("sd341-err-unknown-dot-cmd", "strict", "", "", "a", ["1,3 ,p"]),
    ("sd342-err-ere-close-paren", "strict", "", "", "a", ["-E", "s/)/x/"]),
    ("sd343-err-bre-star-star", "strict", "", "", "a", ["s/a**/x/"]),
    ("sd344-err-posix-incomplete", "strict", "", "", "a", ["--posix", "a\\"]),
    # --- input stream / files -------------------------------------------------------------------
    ("sd400-missing-final-newline", "strict", SED_NONL, "", "", ["s/b/B/", "f"]),
    ("sd401-missing-newline-p", "strict", SED_NONL, "", "", ["p", "f"]),
    ("sd402-missing-newline-concat", "strict", "printf 'a' > f1; printf 'b\\n' > f2", "", "", ["p", "f1", "f2"]),
    ("sd403-cant-read", "strict", SED_F5, "", "", ["-n", "1p", "nosuch", "f"]),
    ("sd404-cant-read-last", "strict", SED_F5, "", "", ["-n", "$p", "f", "nosuch"]),
    ("sd405-dir-operand", "strict", "mkdir d", "", "", ["p", "d"]),
    ("sd406-crlf-data", "strict", "printf 'a\\r\\nb\\r\\n' > f", "", "", ["-n", "l", "f"]),
    ("sd407-crlf-dollar", "strict", "printf 'ab\\r\\n' > f", "", "", ["s/b$/X/", "f"]),
    ("sd408-stdin-dash-mixed", "strict", "printf 'F\\n' > f", "", "S", ["p", "f", "-", "f"]),
    ("sd409-empty-input", "strict", ": > f", "", "", ["$=", "f"]),
    ("sd410-empty-pattern-lines", "strict", "printf '\\n\\n' > f", "", "", ["-n", "l;=", "f"]),
    ("sd411-q-exit-overridden-bad-input", "strict", SED_F5, "", "", ["1q3", "nosuch", "f"]),
    ("sd412-long-line", "strict", "s=ab; for i in 1 2 3 4 5 6 7 8 9 10 11 12; do s=$s$s; done; printf \x27%s\\n\x27 \"$s\" > f", "", "", ["-n", "s/\\(ab\\)*$/X/p", "f"]),
    ("sd413-nul-in-line", "strict", "printf 'a\\0b\\n' > f", "", "", ["s/\\x00/<0>/", "f"]),
    ("sd414-many-files-lineno", "strict", SED_TWO, "", "", ["-n", "$=;F", "f1", "f2", "f1"]),
    # --- deeper probes (fast-harness round 2) ---------------------------------------------
    ('sd500-bang-range-c', 'strict', SED_F5, '', '', ['-n', '2,3!c X', 'f']),
    ('sd501-z-aic-equals', 'strict', "printf 'a\\0b\\0' > f", '', '', ['-z', '1i I\n$a A\n=', 'f']),
    ('sd502-z-l-delim', 'strict', "printf 'a\\0b\\0' > f", '', '', ['-z', '-n', 'l', 'f']),
    ('sd503-a-then-Q-drops', 'strict', SED_F5, '', '', ['2{a A\nQ}', 'f']),
    ('sd504-r-dev-stdin', 'strict', SED_F5, '', 'IN', ['2r /dev/stdin', 'f']),
    ('sd505-R-dev-stdin', 'strict', SED_F5, '', 'S1', ['R /dev/stdin', 'f']),
    ('sd506-w-dev-stderr', 'strict', SED_F5, '', '', ['w /dev/stderr', 'f']),
    ('sd507-e-pattern-space', 'strict', '', '', 'echo hi', ['e']),
    ('sd508-s-F-per-file', 'strict', "printf 'a\\nb\\n' > f1; printf 'c\\n' > f2", '', '', ['-s', 'F', 'f1', 'f2']),
    ('sd509-t-flag-reset-by-n', 'strict', SED_F5, '', '', ['s/o/O/;n;t x;s/$/-/;b;:x;s/$/+/', 'f']),
    ('sd510-s-empty-nth', 'strict', '', '', 'abcbd', ['s/b*/x/3']),
    ('sd511-s-empty-nth-g', 'strict', '', '', 'abcbd', ['s/b*/x/2g']),
    ('sd512-u-each-word', 'strict', '', '', '1a b', ['s/[^ ]*/\\u&/g']),
    ('sd513-y-escapes', 'strict', '', '', 'abc', ['y/abc/\\n\\t\\\\/']),
    ('sd514-f-hash-n', 'strict', SED_F5 + "; printf '#n\\n3p\\n' > s.sed", '', '', ['-f', 's.sed', 'f']),
    ('sd515-s-last-per-file', 'strict', "printf 'a\\nb\\n' > f1; printf 'c\\n' > f2", '', '', ['-s', '-n', '$=', 'f1', 'f2']),
    ('sd516-posix-plus-literal', 'strict', '', '', 'aa+', ['--posix', 's/a\\+/X/']),
    ('sd517-posix-alt-literal', 'strict', '', '', 'a|b', ['--posix', 's/a\\|b/X/']),
    ('sd518-posix-w-literal', 'strict', '', '', 'aw b', ['--posix', 's/\\w/X/']),
    ('sd519-posixly-correct-paren', 'strict', '', 'POSIXLY_CORRECT=1', 'a)b', ['-E', 's/)/X/']),
    ('sd520-range-regex-equals', 'strict', SED_F5, '', '', ['-n', ' /one/,/t/{=}', 'f']),
    ('sd521-N-join-D', 'strict', SED_F5, '', '', ['$!N;s/\\n/ /;D', 'f']),
    ('sd522-D-no-newline', 'strict', SED_F5, '', '', ['D', 'f']),
    ('sd523-i-n-w-stdout', 'strict', SED_F5, '', '', ['-i', 'n;w /dev/stdout', 'f']),
    ('sd524-debug-y-utf8-c', 'strict', SED_F5, '', '', ['--debug', '-n', '-e', '2{y/éa/eb/;c\\', '-e', 'C', '-e', '}', 'f']),
    ('sd525-s-w-in-block', 'strict', SED_F5, '', '', ['-n', '2{s/w/W/w /dev/stdout\n}', 'f']),
    ('sd526-s-newline-P-D', 'strict', '', '', 'x', ['s/x/a\\\nb/;P;D']),
    ('sd527-G-G-l-chomp', 'strict', '', '', 'x', ['G;G;l']),
    ('sd528-s-nth-then-g', 'strict', '', '', 'hello', ['s/l/L/2;s/l/X/g']),
    ('sd529-debug-unmatched-group', 'strict', '', '', 'x', ['--debug', 's/\\(x\\)\\(y\\)*/\\2\\1/']),
    ('sd530-alt-unmatched-group', 'strict', '', '', 'abc', ['s/\\(a\\)\\|b/[\\1]/g']),
    ('sd531-a-classic-escaped-space', 'strict', '', '', 'x', ['a\\\n\\  sp']),
    ('sd532-i-classic-multi', 'strict', '', '', 'x', ['i\\\n  multi\\\n  line']),
    ('sd533-not-last-d-a', 'strict', '', '', 'x', ['$!d;a end']),
    ('sd534-c-backslash-empty', 'strict', '', '', 'x', ['c\\']),
    ('sd535-empty-regex-after-s', 'strict', '', '', 'x', ['s/x/&&/;s//y/']),
    ('sd536-empty-regex-negated', 'strict', SED_F5, '', '', ['-n', ' /t/{//!p}', 'f']),
    ('sd537-s-nth-dot', 'strict', '', '', 'a.b.c', ['s/\\./-/2']),
    ('sd538-s-newline-l', 'strict', '', '', 'abc', ['s/\\(b\\)/\\n\\1\\n/;l']),
    ('sd539-s-nth-beyond', 'strict', '', '', 'aaa', ['s/a/b/4']),
    ('sd540-hold-reverse-single', 'strict', '', '', 'x', ['1!G;h;$!d']),
    ('sd541-posix-block', 'strict', '', '', 'x', ['--posix', '1{p}']),
    ('sd542-p-p-q', 'strict', '', '', 'x', ['p;p;q;p']),
    ('sd543-s-swap-P-D', 'strict', '', '', 'a b', ['s/\\(a\\) \\(b\\)/\\2\\n\\1/;P;D']),
    ('sd544-y-chain', 'strict', '', '', 'x', ['y/x/y/;y,y,z,']),
    ('sd545-cX-escapes', 'strict', '', '', 'x', ['s/x/\\cz\\c[/;l']),
    ('sd546-empty-number-escapes', 'strict', '', '', 'x', ['s/x/\\o\\d\\x/']),
    ('sd547-d300-wraps', 'strict', '', '', 'x', ['s/x/\\d300/;l']),
    ('sd548-class-interval', 'strict', '', '', 'abc', ['s/[[:alpha:]]\\{2\\}/X/']),
    ('sd549-collating-dot', 'strict', '', '', 'abc', ['s/[[.a.]]/X/']),
    ('sd550-bracket-close', 'strict', '', '', 'a]b', ['s/[]]/X/']),
    ('sd551-bracket-caret', 'strict', '', '', 'a^b', ['s/[\\^]/X/g']),
    ('sd552-empty-group-ref', 'strict', '', '', 'ab', ['s/a\\(\\)b/X\\1Y/']),
    ('sd553-t-branch-skip', 'strict', '', '', 'x', ['s/x/a/;tl;s/a/b/;:l;s/a/c/']),
    ('sd554-e-a-continuation-2', 'strict', '', '', 'x', ['-e', 'a\\', '-e', 'l1\\', '-e', 'l2']),
    ('sd555-e-a-oneliner-then-p', 'strict', '', '', 'x', ['-e', 'a hello', '-e', 'p']),
    ('sd556-posix-a-continuation', 'strict', '', '', 'x', ['--posix', '-e', 'a\\', '-e', 'foo']),
    ('sd557-comment-after-s', 'strict', '', '', 'x', ['s/x/y/;#comment\np']),
    ('sd558-blank-semicolon', 'strict', '', '', 'x', ['s/x/y/ ; p']),
    ('sd559-y-then-p', 'strict', '', '', 'x', ['y/x/y/;p']),
    ('sd560-block-semicolons', 'strict', '', '', 'x', ['{;p;}']),
    ('sd561-blocks-sequence', 'strict', '', '', 'x', ['{p};{p}']),
    ('sd562-extra-brace', 'strict', '', '', 'x', ['{p}}']),
    ('sd563-b-then-brace', 'strict', '', '', 'x', ['b;}']),
    ('sd564-s-backslash-repl', 'strict', '', '', 'xyz', ['s/y/\\\\/']),
    ('sd565-s-escaped-slash-repl', 'strict', '', '', 'xyz', ['s/y/a\\/b/']),
    ('sd566-s-escaped-comma-delim', 'strict', '', '', 'xyz', ['s,y,a\\,b,']),
    ('sd567-s-amp-delim', 'strict', '', '', 'x&z', ['s&\\&&+&']),
    ('sd568-s-backslash-zero', 'strict', '', '', 'x', ['s/x/[\\0]/']),
    ('sd569-ere-ten-groups', 'strict', '', '', 'abcdefghij', ['-E', 's/(a)(b)(c)(d)(e)(f)(g)(h)(i)(j)/\\9\\10/']),
    ('sd570-s-w-missing-filename', 'strict', '', '', 'x', ['s/x/y/w']),
    ('sd571-step-bang', 'strict', '', '', 'x', ['1~2!p']),
    ('sd572-step-zero-first-last', 'strict', 'seq 12 > f', '', '', ['-n', '0~4p;$p', 'f']),
    ('sd573-regex-tilde-range', 'strict', 'seq 12 > f', '', '', ['-n', ' /1/,~5p', 'f']),
    ('sd574-reversed-and-plus', 'strict', 'seq 12 > f', '', '', ['-n', '5,3p;8,+1p', 'f']),
    ('sd575-nested-ranges', 'strict', 'seq 12 > f', '', '', ['2,4{4,6p}', 'f']),
    ('sd576-nested-range-equals', 'strict', 'seq 5 > f', '', '', ['-n', '2,4{=;4,5p}', 'f']),
    ('sd577-zero-regex-delete', 'strict', 'seq 5 > f', '', '', ['0,/1/d', 'f']),
    ('sd578-one-regex-delete', 'strict', 'seq 5 > f', '', '', ['1,/1/d', 'f']),
    ('sd579-zero-num-error', 'strict', 'seq 5 > f', '', '', ['0,5d', 'f']),
    ('sd580-zero-step-error', 'strict', 'seq 5 > f', '', '', ['0~0p', 'f']),
    ('sd581-dollar-bang-nested', 'strict', 'seq 5 > f', '', '', ['-n', '$!{$!p}', 'f']),
    ('sd582-n-n-p', 'strict', 'seq 5 > f', '', '', ['-n', '2{n;n;p}', 'f']),
    ('sd583-N-N-N-N-N-at-eof', 'strict', 'seq 5 > f', '', '', ['N;N;N;N;N;s/\\n/,/g', 'f']),
    ('sd584-debug-N-P-D', 'strict', 'seq 3 > f', '', '', ['--debug', 'N;P;D', 'f']),
    ('sd585-debug-hold-ops', 'strict', 'seq 3 > f', '', '', ['--debug', '-s', 'x;G;H;g;z', 'f']),
    ('sd586-debug-mixed', 'strict', 'seq 3 > f', '', '', ['--debug', '-n', '1~2{l 2;=};$!{n};2q;3Q 2;R f', 'f']),
    ('sd587-debug-s-flags', 'strict', 'seq 3 > f', '', '', ['--debug', '-n', 's/1/x/2gpw /dev/stdout\ns/2/\\U&\\l\\E\\u&/i', 'f']),
    ('sd588-debug-escapes', 'strict', '', '', 'x', ['--debug', 's/x/[\\t\\n\\\\]/;a\\\n\\tq']),
    ('sd589-debug-addr-flags', 'strict', '', '', 'x', ['--debug', ' /x/I,/y/M!{$b};\\,a,d;:a']),
    # --- #1496/#1495 capture family (main WIP 4961285a differential matrix;
    # wc-sed2 winux-regex must match GNU opening-order numbering + glibc
    # empty-iteration accounting byte-for-byte) ---
    ('sd590-cap-nest-star-bre', 'strict', '', '', 'xxxx', ['s/^\\(\\(x\\)*\\)*$/[\\1|[\\2]]/']),
    ('sd591-cap-nest-star-ere', 'strict', '', '', 'xxxx', ['-E', 's/^((x)*)*$/[\\1|\\2]/']),
    ('sd592-cap-triple-nest', 'strict', '', '', 'xxxx', ['s/^\\(\\(\\(x\\)*\\)*\\)*$/[\\1|[\\2]|[\\3]]/']),
    ('sd593-cap-repeat-last-iter', 'strict', '', '', 'abab', ['s/^\\(a\\(b\\)*\\)*$/[\\1|[\\2]]/']),
    ('sd594-interval-min-empty', 'strict', '', '', 'abcabc', ['s/^\\(.*\\)\\{2,\\}$/[\\1]/']),
    ('sd595-interval-empty-line', 'strict', "printf '\\n' > f", '', '', ['-n', 's/^\\(.*\\)\\{2,\\}$/[\\1]/p', 'f']),
    ('sd596-interval-exact-empty', 'strict', '', '', 'aaa', ['s/^\\(a*\\)\\{2\\}$/[\\1]/']),
    ('sd597-interval-bounded-restore', 'strict', '', '', 'aaa', ['s/^\\(a*\\)\\{2,3\\}$/[\\1]/']),
    ('sd598-posix-alternation-pick', 'strict', '', '', 'abcd', ['-E', 's/(a|ab)(c|bcd)(d*)/[\\1][\\2][\\3]/']),
    # --- probed edge divergences / rc paths ---
    # KNOWN DIVERGENCE while unfixed: GNU panics "couldn't readlink nosuch"
    # (rc 4) under --follow-symlinks; rust2 currently falls through to
    # "can't read" (rc 2). This row is the ledger pin for that gap.
    ('sd599-follow-symlinks-missing', 'strict', '', '', 'x', ['--follow-symlinks', '-e', 'p', 'nosuch']),
    ('sd600-q-n-exit-stdin', 'strict', "printf 'one\\ntwo\\nthree\\nfour\\nfive\\n' > f", '', '', ['-n', '2q3', 'f']),
    ('sd601-v-too-new', 'strict', '', '', 'x', ['v9.0']),
    # #1907/#1909/#1910 multibyte regex cluster
    ('sd602-mb-neg-class', 'strict', '', '', '开：x', ['s/[^：]*/X/']),
    ('sd603-mb-neg-class-g', 'strict', '', '', '开：x', ['s/[^：]*/X/g']),
    ('sd604-mb-neg-class-nth', 'strict', '', '', '开：x', ['s/[^：]*/X/2']),
    ('sd605-mb-neg-class-double', 'strict', '', '', '：：', ['s/[^：]*/X/g']),
    ('sd606-mb-pos-class-g', 'strict', '', '', '开：x', ['s/[：]*/X/g']),
    ('sd607-ic-nonascii-I', 'strict', '', '', 'aÉb', ['s/é/X/I']),
    ('sd608-ic-backref-longs', 'strict', '', '', 'sſ', ['s/\\(s\\)\\1/X/I']),
    ('sd609-mb-quant-plus', 'strict', '', '', 'ééx', ['-E', 's/é+/X/']),
    # #2141 s///g empty-match advance on decoder units. These rows pin the
    # GNU-parity half of the AC (the character-form outputs for cases where
    # GNU sed 4.9 itself tears the bytes live as unit pins in
    # winux-cmds::sed::tests::multibyte_empty_match_advance_2141 — a strict
    # row cannot gate a GNU-invalid expectation).
    ('sd610-mb-empty-repl', 'strict', '', '', 'é', ['s/x*//g']),
    ('sd611-mb-cjk-star-follow', 'strict', '', '', '中x', ['s/中*/-/g']),
    ('sd612-mb-anchor-end', 'strict', '', '', 'é', ['s/x*$/-/g']),
    ('sd613-mb-anchor-start', 'strict', '', '', 'é', ['s/^x*/-/g']),
    ('sd614-invalid-surrogate-g', 'strict', '', '', '@ESC@\\xed\\xa0\\x80\\n', ['s/x*/-/g']),
    ('sd615-invalid-surrogate-x', 'strict', '', '', '@ESC@\\xed\\xa0\\x80x\\n', ['s/x*/-/g']),
    ('sd616-invalid-overlong-g', 'strict', '', '', '@ESC@\\xc0\\x80\\n', ['s/x*/-/g']),
    ('sd617-invalid-oor-f4-g', 'strict', '', '', '@ESC@\\xf4\\x90\\x80\\x80\\n', ['s/x*/-/g']),
]


def _sed_printf_file(name, text):
    """Setup snippet writing `text` byte-exact (TSV rows cannot carry a raw
    newline, so multi-line scripts travel through printf escapes)."""
    esc = (text.replace("\\", "\\\\").replace("%", "%%")
           .replace("'", "'\\''").replace("\n", "\\n"))
    return "printf '%s' > %s" % (esc, name)


def _sed_multiline(rows):
    """Rewrite every multi-line script argument into a `-f sN.sed` script
    file written by the setup (a script operand or the value of `-e`)."""
    out = []
    for cid, mode, setup, env, stdin, args in rows:
        new_args, snippets, n, i = [], [], 0, 0
        while i < len(args):
            a = args[i]
            if a == "-e" and i + 1 < len(args) and "\n" in args[i + 1]:
                a, i = args[i + 1], i + 1
            if "\n" in a:
                n += 1
                fname = "s%d.sed" % n
                snippets.append(_sed_printf_file(fname, a))
                new_args += ["-f", fname]
            else:
                new_args.append(a)
            i += 1
        if snippets:
            setup = "; ".join(([setup] if setup else []) + snippets)
        out.append((cid, mode, setup, env, stdin, new_args))
    return out


sed_rows = _sed_multiline(sed_rows)


# #1488: xargs — GNU findutils 4.9.0 oracle. Multi-line inputs come from
# setup-created files read with -a (the stdin column carries one line, no
# newline). Child commands follow the nohup/timeout convention: the default
# command (GNU /bin/echo; rust2 runs the library echo in-process), `echo` /
# `printf` (WinuxCmd images on the Windows PATH) and `sh -c` (niubash sh on
# Windows, dash on WSL) for exit statuses. -p rows only use paths that never
# prompt: the gate gives GNU a controlling tty, a prompt would hang.
XA_IN = lambda body: f"printf '{body}' > in"
xargs_rows = [
    # ---- default-mode parsing (strict: stdout bytes + rc) ----
    ("xa01-basic", "strict", "", "", "a b c", []),
    ("xa02-empty-runs-once", "strict", "", "", "", []),
    ("xa03-r-empty", "strict", "", "", "", ["-r"]),
    ("xa04-multiline", "strict", XA_IN("a b c\\nd e\\n"), "", "", ["-a", "in"]),
    ("xa05-single-quotes", "strict", "", "", "a 'b c' d", ["-n1"]),
    ("xa06-double-quotes", "strict", "", "", 'a "b c" d', ["-n1"]),
    ("xa07-unmatched-single", "strict", "", "", "a 'b c", []),
    ("xa08-unmatched-double", "strict", "", "", 'a "b c', []),
    ("xa09-quote-across-newline", "strict", XA_IN("a \\047b\\nc\\047\\n"), "", "", ["-a", "in"]),
    ("xa10-backslash-escapes", "strict", "", "", "a\\ b c\\\\d", ["-n1"]),
    ("xa11-backslash-newline", "strict", XA_IN("a\\\\\\nb\\n"), "", "", ["-a", "in", "-n1"]),
    ("xa12-trailing-backslash", "strict", "", "", "a\\", []),
    ("xa13-empty-quotes", "strict", "", "", "'' \"\" x", []),
    ("xa14-empty-quote-at-eof", "strict", "", "", "''", ["-n1"]),
    ("xa15-lone-quote-at-eof", "strict", "", "", "a '", []),
    ("xa16-nul-warning", "strict", XA_IN("ab\\0cd e\\n"), "", "", ["-a", "in"]),
    ("xa17-cr-literal", "strict", XA_IN("a\\r\\nb\\r\\n"), "", "", ["-a", "in", "-n1"]),
    ("xa18-leading-ff-vt-cr", "strict", XA_IN("\\f\\v\\ra\\n"), "", "", ["-a", "in"]),
    ("xa19-n2", "strict", "", "", "a b c d e", ["-n2"]),
    ("xa20-n2-exact", "strict", "", "", "a b c d", ["-n2"]),
    ("xa21-L1", "strict", XA_IN("a b\\nc\\nd e f\\n"), "", "", ["-a", "in", "-L1"]),
    ("xa22-L2", "strict", XA_IN("a b\\nc\\nd e f\\n"), "", "", ["-a", "in", "-L2"]),
    ("xa23-L1-trailing-blank", "strict", XA_IN("a b \\nc\\nd\\n"), "", "", ["-a", "in", "-L1"]),
    ("xa24-L1-blank-lines", "strict", XA_IN("a\\n\\nb\\n"), "", "", ["-a", "in", "-L1"]),
    ("xa25-L1-trailing-tab", "strict", XA_IN("a\\t\\nb\\nc\\n"), "", "", ["-a", "in", "-L1"]),
    ("xa26-l-bare", "strict", XA_IN("a\\nb\\n"), "", "", ["-a", "in", "-l"]),
    ("xa27-l2-attached", "strict", XA_IN("a\\nb\\nc\\n"), "", "", ["-a", "in", "-l2"]),
    ("xa28-max-lines-bare", "strict", XA_IN("a\\nb\\n"), "", "", ["-a", "in", "--max-lines"]),
    ("xa29-max-lines-eq", "strict", XA_IN("a\\nb\\nc\\n"), "", "", ["-a", "in", "--max-lines=2"]),
    # ---- logical EOF ----
    ("xa30-E-line", "strict", XA_IN("a b\\nEND\\nc\\n"), "", "", ["-a", "in", "-E", "END"]),
    ("xa31-E-mid-line", "strict", XA_IN("a END b\\nc\\n"), "", "", ["-a", "in", "-E", "END"]),
    ("xa32-E-first", "strict", XA_IN("END\\nb\\n"), "", "", ["-a", "in", "-E", "END"]),
    ("xa33-e-attached", "strict", XA_IN("a b\\nEND\\nc\\n"), "", "", ["-a", "in", "-eEND"]),
    ("xa34-e-bare-disables", "strict", XA_IN("a b\\nEND\\nc\\n"), "", "", ["-a", "in", "-e"]),
    ("xa35-eof-long", "strict", XA_IN("a b\\nEND\\nc\\n"), "", "", ["-a", "in", "--eof=END"]),
    ("xa36-E-quoted", "strict", "", "", "a 'END' b", ["-E", "END"]),
    ("xa37-E-last-item-no-eol", "strict", "", "", "a END", ["-E", "END"]),
    # ---- -0 / -d ----
    ("xa38-null", "strict", XA_IN("a b\\0c\\0\\0d"), "", "", ["-0", "-a", "in"]),
    ("xa39-null-trailing", "strict", XA_IN("a\\0b\\0"), "", "", ["-0", "-a", "in"]),
    ("xa40-null-E-warns", "strict", XA_IN("a\\0b\\0END\\0"), "", "", ["-0", "-E", "END", "-a", "in"]),
    ("xa41-d-comma", "strict", "", "", "a,b,,c", ["-d,"]),
    ("xa42-d-newline-escape", "strict", XA_IN("a b\\nc\\n"), "", "", ["-a", "in", "-d", "\\n"]),
    ("xa43-d-tab-escape", "strict", XA_IN("a\\tb"), "", "", ["-a", "in", "-d", "\\t"]),
    ("xa44-d-hex", "strict", "", "", "aAbAc", ["-d", "\\x41"]),
    ("xa45-d-octal", "strict", XA_IN("a\\nb"), "", "", ["-a", "in", "-d", "\\012"]),
    ("xa46-d-hex-empty-is-nul", "strict", XA_IN("a\\0b"), "", "", ["-a", "in", "-d", "\\x"]),
    ("xa47-d-two-chars", "strict", "", "", "a", ["-d", "ab"]),
    ("xa48-d-bad-escape", "strict", "", "", "a", ["-d", "\\q"]),
    ("xa49-d-hex-trailing", "strict", "", "", "a", ["-d", "\\xZZ"]),
    ("xa50-d-octal-range", "strict", "", "", "a", ["-d", "\\777"]),
    ("xa51-d-empty", "strict", "", "", "a", ["-d", "@EMPTY@"]),
    ("xa52-d-last-wins", "strict", "", "", "a,b:c", ["-d,", "-d:"]),
    ("xa53-null-after-d-wins", "strict", XA_IN("a,b\\0c"), "", "", ["-a", "in", "-d,", "-0"]),
    ("xa54-L1-d", "strict", "", "", "a,b,c", ["-L1", "-d,"]),
    # ---- -I / -i / --replace ----
    ("xa55-I-lines", "strict", XA_IN("a\\n  b c \\nd\\n"), "", "", ["-a", "in", "-I{}", "echo", "[{}]"]),
    ("xa56-I-multi", "strict", "", "", "x", ["-I", "XX", "echo", "XX-XX", "XX"]),
    ("xa57-i-default", "strict", XA_IN("a\\nb\\n"), "", "", ["-a", "in", "-i", "echo", "[{}]"]),
    ("xa58-i-attached", "strict", XA_IN("a\\nb\\n"), "", "", ["-a", "in", "-i%", "echo", "[%]"]),
    ("xa59-replace-eq", "strict", "", "", "a", ["--replace=Q", "echo", "[Q]"]),
    ("xa60-I-no-items", "strict", "", "", "", ["-I{}", "echo", "[{}]"]),
    ("xa61-I-blank-lines", "strict", XA_IN("\\n\\n  \\n"), "", "", ["-a", "in", "-I{}", "echo", "[{}]"]),
    ("xa62-I-null", "strict", XA_IN("a b\\0c\\0"), "", "", ["-a", "in", "-0", "-I{}", "echo", "[{}]"]),
    ("xa63-I-d-keeps-blanks", "strict", "", "", "  a,b", ["-d,", "-I{}", "echo", "[{}]"]),
    ("xa64-I-no-command", "strict", XA_IN("a\\nb\\n"), "", "", ["-a", "in", "-I{}"]),
    ("xa65-I-empty-pattern", "strict", "", "", "a b", ["-I", "@EMPTY@", "echo", "x"]),
    ("xa66-I-command-not-substituted", "strict", "", "", "echo", ["-I{}", "{}", "x"]),
    # ---- size limits ----
    ("xa67-s10-split", "strict", "", "", "aa bb cc dd ee", ["-s10"]),
    ("xa68-s11-exact", "strict", "", "", "aa bb", ["-s", "11"]),
    ("xa69-s-x-n-too-long", "strict", "", "", "aa bb cc dd ee", ["-s10", "-x", "-n2"]),
    ("xa70-s5-line-too-long", "strict", "", "", "a", ["-s5"]),
    ("xa71-s1-cannot-fit", "strict", "", "", "a", ["-s1"]),
    ("xa72-s-initial-args", "strict", "", "", "a", ["-s", "6", "printf", "x"]),
    ("xa73-s0-clamps-then-fails", "strict", "", "", "a", ["-s0"]),
    # GNU clamps to its ARG_MAX-derived maximum, the Windows side to 30719:
    # only the warning text differs (stderr), stdout/rc are gated
    ("xa74-s-huge-clamps", "strict", "", "", "a", ["-s", "99999999999"]),
    ("xa75-L-implies-x", "strict", "", "", "aaa bbb ccc", ["-L1", "-s", "10"]),
    ("xa76-I-command-too-long", "strict", "", "", "aaaaaaaaa", ["-s", "10", "-I{}", "echo", "{}"]),
    ("xa77-I-arg-list-too-long", "strict", "", "", "aaaaaaaa", ["-s", "10", "-I{}", "echo", "{}"]),
    ("xa78-pending-then-line-too-long", "strict", "", "", "a bbbbbbbbbbbbbbbbbbb c", ["-s", "12"]),
    ("xa79-s-batches-seq", "strict", "seq 1 300 > in", "", "", ["-a", "in", "-s", "100"]),
    ("xa80-n-batches-seq", "strict", "seq 1 20000 > in", "", "", ["-a", "in", "-n", "1000"]),
    # ---- option grammar ----
    ("xa81-n0", "strict", "", "", "a", ["-n0"]),
    ("xa82-n-invalid", "strict", "", "", "a", ["-n", "x"]),
    ("xa83-n-trailing-space", "strict", "", "", "a b", ["-n", "1 "]),
    ("xa84-n-plus-sign", "strict", "", "", "a b", ["-n", "+1"]),
    ("xa85-n-saturates", "strict", "", "", "a b", ["-n", "99999999999999999999"]),
    ("xa86-L0", "strict", "", "", "a", ["-L0"]),
    ("xa87-P-negative", "strict", "", "", "a", ["-P", "-1"]),
    ("xa88-P-too-big", "strict", "", "", "a", ["-P", "99999999999"]),
    ("xa89-short-h-invalid", "strict", "", "", "", ["-h"]),
    ("xa90-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("xa91-n-missing-arg", "strict", "", "", "", ["-n"]),
    ("xa92-ambiguous-max", "strict", "", "", "", ["--max"]),
    ("xa93-abbrev-max-args", "strict", "", "", "a b", ["--max-a=1"]),
    ("xa94-null-with-arg", "strict", "", "", "", ["--null=x"]),
    ("xa95-slot-var-equals", "strict", "", "", "a", ["--process-slot-var=A=B"]),
    ("xa96-help", "strict", "", "", "", ["--help"]),
    ("xa97-version", "strict", "", "", "", ["--version"]),
    ("xa98-help-then-bogus", "strict", "", "", "", ["--help", "--bogus"]),
    ("xa99-dashdash", "strict", "", "", "a", ["--", "echo", "x"]),
    ("xa100-options-stop-at-command", "strict", "", "", "a", ["echo", "-n"]),
    # ---- -n / -L / -I exclusion warnings (stderr), last one wins ----
    ("xa101-n-then-L", "strict", XA_IN("a b\\nc\\n"), "", "", ["-a", "in", "-n1", "-L1"]),
    ("xa102-L-then-n", "strict", XA_IN("a b\\nc\\n"), "", "", ["-a", "in", "-L1", "-n1"]),
    ("xa103-I-then-n1-kept", "strict", XA_IN("a b\\nc\\n"), "", "", ["-a", "in", "-I{}", "-n1", "echo", "{}"]),
    ("xa104-I-then-n2-drops-I", "strict", XA_IN("a b\\nc\\n"), "", "", ["-a", "in", "-I{}", "-n2", "echo", "{}"]),
    ("xa105-n2-then-I", "strict", XA_IN("a b\\nc\\n"), "", "", ["-a", "in", "-n2", "-I{}", "echo", "{}"]),
    # ---- execution and exit statuses ----
    ("xa106-child-fails-123", "strict", "", "", "a b", ["-n1", "sh", "-c", "exit 3"]),
    ("xa107-child-255-aborts", "strict", "", "", "a b c", ["-n1", "sh", "-c", "echo $0; exit 255"]),
    ("xa108-not-found-127", "strict", "", "", "a b", ["-n1", "nosuchcmd123"]),
    ("xa109-not-found-r-empty", "strict", "", "", "", ["-r", "nosuchcmd123"]),
    ("xa110-directory-126", "strict", "mkdir adir", "", "a", ["./adir"]),
    ("xa111-empty-command-127", "strict", "", "", "a", ["@EMPTY@"]),
    ("xa112-fail-then-continue", "strict", "", "", "a b", ["-n1", "sh", "-c", "test $0 = a && exit 3; echo $0"]),
    ("xa113-child-127-is-123", "strict", "", "", "a", ["sh", "-c", "exit 127"]),
    ("xa114-child-125-is-123", "strict", "", "", "a", ["sh", "-c", "exit 125"]),
    ("xa115-P3", "exit", "", "", "a b c d e f", ["-n2", "-P3", "sh", "-c", "exit 0"]),
    ("xa116-P2-one-fails", "exit", "", "", "a b c d", ["-n1", "-P2", "sh", "-c", "test $0 = b && exit 3; exit 0"]),
    ("xa117-P0-unlimited", "exit", "", "", "a b c d", ["-n1", "-P0", "sh", "-c", "exit 0"]),
    ("xa118-slot-var-P1", "strict", "", "", "a b", ["--process-slot-var=SLOT", "-n1", "sh", "-c", "echo $SLOT $0"]),
    ("xa119-child-stdin-is-null", "strict", "", "", "x y", ["sh", "-c", "cat; echo got \"$@\"", "sh"]),
    ("xa120-arg-file-frees-stdin", "strict", XA_IN("f1 f2\\nf3\\n"), "", "from-stdin", ["-a", "in", "sh", "-c", "cat; echo \"$@\"", "sh"]),
    ("xa121-arg-file-missing", "strict", "", "", "", ["-a", "nosuch.txt"]),
    ("xa122-arg-file-last-wins", "strict", XA_IN("f1 f2\\n"), "", "", ["-a", "nosuch.txt", "-a", "in"]),
    ("xa123-arg-file-dash", "strict", "", "", "q r", ["-a", "-"]),
    ("xa124-arg-file-directory", "strict", "mkdir d1", "", "", ["-a", "d1"]),
    ("xa125-t-verbose", "strict", "", "", "a b", ["-t", "echo", "x"]),
    ("xa126-t-n1", "strict", "", "", "a b", ["-t", "-n1"]),
    ("xa127-p-r-no-prompt", "strict", "", "", "", ["-p", "-r"]),
    ("xa128-o-r-no-child", "strict", "", "", "", ["-o", "-r"]),
    ("xa129-show-limits-r", "strict", "", "", "", ["--show-limits", "-r"]),
    ("xa130-show-limits-runs", "strict", "", "", "a", ["--show-limits"]),
    ("xa131-x-alone", "strict", "", "", "a b", ["-x"]),
    ("xa132-E-empty-string", "strict", XA_IN("a\\n\\nb\\n"), "", "", ["-a", "in", "-E", "@EMPTY@"]),
    ("xa133-printf-child", "strict", "", "", "a b", ["printf", "%s|"]),
    ("xa134-I-seq", "strict", "seq 1 30 > in", "", "", ["-a", "in", "-I{}", "printf", "<%s>", "{}"]),
    ("xa135-n1-explicit-echo", "strict", "", "", "a b c", ["-n1", "echo"]),
    ("xa136-I-explicit-sh", "strict", XA_IN("one\\ntwo\\n"), "", "", ["-a", "in", "-I{}", "sh", "-c", "echo [$0]", "{}"]),
    # note, not win: a signal death has no Windows analog, and the MSYS
    # `kill -9 $$` probe is not reproducible either. The argv crosses the
    # PowerShell Start-Process ArgumentList channel, so `$$` expands in more
    # than one layer and the death shape depends on the host (measured:
    # C++/Rust both 123 locally, CI C++ 125 vs Rust 123). Windows reports a
    # plain exit code (TerminateProcess), never a POSIX wait status, so
    # `128+N` and `exit N` are indistinguishable - no rc parity is
    # meaningful here. Kept as record-only accounting for the deviation
    # (never gates, see run-gate.sh `note)` branch).
    ("xa137-signal-death", "note", "", "", "a", ["sh", "-c", "kill -9 $$"]),
    # ---- Windows launch chain (shared childproc resolver) ----
    # a #! script child runs through its interpreter on both platforms
    ("xa138-shebang-child", "strict", "printf '#!/bin/sh\\necho \"[$*]\"\\n' > hi.sh; chmod +x hi.sh", "", "a b", ["./hi.sh", "x"]),
    # a file no launch format accepts: GNU's glibc execvp retries it via
    # /bin/sh, the Windows chain reports 126 "Exec format error" (childproc.rs
    # documented boundary) -> rc parity with the C++ applet
    ("xa139-nonpe-badformat", "win", "printf 'not a script\\n' > plain.txt; chmod +x plain.txt", "", "a", ["./plain.txt"]),
    # batching boundary: GNU fills 128 KiB per command, the Windows budget
    # 30719 bytes / 32767 UTF-16 units, so the batch COUNT is platform-bound
    # (stdout recorded) while every item still runs exactly once (rc gated)
    ("xa140-large-input-batches", "exit", "seq 1 40000 > in", "", "", ["-a", "in", "echo"]),
    ("xa141-large-input-default", "exit", "seq 1 40000 > in", "", "", ["-a", "in"]),
]


# ---------------------------------------------------------------------------
# cp (WP-J, #1488 rust2 library lane; coreutils 9.4 oracle)
#
# Every expected value was probed first (rust2/target/probe/p-cp1..4.sh in the
# lane report). Junction rows materialize the POSIX symlink on the GNU side
# (`ln -s`) and its unprivileged Windows analog on the exe sides
# (`cmd /c mklink /J`), so the #1647 link paths gate without Developer Mode.
# cp88-cp90 are `note` SKIP rows: file-symlink creation needs Developer Mode
# (the same bound NOTE-QC records for ln22-ln25).
# ---------------------------------------------------------------------------
CP_ROWS = [
    ('cp01-basic', 'strict', "printf 'A\\n' > a", '', '', ['a', 'b']),
    ('cp02-overwrite', 'strict', 'printf A > a; printf B > b', '', '', ['a', 'b']),
    ('cp03-into-dir', 'strict', 'printf A > a; mkdir d', '', '', ['a', 'd']),
    ('cp04-multi-into-dir', 'strict', 'printf A > a; printf B > b; mkdir d', '', '', ['a', 'b', 'd']),
    ('cp05-multi-verbose', 'strict', 'printf A > a; printf B > b; mkdir d', '', '', ['-v', 'a', 'b', 'd']),
    ('cp06-missing-src', 'strict', '', '', '', ['nosuch', 'out']),
    ('cp07-missing-dest', 'strict', 'printf A > a', '', '', ['a']),
    ('cp08-target-missing', 'strict', 'printf A > a; printf B > b', '', '', ['a', 'b', 'nodir']),
    ('cp09-three-nondir', 'strict', 'printf A > a; printf B > b; printf C > c', '', '', ['a', 'b', 'c']),
    ('cp10-t-ok', 'strict', 'printf A > a; printf B > b; mkdir d', '', '', ['-t', 'd', 'a', 'b']),
    ('cp11-t-missing', 'strict', 'printf A > a', '', '', ['-t', 'nodir', 'a']),
    ('cp12-t-nondir', 'strict', 'printf A > a; printf B > b', '', '', ['-t', 'b', 'a']),
    ('cp13-t-and-T', 'strict', 'printf A > a; mkdir d', '', '', ['-t', 'd', '-T', 'a']),
    ('cp14-T-create', 'strict', 'printf A > a', '', '', ['-T', 'a', 'b']),
    ('cp15-T-dir', 'strict', 'printf A > a; mkdir d', '', '', ['-T', 'a', 'd']),
    ('cp16-no-r-dir', 'strict', 'mkdir d', '', '', ['d', 'e']),
    ('cp17-r-create', 'strict', 'mkdir s; printf A > s/f', '', '', ['-r', 's', 't']),
    ('cp18-r-existing', 'strict', 'mkdir s d; printf A > s/f', '', '', ['-r', 's', 'd']),
    ('cp19-r-self', 'strict', 'mkdir s; printf A > s/f', '', '', ['-r', 's', 's']),
    ('cp20-r-subdir-self', 'strict', 'mkdir -p s/sub', '', '', ['-r', 's', 's/sub']),
    ('cp21-same-file', 'strict', 'printf A > a', '', '', ['a', 'a']),
    ('cp22-verbose', 'strict', 'printf A > a', '', '', ['-v', 'a', 'b']),
    ('cp23-verbose-into-dir', 'strict', 'printf A > a; mkdir d', '', '', ['-v', 'a', 'd']),
    ('cp24-verbose-recursive', 'strict', 'mkdir s; printf A > s/f', '', '', ['-rv', 's', 't']),
    ('cp25-vt', 'strict', 'printf A > a; mkdir d', '', '', ['-vt', 'd', 'a']),
    ('cp26-i-no', 'strict', 'printf A > a; printf B > b', '', 'n', ['-i', 'a', 'b']),
    ('cp27-i-eof', 'strict', 'printf A > a; printf B > b', '', '', ['-i', 'a', 'b']),
    ('cp28-i-yes', 'strict', 'printf A > a; printf B > b', '', 'y', ['-i', 'a', 'b']),
    ('cp29-i-fresh', 'strict', 'printf A > a', '', '', ['-i', 'a', 'b']),
    ('cp30-i-then-f', 'strict', 'printf A > a; printf B > b', '', 'n', ['-i', '-f', 'a', 'b']),
    ('cp31-f-then-i', 'strict', 'printf A > a; printf B > b', '', 'n', ['-f', '-i', 'a', 'b']),
    ('cp32-i-then-n', 'note', 'printf A > a; printf B > b', '', 'y', ['-v', '-i', '-n', 'a', 'b']),
    ('cp33-n-then-i', 'strict', 'printf A > a; printf B > b', '', 'y', ['-v', '-n', '-i', 'a', 'b']),
    ('cp34-n-skip-v', 'note', 'printf A > a; printf B > b', '', '', ['-nv', 'a', 'b']),
    ('cp35-n-new', 'strict', 'printf A > a', '', '', ['-n', 'a', 'c']),
    ('cp36-u-skip', 'strict', 'printf A > a; printf B > b; touch -t 202001010000 a; touch -t 202101010000 b', '', '', ['-uv', 'a', 'b']),
    ('cp37-u-copy', 'strict', 'printf A > a; printf B > b; touch -t 202201010000 a; touch -t 202101010000 b', '', '', ['-uv', 'a', 'b']),
    ('cp38-update-none', 'strict', 'printf A > a; printf B > b', '', '', ['--update=none', 'a', 'b']),
    ('cp39-update-all-after-n', 'note', 'printf A > a; printf B > b', '', '', ['-nv', '--update=all', 'a', 'b']),
    ('cp40-update-bad', 'strict', 'printf A > a', '', '', ['--update=bogus', 'a', 'b']),
    ('cp41-backup', 'strict', 'printf A > a; printf B > b', '', '', ['-b', 'a', 'b']),
    ('cp42-backup-v', 'strict', 'printf A > a; printf B > b', '', '', ['-vb', 'a', 'b']),
    ('cp43-backup-suffix', 'strict', 'printf A > a; printf B > b', '', '', ['-b', '-S', '.bak', 'a', 'b']),
    ('cp44-backup-numbered', 'strict', 'printf A > a; printf B > b', '', '', ['--backup=numbered', 'a', 'b']),
    ('cp45-backup-invalid', 'strict', 'printf A > a', '', '', ['--backup=bogus', 'a', 'b']),
    ('cp46-backup-empty', 'strict', 'printf A > a', '', '', ['--backup=', 'a', 'b']),
    ('cp47-suffix-alone', 'strict', 'printf A > a; printf B > b', '', '', ['-S', '.bak', 'a', 'b']),
    ('cp48-b-with-arg', 'strict', 'printf A > a; printf B > b', '', '', ['-b', 'numbered', 'a', 'b']),
    ('cp49-hard-link', 'strict', 'printf A > a', '', '', ['-l', 'a', 'b']),
    ('cp50-hard-link-exists', 'strict', 'printf A > a; printf B > b', '', '', ['-l', 'a', 'b']),
    ('cp51-s-l-conflict', 'strict', 'printf A > a', '', '', ['-s', '-l', 'a', 'b']),
    ('cp52-preserve-bad', 'strict', 'printf A > a', '', '', ['--preserve=bogus', 'a', 'b']),
    ('cp53-preserve-empty', 'strict', 'printf A > a', '', '', ['--preserve=', 'a', 'b']),
    ('cp54-sparse-bad', 'strict', 'printf A > a', '', '', ['--sparse=bogus', 'a', 'b']),
    ('cp55-reflink-bad', 'strict', 'printf A > a', '', '', ['--reflink=bogus', 'a', 'b']),
    ('cp56-reflink-always', 'strict', 'printf A > a', '', '', ['--reflink=always', 'a', 'b']),
    ('cp57-reflink-auto', 'strict', 'printf A > a', '', '', ['--reflink=auto', 'a', 'b']),
    ('cp58-reflink-sparse', 'strict', 'printf A > a', '', '', ['--reflink=always', '--sparse=never', 'a', 'b']),
    ('cp59-unknown-long', 'strict', 'printf A > a', '', '', ['--bogus', 'a', 'b']),
    ('cp60-unknown-short', 'strict', 'printf A > a', '', '', ['-Y', 'a', 'b']),
    ('cp61-empty-src', 'strict', '', '', '', ['@EMPTY@', 'out']),
    ('cp62-empty-dest', 'strict', 'printf A > a', '', '', ['a', '@EMPTY@']),
    ('cp63-dot-recursive', 'strict', 'mkdir d; printf A > d/f', '', '', ['-r', '.', 't']),
    ('cp64-parents', 'strict', 'mkdir -p p/q; printf A > p/q/f; mkdir d', '', '', ['--parents', 'p/q/f', 'd']),
    ('cp65-parents-v', 'strict', 'mkdir -p p/q; printf A > p/q/f; mkdir d', '', '', ['-v', '--parents', 'p/q/f', 'd']),
    ('cp66-parents-nondir', 'strict', 'mkdir -p p/q; printf A > p/q/f; printf x > d', '', '', ['--parents', 'p/q/f', 'd']),
    ('cp67-dest-slash-missing', 'strict', 'printf A > a', '', '', ['a', 'nodir/']),
    ('cp68-src-trailing-slash', 'strict', 'printf A > a', '', '', ['a/', 'b']),
    ('cp69-strip-trailing', 'strict', 'printf A > a', '', '', ['--strip-trailing-slashes', 'a/', 'b']),
    ('cp70-dashdash', 'strict', 'printf A > a', '', '', ['--', 'a', 'b']),
    ('cp71-r-file', 'strict', 'printf A > a', '', '', ['-r', 'a', 'b']),
    ('cp72-r-dest-file', 'strict', 'mkdir s; printf A > s/f; printf B > b', '', '', ['-r', 's', 'b']),
    ('cp73-x', 'strict', 'mkdir s; printf A > s/f', '', '', ['-rx', 's', 't']),
    ('cp74-copy-contents', 'strict', 'mkdir s; printf A > s/f', '', '', ['-r', '--copy-contents', 's', 't']),
    ('cp75-attrs-only-v', 'strict', 'printf ABC > a', '', '', ['-v', '--attributes-only', 'a', 'b']),
    ('cp76-just-created', 'strict', 'mkdir x y d; printf 1 > x/f; printf 2 > y/f', '', '', ['x/f', 'y/f', 'd']),
    ('cp77-dup-source-v', 'strict', 'printf A > a; mkdir d', '', '', ['-v', 'a', 'a', 'd']),
    ('cp78-i-multi-decline', 'strict', 'printf A > a; printf B > b; mkdir d; printf X > d/a; printf X > d/b', '', 'n\\nn\\n', ['-iv', 'a', 'b', 'd']),
    ('cp79-preserve-p-v', 'strict', 'printf A > a', '', '', ['-vp', 'a', 'b']),
    ('cp80-archive-v', 'strict', 'mkdir s; printf A > s/f', '', '', ['-av', 's', 't']),
    ('cp81-junction-recursive-v', 'strict', 'mkdir real s; printf A > real/f; if [ "$(uname -s)" = Linux ]; then ln -s ../real s/l; else cmd /c mklink /J \'s\\l\' real; fi', '', '', ['-rv', 's', 't']),
    ('cp82-junction-cmdline-v', 'strict', 'mkdir real; printf A > real/f; if [ "$(uname -s)" = Linux ]; then ln -s real l; else cmd /c mklink /J l real; fi', '', '', ['-rv', 'l', 'out']),
    ('cp83-junction-deref-no-r', 'strict', 'mkdir real; if [ "$(uname -s)" = Linux ]; then ln -s real l; else cmd /c mklink /J l real; fi', '', '', ['l', 'out']),
    ('cp84-junction-L-v', 'strict', 'mkdir real; printf A > real/f; if [ "$(uname -s)" = Linux ]; then ln -s real l; else cmd /c mklink /J l real; fi', '', '', ['-rvL', 'l', 'out']),
    ('cp85-junction-P-last', 'strict', 'mkdir real s; printf A > real/f; if [ "$(uname -s)" = Linux ]; then ln -s ../real s/l; else cmd /c mklink /J \'s\\l\' real; fi', '', '', ['-rL', '-P', 's', 't']),
    ('cp86-junction-dangling-d', 'strict', 'if [ "$(uname -s)" = Linux ]; then ln -s nosuch l; else cmd /c mklink /J l nosuch; fi', '', '', ['-dv', 'l', 'out']),
    ('cp87-junction-archive-v', 'strict', 'mkdir real s; printf A > real/f; if [ "$(uname -s)" = Linux ]; then ln -s ../real s/l; else cmd /c mklink /J \'s\\l\' real; fi', '', '', ['-av', 's', 't']),
    ('cp88-file-symlink-note', 'note', 'printf A > f; if [ "$(uname -s)" = Linux ]; then ln -s f l; else cmd /c mklink l f >/dev/null 2>&1 || true; fi', '', '', ['-dv', 'l', 'out']),
    ('cp89-file-symlink-deref-note', 'note', 'printf A > f; if [ "$(uname -s)" = Linux ]; then ln -s f l; else cmd /c mklink l f >/dev/null 2>&1 || true; fi', '', '', ['-v', 'l', 'out']),
    ('cp90-create-symlink-note', 'note', 'printf A > a', '', '', ['-s', 'a', 'b']),
    ('cp91-permuted-options', 'strict', 'printf A > a', '', '', ['a', 'b', '-v']),
    ('cp92-long-abbrev', 'strict', 'printf A > a', '', '', ['--verb', 'a', 'b']),
    ('cp93-value-abbrev', 'strict', 'printf A > a', '', '', ['--sparse=n', 'a', 'b']),
    ('cp94-dash-named-operand', 'strict', 'printf A > ./-x', '', '', ['--', '-x', 'out']),
    ('cp95-t-no-operand', 'strict', '', '', '', ['-t', 'nodir']),
    ('cp96-t-missing-arg', 'strict', '', '', '', ['-t']),
    ('cp97-t-multiple', 'strict', 'printf A > a; mkdir d e', '', '', ['-t', 'd', '-t', 'e', 'a']),
    ('cp98-cyclic-link', 'strict', "mkdir a; printf A > a/f; if [ \"$(uname -s)\" = Linux ]; then ln -s . a/loop; else cmd /c mklink /J 'a\\loop' a; fi", '', '', ['-rL', 'a', 'b']),
    # #1700 / #1732 regressions on the Rust path (probed against WSL
    # coreutils 9.4, LC_ALL=C.UTF-8, 2026-11-14).  Junction rows use the
    # unprivileged Windows directory-link form; LX rows build the genuine
    # WSL DrvFs reparse tag with `wsl.exe ln -s` on the exe side.
    ('cp99-junction-dangling-deref', 'strict', "if [ \"$(uname -s)\" = Linux ]; then ln -s nosuch l; else cmd /c mklink /J l nosuch; fi", '', '', ['l', 'out']),
    ('cp100-junction-into-itself', 'strict', "mkdir real; printf A > real/f; if [ \"$(uname -s)\" = Linux ]; then ln -s real dirlink; else cmd /c mklink /J dirlink real; fi", '', '', ['-r', 'real', 'dirlink']),
    ('cp101-junction-H-cmdline', 'strict', "mkdir real; printf A > real/f; if [ \"$(uname -s)\" = Linux ]; then ln -s real l; else cmd /c mklink /J l real; fi", '', '', ['-rH', 'l', 'out']),
    ('cp102-junction-H-nested-v', 'strict', "mkdir real s; printf A > real/f; if [ \"$(uname -s)\" = Linux ]; then ln -s ../real s/l; else cmd /c mklink /J 's\\l' real; fi", '', '', ['-rvH', 's', 't']),
    ('cp103-junction-H-verbose', 'strict', "mkdir real; printf A > real/f; if [ \"$(uname -s)\" = Linux ]; then ln -s real l; else cmd /c mklink /J l real; fi", '', '', ['-rvH', 'l', 'out']),
    ('cp104-lx-file-deref', 'strict', "printf A > a; if [ \"$(uname -s)\" = Linux ]; then ln -s a l; else wsl.exe ln -s a l; fi", '', '', ['l', 'out']),
    ('cp105-lx-dangling', 'strict', "if [ \"$(uname -s)\" = Linux ]; then ln -s missing l; else wsl.exe ln -s missing l; fi", '', '', ['l', 'out']),
    ('cp106-lx-H-dirlink', 'strict', "mkdir real; printf A > real/f; if [ \"$(uname -s)\" = Linux ]; then ln -s real l; else wsl.exe ln -s real l; fi", '', '', ['-rH', 'l', 'out']),
    ('cp107-lx-L-nested', 'strict', "mkdir real; printf D > real/a; if [ \"$(uname -s)\" = Linux ]; then ln -s a real/l; ln -s real l; else wsl.exe ln -s a real/l; wsl.exe ln -s real l; fi", '', '', ['-rL', 'l', 'out']),
]
FIND_FX = ("mkdir -p t/a/b t/d; printf hello > t/a/f5; printf %3000s x > t/a/b/big; "
           ": > t/e; : > t/d/.hid; : > t/a/x.rs; : > t/a/b/y.rs; "
           "touch -d @1577836800 t/a/f5 t/a/b/big")
FIND_JX = (FIND_FX + "; ln -s ../d t/a/jd 2>/dev/null || MSYS_NO_PATHCONV=1 "
           "cmd /c \"mklink /J t\\a\\jd t\\d\" >/dev/null")
FIND_LOOP = ("mkdir -p loop/x; ln -s .. loop/x/up 2>/dev/null || MSYS_NO_PATHCONV=1 "
             "cmd /c \"mklink /J loop\\x\\up %CD%\\loop\" >/dev/null")
# dangling link: GNU `ln -s missing`; Windows junction via cmd mklink /J,
# which (unlike PowerShell New-Item -ItemType Junction) accepts a missing
# target (measured on the gate host, 2026-11-14)
FIND_DANG = ("ln -s missing dang 2>/dev/null || MSYS_NO_PATHCONV=1 cmd /c "
             "\"mklink /J dang missing\"")
# (no '?', '|' or case-only twins: Windows file names cannot carry them)
FIND_RX = ("mkdir r; for n in ab aab 'a+b' 'a(b)' 'a{2}' aa a.b 'x^y' 'x$y' "
           "'[x]' b abab aXb; do : > \"r/$n\"; done")
FIND_TZ = "TZ=UTC0"

find_rows = [
    # ---- help / version / leading options ----
    ("fd001-help", "strict", "", "", "", ["--help"]),
    ("fd002-help-single-dash", "strict", "", "", "", ["-help"]),
    ("fd003-version", "strict", "", "", "", ["--version"]),
    ("fd004-version-single-dash", "strict", "", "", "", ["-version"]),
    ("fd005-help-after-tests", "strict", FIND_FX, "", "", ["t", "-name", "x", "--help"]),
    ("fd006-D-help", "strict", "", "", "", ["-D", "help"]),
    ("fd007-D-glued-help", "strict", "", "", "", ["-Dhelp"]),
    ("fd008-D-bogus-ignored", "strict", FIND_FX, "", "", ["-D", "bogus", "t", "-maxdepth", "0"]),
    ("fd009-D-missing", "strict", "", "", "", ["-D"]),
    ("fd010-O-empty", "strict", "", "", "", ["-O"]),
    ("fd011-O-nondigit", "strict", "", "", "", ["-Ox", "."]),
    ("fd012-O3", "strict", FIND_FX, "", "", ["-O3", "t", "-maxdepth", "0"]),
    ("fd013-O9-accepted", "strict", FIND_FX, "", "", ["-O9", "t", "-maxdepth", "0"]),
    ("fd014-P-H-L-last-wins", "sorted", FIND_JX, "", "", ["-L", "-P", "t/a", "-type", "l"]),
    ("fd015-dashdash-end", "strict", FIND_FX, "", "", ["--", "t", "-maxdepth", "0"]),
    # ---- parse diagnostics ----
    ("fd020-unknown-predicate", "strict", "", "", "", [".", "-foo"]),
    ("fd021-missing-name", "strict", "", "", "", [".", "-name"]),
    ("fd022-paths-must-precede", "strict", FIND_FX, "", "", ["t", "-name", "x", "t/a"]),
    ("fd023-regextype-bogus", "strict", "", "", "", [".", "-regextype", "foo"]),
    ("fd024-size-bad-suffix", "strict", "", "", "", [".", "-size", "3q"]),
    ("fd025-size-empty", "strict", "", "", "", [".", "-size", "@EMPTY@"]),
    ("fd026-size-bad-number", "strict", "", "", "", [".", "-size", "k"]),
    ("fd027-type-unknown", "strict", "", "", "", [".", "-type", "z"]),
    ("fd028-type-trailing-comma", "strict", "", "", "", [".", "-type", "f,"]),
    ("fd029-type-no-separator", "strict", "", "", "", [".", "-type", "ff"]),
    ("fd030-type-duplicate", "strict", "", "", "", [".", "-type", "f,f"]),
    ("fd031-type-empty", "strict", "", "", "", [".", "-type", "@EMPTY@"]),
    ("fd032-type-door", "strict", "", "", "", [".", "-type", "D"]),
    ("fd033-perm-bad-octal", "strict", "", "", "", [".", "-perm", "999"]),
    ("fd034-perm-plus-octal", "strict", "", "", "", [".", "-perm", "+644"]),
    ("fd035-mtime-bad", "strict", "", "", "", [".", "-mtime", "x"]),
    ("fd036-maxdepth-negative", "strict", "", "", "", [".", "-maxdepth", "-1"]),
    ("fd037-maxdepth-suffix", "strict", "", "", "", [".", "-maxdepth", "1x"]),
    ("fd038-newer-missing-file", "strict", "", "", "", [".", "-newer", "nonexist"]),
    ("fd039-user-empty", "strict", "", "", "", [".", "-user", "@EMPTY@"]),
    ("fd040-user-unknown", "strict", "", "", "", [".", "-user", "nosuchuser99"]),
    ("fd041-group-unknown", "strict", "", "", "", [".", "-group", "nosuchgrp99"]),
    ("fd042-group-numeric-suffix", "strict", "", "", "", [".", "-group", "12x"]),
    ("fd043-used-bad", "strict", "", "", "", [".", "-used", "x"]),
    ("fd044-printf-trailing-percent", "strict", "", "", "", [".", "-printf", "%"]),
    ("fd045-printf-reserved", "strict", "", "", "", [".", "-printf", "%{"]),
    ("fd046-exec-no-terminator", "strict", "", "", "", [".", "-exec", "echo", "{}"]),
    ("fd047-exec-plus-two-braces", "strict", "", "", "", [".", "-exec", "echo", "{}x", "{}", "+"]),
    ("fd048-exec-plus-braces-glued", "strict", "", "", "", [".", "-exec", "echo", "x{}", "+"]),
    ("fd049-execdir-braces-in-utility", "strict", "", "", "", [".", "-execdir", "{}", "x", ";"]),
    ("fd050-ok-missing", "strict", "", "", "", [".", "-ok"]),
    ("fd051-open-paren-only", "strict", "", "", "", [".", "("]),
    ("fd052-empty-parens", "strict", "", "", "", [".", "(", ")"]),
    ("fd053-too-many-close", "strict", "", "", "", [".", "-name", "x", ")"]),
    ("fd054-not-dangling", "strict", "", "", "", [".", "!"]),
    ("fd055-and-leading", "strict", "", "", "", [".", "-a"]),
    ("fd056-or-dangling", "strict", "", "", "", [".", "-name", "x", "-o"]),
    ("fd057-or-before-close", "strict", "", "", "", [".", "-name", "x", "-o", ")"]),
    ("fd058-paren-or-close", "strict", "", "", "", [".", "(", "-name", "x", "-o", ")"]),
    ("fd059-prune-delete", "strict", "", "", "", [".", "-prune", "-delete"]),
    ("fd060-context", "strict", "", "", "", [".", "-context", "x"]),
    ("fd061-newerXY-bad-letters", "strict", "", "", "", [".", "-newerXY", "x"]),
    ("fd062-newertm-invalid", "strict", "", "", "", [".", "-newertm", "x"]),
    ("fd063-newermt-garbage", "strict", "", "", "", [".", "-newermt", "garbage"]),
    ("fd064-newermm-missing", "strict", "", "", "", [".", "-newermm"]),
    ("fd065-samefile-missing", "strict", "", "", "", [".", "-samefile", "nonexist"]),
    ("fd066-files0-with-operand", "strict", "", "", "", [".", "-files0-from", "x"]),
    ("fd067-inum-bad", "strict", "", "", "", [".", "-inum", "x"]),
    ("fd068-links-bad", "strict", "", "", "", [".", "-links", "+x"]),
    ("fd069-uid-bad", "strict", "", "", "", [".", "-uid", "1.5"]),
    ("fd070-regex-unmatched-group", "strict", "", "", "", [".", "-regex", "\\(a"]),
    ("fd071-posix-extended-leading-star", "strict", "", "", "",
     [".", "-regextype", "posix-extended", "-regex", "*a"]),
    ("fd072-fprintf-one-arg", "strict", "", "", "", [".", "-fprintf", "out"]),
    ("fd073-missing-maxdepth", "strict", "", "", "", [".", "-maxdepth"]),
    ("fd074-missing-perm", "strict", "", "", "", [".", "-perm"]),
    ("fd075-unknown-double-dash", "strict", "", "", "", [".", "--name", "x"]),
    # ---- traversal / starting points ----
    ("fd080-default-walk", "sorted", FIND_FX, "", "", ["-path", "./t*"]),
    ("fd081-explicit-root", "sorted", FIND_FX, "", "", ["t"]),
    ("fd082-root-trailing-slash", "sorted", FIND_FX, "", "", ["t/"]),
    ("fd083-root-dot-slash", "sorted", FIND_FX, "", "", ["./t"]),
    ("fd084-root-double-slash", "sorted", FIND_FX, "", "", ["t//", "-maxdepth", "1"]),
    ("fd085-two-roots", "sorted", FIND_FX, "", "", ["t/a", "t/d"]),
    ("fd086-missing-root-continues", "sorted", FIND_FX, "", "", ["t/d", "nosuch", "t/e"]),
    ("fd087-empty-root", "strict", "", "", "", ["@EMPTY@"]),
    ("fd088-maxdepth-0", "strict", FIND_FX, "", "", ["t", "-maxdepth", "0"]),
    ("fd089-maxdepth-1", "sorted", FIND_FX, "", "", ["t", "-maxdepth", "1"]),
    ("fd090-maxdepth-2", "sorted", FIND_FX, "", "", ["t", "-maxdepth", "2"]),
    ("fd091-mindepth-2", "sorted", FIND_FX, "", "", ["t", "-mindepth", "2"]),
    ("fd092-min-max-window", "sorted", FIND_FX, "", "", ["t", "-mindepth", "1", "-maxdepth", "1"]),
    ("fd093-mindepth-beyond", "strict", FIND_FX, "", "", ["t", "-mindepth", "9"]),
    ("fd094-depth-postorder-single-chain", "strict", "mkdir -p c/d/e", "", "", ["c", "-depth"]),
    ("fd095-d-deprecated", "strict", "mkdir -p c/d/e", "", "", ["c", "-d"]),
    ("fd096-file-root", "strict", FIND_FX, "", "", ["t/e"]),
    ("fd097-file-root-trailing-slash", "strict", FIND_FX, "", "", ["t/e/"]),
    ("fd098-missing-root-trailing-slash", "strict", "", "", "", ["nosuch/"]),
    ("fd099-preorder-single-chain", "strict", "mkdir -p c/d/e", "", "", ["c"]),
    ("fd100-dot-root", "sorted", FIND_FX, "", "", [".", "-path", "./t/a*"]),
    ("fd101-close-paren-as-path", "strict", "", "", "", [")"]),
    ("fd102-comma-as-path", "strict", "", "", "", [","]),
    ("fd103-dash-is-path", "strict", "", "", "", ["-"]),
    ("fd104-noleaf-xdev-mount", "sorted", FIND_FX, "", "", ["t", "-noleaf", "-xdev", "-mount"]),
    ("fd105-ignore-race", "sorted", FIND_FX, "", "", ["t", "-ignore_readdir_race", "-type", "f"]),
    ("fd106-noignore-race", "sorted", FIND_FX, "", "", ["t", "-noignore_readdir_race", "-type", "d"]),
    # ---- names / paths ----
    ("fd110-name-glob", "sorted", FIND_FX, "", "", ["t", "-name", "*.rs"]),
    ("fd111-iname", "sorted", FIND_FX + "; : > t/UP.RS", "", "", ["t", "-iname", "*.rs"]),
    ("fd112-name-case-sensitive", "sorted", FIND_FX + "; : > t/UP.RS", "", "", ["t", "-name", "*.rs"]),
    ("fd113-name-with-slash-false", "strict", FIND_FX, "", "", ["t", "-name", "a/b"]),
    ("fd114-name-bracket", "sorted", FIND_FX, "", "", ["t", "-name", "[a-e]*"]),
    ("fd115-name-negated-bracket", "sorted", FIND_FX, "", "", ["t", "-name", "[!a-e]*"]),
    ("fd116-name-caret-bracket", "sorted", FIND_FX, "", "", ["t", "-name", "[^a-e]*"]),
    ("fd117-name-escaped-star", "strict", FIND_FX, "", "", ["t", "-name", "\\*"]),
    ("fd118-name-dotfile", "strict", FIND_FX, "", "", ["t", "-name", ".*"]),
    ("fd119-name-root-trailing-slash", "strict", FIND_FX, "", "", ["t/", "-name", "t"]),
    ("fd120-name-class", "sorted", FIND_FX, "", "", ["t", "-name", "*[[:digit:]]"]),
    ("fd121-path", "sorted", FIND_FX, "", "", ["t", "-path", "t/a/*"]),
    ("fd122-path-star-crosses-slash", "sorted", FIND_FX, "", "", ["t", "-path", "t*rs"]),
    ("fd123-ipath", "sorted", FIND_FX, "", "", ["t", "-ipath", "T/A/*"]),
    ("fd124-wholename", "sorted", FIND_FX, "", "", ["t", "-wholename", "t/d*"]),
    ("fd125-iwholename", "sorted", FIND_FX, "", "", ["t", "-iwholename", "T/D*"]),
    ("fd126-path-trailing-slash-warns", "strict", FIND_FX, "", "", ["t", "-path", "t/a/"]),
    ("fd127-name-question", "sorted", FIND_FX, "", "", ["t", "-name", "?"]),
    # ---- regex (default emacs + every -regextype) ----
    ("fd130-regex-default-emacs", "sorted", FIND_FX, "", "", ["t", "-regex", ".*\\.rs"]),
    ("fd131-regex-emacs-plus", "sorted", FIND_RX, "", "", ["r", "-regex", "r/a+b"]),
    ("fd132-regex-emacs-escaped-plus", "strict", FIND_RX, "", "", ["r", "-regex", "r/a\\+b"]),
    ("fd133-regex-emacs-group-alt", "strict", FIND_RX, "", "", ["r", "-regex", "r/\\(a\\|b\\)"]),
    ("fd134-regex-emacs-literal-braces", "strict", FIND_RX, "", "", ["r", "-regex", "r/a\\{2\\}"]),
    ("fd135-regex-emacs-no-classes", "strict", FIND_RX, "", "", ["r", "-regex", ".*[[:upper:]].*"]),
    ("fd136-regex-emacs-backref", "strict", FIND_RX, "", "", ["r", "-regex", "r/\\(ab\\)\\1"]),
    ("fd137-regex-whole-path", "strict", FIND_RX, "", "", ["r", "-regex", "ab"]),
    ("fd138-iregex", "sorted", FIND_RX, "", "", ["r", "-iregex", "r/AXB"]),
    ("fd139-regextype-posix-basic", "sorted", FIND_RX, "", "", ["r", "-regextype", "posix-basic", "-regex", "r/a\\+b"]),
    ("fd140-regextype-posix-extended", "sorted", FIND_RX, "", "", ["r", "-regextype", "posix-extended", "-regex", "r/a{1,2}b"]),
    ("fd141-regextype-posix-egrep", "sorted", FIND_RX, "", "", ["r", "-regextype", "posix-egrep", "-regex", "r/(a|b)"]),
    ("fd142-regextype-egrep", "sorted", FIND_RX, "", "", ["r", "-regextype", "egrep", "-regex", "r/a?b"]),
    ("fd143-regextype-grep", "sorted", FIND_RX, "", "", ["r", "-regextype", "grep", "-regex", "r/a\\{2\\}"]),
    ("fd144-regextype-sed", "strict", FIND_RX, "", "", ["r", "-regextype", "sed", "-regex", "r/a**"]),
    ("fd145-regextype-ed", "sorted", FIND_RX, "", "", ["r", "-regextype", "ed", "-regex", "r/a\\?b"]),
    ("fd146-regextype-emacs-explicit", "sorted", FIND_RX, "", "", ["r", "-regextype", "emacs", "-regex", "r/a?b"]),
    ("fd147-regextype-findutils-default", "sorted", FIND_RX, "", "", ["r", "-regextype", "findutils-default", "-regex", "r/a.b"]),
    ("fd148-regextype-posix-awk", "sorted", FIND_RX, "", "", ["r", "-regextype", "posix-awk", "-regex", "r/(ab)\\1"]),
    ("fd149-regextype-awk", "sorted", FIND_RX, "", "", ["r", "-regextype", "awk", "-regex", ".*[\\]x].*"]),
    ("fd150-regextype-gnu-awk", "sorted", FIND_RX, "", "", ["r", "-regextype", "gnu-awk", "-regex", "r/a\\w"]),
    ("fd151-regextype-posix-minimal-basic", "strict", FIND_RX, "", "", ["r", "-regextype", "posix-minimal-basic", "-regex", "r/a\\+b"]),
    ("fd152-regextype-positional", "sorted", FIND_RX, "", "",
     ["r", "-regex", "r/a+b", "-o", "-regextype", "posix-basic", "-regex", "r/a\\?b"]),
    ("fd153-regex-posix-basic-badrepeat", "strict", FIND_RX, "", "", ["r", "-regextype", "posix-basic", "-regex", "r/a**"]),
    # ---- type / size / empty ----
    ("fd160-type-f", "sorted", FIND_FX, "", "", ["t", "-type", "f"]),
    ("fd161-type-d", "sorted", FIND_FX, "", "", ["t", "-type", "d"]),
    ("fd162-type-list", "sorted", FIND_FX, "", "", ["t", "-type", "d,f"]),
    ("fd163-type-l-junction", "strict", FIND_JX, "", "", ["t", "-type", "l"]),
    ("fd164-type-l-not-descended", "sorted", FIND_JX, "", "", ["t/a", "-mindepth", "1"]),
    ("fd165-xtype-d-junction", "sorted", FIND_JX, "", "", ["t/a", "-xtype", "d"]),
    ("fd166-L-follows", "sorted", FIND_JX, "", "", ["-L", "t/a", "-mindepth", "1"]),
    ("fd167-L-type-l-none", "strict", FIND_JX, "", "", ["-L", "t", "-type", "l"]),
    ("fd168-L-xtype-l", "strict", FIND_JX, "", "", ["-L", "t", "-xtype", "l"]),
    ("fd169-H-root-link", "sorted", FIND_JX, "", "", ["-H", "t/a/jd"]),
    ("fd170-P-root-link", "strict", FIND_JX, "", "", ["t/a/jd"]),
    ("fd171-follow-option", "sorted", FIND_JX, "", "", ["t/a", "-follow", "-mindepth", "1"]),
    ("fd172-loop-detected", "sorted", FIND_LOOP, "", "", ["-L", "loop"]),
    ("fd173-loop-no-follow", "sorted", FIND_LOOP, "", "", ["loop"]),
    ("fd174-printf-y-Y-link", "strict", FIND_JX, "", "", ["t/a/jd", "-printf", "%y %Y\\n"]),
    ("fd175-lname", "strict", FIND_JX, "", "", ["t", "-lname", "*d"]),
    ("fd176-ilname", "strict", FIND_JX, "", "", ["t", "-ilname", "*D"]),
    ("fd177-size-c", "strict", FIND_FX, "", "", ["t", "-type", "f", "-size", "5c"]),
    ("fd178-size-blocks-round-up", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-size", "1"]),
    ("fd179-size-less-than", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-size", "-1"]),
    ("fd180-size-k", "strict", FIND_FX, "", "", ["t", "-type", "f", "-size", "3k"]),
    ("fd181-size-minus-k", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-size", "-3k"]),
    ("fd182-size-plus-c", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-size", "+4c"]),
    ("fd183-size-M", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-size", "1M"]),
    ("fd184-size-w", "strict", FIND_FX, "", "", ["t", "-type", "f", "-size", "1500w"]),
    ("fd185-size-G-zero", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-size", "0G"]),
    ("fd186-size-b", "strict", FIND_FX, "", "", ["t", "-type", "f", "-size", "6b"]),
    ("fd187-empty", "sorted", FIND_FX, "", "", ["t", "-empty"]),
    ("fd188-empty-dir", "sorted", FIND_FX + "; mkdir t/z", "", "", ["t", "-type", "d", "-empty"]),
    ("fd189-not-empty", "sorted", FIND_FX, "", "", ["t", "!", "-empty"]),
    # ---- operators ----
    ("fd190-false", "strict", FIND_FX, "", "", ["t", "-false"]),
    ("fd191-true-or-print", "strict", FIND_FX, "", "", ["t", "-true", "-o", "-print"]),
    ("fd192-comma", "sorted", FIND_FX, "", "", ["t/a", "-maxdepth", "1", "-print", ",", "-print"]),
    ("fd193-parens-or", "sorted", FIND_FX, "", "", ["t", "(", "-name", "f5", "-o", "-name", "e", ")", "-print"]),
    ("fd194-or-binds-looser", "strict", FIND_FX, "", "", ["t", "-name", "f5", "-o", "-name", "e", "-print"]),
    ("fd195-not-and-not", "sorted", FIND_FX, "", "", ["t", "!", "-name", "*.rs", "-not", "-type", "d"]),
    ("fd196-and-or-words", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-and", "-name", "x*", "-or", "-name", "e"]),
    ("fd197-maxdepth-noop-in-or", "strict", FIND_FX, "", "", ["t", "-maxdepth", "0", "-o", "-print"]),
    ("fd198-explicit-a", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-a", "-name", "*5"]),
    ("fd199-nested-parens", "sorted", FIND_FX, "", "",
     ["t", "(", "(", "-name", "f5", ")", "-o", "(", "-name", "big", ")", ")"]),
    # ---- time ----
    ("fd200-newer", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-newer", "t/a/f5"]),
    ("fd201-not-newer", "sorted", FIND_FX, "", "", ["t", "-type", "f", "!", "-newer", "t/a/f5"]),
    ("fd202-cnewer", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-cnewer", "t/a/f5"]),
    ("fd203-anewer", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-anewer", "t/a/f5"]),
    ("fd204-mtime-plus", "sorted", FIND_FX, "", "", ["t", "-mtime", "+1"]),
    ("fd205-mtime-minus", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-mtime", "-1"]),
    ("fd206-mtime-zero", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-mtime", "0"]),
    ("fd207-mmin-minus", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-mmin", "-30"]),
    ("fd208-mmin-plus", "sorted", FIND_FX, "", "", ["t", "-mmin", "+60"]),
    ("fd209-atime-plus", "sorted", FIND_FX, "", "", ["t", "-atime", "+1000"]),
    ("fd210-amin-fraction", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-amin", "-30.5"]),
    ("fd211-ctime-zero", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-ctime", "0"]),
    ("fd212-cmin-plus", "strict", FIND_FX, "", "", ["t", "-type", "f", "-cmin", "+600"]),
    ("fd213-daystart", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-daystart", "-mtime", "+1"]),
    ("fd214-newermt-iso", "sorted", FIND_FX, FIND_TZ, "", ["t", "-type", "f", "-newermt", "2021-01-01"]),
    ("fd215-newermt-epoch", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-newermt", "@1577836801"]),
    ("fd216-newermt-utc-older", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-newermt", "2019-12-31 23:00 UTC"]),
    ("fd217-newerat", "sorted", FIND_FX, FIND_TZ, "", ["t", "-type", "f", "-newerat", "2021-01-01"]),
    ("fd218-newermm-ref", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-newermm", "t/a/f5"]),
    ("fd219-newerBt-birth", "note", FIND_FX, "", "", ["t", "-newerBt", "2021-01-01"]),
    ("fd220-used", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-used", "-1"]),
    ("fd221-newer-equal-time-false", "strict", FIND_FX, "", "", ["t/a/b/big", "-newer", "t/a/f5"]),
    # ---- perm / access ----
    ("fd230-perm-exact-files", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-perm", "644"]),
    ("fd231-perm-dirs-755", "sorted", FIND_FX, "", "", ["t", "-perm", "0755"]),
    ("fd232-perm-at-least", "sorted", FIND_FX, "", "", ["t", "-perm", "-644"]),
    ("fd233-perm-any-exec", "sorted", FIND_FX, "", "", ["t", "-perm", "/111"]),
    ("fd234-perm-symbolic-at-least", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-perm", "-u=rw"]),
    ("fd235-perm-symbolic-exact", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-perm", "u=rw,g=r,o=r"]),
    ("fd236-perm-slash-000-warns", "strict", FIND_FX, "", "", ["t", "-maxdepth", "0", "-perm", "/000"]),
    ("fd237-perm-readonly", "strict", FIND_FX + "; chmod a-w t/a/f5", "", "", ["t", "-type", "f", "-perm", "444"]),
    ("fd238-perm-junction-777", "strict", FIND_JX, "", "", ["t", "-perm", "777"]),
    ("fd239-perm-symbolic-X", "sorted", FIND_FX, "", "", ["t", "-perm", "/a+X"]),
    ("fd240-readable", "sorted", FIND_FX, "", "", ["t", "-readable"]),
    ("fd241-writable-not-readonly", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-writable"]),
    ("fd242-executable-dirs", "sorted", FIND_FX, "", "", ["t", "-executable"]),
    # ---- printf (platform-neutral directives) ----
    ("fd250-printf-path-parts", "sorted", FIND_FX, "", "", ["t", "-printf", "%p|%f|%h|%P|%H|%d|%y\\n"]),
    ("fd251-printf-root-slash", "sorted", FIND_FX, "", "", ["t/", "-maxdepth", "1", "-printf", "%p|%f|%h|%P|%H\\n"]),
    ("fd252-printf-dot", "strict", FIND_FX, "", "", [".", "-maxdepth", "0", "-printf", "%h|%f|%P|%H\\n"]),
    ("fd253-printf-dotdot", "strict", FIND_FX, "", "", ["..", "-maxdepth", "0", "-printf", "%h|%f\\n"]),
    ("fd254-printf-dirname-quirk", "strict", "mkdir -p a/b", "", "", ["a/", "-maxdepth", "0", "-printf", "%h|%f\\n"]),
    ("fd255-printf-size-mode", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-printf", "%s %m %M %p\\n"]),
    ("fd256-printf-widths", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "[%10p][%-10p][%.3p][%5s][%-5s|][%05s]\\n"]),
    ("fd257-printf-numeric-flags", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "[%+5d][%05d][%-5d|][% d][%#m][%5m][%05m][%-6m|][%+m]\\n"]),
    ("fd258-printf-escapes", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "a\\tb\\\\c\\101\\1012\\0z\\n"]),
    ("fd259-printf-unknown-directive", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "%q|%5x|\\q|%5%|ab%%\\n"]),
    ("fd260-printf-stop-escape", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "one\\ctwo"]),
    ("fd261-printf-time-T", "strict", FIND_FX, FIND_TZ, "",
     ["t/a/f5", "-printf", "%T@|%TT|%TS|%T+|%TX|%Tc|%Tx|%Tr|%TD|%Tk|%Tl|%Ts|%TZ|%Tz|%Tj\\n"]),
    ("fd262-printf-time-T-names", "strict", FIND_FX, FIND_TZ, "",
     ["t/a/f5", "-printf", "%TU|%TW|%Ta|%TA|%Tb|%TB|%Th|%TH|%TI|%Tp|%TM|%Ty|%TY|%Tm|%Td|%Te|%Tq|%TV|%TG|%Tu|%Tw|%TR|%TF\\n"]),
    ("fd263-printf-ctime-format", "strict", FIND_FX, FIND_TZ, "", ["t/a/f5", "-printf", "%t|%a\\n"]),
    ("fd264-printf-atime-A", "strict", FIND_FX, FIND_TZ, "", ["t/a/f5", "-printf", "%A@|%AY-%Am-%Ad\\n"]),
    ("fd265-printf-time-width", "strict", FIND_FX, FIND_TZ, "", ["t/a/f5", "-printf", "[%20TY][%-6TH]\\n"]),
    ("fd266-printf-A-dangling", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "%A"]),
    ("fd267-printf-trailing-backslash", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "x\\"]),
    ("fd268-printf-l-nonlink-empty", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "[%l][%5l]\\n"]),
    ("fd269-printf-depth-dirs", "sorted", FIND_FX, "", "", ["t", "-type", "d", "-printf", "%d %p\\n"]),
    ("fd270-printf-no-newline", "strict", FIND_FX, "", "", ["t/a/f5", "t/e", "-printf", "%f,"]),
    # find renders %Tk through glibc strftime: gnulib-only %q/%N stay literal
    ("fd271-printf-time-glibc-unknown", "strict", FIND_FX, FIND_TZ, "",
     ["t/a/f5", "-printf", "%Tq|%TN|%AN|%Cq\\n"]),
    # ---- platform-inherent metadata (win: Rust vs C++ rc; stdout recorded) ----
    ("fd280-printf-ids", "win", FIND_FX, "", "", ["t/a/f5", "-printf", "%u %g %U %G\\n"]),
    ("fd281-printf-inode-dev-links", "win", FIND_FX, "", "", ["t/a/f5", "-printf", "%i %D %n\\n"]),
    ("fd282-printf-blocks", "win", FIND_FX, "", "", ["t/a/f5", "-printf", "%b %k %S\\n"]),
    ("fd283-printf-fstype", "win", FIND_FX, "", "", ["t/a/f5", "-printf", "%F\\n"]),
    ("fd284-ls", "win", FIND_FX, "", "", ["t/a/f5", "-ls"]),
    ("fd285-printf-ctime", "win", FIND_FX, "", "", ["t/a/f5", "-printf", "%c %C@\\n"]),
    ("fd286-printf-birth", "win", FIND_FX, "", "", ["t/a/f5", "-printf", "%B@\\n"]),
    ("fd287-printf-link-target", "win", FIND_JX, "", "", ["t/a/jd", "-printf", "%l\\n"]),
    ("fd288-links-dir", "win", FIND_FX, "", "", ["t", "-type", "d", "-links", "1"]),
    ("fd289-uid-current", "win", FIND_FX, "", "", ["t", "-maxdepth", "0", "-uid", "+0"]),
    ("fd290-nouser", "exit", FIND_FX, "", "", ["t", "-nouser"]),
    ("fd291-nogroup", "exit", FIND_FX, "", "", ["t", "-nogroup"]),
    ("fd292-fstype-mismatch", "strict", FIND_FX, "", "", ["t", "-fstype", "nosuchfs"]),
    ("fd293-printf-Z", "strict", FIND_FX, "", "", ["t/a/f5", "-printf", "[%Z]\\n"]),
    # ---- portable link/inode tests ----
    ("fd295-links-files", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-links", "1"]),
    ("fd296-links-plus0", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-links", "+0"]),
    ("fd297-samefile", "strict", FIND_FX, "", "", ["t", "-samefile", "t/a/f5"]),
    ("fd298-samefile-hardlink", "sorted", FIND_FX + "; ln t/a/f5 t/hl", "", "", ["t", "-samefile", "t/a/f5"]),
    ("fd299-inum-zero-none", "strict", FIND_FX, "", "", ["t", "-inum", "0"]),
    # ---- actions ----
    ("fd300-print0", "strict", FIND_FX, "", "", ["t/a/f5", "t/e", "-print0"]),
    ("fd301-fprint-file", "strict", FIND_FX, "", "", ["t", "-fprint", "out.txt"]),
    ("fd302-fprint-and-print", "sorted", FIND_FX, "", "", ["t", "-type", "d", "-fprint", "o", "-print"]),
    ("fd303-fprintf", "strict", FIND_FX, "", "", ["t", "-fprintf", "o", "%p\\n"]),
    ("fd304-fls", "strict", FIND_FX, "", "", ["t", "-fls", "o"]),
    ("fd305-fprint0", "strict", FIND_FX, "", "", ["t", "-fprint0", "o"]),
    ("fd306-prune", "strict", FIND_FX, "", "", ["t", "-prune"]),
    ("fd307-prune-subtree", "sorted", FIND_FX, "", "", ["t", "-name", "a", "-prune", "-o", "-print"]),
    ("fd308-prune-implicit-print", "strict", FIND_FX, "", "", ["t", "-name", "a", "-prune"]),
    ("fd309-prune-with-depth-noop", "sorted", FIND_FX, "", "", ["t", "-depth", "-name", "a", "-prune", "-o", "-type", "f", "-print"]),
    ("fd310-quit", "strict", FIND_FX, "", "", ["t", "-quit"]),
    ("fd311-quit-after-match", "strict", "mkdir -p c/d/e", "", "", ["c", "-name", "d", "-print", "-quit"]),
    ("fd312-quit-skips-rest", "strict", FIND_FX, "", "", ["t", "-quit", "-print"]),
    ("fd313-delete-files", "sorted", FIND_FX, "", "", ["t", "-name", "*.rs", "-delete", "-print"]),
    ("fd314-delete-tree-depth", "sorted", FIND_FX, "", "", ["t/a", "-delete", "-print"]),
    ("fd315-delete-nonempty-fails", "strict", "mkdir -p ne/z; : > ne/z/q", "", "", ["ne/z", "-maxdepth", "0", "-delete"]),
    ("fd316-delete-dot-skipped", "strict", "", "", "", [".", "-maxdepth", "0", "-delete"]),
    ("fd317-delete-no-match", "strict", FIND_FX, "", "", ["t", "-name", "nope", "-delete"]),
    ("fd318-delete-readonly", "strict", FIND_FX + "; chmod a-w t/e", "", "", ["t/e", "-delete", "-print"]),
    ("fd319-delete-then-gone", "strict", FIND_FX, "", "", ["t/d", "-delete", "-o", "-print"]),
    ("fd320-exec-semicolon", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-exec", "echo", "X", "{}", ";"]),
    ("fd321-exec-brace-substring", "strict", FIND_FX, "", "", ["t/a/f5", "-exec", "echo", "<{}>", "{}{}", ";"]),
    ("fd322-exec-plus-single", "strict", "mkdir -p s; : > s/one", "", "", ["s", "-type", "f", "-exec", "echo", "B", "{}", "+"]),
    ("fd323-exec-plus-lines", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-exec", "printf", "%s\\n", "{}", "+"]),
    ("fd324-exec-false-semicolon", "strict", FIND_FX, "", "", ["t/e", "-exec", "grep", "-q", "nomatch", "{}", ";"]),
    ("fd325-exec-false-plus-rc1", "strict", FIND_FX, "", "", ["t/e", "-exec", "grep", "-q", "nomatch", "{}", "+"]),
    ("fd326-exec-result-as-test", "strict", FIND_FX, "", "", ["t/a/f5", "t/e", "-exec", "grep", "-q", ".", "{}", ";", "-print"]),
    ("fd327-exec-order-with-print", "strict", "mkdir -p s; : > s/one", "", "", ["s/one", "-print", "-exec", "echo", "after", "{}", ";"]),
    ("fd328-exec-missing-command", "exit", FIND_FX, "", "", ["t/e", "-exec", "nosuchcmd99", ";"]),
    ("fd329-execdir-semicolon", "sorted", FIND_FX, "", "", ["t", "-type", "f", "-execdir", "echo", "{}", ";"]),
    ("fd330-execdir-plus-per-dir", "sorted", "mkdir -p s/u; : > s/one; : > s/u/two", "", "",
     ["s", "-type", "f", "-execdir", "echo", "{}", "+"]),
    ("fd331-execdir-root", "strict", "mkdir -p s/u", "", "", ["s/u", "-execdir", "echo", "{}", ";"]),
    ("fd332-ok-yes", "strict", FIND_FX, "", "y", ["t/e", "-ok", "echo", "hi", "{}", ";"]),
    ("fd333-ok-no", "strict", FIND_FX, "", "n", ["t/e", "-ok", "echo", "hi", "{}", ";"]),
    ("fd334-ok-eof", "strict", FIND_FX, "", "", ["t/e", "-ok", "echo", "hi", "{}", ";"]),
    ("fd335-okdir-yes", "strict", FIND_FX, "", "y", ["t/e", "-okdir", "echo", "hi", "{}", ";"]),
    ("fd336-ok-plus-not-allowed", "strict", "", "", "", [".", "-ok", "echo", "{}", "+"]),
    ("fd337-exec-plus-quit-flushes", "strict", "mkdir -p c/d", "", "", ["c", "-name", "d", "-quit", "-o", "-exec", "echo", "Q", "{}", "+"]),
    ("fd338-two-exec-plus", "strict", "mkdir -p s; : > s/one", "", "",
     ["s/one", "-exec", "echo", "A", "{}", "+", "-exec", "echo", "B", "{}", "+"]),
    # ---- files0-from / warnings / names ----
    ("fd340-files0-from", "sorted", FIND_FX + "; printf 't/a\\0t/d\\0' > list", "", "", ["-files0-from", "list", "-maxdepth", "0"]),
    ("fd341-files0-from-empty", "strict", ": > list", "", "", ["-files0-from", "list"]),
    ("fd342-files0-from-zero-length", "sorted", FIND_FX + "; printf 't/d\\0\\0' > list", "", "", ["-files0-from", "list", "-maxdepth", "0"]),
    ("fd343-files0-from-missing", "strict", "", "", "", ["-files0-from", "nolist"]),
    ("fd344-warn-global-after-test", "strict", FIND_FX, "", "", ["t", "-warn", "-name", "e", "-maxdepth", "1"]),
    ("fd345-nowarn", "strict", FIND_FX, "", "", ["t", "-nowarn", "-name", "e", "-maxdepth", "1"]),
    ("fd346-warn-name-slash", "strict", FIND_FX, "", "", ["t", "-warn", "-name", "a/e"]),
    ("fd347-dev-null-root", "exit", "", "", "", ["/dev/null", "-maxdepth", "0", "-type", "c"]),
    ("fd348-unicode-names", "sorted", "mkdir -p u; : > u/caf\u00e9; : > 'u/\u4e2d\u6587'", "", "", ["u", "-name", "*"]),
    ("fd349-space-names", "sorted", "mkdir -p 'sp ace'; : > 'sp ace/a b'", "", "", ["sp ace", "-name", "* *"]),
    # ---- dangling links (review probes vs GNU 4.9, 2026-11-14): GNU makes a
    # symlink to a missing target; the Windows sides a junction via cmd
    # mklink /J (PowerShell New-Item Junction requires the target to exist).
    # Both are `-type l` entries whose followed stat fails; GNU visits them
    # with the lstat fallback (no error, rc 0) and -L -type l finds them.
    ("fd350-dang-root", "strict", FIND_DANG, "", "", ["dang"]),
    ("fd351-dang-H", "strict", FIND_DANG, "", "", ["-H", "dang"]),
    ("fd352-dang-L", "strict", FIND_DANG, "", "", ["-L", "dang"]),
    ("fd353-L-dang-type-l", "strict", FIND_DANG, "", "", ["-L", ".", "-type", "l"]),
    ("fd354-dang-printf-Y", "strict", FIND_DANG, "", "", ["dang", "-printf", "%y %Y\\n"]),
    ("fd355-dang-delete", "strict", FIND_DANG, "", "", ["dang", "-delete", "-print"]),
    # ---- 4.9 oracle probe pins (find lane review, probes P1-P15) ----
    ("fd356-path-matches-root", "strict", FIND_FX, "", "", ["t", "-maxdepth", "0", "-path", "t"]),
    ("fd357-iname-bracket-casefold", "strict", "mkdir q; : > q/ABC", "", "",
     ["q", "-iname", "[a-c]*"]),
    ("fd358-perm-minus-000", "strict", FIND_FX, "", "", ["t", "-maxdepth", "0", "-perm", "-000"]),
    ("fd359-ok-uppercase-Y", "strict", FIND_FX, "", "Y", ["t/e", "-ok", "echo", "hi", "{}", ";"]),
    ("fd360-exec-plus-no-match", "strict", FIND_FX, "", "",
     ["t", "-name", "nope", "-exec", "echo", "B", "{}", "+"]),
    ("fd361-multi-root-quit", "strict", "mkdir -p r1 r2", "", "",
     ["r1", "r2", "-name", "nope", "-o", "-print", "-quit"]),
    # fd362 (-fprint /dev/stdout) was probed and DROPPED: the gate host's
    # niubash-family bash rewrites the literal '/dev/stdout' operand to
    # CONOUT$ in native-child argv (MSYS_NO_PATHCONV ineffective, measured
    # 2026-11-14), so the driver's open_file /dev/stdout spelling match
    # never fires through this transport and the write lands on the
    # console. GNU-comparable only via a unit test or the posix-mode
    # PowerShell transport; the find-side special-case itself is correct.
    ("fd363-type-multi-letters-link", "sorted", FIND_JX, "", "", ["t", "-type", "l,f"]),
]


# ls — GNU coreutils 9.4 oracle (src/ls.c). Modes:
#   strict = byte-equal stdout + rc vs WSL GNU 9.4
#   exit   = rc must match GNU, output is platform-bound
#   win    = Windows value model diverges by design; Rust-vs-C++ status only
# Probed against WSL /usr/bin/ls 9.4 (wave WP-J probes):
#   - argmatch errors (--sort/--color/--time/--format/...) exit 1,
#     getopt-level errors exit 2, inaccessible operand exits 2.
#   - sort_none (-U/--sort=none/-f) returns before sorting: -r and
#     --group-directories-first are inert (ls.c:4436-4438).
#   - GNU pads -i/-s prefixes to a field width; the 1.x C++ does not —
#     GNU is the oracle, so -i/-s/long-format rows are win/exit mode.
#   - The harness leaves run.sh inside each Windows scratch dir, so every
#     listing operand is a populated subdir `f` (the GNU scratch is clean).
FIX = "mkdir -p f/d1 f/sub; printf 'x' > f/a.txt; printf 'yy' > f/b.txt; printf 'z' > f/d1/f1; printf 'w' > f/sub/g1; printf 'q' > f/.hid; printf 's' > 'f/sp ace.txt'; printf t > f/it\\'s.txt"
SORTF = "mkdir f; printf 'x' > f/x1; printf 'xx' > f/x10; printf 'xxx' > f/x2; mkdir f/m1; printf 'z' > f/m1/z"
MTIMES = ("mkdir f; printf 'x' > f/n1; printf 'y' > f/n2; printf 'z' > f/n3; "
          "touch -d @1577836800 f/n1; touch -d @1577836900 f/n2; "
          "touch -d @1577837000 f/n3")
EXTF = "mkdir f; printf a > f/f.c; printf b > f/f.h; printf c > f/noext; printf d > f/f.py; printf e > f/g.c"
ls_rows = [
    # ---- basic listing / hidden filtering (ls.c:3527-3558 filter rules)
    ("ls01-default", "strict", FIX, "", "", ["f"]),
    ("ls02-all", "strict", FIX, "", "", ["-a", "f"]),
    ("ls03-almost-all", "strict", FIX, "", "", ["-A", "f"]),
    ("ls04-1col", "strict", FIX, "", "", ["-1", "f"]),
    ("ls05-multi-dir", "strict", FIX, "", "", ["f/d1", "f/a.txt"]),
    ("ls06-dirs-first", "strict", FIX, "", "",
     ["--group-directories-first", "f"]),
    ("ls07-two-dir-ops", "strict", FIX, "", "", ["f/d1", "f/sub"]),
    ("ls08-dir-op", "strict", FIX, "", "", ["f/d1"]),
    ("ls09-file-op", "strict", FIX, "", "", ["f/a.txt"]),
    ("ls10-d-dir", "strict", FIX, "", "", ["-d", "f/d1"]),
    ("ls11-d-star", "win", FIX, "", "", ["-d", "*"]),
    ("ls12-empty-dir", "strict", "mkdir e", "", "", ["e"]),
    ("ls13-nested-sort", "strict", FIX, "", "", ["f/d1"]),
    # ---- quoting / escaping (quotearg.c)
    ("ls20-Q", "strict", FIX, "", "", ["-Q", "f"]),
    ("ls21-Q-1", "strict", FIX, "", "", ["-Q1", "f"]),
    ("ls22-b", "strict", FIX, "", "", ["-b", "f"]),
    ("ls23-N", "strict", FIX, "", "", ["-N", "f"]),
    ("ls24-q", "strict", FIX, "", "", ["-q", "f"]),
    ("ls25-qs-literal", "strict", FIX, "", "",
     ["--quoting-style=literal", "f"]),
    ("ls26-qs-shell", "strict", FIX, "", "",
     ["--quoting-style=shell", "f"]),
    ("ls27-qs-shell-always", "strict", FIX, "", "",
     ["--quoting-style=shell-always", "f"]),
    ("ls28-qs-shell-escape", "strict", FIX, "", "",
     ["--quoting-style=shell-escape", "f"]),
    ("ls29-qs-shell-escape-always", "strict", FIX, "", "",
     ["--quoting-style=shell-escape-always", "f"]),
    ("ls30-qs-c", "strict", FIX, "", "", ["--quoting-style=c", "f"]),
    ("ls31-qs-c-maybe", "strict", FIX, "", "",
     ["--quoting-style=c-maybe", "f"]),
    ("ls32-qs-escape", "strict", FIX, "", "",
     ["--quoting-style=escape", "f"]),
    ("ls33-qs-locale", "strict", FIX, "", "",
     ["--quoting-style=locale", "f"]),
    ("ls34-qs-locale-alias", "strict", FIX, "", "",
     ["--quoting-style=locale-always", "f"]),
    ("ls35-qs-clocale", "strict", FIX, "", "",
     ["--quoting-style=clocale", "f"]),
    ("ls36-qs-env", "strict", FIX, "QUOTING_STYLE=literal", "", ["f"]),
    ("ls37-qs-env-override", "strict", FIX, "QUOTING_STYLE=literal", "",
     ["-Q", "f"]),
    ("ls38-quote-name-m", "strict", FIX, "", "", ["-Qm", "f"]),
    ("ls39-NQ-order", "strict", FIX, "", "", ["-NQ", "f"]),
    ("ls40-QN-order", "strict", FIX, "", "", ["-QN", "f"]),
    # ---- sorting (ls.c:4160-4440 sort_files)
    ("ls50-r", "strict", SORTF, "", "", ["-r", "f"]),
    ("ls51-t", "strict", MTIMES, "TZ=UTC", "", ["-t", "f"]),
    ("ls52-rt", "strict", MTIMES, "TZ=UTC", "", ["-rt", "f"]),
    ("ls53-S", "strict", MTIMES, "", "", ["-S", "f"]),
    ("ls54-rS", "strict", MTIMES, "", "", ["-rS", "f"]),
    ("ls55-v", "strict", SORTF, "", "", ["-v", "f"]),
    ("ls56-X", "strict", EXTF, "", "", ["-X", "f"]),
    ("ls57-U", "win", FIX, "", "", ["-U", "f"]),
    ("ls58-Ur-inert", "win", SORTF, "", "", ["-Ur", "f"]),
    ("ls59-sort-none", "win", SORTF, "", "", ["--sort=none", "f"]),
    ("ls60-sort-time", "strict", MTIMES, "TZ=UTC", "",
     ["--sort=time", "f"]),
    ("ls61-sort-size", "strict", MTIMES, "", "", ["--sort=size", "f"]),
    ("ls62-sort-version", "strict", SORTF, "", "",
     ["--sort=version", "f"]),
    ("ls63-sort-extension", "strict", EXTF, "", "",
     ["--sort=extension", "f"]),
    ("ls64-sort-width", "strict", FIX, "", "", ["--sort=width", "f"]),
    ("ls65-f-unsorted-all", "win", FIX, "", "", ["-f", "f"]),
    ("ls66-sort-prefix-s", "strict", MTIMES, "", "",
     ["--sort=s", "f"]),
    # ---- formats (ls.c:1902 format_word / print_with_separator)
    ("ls70-C", "strict", FIX, "", "", ["-C", "f"]),
    ("ls71-x", "strict", FIX, "", "", ["-x", "f"]),
    ("ls72-m", "strict", FIX, "", "", ["-m", "f"]),
    ("ls73-format-long", "exit", FIX, "", "", ["--format=long", "f"]),
    ("ls74-format-verbose", "exit", FIX, "", "",
     ["--format=verbose", "f"]),
    ("ls75-format-single", "strict", FIX, "", "",
     ["--format=single-column", "f"]),
    ("ls76-format-commas", "strict", FIX, "", "",
     ["--format=commas", "f"]),
    ("ls77-format-across", "strict", FIX, "", "",
     ["--format=across", "f"]),
    ("ls78-format-horizontal", "strict", FIX, "", "",
     ["--format=horizontal", "f"]),
    ("ls79-format-vertical", "strict", FIX, "", "",
     ["--format=vertical", "f"]),
    ("ls80-mixed-file-dir", "strict", FIX, "", "",
     ["f/b.txt", "f/d1", "f/a.txt"]),
    ("ls81-w24", "strict", FIX, "", "", ["-w", "24", "-C", "f"]),
    ("ls82-w0", "strict", FIX, "", "", ["-w", "0", "-C", "f"]),
    ("ls83-1C-conflict", "strict", FIX, "", "", ["-C1", "f"]),
    ("ls84-1x-conflict", "strict", FIX, "", "", ["-1x", "f"]),
    # ---- recursion
    ("ls90-R", "strict", FIX, "", "", ["-R", "f"]),
    ("ls91-R-d", "strict", FIX, "", "", ["-Rd", "f/d1"]),
    ("ls92-R-nodot-rec", "strict",
     FIX + "; mkdir f/d1/.hidden", "", "", ["-Ra", "f"]),
    ("ls93-R-multi", "strict", FIX, "", "", ["-R", "f/d1", "f/sub"]),
    ("ls94-R-deep", "strict",
     "mkdir -p p/q/r; printf a > p/a; printf b > p/q/b; printf c > p/q/r/c",
     "", "", ["-R", "p"]),
    # ---- indicators / classify
    ("ls100-p", "strict", FIX, "", "", ["-p", "f"]),
    ("ls101-file-type", "strict", FIX, "", "", ["--file-type", "f"]),
    ("ls102-ind-slash", "strict", FIX, "", "",
     ["--indicator-style=slash", "f"]),
    ("ls103-ind-none", "strict", FIX, "", "",
     ["--indicator-style=none", "f"]),
    ("ls104-F-dirs", "strict",
     "mkdir -p dd/sub; printf a > dd/plain", "", "", ["-F", "dd"]),
    ("ls105-classify-file", "strict",
     "mkdir -p dd/sub; printf a > dd/plain", "", "",
     ["--classify=file", "dd"]),
    ("ls106-ind-exe", "win",
     "mkdir f; printf a > f/plain; printf a > f/x.exe; mkdir f/dd", "",
     "", ["-F", "f"]),
    # ---- sizes / inode / blocks (platform-bound -> win/exit)
    ("ls110-s", "win", FIX, "", "", ["-s", "f"]),
    ("ls111-sh", "win", FIX, "", "", ["-sh", "f"]),
    ("ls112-s-si", "win", FIX, "", "", ["-s", "--si", "f"]),
    ("ls113-sk", "win", FIX, "", "", ["-sk", "f"]),
    ("ls114-i", "win", FIX, "", "", ["-i", "f"]),
    ("ls115-l", "win", FIX, "", "", ["-l", "f"]),
    ("ls116-lh", "win", FIX, "", "", ["-lh", "f"]),
    ("ls117-l-si", "win", FIX, "", "", ["-l", "--si", "f"]),
    ("ls118-lk", "win", FIX, "", "", ["-lk", "f"]),
    ("ls119-n", "win", FIX, "", "", ["-n", "f"]),
    ("ls120-g", "win", FIX, "", "", ["-g", "f"]),
    ("ls121-o", "win", FIX, "", "", ["-o", "f"]),
    ("ls122-G", "win", FIX, "", "", ["-G", "f"]),
    ("ls123-lZ", "exit", FIX, "", "", ["-lZ", "f"]),
    ("ls124-Z", "exit", FIX, "", "", ["-Z", "f"]),
    ("ls125-l-author", "win", FIX, "", "", ["-l", "--author", "f"]),
    ("ls126-l-time-style-long-iso", "exit", MTIMES, "TZ=UTC", "",
     ["-l", "--time-style=long-iso", "f"]),
    ("ls127-l-time-style-iso", "exit", MTIMES, "TZ=UTC", "",
     ["-l", "--time-style=iso", "f"]),
    ("ls128-l-full-time", "exit", MTIMES, "TZ=UTC", "",
     ["--full-time", "f"]),
    ("ls129-l-time-style-plus", "exit", MTIMES, "TZ=UTC", "",
     ["-l", "--time-style=+%Y", "f"]),
    ("ls130-total-empty", "win", "mkdir e", "", "", ["-l", "e"]),
    # ---- zero / dired / hyperlinks / colors
    ("ls140-zero", "strict", FIX, "", "", ["--zero", "f"]),
    ("ls141-zero-1", "strict", FIX, "", "", ["-1", "--zero", "f"]),
    ("ls142-dired-noop", "strict", FIX, "", "", ["-D", "f"]),
    ("ls143-dired-l", "win", FIX, "", "", ["-lD", "f"]),
    ("ls144-hyperlink-never", "strict", FIX, "", "",
     ["--hyperlink=never", "f"]),
    ("ls145-color-never", "strict", FIX, "", "",
     ["--color=never", "f"]),
    ("ls146-color-always", "win", FIX, "", "",
     ["--color=always", "f"]),
    ("ls147-color-auto", "strict", FIX, "", "", ["--color=auto", "f"]),
    ("ls148-color-lscolors", "win", FIX,
     "LS_COLORS=di=01;31", "", ["--color=always", "f"]),
    # ---- hide/ignore patterns
    ("ls150-ignore", "strict", FIX, "", "", ["-I", "*.txt", "f"]),
    ("ls151-hide", "strict", FIX, "", "", ["--hide=*.txt", "f"]),
    ("ls152-hide-a", "strict", FIX, "", "",
     ["--hide=*.txt", "-a", "f"]),
    ("ls153-ignore-backups", "strict",
     FIX + "; printf b > f/file~", "", "", ["-B", "f"]),
    # ---- time selection
    ("ls160-u", "win", MTIMES, "TZ=UTC", "", ["-u", "f"]),
    ("ls161-c", "win", MTIMES, "TZ=UTC", "", ["-c", "f"]),
    ("ls162-ut", "win", MTIMES, "TZ=UTC", "", ["-ut", "f"]),
    ("ls163-time-atime", "win", MTIMES, "TZ=UTC", "",
     ["--time=atime", "f"]),
    ("ls164-time-birth", "exit", MTIMES, "TZ=UTC", "",
     ["--time=birth", "f"]),
    # ---- errors / option validation (argmatch rc1, getopt rc2)
    ("ls170-missing", "strict", FIX, "", "", ["nosuch"]),
    ("ls171-missing-mixed", "strict", FIX, "", "",
     ["nosuch", "f/a.txt"]),
    ("ls172-missing-two", "strict", FIX, "", "",
     ["nosuch1", "nosuch2"]),
    ("ls173-empty-op", "strict", FIX, "", "", [""]),
    ("ls174-sort-bogus", "strict", FIX, "", "",
     ["--sort=bogus"]),
    ("ls175-sort-ambig", "strict", FIX, "", "",
     ["--sort=e", "f"]),
    ("ls176-sort-name-invalid", "strict", FIX, "", "",
     ["--sort=name"]),
    ("ls177-format-bogus", "strict", FIX, "", "",
     ["--format=bogus"]),
    ("ls178-color-bogus", "strict", FIX, "", "",
     ["--color=bogus"]),
    ("ls179-time-bogus", "strict", FIX, "", "",
     ["--time=bogus"]),
    ("ls180-time-style-bogus", "strict", FIX, "", "",
     ["-l", "--time-style=bogus"]),
    ("ls181-qs-bogus", "strict", FIX, "", "",
     ["--quoting-style=bogus"]),
    ("ls182-indicator-bogus", "strict", FIX, "", "",
     ["--indicator-style=bogus"]),
    ("ls183-hyperlink-bogus", "strict", FIX, "", "",
     ["--hyperlink=bogus"]),
    ("ls184-block-size-bogus", "strict", FIX, "", "",
     ["-l", "--block-size=bogus"]),
    ("ls185-bad-long-opt", "strict", FIX, "", "",
     ["--nosuchopt"]),
    ("ls186-bad-short-opt", "strict", FIX, "", "", ["-j"]),
    ("ls187-w-bogus", "strict", FIX, "", "", ["-w", "abc"]),
    ("ls188-T-bogus", "strict", FIX, "", "", ["-T", "abc"]),
    ("ls189-sort-needs-arg", "strict", FIX, "", "", ["--sort"]),
    ("ls190-double-dash", "strict", FIX, "", "", ["--", "f/a.txt"]),
    ("ls191-dashdash-missing", "strict", FIX, "", "",
     ["--", "-nosuch"]),
    # ---- help / version (byte-equal vs GNU 9.4)
    ("ls195-help", "strict", "", "", "", ["--help"]),
    ("ls196-version", "strict", "", "", "", ["--version"]),
    # ---- misc GNU behaviors
    ("ls200-slash-op", "strict", FIX, "", "", ["f/d1/"]),
    ("ls201-dot-op", "strict", FIX, "", "", ["f/."]),
    ("ls202-C-nonl", "strict",
     "mkdir f; printf a > 'f/a b'; printf b > 'f/c d'", "", "",
     ["-C", "f"]),
    ("ls203-x-order", "strict",
     "mkdir f; printf a > f/1; printf b > f/2; printf c > f/3; "
     "printf d > f/4; printf e > f/5; printf g > f/6; printf h > f/7; "
     "printf i > f/8; printf j > f/9; printf k > f/10",
     "", "", ["-x", "-w", "20", "f"]),
    ("ls204-m-long-names", "strict",
     "mkdir f; printf a > f/aaaaaaaaaaaaaaaaaaaa; "
     "printf b > f/bbbbbbbbbbbbbbbbbbbb; printf c > f/cccccccccccccccccccc; "
     "printf d > f/dddddddddddddddddddd; printf e > f/eeeeeeeeeeeeeeeeeeee",
     "", "", ["-m", "f"]),
]

# ----------------------------------------------------------------------
# mv gate cases (rust2 mv lane, WP-J; oracle: WSL coreutils 9.4
# 9.4-3ubuntu6.2, LC_ALL=C.UTF-8, probed 2026-11-14 via
# rust2/target/probe/mv-probe*.sh).
#
# Row coverage map:
#   mv01-mv11   basics: rename, -v, into-dir, multi, dir moves, trailing /
#   mv12-mv52   operand grammar + diagnostics (target dir, -T, #1649
#               refusal, same-file, into-itself, slash rules, empty
#               operands, option errors, argmatch, --backup/-n conflict)
#   mv53-mv65   grammar leftovers (dot/dotdot operands, missing args,
#               -t precedence)
#   mv66-mv100  -i/-f/-n last-wins, -u/--update family, --debug "skipped"
#   mv101-mv113 backups: -b/--backup/-S, numbered/existing, dir backups,
#               source-is-backup refusal
#   mv114-mv118 just-created collision, duplicate sources, misc errors
#   mv119-mv134 --no-copy/--debug/-Z/--context, dashdash, permuted
#               options, abbreviations, slash spellings, case rename
#   mv135-mv145 links (junctions / WSL LX), dir-into-dir, collisions
#
# Junction rows use the cp-lane conditional (GNU `ln -s`, exe sides
# `cmd /c mklink /J`); LX rows use `wsl.exe ln -s` for a DrvFs reparse.
# ----------------------------------------------------------------------

MV_JX = ("mkdir real; printf A > real/f; if [ \"$(uname -s)\" = Linux ]; "
         "then ln -s real l; else cmd /c mklink /J l real; fi")
MV_LX = ("printf A > a; if [ \"$(uname -s)\" = Linux ]; then ln -s a l; "
         "else wsl.exe ln -s a l; fi")

mv_rows = [
    # ---- basics ----
    ("mv01-basic", "strict", "printf A > a", "", "", ["a", "b"]),
    ("mv02-rename-v", "strict", "printf A > a", "", "", ["-v", "a", "b"]),
    ("mv03-into-dir", "strict", "printf A > a; mkdir d", "", "", ["a", "d"]),
    ("mv04-into-dir-v", "strict", "printf A > a; mkdir d", "", "", ["-v", "a", "d"]),
    ("mv05-multi-into-dir", "strict", "printf A > a; printf B > b; mkdir d", "", "",
     ["a", "b", "d"]),
    ("mv06-multi-verbose", "strict", "printf A > a; printf B > b; mkdir d", "", "",
     ["-v", "a", "b", "d"]),
    ("mv07-dir-rename-v", "strict", "mkdir s", "", "", ["-v", "s", "t"]),
    ("mv08-dir-into-dir", "strict", "mkdir s t", "", "", ["s", "t"]),
    ("mv09-dir-src-slash", "strict", "mkdir d", "", "", ["d/", "e"]),
    ("mv10-dir-src-slash-into", "strict", "mkdir d t", "", "", ["d/", "t"]),
    ("mv11-dst-slash-dir", "strict", "mkdir s t", "", "", ["s", "t/"]),
    # ---- operand grammar + diagnostics ----
    ("mv12-missing-src", "strict", "", "", "", ["nosuch", "out"]),
    ("mv13-missing-src-multi", "strict", "printf A > a", "", "", ["a", "nosuch", "out"]),
    ("mv14-one-operand", "strict", "printf A > a", "", "", ["a"]),
    ("mv15-zero-operand", "strict", "", "", "", []),
    ("mv16-three-ops-dst-file", "strict",
     "printf A > a; printf B > b; printf C > c", "", "", ["a", "b", "c"]),
    ("mv17-three-ops-dst-missing", "strict", "printf A > a; printf B > b", "", "",
     ["a", "b", "nodir"]),
    ("mv18-t-ok", "strict", "printf A > a; mkdir d", "", "", ["-t", "d", "a"]),
    ("mv19-t-missing", "strict", "printf A > a", "", "", ["-t", "nodir", "a"]),
    ("mv20-t-nondir", "strict", "printf A > a; printf B > b", "", "", ["-t", "b", "a"]),
    ("mv21-t-twice", "strict", "printf A > a; mkdir d e", "", "", ["-t", "d", "-t", "e", "a"]),
    ("mv22-t-no-src", "strict", "mkdir d", "", "", ["-t", "d"]),
    ("mv23-t-and-T", "strict", "printf A > a; mkdir d", "", "", ["-t", "d", "-T", "a"]),
    ("mv24-T-create", "strict", "printf A > a", "", "", ["-T", "a", "b"]),
    ("mv25-T-three-ops", "strict", "printf A > a; printf B > b; mkdir d", "", "",
     ["-T", "a", "b", "d"]),
    ("mv26-T-file-onto-dir", "strict", "printf A > a; mkdir d", "", "", ["-T", "a", "d"]),
    ("mv27-T-dir-onto-emptydir", "strict", "mkdir s t", "", "", ["-T", "s", "t"]),
    ("mv28-T-dir-onto-fulldir", "strict", "mkdir s t; printf X > t/f", "", "",
     ["-T", "s", "t"]),
    ("mv29-dir-onto-file-1649", "strict", "mkdir d; printf A > f", "", "", ["d", "f"]),
    ("mv30-dir-onto-file-v", "strict", "mkdir d; printf A > f", "", "", ["-v", "d", "f"]),
    ("mv31-dir-onto-file-b", "strict", "mkdir d; printf A > f", "", "", ["-b", "d", "f"]),
    ("mv32-same-file", "strict", "printf A > a", "", "", ["a", "a"]),
    ("mv33-same-file-dot", "strict", "printf A > a", "", "", ["a", "./a"]),
    ("mv34-hardlink-pair", "strict", "printf A > a; ln a b", "", "", ["a", "b"]),
    ("mv35-dir-same", "strict", "mkdir d", "", "", ["d", "d"]),
    ("mv36-dir-into-self", "strict", "mkdir s", "", "", ["s", "s/sub"]),
    ("mv37-dir-into-self-slash", "strict", "mkdir s", "", "", ["s", "s/"]),
    ("mv38-src-slash-file", "strict", "printf A > a", "", "", ["a/", "b"]),
    ("mv39-dst-slash-on-file", "strict", "mkdir d; printf A > f", "", "", ["d", "f/"]),
    ("mv40-dst-slash-missing", "strict", "printf A > a", "", "", ["a", "nodir/"]),
    ("mv41-strip-file", "strict", "printf A > a", "", "",
     ["--strip-trailing-slashes", "a/", "b"]),
    ("mv42-strip-file-existing", "strict", "printf A > a; printf B > b", "", "",
     ["--strip-trailing-slashes", "a/", "b"]),
    ("mv43-strip-dst-slash", "strict", "printf A > a", "", "",
     ["--strip-trailing-slashes", "a", "nodir/"]),
    ("mv44-strip-multi", "strict", "mkdir s; mkdir d", "", "",
     ["--strip-trailing-slashes", "s/", "d"]),
    ("mv45-strip-t-slash", "strict", "printf A > a; mkdir d", "", "",
     ["--strip-trailing-slashes", "-t", "d", "a/"]),
    ("mv46-empty-src", "strict", "", "", "", ["@EMPTY@", "b"]),
    ("mv47-empty-dst", "strict", "printf A > a", "", "", ["a", "@EMPTY@"]),
    ("mv48-unknown-long", "strict", "printf A > a", "", "", ["--bogus", "a", "b"]),
    ("mv49-unknown-short", "strict", "printf A > a", "", "", ["-Y", "a", "b"]),
    ("mv50-t-missing-arg", "strict", "", "", "", ["-t"]),
    ("mv51-S-missing-arg", "strict", "", "", "", ["-S"]),
    ("mv52-suffix-missing-arg", "strict", "", "", "", ["--suffix"]),
    ("mv53-update-bogus", "strict", "printf A > a", "", "", ["--update=bogus", "a", "b"]),
    ("mv54-update-empty", "strict", "printf A > a", "", "", ["--update=", "a", "b"]),
    ("mv55-backup-bogus", "strict", "printf A > a", "", "", ["--backup=bogus", "a", "b"]),
    ("mv56-backup-n-ambig", "strict", "printf A > a", "", "", ["--backup=n", "a", "b"]),
    ("mv57-b-then-n", "strict", "printf A > a; printf B > b", "", "", ["-b", "-n", "a", "b"]),
    ("mv58-n-then-b", "strict", "printf A > a; printf B > b", "", "", ["-n", "-b", "a", "b"]),
    ("mv59-exchange", "strict", "printf A > a; printf B > b", "", "",
     ["--exchange", "a", "b"]),
    ("mv60-dot-src", "strict", "mkdir sub", "", "", [".", "x"]),
    ("mv61-dir-onto-dot", "strict", "mkdir s", "", "", ["s", "."]),
    ("mv62-empty-dst-dir", "strict", "mkdir d", "", "", ["d", "@EMPTY@"]),
    ("mv63-T-one-operand", "strict", "printf A > a", "", "", ["-T", "a"]),
    ("mv64-target-empty", "strict", "printf A > a", "", "",
     ["--target-directory=", "a"]),
    ("mv65-t-nodir-nosrc", "strict", "", "", "", ["-t", "nodir"]),
    # ---- -i/-f/-n last-wins, -u/--update, --debug ----
    ("mv66-i-no", "strict", "printf A > a; printf B > b", "", "n", ["-i", "a", "b"]),
    ("mv67-i-yes", "strict", "printf A > a; printf B > b", "", "y", ["-i", "a", "b"]),
    ("mv68-i-eof", "strict", "printf A > a; printf B > b", "", "", ["-i", "a", "b"]),
    ("mv69-i-fresh", "strict", "printf A > a", "", "", ["-i", "a", "b"]),
    ("mv70-i-then-f", "strict", "printf A > a; printf B > b", "", "n", ["-i", "-f", "a", "b"]),
    ("mv71-f-then-i", "strict", "printf A > a; printf B > b", "", "n", ["-f", "-i", "a", "b"]),
    ("mv72-i-dir-onto-file-n", "strict", "mkdir d; printf A > f", "", "n", ["-i", "d", "f"]),
    ("mv73-i-dir-onto-file-y", "strict", "mkdir d; printf A > f", "", "y", ["-i", "d", "f"]),
    ("mv74-n-existing", "strict", "printf A > a; printf B > b", "", "", ["-n", "a", "b"]),
    ("mv75-n-new", "strict", "printf A > a", "", "", ["-n", "a", "c"]),
    ("mv76-n-then-i", "strict", "printf A > a; printf B > b", "", "n", ["-n", "-i", "a", "b"]),
    ("mv77-i-then-n", "strict", "printf A > a; printf B > b", "", "y", ["-i", "-n", "a", "b"]),
    ("mv78-n-then-f", "strict", "printf A > a; printf B > b", "", "", ["-n", "-f", "a", "b"]),
    ("mv79-f-then-n", "strict", "printf A > a; printf B > b", "", "", ["-f", "-n", "a", "b"]),
    ("mv80-n-dir-onto-file", "strict", "mkdir d; printf A > f", "", "", ["-n", "d", "f"]),
    ("mv81-nT-file-onto-dir", "strict", "printf A > a; mkdir d", "", "", ["-nT", "a", "d"]),
    ("mv82-u-skip", "strict",
     "printf A > a; printf B > b; touch -t 202001010000 a; touch -t 202101010000 b",
     "", "", ["-uv", "a", "b"]),
    ("mv83-u-move-v", "strict",
     "printf A > a; printf B > b; touch -t 202201010000 a; touch -t 202101010000 b",
     "", "", ["-uv", "a", "b"]),
    ("mv84-u-equal", "strict",
     "printf A > a; printf B > b; touch -t 202001010000 a b", "", "", ["-uv", "a", "b"]),
    ("mv85-u-new-dst", "strict", "printf A > a", "", "", ["-u", "a", "b"]),
    ("mv86-update-none", "strict", "printf A > a; printf B > b", "", "",
     ["--update=none", "a", "b"]),
    ("mv87-update-none-v", "strict", "printf A > a; printf B > b", "", "",
     ["-v", "--update=none", "a", "b"]),
    ("mv88-update-all", "strict", "printf A > a; printf B > b", "", "",
     ["--update=all", "a", "b"]),
    ("mv89-update-older", "strict",
     "printf A > a; printf B > b; touch -t 202001010000 a; touch -t 202101010000 b",
     "", "", ["--update=older", "a", "b"]),
    ("mv90-n-then-update-all", "strict", "printf A > a; printf B > b", "", "",
     ["-nv", "--update=all", "a", "b"]),
    ("mv91-n-then-update-bogus", "strict", "printf A > a; printf B > b", "", "",
     ["-n", "--update=bogus", "a", "b"]),
    ("mv92-u-then-n", "strict", "printf A > a; printf B > b", "", "", ["-u", "-n", "a", "b"]),
    ("mv93-n-then-u", "strict", "printf A > a; printf B > b", "", "", ["-n", "-u", "a", "b"]),
    ("mv94-i-then-update-all", "strict", "printf A > a; printf B > b", "", "",
     ["-i", "--update=all", "a", "b"]),
    ("mv95-update-all-then-i", "strict", "printf A > a; printf B > b", "", "n",
     ["--update=all", "-i", "a", "b"]),
    ("mv96-debug-update-none", "strict", "printf A > a; printf B > b", "", "",
     ["--debug", "--update=none", "a", "b"]),
    ("mv97-debug-u-skip", "strict",
     "printf A > a; printf B > b; touch -t 202001010000 a; touch -t 202101010000 b",
     "", "", ["--debug", "-u", "a", "b"]),
    ("mv98-debug-n", "strict", "printf A > a; printf B > b", "", "", ["--debug", "-n", "a", "b"]),
    ("mv99-iu-dst-newer", "strict",
     "printf A > a; printf B > b; touch -t 202001010000 a; touch -t 202101010000 b",
     "", "y", ["-iu", "a", "b"]),
    ("mv100-iu-src-newer-n", "strict",
     "printf A > a; printf B > b; touch -t 202201010000 a; touch -t 202101010000 b",
     "", "n", ["-iu", "a", "b"]),
    # ---- backups ----
    ("mv101-b-simple", "strict", "printf A > a; printf B > b", "", "", ["-b", "a", "b"]),
    ("mv102-b-verbose", "strict", "printf A > a; printf B > b", "", "", ["-vb", "a", "b"]),
    ("mv103-b-into-dir", "strict", "printf A > a; mkdir d; printf B > d/a", "", "",
     ["-bv", "a", "d"]),
    ("mv104-backup-numbered", "strict", "printf A > a; printf B > b", "", "",
     ["--backup=numbered", "a", "b"]),
    ("mv105-backup-existing", "strict", "printf A > a; printf B > b", "", "",
     ["--backup=existing", "a", "b"]),
    ("mv106-backup-bare", "strict", "printf A > a; printf B > b", "", "",
     ["--backup", "a", "b"]),
    ("mv107-backup-off", "strict", "printf A > a; printf B > b", "", "",
     ["--backup=off", "a", "b"]),
    ("mv108-S-alone", "strict", "printf A > a; printf B > b", "", "",
     ["-S", ".bak", "a", "b"]),
    ("mv109-b-S-suffix", "strict", "printf A > a; printf B > b", "", "",
     ["-b", "-S", ".bak", "a", "b"]),
    ("mv110-S-then-b-numbered", "strict", "printf A > a; printf B > b", "", "",
     ["-S", ".bak", "--backup=numbered", "a", "b"]),
    ("mv111-S-empty", "strict", "printf A > a; printf B > b", "", "",
     ["-S", "@EMPTY@", "-b", "a", "b"]),
    ("mv112-bT-file-onto-dir", "strict", "printf A > a; mkdir d", "", "",
     ["-bT", "a", "d"]),
    ("mv113-b-destroy-source", "strict", "printf A > a; printf B > a~", "", "",
     ["-b", "a~", "a"]),
    # ---- collisions / misc errors ----
    ("mv114-b-a-a", "strict", "printf A > a", "", "", ["-b", "a", "a"]),
    ("mv115-just-created", "strict",
     "mkdir x y c; printf 1 > x/f; printf 2 > y/f", "", "", ["x/f", "y/f", "c"]),
    ("mv116-just-created-v", "strict",
     "mkdir x y c; printf 1 > x/f; printf 2 > y/f", "", "", ["-v", "x/f", "y/f", "c"]),
    ("mv117-src-twice", "strict", "printf A > a; mkdir d", "", "", ["a", "a", "d"]),
    ("mv118-v-a-a", "strict", "printf A > a", "", "", ["-v", "a", "a"]),
    # ---- misc options / spellings ----
    ("mv119-no-copy", "strict", "printf A > a", "", "", ["--no-copy", "a", "b"]),
    ("mv120-debug", "strict", "printf A > a", "", "", ["--debug", "a", "b"]),
    ("mv121-context", "strict", "printf A > a", "", "", ["-Z", "a", "b"]),
    ("mv122-context-long", "strict", "printf A > a", "", "", ["--context", "a", "b"]),
    ("mv123-dashdash", "strict", "printf A > a", "", "", ["--", "a", "b"]),
    ("mv124-dash-operand", "strict", "printf A > ./-x", "", "", ["--", "-x", "out"]),
    ("mv125-permuted-v", "strict", "printf A > a", "", "", ["a", "b", "-v"]),
    ("mv126-long-abbrev", "strict", "printf A > a", "", "", ["--verb", "a", "b"]),
    ("mv127-update-abbrev", "strict", "printf A > a", "", "", ["--update=o", "a", "b"]),
    ("mv128-t-slash-src", "strict", "mkdir s d", "", "", ["-t", "d", "s/"]),
    ("mv129-t-slash-dst", "strict", "mkdir s d", "", "", ["-t", "d/", "s"]),
    ("mv130-t-dot", "strict", "printf A > a", "", "", ["-t", ".", "a"]),
    ("mv131-vT-dir-empty", "strict", "mkdir s t", "", "", ["-vT", "s", "t"]),
    ("mv132-d-slash-new", "strict", "mkdir d", "", "", ["d", "e/"]),
    ("mv133-case-rename", "strict", "printf A > File.txt", "", "",
     ["File.txt", "file.txt"]),
    ("mv134-a-into-d-slash", "strict", "printf A > a; mkdir d", "", "", ["a", "d/"]),
    # ---- links (junctions on the exe sides) ----
    ("mv135-junction-src", "strict", MV_JX, "", "", ["-v", "l", "out"]),
    ("mv136-junction-onto-target", "strict", MV_JX, "", "", ["real", "l"]),
    ("mv137-junction-into-target", "strict", MV_JX, "", "", ["l", "real"]),
    ("mv138-lx-src", "strict", MV_LX, "", "", ["-v", "l", "out"]),
    ("mv139-lx-onto-referent", "strict", MV_LX, "", "", ["l", "a"]),
    ("mv140-file-onto-lx", "strict", MV_LX, "", "", ["a", "l"]),
    # ---- dir-into-dir variants / collisions ----
    ("mv141-i-dir-into-dir", "strict", "mkdir s t", "", "n", ["-i", "s", "t"]),
    ("mv142-v-dir-into-dir", "strict", "mkdir s t", "", "", ["-v", "s", "t"]),
    ("mv143-u-dir-into-dir", "strict", "mkdir s t; printf A > s/f", "", "", ["-u", "s", "t"]),
    ("mv144-T-d-slash", "strict", "mkdir s t", "", "", ["-T", "s", "t/"]),
    ("mv145-s-double-slash", "strict", "mkdir s t", "", "", ["s//", "t"]),
    ("mv146-colliding-dest", "strict",
     "mkdir a c; printf 1 > a/f; printf 2 > c/f", "", "", ["a/f", "c/f", "a"]),
    ("mv147-t-empty", "strict", "", "", "", ["-t", "@EMPTY@", "a"]),
    ("mv148-readonly-dst", "strict", "printf A > a; printf B > b; chmod 444 b", "",
     "", ["a", "b"]),
    ("mv149-readonly-i-n", "strict", "printf A > a; printf B > b; chmod 444 b", "",
     "n", ["-i", "a", "b"]),
    ("mv150-multi-t-missing-src", "strict", "mkdir d", "", "",
     ["-t", "d", "nosuch", "ok"]),
    # ---- #1764 reland: GNU 9.4 contracts the 12 gtest cases pin ----
    # (WSL coreutils 9.4 probes 2026-11-15; exchange stays literal GNU —
    # 9.4 has no --exchange, see mv59.)
    ("mv151-dir-into-itself", "strict", "mkdir d; printf A > d/f", "", "",
     ["d", "d/sub"]),
    ("mv152-dst-trailslash-missing", "strict", "printf A > a", "", "",
     ["a", "missing/"]),
    ("mv153-dst-trailslash-file", "strict", "printf A > a; printf B > e", "",
     "", ["a", "e/"]),
    ("mv154-interactive-eq-bad", "strict", "printf A > a; printf B > b", "",
     "", ["--interactive=maybe", "a", "b"]),
    ("mv155-interactive-eq-always", "strict", "printf A > a; printf B > b",
     "", "", ["--interactive=always", "a", "b"]),
    ("mv156-wildcard-literal", "strict",
     "printf A > a.txt; printf B > b.txt; mkdir d", "", "", ["*.txt", "d"]),
    ("mv157-empty-dst-file", "strict", "printf A > a", "", "",
     ["a", "@EMPTY@"]),
    ("mv158-empty-src", "strict", "printf A > a", "", "", ["@EMPTY@", "dst"]),
]


# ---------------------------------------------------------------------------
# dd (rust2 port, #1488). GNU coreutils 9.4 oracle. dd writes its DATA to
# stdout and its SUMMARY to stderr; run-gate.sh compares stdout bytes + status
# (stderr is sampled, never gated), so a data row is byte-comparable. The
# operand diagnostics and the summary are stderr, so their rows are `exit`
# (status only). `strict` rows below pin the exact copied bytes.
# ---------------------------------------------------------------------------

dd_rows = [
    # ---- identity copy and block accounting (data through stdout) ----
    ("dd01-copy", "strict", "printf 'abcdefghij' > f", "", "", ["if=f"]),
    ("dd02-bs4", "strict", "printf 'abcdefghij' > f", "", "", ["if=f", "bs=4"]),
    ("dd03-bs4-count1", "strict", "printf 'abcdefghij' > f", "", "",
     ["if=f", "bs=4", "count=1"]),
    ("dd04-bs4-skip1", "strict", "printf 'abcdefghij' > f", "", "",
     ["if=f", "bs=4", "skip=1"]),
    ("dd05-bs4-seek1", "strict", "printf 'abcdefghij' > f", "", "",
     ["if=f", "bs=4", "seek=1"]),
    ("dd06-ibs-obs", "strict", "printf 'abcdefghij' > f", "", "",
     ["if=f", "ibs=4", "obs=6"]),
    ("dd07-count-bytes", "strict", "printf 'abcdefghij' > f", "", "",
     ["if=f", "bs=4", "count=4B"]),
    ("dd08-status-none", "strict", "printf 'DATA' > f", "", "",
     ["if=f", "status=none"]),
    ("dd09-empty-input", "strict", ": > f", "", "", ["if=f", "status=none"]),
    # ---- stdin is the copy source when if= is absent ----
    ("dd10-stdin", "strict", "", "", "hello", []),
    ("dd11-stdin-bs", "strict", "", "", "abcdef", ["bs=2"]),
    ("dd12-stdin-count", "strict", "", "", "abcdef", ["bs=2", "count=2"]),
    # ---- conversions (data only, status=none keeps stderr empty) ----
    ("dd13-lcase", "strict", "printf 'AbC DeF\\n' > f", "", "",
     ["if=f", "conv=lcase", "status=none"]),
    ("dd14-ucase", "strict", "printf 'AbC DeF\\n' > f", "", "",
     ["if=f", "conv=ucase", "status=none"]),
    ("dd15-swab-even", "strict", "printf 'abcdef' > f", "", "",
     ["if=f", "conv=swab", "status=none"]),
    ("dd16-swab-odd", "strict", "printf 'abcde' > f", "", "",
     ["if=f", "conv=swab", "status=none"]),
    ("dd17-block", "strict", "printf 'ab\\ncdef\\ngh' > f", "", "",
     ["if=f", "conv=block", "cbs=4", "status=none"]),
    ("dd18-unblock", "strict", "printf 'abcd  efgh  ' > f", "", "",
     ["if=f", "conv=unblock", "cbs=4", "status=none"]),
    ("dd19-ascii", "strict", "printf 'ABC\\n' > f", "", "",
     ["if=f", "conv=ascii", "status=none"]),
    ("dd20-sync", "strict", "printf 'abc' > f", "", "",
     ["if=f", "ibs=2", "conv=sync", "status=none"]),
    ("dd21-notrunc", "win", "printf '0123456789' > f; printf 'XXXX' > g", "", "",
     ["if=g", "of=f", "conv=notrunc", "status=none"]),
    # ---- /dev/zero and /dev/null operands ----
    ("dd22-dev-zero", "strict", "", "", "", ["if=/dev/zero", "bs=4", "count=2"]),
    ("dd23-dev-null", "strict", "", "", "", ["if=/dev/null", "status=none"]),
    # ---- to a named file the DATA is not on stdout, so only rc is gated ----
    ("dd24-of-file", "win", "printf 'hello' > f", "", "",
     ["if=f", "of=out", "status=none"]),
    # ---- error shapes: status only (the diagnostic is stderr) ----
    ("dd25-bad-operand", "exit", "", "", "", ["foo=bar"]),
    ("dd26-bs-invalid", "exit", "", "", "", ["bs=x"]),
    ("dd27-count-negative", "exit", "", "", "", ["count=-1"]),
    ("dd28-conv-bogus", "exit", "", "", "", ["conv=bogus"]),
    ("dd29-status-bogus", "exit", "", "", "", ["status=bogus"]),
    ("dd30-missing-input", "exit", "", "", "", ["if=nonexistent_xyz"]),
    ("dd31-combine-charset", "exit", "", "", "", ["conv=ascii,ebcdic"]),
    ("dd32-combine-case", "exit", "", "", "", ["conv=lcase,ucase"]),
    ("dd33-excl-existing", "exit", "printf 'x' > e; printf 'z' > z", "", "",
     ["if=z", "of=e", "conv=excl"]),
    # ---- help / version: stdout bytes, strict ----
    ("dd34-help", "strict", "", "", "", ["--help"]),
    ("dd35-version", "strict", "", "", "", ["--version"]),
]

# expr (#1946): GNU coreutils 9.4 expr, probed in WSL under LC_ALL=C.UTF-8.
# Row map:
#   xp01-xp17  arithmetic: + - * / %, trunc-toward-zero, bignum, precedence,
#              parentheses (BigInt == GMP, no 64-bit overflow)
#   xp18-xp19  division by zero for / and %, rc 2 "division by zero"
#   xp20-xp33  comparisons: numeric vs lexicographic, == and =, <=>=, rc 0/1
#   xp34-xp40  logical | and &: value semantics and short-circuiting
#   xp41-xp48  ':' BRE matching: anchored, capture, no-match, empty capture,
#              'match' keyword form
#   xp49-xp59  substr/index/length, POS/LENGTH saturation, UTF-8 char units
#   xp60-xp68  '+ TOKEN' quoting, keyword prefixes, parenthesised keyword
#   xp69-xp72  '--' handling
#   xp73-xp79  the invalid-expression surface, all rc 2
#   xp80-xp81  sole --help/--version (win: branded dispatcher, see note)
expr_rows = [
    # ---- arithmetic ----
    ("xp01-add", "strict", "", "", "", ["2", "+", "3"]),
    ("xp02-sub", "strict", "", "", "", ["10", "-", "4"]),
    ("xp03-mul", "strict", "", "", "", ["6", "*", "7"]),
    ("xp04-div", "strict", "", "", "", ["7", "/", "2"]),
    ("xp05-div-neg-trunc", "strict", "", "", "", ["-7", "/", "2"]),
    ("xp06-mod", "strict", "", "", "", ["7", "%", "3"]),
    ("xp07-mod-neg-trunc", "strict", "", "", "", ["-7", "%", "2"]),
    ("xp08-add-neg", "strict", "", "", "", ["-3", "+", "-4"]),
    # 5-5 is 0: stdout "0", and the null result makes the status 1, not 0.
    ("xp09-zero-result-status", "strict", "", "", "", ["5", "-", "5"]),
    ("xp10-negative-result", "strict", "", "", "", ["1", "-", "5"]),
    ("xp11-big-add", "strict", "", "", "",
     ["100000000000000000000", "+", "23"]),
    ("xp12-big-mul", "strict", "", "", "",
     ["99999999999999999999", "*", "99999999999999999999"]),
    ("xp13-big-div", "strict", "", "", "",
     ["100000000000000000000000000000", "/", "7"]),
    ("xp14-big-mod", "strict", "", "", "", ["100000000000000000000", "%", "7"]),
    ("xp15-precedence", "strict", "", "", "", ["2", "+", "3", "*", "4"]),
    ("xp16-paren", "strict", "", "", "", ["(", "2", "+", "3", ")", "*", "4"]),
    ("xp17-paren-nested", "strict", "", "", "",
     ["(", "(", "1", "+", "2", ")", ")", "*", "3"]),
    # ---- division by zero: rc 2, the same EXPR_INVALID as a syntax error ----
    ("xp18-div-zero", "strict", "", "", "", ["1", "/", "0"]),
    ("xp19-mod-zero", "strict", "", "", "", ["1", "%", "0"]),
    # ---- comparison: numeric iff both sides look like integers ----
    ("xp20-eq-num", "strict", "", "", "", ["1", "=", "1"]),
    ("xp21-eq-num-false", "strict", "", "", "", ["1", "=", "2"]),
    ("xp22-double-eq", "strict", "", "", "", ["2", "==", "2"]),
    ("xp23-ne", "strict", "", "", "", ["1", "!=", "2"]),
    ("xp24-eq-str", "strict", "", "", "", ["a", "=", "a"]),
    ("xp25-eq-str-false", "strict", "", "", "", ["a", "=", "b"]),
    # 007 vs 7: both look like integers, so the compare is numeric (1), not
    # byte-lexicographic. Probed GNU 9.4.
    ("xp26-eq-leading-zero-numeric", "strict", "", "", "", ["007", "=", "7"]),
    # +5 = 5: "+5" is not an integer spelling, so this compare is
    # lexicographic and "-" < "+", hence 0 / rc 1.
    ("xp27-eq-plus-str-lex", "strict", "", "", "", ["+5", "=", "5"]),
    ("xp28-lt-num", "strict", "", "", "", ["2", "<", "10"]),
    ("xp29-lt-str", "strict", "", "", "", ["abc", "<", "abd"]),
    ("xp30-le", "strict", "", "", "", ["2", "<=", "2"]),
    ("xp31-gt", "strict", "", "", "", ["3", ">", "2"]),
    ("xp32-ge-false", "strict", "", "", "", ["2", ">=", "3"]),
    ("xp33-cmp-negative", "strict", "", "", "", ["-1", "<", "0"]),
    # ---- logical | and & ----
    ("xp34-or-first", "strict", "", "", "", ["1", "|", "2"]),
    ("xp35-or-null-first", "strict", "", "", "", ["0", "|", "2"]),
    ("xp36-or-both-null", "strict", "", "", "", ["0", "|", "0"]),
    ("xp37-and-both", "strict", "", "", "", ["1", "&", "2"]),
    ("xp38-and-null", "strict", "", "", "", ["0", "&", "2"]),
    # Short-circuit: the dead branch's division by zero must not fire.
    ("xp39-or-short-circuit", "strict", "", "", "", ["1", "|", "1", "/", "0"]),
    ("xp40-and-short-circuit", "strict", "", "", "", ["0", "&", "1", "/", "0"]),
    # ---- ':' BRE (POSIX basic, anchored at the start; winux_regex) ----
    ("xp41-colon", "strict", "", "", "", ["abc123", ":", "[a-z]*"]),
    ("xp42-colon-capture", "strict", "", "", "", ["abc", ":", "a\\(b\\)c"]),
    ("xp43-colon-nomatch", "strict", "", "", "", ["abc", ":", "x*"]),
    ("xp44-colon-anchored", "strict", "", "", "", ["bc", ":", "abc"]),
    # An unmatched capture group is the empty string, not 0 (GNU 9.4).
    ("xp45-colon-empty-capture", "strict", "", "", "", ["abc", ":", "\\(x\\)*"]),
    ("xp46-colon-bre-dot", "strict", "", "", "", ["abc", ":", "."]),
    # "match" as the first token is not the keyword; the keyword form needs
    # match STRING REGEXP, so this bare token is a syntax error (probed).
    ("xp47-match-token-syntax", "strict", "", "", "", ["abc123", "match", "x"]),
    ("xp48-match-capture", "strict", "", "", "",
     ["match", "abc123", "[a-z]*\\([0-9]*\\)"]),
    # ---- substr / index / length ----
    ("xp49-substr", "strict", "", "", "", ["substr", "hello", "2", "3"]),
    ("xp50-substr-past-end", "strict", "", "", "",
     ["substr", "hello", "4", "10"]),
    # POS 0 is null (empty output, rc 1), not an error.
    ("xp51-substr-zero-pos", "strict", "", "", "",
     ["substr", "hello", "0", "2"]),
    ("xp52-index", "strict", "", "", "", ["index", "hello", "l"]),
    ("xp53-index-missing", "strict", "", "", "", ["index", "hello", "z"]),
    ("xp54-length", "strict", "", "", "", ["length", "hello"]),
    ("xp55-length-empty", "strict", "", "", "", ["length", "@EMPTY@"]),
    ("xp56-length-num", "strict", "", "", "", ["length", "42"]),
    # Character units, not bytes: héllo is 5.
    ("xp57-length-utf8", "strict", "", "", "", ["length", "héllo"]),
    ("xp58-substr-utf8", "strict", "", "", "", ["substr", "héllo", "2", "2"]),
    ("xp59-index-utf8", "strict", "", "", "", ["index", "héllo", "é"]),
    # ---- '+ TOKEN' quoting and keyword shapes ----
    ("xp60-plus-keyword", "strict", "", "", "", ["+", "length"]),
    ("xp61-plus-operator", "strict", "", "", "", ["+", "*"]),
    ("xp62-plus-empty", "strict", "", "", "", ["+", "@EMPTY@"]),
    ("xp63-length-of-plus", "strict", "", "", "", ["length", "+", "length"]),
    ("xp64-keyword-prefix-literal", "strict", "", "", "", ["lengthy"]),
    ("xp65-length-paren", "strict", "", "", "",
     ["length", "(", "abc", ")"]),
    ("xp66-single-value", "strict", "", "", "", ["1"]),
    ("xp67-zero-value-status", "strict", "", "", "", ["0"]),
    ("xp68-empty-arg-null", "strict", "", "", "", ["@EMPTY@"]),
    # ---- '--' handling ----
    ("xp69-dashdash-value", "strict", "", "", "", ["--", "1", "+", "1"]),
    ("xp70-dashdash-help", "strict", "", "", "", ["--", "--help"]),
    ("xp71-dashdash-only", "strict", "", "", "", ["--"]),
    ("xp72-bogus-sole-operand", "strict", "", "", "", ["--bogus"]),
    # ---- invalid expression: EXPR_INVALID (2) ----
    ("xp73-syntax-missing-after", "strict", "", "", "", ["1", "+"]),
    ("xp74-syntax-stray-paren", "strict", "", "", "", ["1", ")"]),
    ("xp75-syntax-unclosed-paren", "strict", "", "", "",
     ["(", "1", "+", "2"]),
    ("xp76-syntax-extra-arg", "strict", "", "", "", ["1", "2"]),
    # --help is only special as the sole argument; behind an operand it is
    # an ordinary token and therefore a syntax error (GNU probed).
    ("xp77-syntax-help-not-sole", "strict", "", "", "", ["1", "--help"]),
    ("xp78-non-integer", "strict", "", "", "", ["abc", "+", "1"]),
    ("xp79-regex-error", "strict", "", "", "", ["abc", ":", "[*'"]),
    # ---- sole --help/--version: branded dispatcher surface (win) ----
    ("xp80-help", "win", "", "", "", ["--help"]),
    ("xp81-version", "win", "", "", "", ["--version"]),
]



nl_rows = [
    # ---- default behaviour: body numbering, the blank-line rule, stdin ------
    # `-bt` numbers non-empty lines only; a blank line gets the
    # width+separator fill (seven spaces here), never a number.
    ("nl01-default-blank", "strict", "printf 'a\\n\\nb\\n' > f", "", "", ["f"]),
    # Consecutive blanks each get the fill under the default -l1.
    ("nl02-default-two-blanks", "strict", "printf 'a\\n\\n\\nb\\n' > f", "", "", ["f"]),
    ("nl03-default-leading-blank", "strict", "printf '\\na\\n' > f", "", "", ["f"]),
    # readlinebuffer appends the terminator a final fragment lacks, so GNU
    # numbers the fragment AND prints the newline.
    ("nl04-stdin-unterminated", "strict", "", "", "abc", []),
    ("nl05-file-unterminated", "strict", "printf 'a\\nb' > f", "", "", ["f"]),
    # "-" reads stdin; the number carries on into the next operand.
    ("nl06-dash-then-file", "strict", "printf 'x\\n' > f", "", "y", ["-", "f"]),
    ("nl07-two-files", "strict", "printf 'a\\n' > f1; printf 'b\\n' > f2", "", "",
     ["f1", "f2"]),
    # ---- -b a|t|n, the pBRE extension and its first-character rule ---------
    ("nl08-b-a", "strict", "printf 'a\\n\\nb\\n' > f", "", "", ["-b", "a", "f"]),
    ("nl09-b-t", "strict", "printf 'a\\n\\nb\\n' > f", "", "", ["-b", "t", "f"]),
    ("nl10-b-n", "strict", "printf 'a\\n\\nb\\n' > f", "", "", ["-b", "n", "f"]),
    # pBRE is a GNU BRE matched against the line (no terminator).
    ("nl11-b-regex", "strict", "printf 'x\\n#y\\nz\\n' > f", "", "", ["-b", "p^#", "f"]),
    ("nl12-b-regex-anchor-end", "strict", "printf 'x\\n' > f", "", "", ["-b", "px$", "f"]),
    # build_type_arg switches on the FIRST character: "-b ax" is "all".
    ("nl13-b-first-char", "strict", "printf 'a\\n\\nb\\n' > f", "", "", ["-b", "ax", "f"]),
    # A bad style is reported and parsing CONTINUES; one Try line closes it.
    ("nl14-b-bogus", "strict", "", "", "", ["-b", "z", "f"]),
    # pBRE failures print glibc regerror's text, not the generic wording.
    ("nl15-b-bad-regex", "strict", "", "", "", ["-b", "p\\(", "f"]),
    ("nl16-style-error-cascade", "strict", "", "", "",
     ["-h", "z", "-f", "q", "-b", "w"]),
    # ---- -n ln|rn|rz: the three formats and their padding ------------------
    ("nl17-n-ln", "strict", "printf 'a\\nb\\n' > f", "", "", ["-n", "ln", "f"]),
    ("nl18-n-rn", "strict", "printf 'a\\nb\\n' > f", "", "", ["-n", "rn", "f"]),
    ("nl19-n-rz", "strict", "printf 'a\\nb\\n' > f", "", "", ["-n", "rz", "f"]),
    ("nl20-n-rz-w3", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-n", "rz", "-w", "3", "f"]),
    # A value that outgrows the field keeps its own width in all three
    # formats (printf semantics), never truncating.
    ("nl21-rn-overflow-width", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-b", "a", "-n", "rn", "-w", "1", "-v", "9", "f"]),
    ("nl22-rz-overflow-width", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-b", "a", "-n", "rz", "-w", "1", "-v", "9", "f"]),
    ("nl23-ln-overflow-width", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-b", "a", "-n", "ln", "-w", "1", "-v", "9", "f"]),
    # Negative numbers: the sign leads, then the fill follows the format.
    ("nl24-rz-negative", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-b", "a", "-n", "rz", "-v", "-2", "-w", "4", "f"]),
    ("nl25-rn-negative", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-b", "a", "-n", "rn", "-v", "-2", "-w", "4", "f"]),
    ("nl26-ln-negative", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-b", "a", "-n", "ln", "-v", "-2", "-w", "4", "f"]),
    # INTMAX_MIN's magnitude is one digit longer than INTMAX_MAX's.
    ("nl27-rz-intmin", "strict", "printf 'a\\n' > f", "", "",
     ["-b", "a", "-n", "rz", "-v", "-9223372036854775808", "f"]),
    ("nl28-n-bogus", "strict", "", "", "", ["-n", "xx", "f"]),
    # ---- -w width: bounds, the INT_MAX ceiling, big fields -----------------
    ("nl29-w-1", "strict", "printf 'a\\nb\\n' > f", "", "", ["-w", "1", "f"]),
    ("nl30-w-10", "strict", "printf 'a\\nb\\n' > f", "", "", ["-w", "10", "f"]),
    # xdectoimax (1, INT_MAX): 0 is ERANGE, INT_MAX+1 is EOVERFLOW.
    ("nl31-w-0", "strict", "", "", "", ["-w", "0", "f"]),
    ("nl32-w-bogus", "strict", "", "", "", ["-w", "x", "f"]),
    # Rust's `{:width$}` panics long before INT_MAX; GNU pads to the field.
    ("nl33-w-65536", "strict", "printf 'a\\n' > f", "", "", ["-w", "65536", "f"]),
    ("nl34-w-intmax-plus1", "strict", "", "", "", ["-w", "2147483648", "f"]),
    # ---- -s separator -------------------------------------------------------
    ("nl35-s-colon-space", "strict", "printf 'a\\nb\\n' > f", "", "", ["-s", ": ", "f"]),
    # An empty separator shrinks the fill to exactly the field width.
    ("nl36-s-empty", "strict", "printf 'a\\nb\\n' > f", "", "", ["-s", "", "f"]),
    ("nl37-s-multi", "strict", "printf 'a\\nb\\n' > f", "", "", ["-s", "->", "f"]),
    # ---- -v start number ----------------------------------------------------
    ("nl38-v-10", "strict", "printf 'a\\nb\\n' > f", "", "", ["-v", "10", "f"]),
    ("nl39-v-negative", "strict", "printf 'a\\nb\\n' > f", "", "", ["-v", "-5", "f"]),
    ("nl40-v-zero", "strict", "printf 'a\\nb\\n' > f", "", "", ["-v", "0", "f"]),
    ("nl41-v-bogus", "strict", "", "", "", ["-v", "x", "f"]),
    ("nl42-v-overflow", "strict", "", "", "", ["-v", "99999999999999999999", "f"]),
    ("nl43-v-intmin", "strict", "printf 'a\\n' > f", "", "",
     ["-v", "-9223372036854775808", "f"]),
    # ---- -i increment -------------------------------------------------------
    ("nl44-i-2", "strict", "printf 'a\\nb\\nc\\n' > f", "", "", ["-i", "2", "f"]),
    ("nl45-i-negative", "strict", "printf 'a\\nb\\nc\\n' > f", "", "", ["-i", "-3", "f"]),
    ("nl46-i-zero", "strict", "printf 'a\\nb\\n' > f", "", "", ["-i", "0", "f"]),
    ("nl47-i-bogus", "strict", "", "", "", ["-i", "x", "f"]),
    ("nl48-i-overflow", "strict", "", "", "", ["-i", "99999999999999999999", "f"]),
    # Squeezing INTMAX_MAX: the finally-overflowing line still prints, then
    # "nl: line number overflow" kills the next numbered line (rc 1). A
    # wrapping increment used to roll straight into INTMAX_MIN.
    ("nl49-line-overflow", "strict", "printf 'a\\nb\\nc\\n' > f", "", "",
     ["-b", "a", "-v", "9223372036854775807", "-i", "1", "f"]),
    # -i 0 can never leave the range, so the run stays clean.
    ("nl50-overflow-i0", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["-b", "a", "-v", "9223372036854775807", "-i", "0", "f"]),
    ("nl51-overflow-negative", "strict", "printf 'a\\nb\\nc\\n' > f", "", "",
     ["-b", "a", "-v", "-9223372036854775808", "-i", "-1", "f"]),
    ("nl52-overflow-skipped-blank", "strict", "printf 'a\\n\\nb\\n' > f", "", "",
     ["-v", "9223372036854775807", "f"]),
    # -p keeps the overflow against the section reset as well.
    ("nl53-overflow-p-noreset", "strict", "printf 'h\\n\\\\:\\\\:\\\\:\\nb1\\nb2\\n' > f", "", "",
     ["-b", "a", "-h", "a", "-p", "-v", "9223372036854775807", "-i", "1", "f"]),
    # ---- -l join blank lines -----------------------------------------------
    ("nl54-l-2", "strict", "printf 'a\\n\\n\\nb\\n' > f", "", "",
     ["-b", "a", "-l", "2", "f"]),
    ("nl55-l-0", "strict", "", "", "", ["-l", "0", "f"]),
    ("nl56-l-bogus", "strict", "", "", "", ["-l", "x", "f"]),
    # The counter is a function-static in nl.c: a delimiter does not reset it.
    ("nl57-join-across-section", "strict", "printf '\\n\\n\\\\:\\\\:\\n\\n\\n' > f", "", "",
     ["-b", "a", "-l", "3", "f"]),
    # ---- logical pages: -d, and -p keeping the number across a break --------
    ("nl58-section-resets", "strict",
     "printf 'h\\n\\\\:\\\\:\\\\:\\nb\\n\\\\:\\\\:\\nf\\n' > f", "", "",
     ["-h", "a", "-f", "a", "f"]),
    ("nl59-section-p-keeps", "strict",
     "printf 'h\\n\\\\:\\\\:\\\\:\\nb\\n\\\\:\\\\:\\nf\\n' > f", "", "",
     ["-p", "-h", "a", "-f", "a", "f"]),
    ("nl60-section-body-default", "strict", "printf '\\\\:\\\\:\\\\:\\nx\\n\\\\:\\\\:\\ny\\n' > f",
     "", "", ["-h", "a", "f"]),
    ("nl61-section-p-v", "strict", "printf '\\\\:\\\\:\\\\:\\nb\\n\\\\:\\\\:\\nc\\n' > f", "", "",
     ["-p", "-v", "10", "f"]),
    # -d CC: a one-character argument implies ':' as the second delimiter.
    ("nl62-d-dot", "strict", "printf '.\\n..\\na\\n' > f", "", "",
     ["-d", ".", "-h", "a", "f"]),
    ("nl63-d-two", "strict", "printf 'XX\\nXXXXXX\\nb\\n' > f", "", "",
     ["-d", "XX", "-h", "a", "f"]),
    ("nl64-d-three", "strict", "printf 'ABC\\nABCABC\\nABCABCABC\\nb\\n' > f", "", "",
     ["-d", "ABC", "-h", "a", "f"]),
    # -d '' disables section matching entirely.
    ("nl65-d-empty", "strict", "printf '\\\\:\\\\:\\\\:\\nb\\n' > f", "", "", ["-d", "", "f"]),
    # The C buffer is overwritten in place: `-d ABC` then `-d X` leaves "XBC".
    ("nl66-d-buffer-tail", "strict", "printf 'XBCXBCXBC\\nb\\n' > f", "", "",
     ["-d", "ABC", "-d", "X", "-h", "a", "f"]),
    # ---- operand diagnostics ------------------------------------------------
    # GNU reports errno through quotef, so a space-named operand is quoted.
    ("nl67-missing-file", "strict", "", "", "", ["no_such"]),
    ("nl68-missing-quoted", "strict", "", "", "", ["a b"]),
    ("nl69-missing-then-file", "strict", "printf 'b\\n' > f", "", "",
     ["no_such", "f"]),
    ("nl70-dir-operand", "strict", "mkdir d", "", "", ["d"]),
    ("nl71-trailing-slash", "strict", "printf 'a\\n' > f", "", "", ["f/"]),
    # ---- option surface ------------------------------------------------------
    ("nl72-help", "strict", "", "", "", ["--help"]),
    ("nl73-version", "strict", "", "", "", ["--version"]),
    ("nl74-bogus-long", "strict", "", "", "", ["--bogus"]),
    ("nl75-invalid-short", "strict", "", "", "", ["-Z"]),
    ("nl76-help-abbrev", "strict", "", "", "", ["--hel"]),
    ("nl77-ambiguous-long", "strict", "", "", "", ["--number", "f"]),
    ("nl78-long-eq", "strict", "printf 'a\\nb\\n' > f", "", "",
     ["--number-separator=:", "--starting-line-number=5", "f"]),
    ("nl79-clustered-short", "strict", "printf 'a\\n\\nb\\n' > f", "", "",
     ["-ba", "-nrz", "-w3", "f"]),
    ("nl80-dashdash", "strict", "printf 'a\\n' > f", "", "", ["--", "f"]),
    # ---- closed stdin (#2029 R1) -------------------------------------------
    # GNU reports the EBADF twice: once at read time and once from its
    # `have_read_stdin && fclose (stdin) == EOF` tail in main(). The port's
    # library cannot see a closed descriptor at all (the host injects a
    # reader), and the gate's launching bash hands a native child a
    # substitute NUL handle rather than a closed one, so the Windows side
    # reads clean EOF: no diagnostic, rc 0. Recorded as `note` with a
    # note-registry entry (the deliberate-deviation route), never gated;
    # the diagnostic itself is pinned by the unit test
    # nl::tests::closed_stdin_reports_once in rust2/crates/winux-cmds/src/nl.rs.
    ("nl81-closed-stdin", "note", "", "", "@CLOSED@", []),
    # Same premise stated with an explicit "-" operand: the text and count
    # are identical (one read of fd 0, so one read report plus the shared
    # fclose report), only the operand spelling differs.
    ("nl82-closed-stdin-dash", "note", "", "", "@CLOSED@", ["-"]),
]


stty_rows = [
    ("st01-bare", "strict", "", "", "", []),
    ("st02-neg-nonrev", "strict", "", "", "", ["-cs8"]),
    ("st03-neg-value", "strict", "", "", "", ["-intr"]),
    ("st04-value-no-arg", "strict", "", "", "", ["intr"]),
    ("st05-unknown-setting", "strict", "", "", "", ["frobnicate"]),
    ("st06-dash-h", "strict", "", "", "", ["-h"]),
    # R3(d): short-option clusters
    ("st07-ag-cluster", "strict", "", "", "", ["-ag"]),
    ("st08-ga-cluster", "strict", "", "", "", ["-ga"]),
    ("st09-az-cluster", "strict", "", "", "", ["-az"]),
    ("st10-aF-cluster", "strict", "printf data > reg", "", "", ["-aF", "reg"]),
    ("st11-F-missing", "strict", "", "", "", ["-F", "nope"]),
    # R3(m): a directory opens and then fails the console query, like GNU.
    ("st12-F-dir", "strict", "mkdir adir", "", "", ["-F", "adir"]),
    # R3(g): an empty --file= is a device name (ENOENT), not stdin.
    ("st13-file-eq-empty", "strict", "", "", "", ["--file="]),
    ("st14-mode-with-style", "strict", "", "", "", ["echo", "-a"]),
    ("st15-size-with-mode", "strict", "", "", "", ["size", "sane"]),
    ("st16-speed-with-mode", "strict", "", "", "", ["speed", "sane"]),
    # R3(c): cmspar is a real control setting in both directions.
    ("st17-cmspar", "strict", "", "", "", ["cmspar"]),
    ("st18-neg-cmspar", "strict", "", "", "", ["-cmspar"]),
    ("st19-dashdash-help", "strict", "", "", "", ["--", "--help"]),
    ("st20-all-long", "strict", "", "", "", ["--all"]),
    ("st21-save-long", "strict", "", "", "", ["--save"]),
    ("st22-device-twice", "strict", "printf data > reg", "", "", ["-F", "reg", "-F", "reg"]),
    ("st23-bare-F", "strict", "", "", "", ["-F"]),
    ("st24-rows-no-arg", "strict", "", "", "", ["rows"]),
    ("st25-rows-value", "strict", "", "", "", ["rows", "24"]),
    ("st26-drain-accepted", "strict", "", "", "", ["drain"]),
    ("st27-drain-bad-arg", "strict", "", "", "", ["-drain", "x"]),
    ("st28-cluster-then-bad", "strict", "", "", "", ["echo", "-cs8"]),
    ("st29-cluster-unknown", "strict", "", "", "", ["-ec"]),
    ("st30-dashdash-setting", "strict", "", "", "", ["--", "-cs8"]),
    ("st31-triple-dash", "strict", "", "", "", ["---"]),
    ("st32-debug-hidden", "strict", "", "", "", ["---debug"]),
    ("st33-debug-not-hidden", "strict", "", "", "", ["--debug"]),
    # A 10-field fixture is NOT a recover form (GNU: 4 flags + NCCS cc).
    ("st34-recover-10", "strict", "", "", "", ["0:0:0:0:0:0:0:0:0:0"]),
    # The probed GNU -g shape, accepted through to the device read.
    ("st35-recover-36", "strict", "", "", "", [
        "500:5:bf:8a3b:3:1c:7f:15:4:0:1:0:11:13:1a:0:12:f:17:16:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0:0",
    ]),
    ("st36-F-eq-garbage", "strict", "", "", "", ["-F=reg"]),
    ("st37-file-abbrev", "strict", "printf data > reg", "", "", ["--fi", "reg"]),
    ("st38-help-extra", "strict", "", "", "", ["--help", "extra"]),
    ("st39-long-size", "strict", "", "", "", ["--size"]),
    ("st40-long-speed", "strict", "", "", "", ["--speed"]),
    ("st41-rows-negative", "strict", "", "", "", ["rows", "-1"]),
    ("st42-rows-alpha", "strict", "", "", "", ["rows", "abc"]),
    ("st43-value-out-of-range", "strict", "", "", "", ["intr", "262"]),
    ("st44-baud-operand", "strict", "", "", "", ["0"]),
    ("st45-baud-38400", "strict", "", "", "", ["38400"]),
    ("st46-file-eq-with-style", "strict", "", "", "", ["--file=", "-a"]),
    ("st47-neg-value-setting", "strict", "", "", "", ["-min"]),
    ("st48-switch-value", "strict", "", "", "", ["swtch", "x"]),
    ("st49-min-value", "strict", "", "", "", ["min", "3"]),
    ("st50-style-twice", "strict", "", "", "", ["-g", "-g"]),
    ("st51-all-twice", "strict", "", "", "", ["-a", "-a"]),
    # sole --help/--version: the verb's own handler since #1985 item 9 (the
    # dispatcher own-help group hands the tokens over), so the bytes compare
    # with the oracle's like every other spelling.
    ("st52-help", "strict", "", "", "", ["--help"]),
    ("st53-version", "strict", "", "", "", ["--version"]),
    # --version is a getopt flag, not a sole-argument face: it wins even
    # with a trailing operand (probed 9.4: the version block, rc 0).
    ("st70-version-extra", "strict", "", "", "", ["--version", "extra"]),
    # Abbreviated long options: GNU's getopt_long resolves --hel/--ver/--he/
    # --ve to help/version (probed: rc 0, the same blocks), so the gate can
    # compare them. The driver prints them byte-for-byte; the product's
    # dispatcher answers the same way through its own pre-pass, so these are
    # `strict` (stdout + rc) rather than `win`.
    ("st58-help-abbrev", "strict", "", "", "", ["--hel"]),
    ("st59-version-abbrev", "strict", "", "", "", ["--ver"]),
    ("st60-help-abbrev-2", "strict", "", "", "", ["--he"]),
    ("st61-version-abbrev-2", "strict", "", "", "", ["--ve"]),
    ("st62-help-abbrev-1", "strict", "", "", "", ["--h"]),
    ("st63-version-abbrev-1", "strict", "", "", "", ["--v"]),
    # Unknown long tokens are settings in GNU (`invalid argument '--debug'`),
    # not option errors, which is where the old argopt fall-through differed.
    ("st64-long-debug", "strict", "", "", "", ["--debug"]),
    ("st65-long-unknown", "strict", "", "", "", ["--bogus"]),
    ("st66-long-value-on-flag", "strict", "", "", "", ["--all=x"]),
    ("st67-long-save-eq", "strict", "", "", "", ["--save=x"]),
    ("st68-help-eq", "strict", "", "", "", ["--help=1"]),
    ("st69-version-eq", "strict", "", "", "", ["--version=1"]),
    # host-neutral: the piped-stdin ioctl refusal is the same bytes both sides
    ("st56-piped-size", "strict", "", "", "x", ["size"]),
    ("st57-piped-speed", "strict", "", "", "x", ["speed"]),
    # host-neutral: a -F device that is not a terminal (#1985 items 6-7). The
    # verdict is stdout+rc (empty, 1) like every non-tty row; the diagnostic
    # is where item 6 lives, so these rows put it in the shadow-stderr ledger:
    # GNU names the device with quotef — bare for `reg`, ASCII quotes for
    # `my dir` (the predecessor and the early port quoted every name).
    ("st71-F-reg-size", "strict", "printf data > reg", "", "", ["-F", "reg", "size"]),
    ("st72-F-dir-with-space", "strict", "mkdir 'my dir'", "", "", ["-F", "my dir", "size"]),
    ("st73-file-eq-reg-all", "strict", "printf data > reg", "", "", ["--file=reg", "-a"]),
    ("st74-Freg-save", "strict", "printf data > reg", "", "", ["-Freg", "-g"]),
    # An apostrophe in the device name picks the other quote character in
    # GNU quotef (`"a'b"`), and a character that is special inside double
    # quotes next to it the `'\''` spelling (`'a'\''b$c'`). Verdict and
    # ledger as for st71-st74.
    ("st75-F-apostrophe", "strict", 'printf data > "a\'b"', "", "", ["-F", "a'b", "size"]),
    ("st76-F-apostrophe-blank", "strict", 'printf data > "a\'b c"', "", "", ["-F", "a'b c", "size"]),
    ("st77-F-apostrophe-dollar", "strict", "printf data > 'a'\\''b$c'", "", "", ["-F", "a'b$c", "size"]),
    # --help/--version are answered wherever they stand in argv (coreutils
    # 9.4, probed: `stty --bogus --version` prints the version with rc 0).
    # Strict: stdout carries the version/usage block. The product used to
    # judge the other token first (#2202 review); these rows are its pin.
    ("st78-version-then-bogus", "strict", "", "", "", ["--version", "--bogus"]),
    ("st79-bogus-then-version", "strict", "", "", "", ["--bogus", "--version"]),
    ("st80-help-then-bogus", "strict", "", "", "", ["--help", "--bogus"]),
]


STRINGS_DATA = "printf 'abc\\0defg\\0hi' > s1"


STRINGS_DATA2 = "printf 'abcd\\0efgh\\0' > s2"


STRINGS_TAB = "printf 'a\\tbcd\\0xy\\nzw\\0' > tab"


STRINGS_LE16 = "printf 'a\\0b\\0c\\0d\\0' > le16"


STRINGS_BE16 = "printf '\\0a\\0b\\0c\\0d' > be16"


STRINGS_FILE2 = "printf 'aaaa\\0bbbb\\0' > f2"


STRINGS_FILENAME = "printf 'alpha\\0beta\\0' > names"


STRINGS_MISALIGN = "printf 'a\\0bcd\\0e\\0' > mis"


STRINGS_UTF8 = "printf '\\0\\344\\270\\255\\346\\226\\207\\0' > u8"


STRINGS_UTF8_WIDE = "printf '\\0\\366\\226\\224\\221\\0' > u4"


strings_rows = [
    # ---- minimum length (default 4 + -n/--bytes + -NUM) ----
    ("sg01-default", "strict", STRINGS_DATA, "", "", ["s1"]),
    ("sg02-n2", "strict", STRINGS_DATA, "", "", ["-n", "2", "s1"]),
    ("sg03-n1", "strict", STRINGS_DATA, "", "", ["-n", "1", "s1"]),
    ("sg04-bytes-long", "strict", STRINGS_DATA, "", "", ["--bytes=2", "s1"]),
    ("sg05-n5", "strict", STRINGS_DATA, "", "", ["-n", "5", "s1"]),
    ("sg06-num-shorthand", "strict", STRINGS_DATA, "", "", ["-2", "s1"]),
    ("sg07-n-hex", "strict", STRINGS_DATA, "", "", ["-n", "0x3", "s1"]),
    ("sg08-n-octal", "strict", STRINGS_DATA, "", "", ["-n", "011", "s1"]),
    ("sg09-n-zero", "strict", STRINGS_DATA, "", "", ["-n", "0", "s1"]),
    ("sg10-n-junk", "strict", STRINGS_DATA, "", "", ["-n", "5x", "s1"]),
    ("sg11-n-empty", "strict", STRINGS_DATA, "", "", ["-n", "@EMPTY@", "s1"]),
    ("sg12-n-too-big", "strict", STRINGS_DATA, "", "", ["-n", "4294967296", "s1"]),
    ("sg13-n-overflow", "strict", STRINGS_DATA, "", "", ["-n", "4294967295", "s1"]),
    ("sg14-shorthand-cluster", "exit", STRINGS_DATA, "", "", ["-5f", "s1"]),
    # ---- radix column (-t/--radix and -o) ----
    ("sg15-t-hex", "strict", STRINGS_DATA2, "", "", ["-t", "x", "s2"]),
    ("sg16-t-dec", "strict", STRINGS_DATA2, "", "", ["-t", "d", "s2"]),
    ("sg17-t-oct", "strict", STRINGS_DATA2, "", "", ["-t", "o", "s2"]),
    ("sg18-o-alias", "strict", STRINGS_DATA2, "", "", ["-o", "s2"]),
    ("sg19-radix-long", "strict", STRINGS_DATA2, "", "", ["--radix=x", "s2"]),
    # sg20/sg21/sg26: an invalid -t operand / a `-` with no real file both
    # print the usage block on STDERR and exit 1, stdout empty on both
    # sides; strict also pins that the usage body does NOT leak to stdout
    # (a win row would only compare rc). Probed byte-equal on the driver.
    ("sg20-t-bad", "strict", STRINGS_DATA2, "", "", ["-t", "q", "s2"]),
    ("sg21-t-two-chars", "strict", STRINGS_DATA2, "", "", ["-t", "ox", "s2"]),
    # strict: GNU and the rust2 body both stop at the invalid -t operand
    # before --help is reached (rc 1). The wired product's dispatcher still
    # answers the sole --help pre-pass (r=c:no, recorded for gate c): that
    # brand surface is the recipe's retained face, exactly like every other
    # wired command's --help row.
    ("sg22-t-before-help", "strict", STRINGS_DATA2, "", "", ["-t", "q", "--help"]),
    # ---- file name prefix (-f) and stdin shapes ----
    ("sg23-f", "strict", STRINGS_FILENAME, "", "", ["-f", "names"]),
    ("sg24-f-t-stdin", "strict", "", "", "abcd\0efgh", ["-f", "-t", "x"]),
    ("sg25-stdin-default", "strict", "", "", "abc\0defg\0hi", []),
    ("sg26-dash-usage", "strict", "", "", "abcd", ["-"]),
    ("sg27-two-files", "strict",
     "printf 'aaaa\\0bbbb\\0' > f1; printf 'cccc\\0dddd\\0' > f2",
     "", "", ["f1", "f2"]),
    ("sg28-two-files-f", "strict",
     "printf 'aaaa\\0bbbb\\0' > f1; printf 'cccc\\0dddd\\0' > f2",
     "", "", ["-f", "f1", "f2"]),
    # ---- whitespace classification (-w) ----
    ("sg29-tab-default", "strict", STRINGS_TAB, "", "", ["-n", "2", "tab"]),
    ("sg30-w-all-whitespace", "strict", STRINGS_TAB, "", "", ["-n", "2", "-w", "tab"]),
    ("sg31-w-long", "strict", STRINGS_TAB, "", "", ["-n", "2",
     "--include-all-whitespace", "tab"]),
    # ---- encoding families (-e/--encoding) ----
    ("sg32-e-le16", "strict", STRINGS_LE16, "", "", ["-e", "l", "le16"]),
    ("sg33-e-be16", "strict", STRINGS_BE16, "", "", ["-e", "b", "be16"]),
    ("sg34-e-le16-t", "strict", STRINGS_LE16, "", "", ["-e", "l", "-t", "x", "le16"]),
    ("sg35-e-misaligned", "strict", STRINGS_MISALIGN, "", "", ["-e", "l", "-n", "2",
     "-t", "d", "mis"]),
    ("sg36-e-ascii8", "strict", STRINGS_UTF8, "", "", ["-e", "S", "-n", "2", "u8"]),
    ("sg37-ascii7-drops", "strict", STRINGS_UTF8, "", "", ["-n", "2", "u8"]),
    # ---- unicode display (-U/--unicode) ----
    ("sg38-u-hex", "strict", STRINGS_UTF8, "", "", ["-U", "hex", "-n", "2", "u8"]),
    ("sg39-u-escape", "strict", STRINGS_UTF8, "", "", ["-U", "e", "-n", "2", "u8"]),
    ("sg40-u-invalid", "strict", STRINGS_UTF8, "", "", ["-U", "i", "-n", "2", "u8"]),
    ("sg41-u-locale", "strict", STRINGS_UTF8, "", "", ["-U", "l", "-n", "2", "u8"]),
    ("sg42-u-show-rejected", "exit", STRINGS_UTF8, "", "", ["-U", "show", "u8"]),
    ("sg57-u-escape-wide", "strict", STRINGS_UTF8_WIDE, "", "", ["-U", "e", "-n", "1", "u4"]),
    ("sg58-u-hex-wide", "strict", STRINGS_UTF8_WIDE, "", "", ["-U", "hex", "-n", "1", "u4"]),
    # ---- output separator (-s) ----
    ("sg43-s-pipe", "strict", STRINGS_DATA2, "", "", ["-s", "|", "s2"]),
    ("sg44-s-empty", "strict", STRINGS_DATA2, "", "", ["-s", "@EMPTY@", "s2"]),
    ("sg45-s-long", "strict", STRINGS_DATA2, "", "", ["--output-separator=,", "s2"]),
    # ---- operands, exit status, response files ----
    ("sg46-missing-file", "strict", "", "", "", ["no_such_file.bin"]),
    ("sg47-dir-operand", "strict", "mkdir d", "", "", ["d"]),
    ("sg48-good-then-missing", "strict", STRINGS_FILE2, "", "", ["f2", "no_such_file"]),
    ("sg49-no-strings-rc", "strict", "printf '\\0\\1\\2\\3' > empty", "", "",
     ["empty"]),
    ("sg50-at-file", "strict",
     "printf -- '-n 2\\n' > opts; printf 'abc\\0defg\\0' > at",
     "", "", ["@opts", "at"]),
    ("sg51-at-missing", "strict", "printf 'abc\\0defg\\0' > at", "", "",
     ["@no_such_opts", "at"]),
    # ---- data-section face: -d on non-object input is the whole file ----
    ("sg52-d-plain", "strict", STRINGS_DATA, "", "", ["-d", "s1"]),
    ("sg53-a-plain", "strict", STRINGS_DATA, "", "", ["-a", "s1"]),
    ("sg54-target-ignored", "strict", STRINGS_DATA, "", "", ["-T", "binary", "s1"]),
    # ---- help/version surface ----
    # sg55 stays win: GNU's --help prints a 232-byte "strings: supported
    # targets: ..." line that is a property of GNU's linked BFD (this build
    # links none, so the port omits it rather than fake a target table);
    # verified GNU 1578 B vs port 1346 B. sg56 is strict: the driver prints
    # the exact 288-byte GNU binutils 2.42 version block (probed byte-equal).
    ("sg55-help", "win", "", "", "", ["--help"]),
    ("sg56-version", "strict", "", "", "", ["--version"]),
]


D2U_DOS = "printf 'a\\r\\nb\\r\\n' > f"


d2u_rows = [
    ("d201-O-basic", "strict", D2U_DOS, "", "", ["-O", "f"]),
    ("d202-O-verbose", "strict", D2U_DOS, "", "", ["-v", "-O", "f"]),
    ("d203-O-mac", "strict", "printf 'a\\rb\\r\\nc\\n' > f", "", "", ["-c", "mac", "-O", "f"]),
    ("d204-O-newline", "strict", D2U_DOS, "", "", ["-l", "-O", "f"]),
    ("d205-O-add-eol", "strict", "printf 'a\\r\\nb' > f", "", "", ["-e", "-O", "f"]),
    ("d206-O-binary", "strict", "printf 'a\\001b\\r\\n' > f", "", "", ["-O", "f"]),
    ("d207-O-force", "strict", "printf 'a\\001b\\r\\n' > f", "", "", ["-f", "-O", "f"]),
    ("d208-O-bom-removed", "strict", "printf '\\357\\273\\277a\\r\\n' > f", "", "", ["-O", "f"]),
    ("d209-O-bom-kept", "strict", "printf '\\357\\273\\277a\\r\\n' > f", "", "", ["-b", "-O", "f"]),
    ("d210-O-add-bom", "strict", "printf 'a\\r\\n' > f", "", "", ["-m", "-O", "f"]),
    ("d211-O-utf16le", "strict", "printf '\\377\\376a\\000\\r\\000\\n\\000' > f", "", "", ["-O", "f"]),
    ("d212-O-utf16-keep", "strict", "printf '\\377\\376a\\000\\r\\000\\n\\000' > f", "", "", ["-u", "-O", "f"]),
    ("d213-O-assume-ul", "strict", "printf 'a\\000\\r\\000\\n\\000' > f", "", "", ["-ul", "-O", "f"]),
    ("d214-O-437", "strict", "printf 'a\\351b\\r\\n' > f", "", "", ["-437", "-O", "f"]),
    ("d215-O-7bit", "strict", "printf 'a\\351b\\r\\n' > f", "", "", ["-7", "-O", "f"]),
    ("d216-O-1252", "strict", "printf 'a\\351b\\r\\n' > f", "", "", ["-1252", "-O", "f"]),
    ("d217-info", "strict", "printf 'a\\r\\nb\\r\\nc\\nd\\re' > f", "", "", ["-i", "f"]),
    ("d218-info-header", "strict", "printf 'a\\r\\nb\\r\\nc\\nd\\re' > f", "", "", ["-ih", "f"]),
    ("d219-info-flags", "strict", "printf 'a\\r\\nb\\r\\nc\\nd\\re' > f", "", "", ["-idumbte", "f"]),
    ("d220-info-convert", "strict", "printf 'a\\r\\n' > f; printf 'b\\n' > g", "", "", ["-ic", "f", "g"]),
    ("d221-info-print0", "strict", "printf 'a\\r\\n' > f", "", "", ["-i0", "f"]),
    ("d222-info-wrong-flag", "strict", "printf 'a\\r\\n' > f", "", "", ["-ix", "f"]),
    ("d223-help", "strict", "", "", "", ["--help"]),
    ("d224-short-h", "strict", "", "", "", ["-h"]),
    ("d225-version", "strict", "", "", "", ["--version"]),
    ("d226-license", "strict", "", "", "", ["--license"]),
    ("d227-bogus", "strict", "", "", "", ["--bogus"]),
    ("d228-no-abbrev", "strict", "", "", "", ["--verb"]),
    ("d229-dash", "strict", "", "", "", ["-"]),
    ("d230-convmode-missing", "strict", "", "", "", ["-c"]),
    ("d231-convmode-bogus", "strict", "", "", "", ["-c", "bogus"]),
    ("d232-missing-file", "strict", "", "", "", ["nofile"]),
    ("d233-quiet-missing", "strict", "", "", "", ["-q", "nofile"]),
    ("d234-directory", "strict", "mkdir d", "", "", ["d"]),
    ("d235-newfile", "strict", D2U_DOS, "", "", ["-n", "f", "g"]),
    ("d236-newfile-unpaired", "strict", D2U_DOS, "", "", ["-n", "f"]),
    ("d237-newfile-unpaired-o", "strict", D2U_DOS, "", "", ["-n", "f", "-o"]),
    ("d238-inplace", "strict", D2U_DOS, "", "", ["f"]),
    ("d239-dashdash", "strict", D2U_DOS, "", "", ["--", "-f", "f"]),
    ("d240-O-empty-file", "strict", ": > e", "", "", ["-O", "e"]),
    ("d241-O-multi", "strict", "printf 'a\\r\\n' > f; printf 'b\\r\\n' > g", "", "", ["-O", "f", "g"]),
    ("d242-O-surrogate-pair", "strict", "printf '\\377\\376=\\330\\000\\336\\r\\000\\n\\000' > f", "", "", ["-O", "f"]),
    ("d243-O-surrogate-error", "strict", "printf '\\377\\376=\\330a\\000\\r\\000\\n\\000' > f", "", "", ["-O", "f"]),
    ("d244-O-binary-partial", "strict", "printf 'abc\\001' > f", "", "", ["-O", "f"]),
    # 7.5.4 reads EOF as binary symbol 0xFFFFFFFF on an empty input: rc 1.
    ("d245-empty-stdin", "strict", "", "", "", []),
    ("d246-stdin-text", "strict", "", "", "abc", []),
]


u2d_rows = [
    ("u201-O-basic", "strict", "printf 'a\\nb\\r\\nc\\n' > f", "", "", ["-O", "f"]),
    ("u202-O-verbose", "strict", "printf 'a\\nb\\r\\nc\\n' > f", "", "", ["-v", "-O", "f"]),
    ("u203-O-mac", "strict", "printf 'a\\nb\\r\\nc\\rd\\n' > f", "", "", ["-c", "mac", "-O", "f"]),
    ("u204-O-newline", "strict", "printf 'a\\nb\\r\\nc\\n' > f", "", "", ["-l", "-O", "f"]),
    ("u205-O-add-eol", "strict", "printf 'a\\nb' > f", "", "", ["-e", "-O", "f"]),
    ("u206-O-bom-kept", "strict", "printf '\\357\\273\\277a\\n' > f", "", "", ["-O", "f"]),
    ("u207-O-bom-removed", "strict", "printf '\\357\\273\\277a\\n' > f", "", "", ["-r", "-O", "f"]),
    ("u208-O-utf16-keep", "strict", "printf 'a\\000\\n\\000' > f", "", "", ["-ul", "-u", "-O", "f"]),
    ("u209-O-1252", "strict", "printf 'a\\351b\\n' > f", "", "", ["-1252", "-O", "f"]),
    ("u210-help", "strict", "", "", "", ["--help"]),
    ("u211-version", "strict", "", "", "", ["--version"]),
    ("u212-license", "strict", "", "", "", ["--license"]),
    ("u213-bogus", "strict", "", "", "", ["--bogus"]),
    ("u214-empty-stdin", "strict", "", "", "", []),
    ("u215-info-convert", "strict", "printf 'a\\nb\\n' > f", "", "", ["-ic", "f"]),
    ("u216-O-lone-cr", "strict", "printf 'a\\r' > f", "", "", ["-O", "f"]),
]


def _cpio_fixture() -> str:
    """Setup snippet that writes the fixed copy-in image with printf.

    One regular member `a.txt` holding `hi\n`, uid/gid 12345/23456 (deliberately
    non-root: GNU's long format prints archived numeric ids verbatim when it
    cannot resolve them, which keeps the `-tv` row host-independent) and mtime
    1700000000 (2023-11-14), then the newc trailer. Every byte is emitted as a
    printf octal escape, and bash's printf and GNU printf agree on those, so the
    identical file appears on both gate sides with no host fixture.
    """

    def hdr(ino, mode, uid, gid, nlink, mtime, filesize, namesize):
        fields = (ino, mode, uid, gid, nlink, mtime, filesize, 0, 0, 0, 0,
                  namesize, 0)
        # newc numeric fields are 8 upper-case-free hex digits; the magic is
        # the literal ASCII "070701" every newc member (trailer included)
        # carries.
        return b"070701" + b"".join(b"%08x" % f for f in fields)

    def member(name, data):
        out = hdr(1, 0o100644, 12345, 23456, 1, 1700000000, len(data),
                  len(name) + 1) + name + b"\0"
        out += b"\0" * (-len(out) % 4)
        out += data + b"\0" * (-len(data) % 4)
        return out

    trailer = hdr(0, 0, 0, 0, 1, 0, 0, len(b"TRAILER!!!") + 1) + b"TRAILER!!!\0"
    trailer += b"\0" * (-len(trailer) % 4)
    archive = member(b"a.txt", b"hi\n") + trailer
    # Whole 512-byte IO block, exactly as GNU's copy-out pads: --append reads
    # the existing archive in blocks and rejects a short one as "premature
    # end of file" even though -t/-tv read the unpadded tail fine.
    archive += b"\0" * (-len(archive) % 512)
    octets = "".join("\\%03o" % byte for byte in archive)
    return "printf '" + octets + "' > arc.cpio"


CPIO_FIXTURE = _cpio_fixture()


cpio_rows = [
    ("cp01-pass-quiet", "strict",
     "printf 'hello\\n' > a.txt; mkdir pdst", "", "", ["-p", "--quiet", "pdst"]),
    ("cp02-pass-d", "strict",
     "printf 'hello\\n' > a.txt", "", "", ["-p", "--quiet", "-d", "pdst"]),
    ("cp03-pass-into-dot", "strict",
     "printf 'hello\\n' > a.txt", "", "", ["-p", "--quiet", "."]),
    # -i (copy-in): the fixed image above, read through -F because the stdin
    # column cannot carry NUL bytes. The harness compares stdout and status
    # only, and copy-in is silent, so this row measures the status; the
    # extracted CONTENT is pinned by the cpio unit tests instead
    # (cpio_empty_file_and_directory_roundtrip_issue1462 and friends).
    ("cp04-extract", "exit", CPIO_FIXTURE, "", "", ["-i", "--quiet", "-F", "arc.cpio"]),
    # -tv (long listing): GNU long_format columns, compared byte-for-byte.
    # TZ is pinned in the env column so the date column is reproducible; the
    # fixture's uid/gid (12345/23456) resolve to no account, so GNU prints
    # them numerically the way this port always does.
    ("cp05-tv", "strict", CPIO_FIXTURE, "TZ=UTC", "",
     ["-t", "-v", "--quiet", "-F", "arc.cpio"]),
    ("cp06-create-newc", "exit",
     "printf 'hello\\n' > a.txt", "", "a.txt", ["-o", "--quiet"]),
    ("cp07-create-crc", "exit",
     "printf 'hello\\n' > a.txt", "", "a.txt", ["-o", "-H", "crc", "--quiet"]),
    ("cp08-create-newc-explicit", "exit",
     "printf 'hello\\n' > a.txt", "", "a.txt", ["-o", "-H", "newc", "--quiet"]),
    # --append: splice a member onto an existing archive. The archive is the
    # fixed image, so the setup never invokes cpio (it would resolve to the
    # product on the Windows sides and to GNU on the oracle side).
    ("cp09-append", "exit",
     CPIO_FIXTURE + "; printf 'b\\n' > b.txt", "", "b.txt",
     ["-o", "-H", "newc", "-A", "-F", "arc.cpio", "--quiet"]),
    # --append onto a stream with no trailer is the documented refusal.
    ("cp10-append-no-trailer", "exit",
     "printf 'not-an-archive' > bad.bin", "", "b.txt",
     ["-o", "-A", "-F", "bad.bin", "--quiet"]),
    # -B and --block-size: the block size only shows in the padded length, so
    # the status is what is comparable here; the length itself is pinned by
    # block_size_pads_archive_and_validates in the unit suite.
    ("cp11-block-B", "exit",
     "printf 'hello\\n' > a.txt", "", "a.txt", ["-o", "-B", "--quiet"]),
    ("cp12-block-size-units", "exit",
     "printf 'hello\\n' > a.txt", "", "a.txt",
     ["-o", "--block-size", "10", "--quiet"]),
    # fatal-error status, GNU 2 (the port now matches; see the header note)
    ("cp13-list-garbage", "exit",
     "printf 'garbage-not-cpio' > bad.bin", "", "", ["-t", "-F", "bad.bin"]),
    ("cp14-list-missing", "exit", "", "", "", ["-t", "-F", "nosuch.bin"]),
    ("cp15-no-mode", "exit", "", "", "", []),
    ("cp16-bad-format", "exit", "", "", "", ["-o", "-H", "nosuch"]),
    ("cp17-bin-create", "strict", "", "", "", ["-o", "-H", "bin", "--quiet"]),
    # --version/--help: strict against the oracle now that the body embeds
    # cpio 2.15's own blocks (it used to print the coreutils 9.4 block). The
    # product dispatcher still answers BRANDED text for the exe, so what is
    # gated here is the rust2 body's own surface, exactly like find's
    # fd001/fd003.
    ("cp18-version", "strict", "", "", "", ["--version"]),
    ("cp19-help", "strict", "", "", "", ["--help"]),
]


xxd_rows = [
    # ---- default dump: grouping, ASCII gutter, 8-digit lowercase offset ---
    ("xx01-default-stdin", "strict", "", "", "hello world 0123456789abcdef", []),
    ("xx02-default-file", "strict", "printf 'hello world 0123456789abcdef' > f",
     "", "", ["f"]),
    ("xx03-empty-input", "strict", "", "", "", []),
    ("xx04-dash-operand", "strict", "", "", "abc", ["-"]),
    ("xx05-high-bytes", "strict", "printf '\\000\\037\\040\\176\\177\\200\\377A' > f",
     "", "", ["f"]),
    # ---- -c columns -------------------------------------------------------
    ("xx06-c8", "strict", "", "", "hello world 0123456789abcdef", ["-c", "8"]),
    ("xx07-c32", "strict", "", "", "hello world 0123456789abcdef", ["-c", "32"]),
    ("xx08-c2", "strict", "", "", "abcd", ["-c", "2"]),
    # ---- -g grouping (2/4/8/16 all match; 0 and 1 do not - see note) ------
    ("xx09-g4", "strict", "", "", "hello world 0123456789abcdef", ["-g", "4"]),
    ("xx10-g8", "strict", "", "", "hello world 0123456789abcdef", ["-g", "8"]),
    ("xx11-g16", "strict", "", "", "hello world 0123456789abcdef",
     ["-g", "16"]),
    ("xx12-g4-c8", "strict", "", "", "hello world 0123456789abcdef",
     ["-g", "4", "-c", "8"]),
    # ---- -u upper-cases the DATA column only (address stays lower) --------
    ("xx13-upper", "strict", "", "", "hello world 0123456789abcdef",
     ["-u", "-c", "8"]),
    ("xx14-upper-default", "strict", "", "", "hello world 0123456789abcdef",
     ["-u"]),
    # ---- -p plain (30-byte default wrap, #1205) ---------------------------
    ("xx15-plain", "strict", "", "", "hello world 0123456789abcdef", ["-p"]),
    ("xx16-plain-c8", "strict", "", "", "hello world 0123456789abcdef",
     ["-p", "-c", "8"]),
    ("xx17-plain-upper", "strict", "", "", "hello world 0123456789abcdef",
     ["-p", "-u"]),
    ("xx18-plain-empty", "strict", "", "", "", ["-p"]),
    ("xx19-plain-256", "strict", "printf '\\000\\001\\002\\003\\004\\005\\006\\007"
     "\\010\\011\\012\\013\\014\\015\\016\\017' > f", "", "", ["-p", "f"]),
    # ---- -l length --------------------------------------------------------
    ("xx20-len4", "strict", "", "", "hello world 0123456789abcdef",
     ["-l", "4"]),
    ("xx21-len0", "strict", "", "", "hello", ["-l", "0"]),
    ("xx22-len-past-end", "strict", "", "", "abc", ["-l", "999"]),
    # ---- -o display offset (decimal matches; hex is a pre-existing gap) --
    ("xx23-offset255", "strict", "", "", "hello world", ["-o", "255", "-l", "4"]),
    # #1950: `-o` now parses strtoul base 0 (probed 2026-12-06 as the gap,
    # closed 2026-12-16).
    ("xx24-offset-hex", "strict", "", "", "hello world", ["-o", "0x10", "-l", "4"]),
    # ---- -i C include output ---------------------------------------------
    ("xx25-include-file", "strict", "printf 'hi' > f", "", "", ["-i", "f"]),
    ("xx26-include-stdin", "strict", "", "", "hi", ["-i"]),
    ("xx27-include-name", "strict", "", "", "hi", ["-i", "-n", "myname"]),
    ("xx28-include-multiline", "strict",
     "printf 'abcdefghijklmnopqrstuvwx' > f", "", "", ["-i", "f"]),
    ("xx29-include-empty", "strict", "", "", "", ["-i"]),
    ("xx30-include-c8", "strict", "printf 'abcdefghijklmnopqrstuvwx' > f", "",
     "", ["-i", "-c", "8", "f"]),
    # ---- -r reverse: plain decode, normal decode, and the round trip ------
    ("xx31-rev-plain", "strict", "", "", "68656c6c6f", ["-r", "-p"]),
    ("xx32-rev-normal", "strict", "", "", "00000000: 4142 43", ["-r"]),
    # The huntype port (#1950) ends the data column after cols decoded bytes
    # and skips the rest of the line like xxd.c, so the round trip is strict
    # for every gutter now (xx35 pins the all-hex one); xx33's fixture keeps
    # its non-hex gutter as a decode-only pin.
    ("xx33-rev-roundtrip", "strict",
     "printf '\\000\\001\\002\\037\\040\\176\\177\\310\\377ABC' > b.bin; "
     "xxd b.bin > h.txt", "", "",
     ["-r", "h.txt"]),
    ("xx34-rev-outfile", "strict",
     "printf 'hello' > f; xxd f > h.txt", "", "",
     ["-r", "h.txt", "o.bin"]),
    # Probe 2026-12-06, closed by #1950: the ASCII gutter is line garbage to
    # huntype - data ends after cols decoded bytes, so an all-hex gutter
    # round-trips cleanly.
    ("xx35-rev-hex-gutter", "strict",
     "printf 'hello world 0123456789abcdef' > f; xxd f > h.txt", "", "",
     ["-r", "h.txt"]),
    # ---- -r -s: the address gap is zero-filled (item 9; GNU emits four
    # NULs then AB).
    ("xx36-rev-seek-gap", "strict", "", "", "00000000: 4142", ["-r", "-s", "4"]),
    # ---- #1950 faces implemented (probed byte-identical, 2026-12-16) ------
    # -b bits dump (item 1); the -c4 form, the 6-column default and -g in
    # bits mode; -r -b shares huntype.
    ("xx37-bits-c4", "strict", "", "", "hello", ["-b", "-c", "4"]),
    ("xx54-bits-default-c6", "strict", "", "", "abcdefghij", ["-b"]),
    ("xx55-bits-g2-c8", "strict", "", "", "hello world",
     ["-b", "-g", "2", "-c", "8"]),
    ("xx56-bits-reverse", "strict", "", "",
     "@ESC@00000000: 01101000 01100101\\n", ["-r", "-b"]),
    # -e little-endian dump (item 2): default groups of 4, partial trailing
    # groups sit at their xor-computed cell, -g powers of two, and the
    # non-power-of-2 usage error (rc 1).
    ("xx38-le-c8", "exit", "", "", "hello world 0123456789abcdef",
     ["-e", "-c", "8"]),
    ("xx57-e-partial-group", "exit", "", "", "abc", ["-e", "-c", "4"]),
    ("xx58-e-g2", "exit", "", "", "0123456789abcdef",
     ["-e", "-g", "2", "-c", "16"]),
    ("xx59-e-g3-error", "strict", "", "", "hi", ["-e", "-g", "3"]),
    ("xx60-e-reverse-error", "strict", "", "", "00000000: 4142", ["-e", "-r"]),
    # -d decimal addresses.
    ("xx39-decimal", "strict", "", "", "hello", ["-d"]),
    ("xx61-decimal-o170", "strict", "", "", "hi", ["-d", "-o", "170"]),
    # -v answers the oracle's version line on stderr (diagnostic, not
    # gated), rc 0 on both sides (item 4); stdout+rc are the contract.
    ("xx40-version", "strict", "", "", "", ["-v"]),
    # -c 0 / garbage re-default to the type default; over the 256-column cap
    # or negative is a usage error rc 1; strtol base 0 spellings (item 6).
    ("xx41-cols-zero", "strict", "", "", "hello", ["-c", "0"]),
    ("xx41a-cols-garbage", "strict", "", "", "hello", ["-c", "x"]),
    ("xx41b-cols-over", "strict", "", "", "hello", ["-c", "257"]),
    ("xx41c-cols-neg", "strict", "", "", "hello", ["-c", "-3"]),
    ("xx41d-cols-hex", "strict", "", "", "hello world 0123456789abcdef",
     ["-c", "0x10"]),
    ("xx41e-cols-octal", "strict", "", "", "hello world 0123456789abcdef",
     ["-c", "010"]),
    # -g 0 clamps to the line width, -g -N re-defaults like the -1 sentinel,
    # -g 1 separates every byte (item 7).
    ("xx42-group-zero", "strict", "", "", "hello world", ["-g0"]),
    ("xx43-group-one", "strict", "", "", "hello", ["-g", "1", "-c", "8"]),
    ("xx42a-group-neg", "strict", "", "", "hello world", ["-g", "-3"]),
    ("xx42b-group-hex", "strict", "", "", "hello world 0123456789abcdef",
     ["-g", "0x2"]),
    # -c 7 keeps the fixed-width data area.
    ("xx44-c7-spacing", "strict", "", "", "hello world 0123456789abcdef",
     ["-c", "7"]),
    # -u upper-cases the data face only (item 8); -i -u also spells 0X.
    ("xx45-include-upper-prefix", "strict", "printf 'hi' > f", "", "",
     ["-i", "-u", "f"]),
    ("xx45a-upper-e", "exit", "", "", "0123456789abcdef", ["-u", "-e"]),
    # -s seek forms: the displayed address advances with the seek (item 5),
    # incl. strtol base 0 spellings, +rel, -from-end and the -o interaction.
    ("xx46-seek-abs", "strict", "", "", "hello world 0123456789abcdef", ["-s", "5"]),
    ("xx47-seek-plus", "strict", "", "", "hello world",
     ["-s", "+5", "-l", "4"]),
    ("xx48-seek-from-end", "strict", "printf 'hello world' > input", "", "", ["-s", "-5", "input"]),
    ("xx49-seek-hex", "strict", "", "", "hello world 0123456789abcdef",
     ["-s", "0x10", "-l", "4"]),
    ("xx50-seek-past-end", "strict", "", "", "hello", ["-s", "999"]),
    ("xx50a-seek-octal", "strict", "", "", "hello world", ["-s", "010"]),
    ("xx50b-seek-o", "strict", "", "", "hello world", ["-s", "5", "-o", "3"]),
    # -s -N past the start cannot seek: rc 4 (FILE face; the gate's .stdin
    # redirect gives the oracle a seekable fd, the same face the driver's
    # buffered stdin model implements).
    ("xx50c-seek-neg-over", "strict", "", "", "hello", ["-s", "-999"]),
    # -o strtoul base 0 with unsigned wraparound.
    ("xx50d-o-neg-wrap", "strict", "", "", "hi", ["-o", "-5"]),
    # -a autoskip (item 3): a run of two zero lines prints in full, three or
    # more mid-stream collapse to the first line plus '*', and the
    # end-of-input flush shows the tail line - including the three-line
    # quirk where the flush prints all three.
    ("xx62-autoskip-run2", "strict", "", "",
     "@ESC@\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000AB", ["-a"]),
    ("xx63-autoskip-run3", "strict", "", "",
     "@ESC@\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000AB", ["-a"]),
    ("xx64-autoskip-eof2", "strict", "", "",
     "@ESC@\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000", ["-a"]),
    ("xx65-autoskip-eof3", "strict", "", "",
     "@ESC@\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000", ["-a"]),
    ("xx66-autoskip-eof4", "strict", "", "",
     "@ESC@\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000", ["-a"]),
    ("xx67-autoskip-partial", "strict", "", "",
     "@ESC@\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000", ["-a"]),
    ("xx68-autoskip-mixed", "strict", "", "",
     "@ESC@\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000AB\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000\\000"
     "\\000\\000\\000\\000\\000\\000\\000CD", ["-a"]),
    # ---- infile operand failure: vim xxd says
    # "xxd: nosuch: No such file or directory" and exits 2 (item 10); the
    # driver's wording is this platform's strerror, so stdout+rc gate.
    ("xx51-missing-file", "strict", "", "", "", ["nosuch"]),
    # ---- outfile operand for every dump type (item 11) --------------------
    ("xx69-outfile-dump", "strict", "printf 'hi' > f", "", "",
     ["f", "o.bin"]),
    # ---- reverse faces (item 9): xxd.c addresses the OUTPUT - every gap
    # first fseeks it and only NUL-pads when the seek fails. With stdout
    # redirected to the gate's .out file a backwards address rewinds and
    # overwrites in place, rc 0 (xx71: the 42 lands at 0 over the seek);
    # rc 5 is left to a target below 0 (xx74; -s -4 with address 4 is 0).
    ("xx70-rev-sneg", "strict", "", "", "00000004: 4142", ["-r", "-s", "-4"]),
    ("xx71-rev-back-rewinds", "strict", "", "",
     "@ESC@00000004: 41\\n00000000: 42\\n", ["-r"]),
    # Garbage that spells hex is an address: "garbage" reads as 0xa, "here"
    # leaves 0xba there, and the real first line then rewinds to 0.
    ("xx72-rev-garbage-rewinds", "strict", "", "",
     "@ESC@garbage here\\n00000000: 4142 43  hello\\n   \\n00000002: xxxx\\n",
     ["-r"]),
    # An address with no data seeks and never extends the output.
    ("xx73-rev-nodata-empty", "strict", "", "", "00000064: zz", ["-r"]),
    # A target below 0 cannot be reached: rc 5, nothing written.
    ("xx74-rev-negative-address", "strict", "", "",
     "fffffffffffffff0: 41", ["-r"]),
    ("xx75-rev-sneg-negative", "strict", "", "", "00000000: 4142",
     ["-r", "-s", "-4"]),
    # The outfile operand on the reverse path takes the two-operand form
    # `xxd -r [opts] - pre`: with a single operand -r reads it as the
    # INFILE. The gate scores stdout and rc only, so these rows pin the
    # exit code and the empty stdout - rc 0 for a gap, a rewind and an
    # address without data (rows the base passes as well), rc 5 for a
    # target below 0 (xx79, xx91) and rc 3 when the outfile cannot be
    # created (xx92). The patched bytes of `pre` are pinned by the rust2
    # unit test reverse_patches_the_outfile_in_place, not by the gate.
    ("xx76-rev-outfile-gap", "strict", "printf 'xxxxxxxx' > pre", "",
     "00000002: 4344", ["-r", "-", "pre"]),
    ("xx77-rev-outfile-back", "strict", "printf 'xxxxxxxx' > pre", "",
     "@ESC@00000004: 41\\n00000000: 42\\n", ["-r", "-", "pre"]),
    ("xx78-rev-outfile-nodata", "strict", "printf 'xxxxxxxx' > pre", "",
     "00000064: zz", ["-r", "-", "pre"]),
    ("xx79-rev-outfile-sneg", "strict", "printf 'xxxxxxxx' > pre", "",
     "00000000: 4142", ["-r", "-s", "-4", "-", "pre"]),
    ("xx91-rev-outfile-negaddr", "strict", "printf 'xxxxxxxx' > pre", "",
     "fffffffffffffff0: 41", ["-r", "-", "pre"]),
    ("xx92-rev-outfile-create-fail", "strict", "", "",
     "00000000: 4142", ["-r", "-", "nodir/out"]),
    # ---- -s sign faces (item 5): `+-N` is fseek(-N, SEEK_CUR) on an input
    # still at position 0 - never reached, rc 4; `++N` is N from the start
    # and `-+N` N bytes before the end.
    ("xx80-s-plus-minus", "strict", "", "", "hello world", ["-s", "+-5"]),
    ("xx81-s-plus-minus-attached", "strict", "", "", "hello world", ["-s+-5"]),
    ("xx82-s-plus-minus-zero", "strict", "", "", "hello", ["-s", "+-0"]),
    ("xx83-s-plus-plus", "strict", "", "", "hello world", ["-s", "++5"]),
    ("xx84-s-minus-plus", "strict", "", "", "hello world", ["-s", "-+5"]),
    # ---- -c/-g are int-typed in xxd.c: the strtol value is cut to 32 bits,
    # so 2^32 + 16 is sixteen columns, 2^32 + 8 is eight and 2^31 is
    # INT_MIN (rc 1); the LONG_MIN of a negative overflow arrives as 0,
    # the type default.
    ("xx85-c-int-wrap", "strict", "", "", "hello world 0123456789abcdef",
     ["-c", "4294967312"]),
    ("xx86-c-int-neg-wrap", "strict", "", "", "hello world 0123456789abcdef",
     ["-c", "-4294967280"]),
    ("xx87-c-int-min", "strict", "", "", "hello world 0123456789abcdef",
     ["-c", "2147483648"]),
    ("xx88-c-int-neg-overflow", "strict", "", "",
     "hello world 0123456789abcdef", ["-c", "-99999999999999999999"]),
    ("xx89-c-int-eight", "strict", "", "", "hello world 0123456789abcdef",
     ["-c", "8589934600"]),
    ("xx90-g-int-wrap", "strict", "", "", "hello world 0123456789abcdef",
     ["-g", "4294967300"]),
    # ---- 1.x product-face spellings the #1950 port regressed (#2204 review):
    # the base table's long-option abbreviations (GNU reads --rev as -r and
    # --c 8 as -c 8, so these rows are strict: the driver, the product and the
    # oracle agree on them), the malformed inline long values (the 1.x table
    # and the oracle both answer rc 1: unparsable values are the usage block,
    # --cols=0 is the column error), and --help=x / --help= (usage, rc 1).
    # Every row was red on the ababa4fc product (rc 0 or "unrecognized
    # option"); they are green on both faces after the fix.
    ("xx93-abbrev-rev", "strict", "", "", "00000000: 4142", ["--rev"]),
    ("xx94-abbrev-pl", "strict", "", "", "hello world 0123456789abcdef",
     ["--pl"]),
    ("xx95-abbrev-up", "strict", "", "", "hello world 0123456789abcdef",
     ["--up"]),
    ("xx96-abbrev-in", "strict", "", "", "hello world 0123456789abcdef",
     ["--in"]),
    ("xx97-abbrev-c", "strict", "", "", "hello world 0123456789abcdef",
     ["--c", "8"]),
    ("xx98-abbrev-g", "strict", "", "", "hello world 0123456789abcdef",
     ["--g", "2"]),
    ("xx99-abbrev-l", "strict", "", "", "hello world 0123456789abcdef",
     ["--l", "4"]),
    ("xx100-abbrev-s", "strict", "", "", "hello world 0123456789abcdef",
     ["--s", "4"]),
    ("xx101-abbrev-o", "strict", "", "", "hello world 0123456789abcdef",
     ["--o", "4"]),
    ("xx102-abbrev-n", "strict", "", "", "hello world 0123456789abcdef",
     ["--n", "x"]),
    ("xx103-help-eq-empty", "strict", "", "", "hello", ["--help="]),
    ("xx104-help-eq-x", "strict", "", "", "hello", ["--help=x"]),
    ("xx105-cols-eq-x", "strict", "", "", "hello world", ["--cols=x"]),
    ("xx106-cols-eq-8x", "strict", "", "", "hello world", ["--cols=8x"]),
    ("xx107-cols-eq-zero", "strict", "", "", "hello world", ["--cols=0"]),
    ("xx108-cols-eq-empty", "strict", "", "", "hello world", ["--cols="]),
    ("xx109-cols-eq-plus", "strict", "", "", "hello world", ["--cols=+8"]),
    ("xx110-cols-eq-hex", "strict", "", "", "hello world", ["--cols=0x8"]),
    ("xx111-group-eq-x", "strict", "", "", "hello world", ["--group=x"]),
    ("xx112-group-eq-hex", "strict", "", "", "hello world", ["--group=0x2"]),
    ("xx113-offset-eq-x", "strict", "", "", "hello world", ["--offset=x"]),
    ("xx114-offset-eq-plus", "strict", "", "", "hello", ["--offset=+5"]),
    ("xx115-seek-eq-x", "strict", "", "", "hello world", ["--seek=x"]),
    ("xx116-seek-eq-plus", "strict", "", "", "hello world", ["--seek=+5"]),
    ("xx117-len-eq-x", "strict", "", "", "hello world", ["--len=x"]),
    ("xx118-len-eq-4x", "strict", "", "", "hello world", ["--len=4x"]),
    ("xx119-len-eq-empty", "strict", "", "", "hello world", ["--len="]),
    # `--ver`/`--v` are the 1.x version abbreviations: the 1.x product and
    # the oracle both exit 0 (the product prints the branded banner on
    # stdout, the oracle the version line on stderr, so the row is `exit`
    # mode: status only, stdout platform-form-bound).
    ("xx120-version-abbrev", "exit", "", "", "hello", ["--ver"]),
    ("xx121-version-abbrev-v", "exit", "", "", "hello", ["--v"]),
    # ---- branded dispatcher surface (the sole --help/--version stay C++) --
    ("xx52-help", "win", "", "", "", ["--help"]),
    ("xx53-version", "win", "", "", "", ["--version"]),
]
pldd_rows = [
    ("pd01-missing-pid", "exit", "", "", "", []),
    ("pd02-invalid-pid", "exit", "", "", "", ["not-a-pid"]),
    ("pd03-zero-pid", "exit", "", "", "", ["0"]),
    ("pd04-help", "win", "", "", "", ["--help"]),
    ("pd05-version", "win", "", "", "", ["-V"]),
    # R2 round-2: the -n positive case. @SELF_PID@ parks a `sleep` in each
    # side's own process table, so the operand names a live process on the
    # oracle AND on the Windows sides (one side's pid number would be a
    # fabricated target in the other's table). win: the module list is
    # platform-inherent (glibc prints DSOs, Windows prints DLLs).
    ("pd06-name-live-pid", "win", "", "", "", ["-n", "@SELF_PID@"]),
    # R2 round-2: a nonexistent PID is the module-walk failure path (an
    # unreaped/unopenable target): rc 1, no stdout. exit mode — the
    # diagnostic text is the platform's strerror, the status is the contract.
    ("pd07-nonexistent-pid", "exit", "", "", "", ["2147483647"]),
    # R2 round-2: pldd takes exactly one PID; a second operand is the usage
    # error (glibc argp: rc 1 here, not 64 — that is the option-error status).
    ("pd08-multi-pid", "exit", "", "", "", ["1", "2"]),
]


UPD_FIXTURE = (
    "mkdir -p t/sub t/skip; printf 'x' > t/one.txt; "
    "printf 'y' > t/sub/two.txt; printf 'z' > t/skip/three.txt"
)


updatedb_rows = [
    # ---- strict: getopt shapes every updatedb spells alike ----
    # probed: plocate "updatedb: unrecognized option '--bogus'", rc 1, empty
    # stdout; 4.10.0 script: "updatedb: invalid option --bogus", rc 1.
    ("up01-bogus-long", "strict", "", "", "", ["--bogus"]),
    # plocate "invalid option -- 'Z'"; 4.10.0 "invalid option -Z"; both rc 1.
    ("up02-bogus-short", "strict", "", "", "", ["-Z"]),
    # The four value options this port shares with plocate, given no value.
    # plocate: "option '--output' requires an argument" / "option requires an
    # argument -- 'e'", rc 1, empty stdout - byte-identical diagnostics.
    ("up03-output-no-value", "strict", "", "", "", ["--output"]),
    ("up04-prunepaths-no-value", "strict", "", "", "", ["--prunepaths"]),
    ("up05-e-no-value", "strict", "", "", "", ["-e"]),
    ("up06-o-no-value", "strict", "", "", "", ["-o"]),
    # A long option that takes no value, given one. plocate words this
    # "option '--help' doesn't allow an argument" (rc 1); the 4.10.0 script
    # splits on '=' before matching and exits 0, which is the up19 note row.
    ("up07-help-with-argument", "strict", "", "", "", ["--help=x"]),
    # ---- win: the port's own help/version surface (brand/table divergence) ----
    ("up08-help", "win", "", "", "", ["--help"]),
    ("up09-version", "win", "", "", "", ["--version"]),
    # ---- win: the documented walk over a fixture, Rust vs C++ ----
    # -x prunes a directory by NAME; the probe confirmed skip/ is absent from
    # both sides' databases and every kept path matches byte for byte.
    ("up10-walk-exclude-dir", "win", UPD_FIXTURE, "", "", ["-d", "t", "-x", "skip", "-o", "out.db"]),
    # -e prunes entries whose PATH contains the pattern (same fixture).
    ("up11-walk-exclude-path", "win", UPD_FIXTURE, "", "", ["-d", "t", "-e", "skip", "-o", "out.db"]),
    # --localpaths walks several roots (semicolon list); both faces agree.
    ("up12-walk-multi-root", "win", UPD_FIXTURE, "", "", ["--localpaths=t;t/sub", "-o", "out.db"]),
    # -v wording: "Walking <root>...", "Found N paths. Database written to X."
    ("up13-verbose", "win", UPD_FIXTURE, "", "", ["-d", "t", "-v", "-o", "out.db"]),
    # a missing root reports "<root>: <reason>" and exits 1.
    ("up14-missing-root", "win", UPD_FIXTURE, "", "", ["-d", "absent", "-o", "out.db"]),
    # a directory as the output operand: the atomic rename fails, rc 1.
    ("up15-output-is-directory", "win", UPD_FIXTURE, "", "", ["-d", "t", "-o", "t"]),
    # the default database location rides LOCALAPPDATA (a Windows contract
    # with no oracle at all); both faces must agree on the status.
    ("up16-default-database-location", "win", UPD_FIXTURE, "LOCALAPPDATA=la", "", ["-d", "t"]),
    # ---- note: measured deviations, each registered in note-registry.tsv ----
    # `--` and `-` are operands to this port (rc 0, walk of the default root);
    # plocate exits 1 for both ("unexpected operand on command line" and a
    # lone "-" is an operand it rejects). Measured 2026-12-06.
    ("up17-dashdash-operand", "note", UPD_FIXTURE, "", "", ["--", "-o", "out.db"]),
    ("up18-single-dash-operand", "note", UPD_FIXTURE, "", "", ["-", "-o", "out.db"]),
    # findutils 4.10.0 splits on '=' BEFORE matching, so upstream answers rc 0
    # while this port (like plocate) reports the stray argument.
    ("up19-findutils-help-eq", "note", "", "", "", ["--help=extra"]),
    # a bare operand is not a walk root here (the predecessor read only
    # -d/--directory); plocate rejects the operand outright.
    ("up20-bare-operand-is-not-a-root", "note", UPD_FIXTURE, "", "", ["t", "-o", "out.db"]),
    # an empty result is reported ("new database would be empty"), rc stays 0,
    # and no database is written. Both implementations say this in words that
    # only resemble each other (plocate: "updatedb: No files found"), and no
    # oracle shares this port's --prunepaths separator, so the row records the
    # port's own contract instead of claiming parity.
    ("up21-empty-database", "note", UPD_FIXTURE, "", "", ["-d", "t/skip", "--prunepaths=t/skip", "-o", "out.db"]),
]


LOC_DB = "printf 'proj/src/main.rs\\nproj/docs/README.md\\nproj/tests/a.rs\\n' > plain.db"


def _l(cid, mode, args, setup=""):
    return (cid, mode, setup, "", "", list(args))


locate_rows = [
    # ---- strict: diagnostics worded identically by plocate and mlocate ----
    _l("loc01-no-pattern", "strict", []),
    _l("loc02-bogus-long", "strict", ["--bogus"]),
    _l("loc03-bogus-short", "strict", ["-Z"]),
    _l("loc04-help-eq-arg", "strict", ["--help=x"]),
    _l("loc05-limit-bad", "strict", ["-l", "x", "pat"]),
    _l("loc06-limit-negative", "strict", ["-l", "-1", "pat"]),
    _l("loc07-no-such-long", "strict", ["--no-such"]),
    _l("loc08-db-missing", "strict", ["-d", "nosuch.db", "pat"]),
    _l("loc09-db-missing-count", "strict", ["-c", "-d", "nosuch.db", "pat"]),
    # ---- win: help/version text (mlocate shape; no plocate comparison) ----
    _l("loc10-help", "win", ["--help"]),
    _l("loc11-help-short", "win", ["-h"]),
    _l("loc12-version", "win", ["--version"]),
    _l("loc13-version-short", "win", ["-V"]),
    # ---- win: documented option surface over a plain-line database ----
    _l("loc14-search", "win", ["-d", "plain.db", "rs"], LOC_DB),
    _l("loc15-count", "win", ["-c", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc16-basename", "win", ["-b", "-d", "plain.db", "main.rs"], LOC_DB),
    _l("loc17-ignore-case", "win", ["-i", "-d", "plain.db", "readme"], LOC_DB),
    _l("loc18-null", "win", ["-0", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc19-limit", "win", ["-l", "1", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc20-all", "win", ["-A", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc21-existing", "win", ["-e", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc22-non-existing", "win", ["-E", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc23-follow", "win", ["-L", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc24-mmap", "win", ["-m", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc25-nofollow", "win", ["-P", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc26-quiet", "win", ["-q", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc27-stdio", "win", ["-s", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc28-statistics", "win", ["-S", "-d", "plain.db"], LOC_DB),
    # -r/--regexp takes its pattern as the option argument (mlocate's
    # "regexp" longopt is required_argument, optstring "r:"), so the
    # pattern is the -r value, not a trailing operand.
    _l("loc29-regexp", "win", ["-r", "a\\.rs$", "-d", "plain.db"], LOC_DB),
    _l("loc30-wholename", "win", ["-w", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc31-print", "win", ["-p", "-d", "plain.db", "rs"], LOC_DB),
    _l("loc32-dashdash-pattern", "win", ["-d", "plain.db", "--", "--help"], LOC_DB),
]


def _t(cid, mode, args, setup="", stdin=""):
    return (cid, mode, setup, "", stdin, list(args))


time_rows = [
    # ---- --help / --version answered before any command runs ----
    _t("tm01-help", "strict", ["--help"]),
    _t("tm02-help-abbrev", "strict", ["--h"]),
    _t("tm03-help-long-abbrev", "strict", ["--hel"]),
    _t("tm04-short-h-invalid", "strict", ["-h"]),
    _t("tm05-version", "strict", ["--version"]),
    _t("tm06-version-short", "strict", ["-V"]),
    _t("tm07-version-abbrev", "strict", ["--vers"]),
    _t("tm08-help-extra", "strict", ["--help", "extra"]),
    _t("tm09-version-extra", "strict", ["--version", "extra"]),
    # ---- operand grammar: a program is mandatory ----
    _t("tm10-no-program", "strict", []),
    _t("tm11-dashdash-no-program", "strict", ["--"]),
    _t("tm12-output-no-arg", "strict", ["-o"]),
    _t("tm13-format-no-arg", "strict", ["-f"]),
    # ---- invalid option diagnostics (rc 125) ----
    _t("tm14-bogus-long", "strict", ["--bogus", "echo", "hi"]),
    _t("tm15-bogus-short", "strict", ["-Z", "echo", "hi"]),
    _t("tm16-posix-rejected", "strict", ["--posix", "echo", "hi"]),
    # ---- unresolvable command: rc 127, empty stdout ----
    _t("tm17-not-found", "strict", ["nosuchcmd123"]),
    # ---- report-selector precedence (stderr only, child stdout gated) ----
    _t("tm18-format", "strict", ["-f", "F%x", "echo", "hi"]),
    _t("tm19-portability", "strict", ["-p", "echo", "hi"]),
    _t("tm20-verbose", "strict", ["-v", "echo", "hi"]),
    _t("tm21-format-then-portability", "strict", ["-f", "F%x", "-p", "echo", "hi"]),
    _t("tm22-portability-then-format", "strict", ["-p", "-f", "F%x", "echo", "hi"]),
    _t("tm23-verbose-beats-format", "strict", ["-v", "-f", "F%x", "echo", "hi"]),
    # ---- -o FILE: the report leaves stderr, stdout is the child's ----
    _t("tm24-output-file", "strict", ["-o", "out.txt", "-f", "F%x", "echo", "hi"]),
    _t("tm25-append", "strict", ["-a", "-o", "out.txt", "-f", "F%x", "echo", "hi"]),
    _t("tm26-quiet-clean", "strict", ["-q", "echo", "hi"]),
    # ---- happy path: multi-arg command, child status propagation ----
    _t("tm27-two-args", "strict", ["echo", "hi", "there"]),
    _t("tm28-child-exit-one", "exit", ["sh", "-c", "exit 1"]),
    _t("tm29-child-exit-three", "exit", ["sh", "-c", "exit 3"]),
    _t("tm30-quiet-dirty", "exit", ["-q", "sh", "-c", "exit 1"]),
    _t("tm31-format-child-dirty", "exit", ["-f", "F%x", "sh", "-c", "exit 7"]),
    # ---- -- separates the options from the command ----
    _t("tm32-dashdash-command", "strict", ["--", "echo", "hi"]),
]


cygpath_rows = [
    # ---- path conversions: -u / -w / -m / default ----
    ("cg01-u-drive", "win", "", "", "", ["-u", r"C:\Users\Alice\file.txt"]),
    ("cg02-u-lower-drive", "win", "", "", "", ["-u", r"d:\work\a.txt"]),
    ("cg03-default-windows-to-unix", "win", "", "", "", [r"C:\Users\Alice"]),
    ("cg04-u-posix-passthrough", "win", "", "", "", ["-u", "/already/posix"]),
    ("cg05-u-extended-prefix", "win", "", "", "", ["-u", r"\\?\C:\x\y"]),
    ("cg06-u-extended-unc", "win", "", "", "", ["-u", r"\\?\UNC\srv\share\x"]),
    ("cg07-w-posix", "win", "", "", "", ["-w", "/c/Users/Alice/file.txt"]),
    ("cg08-w-cygdrive", "win", "", "", "", ["-w", "/cygdrive/d/work/a.txt"]),
    ("cg09-w-relative", "win", "", "", "", ["-w", "relative/path"]),
    ("cg10-m-cygdrive", "win", "", "", "", ["-m", "/cygdrive/d/work/a.txt"]),
    ("cg11-m-posix", "win", "", "", "", ["-m", "/c/Users/Alice/file.txt"]),
    ("cg12-long-unix", "win", "", "", "", ["--unix", r"C:\Users\Alice"]),
    ("cg13-long-windows", "win", "", "", "", ["--windows", "/c/x"]),
    ("cg14-long-mixed", "win", "", "", "", ["--mixed", "/c/x"]),
    # ---- -a absolute (its output embeds the per-side cwd, so only the
    # status is gated: an rc that depends on the cwd would be a harness bug) ----
    ("cg15-a-relative", "win", "", "", "", ["-a", "foo/bar"]),
    ("cg16-a-drive-already-absolute", "win", "", "", "", ["-a", r"C:\already\absolute"]),
    ("cg17-a-posix-relative", "win", "", "", "", ["-a", "rel/x"]),
    ("cg18-long-absolute", "win", "", "", "", ["--absolute", "/c/x"]),
    # ---- -d short form and -l / -s name forms ----
    ("cg19-d-drive", "win", "", "", "", ["-d", r"C:\Users\Alice"]),
    ("cg20-d-long-path", "win", "", "", "", ["-d", r"C:\Program Files"]),
    ("cg21-long-dos", "win", "", "", "", ["--dos", r"C:\Program Files"]),
    ("cg22-l-long-name", "win", "", "", "", ["-l", r"C:\Windows"]),
    ("cg23-s-short-name", "win", "", "", "", ["-s", r"C:\Program Files"]),
    ("cg24-d-and-l-combined", "win", "", "", "", ["-dl", r"C:\Users\Alice"]),
    ("cg25-long-long-name", "win", "", "", "", ["--long-name", "/c/Users/Alice"]),
    ("cg26-long-short-name", "win", "", "", "", ["--short-name", "/c/Users/Alice"]),
    # ---- list forms ----
    ("cg27-p-windows-list", "win", "", "", "", ["-p", r"C:\a;C:\b"]),
    ("cg28-p-unix-list", "win", "", "", "", ["-u", "-p", "/c/a:/c/b"]),
    ("cg29-p-empty-component", "win", "", "", "", ["-p", r"C:\a;;C:\b"]),
    ("cg30-p-trailing-sep", "win", "", "", "", ["-p", r"C:\a;"]),
    ("cg31-long-path-list", "win", "", "", "", ["-w", "--path", "/c/a:/c/b"]),
    # ---- special folders: each prints one directory and takes no operand ----
    ("cg32-A-allusers-no-operand", "win", "", "", "", ["-A"]),
    ("cg33-D-desktop", "win", "", "", "", ["-D"]),
    ("cg34-W-windir", "win", "", "", "", ["-W"]),
    ("cg35-U-proc-cygdrive", "win", "", "", "", ["-U", r"C:\Users\Alice"]),
    ("cg36-U-with-desktop", "win", "", "", "", ["-U", "-D"]),
    ("cg37-H-homeroot", "win", "", "", "", ["-H"]),
    ("cg38-S-sysdir", "win", "", "", "", ["-S"]),
    ("cg39-long-desktop", "win", "", "", "", ["--desktop"]),
    ("cg40-long-windir", "win", "", "", "", ["--windir"]),
    ("cg41-allusers-desktop", "win", "", "", "", ["--allusers", "--desktop"]),
    # ---- -t type / -C codepage ----
    ("cg42-t-windows", "win", "", "", "", ["-t", "windows", "/c/x"]),
    ("cg43-t-mixed", "win", "", "", "", ["-t", "mixed", "/c/x"]),
    ("cg44-t-dos", "win", "", "", "", ["-t", "dos", "/c/x"]),
    ("cg45-t-unix", "win", "", "", "", ["-t", "unix", r"C:\x"]),
    ("cg46-t-upper-case", "win", "", "", "", ["-t", "WINDOWS", "/c/x"]),
    ("cg47-t-bogus", "win", "", "", "", ["-t", "bogus", "/c/x"]),
    ("cg48-t-empty-value", "win", "", "", "", ["-t", "", "/c/x"]),
    ("cg49-long-type-eq", "win", "", "", "", ["--type=windows", "/c/x"]),
    ("cg50-C-codepage", "win", "", "", "", ["-C", "65001", "/c/x"]),
    ("cg51-C-missing-value", "win", "", "", "", ["-C"]),
    ("cg52-lowercase-c-invalid", "win", "", "", "", ["-c", "65001", "/c/x"]),
    # ---- -f file input (setup materialises the list on each side) ----
    # The setup keeps the C++ body's one-path-per-line format; both faces read
    # the same file. -f - takes the list from stdin (the C++ bridge's
    # run_command_with_stdin path).
    ("cg53-f-file", "win",
     "printf 'C:\\\\work\\\\a.txt\\nD:\\\\work\\\\b.txt\\n' > paths.txt",
     "", "", ["-f", "paths.txt"]),
    ("cg54-f-stdin-dash", "win", "", "", r"C:\from\stdin", ["-f", "-"]),
    ("cg55-long-file-eq", "win",
     "printf 'C:\\\\work\\\\a.txt\\n' > paths.txt", "", "", ["--file=paths.txt"]),
    ("cg56-f-missing-file", "win", "", "", "", ["-f", "no-such-file"]),
    # ---- -i ignore and the empty-operand contract ----
    ("cg57-i-no-operand", "win", "", "", "", ["-i"]),
    ("cg58-i-empty-operand", "win", "", "", "", ["-i", "@EMPTY@"]),
    ("cg59-empty-operand", "win", "", "", "", ["@EMPTY@"]),
    ("cg60-missing-operand", "win", "", "", "", []),
    # ---- -M mode / -o / -F / output-type exclusivity ----
    ("cg61-M-mode", "win", "", "", "", ["-M", "/c/x"]),
    ("cg62-M-two-operands", "win", "", "", "", ["-M", "/c/a", "/c/b"]),
    ("cg63-o-option", "win", "", "", "", ["-o", "/c/x"]),
    ("cg64-F-folder", "win", "", "", "", ["-F", "5"]),
    ("cg65-long-option", "win", "", "", "", ["--option", "/c/x"]),
    ("cg66-long-folder-eq", "win", "", "", "", ["--folder=5"]),
    ("cg67-two-output-types", "win", "", "", "", ["-u", "-w", r"C:\x"]),
    ("cg68-three-output-types", "win", "", "", "", ["-u", "-w", "-m", "/c/x"]),
    ("cg69-type-and-unix", "win", "", "", "", ["-t", "windows", "-u", "/c/x"]),
    ("cg70-combined-uw-cluster", "win", "", "", "", ["-uw", r"C:\x"]),
    # ---- help / version / diagnostics ----
    ("cg71-help-long", "win", "", "", "", ["--help"]),
    ("cg72-help-extra", "win", "", "", "", ["--help", "extra"]),
    ("cg73-help-abbrev", "win", "", "", "", ["--hel"]),
    ("cg74-help-eq-arg", "win", "", "", "", ["--help=x"]),
    ("cg75-version-long", "win", "", "", "", ["--version"]),
    ("cg76-version-abbrev", "win", "", "", "", ["--vers"]),
    ("cg77-version-extra", "win", "", "", "", ["--version", "extra"]),
    ("cg78-V-uppercase-invalid", "win", "", "", "", ["-V"]),
    ("cg79-unknown-long", "win", "", "", "", ["--bogus"]),
    ("cg80-unknown-short", "win", "", "", "", ["-Z"]),
    ("cg81-unknown-long-eq-arg", "win", "", "", "", ["--bogus=x"]),
    # ---- operands / delimiters ----
    ("cg82-two-operands", "win", "", "", "", ["-u", r"C:\a", r"D:\b"]),
    ("cg83-dashdash-operand", "win", "", "", "", ["-u", "--", r"C:\x"]),
    ("cg84-dashdash-alone", "win", "", "", "", ["--"]),
    ("cg85-dash-operand", "win", "", "", "", ["-u", "-"]),
    # ---- the known divergence: bare -h (see the table note) ----
    ("cg86-h-short", "note", "", "", "", ["-h"]),
]


TREE_FX = ("mkdir -p treefx/sub treefx/empty; "
           "printf aaa > treefx/a.txt; "
           "printf cc > treefx/c.tmp; "
           "printf h > treefx/.hidden; "
           "printf b > treefx/sub/b.tmp")


tree_rows = [
    # ---- default listing shape: operands, no operands, the dot form ----
    # The listing body (branches, order, the N directories/M files report) is
    # what these rows exist to pin. Neither oracle can match on bytes (root
    # header spelling + report counting), so the row gates the exit status
    # that a successful walk must produce on every side.
    ("tr01-default-operand", "exit", TREE_FX, "", "", ["treefx"]),
    ("tr02-no-operand", "exit", TREE_FX, "", "", []),
    ("tr03-dot-operand", "exit", TREE_FX, "", "", ["."]),
    # ---- -a ----
    # On Windows the hidden fixture is a FILE_ATTRIBUTE_HIDDEN entry, on ext4 a
    # dotfile; both sides must accept the switch and exit 0.
    ("tr04-all", "exit", TREE_FX, "", "", ["-a", "treefx"]),
    # ---- -d ----
    ("tr05-dirs-only", "exit", TREE_FX, "", "", ["-d", "treefx"]),
    # ---- -L depth: the switch must parse and bound the walk ----
    ("tr06-depth-1", "exit", TREE_FX, "", "", ["-L", "1", "treefx"]),
    ("tr07-depth-2", "exit", TREE_FX, "", "", ["-L", "2", "treefx"]),
    # -L 0: upstream rejects it (tree.c: Level = strtoul(...)-1; Level < 0),
    # and the port now takes upstream's own n >= 1 bound, so both reject with
    # rc 1 and the same "Invalid level" wording: this row is an `exit` row,
    # promoted from `note` now that the port matches.
    ("tr08-depth-0", "exit", TREE_FX, "", "", ["-L", "0", "treefx"]),
    # A non-numeric level: both reject with rc 1. Upstream words it
    # "Invalid level, must be greater than 0." and so does the port; the C++
    # predecessor words it "invalid argument 'abc' for '-L'", but this row
    # gates the port against upstream, and both are 1.
    ("tr09-depth-nonnumeric", "exit", TREE_FX, "", "", ["-L", "abc", "treefx"]),
    # ---- -f full path prefix ----
    ("tr10-full-path", "exit", TREE_FX, "", "", ["-f", "treefx"]),
    # ---- -s size in bytes ----
    # Upstream prints [       3] (raw bytes in an 11-wide field) and the port
    # now matches that field shape; the switch parses and the walk succeeds on
    # both sides, so the status gates.
    ("tr11-size-bytes", "exit", TREE_FX, "", "", ["-s", "treefx"]),
    # ---- -h ----
    # The port registers -h/--human-readable with upstream's own psize field
    # shape, so the row is a normal exit row rather than the old note about a
    # bare -h falling through to --help.
    ("tr12-human-sizes", "exit", TREE_FX, "", "", ["-h", "treefx"]),
    # ---- --noreport ----
    # Upstream has it; the port registers no long option by that name and
    # exits 1 with "unrecognized option". note, registered.
    ("tr13-noreport", "note", TREE_FX, "", "", ["--noreport", "treefx"]),
    # ---- -i ----
    # Upstream's no-indent switch; the port does not implement it and rejects
    # the short option (rc 1). note, registered.
    ("tr14-no-indent", "note", TREE_FX, "", "", ["-i", "treefx"]),
    # ---- -C colour ----
    # -C now keys off the INJECTED isatty(1) (tree_with_meta), and the gate
    # driver composes the real stdout handle, so the gate rows redirect into a
    # file and see the uncoloured stream with rc 0 on both sides. The control
    # stays beside it: the default listing must also be uncoloured.
    ("tr15-color-piped", "exit", TREE_FX, "", "", ["-C", "treefx"]),
    # The control: the default listing must stay uncoloured, so it exits 0 on
    # both sides and carries no ANSI byte. Pinned as exit; the colour-on-tty
    # claim is pinned by the rust2 unit test (tree_colorize_uses_the_injected_tty)
    # because the gate harness always redirects.
    ("tr16-color-absent-default", "exit", TREE_FX, "", "", ["treefx"]),
    # ---- missing-directory diagnostic ----
    # Upstream: "nosuch  [error opening dir]" on stdout, 0 directories,
    # 0 files, and rc 2. The port reports "cannot access '...': No such file
    # or directory" and rc 1 -> note, registered (MASKED-DIVERGENCE: both the
    # stream and the status differ, and 2 is upstream's "serious trouble").
    ("tr17-missing-dir", "note", "", "", "", ["nosuch-tree-operand"]),
    # ---- empty directory ----
    # The fixture's empty/ is the zero-entry case: upstream prints the root and
    # "0 directories, 0 files" with rc 0, the port the same shape. Both 0, so
    # the row gates that an empty walk is not an error.
    ("tr18-empty-dir", "exit", TREE_FX, "", "", ["treefx/empty"]),
    # ---- option-surface controls that both oracles reject ----
    # These pin that the port did not invent option spellings upstream lacks.
    ("tr19-unknown-short", "exit", TREE_FX, "", "", ["-Z", "treefx"]),
    ("tr20-unknown-long", "exit", TREE_FX, "", "", ["--bogus-option", "treefx"]),
    # ---- -I / -P: the predecessor's CTest surface, gated on status ----
    # Bytes are form-bound like every other row, but a dropped value option
    # (the #2032 argopt shape) would still show up as a wrong status or a
    # wrong rc, so the exit-mode row is the cheap regression tripwire.
    ("tr21-exclude-pattern", "exit", TREE_FX, "", "", ["-I", "*.tmp", "treefx"]),
    ("tr22-include-pattern", "exit", TREE_FX, "", "", ["-P", "*.txt", "treefx"]),
    # ---- -t time sort and -o output file ----
    ("tr23-time-sort", "exit", TREE_FX, "", "", ["-t", "treefx"]),
    # -o writes the listing to a file instead of stdout; both sides exit 0 and
    # the file's presence/bytes are checked by the CTest #1214 (#o11 in the
    # predecessor) suite, because the gate harness cannot read a side-created
    # file back into its own scratch comparison.
    ("tr24-output-file", "exit", TREE_FX, "", "", ["-o", "tree-out.txt", "treefx"]),
    # An -o target whose parent does not exist: upstream exits 1 with
    # "invalid filename '<spelling>'", the predecessor and the port exit 1 with
    # "cannot open output file: <spelling>". Both 1 -> the status gates.
    ("tr25-output-file-unopenable", "exit", TREE_FX, "", "",
     ["-o", "no-such-dir-tree/out.txt", "treefx"]),
    # ---- multiple operands ----
    # Upstream prints each operand's block separated by a blank line; the port
    # and predecessor print "<root>\n\n" headers when there is more than one
    # target. Both exit 0.
    ("tr26-two-operands", "exit", TREE_FX, "", "",
     ["treefx", "treefx/empty"]),
    # ---- --help / --version: brand interception, Rust-vs-C++ status ----
    # Both sides exit 0 for each; the text differs (GNU banner vs the 1.x
    # WinuxCmd banner; the port's short TREE_HELP vs the dispatcher's
    # registration-generated block), so the row is `win`-style exit parity —
    # recorded as exit against upstream since upstream also exits 0.
    ("tr27-help", "exit", "", "", "", ["--help"]),
    ("tr28-version", "exit", "", "", "", ["--version"]),
    # ---- --dirsfirst (tree.c 2.1.1 topsort meta-sort, #1952 item 5) ----
    # Upstream's long-only meta-sort: directories sort ahead of files and the
    # selected base sort keeps ordering each class (tree.c dirsfirst() falls
    # through to basesort()). The fixture's alpha order interleaves files
    # between the two directories, so a port that silently drops the
    # meta-sort still exits 0 — the listing-order claim is pinned by the rust2
    # unit tests (tree_dirsfirst_lists_directories_before_files and
    # tree_dirsfirst_keeps_the_time_sort_inside_each_class), while the row
    # gates that the option parses and the walk succeeds on both sides.
    ("tr29-dirsfirst", "exit", TREE_FX, "", "", ["--dirsfirst", "treefx"]),
    # With -a the hidden file joins the file class: alpha order would be
    # .hidden, a.txt, c.tmp, empty, sub — dirsfirst must pull both directories
    # to the front on every side that implements the meta-sort.
    ("tr30-dirsfirst-all", "exit", TREE_FX, "", "", ["-a", "--dirsfirst", "treefx"]),
]


printf_rows = [
    # ---- conversions ----
    ("pf01-s", "strict", "", "", "", ["%s", "hello"]),
    ("pf02-two-strings", "strict", "", "", "", ["<%s><%s>", "a", "b"]),
    ("pf03-d-negative", "strict", "", "", "", ["%d", "-7"]),
    ("pf04-d-plus-sign", "strict", "", "", "", ["%d", "+9"]),
    ("pf05-i-alias", "strict", "", "", "", ["%i", "42"]),
    ("pf06-u-wraps-negative", "strict", "", "", "", ["%u", "-1"]),
    ("pf07-x-lowercase", "strict", "", "", "", ["%x", "255"]),
    ("pf08-x-negative-wraps", "strict", "", "", "", ["%x", "-1"]),
    ("pf09-X-uppercase", "strict", "", "", "", ["%X", "255"]),
    ("pf10-o-octal", "strict", "", "", "", ["%o", "8"]),
    ("pf11-c-first-byte", "strict", "", "", "", ["%c", "abc"]),
    ("pf12-c-empty-is-nul", "strict", "", "", "", ["%c", "@EMPTY@"]),
    ("pf13-c-missing-is-nul", "strict", "", "", "", ["%c"]),
    ("pf14-percent-literal", "strict", "", "", "", ["100%%"]),
    ("pf15-percent-after-s", "strict", "", "", "", ["%s%%", "x"]),
    ("pf16-char-constant", "strict", "", "", "", ["%d", "'A"]),
    # strtol base 0: a leading 0 is octal, 0x is hex, and neither prefix is
    # part of the digit run when it has no digits after it.
    ("pf17-char-constant-dquote", "strict", "", "", "", ["%d", '"A']),
    ("pf18-octal-argument", "strict", "", "", "", ["%d", "010"]),
    ("pf19-hex-argument", "strict", "", "", "", ["%d", "0x10"]),
    ("pf20-stops-at-garbage", "strict", "", "", "", ["%d", "12abc"]),

    # ---- width and precision ----
    ("pf21-width-right", "strict", "", "", "", ["[%5s]", "ab"]),
    ("pf22-width-left", "strict", "", "", "", ["[%-5s]", "ab"]),
    ("pf23-precision-truncates-s", "strict", "", "", "", ["[%.2s]", "abcdef"]),
    ("pf24-width-and-precision", "strict", "", "", "", ["[%5.2s]", "abcdef"]),
    ("pf25-precision-zero-s", "strict", "", "", "", ["[%.0s]", "abcdef"]),
    ("pf26-zero-pad", "strict", "", "", "", ["[%05d]", "42"]),
    ("pf27-plus-flag", "strict", "", "", "", ["[%+d]", "42"]),
    ("pf28-space-flag", "strict", "", "", "", ["[% d]", "42"]),
    ("pf29-zero-pad-negative", "strict", "", "", "", ["[%05d]", "-42"]),
    ("pf30-precision-int", "strict", "", "", "", ["[%.3d]", "42"]),
    # %.0d of 0 prints nothing at all (C's "precision zero, value zero").
    ("pf31-precision-int-zero", "strict", "", "", "", ["[%.0d]", "0"]),
    ("pf32-alt-x-prefix", "strict", "", "", "", ["[%#x]", "255"]),
    ("pf33-alt-o-prefix", "strict", "", "", "", ["[%#o]", "8"]),
    ("pf34-f-width-precision", "strict", "", "", "", ["[%8.3f]", "3.14159"]),
    ("pf35-f-left-adjust", "strict", "", "", "", ["[%-8.2f]", "3.14159"]),
    ("pf36-e-precision", "strict", "", "", "", ["[%.2e]", "1234.5"]),
    ("pf37-g-strips-zeros", "strict", "", "", "", ["[%g]", "0.0000123"]),
    ("pf38-g-significant-digits", "strict", "", "", "", ["[%.3g]", "3.14159"]),
    ("pf39-dynamic-width", "strict", "", "", "", ["[%*d]", "5", "42"]),
    ("pf40-dynamic-width-negative", "strict", "", "", "", ["[%*d]", "-5", "42"]),
    ("pf41-dynamic-precision", "strict", "", "", "", ["[%.*f]", "2", "3.14159"]),
    ("pf42-dynamic-width-and-precision", "strict", "", "", "",
     ["[%*.*f]", "8", "2", "3.14159"]),
    ("pf43-dynamic-precision-s", "strict", "", "", "", ["[%.*s]", "2", "abcdef"]),
    ("pf44-dynamic-width-zero", "strict", "", "", "", ["[%*d]", "0", "7"]),

    # ---- escapes ----
    ("pf45-newline-tab", "strict", "", "", "", ["a\\nb\\tc"]),
    ("pf46-backslash", "strict", "", "", "", ["a\\\\b"]),
    ("pf47-nul", "strict", "", "", "", ["a\\0b"]),
    ("pf48-octal-escape", "strict", "", "", "", ["\\101\\102"]),
    ("pf49-octal-no-leading-zero", "strict", "", "", "", ["\\0101"]),
    ("pf50-hex-escape", "strict", "", "", "", ["\\x41\\x42"]),
    ("pf51-hex-one-digit", "strict", "", "", "", ["\\x9"]),
    # GNU print_esc: \x with no hex digit is fatal (rc 1), the bytes before
    # it still reach stdout, and the message names the escape kind.
    ("pf52-hex-no-digits-fatal", "strict", "", "", "", ["a\\xg"]),
    # ...while an unknown escape echoes the backslash *and* the character.
    ("pf53-unknown-escape-literal", "strict", "", "", "", ["a\\qb"]),
    ("pf54-unicode-four-digits", "strict", "", "", "", ["\\u00e9"]),
    ("pf55-unicode-eight-digits", "strict", "", "", "", ["\\U0001F600"]),
    ("pf56-unicode-too-few-digits", "strict", "", "", "", ["\\u12"]),
    ("pf57-unicode-surrogate-fatal", "strict", "", "", "", ["\\ud800"]),
    ("pf58-escape-c-in-format", "strict", "", "", "", ["left\\cright"]),
    ("pf59-escape-c-after-arg", "strict", "", "", "",
     ["%s\\c%s", "left", "right"]),
    # A trailing lone backslash is printed verbatim.
    ("pf60-trailing-backslash", "strict", "", "", "", ["a\\"]),

    # ---- b vs s argument reuse ----
    ("pf61-s-format-reuse", "strict", "", "", "", ["%s\\n", "a", "b", "c"]),
    ("pf62-two-conversions-reuse", "strict", "", "", "",
     ["%s=%s\\n", "a", "1", "b", "2"]),
    ("pf63-b-interprets-escapes", "strict", "", "", "", ["%b", "a\\tb"]),
    ("pf64-b-octal-0-form", "strict", "", "", "", ["%b", "\\0101"]),
    # %b keeps the bash-compatible bare \ooo extension GNU documents as an
    # "undocumented extension" in print_esc.
    ("pf65-b-octal-bare-form", "strict", "", "", "", ["%b", "\\101"]),
    ("pf66-b-and-s-mixed", "strict", "", "", "",
     ["%s|%b\\n", "s\\t", "b\\t"]),
    ("pf67-b-stops-output", "strict", "", "", "",
     ["%b%s", "left\\cright", "later"]),
    # Three arguments against two conversions: the second pass renders the
    # trailing %s with the empty default.
    ("pf68-reuse-leaves-gap", "strict", "", "", "",
     ["%s %s\\n", "a", "b", "c"]),
    ("pf69-no-directive-excess-warning", "strict", "", "", "",
     ["plain\\n", "extra"]),
    ("pf70-escape-percent-ignores-arg", "strict", "", "", "", ["%%s", "x"]),

    # ---- missing arguments ----
    ("pf71-s-missing-empty", "strict", "", "", "", ["%s"]),
    ("pf72-d-missing-zero", "strict", "", "", "", ["%d"]),
    ("pf73-partial-missing", "strict", "", "", "", ["%s|%d|%x", "a"]),
    ("pf74-width-missing-arg", "strict", "", "", "", ["[%5s]"]),
    ("pf75-precision-missing-arg", "strict", "", "", "", ["[%.2s]"]),
    ("pf76-dynamic-width-missing", "strict", "", "", "", ["[%*d]"]),

    # ---- %q shell quoting ----
    ("pf77-q-plain", "strict", "", "", "", ["%q", "plain"]),
    ("pf78-q-space", "strict", "", "", "", ["%q", "a b"]),
    ("pf79-q-single-quote", "strict", "", "", "", ["%q", "a'b"]),
    ("pf80-q-empty", "strict", "", "", "", ["%q", "@EMPTY@"]),
    ("pf81-q-dollar", "strict", "", "", "", ["%q", "$x"]),
    ("pf82-q-tilde", "strict", "", "", "", ["%q", "~x"]),
    ("pf83-q-missing", "strict", "", "", "", ["%q"]),

    # ---- invalid directives: rc 1, no stdout, directive quoted whole ----
    ("pf84-invalid-y", "strict", "", "", "", ["%y", "1"]),
    ("pf85-invalid-bare-percent", "strict", "", "", "", ["%", "1"]),
    ("pf86-invalid-precision-c", "strict", "", "", "", ["%.0c", "x"]),
    ("pf87-invalid-width-b", "strict", "", "", "", ["%5b", "ab"]),
    ("pf88-invalid-hash-s", "strict", "", "", "", ["%#s", "ab"]),
    ("pf89-invalid-zero-s", "strict", "", "", "", ["%0s", "ab"]),
    ("pf90-invalid-after-output", "strict", "", "", "", ["x%y", "1"]),
    ("pf91-invalid-quote-x", "strict", "", "", "", ["%'x", "255"]),

    # ---- -- handling ----
    ("pf92-dashdash-then-format", "strict", "", "", "",
     ["--", "%s", "x"]),
    ("pf93-dashdash-alone", "strict", "", "", "", ["--"]),
    ("pf94-dashdash-literal-format", "strict", "", "", "", ["--", "plain"]),
    ("pf95-dash-is-operand", "strict", "", "", "", ["%s", "-"]),
    # After the format, -v is data (GNU has no -v at all).
    ("pf96-dash-v-operand", "strict", "", "", "",
     ["%s\\n", "-v", "x"]),

    # ---- the rest of the measured surface ----
    ("pf99-int-overflow-warns", "strict", "", "", "",
     ["%d", "9223372036854775808"]),
    ("pf100-neg-overflow-warns", "strict", "", "", "",
     ["%d", "-9223372036854775809"]),
    ("pf101-float-inf", "strict", "", "", "", ["%f", "inf"]),
    ("pf102-float-nan", "strict", "", "", "", ["%f", "nan"]),
    ("pf103-hex-float-glue", "strict", "", "", "", ["%a", "1.5"]),
    ("pf104-hex-float-repeating", "strict", "", "", "", ["%a", "0.1"]),
    ("pf105-negative-zero", "strict", "", "", "", ["%f|%a", "-0", "-0"]),

    # ---- long double: the Ext80 decimal face (#1990 e9fc6466/88f44120/227a4257).
    # These three commits exist to make 80-bit decimal formatting match
    # glibc, and until now no row ever fed printf a long double. The
    # conversions are the same `L`-modified decimal ones GNU prints through
    # strtold + %Lf/%Le/%Lg: the port has to parse a long double and render
    # it, so the rows pin the Ext80 path end to end.
    # 65-bit quotient normalisation (227a4257): 0.125 and 1.5 both scale to
    # a 65-bit quotient in Ext80::parse.
    ("pf114-Lf-65bit-quotient", "strict", "", "", "",
     ["%.2Lf\\n", "0.125"]),
    ("pf115-Lf-65bit-width", "strict", "", "", "",
     ["%8.2Lf\\n", "1.5"]),
    # clone-rem-before-shift (88f44120): the half comparison needs its own
    # remainder, and 2.455 is the tie input that commit names.
    ("pf116-Lf-clone-rem-tie", "strict", "", "", "",
     ["%.2Lf\\n", "2.455"]),
    ("pf117-Lf-exact-tail", "strict", "", "", "",
     ["%.25Lf\\n", "2.455"]),
    # Ext80 decimal render itself (e9fc6466): 0.1's 80-bit value differs
    # from its f64 value past 17 digits, so %.20Lf can only pass if the
    # long-double digits are exact.
    ("pf118-Lf-exact-digits", "strict", "", "", "",
     ["%.20Lf\\n", "0.1"]),
    ("pf119-Lg-strips", "strict", "", "", "",
     ["%.20Lg\\n", "0.1"]),
    ("pf120-Le-tie", "strict", "", "", "",
     ["%+.3Le\\n", "1.005"]),
    # The umax long double (1.7976931348623157e308 is a double, which a
    # long double holds exactly): %Lf prints ~309 exact integer digits, the
    # case the old f64 fallback could not produce.
    ("pf121-Lf-large-exact", "strict", "", "", "",
     ["%Lf\\n", "1.7976931348623157e308"]),
    # 2^16384 and a 2^-16445 subnormal: outside u64 entirely, and the
    # subnormal is GNU's ERANGE shape (rc 1 with the value still printed).
    ("pf122-Lg-huge", "strict", "", "", "",
     ["%.0Lg\\n", "1e4930"]),
    ("pf123-Le-subnormal-erange", "strict", "", "", "",
     ["%Le\\n", "1e-4950"]),
    ("pf124-Le-near-subnormal", "strict", "", "", "",
     ["%.20Le\\n", "1e-4935"]),

    ("pf106-int-length-modifier", "strict", "", "", "", ["%ld", "42"]),
    ("pf107-left-beats-zero", "strict", "", "", "", ["[%-05d]", "42"]),
    ("pf108-percent-plus-zero", "strict", "", "", "", ["%+d", "0"]),
    ("pf110-float-prec-zero-tie", "strict", "", "", "", ["%.0f", "2.5"]),
    # 100000 is the largest field the shard spends time on (the port caps
    # abusive literal widths; a `*` value above INT_MAX is fatal instead).
    ("pf109-width-100000", "strict", "", "", "", ["[%100000d]", "1"]),

    # ---- a `*` width above INT_MAX is fatal, exactly like GNU ----
    # GNU validates the `*` operand as an int and exits 1 with
    # "invalid field width: '<operand>'"; the port does the same. These rows
    # are the claim the PR body makes, measured.
    ("pf125-star-width-over-int", "strict", "", "", "",
     ["%*d", "2147483648", "1"]),
    ("pf126-star-width-over-int-neg", "strict", "", "", "",
     ["%*d", "-2147483649", "1"]),
    ("pf127-star-precision-over-int", "strict", "", "", "",
     ["%.*f", "2147483648", "1.5"]),

    # ---- the R3-h cap: recorded, not gated ----
    # GNU attempts the printf(3) allocation and dies with "write error" (rc
    # 1); the port caps the field at 1e6 and prints. Raising or removing the
    # cap moves this row, which is exactly what the registry entry exists to
    # keep visible (the stdbuf note-row precedent).
    ("pf128-literal-width-cap", "note", "", "", "",
     ["%9223372036854775807d", "1"]),

    # ---- WinuxCmd product surface: Rust-vs-C++ status only ----
    # pf97 is the -v VAR extension (GNU has no -v at all), pf112/pf113 are
    # the sole --help/--version the product dispatcher intercepts.
    ("pf97-leading-v-extension", "win", "", "", "",
     ["-v", "var", "%s\\n", "x"]),
    ("pf112-help", "win", "", "", "", ["--help"]),
    ("pf113-version", "win", "", "", "", ["--version"]),
]


MORE_DATA = "printf 'one\\ntwo\\nthree\\n' > a.txt"


MORE_BLANKS = "printf 'aaa\\n\\n\\n\\nbbb\\n' > blanks.txt"


MORE_TWO = "printf 'A\\n' > f1; printf 'B\\n' > f2"


more_rows = [
    # ---- non-tty banner + passthrough (the pager's observable pipe face) ----
    ("mr01-single", "strict", MORE_DATA, "", "", ["a.txt"]),
    ("mr02-two-files", "strict", MORE_TWO, "", "", ["f1", "f2"]),
    ("mr03-empty", "strict", ": > empty.txt", "", "", ["empty.txt"]),
    ("mr04-stdin", "strict", "", "", "x\\ny\\n", []),
    # A `-` operand is a filename to more (GNU: "cannot open -", then reads
    # stdin-EOF and prints nothing else); the bytes are the same either way.
    ("mr05-dash-operand", "strict", "", "", "x\\ny\\n", ["-"]),
    ("mr06-missing", "strict", "", "", "", ["nofile"]),
    ("mr07-directory", "strict", "mkdir sub", "", "", ["sub"]),
    # ---- start modifiers (GNU ignores these on a non-tty, which IS the pin:
    #      the whole file still prints) ----
    ("mr08-plus-line", "strict", MORE_DATA, "", "", ["+2", "a.txt"]),
    ("mr09-plus-pattern", "strict", MORE_DATA, "", "", ["+/two", "a.txt"]),
    ("mr10-plus-zero", "strict", MORE_DATA, "", "", ["+0", "a.txt"]),
    # a malformed + token is a filename to GNU ("cannot open +abc"), then the
    # real operand prints; a test of the operand-vs-modifier boundary.
    ("mr11-plus-malformed", "strict", MORE_DATA, "", "", ["+abc", "a.txt"]),
    # ---- -s squeeze: GNU still passes the blank lines through untouched on a
    #      non-tty (squeeze only applies while paging), the non-obvious bit ----
    ("mr12-squeeze-nontty", "strict", MORE_BLANKS, "", "", ["-s", "blanks.txt"]),
    # ---- flags that change paging only: on a non-tty the body is unchanged,
    #      so these pin that the flag is accepted and inert (byte-identical) ----
    ("mr13-d-silent", "strict", MORE_DATA, "", "", ["-d", "a.txt"]),
    ("mr14-c-printover", "strict", MORE_DATA, "", "", ["-c", "a.txt"]),
    ("mr15-f-logical", "strict", MORE_DATA, "", "", ["-f", "a.txt"]),
    ("mr16-l-nopause", "strict", MORE_DATA, "", "", ["-l", "a.txt"]),
    ("mr17-e-exit", "strict", MORE_DATA, "", "", ["-e", "a.txt"]),
    ("mr18-u-plain", "strict", MORE_DATA, "", "", ["-u", "a.txt"]),
    ("mr19-n-lines", "strict", MORE_DATA, "", "", ["-n", "2", "a.txt"]),
    ("mr20-long-silent", "strict", MORE_DATA, "", "", ["--silent", "a.txt"]),
    # ---- option errors: rc 1, stdout empty on both sides; stderr wording is
    #      not gated. -n abc / -n -1 are strict because stdout+rc match. ----
    ("mr21-n-nonnumeric", "strict", MORE_DATA, "", "", ["-n", "abc", "a.txt"]),
    ("mr22-n-negative", "strict", MORE_DATA, "", "", ["-n", "-1", "a.txt"]),
    ("mr23-bad-option", "strict", MORE_DATA, "", "", ["-Z", "a.txt"]),
    # `--` ends options; -5 after it is an operand (GNU: a no-such-file that
    # yields empty stdout, rc 0) - the pre-scan boundary.
    ("mr24-dashdash-operand", "strict", MORE_DATA, "", "", ["--", "-5"]),
    # ---- R3 divergences: win, and each pins a specific one ----
    # -n 0: GNU treats 0 as "unlimited/no page" and prints the whole file,
    # rc 0; the port rejects it rc 1 with "invalid line count". This row
    # pins that divergence (turns strict when R3(c) accepts 0).
    ("mr25-n-zero", "win", MORE_DATA, "", "", ["-n", "0", "a.txt"]),
    # --version: GNU prints "more from util-linux 2.39.3" (28 B); the port
    # still emits the coreutils banner (R3a). Pins the suite/wording gap.
    ("mr26-version", "win", "", "", "", ["--version"]),
    ("mr27-V", "win", "", "", "", ["-V"]),
    # --help: GNU prints the util-linux 899-byte help; the port's HELP const
    # is a different layout (R3b). Pins the text gap.
    ("mr28-help", "win", "", "", "", ["--help"]),
    # ---- #1994 item 7: $MORE (env_argscan before argscan) ----
    # util-linux scans $MORE through the same argscan, BEFORE argv, so a bad
    # option in $MORE is a usage error rc 1 with an empty stdout even though
    # the file operand is valid (stderr wording is not gated).
    ("mr29-env-bad-option", "strict", MORE_DATA, "MORE=-Z", "", ["a.txt"]),
    # The env scan precedes the argv scan: an argv --help after a bad $MORE
    # option never happens — rc 1, stdout empty on both sides.
    ("mr30-env-error-beats-argv-help", "strict", "", "MORE=-Z", "", ["--help"]),
    # -V in $MORE exits 0 with the version face; the banner bytes are the
    # mr26/mr27 R3a suite gap, so the row stays win.
    ("mr31-env-version", "win", "", "MORE=-V", "", []),
    # Plain words in $MORE land in file_names, which the argv argscan ALWAYS
    # reassigns: `MORE=a.txt more` with piped stdin still prints the stdin
    # copy, never a.txt's bytes.
    ("mr32-env-operand-ignored", "strict", MORE_DATA, "MORE=a.txt", "x\\ny\\n", []),
]


LESS_TWO = "printf 'alpha\\nbeta\\n' > two.txt"


LESS_FIVE = "printf 'a\\nb\\nc\\nd\\ne\\n' > five.txt"


def _ls(cid, mode, args, setup="", stdin=""):
    return (cid, mode, setup, "", stdin, list(args))


less_rows = [
    # ---- strict: non-tty passthrough (GNU less is `cat` with options) ----
    # The stdin column is one line by corpus rule (no embedded newlines), so
    # the stdin rows carry a single record and the file rows below cover the
    # multi-line / raw-byte shapes.
    _ls("ls01-file", "strict", ["two.txt"], LESS_TWO),
    _ls("ls02-stdin-implicit", "strict", [], stdin="alpha"),
    _ls("ls03-stdin-dash", "strict", ["-"], stdin="alpha"),
    _ls("ls04-two-files", "strict", ["two.txt", "five.txt"], LESS_TWO + "; " + LESS_FIVE),
    _ls("ls05-empty-file", "strict", ["empty.txt"], "printf '' > empty.txt"),
    _ls("ls06-no-trailing-newline", "strict", ["nonl.txt"], "printf 'no-nl-at-end' > nonl.txt"),
    _ls("ls07-crlf-bytes", "strict", ["crlf.txt"], "printf 'crlf\\r\\nline2\\r\\n' > crlf.txt"),
    _ls("ls08-high-byte", "strict", ["hi.bin"], "printf 'a\\377b\\n' > hi.bin"),
    _ls("ls09-nul-byte", "strict", ["nul.bin"], "printf '\\000\\001\\002\\n' > nul.bin"),
    _ls("ls10-long-line", "strict", ["long.txt"],
        "printf '%02000d\\n' 0 | tr 0 x > long.txt"),
    _ls("ls11-tab", "strict", ["tab.txt"], "printf 'tab\\there\\n' > tab.txt"),
    _ls("ls12-dashdash", "strict", ["--", "two.txt"], LESS_TWO),
    _ls("ls13-dash-twice", "strict", ["-", "-"], stdin=""),
    _ls("ls14-N-nontty", "strict", ["-N", "two.txt"], LESS_TWO),
    _ls("ls15-S-nontty", "strict", ["-S", "two.txt"], LESS_TWO),
    _ls("ls16-F-nontty", "strict", ["-F", "five.txt"], LESS_FIVE),
    # -n polarity (#1999 item 1, fixed): GNU less numbers are OFF by
    # default, -N turns them on, and -n SUPPRESSES them. That face is
    # tty-only, so this row pins only the non-tty passthrough (identical
    # bytes with and without the flag); the flag polarity itself is pinned
    # by the less.rs line_number_flag_polarity_is_gnu unit test.
    _ls("ls17-n-lowercase", "strict", ["-n", "two.txt"], LESS_TWO),
    _ls("ls18-e-E-i-I", "strict", ["-e", "-E", "-i", "-I", "two.txt"], LESS_TWO),
    _ls("ls19-K-q-r-R", "strict", ["-K", "-q", "-r", "-R", "two.txt"], LESS_TWO),
    _ls("ls20-long-passthrough", "strict",
        ["--file-size", "--follow-name", "--incsearch", "--mouse",
         "--no-histdups", "--no-keypad", "--no-init", "two.txt"], LESS_TWO),
    _ls("ls21-z-space", "strict", ["-z", "5", "two.txt"], LESS_TWO),
    _ls("ls22-z-attached", "strict", ["-z5", "two.txt"], LESS_TWO),
    _ls("ls23-z-eq", "strict", ["--window=5", "two.txt"], LESS_TWO),
    _ls("ls24-z-zero", "strict", ["-z", "0", "two.txt"], LESS_TWO),
    _ls("ls25-z-max", "strict", ["-z", "2147483647", "two.txt"], LESS_TWO),
    _ls("ls26-num-window", "strict", ["-5", "five.txt"], LESS_FIVE),
    _ls("ls27-z-negative", "strict", ["-z", "-5", "two.txt"], LESS_TWO),
    _ls("ls28-z-trailing-junk", "strict", ["-z", "5x", "two.txt"], LESS_TWO),
    _ls("ls29-z-bad-warns", "strict", ["-z", "abc", "two.txt"], LESS_TWO),
    _ls("ls30-z-plus-warns", "strict", ["-z", "+5", "two.txt"], LESS_TWO),
    _ls("ls31-lnw", "strict", ["--line-num-width=3", "-N", "two.txt"], LESS_TWO),
    # GNU does NOT permute options past a file operand: `less two.txt -N`
    # treats -N as a SECOND file and prints "-N: No such file or directory"
    # on stdout, rc 0. The port (argopt, shared) permutes and shows only
    # two.txt. rc matches (0), stdout does not -> `exit`.
    _ls("ls32-option-after-file", "exit", ["two.txt", "-N"], LESS_TWO),
    # ---- win: the 710 metadata surface (R3a/R3b) ----
    _ls("ls33-version", "win", ["--version"]),
    _ls("ls34-version-V", "win", ["-V"]),
    _ls("ls35-version-abbrev", "win", ["--ver"]),
    _ls("ls36-help", "win", ["--help"]),
    _ls("ls37-help-abbrev", "win", ["--hel"]),
    # GNU less reads `--help=1` as a flag wrongly given a value: it warns
    # "The --help=1 option should not be followed by =" and continues, rc 0
    # (710, probed; 590 agrees on stdout+rc). The Rust face follows GNU
    # since the #1999 scanner; the C++ face still usage-errors rc 1.
    _ls("ls38-help-inline-value", "strict", ["--help=1", "two.txt"], LESS_TWO),
    _ls("ls39-version-inline-value", "strict", ["--version=1", "two.txt"], LESS_TWO),
    # ---- strict: GNU error faces (#1999 items 3-8, fixed) ----
    _ls("ls40-missing-file", "note", ["nosuch.txt"]),
    _ls("ls41-directory-operand", "note", ["adir"], "mkdir adir"),
    _ls("ls42-multi-with-missing", "strict", ["two.txt", "nosuch.txt"], LESS_TWO),
    _ls("ls43-unknown-long", "strict", ["--bogus", "two.txt"], LESS_TWO),
    _ls("ls44-unknown-short", "strict", ["-Y", "two.txt"], LESS_TWO),
    _ls("ls45-lnw-negative", "strict", ["--line-num-width=-1", "two.txt"], LESS_TWO),
    _ls("ls46-lnw-bad", "strict", ["--line-num-width=abc", "two.txt"], LESS_TWO),
    _ls("ls47-lnw-plus", "strict", ["--line-num-width=+3", "two.txt"], LESS_TWO),
    # bare -h is argopt's framework -h -> --help hijack (#1970 R3e, shared
    # across the suite; the review names it and asks not to fix it in
    # less.rs). GNU 710 reads -h as --max-back-scroll and wants a value (rc 1
    # bare), 590 warns and runs rc 0. The two product faces themselves
    # disagree (Rust hijacks, C++ rejects as an unknown short), so the pair
    # is recorded, and R3e owns the shared fix.
    _ls("ls48-h-bare", "note", ["-h"]),
    _ls("ls49-h-with-value", "note", ["-h", "5", "two.txt"], LESS_TWO),
    # ---- note: no gate at all, registered in gate/note-registry.tsv ----
    # `--rscroll` with no value: GNU 710 exits 1 with "Value is required
    # after --rscroll", the distro's 590 warns and exits 0; the port follows
    # 710's rc. The oracle the row would compare against (590) says 0, so
    # the row is a note.
    _ls("ls50-rscroll-bare", "note", ["--rscroll"]),
    # `-z` at end of argv with no value: same 710-vs-590 split (710 rc 1,
    # 590 rc 0); the port follows 710.
    _ls("ls51-z-bare", "note", ["-z"]),
    # ---- strict: multi-operand routing (#1999 item 5) ----
    # Missing first: the diagnostic precedes any success, so it lands on
    # stderr (shadow) and stdout is exactly the good file, rc 0.
    _ls("ls52-multi-missing-first", "note", ["nosuch.txt", "two.txt"], LESS_TWO),
    # All operands missing: nothing is shown, rc 1 on both sides.
    _ls("ls53-multi-all-missing", "note", ["nosuch.txt", "nosuch2.txt"]),
    # A directory after a good file: its diagnostic joins stdout behind
    # the content, rc 0 — the stdout bytes themselves pin the routing.
    _ls("ls54-multi-good-and-dir", "strict", ["two.txt", "adir"],
        LESS_TWO + "; mkdir adir"),
    # ---- strict: the LESS environment scan (#1999 item 11) ----
    ("ls55-env-unknown", "strict", LESS_TWO, "LESS=--bogus", "", ["two.txt"]),
    ("ls56-env-z-bad", "strict", LESS_TWO, "LESS=-z abc", "", ["two.txt"]),
    # A dangling value option in LESS consumes the first argv token as
    # its value: two.txt is eaten, the (empty) stdin is shown, rc 0.
    ("ls57-env-pendopt-eats-file", "strict", "", "LESS=-z", "", ["two.txt"]),
    # ---- note: non-regular files are a platform shape (#1999 item 10) ----
    # NUL is the Windows device; the WSL oracle has no such operand (it
    # reads "NUL" as a missing file), so the pair is recorded, not gated.
    _ls("ls58-nonregular-nul", "note", ["NUL"]),
    _ls("ls59-nonregular-nul-force", "note", ["-f", "NUL"]),
]


LC_ENV_C = "LC_ALL=C,LANG=,LANGUAGE="


LC_ENV_UTF8 = "LC_ALL=C.UTF-8,LANG=,LANGUAGE="


LC_ENV_CLEAN = (
    "LC_ALL=,LANG=,LANGUAGE=,LC_CTYPE=,LC_NUMERIC=,LC_TIME=,LC_COLLATE=,"
    "LC_MONETARY=,LC_MESSAGES=,LC_PAPER=,LC_NAME=,LC_ADDRESS=,"
    "LC_TELEPHONE=,LC_MEASUREMENT=,LC_IDENTIFICATION="
)


locale_rows = [
    # ---- default report: the 15-line environment echo ----
    # HERMETIC RULE for this block: every strict row pins LC_ALL to a
    # non-empty value. glibc's show_locale_vars gives each category line
    # LC_ALL when it is non-empty, so the 12 category lines cannot depend on
    # the parent's LC_* at all — that is what makes the row hermetic on any
    # host. The LANG/LANGUAGE lines are printed raw from the environment, so
    # those two are pinned as well.
    #
    # The LANG-only and all-empty shapes stay `note` rows. glibc's
    # show_locale_vars renders a category line QUOTED with LC_ALL / LANG /
    # "POSIX" when LC_ALL is non-empty OR the category's LC_* is UNSET, and
    # UNQUOTED with the raw value when LC_ALL is empty and that LC_* is SET.
    # The env column can only SET a variable, never unset one, so no row can
    # reproduce the unset-LC_* shape hermetically — and the all-empty shape
    # below lands on the OTHER glibc branch: every LC_* SET to empty renders
    # as a bare `NAME=` line, while the port (which cannot distinguish
    # set-empty from unset) resolves the POSIX fallback and quotes it.
    # #2005 fixed the fallback NAME itself (the port answered the Win32
    # host locale before, "C" per the #2003 review; it now answers "POSIX"
    # like glibc's unset shape, pinned by the locale.rs unit test
    # default_report_falls_back_to_posix), which narrows this row's
    # divergence to the format-inherent rendering difference.
    ("lo01-default-lc-all-c", "strict", "", LC_ENV_C, "", []),
    ("lo02-default-lc-all-utf8", "strict", "", LC_ENV_UTF8, "", []),
    # LANG is echoed verbatim on its own line while LC_ALL still governs the
    # 12 category lines: pins that the report does not derive the LANG line
    # from LC_ALL.
    ("lo03-default-lang-echoed", "strict", "",
     "LC_ALL=C,LANG=zh_CN.UTF-8,LANGUAGE=fr_FR:de_DE", "", []),
    # LC_ALL wins over a per-category LC_* (glibc checks lcall first), so
    # LC_NUMERIC=POSIX must NOT appear anywhere.
    ("lo04-default-lc-all-beats-lc-cat", "strict", "",
     "LC_ALL=C,LANG=,LANGUAGE=,LC_NUMERIC=POSIX", "", []),

    # ---- default-report shapes that cannot be strict (note) ----
    # Both rows pin EVERY locale variable explicitly so the divergence
    # they record cannot depend on the host's inherited environment.
    #
    # (a) every locale variable set to empty: glibc prints each LC_* line
    #     bare (`NAME=`, the empty value, unquoted — the LC_*-is-SET
    #     branch); the port cannot tell set-empty from unset, so it
    #     resolves the #2005 POSIX fallback and prints `"POSIX"`, quoted.
    ("lo-note-default-all-empty", "note", "", LC_ENV_CLEAN, "", []),
    # (b) LC_ALL empty with the per-category LC_* SET: glibc prints every one
    #     of them UNQUOTED (`LC_CTYPE=C`, `LC_NUMERIC=POSIX`); the port
    #     quotes them all. One row pins the whole quoting rule.
    ("lo-note-default-lc-cat-unquoted", "note", "",
     "LC_ALL=,LANG=C,LANGUAGE=,LC_CTYPE=C,LC_TIME=C,LC_COLLATE=C,"
     "LC_MONETARY=C,LC_MESSAGES=C,LC_PAPER=C,LC_NAME=C,LC_ADDRESS=C,"
     "LC_TELEPHONE=C,LC_MEASUREMENT=C,LC_IDENTIFICATION=C,LC_NUMERIC=POSIX",
     "", []),

    # ---- the 12 category dumps, C locale, no -k ----
    # Bare values, one per line, in categories.def order. These pin the ITEM
    # ORDER and the raw-value rendering (unquoted), which the -k rows do not.
    ("lo05-cat-ctype", "strict", "", LC_ENV_C, "", ["LC_CTYPE"]),
    ("lo06-cat-numeric", "strict", "", LC_ENV_C, "", ["LC_NUMERIC"]),
    ("lo07-cat-time", "strict", "", LC_ENV_C, "", ["LC_TIME"]),
    ("lo08-cat-collate", "strict", "", LC_ENV_C, "", ["LC_COLLATE"]),
    ("lo09-cat-monetary", "strict", "", LC_ENV_C, "", ["LC_MONETARY"]),
    ("lo10-cat-messages", "strict", "", LC_ENV_C, "", ["LC_MESSAGES"]),
    ("lo11-cat-paper", "strict", "", LC_ENV_C, "", ["LC_PAPER"]),
    ("lo12-cat-name", "strict", "", LC_ENV_C, "", ["LC_NAME"]),
    ("lo13-cat-address", "strict", "", LC_ENV_C, "", ["LC_ADDRESS"]),
    ("lo14-cat-telephone", "strict", "", LC_ENV_C, "", ["LC_TELEPHONE"]),
    ("lo15-cat-measurement", "strict", "", LC_ENV_C, "", ["LC_MEASUREMENT"]),
    ("lo16-cat-identification", "strict", "", LC_ENV_C, "",
     ["LC_IDENTIFICATION"]),
]


def _locale_item_rows():
    """One strict row per LC_* keyword, C locale.

    Generated rather than hand-listed so the row set is exactly the item set
    the port emits for each category; a dropped keyword shows up as a missing
    row only if it is listed here, so the list is the category order from
    glibc's categories.def (the order `locale LC_<cat>` prints in).
    """
    items = {
        "LC_CTYPE": [
            "ctype-class-names", "ctype-map-names", "ctype-width",
            "ctype-mb-cur-max", "charmap", "ctype-class-offset",
            "ctype-map-offset", "ctype-indigits_mb-len", "ctype-indigits_wc-len",
            "ctype-outdigit0_wc", "ctype-outdigit9_wc",
            "ctype-translit-tab-size", "ctype-translit-ignore-len",
            "map-to-nonascii", "nonascii-case",
        ],
        "LC_NUMERIC": [
            "decimal_point", "thousands_sep", "grouping",
            "numeric-decimal-point-wc", "numeric-thousands-sep-wc",
            "numeric-codeset",
        ],
        "LC_TIME": [
            "abday", "day", "abmon", "mon", "am_pm", "d_t_fmt", "d_fmt",
            "t_fmt", "t_fmt_ampm", "era", "era_year", "era_d_fmt",
            "alt_digits", "era_d_t_fmt", "era_t_fmt", "time-era-num-entries",
            "time-era-entries", "week-ndays", "week-1stday", "week-1stweek",
            "first_weekday", "first_workday", "cal_direction", "timezone",
            "date_fmt", "time-codeset", "alt_mon", "ab_alt_mon",
        ],
        "LC_COLLATE": [
            "collate-nrules", "collate-rulesets", "collate-symb-hash-sizemb",
            "collate-codeset",
        ],
        "LC_MONETARY": [
            "int_curr_symbol", "currency_symbol", "mon_decimal_point",
            "mon_thousands_sep", "mon_grouping", "positive_sign",
            "negative_sign", "int_frac_digits", "frac_digits", "p_cs_precedes",
            "p_sep_by_space", "n_cs_precedes", "n_sep_by_space", "p_sign_posn",
            "n_sign_posn", "crncystr", "int_p_cs_precedes",
            "int_p_sep_by_space", "int_n_cs_precedes", "int_n_sep_by_space",
            "int_p_sign_posn", "int_n_sign_posn", "uno_valid_from",
            "uno_valid_to", "duo_valid_from", "duo_valid_to", "conversion_rate",
            "monetary-decimal-point-wc", "monetary-thousands-sep-wc",
            "monetary-codeset",
        ],
        "LC_MESSAGES": [
            "yesexpr", "noexpr", "yesstr", "nostr", "messages-codeset",
        ],
        "LC_PAPER": ["height", "width", "paper-codeset"],
        "LC_NAME": ["name_fmt", "name-codeset"],
        "LC_ADDRESS": ["postal_fmt", "country_num", "address-codeset"],
        "LC_TELEPHONE": ["tel_int_fmt", "telephone-codeset"],
        "LC_MEASUREMENT": ["measurement", "measurement-codeset"],
        "LC_IDENTIFICATION": [
            "title", "source", "address", "contact", "email", "tel", "fax",
            "territory", "revision", "date", "category",
            "identification-codeset",
        ],
    }
    rows = []
    for cat, names in items.items():
        for name in names:
            # Name-derived id, not a sequence number: 112 generated rows would
            # push every hand-written row's number around whenever the item
            # list changes, and a row id is a ledger key that must stay stable.
            rows.append(("lo-k-%s-%s" % (cat[3:].lower(), name),
                         "strict", "", LC_ENV_C, "", ["-k", name]))
    return rows


locale_rows += _locale_item_rows()


locale_rows += [
    # ---- -c / -k rendering modifiers ----
    # -c prefixes each result with the category name; -k quotes strings and
    # arrays. Neither is a mode switch: glibc prints a whole category dump
    # under -c and both switches combine.
    ("lo17-c-category", "strict", "", LC_ENV_C, "", ["-c", "LC_PAPER"]),
    ("lo18-c-k-category", "strict", "", LC_ENV_C, "", ["-c", "-k", "LC_PAPER"]),
    ("lo19-c-k-measurement", "strict", "", LC_ENV_C, "",
     ["-c", "-k", "LC_MEASUREMENT"]),
    # -k on an item prints "name=value"; -c on an item prefixes its category.
    ("lo20-c-item", "strict", "", LC_ENV_C, "", ["-c", "measurement"]),

    # ---- -a / -m: different catalogue, different row contract ----
    # `win`: glibc lists the host's locale-archive/COMPLOCALEDIR (5 entries on
    # this distro), the port lists Win32 NLS locales (EnumSystemLocalesEx,
    # 100+). Both catalogues are "available locales" for their platform; no
    # env value can make them agree. The row pins the exit status both sides
    # must share and records the port-vs-C++ parity in the ledger. It is NOT
    # strict for a stated reason, and there is no honest `-a` strict row.
    ("lo21-a-all-locales", "win", "", LC_ENV_C, "", ["-a"]),
    ("lo22-a-long", "win", "", LC_ENV_C, "", ["--all-locales"]),
    ("lo23-m-charmaps", "win", "", LC_ENV_C, "", ["-m"]),
    ("lo24-m-long", "win", "", LC_ENV_C, "", ["--charmaps"]),
    # -a wins over -m whichever order (glibc exits on do_all first).
    ("lo25-a-beats-m", "win", "", LC_ENV_C, "", ["-m", "-a"]),
    ("lo26-a-beats-m-rev", "win", "", LC_ENV_C, "", ["-a", "-m"]),
    # -a/-m ignore operands entirely, including an unknown one.
    ("lo27-a-ignores-operand", "win", "", LC_ENV_C, "", ["-a", "nosuchkw123"]),
    ("lo28-m-ignores-operand", "win", "", LC_ENV_C, "", ["-m", "nosuchkw123"]),

    # ---- unknown-name diagnostics: glibc's own text, so strict ----
    # locale-spec.c falls through to error(1, 0, "unknown name \"%s\""); the
    # port prints the same bytes on stderr and exits 1. The gate runs GNU
    # through `env locale`, so argv[0] is the bare name and the prefix matches.
    ("lo29-unknown-item", "strict", "", LC_ENV_C, "", ["nosuchkw123"]),
    # LC_ALL / codeset / month are NOT operands glibc accepts (LC_ALL is a
    # category, not one of the 12 dumps; codeset/month are not item names).
    ("lo30-unknown-lc-all", "strict", "", LC_ENV_C, "", ["LC_ALL"]),
    ("lo31-unknown-codeset", "strict", "", LC_ENV_C, "", ["codeset"]),
    ("lo32-unknown-month", "strict", "", LC_ENV_C, "", ["month"]),
    ("lo33-unknown-empty", "strict", "", LC_ENV_C, "", ["@EMPTY@"]),
    ("lo34-unknown-dash", "strict", "", LC_ENV_C, "", ["-"]),
    # Operands are answered in argv order and the first unknown one stops the
    # run: the good output stays, then rc 1 with only the diagnostic.
    ("lo35-item-then-unknown", "strict", "", LC_ENV_C, "",
     ["charmap", "nosuchkw123"]),
    ("lo36-unknown-then-item", "strict", "", LC_ENV_C, "",
     ["nosuchkw123", "charmap"]),
    ("lo37-two-items", "strict", "", LC_ENV_C, "",
     ["charmap", "decimal_point"]),
    ("lo38-category-then-item", "strict", "", LC_ENV_C, "",
     ["LC_PAPER", "charmap"]),
    # The `category=value` operand shape is NOT a form glibc's locale has:
    # show_info matches only a category name or an item name, and locale_spec
    # falls through to error(1, 0, "unknown name \"%s\""). So `LC_NUMERIC=C`
    # is an unknown NAME, not an assignment — probed 2026-12-06 (rc 1,
    # `unknown name "LC_NUMERIC=C"`). These rows pin the rejection instead of
    # inventing a form the command does not implement.
    ("lo39-assignment-form", "strict", "", LC_ENV_C, "", ["LC_NUMERIC=C"]),
    ("lo40-assignment-form-lc-all", "strict", "", LC_ENV_C, "",
     ["LC_ALL=C.UTF-8"]),

    # ---- bare -c / bare -k: no operand, no category, nothing to dump ----
    # glibc only prints the environment when there is NO operand AND neither
    # -c nor -k was given, so these two are silent rc 0.
    ("lo41-bare-k", "strict", "", LC_ENV_C, "", ["-k"]),
    ("lo42-bare-c", "strict", "", LC_ENV_C, "", ["-c"]),
    ("lo43-long-keyword-name", "strict", "", LC_ENV_C, "",
     ["--keyword-name", "decimal_point"]),
    ("lo44-long-both", "strict", "", LC_ENV_C, "",
     ["--category-name", "--keyword-name", "LC_PAPER"]),
    # -v does not change the default report or a category dump (its only
    # effect is the -a archive block, which glibc cannot produce from a
    # locale-archive on this distro without identification data).
    ("lo45-v-default", "strict", "", LC_ENV_C, "", ["-v"]),

    # ---- C.UTF-8: the charmap/codeset face ----
    # A port that only ever answers C-locale values is caught here: under
    # LC_ALL=C.UTF-8 the charmap must be UTF-8 and the multibyte items must
    # follow (ctype-width=16, ctype-map-names includes totitle).
    ("lo46-utf8-charmap", "strict", "", LC_ENV_UTF8, "", ["charmap"]),
    ("lo47-utf8-numeric", "strict", "", LC_ENV_UTF8, "", ["-k", "LC_NUMERIC"]),
    ("lo48-utf8-paper", "strict", "", LC_ENV_UTF8, "", ["-k", "LC_PAPER"]),
    ("lo49-utf8-collate", "strict", "", LC_ENV_UTF8, "", ["-k", "LC_COLLATE"]),
    ("lo50-utf8-monetary", "strict", "", LC_ENV_UTF8, "",
     ["-k", "LC_MONETARY"]),
    ("lo51-utf8-telephone", "strict", "", LC_ENV_UTF8, "",
     ["-k", "LC_TELEPHONE"]),
    # Three C.UTF-8 category dumps the predecessor's value model gets wrong.
    # These are `note`, not `strict`, because the divergence is a data gap in
    # the port's C.UTF-8 record (inherited from locale_db), not a new defect
    # and not something this table owns fixing — the gaps are tracked with
    # #2005. Each is registered in gate/note-registry.tsv with the exact
    # field; the row records the live divergence so it cannot drift silently.
    #
    # LC_CTYPE: ctype-mb-cur-max is 4 (C's width) where C.UTF-8 has 6.
    ("lo52-utf8-ctype-mb-cur-max", "note", "", LC_ENV_UTF8, "",
     ["-k", "LC_CTYPE"]),
    # LC_TIME: time-era-entries is "" where C.UTF-8 has "S".
    ("lo53-utf8-time-era-entries", "note", "", LC_ENV_UTF8, "",
     ["-k", "LC_TIME"]),
    # LC_IDENTIFICATION: the whole block is the i18n FDCC-set record instead
    # of C.UTF-8's own (title/email/revision/date/category/territory differ).
    ("lo54-utf8-identification", "note", "", LC_ENV_UTF8, "",
     ["-k", "LC_IDENTIFICATION"]),

    # ---- help / usage / version: the brand block stays C++ ----
    # The Rust driver serves the help bodies from locale.rs HELP/USAGE_TEXT,
    # which is the 1.x wording (review R3(b)) plus a coreutils banner
    # (R3(a)); the product path renders the REGISTER block. So stdout is not
    # comparable byte-for-byte and the rows gate Rust-vs-C++ status, exactly
    # like every other wired command whose --help is the dispatcher's block.
    ("lo55-help", "win", "", LC_ENV_C, "", ["--help"]),
    ("lo56-usage", "win", "", LC_ENV_C, "", ["--usage"]),
    ("lo57-version", "win", "", LC_ENV_C, "", ["--version"]),
    ("lo58-V", "win", "", LC_ENV_C, "", ["-V"]),
    # -? is argp's alias for --help (rc 0). This port's argopt has no `?`
    # convention and rejects it (rc 1) — a framework item named in R3(f), not
    # this PR's fix, so the row records the Rust-vs-C++ status only.
    ("lo59-question-help", "win", "", LC_ENV_C, "", ["-?"]),
    # -h: glibc has no -h and rejects it (rc 64). The bare -h is a LIVE
    # Rust-vs-C++ divergence, not a shared status: the 1.x C++ body rejects it
    # (rc 1) while the Rust port's argopt hijacks it to --help (rc 0). That is
    # the framework `-h` rule the review names, so a `win` row would be red on
    # a known framework gap; it is a registered note instead, exactly like
    # tree's tr12 human-sizes row.
    ("lo60-h-rejected", "note", "", LC_ENV_C, "", ["-h"]),
    # A genuinely unknown option: glibc exits 64 (EX_USAGE), BOTH Windows
    # sides exit 1, so the status they must share is what this row pins.
    ("lo61-bogus-option", "win", "", LC_ENV_C, "", ["--bogus"]),
    ("lo62-invalid-short", "win", "", LC_ENV_C, "", ["-x"]),
]


basenc_rows = [
    # -- one row per encoding, encode side --
    ("be01-encode-base64", "strict", "", "", "foobar", ["--base64"]),
    ("be02-encode-base64url", "strict", "", "", "f", ["--base64url"]),
    ("be03-encode-base32", "strict", "", "", "foobar", ["--base32"]),
    ("be04-encode-base32hex", "strict", "", "", "hello", ["--base32hex"]),
    ("be05-encode-base16", "strict", "", "", "hello", ["--base16"]),
    ("be06-encode-base2msbf", "strict", "", "", "A", ["--base2msbf"]),
    ("be07-encode-base2lsbf", "strict", "", "", "A", ["--base2lsbf"]),
    ("be08-encode-z85", "strict", "", "", "abcd", ["--z85"]),
    ("be09-z85-length-bad", "strict", "", "", "hello", ["--z85"]),
    # -- decode side: base64/base64url/base32hex/base16/base2/z85 --
    ("be10-decode-base64", "strict", "", "", "Zm9vYmFy", ["--base64", "-d"]),
    ("be11-decode-base64-partial", "strict", "", "", "Zm9vYmF", ["--base64", "-d"]),
    ("be12-decode-ignore-garbage", "strict", "", "", "Z***g==", ["--base64", "-d", "-i"]),
    ("be13-decode-base64url-padded", "strict", "", "", "Wmc9PQ==", ["--base64url", "-d"]),
    # 9.4 still requires padding on base64url (9.5 relaxed base32/base64 only;
    # probed: unpadded dies "invalid input" rc 1 with "Zg==" already flushed).
    ("be14-decode-base64url-unpadded", "strict", "", "", "Wmc9PQ", ["--base64url", "-d"]),
    ("be15-decode-base32hex", "strict", "", "", "D1IMOR3F", ["--base32hex", "-d"]),
    ("be16-decode-base16", "strict", "", "", "68656C6C6F", ["--base16", "-d"]),
    # base16 lower-case is a 9.5 improvement; 9.4 rejects it after two nibbles.
    ("be17-decode-base16-lower", "strict", "", "", "68656c6c6f", ["--base16", "-d"]),
    ("be18-decode-base2msbf", "strict", "", "", "01000001", ["--base2msbf", "-d"]),
    ("be19-decode-base2msbf-trunc", "strict", "", "", "0100000", ["--base2msbf", "-d"]),
    ("be20-decode-z85", "strict", "", "", "Hello", ["--z85", "-d"]),
    # -- -w: 0, mid-quantum wrap, junk, 64-bit overflow (all four are 9.4
    #    contracts the base64/base32 tables already pin; same code path here) --
    ("be21-wrap0", "strict", "", "", "foobar", ["--base64", "-w", "0"]),
    ("be22-wrap2", "strict", "", "", "foobar", ["--base64", "-w", "2"]),
    ("be23-wrap-bad", "strict", "", "", "foobar", ["--base64", "-w", "bad"]),
    ("be24-wrap-overflow", "strict", "", "", "foobar", ["--base64", "-w", "99999999999999999999"]),
    ("be25-wrap-eq", "strict", "", "", "foobar", ["--base64", "--wrap=3"]),
    ("be26-wrap8-base2", "strict", "", "", "AB", ["--base2msbf", "-w", "8"]),
    ("be27-wrap4-base16", "strict", "", "", "abc", ["--base16", "-w", "4"]),
    # -- selector grammar: last selector wins, order is never an error ------
    ("be28-selector-order", "strict", "", "", "hello", ["--base64", "--base32"]),
    ("be29-selector-order2", "strict", "", "", "hello", ["--base32", "--base16"]),
    # -- operand grammar and option errors --------------------------------
    ("be30-no-encoding", "strict", "", "", "hello", []),
    ("be31-bogus-option", "strict", "", "", "hello", ["--bogus"]),
    ("be32-extra-operand", "strict", "printf foobar > d1; printf xy > d2", "", "", ["--base64", "d1", "d2"]),
    ("be33-missing-file", "strict", "", "", "", ["--base16", "nosuchfile"]),
    ("be34-file-encode", "strict", "printf foobar > d3", "", "", ["--base32", "d3"]),
    ("be35-file-decode", "strict", "printf MZXW6YTBOI====== > d4", "", "", ["--base32", "-d", "d4"]),
    ("be36-dash-operand", "strict", "", "", "hello", ["--base16", "-"]),
    ("be37-empty-stdin", "strict", "", "", "", ["--base16"]),
    ("be38-dir-operand", "strict", "mkdir d5", "", "", ["--base16", "d5"]),
    # -- help/version: bare `basenc` (not the base64/base32 aliases) ------
    ("be39-help", "strict", "", "", "", ["--help"]),
    ("be40-version", "strict", "", "", "", ["--version"]),
    # -- record-only: --base58 is coreutils 9.8, the 9.4 oracle has no such
    #    option. The port implements it; a strict row would score a version
    #    gap as a port bug. Registered in gate/note-registry.tsv. ----------
    ("be41-base58-post94", "note", "", "", "hello world", ["--base58"]),
    ("be42-base58-decode-post94", "note", "", "", "StV1DL6CwTryKyV", ["--base58", "-d"]),
]


WC_SMALL = "printf 'hello world\\nsecond line\\n' > a"


WC_TWO = "printf 'hello world\\nsecond line\\n' > a; printf 'a\\n' > b"


WC_BIG = "printf 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx" \
         "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\\n' > big"


wc_rows = [
    # ---- baseline: one fixture per count selector ----
    ("wc01-default", "strict", WC_SMALL, "", "", ["a"]),
    ("wc02-lines", "strict", WC_SMALL, "", "", ["-l", "a"]),
    ("wc03-words", "strict", WC_SMALL, "", "", ["-w", "a"]),
    ("wc04-bytes", "strict", WC_SMALL, "", "", ["-c", "a"]),
    ("wc05-chars", "strict", WC_SMALL, "", "", ["-m", "a"]),
    ("wc06-max-line", "strict", WC_SMALL, "", "", ["-L", "a"]),
    # Order is fixed regardless of argv order (wc.c's write_counts).
    ("wc07-line-word", "strict", WC_SMALL, "", "", ["-w", "-l", "a"]),
    ("wc08-cluster", "strict", WC_SMALL, "", "", ["-lw", "a"]),
    ("wc09-all-selectors", "strict", WC_SMALL, "", "", ["-lwmcL", "a"]),
    # ---- multiple files and the total row ----
    ("wc10-multi", "strict", WC_TWO, "", "", ["a", "b"]),
    ("wc11-multi-l", "strict", WC_TWO, "", "", ["-l", "a", "b"]),
    ("wc12-multi-L-total-max", "strict", WC_TWO, "", "", ["-L", "a", "b"]),
    ("wc13-multi-c", "strict", WC_TWO, "", "", ["-c", "a", "b"]),
    ("wc14-multi-m", "strict", WC_TWO, "", "", ["-m", "a", "b"]),
    ("wc15-multi-w", "strict", WC_TWO, "", "", ["-w", "a", "b"]),
    # ---- the print width is the BYTES total of the regular operands ----
    ("wc16-width-96", "strict", WC_BIG, "", "", ["big"]),
    ("wc17-width-two-digits", "strict", WC_BIG + "; printf 'a\\n' > b", "",
     "", ["big", "b"]),
    ("wc18-width-three-digits", "strict", WC_BIG + "; cp big big2", "", "",
     ["big", "big2"]),
    # One operand + one count is the no-stat shortcut (width 1).
    ("wc19-single-count-no-pad", "strict", WC_BIG, "", "", ["-l", "big"]),
    ("wc20-single-count-multi", "strict", WC_BIG, "", "", ["-l", "big", "big"]),
    # ---- --total argmatch ----
    ("wc21-total-only", "strict", WC_TWO, "", "", ["--total=only", "a", "b"]),
    ("wc22-total-never", "strict", WC_TWO, "", "", ["--total=never", "a", "b"]),
    ("wc23-total-always", "strict", WC_SMALL, "", "", ["--total=always", "a"]),
    ("wc24-total-prefix", "strict", WC_SMALL, "", "", ["--total=al", "a"]),
    ("wc25-total-ne", "strict", WC_TWO, "", "", ["--tot=ne", "a", "b"]),
    ("wc26-total-only-twice-counts", "strict", WC_BIG, "", "",
     ["--total=only", "big"]),
    # ---- the empty file and the unterminated last line ----
    ("wc27-empty-file", "strict", ": > z", "", "", ["z"]),
    ("wc28-empty-file-m", "strict", ": > z", "", "", ["-m", "z"]),
    ("wc29-empty-file-L", "strict", ": > z", "", "", ["-L", "z"]),
    ("wc30-unterminated", "strict", "printf 'abc' > nt", "", "",
     ["-L", "-c", "-l", "nt"]),
    # ---- Unicode classification (probed against the oracle's glibc) ----
    ("wc31-utf8-accent", "strict", "printf 'a\\303\\251\\n' > u", "", "",
     ["-m", "-c", "-L", "u"]),
    ("wc32-combining", "strict", "printf 'e\\314\\201x\\n' > u", "", "",
     ["-L", "-m", "-w", "u"]),
    ("wc33-wide-cjk", "strict", "printf '\\344\\270\\255\\346\\226\\207\\n' > u",
     "", "", ["-L", "-m", "-w", "u"]),
    ("wc34-emoji", "strict", "printf '\\360\\237\\230\\200\\n' > u", "", "",
     ["-L", "-m", "u"]),
    ("wc35-nbsp", "strict", "printf 'a\\302\\240b\\n' > u", "", "",
     ["-w", "-L", "u"]),
    ("wc36-nbsp-posixly", "strict", "printf 'a\\302\\240b\\n' > u",
     "POSIXLY_CORRECT=1", "", ["-w", "u"]),
    ("wc37-u2028", "strict", "printf 'a\\342\\200\\250b\\n' > u", "", "",
     ["-w", "-L", "-m", "u"]),
    ("wc38-u200b", "strict", "printf 'a\\342\\200\\213b\\n' > u", "", "",
     ["-w", "-L", "-m", "u"]),
    ("wc39-invalid-byte", "strict", "printf 'a\\377b\\n' > u", "", "",
     ["-m", "-w", "-L", "u"]),
    ("wc40-latin1-byte", "strict", "printf '\\351\\n' > u", "", "",
     ["-m", "-L", "-w", "u"]),
    ("wc41-truncated-utf8", "strict", "printf 'a\\344\\270' > u", "", "",
     ["-m", "-w", "-L", "u"]),
    ("wc42-tab-stop", "strict", "printf 'a\\tb\\n' > u", "", "", ["-L", "u"]),
    ("wc43-tab-past-8", "strict", "printf '12345678\\tx\\n' > u", "", "",
     ["-L", "u"]),
    ("wc44-cr-splits-line", "strict", "printf 'abcd\\rx\\n' > u", "", "",
     ["-L", "-l", "u"]),
    ("wc45-nul-byte", "strict", "printf 'a\\0b\\n' > u", "", "",
     ["-m", "-L", "-w", "u"]),
    # ---- stdin shapes: the harness writes the stdin column through
    # `printf %s '<literal>'`, so it carries no newline and no NUL (both
    # would split or truncate the row). Text and escapes arrive literally
    # and identically on both sides, which is what makes these comparable.
    # `wc -` and the implicit stdin then measure the same bytes.
    ("wc46-implicit-stdin", "strict", "", "", "hello world", []),
    ("wc47-implicit-stdin-l", "strict", "", "", "abc", ["-l"]),
    ("wc48-dash", "strict", "", "", "hello world", ["-"]),
    ("wc49-dash-l", "strict", "", "", "abc", ["-l", "-"]),
    ("wc50-dash-twice", "strict", "", "", "abc", ["-", "-"]),
    # A literal backslash-n is two ordinary bytes on both sides, so this is
    # a plain text fixture too (`-L` sees the backslash as a column).
    ("wc51-dash-and-file", "strict", WC_SMALL, "", "x y", ["-", "a"]),
    # ---- --files0-from ----
    ("wc52-files0-list", "strict",
     "printf 'a b\\n' > fa; printf 'c\\n' > fb; printf 'fa\\0fb\\0' > list0", "",
     "", ["--files0-from=list0"]),
    ("wc53-files0-list-l", "strict",
     "printf 'a b\\n' > fa; printf 'c\\n' > fb; printf 'fa\\0fb\\0' > list0", "",
     "", ["-l", "--files0-from=list0"]),
    # An unterminated tail is still one record (readtokens0), and a stdin
    # list is streamed — the width therefore takes the no-stat shortcut.
    # This row is the one --files0-from=- shape the harness can express
    # (its stdin column cannot carry the NUL separator).
    ("wc54-files0-stdin-tail", "strict",
     "printf 'a b\\n' > fa", "", "fa", ["--files0-from=-"]),
    ("wc55-files0-unterminated-list", "strict",
     "printf 'a b\\n' > fa; printf 'fa\\0fa' > list1", "", "",
     ["--files0-from=list1"]),
    # A zero-length record is diagnosed (stderr, recorded) and skipped; the
    # remainder of the list is still counted. The row set and rc are gated.
    ("wc56-files0-empty-record", "exit",
     "printf 'a b\\n' > fa; printf '\\0fa\\0' > lbad", "", "",
     ["--files0-from=lbad"]),
    ("wc57-files0-dash-record", "exit",
     "printf 'a b\\n' > fa; printf 'fa\\0-\\0' > ldash", "", "",
     ["--files0-from=ldash"]),
    ("wc58-files0-conflict", "exit",
     "printf 'a b\\n' > fa; printf 'fa\\0' > l0", "", "",
     ["--files0-from=l0", "fa"]),
    ("wc59-files0-missing-list", "exit", "", "", "",
     ["--files0-from=nolist"]),
    ("wc60-files0-empty-name", "exit", "", "", "", ["--files0-from="]),
    # ---- error shapes ----
    ("wc61-missing", "exit", "", "", "", ["nosuch"]),
    ("wc62-missing-then-file", "strict", WC_SMALL, "", "", ["nosuch", "a"]),
    ("wc63-empty-operand", "exit", WC_SMALL, "", "", ["@EMPTY@", "a"]),
    ("wc64-total-ambiguous", "exit", WC_SMALL, "", "", ["--total=a", "a"]),
    ("wc65-total-invalid", "exit", WC_SMALL, "", "", ["--total=bogus", "a"]),
    ("wc66-total-empty", "exit", WC_SMALL, "", "", ["--total=", "a"]),
    ("wc67-dash-h-rejected", "exit", WC_SMALL, "", "", ["-h", "a"]),
    ("wc68-help-before-h", "strict", "", "", "", ["--help", "-h"]),
    ("wc69-h-before-help", "exit", "", "", "", ["-h", "--help"]),
    ("wc70-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("wc71-extra-before-help", "strict", "", "", "x", ["x", "--help"]),
    # ---- directory operand: diagnostic on stderr, zero row on stdout ----
    ("wc72-directory-row", "strict", "mkdir d", "", "", ["-l", "d"]),
    ("wc73-directory-floor", "strict", WC_SMALL + "; mkdir d", "", "",
     ["d", "a"]),
    ("wc74-directory-rc", "exit", "mkdir d", "", "", ["d"]),
    # ---- --debug speaks only in the line-scan branch (stderr) ----
    ("wc75-debug-lines", "strict", WC_SMALL, "", "", ["--debug", "-l", "a"]),
    ("wc76-debug-default", "strict", WC_SMALL, "", "", ["--debug", "a"]),
    # ---- the whole probed help/version surface (byte-identical) ----
    ("wc77-help", "strict", "", "", "", ["--help"]),
    ("wc78-version", "strict", "", "", "", ["--version"]),
]


env_rows = [
    # ---- -i / assignment listing (order is the contract) ----
    ("ev01-i-empty", "strict", "", "", "", ["-i"]),
    ("ev02-i-one", "strict", "", "", "", ["-i", "A=1"]),
    ("ev03-i-order", "strict", "", "", "", ["-i", "B=2", "A=1"]),
    ("ev04-i-replace-in-place", "strict", "", "", "", ["-i", "X=1", "Y=2", "X=3"]),
    ("ev05-long-ignore-environment", "strict", "", "", "", ["--ignore-environment", "K=v"]),
    ("ev06-i-value-with-eq", "strict", "", "", "", ["-i", "A=a=b"]),
    ("ev07-i-value-with-spaces", "strict", "", "", "", ["-i", "A=x y z"]),
    ("ev08-i-empty-value", "strict", "", "", "", ["-i", "A="]),
    ("ev09-i-empty-name-assignment", "strict", "", "", "", ["-i", "=x"]),
    ("ev10-i-empty-name-then-var", "strict", "", "", "", ["-i", "=x", "A=1"]),
    # ---- a lone dash implies -i ----
    ("ev11-dash-implies-i", "strict", "", "", "", ["-", "A=1"]),
    ("ev12-dash-only", "strict", "", "", "", ["-"]),
    # ---- -- terminator ----
    ("ev13-dashdash-consumed", "strict", "", "", "", ["-i", "--", "A=1"]),
    ("ev14-dashdash-only", "strict", "", "", "", ["-i", "--"]),
    # ---- -u / --unset ----
    ("ev15-u-inherited-unset", "strict", "", "GDROP=1", "",
     ["-u", "GDROP", "sh", "-c", 'printf %s "${GDROP-unset}"']),
    ("ev16-u-missing-keeps", "strict", "", "GKEEP=1", "",
     ["-u", "NOPE", "sh", "-c", 'printf %s "$GKEEP"']),
    ("ev17-u-empty-inert-under-i", "strict", "", "GDROP=1", "", ["-i", "-u", "A=B"]),
    ("ev18-u-eq-name-125", "strict", "", "GKEEP=1", "", ["-u", "A=B"]),
    ("ev19-u-empty-name-125", "strict", "", "", "", ["-u", ""]),
    ("ev20-unset-long", "strict", "", "GDROP=1", "",
     ["--unset=GDROP", "sh", "-c", 'printf %s "${GDROP-unset}"']),
    ("ev21-unset-attached", "strict", "", "GDROP=1", "",
     ["-uGDROP", "sh", "-c", 'printf %s "${GDROP-unset}"']),
    # ---- -0 / --null ----
    ("ev22-null-separated", "strict", "", "", "", ["-i", "-0", "A=1", "B=2"]),
    ("ev23-null-empty", "strict", "", "", "", ["-i", "-0"]),
    ("ev24-null-with-command-125", "strict", "", "", "", ["-i", "-0", "A=1", "printenv"]),
    # ---- usage / getopt diagnostics (all 125 + try-help) ----
    ("ev25-unknown-long", "strict", "", "", "", ["--bogus"]),
    ("ev26-ambiguous-long", "strict", "", "", "", ["--ignore"]),
    ("ev27-missing-short-value", "strict", "", "", "", ["-u"]),
    ("ev28-null-rejects-value", "strict", "", "", "", ["--null=x"]),
    # `#!/usr/bin/env -i x` arrives as ONE token "-i x": env's whitespace
    # optstring catches it with "invalid option -- ' '" + the shebang hint.
    ("ev29-shebang-misuse", "strict", "", "", "", ["-i x"]),
    # ... while the same words as two tokens are an assignment list plus the
    # command `x`, so the ordinary 127 path applies.
    ("ev29b-two-tokens", "strict", "", "", "", ["-i", "x"]),
    ("ev30-chdir-without-command-125", "strict", "", "", "", ["-i", "-C", "."]),
    # ---- -C / --chdir ----
    ("ev31-chdir-missing-125", "strict", "", "", "", ["-i", "-C", "no-such-dir-xyz", "printenv"]),
    ("ev32-chdir-relative-file-125", "strict", "mkdir d", "", "", ["-i", "-C", "d/f"]),
    # The cwd VALUE is not byte-comparable across platforms (GNU prints the
    # spelling as given, the Windows child prints a native absolute path), so
    # this row proves the launch path instead: the child runs after a
    # successful chdir and sees the constructed environment.
    ("ev33-chdir-runs-child", "strict", "mkdir d", "", "",
     ["-C", "d", "AX=9", "sh", "-c", "printf %s \"$AX\""]),
    # ---- -S / --split-string ----
    ("ev34-s-basic", "strict", "", "", "", ["-i", "-S", "A=1 B=2"]),
    ("ev35-s-single-quotes", "strict", "", "", "", ["-i", "-S", "A='x y'"]),
    ("ev36-s-double-quotes", "strict", "", "", "", ["-i", "-S", "A=\"x y\""]),
    ("ev37-s-escapes", "strict", "", "", "", ["-i", "-S", "A=1\\_B=2"]),
    ("ev38-s-underscore-in-dq", "strict", "", "", "", ["-i", "-S", "A=\"x\\_y\""]),
    ("ev39-s-backslash-c", "strict", "", "", "", ["-i", "-S", "A=1\\c B=2"]),
    ("ev40-s-comment", "strict", "", "", "", ["-i", "-S", "A=1 # B=2"]),
    ("ev41-s-hash-mid-token", "strict", "", "", "", ["-i", "-S", "A=x#y"]),
    ("ev42-s-unterminated-125", "strict", "", "", "", ["-i", "-S", "A='x"]),
    ("ev43-s-bad-escape-125", "strict", "", "", "", ["-i", "-S", "A=\\q"]),
    ("ev44-s-trailing-backslash-125", "strict", "", "", "", ["-i", "-S", "A=x\\"]),
    ("ev45-s-backslash-c-in-dq-125", "strict", "", "", "", ["-i", "-S", "A=\"x\\cy\""]),
    ("ev46-s-bad-var-125", "strict", "", "", "", ["-i", "-S", "A=$G"]),
    ("ev47-s-var-expansion", "strict", "", "GVAR=v1", "", ["-i", "-S", "A=${GVAR}"]),
    ("ev48-s-quoted-var-literal", "strict", "", "GVAR=v1", "", ["-i", "-S", "A='${GVAR}'"]),
    ("ev49-s-undefined-var-empty", "strict", "", "", "", ["-i", "-S", "A=${NOPEXYZ}"]),
    ("ev50-s-restarts-option-scan", "strict", "", "", "", ["-S", "-i A=1"]),
    # ---- option scan stops at the first operand ----
    ("ev51-option-after-assignment", "strict", "", "", "", ["-i", "A=1", "-u", "A"]),
    ("ev52-help-after-assignment", "strict", "", "", "", ["-i", "A=1", "--help"]),
    # ---- child status: 126 / 127 and the exec diagnostics ----
    ("ev53-not-found-127", "strict", "", "", "", ["-i", "nosuchcmd-env-xyz"]),
    ("ev54-dir-operand-126", "strict", "", "", "", ["-i", "./"]),
    ("ev55-whitespace-name-hint", "strict", "", "", "", ["-i", "no such cmd"]),
    # ---- the child sees exactly the constructed environment ----
    ("ev56-child-sees-assignment", "strict", "", "", "",
     ["WXA=1", "sh", "-c", "printf %s \"$WXA\""]),
    ("ev57-child-sees-inherited", "strict", "", "WXKEEP=7", "",
     ["WXKEEP=7", "sh", "-c", 'printf %s "$WXKEEP"']),
    ("ev58-child-inherited-then-unset", "strict", "", "WXDROP=1", "",
     ["-u", "WXDROP", "sh", "-c", 'printf %s "${WXDROP-unset}"']),
    ("ev59-child-exit-status", "exit", "", "", "",
     ["sh", "-c", "exit 3"]),
    # ---- help / version (branded dispatcher interception) ----
    ("ev60-help", "win", "", "", "", ["--help"]),
    ("ev61-version", "win", "", "", "", ["--version"]),
    # ---- debug traces (stderr is recorded, not gated: strict compares stdout) ----
    ("ev62-debug-cleaning", "strict", "", "", "", ["-i", "-v", "A=1"]),
    ("ev63-debug-setenv-order", "strict", "", "", "", ["-i", "-v", "B=2", "A=1"]),
]


DIFF_FX = ("printf 'keep\\nab-1\\nend\\n' > a.txt; "
           "printf 'keep\\nab-2\\nend\\n' > b.txt; "
           "touch -d @1577836800 a.txt b.txt")


diff_rows = [
    # ---- the dialect pair: escaped plus suppresses, bare plus does not ----
    # These two rows are the reason the shard exists. If the shared engine ever
    # moves back to `crate::bre`, d02 flips to rc 0 (bare + becomes a
    # quantifier and wrongly suppresses the hunk) and d01 flips to rc 1.
    ("d01-ignore-escaped-plus-suppresses", "strict", DIFF_FX, "", "",
     ["-I", r"^ab\+", "a.txt", "b.txt"]),
    ("d02-ignore-bare-plus-is-literal", "strict", DIFF_FX, "", "",
     ["-I", "^ab+", "a.txt", "b.txt"]),
    # A bare + must match the LITERAL character in the text: '^x+$' only
    # matches a line that really is "x+", so a change to "END" is reported.
    ("d03-ignore-bare-plus-matches-literal-line", "strict",
     "printf 'x+\\nend\\n' > c.txt; printf 'x+\\nEND\\n' > d.txt", "", "",
     ["-I", "^x+$", "c.txt", "d.txt"]),
    # ---- core diff surface (unified/context/normal + status) ----
    ("d04-normal", "strict", DIFF_FX, "", "", ["a.txt", "b.txt"]),
    ("d05-unified", "strict", DIFF_FX, "", "", ["-u", "a.txt", "b.txt"]),
    ("d06-context", "strict", DIFF_FX, "", "", ["-c", "a.txt", "b.txt"]),
    ("d07-identical", "strict",
     "printf 'same\\n' > a.txt; printf 'same\\n' > b.txt", "", "",
     ["a.txt", "b.txt"]),
    ("d08-brief", "strict", DIFF_FX, "", "", ["-q", "a.txt", "b.txt"]),
    ("d09-missing-operand", "strict", "", "", "", ["nosuch-a", "nosuch-b"]),
    ("d10-conflicting-styles", "strict", DIFF_FX, "", "",
     ["-u", "-c", "a.txt", "b.txt"]),
    ("d11-ignore-blank-lines", "strict",
     "printf 'a\\n\\nb\\n' > a.txt; printf 'a\\nb\\n' > b.txt", "", "",
     ["-B", "a.txt", "b.txt"]),
    ("d12-ignore-all-space", "strict",
     "printf 'a  b\\n' > a.txt; printf 'a b\\n' > b.txt", "", "",
     ["-w", "a.txt", "b.txt"]),
    ("d13-ignore-case", "strict",
     "printf 'Hello\\n' > a.txt; printf 'HELLO\\n' > b.txt", "", "",
     ["-i", "a.txt", "b.txt"]),
    # -U/-C are short-only VALUE options (no long form), which is the
    # exact shape #2032 fixed in argopt: with the empty-key bug the value
    # is dropped and the run silently falls back to normal-diff output.
    ("d14-unified-context-1", "strict",
     "seq 1 9 > a.txt; seq 1 9 | sed '5s/.*/X/' > b.txt; "
     "touch -d @1577836800 a.txt b.txt", "", "",
     ["-U", "1", "a.txt", "b.txt"]),
    ("d15-context-context-1", "strict",
     "seq 1 9 > a.txt; seq 1 9 | sed '5s/.*/X/' > b.txt; "
     "touch -d @1577836800 a.txt b.txt", "", "",
     ["-C", "1", "a.txt", "b.txt"]),
    ("d16-version", "strict", "", "", "", ["--version"]),
    ("d17-bad-ignore-regex", "strict", DIFF_FX, "", "",
     ["-I", "[unclosed", "a.txt", "b.txt"]),
    # ---- #2004 items 1-2: the invented long options are gone ----
    # `--diff-program` is diff3's option and `--exclude-dir` is GNU grep/rg's:
    # pristine diffutils 3.10 rejects both with "unrecognized option" rc 2.
    # After the removal the port answers through the same shared argopt
    # diagnostic, so stdout stays empty and rc parity holds on both rows.
    ("d18-invented-diff-program", "strict", DIFF_FX, "", "",
     ["--diff-program=foo", "a.txt", "b.txt"]),
    ("d19-invented-exclude-dir", "strict", DIFF_FX, "", "",
     ["--exclude-dir=sub", "-r", "a.txt", "b.txt"]),
    # ---- #2004: GNU's own directory-exclusion spelling ----
    # --exclude=PATTERN is what diffutils registers for recursion. The
    # differing skip.tmp pair drops out of the walk while the differing
    # keep.txt pair is reported; GNU echoes the option list in the per-file
    # header and the port reconstructs the same bytes, so the row is strict.
    ("d20-exclude-recursive", "strict",
     "mkdir -p d1 d2; printf 'keep-one\\n' > d1/keep.txt; "
     "printf 'keep-two\\n' > d2/keep.txt; printf 'x\\n' > d1/skip.tmp; "
     "printf 'y\\n' > d2/skip.tmp", "", "",
     ["-r", "--exclude=*.tmp", "d1", "d2"]),
    # Every differing name excluded: GNU prints nothing and exits 0.
    ("d21-exclude-recursive-all-excluded", "strict",
     "mkdir -p d1 d2; printf 'x\\n' > d1/f.tmp; printf 'y\\n' > d2/f.tmp", "", "",
     ["-r", "--exclude=*.tmp", "d1", "d2"]),
]


sdiff_rows = [
    # Same dialect, same pair, side-by-side rendering instead of hunks.
    ("sd01-ignore-escaped-plus", "strict", DIFF_FX, "", "",
     ["-I", r"^ab\+", "a.txt", "b.txt"]),
    ("sd02-ignore-bare-plus", "strict", DIFF_FX, "", "",
     ["-I", "^ab+", "a.txt", "b.txt"]),
    ("sd03-default", "strict", DIFF_FX, "", "", ["a.txt", "b.txt"]),
    ("sd04-identical", "strict",
     "printf 'same\\n' > a.txt; printf 'same\\n' > b.txt", "", "",
     ["a.txt", "b.txt"]),
    ("sd05-version", "strict", "", "", "", ["--version"]),
    ("sd06-bad-ignore-regex", "strict", DIFF_FX, "", "",
     ["-I", "[unclosed", "a.txt", "b.txt"]),
]


diff3_rows = [
    # diff3 shares the engine but accepts no -I, so its rows cover the merge
    # surface the shared code actually serves here.
    ("d301-clean-merge", "strict",
     "printf 'a\\nb\\n' > mine.txt; printf 'a\\nb\\n' > older.txt; "
     "printf 'a\\nb\\n' > yours.txt", "", "",
     ["mine.txt", "older.txt", "yours.txt"]),
    ("d302-conflict-report", "strict",
     "printf 'a\\nMINE\\n' > mine.txt; printf 'a\\nbase\\n' > older.txt; "
     "printf 'a\\nYOURS\\n' > yours.txt", "", "",
     ["mine.txt", "older.txt", "yours.txt"]),
    ("d303-version", "strict", "", "", "", ["--version"]),
    # #2000: a directory operand fails the first pair containing it
    # (rc 2, empty stdout; the stderr line itself is unit-pinned in
    # diff3.rs directory_operand_message_matches_gnu).
    ("d304-dir-third", "strict",
     "mkdir dirx; printf 'x\\n' > mine.txt; printf 'x\\n' > older.txt", "", "",
     ["mine.txt", "older.txt", "dirx"]),
    ("d305-dir-first", "strict",
     "mkdir dirx; printf 'x\\n' > older.txt; printf 'y\\n' > yours.txt", "", "",
     ["dirx", "older.txt", "yours.txt"]),
    ("d306-three-dirs", "strict",
     "mkdir d1; mkdir d2; mkdir d3", "", "",
     ["d1", "d2", "d3"]),
]



# --- recovered gate tables -------------------------------------------------
# Recovered from the unmerged port branches that wrote them (split
# f536e741, install afcf3444, patch f1d23104, hexdump a0524a8d). Those
# branches never merged, so since #2073 the commands are claimed by a
# shard while the gate scores nothing for them. Only the rows that agree
# with GNU 9.4 on this tree are carried; the rest are listed in Item 208.

HEXDUMP_A3 = "printf abc > a3"
HEXDUMP_U5 = "printf '\\200\\377\\000\\177\\033' > u5"
HEXDUMP_ZERO64 = "head -c 64 /dev/zero > z"
HEXDUMP_F4 = "printf '\\000\\000\\200\\077' > f"

hexdump_rows = [
    # /usr/bin/hexdump, util-linux 2.39.3 (Ubuntu 24.04). The harness feeds stdin
    # from a regular file, so -s on stdin seeks there exactly as the library's
    # seekable-stdin model does.
    # All 38 rows of the recovered table (a0524a8d) are carried again. Three
    # rows keep the recovered intent but not its literal spelling, because
    # the recovered spelling does not do what GNU does on this oracle:
    #   hd09: a -e argument is one whole format program, so the offset unit,
    #         the byte unit and the newline unit share a single argument; a
    #         bare -e "%07_ax " is "bad format" on util-linux.
    #   hd34: -e "\n" is "bad format" for the same reason; the newline unit
    #         belongs inside the quoted program.
    #   hd17: util-linux prints "Is a directory" but still exits 0, so the
    #         row gates stdout+rc like every other strict row.
    # Left out on purpose: --color=auto needs a colour TTY, so its bytes are
    # not deterministic without a pty the gate cannot own.

    ("hd01-default", "strict", "", "", "0123456789abcdefABCDEFGHIJKLMNOP", []),
    ("hd02-canonical", "strict", "", "", "ABC", ["-C"]),
    ("hd03-octal1", "strict", "", "", "abc", ["-b"]),
    ("hd04-char", "strict", "", "", "abc", ["-c"]),
    ("hd05-dec2", "strict", "", "", "abc", ["-d"]),
    ("hd06-oct2", "strict", "", "", "abc", ["-o"]),
    ("hd07-hex2", "strict", "", "", "defgh", ["-x"]),
    ("hd08-stacked-modes", "strict", "", "", "abc", ["-C", "-x"]),
    # One -e argv element: the format *program*, not one unit per -e.
    ("hd09-lower-a", "strict", "", "", "abc",
     ["-e", "\"%07_ax \" 3/1 \"%02x \" \"\\n\""]),
    ("hd10-upper-A", "strict", "", "", "abc",
     ["-e", "3/1 \"%02x \" \"%_Ax\\n\""]),
    ("hd11-u-names", "strict", HEXDUMP_U5, "", "",
     ["-e", "5/1 \"%_u \" \"\\n\"", "u5"]),
    ("hd12-c-escapes", "strict", HEXDUMP_U5, "", "",
     ["-e", "5/1 \"%_c \" \"\\n\"", "u5"]),
    ("hd13-skip-to-end", "strict", HEXDUMP_A3, "", "", ["-s", "3", "a3"]),
    ("hd14-skip-past-end", "strict", HEXDUMP_A3, "", "", ["-s", "100", "a3"]),
    ("hd15-skip-huge", "strict", HEXDUMP_A3, "", "", ["-s", "4294967295", "a3"]),
    # "-" is an operand, not stdin: GNU reports it as a missing file.
    ("hd16-dash-is-a-file", "strict", "", "", "abc", ["-"]),
    ("hd17-directory", "strict", "mkdir d", "", "", ["d"]),
    ("hd18-long-canonical", "strict", "", "", "abc", ["--canonical"]),
    ("hd19-long-length", "strict", "", "", "abc", ["--length", "2", "-C"]),
    ("hd20-long-skip", "strict", HEXDUMP_A3, "", "", ["--skip", "1", "-C", "a3"]),
    ("hd21-squeeze", "strict", "head -c 64 /dev/zero > z", "", "", ["-C", "z"]),
    ("hd22-no-squeezing", "strict", HEXDUMP_ZERO64, "", "",
     ["--no-squeezing", "-C", "z"]),
    ("hd23-ambiguous-long", "strict", "", "", "abc", ["--form", "x"]),
    ("hd24-bad-conversion", "strict", "", "", "abc", ["-e", "\"%q\""]),
    ("hd25-bad-byte-count", "strict", "", "", "abc", ["-e", "/3 \"%d\""]),
    ("hd26-no-consuming-format", "strict", "", "", "abc", ["-e", "\"hello\""]),
    ("hd27-color-mode-bad", "strict", "", "", "abc", ["--color=bogus", "-C"]),
    ("hd28-color-never", "strict", "", "", "abc",
     ["--color=never", "-e", "3/1 \"%02x_L[red] \" \"\\n\""]),
    ("hd29-color-always", "strict", "", "", "abc",
     ["--color=always", "-e", "3/1 \"%02x_L[red:0x62] \" \"\\n\""]),
    ("hd30-skip-spans-files", "strict", "printf abc > a3; printf defgh > d5", "", "", ["-s", "4", "a3", "d5"]),
    ("hd31-version", "strict", "", "", "", ["-V"]),
    ("hd32-help", "strict", "", "", "", ["-h"]),
    ("hd33-float", "strict", HEXDUMP_F4, "", "", ["-e", "1/4 \"%e\\n\"", "f"]),
    ("hd34-signed-bytes", "strict", HEXDUMP_U5, "", "",
     ["-e", "4/1 \"%2d\" \"\\n\"", "u5"]),
    ("hd35-stdin-skip-length", "strict", "", "", "0123456789", ["-s", "4", "-n", "2", "-C"]),
    ("hd36-file-then-dash", "strict", HEXDUMP_A3, "", "", ["a3", "-"]),
    ("hd37-size-suffix", "strict", "", "", "abc", ["-n", "1KiB", "-C"]),
    ("hd38-bad-size", "strict", "", "", "abc", ["-n", "1.5"]),
    # #2198 review rows, probed on this oracle before they were written.
    # hd39-hd41: %_A is the end-of-data address. util-linux skips its unit on
    # every block (with the units listed after it), never repeats the data
    # unit of a format string that ends in it, and prints it once after the
    # last block; the 1/1 shape is where a per-block %_a reading shows.
    ("hd39-upper-a-per-byte", "strict", "", "", "abc",
     ["-e", "1/1 \"%02x \" \"%_Ax\\n\""]),
    ("hd40-upper-a-leading", "strict", "", "", "abc",
     ["-e", "\"%07_Ax\\n\" 1/1 \"%02x \""]),
    ("hd41-upper-a-skip", "strict", "", "", "abc",
     ["-s", "1", "-e", "1/1 \"%02x \" \"%_Ax\\n\""]),
    # hd42-hd43: escape() walks bytes and rewrites in place (a multibyte
    # character cut by a backslash is not a panic; the bytes after a
    # collapsed escape stay where they lie).
    ("hd42-multibyte-escape", "strict", "", "", "abc",
     ["-e", "\"a\\éb\""]),
    ("hd43-escape-in-place", "strict", "", "", "abc",
     ["-e", "\"a\\qb\" 1/1 \"%02x \""]),
    # hd44-hd46: the counts are strtol into a C int. Out of range is
    # `bad format`; in-range values are truncated to 32 bits.
    ("hd44-count-overflow", "strict", "", "", "abc",
     ["-e", "2/9223372036854775808 \"%s\""]),
    ("hd45-count-int-width", "strict", "", "", "abc",
     ["-e", "/4294967297 \"%d\""]),
    ("hd46-negative-count", "strict", "", "", "abc",
     ["-e", "2147483648/1 \"%d\""]),
    # hd47-hd51: the diagnostic families. stderr is shadowed, not gated, so
    # these rows pin the exit status and the empty stdout.
    ("hd47-bad-format-unquoted", "strict", "", "", "abc", ["-e", "%d"]),
    ("hd48-bad-format-unclosed", "strict", "", "", "abc", ["-e", "\"%d"]),
    ("hd49-count-multiple-conversions", "strict", "", "", "abc",
     ["-e", "/4 \"%d%d\""]),
    ("hd50-percent-percent", "strict", "", "", "abc", ["-e", "\"%%\""]),
    ("hd51-s-needs-width", "strict", "", "", "abc", ["-e", "\"%s\""]),
    # hd52-hd57: the grammar and byte-count rules around them.
    ("hd52-reps-then-byte-count", "strict", "", "", "abc",
     ["-e", "3 1 \"%d\""]),
    ("hd53-zero-byte-count", "strict", "", "", "abc", ["-e", "/0 \"%d\""]),
    ("hd54-s-precision", "strict", "", "", "abc", ["-e", "\"%.2s \""]),
    ("hd55-address-block-size", "strict", "", "", "abc",
     ["-e", "/1 \"%_ad\\n\""]),
    ("hd56-float-default-size", "strict", "", "", "abc", ["-e", "/ \"%e\""]),
    ("hd57-format-file", "strict", "printf '/1 \"%%d\"\\n' > fmt", "", "",
     ["-f", "fmt"]),
    # hd58-hd59: a program that reads no block still opens every operand
    # and still parses -n/-s (util-linux next()/doskip() run before the
    # first block); rc-only rows like hd47-hd51.
    ("hd58-no-consuming-format-missing-operand", "strict", "", "", "abc",
     ["-e", "\"hello\"", "nosuch"]),
    ("hd59-no-consuming-format-bad-length", "strict", "", "", "abc",
     ["-e", "\"hello\"", "-n", "1.5"]),
    # hd60: a `*` immediately followed by a count is bad format (util-linux
    # has no `*` marker at all); rc-only like hd47-hd51.
    ("hd60-star-count", "strict", "", "", "abc",
     ["-e", "*1 \"%d\" "]),
    # hd61-hd63: behind a `*` the slash must carry the byte count 1..8 that
    # main accepted; no count, `/0` or a count above 8 there is bad format
    # like util-linux (rc-only like hd60).
    ("hd61-star-bare-slash", "strict", "", "", "abc",
     ["-e", "*/ \"%d\""]),
    ("hd62-star-zero-byte-count", "strict", "", "", "abc",
     ["-e", "*/0 \"%d\""]),
    ("hd63-star-large-byte-count", "strict", "", "", "0123456789abcdef",
     ["-e", "*/16 \"%s\""]),
    # hd64-hd68: a byte count is judged as written, before the C-int wrap;
    # behind a `*` a count of 32 bits or more is bad format like util-linux,
    # never the truncated 1..8. hd68 is the plain unit the oracle accepts
    # (/16 reads 16 bytes; main's old limit of 8 is lifted to the oracle).
    ("hd64-star-count-wrap", "strict", "", "", "abc",
     ["-e", "*/4294967297 \"%d\""]),
    ("hd65-star-count-wrap-space", "strict", "", "", "abc",
     ["-e", "*/4294967298 \"%d \""]),
    ("hd66-star-count-wrap-2p33", "strict", "", "", "abc",
     ["-e", "*/8589934593 \"%d \""]),
    ("hd67-star-count-wrap-big", "strict", "", "", "abc",
     ["-e", "*/12884901889 \"%d \""]),
    ("hd68-plain-byte-count-16", "strict", "", "", "0123456789abcdef",
     ["-e", "/16 \"%s\""]),
]

install_rows = [
    # install gate cases (#1987 on the #1986 rust2 port), TAB-separated.
    # Oracle: /usr/bin/install, GNU coreutils 9.4 (WSL), by explicit operand
    # path (never a PATH lookup). All 51 rows of the recovered table
    # (afcf3444) are carried. in19 and in21 keep the recovered intent but not
    # its literal mode spelling, because the Windows mode model has a single
    # write bit: 444 and 400, and 644 and 755, collapse to the same value
    # here. Both variants make GNU copy (removed + arrow, rc 0), so in19 asks
    # for -m 644 and in21 chmods the destination 444; a compare that skipped
    # would still fail. in25, in53, in54 and in56 are exit-mode: --debug's
    # copy-mechanism line carries GNU's runtime probe of the copy it just
    # made (`copy offload: yes` whenever copy_file_range(2) works, which the
    # ext4 oracle's sources always do), and this port's Win32 copy path never
    # offloads and reports `unsupported` (#1987 item 6); in55 is strict
    # because a failed copy reports `unknown` on both sides. The
    # VERSION_CONTROL rows also export
    # WSLENV=VERSION_CONTROL:LC_ALL:LC_CTYPE:LANG: when the gate itself runs
    # under a WSL bash, WSL interop drops Linux-only variables bound for a
    # Win32 child unless WSLENV names them, so without this the port never
    # saw the per-row value and both sides could agree for the wrong reason.
    # Under Git Bash the extra variable is inert.

    ("in01-basic", "strict", "printf A > s", "", "", ["s", "d"]),
    ("in02-verbose", "strict", "printf A > s", "", "", ["-v", "s", "d"]),
    ("in03-verbose-overwrite", "strict", "printf A > s; printf B > d", "", "", ["-v", "s", "d"]),
    ("in04-verbose-into-dir", "strict", "printf A > s; mkdir out; printf B > out/s", "", "", ["-v", "s", "out"]),
    ("in05-verbose-dir-trailing-slash", "strict", "printf A > s; mkdir out", "", "", ["-v", "s", "out/"]),
    ("in06-readonly-dest", "strict", "printf A > s; printf B > d; chmod 444 d", "", "", ["-v", "s", "d"]),
    ("in07-hardlinked-dest", "strict", "printf A > s; printf B > d; ln d d2", "", "", ["-v", "s", "d"]),
    ("in08-backup-empty", "strict", "printf A > s; printf B > d", "", "", ["-v", "--backup=", "s", "d"]),
    ("in09-backup-empty-existing", "strict", "printf A > s; printf B > d; printf C > d.~1~", "", "", ["-v", "--backup=", "s", "d"]),
    ("in10-backup-env-numbered", "strict", "printf A > s; printf B > d", "VERSION_CONTROL=numbered,WSLENV=VERSION_CONTROL:LC_ALL:LC_CTYPE:LANG", "", ["-v", "--backup=", "s", "d"]),
    ("in11-backup-env-bogus", "strict", "printf A > s; printf B > d", "VERSION_CONTROL=bogus,WSLENV=VERSION_CONTROL:LC_ALL:LC_CTYPE:LANG", "", ["-b", "s", "d"]),
    ("in12-backup-env-bogus-explicit", "strict", "printf A > s; printf B > d", "VERSION_CONTROL=bogus", "", ["-v", "--backup=numbered", "s", "d"]),
    ("in13-backup-env-ambiguous", "strict", "printf A > s; printf B > d", "VERSION_CONTROL=n,WSLENV=VERSION_CONTROL:LC_ALL:LC_CTYPE:LANG", "", ["--backup=", "s", "d"]),
    ("in14-backup-invalid", "strict", "printf A > s; printf B > d", "", "", ["--backup=bogus", "s", "d"]),
    ("in15-backup-b-verbose", "strict", "printf A > s; printf B > d", "", "", ["-v", "-b", "s", "d"]),
    ("in16-suffix-enables-backup", "strict", "printf A > s; printf B > d", "", "", ["-v", "-S", ".bak", "s", "d"]),
    ("in17-dir-source", "strict", "mkdir dir1", "", "", ["dir1", "dst"]),
    ("in18-dir-source-mixed", "strict", "mkdir dir1 out; printf A > f", "", "", ["-v", "dir1", "f", "out"]),
    ("in19-compare-mode-differs", "strict", "printf A > s; printf A > d; chmod 444 d", "", "", ["-C", "-v", "-m", "644", "s", "d"]),
    ("in20-compare-identical-verbose", "strict", "printf A > s; printf A > d; chmod 644 d", "", "", ["-C", "-v", "-m", "644", "s", "d"]),
    ("in21-compare-default-mode-on-644", "strict", "printf A > s; printf A > d; chmod 444 d", "", "", ["-C", "-v", "s", "d"]),
    ("in22-compare-content-differs", "strict", "printf A > s; printf B > d; chmod 644 d", "", "", ["-C", "-v", "-m", "644", "s", "d"]),
    ("in23-compare-special-bits", "strict", "printf A > s; printf A > d", "", "", ["-C", "-v", "-m", "u+s", "s", "d"]),
    ("in24-compare-755-exe", "strict", "printf A > s; printf A > d.exe; chmod 755 d.exe", "", "", ["-C", "-v", "s", "d.exe"]),
    ("in25-debug", "exit", "printf A > s", "", "", ["--debug", "s", "d"]),
    ("in26-debug-compare-skip", "strict", "printf A > s; printf A > d.exe; chmod 755 d.exe", "", "", ["--debug", "-C", "s", "d.exe"]),
    ("in27-debug-dir", "strict", "", "", "", ["--debug", "-d", "x/y"]),
    ("in28-mode-u-eq", "strict", "printf A > s", "", "", ["-m", "u=", "s", "d"]),
    ("in29-mode-a-eq", "strict", "printf A > s", "", "", ["-m", "a=", "s", "d"]),
    ("in30-mode-eq", "strict", "printf A > s", "", "", ["-m", "=", "s", "d"]),
    ("in31-mode-too-big", "strict", "printf A > s", "", "", ["-m", "17777", "s", "d"]),
    ("in32-mode-who-only", "strict", "printf A > s", "", "", ["-m", "u", "s", "d"]),
    ("in33-context-arg", "strict", "printf A > s", "", "", ["--context=foo", "s", "d"]),
    ("in34-context-bare", "strict", "printf A > s", "", "", ["--context", "s", "d"]),
    ("in35-context-empty", "strict", "printf A > s", "", "", ["--context=", "s", "d"]),
    ("in36-Z", "strict", "printf A > s", "", "", ["-Z", "s", "d"]),
    ("in37-preserve-context", "strict", "printf A > s", "", "", ["--preserve-context", "s", "d"]),
    ("in38-suffix-swallows-context", "strict", "printf A > s; printf B > d", "", "", ["-S", "--context=x", "-b", "s", "d"]),
    ("in39-same-file", "strict", "printf A > s", "", "", ["-v", "s", "s"]),
    ("in40-same-file-dot", "strict", "printf A > s", "", "", ["-v", "-b", "s", "./s"]),
    ("in41-hardlink-src-into-dir", "strict", "printf A > s; mkdir sub; ln s sub/s", "", "", ["-v", "s", "sub"]),
    ("in42-dir-dest-in-target", "strict", "printf A > s; mkdir -p out/s", "", "", ["s", "out"]),
    ("in43-T-dir", "strict", "printf A > s; mkdir d", "", "", ["-T", "s", "d"]),
    ("in44-T-extra", "strict", "printf A > s", "", "", ["-T", "s", "d", "e"]),
    ("in45-t-and-T", "strict", "printf A > s", "", "", ["-t", "d", "-T", "s"]),
    ("in46-multiple-t", "strict", "printf A > s", "", "", ["-t", "x", "-t", "y", "s"]),
    ("in47-D-t-verbose", "strict", "printf A > s", "", "", ["-v", "-D", "-t", "x/y", "s"]),
    ("in48-D-verbose", "strict", "printf A > s", "", "", ["-v", "-D", "s", "a/b/d"]),
    ("in49-verbose-failed-create", "strict", "printf A > s", "", "", ["-v", "s", "nodir/d"]),
    ("in50-mode-before-compare-conflict", "strict", "printf A > s", "", "", ["-C", "-p", "-m", "bogus", "s", "d"]),
    ("in51-backup-before-operands", "strict", "", "", "", ["--backup=bogus"]),
    # --debug placements of GNU's copy-mechanism line (probed 9.4, #1987
    # item 6): a directory install prints no copy line (in27); -D prints it
    # after the arrow; an overwrite prints removed + arrow + the line; a
    # stdin-alias source is a data copy too. Those are exit-mode like in25,
    # because the line's first field is GNU's runtime probe of the copy it
    # just made (`copy offload: yes` whenever copy_file_range(2) works on the
    # source: a regular file, or /dev/stdin when the gate feeds a regular
    # file; `unsupported` through a pipe), while this port's Win32 copy path
    # never offloads and always reports `unsupported`. The one strict row is
    # byte-exact on both sides: a failed copy reports `unknown` throughout.
    ("in53-debug-D", "exit", "printf A > s", "", "", ["--debug", "-D", "s", "a/b/d"]),
    ("in54-debug-overwrite", "exit", "printf A > s; printf B > d", "", "", ["--debug", "s", "d"]),
    ("in55-debug-copy-fails", "strict", "printf A > s", "", "", ["--debug", "s", "nodir/d"]),
    ("in56-debug-stdin-alias", "exit", "", "", "hello", ["--debug", "/dev/stdin", "d"]),
    # A skipped -C destination is silent even under -v (#1987 item 7; probed
    # 9.4: GNU prints nothing). stdout must stay empty here; the stderr
    # silence is pinned by the unit test and gate/stderr-check.sh.
    ("in57-compare-true-skip-verbose", "strict", "printf A > s; printf A > d; chmod 644 d", "", "", ["--compare", "-v", "-m", "644", "s", "d"]),
    ("in58-compare-true-skip-default", "strict", "printf A > s; printf A > d; chmod 755 d", "", "", ["-C", "-v", "s", "d"]),
    # getopt hands the word after a value-taking option to that option,
    # whatever it looks like (probed 9.4, #2202 review): `-S --context` is
    # the suffix `--context` and the backup is `d--context`; a pre-existing
    # `d-Z` stays. The port's bare-spelling pass used to rewrite that word
    # as the option (`--context` to -Z, `--backup` to -b), so the backup
    # became `d-Z` / `d-b`. The strict rows carry the arrow line; the rows
    # whose face is a diagnostic keep the verdict on stdout + rc and put the
    # diagnostic in the shadow-stderr ledger.
    ("in59-suffix-value-bare-context", "strict", "printf A > s; printf B > d; printf Z > d-Z", "", "", ["-v", "--backup=simple", "-S", "--context", "s", "d"]),
    ("in60-suffix-value-bare-backup", "strict", "printf A > s; printf B > d", "", "", ["-v", "-b", "-S", "--backup", "s", "d"]),
    ("in61-suffix-abbrev-value-bare-context", "strict", "printf A > s; printf B > d", "", "", ["-v", "--backup=simple", "--suf", "--context", "s", "d"]),
    ("in62-suffix-value-dd", "strict", "printf A > s; printf B > d", "", "", ["-v", "--backup=simple", "-S", "--", "s", "d"]),
    ("in63-mode-value-bare-context", "strict", "printf A > s", "", "", ["-m", "--context", "s", "d"]),
    ("in64-t-value-bare-backup", "strict", "printf A > s", "", "", ["-t", "--backup", "s"]),
]

patch_rows = [
    # GNU patch 2.7.6 (/usr/bin/patch on WSL), LC_ALL=C. --help is not
    # listed: GNU prints argv[0] in its usage line and the harness names the
    # program differently per side. All 33 rows of the recovered table
    # (f1d23104) are carried; the 20 held back in #2077 are the ones this
    # table closes. -e/-E rows need no editor binary: GNU spawns `ed`, which
    # does not exist on Windows, so the port interprets the ed script itself
    # (a/c/d/i/s/w/q with numeric, `.` and `$` addresses). --merge is the
    # port's own per-hunk merge; --merge=diff3 adds the preimage between
    # `|||||||` markers.

    ("pt01-version", "strict", "", "", "", ["--version"]),
    ("pt02-short-v", "strict", "", "", "", ["-v"]),
    ("pt03-no-short-q", "strict",
     "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff",
     "", "", ["-q", "-i", "p.diff"]),
    ("pt04-extra-operand", "strict", "", "", "", ["a", "b", "c"]),
    ("pt05-apply", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["-i", "p.diff"]),
    ("pt06-quiet-long", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["--quiet", "-i", "p.diff"]),
    ("pt07-offset-debug", "strict",
     "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff; printf 'z\\na\\nb\\nc\\n' > f",
     "", "", ["-x1", "-i", "p.diff"]),
    ("pt08-b-compat", "strict",
     "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff",
     "", "", ["-b", ".bak", "f", "p.diff"]),
    ("pt09-prefix-short", "strict",
     "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff",
     "", "", ["-b", "-B", "bk_", "-Y", "y_", "-i", "p.diff"]),
    ("pt10-merge-conflict", "strict",
     "printf '1\\n2\\n3\\nX\\n5\\n6\\n7\\n8\\n' > m; printf -- '--- m\\n+++ m\\n@@ -1,7 +1,7 @@\\n 1\\n 2\\n 3\\n-4\\n+FOUR\\n 5\\n 6\\n 7\\n' > m.diff",
     "", "", ["--merge", "-o", "-", "m", "m.diff"]),
    ("pt11-merge-diff3", "strict",
     "printf '1\\n2\\n3\\nX\\n5\\n6\\n7\\n8\\n' > m; printf -- '--- m\\n+++ m\\n@@ -1,7 +1,7 @@\\n 1\\n 2\\n 3\\n-4\\n+FOUR\\n 5\\n 6\\n 7\\n' > m.diff",
     "", "", ["--merge=diff3", "-o", "-", "m", "m.diff"]),
    ("pt12-merge-in-place", "strict",
     "printf '1\\n2\\n3\\nX\\n5\\n6\\n7\\n8\\n' > m; printf -- '--- m\\n+++ m\\n@@ -1,7 +1,7 @@\\n 1\\n 2\\n 3\\n-4\\n+FOUR\\n 5\\n 6\\n 7\\n' > m.diff",
     "", "", ["--merge", "m", "m.diff"]),
    ("pt13-merge-applied", "strict",
     "printf '1\\ntwo\\n3\\n' > m; printf -- '--- m\\n+++ m\\n@@ -1,3 +1,3 @@\\n 1\\n-2\\n+two\\n 3\\n' > m.diff",
     "", "", ["--merge", "m", "m.diff"]),
    ("pt14-ifdef", "strict",
     "printf 'a\\nb\\nc\\nd\\ne\\n' > i; printf -- '--- i\\n+++ i\\n@@ -1,4 +1,4 @@\\n a\\n+new\\n b\\n c\\n-d\\n' > i.diff",
     "", "", ["-D", "FOO", "-o", "-", "i", "i.diff"]),
    ("pt15-ed", "strict",
     "printf 'one\\ntwo\\nthree\\nfour\\nfive\\n' > e; printf '5a\\nsix\\n..\\n.\\ns/.//\\n4d\\n2c\\nTWO\\n.\\n' > e.ed",
     "", "", ["-e", "-o", "-", "e", "e.ed"]),
    ("pt16-ed-autodetect", "strict",
     "printf 'one\\ntwo\\nthree\\nfour\\nfive\\n' > e; printf '5a\\nsix\\n..\\n.\\ns/.//\\n4d\\n2c\\nTWO\\n.\\n' > e.ed",
     "", "", ["e", "e.ed"]),
    ("pt17-ed-bad-address", "strict",
     "printf 'one\\ntwo\\nthree\\nfour\\nfive\\n' > e; printf '5a\\nsix\\n..\\n.\\ns/.//\\n4d\\n2c\\nTWO\\n.\\n' > e.ed; printf '99d\\n' > bad.ed",
     "", "", ["-e", "e", "bad.ed"]),
    ("pt18-ed-without-origfile", "strict", "printf 'one\\ntwo\\nthree\\nfour\\nfive\\n' > e; printf '5a\\nsix\\n..\\n.\\ns/.//\\n4d\\n2c\\nTWO\\n.\\n' > e.ed", "", "", ["-i", "e.ed"]),
    ("pt19-quoting-default", "strict",
     "printf 'a\\n' > 's p'; printf -- '--- s p\\t\\n+++ s p\\t\\n@@ -1 +1 @@\\n-a\\n+b\\n' > q.diff",
     "", "", ["--dry-run", "-i", "q.diff"]),
    ("pt20-quoting-c", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["--quoting-style=c", "-i", "p.diff"]),
    ("pt21-quoting-ambiguous", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["--quoting-style=she", "-i", "p.diff"]),
    ("pt22-reject-context", "strict",
     "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff; printf 'a\\nz\\nc\\n' > f",
     "", "", ["-f", "--reject-format=context", "-i", "p.diff"]),
    ("pt23-reject-normal", "strict", "printf 'a\\nb\\n' > f; printf '2c2\\n< zz\\n---\\n> B\\n' > n.diff", "", "", ["f", "n.diff"]),
    ("pt24-reject-format-bad", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["--reject-format=foo", "-i", "p.diff"]),
    ("pt25-time-mismatch", "strict",
     "printf 'a\\nb\\n' > t; printf -- '--- t\\t2020-01-01 00:00:00 +0000\\n+++ t\\t2021-06-07 08:09:10 +0000\\n@@ -1,2 +1,2 @@\\n a\\n-b\\n+B\\n' > t.diff",
     "", "", ["-Z", "t", "t.diff"]),
    ("pt26-get-dry-run", "strict", "mkdir RCS; : > RCS/v.c,v; printf -- '--- v.c\\n+++ v.c\\n@@ -1 +1 @@\\n-a\\n+b\\n' > v.diff", "", "", ["-g1", "--dry-run", "v.c", "v.diff"]),
    ("pt27-binary-endings", "strict",
     "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff; printf 'a\\r\\nb\\r\\nc\\r\\n' > f",
     "", "", ["-f", "--binary", "-i", "p.diff"]),
    ("pt28-directory", "strict",
     "mkdir sub; printf 'a\\nb\\nc\\n' > sub/f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > sub/p.diff",
     "", "", ["-d", "sub", "-i", "p.diff"]),
    ("pt29-output-name", "strict",
     "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff",
     "", "", ["-o", "out", "f", "p.diff"]),
    ("pt30-bad-get", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["-g", "abc", "-i", "p.diff"]),
    ("pt31-empty-prefix", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["-B", "@EMPTY@", "-i", "p.diff"]),
    ("pt32-missing-patch", "strict", "", "", "", ["-i", "nosuch"]),
    ("pt33-garbage-context", "strict", "printf 'x\\ny\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,2 +1,2 @@\\n x\\n-y\\n+z\\n' > p.diff", "", "", ["-c", "f", "p.diff"]),
    ("pt34-short-g", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["-g", "1", "-i", "p.diff"]),
    ("pt35-short-m", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["-m", "-i", "p.diff"]),
    ("pt36-debug-not-number", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["-x", "-i", "p.diff"]),
    ("pt37-quoting-empty", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["--quoting-style=", "-i", "p.diff"]),
    ("pt38-quoting-abbrev", "strict", "printf 'a\\nb\\nc\\n' > f; printf -- '--- f\\n+++ f\\n@@ -1,3 +1,3 @@\\n a\\n-b\\n+B\\n c\\n' > p.diff", "", "", ["--quoting-style=shell-a", "-i", "p.diff"]),
]

split_rows = [
    # 6 of the 26 rows the recovered table carried still disagree with GNU 9.4
    # on this tree and are held back: the help/version text, and four --filter
    # rows whose wording and exit status differ. They are listed in Item 208.
    # The byte-size rows now pass, because parse_size learned coreutils' suffix
    # grammar (kB/kD decimal, K/KiB binary, a bare unit allowed, Q/R saturated).

    ("sp06-bytes-kiB", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-b", "1kiB", "big"]),
    ("sp08-bytes-512b", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-b", "2b", "big"]),
    ("sp09-bytes-gB-invalid", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["-b", "1gB", "big"]),
    ("sp10-bytes-B-invalid", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["-b", "1B", "big"]),
    ("sp11-bytes-saturate", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-b", "1Q", "big"]),
    ("sp13-lines-unit-invalid", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-l", "1k", "in5"]),
    ("sp17-verbose-plain", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-l", "2", "--verbose", "in5"]),
    ("sp19-verbose-space", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-l", "2", "--verbose", "in5", "a b"]),
    ("sp20-multichar-separator", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-t", "a'b", "in5"]),
    ("sp21-unbuffered-rr-k", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-u", "-n", "r/2/2", "in5"]),
    ("sp22-rr-k", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-n", "r/2/2", "in5"]),
    ("sp23-unbuffered-rr-verbose", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-u", "--verbose", "-n", "r/3", "in5"]),
    ("sp24-rr-more-chunks", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["--verbose", "-n", "r/8", "in5"]),
    ("sp25-rr-elide", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["-e", "--verbose", "-n", "r/8", "in5"]),
    ("sp26-extra-operand", "strict", "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n' > in5", "", "", ["in5", "p", "q"]),
    ("sp03-bytes-kB", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-b", "1kB", "big"]),
    ("sp04-bytes-mB", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-b", "1mB", "big"]),
    ("sp05-bytes-bare-K", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-b", "K", "big"]),
    ("sp07-bytes-kD", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-b", "1kD", "big"]),
    ("sp12-line-bytes-kB", "strict", "head -c 3000 /dev/zero | tr '\\0' 'x' > big", "", "", ["--verbose", "-C", "1kB", "big"]),
]

# sonus wave3: pgrep/pkill/killall (procps-ng + psmisc) and
# namei/which/whereis (util-linux + Debian which). See TABLE_NOTES for the
# rows that are deliberately absent.
pgrep_rows = [
    ("pg01-no-args", "strict", "", "", "", []),
    ("pg02-nomatch", "strict", "", "", "", ["wxgt_np_zz"]),
    ("pg03-nomatch-count", "strict", "", "", "", ["-c", "wxgt_np_zz"]),
    ("pg04-nomatch-exact", "strict", "", "", "", ["-x", "wxgt_np_zz"]),
    ("pg05-nomatch-exact-count", "strict", "", "", "", ["-c", "-x", "wxgt_np_zz"]),
    ("pg06-nomatch-list-name", "strict", "", "", "", ["-l", "-x", "wxgt_np_zz"]),
    ("pg07-nomatch-list-full", "strict", "", "", "", ["-a", "wxgt_np_zz"]),
    ("pg08-newest-oldest", "strict", "", "", "", ["-n", "-o", "wxgt_np_zz"]),
    ("pg09-bad-regex", "strict", "", "", "", ["["]),
    ("pg10-pidfile-missing", "strict", "", "", "", ["-F", "__NOPE__"]),
    ("pg11-logpidfile-without-F", "strict", "", "", "", ["-L", "wxgt_np_zz"]),
    ("pg12-bad-user", "strict", "", "", "", ["-u", "wxgt_no_such_user_zz", "wxgt_np_zz"]),
    ("pg13-bad-signal", "strict", "", "", "", ["--signal=NOSUCHSIG", "wxgt_np_zz"]),
    ("pg14-two-patterns", "strict", "", "", "", ["wxgt_np_zz", "wxgt_np_yy"]),
    ("pg15-long-name-hint", "strict", "", "", "", ["winuxcmd_gate_no_such_process_zz"]),
    ("pg16-unrecognized-option", "strict", "", "", "", ["--bogus"]),
    ("pg17-help", "win", "", "", "", ["--help"]),
    ("pg18-version", "win", "", "", "", ["--version"]),
]

pkill_rows = [
    ("pk01-no-args", "strict", "", "", "", []),
    ("pk02-nomatch", "strict", "", "", "", ["wxgt_np_zz"]),
    ("pk03-nomatch-count", "strict", "", "", "", ["-c", "wxgt_np_zz"]),
    ("pk04-nomatch-exact", "strict", "", "", "", ["-x", "wxgt_np_zz"]),
    ("pk05-nomatch-signal-zero", "strict", "", "", "", ["-0", "wxgt_np_zz"]),
    ("pk06-newest-oldest", "strict", "", "", "", ["-n", "-o", "wxgt_np_zz"]),
    ("pk07-bad-regex", "strict", "", "", "", ["["]),
    ("pk08-pidfile-missing", "strict", "", "", "", ["-F", "__NOPE__"]),
    ("pk09-logpidfile-without-F", "strict", "", "", "", ["-L", "wxgt_np_zz"]),
    ("pk10-bad-signal", "strict", "", "", "", ["--signal=NOSUCHSIG", "wxgt_np_zz"]),
    ("pk11-bad-user", "strict", "", "", "", ["-u", "wxgt_no_such_user_zz", "wxgt_np_zz"]),
    ("pk12-two-patterns", "strict", "", "", "", ["wxgt_np_zz", "wxgt_np_yy"]),
    ("pk13-unrecognized-option", "strict", "", "", "", ["--bogus"]),
    ("pk14-help", "win", "", "", "", ["--help"]),
    ("pk15-version", "win", "", "", "", ["--version"]),
]

killall_rows = [
    ("ka01-no-name", "strict", "", "", "", []),
    ("ka02-nomatch", "strict", "", "", "", ["wxgt_np_zz"]),
    ("ka03-nomatch-quiet", "strict", "", "", "", ["-q", "wxgt_np_zz"]),
    ("ka04-nomatch-signal-zero", "strict", "", "", "", ["-s", "0", "wxgt_np_zz"]),
    ("ka05-bad-signal", "strict", "", "", "", ["-s", "NOSUCHSIG", "wxgt_np_zz"]),
    ("ka06-bad-age", "strict", "", "", "", ["-o", "abc", "wxgt_np_zz"]),
    ("ka07-nomatch-verbose", "strict", "", "", "", ["-v", "wxgt_np_zz"]),
    ("ka08-nomatch-wait", "strict", "", "", "", ["-w", "wxgt_np_zz"]),
    ("ka09-unrecognized-option", "strict", "", "", "", ["--bogus"]),
    ("ka10-list-signals", "exit", "", "", "", ["-l"]),
    ("ka11-help", "win", "", "", "", ["--help"]),
    ("ka12-version", "win", "", "", "", ["--version"]),
]

namei_rows = [
    ("nm01-no-operand", "exit", "", "", "", []),
    ("nm02-relative-file", "exit", "mkdir -p sub; printf x > sub/file.txt", "", "", ["sub/file.txt"]),
    ("nm03-relative-dir", "exit", "mkdir -p sub", "", "", ["sub"]),
    ("nm04-missing-leaf", "exit", "mkdir -p sub", "", "", ["sub/__NOPE__"]),
    ("nm05-missing-root", "exit", "", "", "", ["__NOPE__/x"]),
    ("nm06-vertical", "exit", "mkdir -p sub; printf x > sub/file.txt", "", "", ["-v", "sub/file.txt"]),
    ("nm07-unrecognized-option", "exit", "", "", "", ["--bogus"]),
    ("nm08-dot-component", "exit", "mkdir -p d", "", "", ["d/./x"]),
    ("nm09-long-format", "exit", "mkdir -p sub; printf x > sub/file.txt", "", "", ["-l", "sub/file.txt"]),
    ("nm10-modes", "exit", "mkdir -p sub; printf x > sub/file.txt", "", "", ["-m", "sub/file.txt"]),
    ("nm11-owners", "exit", "mkdir -p sub; printf x > sub/file.txt", "", "", ["-o", "sub/file.txt"]),
    ("nm12-context", "exit", "mkdir -p sub; printf x > sub/file.txt", "", "", ["-Z", "sub/file.txt"]),
    ("nm13-help", "win", "", "", "", ["--help"]),
]

which_rows = [
    ("wh01-no-operand", "exit", "", "", "", []),
    ("wh02-nomatch", "exit", "", "", "", ["wxgt_np_zz"]),
    ("wh03-nomatch-silent", "exit", "", "", "", ["-s", "wxgt_np_zz"]),
    ("wh04-nomatch-all", "exit", "", "", "", ["-a", "wxgt_np_zz"]),
    ("wh05-hit-and-miss", "exit", "", "", "", ["ls", "wxgt_np_zz"]),
    ("wh06-unrecognized-option", "win", "", "", "", ["--bogus"]),
    ("wh07-help", "win", "", "", "", ["--help"]),
    ("wh08-version", "win", "", "", "", ["--version"]),
]

whereis_rows = [
    ("we01-no-operand", "exit", "", "", "", []),
    ("we02-nomatch", "exit", "", "", "", ["wxgt_np_zz"]),
    ("we03-binary", "exit", "", "", "", ["-b", "ls"]),
    ("we04-manual", "exit", "", "", "", ["-m", "ls"]),
    ("we05-source", "exit", "", "", "", ["-s", "ls"]),
    ("we06-unusual", "exit", "", "", "", ["-u", "ls"]),
    ("we07-all-categories", "exit", "", "", "", ["ls"]),
    ("we08-list-paths", "exit", "", "", "", ["-l"]),
    ("we09-B-without-f", "exit", "", "", "", ["-B", "/usr/bin", "ls"]),
    ("we10-f-multiple", "exit", "", "", "", ["-f", "ls", "cat"]),
    ("we11-unrecognized-option", "exit", "", "", "", ["--bogus"]),
    ("we12-help", "win", "", "", "", ["--help"]),
]

TABLE_NOTES.update({
    "pgrep": [
        "# pgrep gate cases (sonus wave3) \u2014 TAB-separated",
        "# Oracle: procps-ng 4.0.4 (Ubuntu 24.04, LC_ALL=C.UTF-8). Every strict",
        "# row is a no-match or an argument-error row, whose stdout is empty, so",
        "# no assertion carries this host's process table. --help/--version are",
        "# win: the ports answer with their own branded text.",
        "# Held out: -f (the gate's own shell command line contains the pattern,",
        "# so GNU matched the harness, not the test: rc 0 with two pids), a bare",
        "# empty PATTERN (it matches every process), and every positive-match",
        "# row: setup runs under the gate's bash, so the helper lands in that",
        "# shell's process table, which CreateToolhelp32Snapshot does not see",
        "# (procps_select.rs); the Windows ports cannot be given that process.",
    ],
    "pkill": [
        "# pkill gate cases (sonus wave3) \u2014 TAB-separated",
        "# Oracle: procps-ng 4.0.4. No row signals a matching process: every",
        "# pattern is one that cannot exist, so pkill sends nothing, and the",
        "# -0 row is signal 0 on top of that. Positive kills are held out for",
        "# the pgrep reason (the harness cannot give both sides a process with",
        "# the same visible name); a win row would only compare two 'found",
        "# nothing' statuses and assert no signal path.",
        "# pk13 keeps strict even though the C++ side exits 1 here (Rust and",
        "# GNU both exit 2): C++ parity is recorded, not gated.",
    ],
    "killall": [
        "# killall gate cases (sonus wave3) \u2014 TAB-separated",
        "# Oracle: PSmisc 23.7. Every name row is a no-match or validation row,",
        "# so killall terminates nothing; -s 0 is the extra guard on the one",
        "# row that names a signal. -l is exit (the list is platform-shaped).",
        "# --help/--version are win: GNU writes the version to stderr, both",
        "# ports to stdout, and GNU --help exits 1 while the ports exit 0.",
        "# Held out: -V, PSmisc's short version option, which the Rust port",
        "# rejects with rc 1 where GNU and C++ answer rc 0 (a real gap, so a",
        "# win row would be red for a product reason, not a table problem).",
    ],
    "namei": [
        "# namei gate cases (sonus wave3) \u2014 TAB-separated",
        "# Oracle: util-linux 2.39.3. Path rows are exit, not strict: the",
        "# Windows sides print the resolved absolute drive path while GNU",
        "# prints the components as given, so the bytes are platform-form-",
        "# bound. exit still gates rc, which is where resolved (0),",
        "# unresolved component (1) and missing operand (1) live.",
        "# --help is win (product-branded text on both ports).",
    ],
    "which": [
        "# which gate cases (sonus wave3) \u2014 TAB-separated",
        "# Oracle: Debian which 2.21 (/usr/bin/which is its shell script, not",
        "# coreutils). A hit prints the resolved path, inherently platform-",
        "# specific, so resolution rows are exit (rc only). --help/--version/",
        "# --bogus are win: Debian which has no long options and rejects them",
        "# with rc 2, the ports handle them themselves, so only Rust-vs-C++",
        "# status is meaningful. A `which ls` hit row is held out: this",
        "# WSL-hosted gate hands the ports /mnt-spelled PATH entries they do",
        "# not resolve, while a Git Bash host would, i.e. host-dependent.",
    ],
    "whereis": [
        "# whereis gate cases (sonus wave3) \u2014 TAB-separated",
        "# Oracle: util-linux 2.39.3. The printed search paths are this",
        "# machine's (C:/Windows vs /usr/bin), so every lookup row is exit:",
        "# rc 0 when the search ran (hit or miss), 1 for a usage error. -l",
        "# prints the port's own path list and is exit for the same reason.",
        "# --help is win (product-branded text on both ports).",
    ],
})

TABLE_NOTES.update({
    "hexdump": [
        "# /usr/bin/hexdump, util-linux 2.39.3 (Ubuntu 24.04). The harness feeds stdin",
        "# from a regular file, so -s on stdin seeks there exactly as the library's",
        "# seekable-stdin model does.",
        "# All 38 rows of the recovered table (a0524a8d) are carried. hd09, hd34 and",
        "# hd17 keep the recovered intent but not its literal spelling: on this",
        "# oracle a -e argument is one whole format program (a bare -e \"%07_ax \" or",
        "# -e \"\\n\" is \"bad format\"), and a directory operand exits 0 after printing",
        "# \"Is a directory\". Left out on purpose: --color=auto needs a colour TTY.",
        "# hd39-hd57 are the #2198 review rows: the %_A end-of-data unit, byte-safe",
        "# in-place escape decoding, strtol/C-int counts and the bad-format",
        "# diagnostics (rc-only rows: stderr is shadowed, not gated).",
        "# hd58-hd59: a program that reads no block still reports its operands",
        "# like util-linux (rc only).",
        "# hd60: a `*` immediately followed by a count is bad format like",
        "# util-linux (rc only).",
        "# hd61-hd63: behind a `*` the slash must carry the byte count 1..8",
        "# that main accepted (bad format like util-linux; rc only).",
        "# hd64-hd68: count range judged before the C-int wrap; hd64-hd67 are",
        "# star rows (bad format), hd68 a plain unit the oracle accepts (rc only).",
    ],
    "install": [
        "# install gate cases (#1987 on the #1986 rust2 port), TAB-separated.",
        "# Oracle: /usr/bin/install, GNU coreutils 9.4 (WSL), by explicit operand",
        "# path (never a PATH lookup). All 51 rows of the recovered table",
        "# (afcf3444) are carried. in19 and in21 keep the recovered intent but not",
        "# its literal mode spelling, because the Windows mode model has a single",
        "# write bit: 444 and 400, and 644 and 755, collapse to the same value",
        "# here. Both variants make GNU copy (removed + arrow, rc 0), so in19 asks",
        "# for -m 644 and in21 chmods the destination 444; a compare that skipped",
        "# would still fail. in25, in53, in54 and in56 are exit-mode: --debug's",
        "# copy-mechanism line carries GNU's runtime probe of the copy it just",
        "# made (`copy offload: yes` whenever copy_file_range(2) works, which the",
        "# ext4 oracle's sources always do), and this port's Win32 copy path never",
        "# offloads and reports `unsupported` (#1987 item 6); in55 is strict",
        "# because a failed copy reports `unknown` on both sides.",
        "# The VERSION_CONTROL rows also export",
        "# WSLENV=VERSION_CONTROL:LC_ALL:LC_CTYPE:LANG: when the gate itself runs",
        "# under a WSL bash, WSL interop drops Linux-only variables bound for a",
        "# Win32 child unless WSLENV names them, so without this the port never",
        "# saw the per-row value and both sides could agree for the wrong reason.",
        "# Under Git Bash the extra variable is inert.",
    ],
    "patch": [
        "# GNU patch 2.7.6 (/usr/bin/patch on WSL), LC_ALL=C. --help is not",
        "# listed: GNU prints argv[0] in its usage line. All 33 rows of the",
        "# recovered table (f1d23104) are carried; the 20 held back in #2077",
        "# are the ones this table closes. The -e rows do not depend on an",
        "# editor binary: GNU spawns `ed` for them, Windows has none, so the",
        "# port interprets the ed script itself (a/c/d/i/s/w/q with numeric,",
        "# `.` and `$` addresses). --merge is the port's per-hunk merge and",
        "# --merge=diff3 adds the preimage between `|||||||` markers.",
    ],
    "split": [
        "# 6 of the 26 rows the recovered table carried still disagree with GNU",
        "# 9.4 on this tree and are held back: the help/version text, and four",
        "# --filter rows whose wording and exit status differ (Item 208). The",
        "# byte-size rows now pass: parse_size learned coreutils' suffix grammar.",
    ],
    "dircolors": [
        "# dircolors gate cases (rust2 coverage backfill, #2020) - TAB-separated",
        "# The built-in database and the command banners target coreutils 9.4.",
        "# dc28 checks status only because TERM varies across the WSL boundary.",
        "# No row pins TERM through the env column: the TERM filter is driven by",
        "# database patterns instead ('TERM *' matches any TERM including the",
        "# 'none' fallback, 'TERM __never__' matches none), so the rows behave the",
        "# same whether the gate is hosted by Git Bash or by the distro's bash - a",
        "# WSL-hosted run does not forward env-column assignments to the Windows",
        "# binaries, which is what made the first version of dc11/dc12/dc24 red",
        "# there. dc24/dc25 are the only env readers (SHELL, for the shell guess)",
        "# and their setup appends SHELL to WSLENV, the same mechanism run-gate.sh",
        "# uses for LC_ALL; it is a no-op under Git Bash.",
    ],
    "mpicalc": [
        "# mpicalc gate cases (rust2 coverage backfill, #2020) - TAB-separated",
        "# Every row is win: Ubuntu ships no mpicalc (it is the libgcrypt demo",
        "# program), and the gate has no golden-output mode, so the only honest",
        "# oracle is the C++ side. The rows gate reachability, argument errors and",
        "# status parity; the ledger's r=c column records whether the arithmetic",
        "# sessions also printed identical bytes. mpicalc.rs unit tests assert the",
        "# values themselves (mpicalc_rpn_ops), which is where output is gated.",
    ],
    "regtool": [
        "# regtool gate cases (rust2 coverage backfill, #2020) - TAB-separated",
        "# Windows registry: no GNU oracle, so every row is win (Rust status vs",
        "# the C++ body) except rg03, a note row recording that -h is help in the",
        "# Rust body (rc 0) and an unknown short option to the C++ dispatcher",
        "# (rc 1). All writes live under HKCU/Software/WinuxCmdGate2020; every",
        "# row's setup deletes that key first, rg17 removes it through the tool,",
        "# and rg18 (LAST) has a delete-only setup, so a completed run leaves no",
        "# key behind whichever side runs last - including the GNU leg, which",
        "# also executes the setup and on a WSL-hosted run can seed the key after",
        "# the Windows sides are done. HKCU/Software is the only fixed key read,",
        "# and both sides read the same machine, so a profile without it agrees.",
    ],
    "getfacl": [
        "# Windows ACL utility with no GNU counterpart in the WSL oracle (Ubuntu",
        "# ships getfacl only in the optional `acl` package), so every row is",
        "# win-mode: rust2 status vs the preserved C++ body, output bytes recorded.",
        "# -p's leading-separator strip is pinned by the Rust unit test",
        "# (display_path_strips_leading_slashes); a leading-separator operand",
        "# cannot name a file in the per-case scratch dir without expanding $PWD",
        "# inside the argv, which the TSV format does not do.",
    ],
})



# shred rows: every write path leaves stdout empty, so a strict row compares an
# empty stdout plus the exit status. -v is deliberately absent: its lines
# carry pass counters and the overwrite content is random by design.
shred_rows = [
# withheld: sh01-help/sh02-version differ from GNU's help and version text,
# and sh11-dash-operand needs rc 0 for "-" (GNU shreds standard output) where
# the port returns 1. Both are product gaps, tracked in Item 208's sibling note.
    ("sh03-basic", "strict", "printf ABCDEFGH > f", "", "", ["f"]),
    ("sh04-zero", "strict", "printf ABCDEFGH > f", "", "", ["-z", "-n", "1", "f"]),
    ("sh05-size", "strict", "printf ABCDEFGHIJKL > f", "", "", ["-s", "8", "-n", "1", "f"]),
    ("sh06-remove", "strict", "printf ABC > f", "", "", ["-u", "f"]),
    ("sh07-multi-pass", "strict", "printf ABC > f", "", "", ["-n", "2", "f"]),
    ("sh08-force-missing", "strict", "", "", "", ["-f", "__NOPE__"]),
    ("sh09-missing-file", "exit", "", "", "", ["__NOPE__"]),
    ("sh10-bad-passes", "exit", "printf A > f", "", "", ["-n", "abc", "f"]),
]

# No row pins TERM through the env column. A gate run can be hosted by the
# distro's bash, and a Windows binary launched from there does not inherit the
# row's `K=V` prefix unless the name is listed in WSLENV - which silently turned
# the TERM/SHELL rows red under that host while the GNU side (a Linux child of
# the same shell) did see them. The TERM filter is therefore driven by the
# database text instead, which is fully deterministic: `TERM *` matches any TERM
# (including the "none" fallback), and `TERM __never__` matches nothing. Only the
# two SHELL-guess rows read an env var; their setup appends SHELL to WSLENV, the
# same mechanism run-gate.sh already uses for LC_ALL (and a no-op under Git Bash,
# where the prefix reaches the child natively).
DC_DB = "printf 'DIR 01;33\\n.rs 00;32\\n# a comment\\n' > db"
DC_DB_SLACK = (
    "printf 'TERM *\\nNORMAL 00\\nFILE 00\\nLINK 01;36\\nSETUID 37;41\\n"
    "STICKY_OTHER_WRITABLE 30;42\\nLEFT 0\\nRIGHT 0\\nEND 0\\n"
    "OPTIONS -F\\nCOLOR never\\nEIGHTBIT 1\\n' > db"
)
DC_DB_BOGUS_AFTER_TERM = "printf 'TERM *\\nBOGUS 01\\nDIR 01;33\\n' > db"
DC_DB_BOGUS_BEFORE_TERM = "printf 'BOGUS 01\\nDIR 01;33\\n' > db"
DC_DB_TERM_NEVER = "printf 'TERM __never__\\nDIR 01;33\\n' > db"
DC_DB_COLON = "printf 'DIR 01;3:4\\n' > db"
DC_SHELL_INTEROP = "export WSLENV=\"${WSLENV:+$WSLENV:}SHELL\""
dircolors_rows = [
    # The parser rows: -b/-c/--print-ls-colors over a file the row created.
    ("dc01-sh-file", "strict", DC_DB, "", "", ["-b", "db"]),
    ("dc02-sh-long-file", "strict", DC_DB, "", "", ["--sh", "db"]),
    ("dc03-bourne-shell-long-file", "strict", DC_DB, "", "", ["--bourne-shell", "db"]),
    ("dc04-csh-file", "strict", DC_DB, "", "", ["-c", "db"]),
    ("dc05-csh-long-file", "strict", DC_DB, "", "", ["--csh", "db"]),
    ("dc06-c-shell-long-file", "strict", DC_DB, "", "", ["--c-shell", "db"]),
    # GNU keeps the last syntax option seen; both directions are gated.
    ("dc07-syntax-last-wins-csh", "strict", DC_DB, "", "", ["-b", "-c", "db"]),
    ("dc08-syntax-last-wins-sh", "strict", DC_DB, "", "", ["-c", "-b", "db"]),
    ("dc09-print-ls-colors", "strict", DC_DB, "", "", ["--print-ls-colors", "db"]),
    # Blank lines, a leading-space comment, an indented entry, and a suffix
    # entry next to a Slack keyword: one row for the whole line grammar.
    ("dc10-line-grammar", "strict",
     "printf '# head\\n\\n  # indented comment\\n   RESET 0\\n*~ 00;90\\n.gz 01;31\\n' > db",
     "", "", ["-b", "db"]),
    ("dc11-slack-keywords", "strict", DC_DB_SLACK, "", "", ["-b", "db"]),
    # A TERM match (`*`) followed by an unknown keyword is a reported (rc 1)
    # parse failure in GNU, and no LS_COLORS is emitted.
    ("dc12-unrecognized-keyword", "strict", DC_DB_BOGUS_AFTER_TERM, "", "", ["-b", "db"]),
    # Same unknown keyword with no TERM line at all: the state machine is still
    # in its global state, so GNU emits the entries and exits 0. This is the
    # half of the rule that a "make it always an error" change would break, and
    # it is what dc12 looked like when its env assignment never reached the
    # Windows side (probed 9.4 and the port agree byte-for-byte).
    ("dc13-unrecognized-before-term-filter", "strict", DC_DB_BOGUS_BEFORE_TERM, "", "",
     ["-b", "db"]),
    # TERM that matches nothing: every entry is filtered out, LS_COLORS=''.
    ("dc14-term-no-match", "strict", DC_DB_TERM_NEVER, "", "", ["-b", "db"]),
    ("dc15-missing-second-token", "strict", "printf 'DIR\\n' > db", "", "", ["-b", "db"]),
    # Operand failures: stdout stays empty, the status is the whole verdict.
    ("dc16-file-missing", "strict", "", "", "", ["-b", "__NOPE__"]),
    ("dc17-directory-operand", "strict", "mkdir adir", "", "", ["-b", "adir"]),
    # `-` reads stdin, in both the short and the long spelling.
    ("dc18-stdin-dash", "strict", "", "", "@ESC@DIR 01;33\\n.gz 01;31\\n", ["-b", "-"]),
    ("dc19-stdin-long-option", "strict", "", "", "@ESC@.rs 00;32\\n", ["--sh", "-"]),
    # Usage failures: mutually exclusive output modes and the operand limit
    # (file operands exist only for the shell-syntax forms).
    ("dc20-print-db-and-shell", "strict", "", "", "", ["-p", "-b"]),
    ("dc21-print-db-and-colors", "strict", "", "", "", ["-p", "--print-ls-colors"]),
    ("dc22-extra-operand", "strict", DC_DB, "", "", ["-b", "db", "extra"]),
    ("dc23-print-db-with-operand", "strict", "", "", "", ["-p", "db"]),
    # Shell guess: no syntax option, so SHELL decides (csh vs sh). See the note
    # above for why these two carry the WSLENV line in their setup; the database
    # they parse is the same DC_DB, so a missing fixture cannot make them pass
    # on an empty stdout.
    ("dc24-shell-guess-csh", "strict", DC_DB + "; " + DC_SHELL_INTEROP,
     "SHELL=/bin/csh", "", ["db"]),
    ("dc25-shell-guess-sh", "strict", DC_DB + "; " + DC_SHELL_INTEROP,
     "SHELL=/bin/sh", "", ["db"]),
    # A colour string containing ':' exercises the shell-quoting face, which
    # has to escape it inside LS_COLORS and not escape it for --print-ls-colors.
    ("dc26-quote-colon", "strict", DC_DB_COLON, "", "", ["-b", "db"]),
    ("dc27-quote-colon-ls-colors", "strict", DC_DB_COLON, "", "", ["--print-ls-colors", "db"]),
    # Default shell output depends on TERM. The database itself is stable.
    ("dc28-default-database", "win", "", "", "", ["-b"]),
    ("dc29-print-database", "strict", "", "", "", ["-p"]),
    ("dc30-help", "strict", "", "", "", ["--help"]),
    ("dc31-version", "strict", "", "", "", ["--version"]),
]

# mpicalc rows: there is NO GNU counterpart (it is the libgcrypt demo program,
# not shipped by Ubuntu), and the gate has no golden-output mode, so every row
# is `win`: it scores that the command is reachable through the dispatcher and
# that Rust and the C++ bridge agree on the status. The arithmetic itself is
# asserted by the unit tests in mpicalc.rs; the ledger's r=c column records
# whether the two sides also printed identical bytes (evidence, not a gate).
mpicalc_rows = [
    ("mp01-help", "win", "", "", "", ["--help"]),
    ("mp02-version", "win", "", "", "", ["--version"]),
    ("mp03-print-config", "win", "", "", "", ["--print-config"]),
    ("mp04-usage-positional", "win", "", "", "", ["extra"]),
    ("mp05-unknown-option", "win", "", "", "", ["--bogus"]),
    ("mp06-disable-hwf", "win", "", "", "", ["--disable-hwf", "aes"]),
    # RPN sessions: hex literals, the four operators, p/f, comments, ?>help.
    ("mp07-add-print", "win", "", "", "@ESC@0A 05 + p\\n", []),
    ("mp08-hex-literals", "win", "", "", "@ESC@FF 01 * p 00 p\\n", []),
    ("mp09-sub-negative", "win", "", "", "@ESC@05 0A - p\\n", []),
    ("mp10-divmod", "win", "", "", "@ESC@0A 03 / p 0A 03 % p\\n", []),
    ("mp11-modpow", "win", "", "", "@ESC@02 03 05 ^ p\\n", []),
    ("mp12-mulmod", "win", "", "", "@ESC@03 04 05 m p\\n", []),
    ("mp13-shift-nbits", "win", "", "", "@ESC@01 < < b p\\n", []),
    ("mp14-gcd", "win", "", "", "@ESC@0C 12 G p\\n", []),
    ("mp15-prime-check", "win", "", "", "@ESC@11 P p 0F P p\\n", []),
    ("mp16-stack-print", "win", "", "", "@ESC@01 02 03 f\\n", []),
    ("mp17-comment-line", "win", "", "", "@ESC@01 02 + # adds\\np\\n", []),
    ("mp18-stack-underflow", "win", "", "", "@ESC@+ p\\n", []),
    ("mp19-invalid-operator", "win", "", "", "@ESC@01 @ p\\n", []),
    ("mp20-invalid-number", "win", "", "", "@ESC@0x1\\n", []),
    ("mp21-help-token", "win", "", "", "@ESC@?\\n", []),
    ("mp22-empty-stdin", "win", "", "", "", []),
]

# regtool rows: Windows registry, no GNU oracle, so every row is `win` (the C++
# body is the oracle for the status) except rg03, a `note` row that records a
# real Rust-vs-C++ divergence (-h). Fixtures live under one scratch key,
# HKCU/Software/WinuxCmdGate2020 and nowhere else. The seed uses reg.exe, not
# `regtool`, because a PATH `regtool` on this host is MSYS's unrelated utility
# with a different key syntax; the write path is gated by rg12 itself.
#
# Cleanup is structural, not platform-guessed: every row's setup deletes the key
# first, and the LAST row (rg18-remove-missing-key) has a delete-only setup, so
# whichever side runs last leaves no key behind. That matters because the GNU leg
# of a row also executes the setup - on a host where the Windows sides are hosted
# by the distro's bash, that leg resolves reg.exe under /mnt/c and seeds the key
# after the Windows sides have finished. An earlier `uname`-style guard tried to
# skip the GNU leg and instead skipped the Windows sides on the same host
# (uname is Linux there too), which is exactly what turned rg18 red: the key was
# absent, and both binaries were right to report rc 1.
RG_KEY = "HKCU/Software/WinuxCmdGate2020"
RG_CLEAN = (
    "reg.exe delete \"HKCU\\\\Software\\\\WinuxCmdGate2020\" /f >/dev/null 2>&1"
)
RG_SEED = RG_CLEAN + (
    "; reg.exe add \"HKCU\\\\Software\\\\WinuxCmdGate2020\\\\Values\""
    " /v GateValue /t REG_SZ /d gate /f >/dev/null 2>&1"
)
RG_SEED_DEFAULT = RG_SEED + (
    "; reg.exe add \"HKCU\\\\Software\\\\WinuxCmdGate2020\""
    " /ve /t REG_SZ /d default /f >/dev/null 2>&1"
)
regtool_rows = [
    ("rg01-no-args", "win", RG_CLEAN, "", "", []),
    ("rg02-help-long", "win", "", "", "", ["--help"]),
    ("rg03-help-short", "note", "", "", "", ["-h"]),
    ("rg04-version", "win", "", "", "", ["--version"]),
    ("rg05-unknown-action", "win", RG_CLEAN, "", "", ["frobnicate", RG_KEY]),
    ("rg06-unknown-root", "win", RG_CLEAN, "", "", ["list", "NOPE/Software"]),
    ("rg07-root-only", "win", RG_CLEAN, "", "", ["list", "HKCU"]),
    ("rg08-list-usage", "win", RG_CLEAN, "", "", ["list"]),
    ("rg09-get-usage", "win", RG_CLEAN, "", "", ["get", RG_KEY, "a", "b"]),
    ("rg10-list-existing-root", "win", RG_CLEAN, "", "", ["list", "HKCU/Software"]),
    ("rg11-list-missing-key", "win", RG_CLEAN, "", "", ["list", RG_KEY]),
    ("rg12-set-creates-key", "win", RG_CLEAN, "", "", ["set", RG_KEY + "/Values", "GateValue", "gate"]),
    ("rg13-get-seeded-value", "win", RG_SEED, "", "", ["get", RG_KEY + "/Values", "GateValue"]),
    ("rg14-get-missing-value", "win", RG_SEED, "", "", ["get", RG_KEY + "/Values", "NoSuchValue"]),
    ("rg15-get-default-value", "win", RG_SEED_DEFAULT, "", "", ["get", RG_KEY]),
    ("rg16-list-seeded-key", "win", RG_SEED, "", "", ["list", RG_KEY + "/Values"]),
    # Creates the fixture in setup and removes the whole tree through the tool:
    # this is the row that says `remove KEY` works on a key that exists.
    ("rg17-remove-key", "win", RG_SEED, "", "", ["remove", RG_KEY]),
    # Last on purpose, and the only row whose setup does NOT seed: its action
    # expects the key to be absent, and its setup is the table's final sweep, so
    # a completed run - on either harness - leaves nothing behind.
    ("rg18-remove-missing-key", "win", RG_CLEAN, "", "", ["remove", RG_KEY + "/Absent"]),
]

# ---------------------------------------------------------------------------
# #2023 procps wave3: ps / vmstat / lsof.
# Oracle: procps-ng 4.0.4 and lsof 4.95.0 in WSL (LC_ALL=C.UTF-8). The row
# design and its raw evidence are Item 223's (sonus-b-2020,
# report-rows-ps-vmstat-lsof.md); the shape follows the top/shred tables.
# A row that would compare two live process/machine snapshots is not a row:
# the two Windows sides and GNU each sample a different process table, so
# only status is comparable and only where the report measured it. See
# TABLE_NOTES below for the per-command reason.
# ---------------------------------------------------------------------------

ps_rows = [
    ("ps01-version", "strict", "", "", "", ["--version"]),
    ("ps02-version-short", "strict", "", "", "", ["-V"]),
    ("ps03-version-sysv", "strict", "", "", "", ["V"]),
    ("ps04-help-simple", "strict", "", "", "", ["--help", "simple"]),
    ("ps05-help-list", "strict", "", "", "", ["--help", "list"]),
    ("ps06-help-output", "strict", "", "", "", ["--help", "output"]),
    ("ps07-help-threads", "strict", "", "", "", ["--help", "threads"]),
    ("ps08-help", "win", "", "", "", ["--help"]),
    ("ps09-help-misc", "win", "", "", "", ["--help", "misc"]),
    ("ps10-help-all", "win", "", "", "", ["--help", "all"]),
    ("ps11-help-bogus", "win", "", "", "", ["--help", "bogus"]),
    ("ps12-windows", "win", "", "", "", ["-W"]),
    ("ps13-bogus-long", "exit", "", "", "", ["--bogus"]),
    ("ps14-bad-format", "exit", "", "", "", ["-o", "bogus"]),
    ("ps15-bad-sort", "exit", "", "", "", ["--sort", "bogus"]),
    ("ps16-bad-pid", "exit", "", "", "", ["-p", "abc"]),
    ("ps17-bad-tty", "exit", "", "", "", ["-t", "bogus"]),
    ("ps18-version-operand", "exit", "", "", "", ["--version", "extra"]),
]

vmstat_rows = [
    ("vmstat01-help", "strict", "", "", "", ["--help"]),
    ("vmstat02-help-short", "strict", "", "", "", ["-h"]),
    ("vmstat03-version", "strict", "", "", "", ["--version"]),
    ("vmstat04-version-short", "strict", "", "", "", ["-V"]),
    ("vmstat05-version-operand", "strict", "", "", "", ["--version", "extra"]),
    ("vmstat06-bogus", "exit", "", "", "", ["--bogus"]),
    ("vmstat07-bad-unit", "exit", "", "", "", ["-S", "X"]),
    ("vmstat08-unit-missing", "exit", "", "", "", ["-S"]),
    ("vmstat09-bad-delay", "exit", "", "", "", ["abc"]),
    ("vmstat10-bad-count", "exit", "", "", "", ["1", "abc"]),
    ("vmstat11-extra-operand", "exit", "", "", "", ["1", "1", "1"]),
    ("vmstat12-bad-partition", "exit", "", "", "", ["-p", "bogus"]),
    ("vmstat13-wide", "exit", "", "", "", ["-w"]),
    ("vmstat14-timestamp", "exit", "", "", "", ["-t"]),
]

lsof_rows = [
    ("lsof01-help", "win", "", "", "", ["-h"]),
    ("lsof02-version", "win", "", "", "", ["-v"]),
    ("lsof03-unknown-short", "exit", "", "", "", ["-Z"]),
    ("lsof04-unknown-long", "exit", "", "", "", ["--bogus"]),
    ("lsof05-bad-pid", "exit", "", "", "", ["-p", "abc"]),
    ("lsof06-json-both", "exit", "", "", "", ["-J", "-j"]),
    ("lsof07-missing-value", "exit", "", "", "", ["-c"]),
    ("lsof08-bad-tcp-state", "exit", "", "", "", ["-i", "TCP:bogus"]),
]

TABLE_NOTES.update({
    "ps": [
        "# ps gate cases (#2023 procps wave3) — TAB-separated",
        "# Oracle: procps-ng 4.0.4 in WSL (LC_ALL=C.UTF-8). Every row that reads",
        "# the live process table is absent on purpose: GNU lists WSL pids, the",
        "# port lists WINPIDs, so a byte compare would score two snapshots of two",
        "# machines (default, -e, -ef, aux, -o ..., -h, -Z, -p <pid>, tty/user",
        "# selection, sort orders). @SELF_PID@ is an MSYS pid in this harness and",
        "# invisible to the Windows process table, so no row injects a pid token.",
        "# strict: --version/-V/V and the four --help <page> pages are byte-",
        "# identical to procps 4.0.4.",
        "# win: plain --help, --help misc|all|bogus append a 3-line Windows block",
        "# (platform text, not a GNU comparison), and -W/--windows is the",
        "# platform-only Cygwin listing face: GNU rejects it (rc 1), the port",
        "# prints the listing (rc 0). Both are status parity (Rust vs C++) only.",
        "# Run-gate.sh gates win on status alone, so ps12's live process table",
        "# does not make it flaky.",
    ],
    "vmstat": [
        "# vmstat gate cases (#2023 procps wave3) — TAB-separated",
        "# Oracle: procps-ng 4.0.4 in WSL (LC_ALL=C.UTF-8). Only the static",
        "# help/version text is byte-comparable: every metric (default, -s, -f,",
        "# -m, -d, -D, -p <dev>, unit scaling) reads the live machine and is",
        "# absent here. -m is additionally an oracle gap, not a port row: the WSL",
        "# container has no /proc/slabinfo (GNU rc 1, port rc 0).",
        "# vmstat13/vmstat14 are exit rows for -w/-t: the numbers and the",
        "# timestamp's zone name are live (GNU prints CST under LC_ALL=C.UTF-8,",
        "# the port the localized zone name), so only the status is gated - an",
        "# option-acceptance / no-crash regression on those two renderers.",
    ],
    "lsof": [
        "# lsof gate cases (#2023 procps wave3) — TAB-separated",
        "# NO strict row, by measurement: lsof writes help and version text to",
        "# stderr and leaves stdout empty, so a strict row would compare two empty",
        "# streams and stay green however wrong the text is (this harness gates",
        "# stdout+status; stderr is the non-gating shadow channel). The host",
        "# oracle is also lsof 4.95.0 while the port targets 4.99.7, so even the",
        "# bytes differ by release. lsof01/lsof02 are win: Rust-vs-C++ status",
        "# parity (both exit 0).",
        "# Live listings are absent: `lsof` with no operand takes ~70 s and 2.1 MB",
        "# of machine-specific handles, and `lsof -i` does not terminate in 15 s.",
        "# Two measured divergences are excluded rather than hidden in a row:",
        "# `lsof -d bogus` (GNU 4.95.0 exits 0, the port exits 1) and",
        "# `lsof --help`/`--version` (GNU 4.95.0 rejects the long spellings, rc 1;",
        "# the port accepts them, rc 0). They belong in unit tests / issue reports.",
        "# Item 223's lsof09-missing-name (`lsof absent-fixture`) is dropped: the",
        "# port answers the same diagnostic as GNU but only after its full status",
        "# scan, measured 11.4 s against this harness's 10 s Windows-side cap",
        "# (rc 124), so the row would time out rather than compare statuses.",
    ],
})


# getfacl rows (#1488 Windows ACL utility): win-only by construction. GNU
# getfacl is not part of the WSL oracle image, and the C++ body forwards to the
# same rust2 entry point, so a win row compares exit status Rust-vs-C++ and the
# ledger records the stdout bytes. Columns exercise the header (owner/group),
# the DACL entries, every parsed flag, and the failure paths.
GETFACL_FILE = "printf data > f"
GETFACL_TWO = "printf a > f1; printf b > f2"
GETFACL_TREE = "mkdir d; printf x > d/inner"
GETFACL_GRANT = ("printf data > f; "
                 "icacls f /grant '*S-1-1-0:(R)' >/dev/null 2>&1 || true")
getfacl_rows = [
    ("gf01-help", "win", "", "", "", ["--help"]),
    ("gf02-version", "win", "", "", "", ["--version"]),
    # default access ACL: # file/# owner/# group then one line per ACE. A fresh
    # NTFS file carries three inherited ACEs, so the multi-entry loop is covered.
    ("gf03-file", "win", GETFACL_FILE, "", "", ["f"]),
    # -n prints SID-derived numeric ids instead of LookupAccountSid names.
    ("gf04-numeric", "win", GETFACL_FILE, "", "", ["-n", "f"]),
    # directory operand goes through the same GetNamedSecurityInfoW path.
    ("gf05-dir", "win", "mkdir d", "", "", ["d"]),
    # ENOENT: stderr diagnostic, exit 1.
    ("gf06-missing", "win", "", "", "", ["missing"]),
    # a missing operand after a good one still prints the first ACL, exit 1.
    ("gf07-mixed", "win", GETFACL_FILE, "", "", ["f", "missing"]),
    ("gf08-no-operand", "win", "", "", "", []),
    ("gf09-empty-operand", "win", "", "", "", ["@EMPTY@"]),
    ("gf10-dashdash", "win", GETFACL_FILE, "", "", ["--", "f"]),
    # explicit -a is the same access ACL as the default.
    ("gf11-access", "win", GETFACL_FILE, "", "", ["-a", "f"]),
    # -d selects the default ACL; this Windows model has none, so it prints the
    # access view. The row pins that the flag is accepted, not that it differs.
    ("gf12-default", "win", GETFACL_FILE, "", "", ["-d", "f"]),
    # -R is parsed but the current port does not descend: one header, as C++.
    ("gf13-recursive", "win", GETFACL_TREE, "", "", ["-R", "d"]),
    # -p only changes display for operands with a leading separator; the flag
    # must still accept an ordinary relative path.
    ("gf14-absolute-names", "win", GETFACL_FILE, "", "", ["-p", "f"]),
    # -c/-s/-t are parsed and currently leave the output unchanged (product
    # no-ops); the rows pin acceptance and the status.
    ("gf15-omit-header", "win", GETFACL_FILE, "", "", ["-c", "f"]),
    ("gf16-skip-base", "win", GETFACL_FILE, "", "", ["-s", "f"]),
    ("gf17-tabular", "win", GETFACL_FILE, "", "", ["-t", "f"]),
    ("gf18-bogus", "win", "", "", "", ["--bogus"]),
    # clustered shorts exercise argopt's combined-flag path.
    ("gf19-cluster", "win", GETFACL_FILE, "", "", ["-np", "f"]),
    # a non-default ACE (Everyone:R granted with icacls) puts a fourth entry
    # through GetAce/mask decoding; icacls is absent on the GNU side, ignored.
    ("gf20-acl-modified", "win", GETFACL_GRANT, "", "", ["f"]),
    ("gf21-multi", "win", GETFACL_TWO, "", "", ["f1", "f2"]),
]

def collect():
    """All case tables as (cmd, rows) pairs, in emit order."""
    return [
        ("true", true_rows), ("false", false_rows), ("test", test_rows),
        ("bracket", bracket_rows), ("basename", basename_rows),
        ("dirname", dirname_rows), ("printenv", printenv_rows),
        ("pwd", pwd_rows), ("mkdir", mkdir_rows), ("rmdir", rmdir_rows),
        ("rm", rm_rows),
        ("readlink", readlink_rows), ("realpath", realpath_rows),
        ("chmod", chmod_rows), ("chown", chown_rows), ("df", df_rows),
        ("whoami", whoami_rows), ("nproc", nproc_rows), ("unlink", unlink_rows),
        ("sleep", sleep_rows), ("base64", base64_rows), ("base32", base32_rows),
        ("b2sum", b2sum_rows), ("sha224sum", sha224_rows), ("sha384sum", sha384_rows),
        ("tac", tac_rows), ("truncate", truncate_rows), ("uname", uname_rows),
        ("id", id_rows), ("hostname", hostname_rows), ("getconf", getconf_rows),
        ("seq", seq_rows), ("fold", fold_rows), ("paste", paste_rows),
        ("tee", tee_rows), ("fmt", fmt_rows), ("stat", stat_rows),
        ("touch", touch_rows), ("ln", ln_rows), ("sync", sync_rows),
        ("join", join_rows), ("tsort", tsort_rows), ("hostid", hostid_rows),
        ("users", users_rows), ("timeout", timeout_rows),
        ("expand", expand_rows), ("unexpand", unexpand_rows),
        ("numfmt", numfmt_rows),
        # wave4a (#1488)
        ("head", head_rows), ("tail", tail_rows), ("cut", cut_rows),
        ("tr", tr_rows), ("od", od_rows), ("sum", sum_rows),
        ("mktemp", mktemp_rows), ("nice", nice_rows),
        # #1587: nohup rides the shared childproc spawner family
        ("nohup", nohup_rows),
        ("sort", sort_rows),
        # wave4b (#1488)
        ("factor", factor_rows), ("pathchk", pathchk_rows), ("ptx", ptx_rows),
        ("shuf", shuf_rows), ("csplit", csplit_rows),
        ("groups", groups_rows), ("who", who_rows),
        # wave6 (#1488) — factor/groups rows ride the wave4b entries above
        # (one table definition per name; duplicate emit entries would
        # double-count the coverage total)
        ("md5sum", md5sum_rows), ("sha1sum", sha1sum_rows),
        ("sha256sum", sha256sum_rows), ("sha512sum", sha512sum_rows),
        ("echo", echo_rows),
        ("rev", rev_rows),
        ("arch", arch_rows),
        # wave5 (#1488)
        ("tty", tty_rows), ("man", man_rows), ("mkfifo", mkfifo_rows),
        ("mknod", mknod_rows),
        ("chcon", chcon_rows), ("runcon", runcon_rows), ("cksum", cksum_rows),
        ("chgrp", chgrp_rows), ("du", du_rows), ("date", date_rows),
        ("pinky", pinky_rows),
        # procps lane (#1488): uptime, the first non-coreutils tool in the
        # gate. Same shard as the system-id family (uname/hostname/whoami/
        # nproc/arch/hostid/tty) it was written beside.
        ("uptime", uptime_rows),
        # sed lane (#1488)
        ("sed", sed_rows),
        ("find", find_rows),
        # #1488: xargs (findutils 4.9 oracle)
        ("xargs", xargs_rows),
        # WP-J: cp (rust2 library lane)
        ("cp", CP_ROWS),
        # grep wave (#1488)
        ("grep", grep_rows),
        ("egrep", egrep_rows),
        ("fgrep", fgrep_rows),
        # wave WP-J (#1694 port): GNU ls 9.4 oracle
        ("ls", ls_rows),
        # mv lane (rust2 library lane, WP-J)
        ("mv", mv_rows),
        # dd lane (rust2 library lane, #1488)
        ("dd", dd_rows),
        # #1946: expr (rust2 port; shell-builtin sibling of test/[)
        ("expr", expr_rows),
        # #1488 top lane: process-table command, see TABLE_NOTES["top"]
        ("top", top_rows),


        # pr lane (#1488): the layout-heavy text command
        ("pr", pr_rows),
        ("basenc", basenc_rows),
        ("cpio", cpio_rows),
        ("cygpath", cygpath_rows),
        ("diff", diff_rows),
        ("diff3", diff3_rows),
        ("dos2unix", d2u_rows),
        ("env", env_rows),
        ("less", less_rows),
        ("locale", locale_rows),
        ("locate", locate_rows),
        ("more", more_rows),
        ("nl", nl_rows),
        ("pldd", pldd_rows),
        ("printf", printf_rows),
        ("sdiff", sdiff_rows),
        ("strings", strings_rows),
        ("stty", stty_rows),
        ("time", time_rows),
        ("tree", tree_rows),
        ("unix2dos", u2d_rows),
        ("updatedb", updatedb_rows),
        ("wc", wc_rows),
        ("xxd", xxd_rows),
        ("hexdump", hexdump_rows),
        ("install", install_rows),
        ("patch", patch_rows),
        ("split", split_rows),
        ("shred", shred_rows),
        # coverage backfill (#2020): the three commands that had an exemption
        # line and no table. dircolors rides fs-meta, mpicalc/regtool ride
        # system-id - the shards that carry their families.
        ("dircolors", dircolors_rows),
        ("mpicalc", mpicalc_rows),
        ("regtool", regtool_rows),
        # #2023 procps wave3: the three commands this lane ports, each with the
        # table Item 223 designed. ps (18 rows) and vmstat (14) ride the
        # `process` shard; lsof (9) sits with its process-file neighbours.
        ("ps", ps_rows),
        ("vmstat", vmstat_rows),
        ("lsof", lsof_rows),
        ("getfacl", getfacl_rows),
        # sonus wave3: the process-table tools and the path lookup family
        ("pgrep", pgrep_rows),
        ("pkill", pkill_rows),
        ("killall", killall_rows),
        ("namei", namei_rows),
        ("which", which_rows),
        ("whereis", whereis_rows),
    ]


def _load_ledger():
    """Parse target/gate/ledger.tsv rows into dicts (empty list if absent)."""
    rows = []
    if not os.path.isfile(LEDGER):
        return rows
    with open(LEDGER, "r", encoding="utf-8") as fh:
        for line in fh:
            line = line.rstrip("\n")
            if not line:
                continue
            f = line.split("|")
            if len(f) < 6:
                continue
            rcs = f[3].split("=", 1)[-1].split("/")  # r/g/c
            out = f[4]  # out(r=g:yes r=c:no)
            rows.append({
                "cmd": f[0], "id": f[1], "mode": f[2],
                "r_rc": rcs[0] if len(rcs) > 0 else "?",
                "g_rc": rcs[1] if len(rcs) > 1 else "?",
                "c_rc": rcs[2] if len(rcs) > 2 else "?",
                "g_out_eq": "r=g:yes" in out,
                "c_eq": "r=c:yes" in out,
                "note": f[5] if len(f) > 5 else "",
            })
    return rows


def _ledger_verdict(lr):
    """Recompute a ledger row's gate verdict from its recorded comparisons."""
    if lr["mode"] == "strict":
        ok = lr["g_out_eq"] and lr["r_rc"] == lr["g_rc"]
    elif lr["mode"] == "exit":
        ok = lr["r_rc"] == lr["g_rc"]
    elif lr["mode"] == "win":
        ok = lr["r_rc"] == lr["c_rc"]
    elif lr["mode"] in ("posix", "posix-exit"):
        # shell-namespace rows (cases-posix/, ledger-posix.tsv): strict/exit
        # comparisons whose failures are expected-pending until the
        # native_path Rust port lands. Only reached when a posix ledger is
        # fed in; the default ledger.tsv never carries these modes.
        ok = lr["g_out_eq"] and lr["r_rc"] == lr["g_rc"]
        if lr["mode"] == "posix-exit":
            ok = lr["r_rc"] == lr["g_rc"]
        if not ok and "posix-pending" in lr.get("note", ""):
            ok = True  # pending rows never gate (run-gate.sh posix semantics)
    else:  # note / bad-mode
        ok = lr["mode"] == "note"
    return "ok" if ok else "FAIL"


def _is_vacuous(lr):
    """Vacuous-green: strict/exit rows where BOTH compared sides are
    command-not-found (rc 127) — the gate compares two failures and passes
    (empty stdout == empty stdout, so the byte check is vacuously true too).
    The bracket family shipped like this for weeks."""
    if lr["mode"] not in ("strict", "exit"):
        return False
    return lr["r_rc"] == "127" and lr["g_rc"] == "127" and lr["g_out_eq"]


def cmd_coverage(rows):
    modes = {}
    for r in rows:
        modes[r[1]] = modes.get(r[1], 0) + 1
    total = len(rows)
    gated = modes.get("strict", 0) + modes.get("exit", 0)
    return {
        "total": total, "modes": modes, "gated": gated,
        "gnu_ratio": (gated / total) if total else 0.0,
    }


def do_coverage():
    ledger = _load_ledger()
    by_cmd_ledger = {}
    for lr in ledger:
        by_cmd_ledger.setdefault(lr["cmd"], []).append(lr)

    out_path = os.path.join(HERE, "COVERAGE.md")
    lines = [
        "# Gate coverage dashboard — COVERAGE.md",
        "",
        "Generated by `python gate/gen-cases.py --coverage` (no case data is",
        "read from the TSVs — counts come from the `gen-cases.py` definitions,",
        "which are the single source of truth). C++ parity, gate verdicts and",
        "vacuous-green detection come from `target/gate/ledger.tsv` (the last",
        "`bash gate/run-gate.sh` run).",
        "",
        "Columns:",
        "",
        "- **GNU direct** — strict+exit rows, the share of cases whose stdout",
        "  bytes AND exit status are gated against GNU byte-for-byte.",
        "- **C++ parity** — ledger rows byte/rc-equal on the Rust and C++",
        "  sides (`r=c:yes`); divergence is recorded, not gated.",
        "- **vacuous** — strict/exit rows that passed because BOTH sides were",
        "  command-not-found (rc 127, empty stdout). A vacuous row tests",
        "  nothing; every one is a gate-mechanism bug (see the bracket",
        "  family, fixed 2026-11-10 in run-gate.sh).",
        "",
        "> **stderr is NOT gated.** Every percentage in this table covers",
        "> stdout bytes + exit status only. Diagnostics on stderr are never",
        "> compared, so a GREEN row is not evidence that the message wording",
        "> matches GNU — do not read \"GNU direct 100%\" as \"the wording is",
        "> verified\". `gate/STDERR-SHADOW.md` measures the gap: a shadow",
        "> byte-compare of stderr (`gate/run-gate.sh` writes",
        "> `target/gate/shadow-stderr.tsv`) found 66 of 1059 currently-green",
        "> rows in the three text shards with differing stderr — 57 of them",
        "> pure ASCII-vs-curly quote glyphs and 6 with real content deltas",
        "> (`tac`, `csplit` x3, `fmt`, `ptx`).",
        "",
    ]
    if not ledger:
        lines += [
            "No ledger found (`target/gate/ledger.tsv`) — parity/verdict/vacuous",
            "columns omitted. Run `bash gate/run-gate.sh` first.",
            "",
        ]
    lines += [
        "| command | cases | strict | exit | win | note | GNU direct | C++ parity | gate | vacuous |",
        "|---|---|---|---|---|---|---|---|---|---|",
    ]
    stats = []
    for cmd, rows in collect():
        cov = cmd_coverage(rows)
        lrows = by_cmd_ledger.get(cmd, [])
        cpy = sum(1 for lr in lrows if lr["c_eq"])
        fails = sum(1 for lr in lrows if _ledger_verdict(lr) == "FAIL")
        vac = sum(1 for lr in lrows if _is_vacuous(lr))
        gate = ("GREEN" if fails == 0 else "%d FAIL" % fails) if lrows else "-"
        parity = ("%d/%d" % (cpy, len(lrows))) if lrows else "-"
        vac_s = str(vac) if lrows else "-"
        lines.append("| %s | %d | %d | %d | %d | %d | %d%% | %s | %s | %s |" % (
            cmd, cov["total"], cov["modes"].get("strict", 0),
            cov["modes"].get("exit", 0), cov["modes"].get("win", 0),
            cov["modes"].get("note", 0), round(100 * cov["gnu_ratio"]),
            parity, gate, vac_s))
        stats.append((cmd, cov, bool(lrows)))

    tot = sum(c["total"] for _, c, _ in stats)
    tg = sum(c["gated"] for _, c, _ in stats)
    tnote = sum(c["modes"].get("note", 0) for _, c, _ in stats)
    lall = ledger
    tcpy = sum(1 for lr in lall if lr["c_eq"])
    tvac = sum(1 for lr in lall if _is_vacuous(lr))
    tfail = sum(1 for lr in lall if _ledger_verdict(lr) == "FAIL")
    lines.append("| **total** | **%d** | | | | %d | **%d%%** | %s | %s | %s |" % (
        tot, tnote, round(100 * tg / tot) if tot else 0,
        ("%d/%d" % (tcpy, len(lall))) if lall else "-",
        ("GREEN" if tfail == 0 else "%d FAIL" % tfail) if lall else "-",
        str(tvac) if lall else "-"))

    worst = sorted((s for s in stats), key=lambda s: s[1]["gnu_ratio"])[:5]
    lines += ["", "## Worst 5 by GNU-direct ratio", ""]
    for cmd, cov, _ in worst:
        lines.append("- **%s** — %d%% GNU-direct (%d/%d; win-heavy value-model"
                     " command)" % (cmd, round(100 * cov["gnu_ratio"]),
                                    cov["gated"], cov["total"]))
    lines += [
        "",
        "GNU-direct is expected low for Windows value-model commands",
        "(whoami/uname/id/hostname/getconf/pwd/df): their success output is",
        "platform-inherent and gated Rust-vs-C++ instead. The dangerous",
        "direction is GNU-direct falling on byte-platform-independent",
        "commands (digests, encoders) — that is where a dropped `strict`",
        "hides.",
        "",
    ]
    with open(out_path, "w", encoding="utf-8", newline="\n") as fh:
        fh.write("\n".join(lines) + "\n")
    print("wrote %s (%d commands, %d cases)" % (out_path, len(stats), tot))
    return 0


# ---------------------------------------------------------------------------
# --dup-check: duplicate case detection across and within commands
# ---------------------------------------------------------------------------


def do_dup_check():
    """Warn on cases with identical (args, stdin, env, setup).

    - intra-command exact duplicates are redundant rows (WARN, exit 1);
    - cross-command shared keys are expected when two commands mirror a
      matrix by design (true/false, the digest family, basename/dirname);
      those are reported as families (>=50% key overlap);
    - other cross-command pairs with >=5 shared keys are listed for
      copy-paste review; 1-4 shared keys is inherent template overlap
      (every command has plain/extra/--bogus/--help rows) and only counted.
    """
    fam_warn = []
    intra = []
    key_cmds = {}
    for cmd, rows in collect():
        seen = {}
        for r in rows:
            key = (tuple(r[5]), r[4], r[3], r[2])
            seen.setdefault(key, []).append(r[0])
            key_cmds.setdefault(key, []).append(cmd)
        for key, ids in sorted(seen.items()):
            if len(ids) > 1:
                intra.append((cmd, ids, key))
    # cross-command overlap matrix
    import collections
    cmd_keys = collections.defaultdict(set)
    for key, cmds in key_cmds.items():
        for c in cmds:
            cmd_keys[c].add(key)
    fams = []
    review = []
    trivial = 0
    cmds = sorted(cmd_keys)
    for i, a in enumerate(cmds):
        for b in cmds[i + 1:]:
            inter = cmd_keys[a] & cmd_keys[b]
            if not inter:
                continue
            smaller = min(len(cmd_keys[a]), len(cmd_keys[b]))
            if smaller and len(inter) / smaller >= 0.5:
                fams.append((a, b, len(inter), smaller))
            elif len(inter) >= 5:
                review.append((a, b, len(inter)))
            else:
                # 1-4 shared keys between unrelated commands is inherent to
                # the template-based suite (plain/extra/--bogus/--help rows);
                # counted, not listed.
                trivial += 1
    print("intra-command duplicate cases: %d" % len(intra))
    for cmd, ids, key in intra:
        print("  WARN %s: %s share args=%r stdin=%r env=%r setup=%r"
              % (cmd, "+".join(ids), key[0], key[1], key[2], key[3]))
    print("shared matrix families (>=50%% key overlap, by design): %d" % len(fams))
    for a, b, n, s in fams:
        print("  %s <-> %s: %d shared keys (%d%%)" % (a, b, n, round(100 * n / s)))
    print("cross-command pairs with >=5 shared keys (review for copy-paste): %d"
          % len(review))
    for a, b, n in sorted(review, key=lambda x: -x[2]):
        print("  REVIEW %s <-> %s: %d shared keys" % (a, b, n))
    print("template overlap (1-4 shared keys, informational): %d pairs" % trivial)
    print("findings: %d (exit %d)" % (len(intra), 1 if intra else 0))
    return 1 if intra else 0

if __name__ == "__main__":

    if "--coverage" in sys.argv:
        sys.exit(do_coverage())
    if "--dup-check" in sys.argv:
        sys.exit(do_dup_check())

    for name, rows in collect():
        emit(name, rows)
