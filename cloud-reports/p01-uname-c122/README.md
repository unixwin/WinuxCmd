# P01 · WinuxCmd uname verification for rubash C122

**All 22 gate IDs replayed.** On Linux, [main at 5a7517d4](https://github.com/unixwin/WinuxCmd/commit/5a7517d465a38e69ffebc8f767a9e2c5c2b32f2f) matched upstream GNU coreutils 9.4 exactly on **5** rows. **15** printed incorrect Linux identity fields and **2** differed only in diagnostic quotation marks under `LC_ALL=C.UTF-8`. All 22 exit statuses agreed.

[The C122 change](https://github.com/unixwin/WinuxCmd/commit/5d5a92b745d501de7dfb97c6fe8052e1904d2872) is a separate commit whose parent is exactly `5a7517d4`. It closes all 15 identity differences in this comparison. Both diagnostic differences remain. This branch contains verification artifacts only.

[Manifest](manifest.jsonl) · [Observations](results.jsonl) · [Replay script](replay.py) · [Supplemental C122 probes](probes.jsonl)

## Scope and gate rules

The [gate table](../../rust2/gate/cases/uname.tsv#L3-L24) and [generator](../../rust2/gate/gen-cases.py#L2020-L2043) agree on all 22 IDs, argument boundaries, modes and empty setup, environment override and stdin fields. Each manifest line contains the complete argv including `uname`, the gate mode and the source line. No shell or rubash builtin intervened.

The [gate](../../rust2/gate/run-gate.sh#L33-L53) scores the 16 `win` rows on Rust versus C++ status on Windows, the four `exit` rows on GNU status and the two `strict` rows on GNU status and stdout. **All six GNU-scored rows meet their gate criteria** in this isolated applet replay. The Linux identity comparison and byte checks on stderr provide additional evidence. The Windows product and its dispatcher were not run. The existing [product baseline](../../rust2/gate/product-face-baseline.json#L677-L690) stays unchanged.

## Per-ID findings

The table compares the Linux Rust applet to unpatched GNU 9.4 under `C.UTF-8`. Each status applies to both sides. Successful rows have empty stderr. Error rows have empty stdout. Single-line output is shown without its final LF. The evidence file contains every byte, including the full banners and diagnostics.

| Gate ID | Arguments after `uname` | Status | Disposition on main | Evidence, main → GNU or shared result |
|---|---|---:|---|---|
| un01-plain | `[]` | 0 | Open | `Windows_NT` → `Linux` |
| un02-all | `["-a"]` | 0 | Open | 56 bytes → 80 bytes, full lines below |
| un03-s | `["-s"]` | 0 | Open | `Windows_NT` → `Linux` |
| un04-n | `["-n"]` | 0 | Open | `unknown` → `de037dc65512` |
| un05-r | `["-r"]` | 0 | Open | `10.0` → `6.18.64` |
| un06-v | `["-v"]` | 0 | Open | `0` → `#1 SMP Fri Nov 20 00:21:14 UTC 2026` |
| un07-m | `["-m"]` | 0 | Open | `unknown` → `x86_64` |
| un08-p | `["-p"]` | 0 | Already matches upstream | `unknown` on both. Ubuntu prints `x86_64` |
| un09-i | `["-i"]` | 0 | Open | `PC` → `unknown`. Ubuntu prints `x86_64` |
| un10-o | `["-o"]` | 0 | Open | `Windows_NT` → `GNU/Linux` |
| un11-extra | `["extra"]` | 1 | Exit passes, stderr differs | `'extra'` → `‘extra’`, 70 → 74 bytes |
| un12-bogus | `["--bogus"]` | 1 | Already matches | Identical 78-byte stderr with `unrecognized option '--bogus'` |
| un13-invalid-short | `["-Z"]` | 1 | Already matches | Identical 70-byte stderr with `invalid option -- 'Z'` |
| un14-sysname | `["--sysname"]` | 0 | Open | `Windows_NT` → `Linux` |
| un15-release | `["--release"]` | 0 | Open | `10.0` → `6.18.64` |
| un16-sn | `["-s","-n"]` | 0 | Open | `Windows_NT unknown` → `Linux de037dc65512` |
| un17-help | `["--help"]` | 0 | Already fixed | Identical 1,059-byte help |
| un18-version | `["--version"]` | 0 | Already fixed for 9.4 | Identical 306-byte `uname (GNU coreutils) 9.4` banner |
| un19-cluster | `["-srvm"]` | 0 | Open | `Windows_NT 10.0 0 unknown` → `Linux 6.18.64 #1 SMP Fri Nov 20 00:21:14 UTC 2026 x86_64` |
| un20-flag-operand | `["-s","extra"]` | 1 | Exit passes, stderr differs | `'extra'` → `‘extra’`, 70 → 74 bytes |
| un21-kernel-name-long | `["--kernel-name"]` | 0 | Open | `Windows_NT` → `Linux` |
| un22-all-short | `["-as"]` | 0 | Open | 56 bytes → 80 bytes, same full lines as `-a` |

Both `-a` and `-as` produced the following lines, in order from main, upstream 9.4 and Ubuntu 9.4. C122 and Debian 9.7 both reproduced the middle line.

```text
Windows_NT unknown 10.0 0 unknown unknown PC Windows_NT
Linux de037dc65512 6.18.64 #1 SMP Fri Nov 20 00:21:14 UTC 2026 x86_64 GNU/Linux
Linux de037dc65512 6.18.64 #1 SMP Fri Nov 20 00:21:14 UTC 2026 x86_64 x86_64 x86_64 GNU/Linux
```

### Interpretation

- **Linux identity.** [The formatter on main](../../rust2/crates/winux-cmds/src/uname.rs#L176-L205) combines Windows literals with [non-Windows placeholders](../../rust2/crates/winux-cmds/src/winsys.rs#L518-L530). The [C122 implementation](https://github.com/unixwin/WinuxCmd/blob/5d5a92b745d501de7dfb97c6fe8052e1904d2872/rust2/crates/winux-cmds/src/uname.rs#L99-L128) reads Linux `uname(2)`. It omits unavailable processor and platform fields under `-a`, and prints `unknown` for each individually. The upstream rules are in GNU 9.4 `src/uname.c` lines 290–374.
- **Already resolved.** Replaying the applet from [d25bc25a](https://github.com/unixwin/WinuxCmd/blob/d25bc25aa3d9adb2082b23030143cc0afe2a1f3d/rust2/crates/winux-cmds/src/uname.rs#L85-L93) gave exit 0 and empty streams for both `--help` and `--version`. Its child [c8ac09ec](https://github.com/unixwin/WinuxCmd/commit/c8ac09ecc86dbf6bb73284475d6117b28edff798) produced the same bytes as main and GNU 9.4. SHA-256 was `054a744953922684323066481598a9475d46ebaa48df44f523c388d10e619b17` for help and `297a187795ed7250dba137c5299665435f0abb024df2ba5db3977722f854c9ea` for version. The older applets used their own `Ctx` and direct `uname_cmd` API. The other three exact rows show current parity without establishing a prior defect.
- **Diagnostics.** The [operand error](../../rust2/crates/winux-cmds/src/uname.rs#L139-L154) uses straight quotes. GNU calls `quote` at `src/uname.c:265`. Only the two quotes around `extra` changed under `C.UTF-8`. Both sides printed the same second line, `Try 'uname --help' for more information.` Under `LC_ALL=C`, all 70 stderr bytes agreed on both rows.
- **Reference choice.** Upstream 9.4 matches the repository's version target and avoids distribution patches in the Linux comparison. Debian 9.7 differed from upstream 9.4 only on `un18-version` (333 bytes). Ubuntu's [packaging](https://archive.ubuntu.com/ubuntu/pool/main/c/coreutils/coreutils_9.4-3ubuntu6.debian.tar.xz) applies `80_fedora_sysinfo.patch` to `src/uname.c`. It uses the machine name here for both `-p` and `-i`, affecting `un02`, `un08`, `un09` and `un22`. C122 still differs from Ubuntu on those four rows.

| Exact status and stream matches out of 22 | Main, C.UTF-8 | C122, C.UTF-8 | Main, C | C122, C |
|---|---:|---:|---:|---:|
| Upstream GNU 9.4 | 5 | 20 | 7 | 22 |
| Ubuntu 9.4-3ubuntu6 | 4 | 16 | 6 | 18 |
| Debian 9.7-3 | 4 | 19 | 6 | 21 |

### Reference executables

| Binary used for the replay | SHA-256 |
|---|---|
| Upstream 9.4, built locally | `9285ddce3014accc78c32fa9034bb5ffbbfd52f9c2b3a8f0661e04270cb1c014` |
| Ubuntu 9.4-3ubuntu6 | `ca548e23cdccdf65e6d15b9f181f94a51d817edb60e83cd7013fab0e2a18568f` |
| Debian 9.7-3, `/usr/bin/uname` | `458ea035850a5802a46ceb931e2864f9649a9030f43342156c54768f7ffddb3e` |

## Reproduction and limits

The Cloud host ran Debian 13.7 x86_64 with rustc 1.99.1 and Python 3.12.14. The isolated harness first reproduces Linux Rust error `E0308` at [winsys.rs:539](../../rust2/crates/winux-cmds/src/winsys.rs#L538-L540). The unused `available_processors` promises `Option<u32>` and returns `Result<u32, Error>`. The harness omits just lines 538–540 in scratch storage for both runs. It leaves the identity helpers and both applet revisions intact. It calls `winux_core::run_contained(uname::uname_cmd, ...)` with process streams, using each pinned Git source directly. No product sources, tests, messages or catalogs changed.

Each argv ran twice against each of the five binaries in each locale, with only `LC_ALL` set, empty stdin, the literal program name `uname`, and a five-second timeout. Both full replays from separate builds reproduced identical JSONL files. The observation records preserve UTF-8 with JSON escapes. `main_diff` and `c122_diff` list fields differing from `gnu94`. Omitted packaged results equal `gnu94`. Apply `C_overrides` to individual observations for the `C` locale. Kernel and node strings may vary on another machine.

The [two prior Linux tests](https://github.com/unixwin/WinuxCmd/blob/5d5a92b745d501de7dfb97c6fe8052e1904d2872/rust2/crates/winux-cmds/src/uname.rs#L284-L318) define 26 unnamed probes, 13 overlapping the named manifest. In the separate replay against upstream 9.4 and Debian 9.7, main matched 2/26 (`-p`, `--processor`) and C122 matched 26/26. The isolated Rust `uname::tests` results were 3/5 on main and 5/5 on C122. Main's `all_prints_every_field_in_gnu_order` and `single_flags_hold_positions` both expected `x86_64` and saw `unknown`.

Run from the repository root on Debian 13 amd64 with Git, Python, rustc, the GNU build tools, curl and dpkg-deb. The script checks the archived case table against the generator and prints the reference binary hashes.

```sh
set -eu
git fetch --no-tags origin codex/c122-wx-uname-linux
s=$(mktemp -d)
(
  cd "$s"
  curl -fsSL https://ftp.gnu.org/gnu/coreutils/coreutils-9.4.tar.xz -o upstream.tar.xz
  echo 'ea613a4cf44612326e917201bbbcdfbd301de21ffc3b59b6e5c07e040b275e52  upstream.tar.xz' | sha256sum -c -
  tar -xf upstream.tar.xz
  (cd coreutils-9.4 && ./configure --disable-nls --disable-dependency-tracking && make -j4)
  curl -fsSL https://archive.ubuntu.com/ubuntu/pool/main/c/coreutils/coreutils_9.4-3ubuntu6_amd64.deb -o ubuntu.deb
  echo '0d19c3e94f04ff1aafde46701fe1783da0a068a4904adc3794c30140f1aaeb8f  ubuntu.deb' | sha256sum -c -
  dpkg-deb -x ubuntu.deb ubuntu
)
d=cloud-reports/p01-uname-c122
python3 "$d/replay.py" "$s/coreutils-9.4/src/uname" "$s/ubuntu/usr/bin/uname" "$s/out"
cmp "$d/manifest.jsonl" "$s/out/manifest.jsonl"
```
