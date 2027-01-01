# P02 · C120 pinky replay

**C120 fixes the resolved account in `pk34` on Linux.** On the unmodified host the account `cmx` was absent, so both revisions printed the same unresolved name. Providing that account in a separate fixture made the difference measurable. The other nine cases select short format. C120 changed none of their results.

With sessions and the account present under the C locale, **two rows already match on main** (`pk31` and `pk32`), **one matches only with C120** (`pk34`) and **seven still omit login rows** (`pk25`–`pk30` and `pk33`). The independent C.UTF-8 comparison exposes a documented heading-width difference.

## Which IDs were replayed

| Source | Evidence |
|---|---|
| [Current main, 5a7517d4](https://github.com/unixwin/WinuxCmd/commit/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f) | [35 published pinky rows](../../rust2/gate/cases/pinky.tsv). Lines 34–43 are the ten rows below. |
| [Original C120, 0e200a88](https://github.com/unixwin/WinuxCmd/commit/0e200a882b1c90c79486362a3424c930654fba8c) | Direct child of this main. It adds a Linux passwd implementation for long output. Its TSV is identical to main, with Git blob `c5860eae174aef4d9717cc40a66f7035ff9bd249`. |
| [First published table, 9c9859f1](https://github.com/unixwin/WinuxCmd/blob/9c9859f16119d596f2c16e2583e29be6c1524ed7/rust2/gate/cases/pinky.tsv#L27-L36) | The [wave 5 report](../../rust2/GATE-REPORT.md#L745-L763) counts ten `win` rows. Only `pk25`–`pk34` had that mode. All ten rows are byte-identical today. [6c36cc04](https://github.com/unixwin/WinuxCmd/commit/6c36cc04) later moved seven help/version cases into `win`. |

The confirmed P02 scope is `pk25`–`pk34`, the ten non-help `win` cases in the current table. The evidence includes all 35 published rows. The other 25 cases matched GNU 9.4 on both Rust revisions under both locales, including all 17 strict rows, the exit-only row and the seven help/version rows at the Rust applet level.

## Results by ID

[Raw results](results.jsonl) use the same line numbers as the numeric ID. Each triple is `[exit status, stdout, stderr]`. The string `"main"` references the identical triple in that comparison. LF, trailing spaces and empty streams are preserved. All ten cases returned **0 with empty stderr** on every side, including the fixture.

The first byte counts are **main / GNU 9.4** with `LC_ALL=C.UTF-8` on the Cloud host. The last column gives **main / C120 / GNU 9.4** stdout sizes with a private session and account fixture under `LC_ALL=C`. Counts include LF. The original commands ran without setup, row environment overrides or stdin data. The fixture is a separate control with the same argv.

| ID | Exact command | Host bytes | Disposition on main and effect of C120 | Fixture bytes |
|---|---|---:|---|---:|
| [pk25-default](results.jsonl#L25) | `pinky` | 65 / 69 | Heading four spaces short. Both revisions omit three sessions. | 65 / 65 / 245 |
| [pk26-f](results.jsonl#L26) | `pinky -f` | 0 / 0 | Heading suppression already works. The empty host hides three missing rows on both revisions. | 0 / 0 / 180 |
| [pk27-w](results.jsonl#L27) | `pinky -w` | 45 / 49 | Name removed correctly. Both revisions retain the narrow heading and omit three sessions. | 45 / 45 / 165 |
| [pk28-i](results.jsonl#L28) | `pinky -i` | 39 / 43 | Name and Where removed correctly. Four trailing spaces and three sessions missing on both. | 39 / 39 / 159 |
| [pk29-q](results.jsonl#L29) | `pinky -q` | 32 / 36 | Correct Login, TTY and When columns. Four trailing spaces and three sessions missing on both. | 32 / 32 / 131 |
| [pk30-filtered-current-user](results.jsonl#L30) | `pinky cmx` | 65 / 69 | Narrow heading. GNU prints just the matching cmx session in the fixture. Both revisions omit it. | 65 / 65 / 125 |
| [pk31-ls-last-wins](results.jsonl#L31) | `pinky -l -s nosuchuser99` | 65 / 69 | Last option already wins. Both revisions select the short heading and match GNU under C. Only the locale padding differs. | 65 / 65 / 65 |
| [pk32-permute-option-after-user](results.jsonl#L32) | `pinky nosuchuser99 -q` | 32 / 36 | Option after operand already takes effect. Both revisions print the quick heading and match GNU under C. Only the locale padding differs. | 32 / 32 / 32 |
| [pk33-dashdash-user](results.jsonl#L33) | `pinky -- root` | 65 / 69 | Both accept the terminator and print the narrow heading. Both miss the matching root session. | 65 / 65 / 125 |
| [pk34-l-current-user](results.jsonl#L34) | `pinky -l cmx` | 59 / 59 | Unknown account already matches. With cmx present, main still prints `???`. C120 matches GNU for all account details. | 59 / 166 / 166 |

### What the comparisons establish

- **Host replay.** Debian 13.7 x86-64 had no `/var/run/utmp` and no passwd entry for `cmx`. The literal operands were preserved. Both revisions matched GNU 9.4 on 2/10 rows in C.UTF-8 and 10/10 in C. Across all 35 rows the counts were 27/35 and 35/35 respectively. Each count compares status and both streams byte for byte.
- **Locale.** In the eight different headings, the only difference was four ASCII spaces after `When`. [The Rust formatter](../../rust2/crates/winux-cmds/src/pinky.rs#L174-L200) fixes the width at 12. GNU uses 16 under C.UTF-8. The [original audit](../../tests/differential/audit-pinky.md) documents this choice. The first different byte, counting from 1, was 60 in the full heading, 40 with `-w`, 39 with `-i` and 32 with `-q`.
- **Session control.** A private glibc utmp file supplied three logins, cmx, other and root, with the same argv under C and UTC. Only the test processes saw that file. The [non-Windows session function](../../rust2/crates/winux-cmds/src/pinky.rs#L438-L445) always returns an empty vector. Seven cases need a matching session. C120 leaves all seven gaps open. The two unknown-user filters already work for these inputs.
- **Account control.** A private NSS passwd file defined cmx and supplied `.project` and `.plan`. GNU and C120 printed `Dr. Cmx Example` from `Dr. & Example,Room 42`, directory `cmx`, shell `/bin/sh`, project and plan. [Main](../../rust2/crates/winux-cmds/src/pinky.rs#L447-L454) obtains the user from [USERNAME](../../rust2/crates/winux-cmds/src/winsys.rs#L550-L552). [C120](https://github.com/unixwin/WinuxCmd/blob/0e200a882b1c90c79486362a3424c930654fba8c/rust2/crates/winux-cmds/src/pinky/linux.rs) queries the system account database. [Three additional real-account controls](results.jsonl#L36-L38) confirmed this independently. For `-l agent`, `-lhp root` and `-lbhp nosuchuser99 root` main produced 59, 59 and 118 bytes. C120 and GNU agreed at 115, 119 and 120 bytes.

### Execution limits and cross-checks

The [official win rule](../../rust2/gate/run-gate.sh#L34-L41) compares Windows Rust and C++ exit statuses. Windows, Visual Studio and WSL were unavailable. These are Linux applet observations. The Windows rule remains unverified here.

On clean main, `cargo check --locked --offline --manifest-path rust2/Cargo.toml -p winuxcmd-driver` reported 24 errors, including Windows APIs in `childproc.rs`. Including only the pinky modules left E0308 at [winsys.rs:539](../../rust2/crates/winux-cmds/src/winsys.rs#L538-L540). The [isolated host](isolate.sh) used unchanged pinky sources, real helpers and `winux_core::run_contained`. Only the unused processor-count helper in each temporary copy needed `.ok()` to convert a Result to an Option. Rust 1.99.1 ran **14/14 main** and **19/19 C120** pinky tests successfully.

For an independent check I built [the Linux driver at 4c8d8346](https://github.com/unixwin/WinuxCmd/commit/4c8d834699325a1b111af8390d25bf2b0cb60618) in scratch, first with its main-identical pinky module and then with the two C120 pinky files. Replaying with `--drivers` produced an identical 38-line file. SHA-256 was `1ecf3a51bf01ee5cd7839adf4f01386c78914a73b650020fc0864b478dc7a49f`. No product code, gate cases or catalog entries changed.

## Reproduce

Run in a full checkout at the repository root with Cargo, Python 3, a C compiler and glibc on x86-64 Linux. Both packages are extracted to scratch. The only additional Rust dependency is C120's libc 0.2.192. The host observations depend on the machine's accounts and login state.

```bash
set -eu
git fetch --no-tags origin codex/c120-wx-pinky-details
d=cloud-reports/p02-pinky-c120
s=$(mktemp -d)
curl -fsSL https://archive.ubuntu.com/ubuntu/pool/main/c/coreutils/coreutils_9.4-3ubuntu6_amd64.deb -o "$s/gnu.deb"
curl -fsSL https://deb.debian.org/debian/pool/main/n/nss-wrapper/libnss-wrapper_1.1.16-1_amd64.deb -o "$s/nss.deb"
echo "0d19c3e94f04ff1aafde46701fe1783da0a068a4904adc3794c30140f1aaeb8f  $s/gnu.deb" | sha256sum -c -
echo "7f1c57d82bf64e31cc5bbd2e254a460c1236ce19f847fd0079839f28ae390ad9  $s/nss.deb" | sha256sum -c -
dpkg-deb -x "$s/gnu.deb" "$s/gnu"
dpkg-deb -x "$s/nss.deb" "$s/nss"
bash "$d/isolate.sh" "$s/hosts"
python3 "$d/replay.py" --all --main "$s/hosts/pinky-main" --c120 "$s/hosts/pinky-c120" \
    --gnu94 "$s/gnu/usr/bin/pinky" --nss "$s/nss/usr/lib/x86_64-linux-gnu/libnss_wrapper.so" > "$s/results.jsonl"
diff -u "$d/results.jsonl" "$s/results.jsonl"
```

Omit `--all` to print only the ten original win rows and the three separate account controls.
