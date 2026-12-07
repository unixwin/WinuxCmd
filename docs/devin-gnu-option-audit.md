# GNU coreutils option audit

Date: 2026-12-07  
Scope: WinuxCmd commands that have a GNU coreutils counterpart, including `[`. Non-coreutils applets shipped by this repository (`find`, `sed`, `xargs`, `cmp`, `file`, `strings`, and similar tools) are outside the scope even when they have a GNU upstream elsewhere.

## Method and limits

This is a help-surface and documented-behavior audit, not a new byte-for-byte differential execution run. I compared:

* the `OPTION(...)` metadata in `src/commands/*.cpp`, which is what WinuxCmd uses to construct its command help;

* `--help` output built from the GNU coreutils 9.12 release tarball (the current upstream stable release used for this audit);

* upstream `NEWS` entries for hidden options and option-valued features, because not every accepted spelling appears in `--help`;

* rust2 implementation notes in `rust2/crates/winux-cmds/src/*.rs`, especially places where the C++ help advertises an option that the rust2 parser rejects or documents as a no-op.

“No gaps found” therefore means **no option-spelling or documented behavior gap was identified in this pass**. It is not a proof of full runtime parity. Conversely, platform rows are counted as gaps when the help or implementation explicitly substitutes a Windows approximation for the GNU behavior.

## Summary

* Commands audited: **107**
* Commands with at least one identified spelling or documented behavior gap: **58**
* Commands with no gaps identified in this pass: **49**

The clearest small, self-contained gaps found were: `du -A` (advertised but rejected by rust2), `cut -O` (missing short alias of `--output-delimiter`), `ls --sort=name` (missing explicit GNU sort value), and `tsort -w` (GNU accepts/ignores it while rust2 rejects it). The implementation commits after this audit address three of these small gaps.

## Per-command audit

| Command | GNU spellings missing from WinuxCmd help | Behavior differences evident from help/source | Result |
|---|---|---|---|
| `[` | — | Expression primaries `-G`, `-O`, and `-S` are documented as unsupported or only approximately representable on Windows; these are expression operators rather than getopt options. | gap |
| `arch` | — | None identified in this audit. | **no gaps found** |
| `b2sum` | — | None identified in this audit. | **no gaps found** |
| `base32` | — | None identified in this audit. | **no gaps found** |
| `base64` | — | None identified in this audit. | **no gaps found** |
| `basename` | — | None identified in this audit. | **no gaps found** |
| `basenc` | — | None identified in this audit. | **no gaps found** |
| `cat` | — | None identified in this audit. | **no gaps found** |
| `chcon` | — | All context mutation is a Windows placeholder: SELinux file contexts do not exist, so the advertised operation is rejected rather than performed. | gap |
| `chgrp` | `--from` | Windows group names/SIDs replace POSIX groups and changes generally need elevation; recursive/symlink ownership behavior is therefore only an approximation. | gap |
| `chmod` | — | Unix mode bits are simulated through the Windows read-only attribute; owner/group/other and symlink mode semantics do not have native equivalents. | gap |
| `chown` | — | Windows SID ownership replaces POSIX owner/group semantics and changing another owner requires privilege; several operations become validated no-ops. | gap |
| `chroot` | — | The command is explicitly a compatibility placeholder; Windows has no safe POSIX chroot equivalent. | gap |
| `cksum` | — | `-a` lacks GNU 9.7/9.8 algorithm values `crc32b`, `sha2`, and `sha3`; `sm3` is listed but has no implementation in the rust2 core. | gap |
| `comm` | — | None identified in this audit. | **no gaps found** |
| `cp` | — | Ownership, SELinux context, and xattr preservation have no Windows effect; mode preservation is only the read-only attribute. File symlinks need privilege/Developer Mode, and sparse/reflink behavior is filesystem-dependent. | gap |
| `csplit` | — | None identified in this audit. | **no gaps found** |
| `cut` | `-F`, `-O`, `-w`/`--whitespace-delimited`; long spelling `--no-partial` for existing `-n` | GNU 9.11+ honors multibyte `-c`, `-n`, and multibyte `-d`; this implementation is byte-oriented and its help still describes `-n` as ignored. | gap |
| `date` | — | `-s`/clock setting is unsupported. Date parsing is a documented subset (notably no ordinal forms or IANA zoneinfo database); GNU 9.8 native-calendar locales and GNU 9.11 dot-delimited `dd.mm.yy` input are absent. | gap |
| `dd` | — | None identified in this audit. | **no gaps found** |
| `df` | — | Reports Windows volumes rather than a Unix mount table; inode, filesystem-type, remote/local, and sync semantics are approximations or no-ops. | gap |
| `dir` | — | None identified in this audit. | **no gaps found** |
| `dircolors` | — | None identified in this audit. | **no gaps found** |
| `dirname` | — | None identified in this audit. | **no gaps found** |
| `du` | — | `-A` is present in C++ help but the rust2 parser does not accept it (GNU 9.10 added it as the short form of `--apparent-size`). Allocation blocks follow the Windows cluster model rather than POSIX `st_blocks`. | gap |
| `echo` | — | None identified in this audit. | **no gaps found** |
| `env` | `--env0-from` | Windows process environment delivery cannot represent every POSIX duplicate/nonstandard entry exactly; this is also why the new NUL-round-trip `--env0-from` feature matters. | gap |
| `expand` | — | GNU 9.11 is multibyte-aware; this implementation is byte/column oriented. | gap |
| `expr` | — | None identified in this audit. | **no gaps found** |
| `factor` | — | None identified in this audit. | **no gaps found** |
| `false` | — | None identified in this audit. | **no gaps found** |
| `fmt` | — | GNU flushes partial paragraphs at its 5000-character/1000-word internal limits; this implementation buffers whole paragraphs, so pathological large paragraphs can break differently. | gap |
| `fold` | — | GNU 9.8+ is multibyte-aware and `-c` counts characters. The C++ help advertises `-c`, but the rust2 parser is still the GNU-9.4 byte-oriented option set. | gap |
| `groups` | — | None identified in this audit. | **no gaps found** |
| `head` | — | None identified in this audit. | **no gaps found** |
| `hostid` | — | The value is derived from Windows machine identity, not the POSIX hostid database/value. | gap |
| `hostname` | — | This implements the net-tools-style option set, while GNU coreutils hostname accepts only an optional new name plus `--help`/`--version`. Setting the host name is unsupported; alias/NIS/node views are unsupported extras. | gap |
| `id` | — | UID/GID values are synthesized from Windows SIDs. `-Z/--context` is explicitly “not implemented” because there is no SELinux context. | gap |
| `install` | — | Owner/group, strip, mode, and SELinux-context operations are limited or ineffective on Windows. GNU 9.11 allows `--compare` with `--preserve-timestamps`; this implementation still rejects the combination. | gap |
| `join` | — | None identified in this audit. | **no gaps found** |
| `kill` | `-t`/`--table` | The implementation deliberately follows procps-ng kill rather than GNU coreutils kill. Besides missing coreutils `-t`, it uses `-L` for table output, adds unsupported `--queue`, and maps Unix signals onto Windows process termination. | gap |
| `ln` | — | Windows symlink creation usually needs privilege/Developer Mode; junctions are used as the unprivileged directory-link approximation and do not have POSIX symlink semantics. | gap |
| `logname` | — | None identified in this audit. | **no gaps found** |
| `ls` | — | `--sort=name` (added in GNU 9.7) is not accepted even though name is the default sort. Windows permission bits, ownership, SELinux context, reparse points, and device/inode fields are synthesized. | gap |
| `md5sum` | — | None identified in this audit. | **no gaps found** |
| `mkdir` | — | `-m` maps Unix modes onto the read-only attribute and `-p -m` does not have GNU ownership/mode semantics; `-Z/--context` is an explicit no-op. | gap |
| `mkfifo` | — | No filesystem FIFO exists on Windows; the implementation creates an on-disk marker bridged only for WinuxCmd-aware readers/writers. | gap |
| `mknod` | — | Only a marker-file approximation exists for type `p`; block/character device nodes cannot be created. | gap |
| `mktemp` | — | None identified in this audit. | **no gaps found** |
| `mv` | — | SELinux context options are no-ops and metadata preservation follows the same Windows limits as copying; cross-volume exchange/rename behavior is approximate. | gap |
| `nice` | — | GNU niceness is mapped to Windows priority classes; negative/high-priority adjustments are privilege-limited and not POSIX niceness. | gap |
| `nl` | — | GNU 9.11 supports multibyte `--section-delimiter` characters; this implementation is byte-oriented. | gap |
| `nohup` | — | None identified in this audit. | **no gaps found** |
| `nproc` | — | GNU 9.8 honors Linux cgroup v2 CPU quotas; Windows CPU affinity/job-object limits do not expose the same interface. | gap |
| `numfmt` | — | `--unit-separator` is advertised in C++ help but rejected by the rust2 parser. Locale grouping and multibyte delimiters are also behind GNU 9.9+ behavior. | gap |
| `od` | — | Several output-format combinations and floating-point size variants remain platform/implementation-limited even though the option spellings are present. | gap |
| `paste` | — | None identified in this audit. | **no gaps found** |
| `pathchk` | — | None identified in this audit. | **no gaps found** |
| `pinky` | `--lookup` | Windows has no GECOS/project/plan files, so multiple fields are unknown or no-ops; host canonicalization behind `--lookup` is absent. | gap |
| `pr` | — | None identified in this audit. | **no gaps found** |
| `printenv` | — | None identified in this audit. | **no gaps found** |
| `printf` | — | GNU 9.7 indexed arguments such as `%2$d` are not implemented. | gap |
| `ptx` | — | None identified in this audit. | **no gaps found** |
| `pwd` | — | Output uses Windows path form and the logical/physical distinction is only an approximation of POSIX pathname resolution. | gap |
| `readlink` | — | GNU 9.8 makes verbose mode the default when `POSIXLY_CORRECT` is set; this implementation does not. Windows reparse targets and path spelling differ from POSIX symlink chains. | gap |
| `realpath` | — | `-L`/`-P` symlink-order refinement is a no-op on the Windows resolver; output is Windows-form rather than POSIX-form. | gap |
| `rm` | — | One-file-system, interactive prompting, root preservation, and diagnostic details follow Windows path/reparse semantics rather than POSIX inode semantics. | gap |
| `rmdir` | — | None identified in this audit. | **no gaps found** |
| `runcon` | — | SELinux process contexts do not exist on Windows; the command is a compatibility placeholder. | gap |
| `seq` | — | Floating-point/large-integer formatting is a subset of the GNU parser and some newer precision fixes are unaudited. | gap |
| `sha1sum` | — | None identified in this audit. | **no gaps found** |
| `sha224sum` | — | None identified in this audit. | **no gaps found** |
| `sha256sum` | — | None identified in this audit. | **no gaps found** |
| `sha384sum` | — | None identified in this audit. | **no gaps found** |
| `sha512sum` | — | None identified in this audit. | **no gaps found** |
| `shred` | — | Windows cannot guarantee the same device-level overwrite semantics; secure deletion depends on filesystem/SSD behavior. | gap |
| `shuf` | — | None identified in this audit. | **no gaps found** |
| `sleep` | — | None identified in this audit. | **no gaps found** |
| `sort` | — | Locale collation, key inheritance, and compressed temporary-file execution are not full GNU behavior. | gap |
| `split` | — | None identified in this audit. | **no gaps found** |
| `stat` | — | inode, uid/gid, device, mode, birth-time, filesystem-type, and security-context fields are Windows approximations; `--cached` is only a hint because attributes are always queried fresh. | gap |
| `stdbuf` | — | There is no `LD_PRELOAD` mechanism on Windows; buffering control is only a parent-side approximation and cannot force libc buffering in an arbitrary child. | gap |
| `stty` | — | Only a small echo/canonical/signal subset has an effect on the Windows console; baud rates and most termios settings are accepted without POSIX effect. | gap |
| `sum` | — | None identified in this audit. | **no gaps found** |
| `sync` | — | Windows has no direct POSIX sync(2) equivalent with the same filesystem-wide contract. | gap |
| `tac` | — | None identified in this audit. | **no gaps found** |
| `tail` | — | Follow mode uses Windows directory watching/polling rather than inotify; `--pid` and filesystem-type-dependent behavior are approximations. | gap |
| `tee` | — | `-i`/signal handling and some `--output-error` edge cases differ because Unix signals and pipe semantics do not map directly to Windows console/processes. | gap |
| `test` | — | Expression primaries `-G`, `-O`, and `-S` are documented as unsupported or only approximately representable on Windows; these are expression operators rather than getopt options. | gap |
| `timeout` | `-f`, `-p` | `--foreground` is vacuous because the Windows launch model is already foreground-like; Unix process-group and signal semantics are approximated. | gap |
| `touch` | — | Windows timestamps and reparse-point handling differ; some GNU date strings depend on the limited `date` parser. | gap |
| `tr` | — | Locale/multibyte character classes and equivalence classes remain byte-oriented or partial. | gap |
| `true` | — | None identified in this audit. | **no gaps found** |
| `truncate` | — | None identified in this audit. | **no gaps found** |
| `tsort` | — | GNU 9.8+ accepts and ignores undocumented `-w`; WinuxCmd advertises `-w` in C++ help but the rust2 parser rejects it. | gap |
| `tty` | — | A real terminal prints `con` rather than a POSIX tty device path; ttyname failure status/details cannot be reproduced. | gap |
| `uname` | `-A`/`--all-labeled` | All values are Windows-shaped (`Windows_NT`, Windows build/version, machine architecture), not kernel/POSIX values. | gap |
| `unexpand` | — | GNU 9.11 is multibyte-aware; this implementation is byte/column oriented. | gap |
| `uniq` | — | None identified in this audit. | **no gaps found** |
| `unlink` | — | None identified in this audit. | **no gaps found** |
| `uptime` | — | This follows procps-style `-p/-s` extensions and Windows uptime data. GNU coreutils uptime has no such options, accepts a utmp FILE operand, and reports Unix load averages/user counts that Windows cannot supply. | gap |
| `users` | — | None identified in this audit. | **no gaps found** |
| `vdir` | — | None identified in this audit. | **no gaps found** |
| `wc` | — | None identified in this audit. | **no gaps found** |
| `who` | — | Windows WTS sessions replace utmp; message/write/runlevel/dead-process views are unavailable, rejected, or fixed approximations. | gap |
| `whoami` | — | None identified in this audit. | **no gaps found** |
| `yes` | — | None identified in this audit. | **no gaps found** |

## Cross-cutting observations

1. **The visible spelling surface is nearly complete for GNU 9.4-era options.** Most rows have no missing short or long spelling at all. The remaining spelling gaps are concentrated in options added or changed after the 9.4 oracle used by much of the rust2 port.

2. **Registration and runtime parsing can diverge.** `du -A`, `fold -c`, `numfmt --unit-separator`, and `tsort -w` are visible in C++ metadata or current upstream documentation but are not accepted by the corresponding rust2 parser in the pre-fix tree. These are especially confusing because `--help` overstates compatibility.

3. **Several commands intentionally follow a non-coreutils oracle.** `hostname`, `kill`, and `uptime` implement net-tools/procps-style surfaces. They can be correct ports of those other upstreams, but they are not GNU-coreutils-compatible in the audited sense.

4. **Windows platform substitutions dominate the behavioral gaps.** SELinux, POSIX ownership, device nodes, FIFO nodes, Unix signals, termios, utmp, load averages, `LD_PRELOAD`, and exact inode/mode semantics have no faithful Windows equivalent. Those are documented here as differences rather than treated as simple implementation bugs.

5. **Algorithm/value-level gaps matter even when all flags exist.** Examples are `cksum -a crc32b|sha2|sha3`, `ls --sort=name`, GNU 9.7 indexed `printf` arguments, and GNU 9.11 multibyte behavior in `cut`/`expand`/`unexpand`/`nl`.


## Small-gap issue/PR check

Before selecting implementation candidates, open issues and PRs in `unixwin/WinuxCmd` were searched with `gh` for the command/option spellings (`tsort -w`, `du -A`, `cut -O`, and `ls --sort=name`). No open issue or open PR matched those exact gaps at the time of the audit.

