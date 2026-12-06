# cpio: the default output format is `newc` (a decision, not an inheritance)

Status: decided 2026-12-06 for the rust2 cpio port (#1958). Applies to the
C++ 1.x applet and the Rust port alike; both write `newc` by default.

## Decision

`cpio -o` with no `-H` writes the **new ASCII format, magic `070701`**
(`newc`). `-H crc` writes `070702`. These are the only two formats the
product writes or reads.

`rust2/crates/winux-cmds/src/cpio.rs::default_format_is_newc` pins the
magic, so a refactor cannot change the default silently. Change that test
only together with this document.

## Why not GNU's default

GNU cpio's default write format is `bin` (old binary, magic `070707`).
This product does not follow it, deliberately:

- *`070707` is legacy.* It predates the new ASCII formats, cannot carry
  modern metadata, and most current tools never produce it. GNU itself
  steers users to `-H newc` in its own documentation and examples.
- *Interop was measured, not assumed.* Against cpio 2.15:
  - GNU extracts and lists this product's default archive correctly
    (`cpio -id < archive` restores the file with the right contents, and
    `cpio -t` prints the member names, rc 0);
  - this product extracts GNU's `-H newc` archive correctly (rc 0);
  - both directions round-trip on the newc/crc pair.
- *The archiver ecosystem already speaks newc.* Every mainstream
  archiver that reads cpio reads newc; writing the legacy binary format
  would add a writer nobody consumes.

## The one real gap, recorded not hidden

This product **cannot read a raw GNU default (`bin`) stream**. Given a
`070707` archive it reports `cpio: unsupported archive format (bad magic
number)` and exits 2. GNU lists and extracts the same stream fine.

That is a missing reader for a legacy format, not a reason to write it.
It is tracked separately from the port; the gate records the refusal as a
`win`-mode row (`cpio.tsv cp17-bin-refused`) rather than pretending the
comparison is meaningful.

## Gate consequences

Archive-image rows in `rust2/gate/cases/cpio.tsv` are `exit` mode, not
`strict`: a newc header embeds the source inode and mode, which are
filesystem-derived, so raw images are not byte-comparable across hosts
even between two GNU builds. Copy-pass rows stay `strict` because they
write no archive and their "N blocks" report compares byte-for-byte.

The fixed-image rows (`cp04-extract`, `cp05-tv`, `cp09-append`) build the
archive in their setup column with `printf` octal escapes, so both gate
sides read byte-identical input without a host fixture; `cp05-tv` and
`cp09-append` are therefore `strict`. `cp18-version`/`cp19-help` are
`strict` too, against GNU cpio's own blocks — but only for the rust2 body:
the product dispatcher still answers the WinuxCmd-branded text for the exe
(`arch.tsv ar02/ar03` precedent), exactly as `find` does.

## Fatal-error status

Fatal usage/format/archive errors exit **2**, matching cpio 2.15
(`initialize_exit_failure(2)`): no `-oipt` mode, unknown `-H`, unreadable
or malformed archives, zero `--block-size`, `--append` misuse, and `-p`
without a destination. `cpio.rs::fatal_errors_exit_two` pins this.

That includes a *known but unimplemented* `-H` (`bin`, `odc`, `tar`). GNU
exits 0 there because it implements the 070707 writer; this product refuses
a format it knows and does not support, which is a fatal refusal like the
rest and exits 2. A caller can therefore tell "you gave me bad input" from
"the run failed" consistently, rather than getting a status that looks like
a different kind of failure. The missing bin reader/writer is the real gap
and is tracked on its own item.

## `--version` and `--help` are GNU cpio's own blocks

The rust2 body embeds cpio 2.15's `--help` (6049 bytes) and `--version`
(352 bytes) verbatim, probed from the oracle on 2026-12-06. It is not the
`gnuhelp::coreutils_version` block: cpio is not a coreutils program, and
`cpio (GNU coreutils) 9.4` was wrong on both the bundle name and the
version. The strict gate rows `cp18-version`/`cp19-help` compare the bytes,
the same way `find`'s `fd001`/`fd003` do.
