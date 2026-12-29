# Default cpio output format

The Rust applet follows GNU cpio 2.15. Running `cpio -o` writes the old
binary format (octal magic 070707), as does `cpio -o -H bin`. Both
supported Windows targets write little-endian archives. The reader
accepts both byte orders.

Earlier WinuxCmd builds defaulted to newc. Scripts that require the
ASCII format, including scripts appending to existing newc archives,
should select `-H newc` explicitly. This also avoids the smaller
metadata fields of the binary format. Use `-H crc` for checksum
verification and `-c` or `-H odc` for the portable ASCII format.

The Rust regression test `default_format_is_binary` compares an empty
default archive with the explicit binary writer and checks that the
explicit newc writer still emits 070701.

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

## `--version` and `--help` are GNU cpio's own blocks

The rust2 body embeds cpio 2.15's `--help` (6049 bytes) and `--version`
(352 bytes) verbatim, probed from the oracle on 2026-12-06. It is not the
`gnuhelp::coreutils_version` block: cpio is not a coreutils program, and
`cpio (GNU coreutils) 9.4` was wrong on both the bundle name and the
version. The strict gate rows `cp18-version`/`cp19-help` compare the bytes,
the same way `find`'s `fd001`/`fd003` do.
