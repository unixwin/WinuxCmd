# gate/PROBE-METHODOLOGY.md — probe channels for POSIX-spelling probes (#1488)

> **Scope limit: the gate does not compare stderr.** `gate/run-gate.sh`
> decides every row on **stdout bytes + exit status**. Diagnostics on stderr
> are captured but never compared, so a GREEN row is *not* evidence that the
> message wording matches GNU. Measured 2026-12-05 with a shadow compare
> (`gate/STDERR-SHADOW.md`): 66 of 1059 currently-green rows in the three
> text shards differ on stderr, 57 of those only in the ASCII-vs-curly quote
> glyph and 6 with real content deltas. Two harnesses pin different oracle
> locales (`tests/differential/runner.sh` ORACLE_LOCALE=C vs this gate's
> `GATE_GNU_LOCALE` default C.UTF-8), which is why the glyph convention never
> settled; treat any "wording verified" claim as unproven until stderr is
> gated. The shadow comparison writes `target/gate/shadow-stderr.tsv` and
> never changes a verdict (`GATE_SHADOW_STDERR=0` reproduces today's ledger
> byte for byte).

The gate's posix round probes the shell-namespace contract: rubash hands its
own applets POSIX spellings **verbatim** (niubash#346 boundary; the C++
mapper is `src/utils/native_path.cppm:shell_tree_map_w`) and the applets must
resolve them. Probing that contract means getting a POSIX spelling from the
probe harness into the product's argv **unmodified**. On this host that is
harder than it sounds: there are three candidate channels, two of them
silently rewrite the spelling. Every claim below was measured live on
2026-11-12 in the `wc-20inv` worktree; reproduce with the snippets shown.

## Channel matrix

| channel | argv fidelity | use for | never use for |
| --- | --- | --- | --- |
| agent bash (niubash-family) | REWRITTEN, non-attributable | probing niubash itself | product-contract probes |
| PowerShell → native exe | verbatim | product-contract probes (Rust driver, C++ dispatcher) | — |
| WSL GNU bash, script file | native POSIX | GNU oracle side | — |

## Channel 1 — the agent's bash is niubash-family: POSIX args do NOT survive

`bash` on the agent PATH resolves to
`C:/Users/cmx/AppData/Local/Programs/Niubash/winuxcmd/usr/bin/bash.exe`
(`which -a bash`; the Bash tool itself runs under `Niubash/niu.exe`), an
MSYS-family build ("GNU bash, version 5.3.20(1)-release (x86_64-pc-msys)").
Three distinct rewriting layers were measured:

1. **Spawn-layer conversion for native children.** Handing a native exe a
   POSIX spelling through niubash bash rewrites it to niubash-root/Temp
   native forms:

   ```sh
   # probe-conv.sh (script FILE, not -c):
   /d/repo/wc-20inv/rust2/target/debug/winuxcmd-driver.exe realpath /usr/bin/echo
   # -> C:\Users\cmx\AppData\Local\Programs\Niubash\winuxcmd\usr\bin\echo.exe  (rc 0)
   env <driver> realpath /tmp/probe-spelling
   # -> C:\Users\cmx\AppData\Local\Temp\probe-spelling
   ```

   The driver prints the path it was GIVEN (PowerShell control, below,
   resolves the same spellings to errors) — so the conversion happened in the
   niubash spawn path, before argv reached the exe. MSYS-side children
   (e.g. `mkdir.exe` from the same tree) keep argv bytes but their runtime
   **mounts** still remap `/tmp` → `%TEMP%`
   (`bash -c 'mkdir -p /tmp/x'` creates `%TEMP%\x`; `cygpath -w /tmp` →
   `C:\Users\cmx\AppData\Local\Temp`), so the observable landing is decided
   by niubash config, not by the product under test.

2. **The knobs do not work.** Both `MSYS_NO_PATHCONV=1` (a Git-for-Windows
   knob) and `MSYS2_ARG_CONV_EXCL='*'` (the MSYS2 knob) were exported around
   the same spawns: identical rewritten landings, every time. Neither knob
   reaches niubash's conversion.

3. **`bash -c` mangles the payload itself.** The same driver probe handed
   through `bash -c '... realpath /usr/bin/echo'` returned
   `D:\repo\rubash\usrbinecho` — the command STRING was folded (slashes
   eaten) before bash even parsed it. Script files dodge this layer;
   nothing user-side dodges layer 1.

   Worse: with `TEMP`/`TMP` stripped from the child env, the
   `mkdir -p /tmp/<name>` landing vanished from every expected location
   (checked `%TEMP%`, `D:\tmp`, the niubash root) while rc stayed 0 — the
   landing can be **non-attributable**, which disqualifies the channel for
   any landing assertion.

**Rules:** never hand a POSIX spelling to the product through the agent
bash; never interpret a landing observed through it. It is fine for probing
niubash behavior itself and for relative-path snippets (relative tokens are
never rewritten).

## Channel 2 — PowerShell hands argv to native exes verbatim

PowerShell (`powershell -NoProfile -Command "& 'D:\...\winuxcmd-driver.exe'
realpath /usr/bin/echo"`) delivered the spelling untouched:

```text
realpath: /usr/bin/echo: No such file or directory   (rc 1)
```

and the same channel reproduced the recorded product landfall:

```powershell
$env:TEMP=''; $env:TMP=''; $env:TMPDIR=''
& 'D:\repo\wc-20inv\build-vs\usr\bin\winuxcmd.exe' mkdir -p /tmp/<name>
# -> dir created at D:\tmp\<name>  (the niubash#346 live-probe landfall:
#    with no TMPDIR/TEMP/TMP, /tmp is outside the shell namespace and the
#    literal spelling resolves against the cwd drive)
```

This is the product-contract channel: rubash → winuxcmd is a native
argv handoff, PowerShell reproduces it faithfully. `run-gate.sh
--posix-mode` uses it for exactly that reason (Start-Process with file
redirects also keeps stdout/stderr BYTES raw, which PowerShell text
pipelines would re-encode). Pitfalls:

- `-ArgumentList` takes a raw argument string on Windows PowerShell 5.1
  (arrays are joined WITHOUT quoting) — the harness quotes each token
  itself (`cmdq()` in run-gate.sh); no embedded double quotes in the posix
  corpus.
- Write `.rc` with `-Encoding Ascii` — the PS 5.1 default re-encodes as
  UTF-16 and the harness would read garbage.
- Use full exe paths; PATH lookup differs from bash's.

The QC layer needs no PowerShell: Python `subprocess.run([exe, ...])` is
verbatim by construction (`qc_common.run_win_side`).

## Channel 3 — WSL GNU oracle: script FILE + env, never inline `-c`

The GNU side of the gate is the POSIX oracle: real coreutils 9.4 on ext4.
Correct use: write the probe to an LF-terminated `.sh` file under the tree,
address it through the `/mnt/<drive>` view, pass data by file or env —
never by inline quoting:

```sh
cat > target/gate/probe.sh <<'EOF'
#!/bin/bash
mkdir -p /tmp/probe && realpath /tmp/probe
EOF
MSYS_NO_PATHCONV=1 wsl bash /mnt/d/repo/wc-20inv/target/gate/probe.sh
```

Measured failure of the inline form (the same hazard rubash's docs record):
`wsl bash -c 'echo a\\b'` printed `ab` — wsl.exe's command-line passthrough
collapsed the doubled backslash before bash saw it. Anything with doubled
backslashes, multi-level quoting, or `$` expansions must go through a file.
`MSYS_NO_PATHCONV=1` on the CALLER side only stops Git Bash from rewriting
`/mnt/...` arguments of `wsl.exe` itself; it has no effect inside WSL and
none on niubash (channel 1).

## How the gate applies this

- **run-gate.sh --posix-mode** — Windows sides via PowerShell (channel 2);
  GNU side via script file (channel 3); setup snippets run THROUGH THE
  SIDE'S OWN EXE so no POSIX spelling ever crosses a shell conversion layer.
- **qc_*.py** — native `subprocess` (verbatim), setups run under local bash
  restricted to relative-only snippets when they accompany POSIX-spelled
  cases.
- **Landing assertions** — a verdict must never be scored by an accidental
  literal landfall: `mkdir -p /tmp/x` on an unmapped spelling happily
  creates `D:\tmp\x` and matches GNU's rc. The posix run therefore walks
  each POSIX operand's tail against the cwd-drive roots after every case
  (`landing=leak` → pending) and records the resolved landings in stdout for
  the audit (`realpath` rows).

## `strings` oracle notes (binutils 2.42, Ubuntu 24.04)

`strings` is the one ported command whose oracle is **binutils**, not
coreutils, so the usual "coreutils 9.4" shorthand in this directory does not
apply: the gate distro's `/usr/bin/strings --version` prints `GNU strings
(GNU Binutils for Ubuntu) 2.42`. Every rule below was fixed from a probe on
that binary, reproduced through channel 3 (a WSL shell file, not inline
`-c`), and is what `gate/cases/strings.tsv` scores. The fixtures are made
with `printf` octal escapes because the gate table runs the same setup on
both Windows and GNU sides.

### How to probe

```sh
# Fixture with embedded NULs (the portable way; no python on the exe side):
printf 'abc\0defg\0hi' > s1        # NULs via octal escapes
strings s1                          # -> defg
strings -n 2 s1                     # -> abc / defg / hi
```

### Minimum length (`-n`/`--bytes` and the obsolete `-NUM`)

Default 4, whole-file scan (this build has `DEFAULT_STRINGS_ALL`, so
`-a/--all` is the documented default). `-n`, `--bytes=`, and a bare `-NUM`
shorthand all run binutils' `set_string_min`, which is `strtoul(arg, &s, 0)`:
base is auto-detected, so `0x8` = 8 and `010` = 8. It has **four** distinct
fatal messages, each `strings: <msg>` and rc 1 (no usage block):

| probe | stderr | rc |
|---|---|---|
| `strings -n 5x s1` | `invalid integer argument 5x` | 1 |
| `strings -n 0 s1` | `minimum string length is too small: 0` | 1 |
| `strings -n 4294967296 s1` | `minimum string length is too big: 4294967296` | 1 |
| `strings -n 4294967295 s1` | `minimum string length 4294967295 is too big` | 1 |

The last is the `string_min + 1 == 0` unsigned-wrap guard (PR 30595); 2^32-1
is the only value that trips it, because 2^32 already fails the
`(unsigned int)` round-trip one line earlier.

**The `-NUM` argv-slot quirk (do not "fix" this).** `-NUM` is not parsed as a
number where it appears. `strings.c` sets `numeric_opt = optind` each time
getopt returns a digit option, and *after* the whole getopt run (post
permutation) calls `set_string_min(argv[numeric_opt - 1] + 1)` — i.e. it takes
the argv slot one before where the digit cluster ended up, drops its first
byte, and parses the remainder. Whichever token lands in that slot decides
the value, not the digits the user typed:

```sh
strings -5f s1         # -> invalid integer argument trings   (slot = argv[0]="strings")
strings -f5 s1         # -> invalid integer argument f5        (slot = "-f5")
strings -5 s1          # -> ok, min 5                         (slot = "-5" -> "5")
strings s1 -5          # -> ok, prints strings >=1             (slot = "s1"  -> "1")
strings a.bin -5       # -> invalid integer argument .bin      (slot = "a.bin")
strings -54 s1         # -> ok, min 54                         (slot = "-54" -> "54")
```

The port therefore keeps a synthetic `argv[0] = "strings"` and runs glibc's
`_getopt_internal` permutation faithfully rather than parsing the number
where it appears; a naive "read the digits after `-`" would print the wrong
runs for every shape above. `gate/cases/strings.tsv` `sg14-shorthand-cluster`
pins `-5f` at `exit` (rc only, because the diagnostic text is stderr).

### Radix offsets (`-t`/`--radix`, `-o`)

`-t o|d|x` and `-o` (an exact alias for `-t o`) print `%7llo` / `%7llu` /
`%7llx` followed by one space — a **minimum** width, not truncation. An
offset wider than seven digits keeps every digit:

```sh
# a run at byte 0x200003
strings -t x big   # -> " 200003 BINGO"  (width 7, single trailing space)
strings -t o big   # -> "10000003 BINGO" (8 octal digits, no padding)
strings -t d big   # -> "2097155 BINGO"
```

The radix argument must be exactly one character: `-t ox`, `-t q`, `-t ""`
all print the full usage block on **stderr** with rc 1 (probed). stdout is
empty and stderr is never gated, so these rows gate as `strict` on stdout
emptiness plus rc (they were originally `win`, then promoted — see the
promotion table below).

### Encoding families (`-e`/`--encoding`) and the one-byte re-align

`-e s|S` are 1-byte (`S` also treats bytes > 0x7f as graphic), `b|l` are
16-bit, `B|L` are 32-bit. A rejected 16/32-bit boundary is re-aligned the
way `get_char`/`unget_part_char` do it in `strings.c`: the decode address
advances by exactly one byte and the `width-1` trailing bytes of the rejected
character are pushed back, so the scan resumes one byte later, not one
character later:

```sh
# 61 00 62 63 64 00 65 00  (LE16)
strings -e l -n 2 -t d mis   # -> "      4 de"   (restart at byte 4, not byte 2/6)
```

`gate/cases/strings.tsv` `sg35-e-misaligned` is `strict` on exactly this.

### Unicode display (`-U`/`--unicode`)

`-U` accepts `default|d locale|l escape|e invalid|i hex|x highlight|h`;
the help text's `show` is **not** accepted — `strings -U show` prints
`invalid argument to -U/--unicode: show`, rc 1. Non-default modes imply
`-e S`. Escape fields are printed with `%02x`, a **minimum** width, and the
4-byte form's first field is `(b0 & 7) << 6 | ...` over an `unsigned int`, so
it reaches three hex digits — and the shift must widen to `u32` first or a
`u8` shift truncates the high bits:

```sh
# 0xf6 0x96 0x94 0x91  (a valid 4-byte sequence)
strings -U e -n 1 u4     # -> "\u1858511"   (three digits in field 1)
strings -U hex -n 2 u8    # -> "<0xe4b8ad><0xe69687>"  (UTF-8 CJK)
```

`gate/cases/strings.tsv` `sg57-u-escape-wide` / `sg58-u-hex-wide` pin both;
`sg57` caught a real `u8`-shift truncation in the first draft of the port.

### `-` does not read stdin; `@file` expansion

A `-` operand only disables `-d`; it never reads stdin (`strings.c` sets
`datasection_only = false` and `continue`s). With no *real* file operand the
run prints the usage block and exits 1:

```sh
printf abc | strings -   # -> usage block on stderr, rc 1 (stdin is NOT scanned)
printf abc | strings     # -> "abc"  (no operand at all: stdin IS scanned)
```

`@file` response files follow libiberty `expandargv`/`buildargv`:
whitespace-separated fields, `'`/`"` quoting, backslash escaping, recursive
expansion, re-scanning inserted fields, and two hard errors
(`error: @-file refers to a directory`, `error: too many @-files
encountered`); a missing `@name` stays an operand and reports
`'@name': No such file`. `gate/cases/strings.tsv` `sg50-at-file` /
`sg51-at-missing` are `strict` on the output bytes.

### `win` rows that were stricter than they needed to be

The ledger's `r=g` column (Rust stdout vs GNU stdout, compared on every row
including `win`) showed four of the five `strings` `win` rows were already
byte-identical to GNU. All four were promoted to **`strict`** — `strict` is
stronger than `exit` here because it also pins that the usage body does not
leak onto stdout, which `exit` would not check:

| row | why it was `win` | ledger `r=g` | disposition |
|---|---|---|---|
| `sg20-t-bad` | usage body on stderr | yes | **promoted to `strict`** — rc 1, stdout empty on both sides |
| `sg21-t-two-chars` | usage body on stderr | yes | **promoted to `strict`** — same |
| `sg26-dash-usage` | usage body on stderr | yes | **promoted to `strict`** — same |
| `sg56-version` | the driver prints the real GNU version block | yes | **promoted to `strict`** — the 288-byte block is byte-identical |
| `sg55-help` | BFD target list is linked-BFD-specific | **no** | stays `win` — genuinely not comparable |

After the promotion the table is **57 `strict`/`exit` + 1 `win`**, and
`run-gate.sh strings` reports 57 GNU-gated pass + 1 win pass. `sg55` stays
`win` because the `strings --help` body prints a `strings: supported
targets: …` line that is a property of the BFD this build does not link
(GNU stdout 1578 B vs the port's 1346 B — the 232-byte target line exactly),
so the port omits it rather than faking a target list; that reason also lives
in `gate/note-registry.tsv` under `sg55-help`.
