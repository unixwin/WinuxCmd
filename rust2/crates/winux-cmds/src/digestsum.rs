//! `md5sum`, `sha1sum`, `sha224sum`, `sha256sum`, `sha384sum`, `sha512sum`,
//! `b2sum` — GNU coreutils digest printing (probed against coreutils 9.4;
//! the digests themselves live in digest.rs with NIST / RFC 7693 vectors).
//!
//! Default output per FILE is `<lowercase hex><flag><name>` where the
//! flag is two spaces in text mode and ` *` in binary mode (`-b`), the
//! line terminator is `\n` or NUL with `-z/--zero`, and stdin (no operand
//! or `-`) prints with the name `-`. `--tag` switches to the BSD form
//! `ALGO (name) = hex` (b2sum prints `BLAKE2b`, sha384sum `SHA384`, ...).
//! Digests are identical across platforms, so GNU-side cases gate
//! strictly on stdout bytes + rc.
//!
//! b2sum adds `-l/--length BITS`: the LAST occurrence wins; 0 selects the
//! BLAKE2b 512-bit default (digest.c post-getopt: `digest_length == 0 ->
//! BLAKE2B_MAX_LEN * 8`), any other value must be 8..=512 and a multiple
//! of 8 — violations report `invalid length: 'X'` plus a second diagnostic
//! line (`length is not a multiple of 8` / `maximum digest length for
//! 'BLAKE2b' is 512 bits`) and rc 1.
//!
//! `--check` machinery (ported from GNU coreutils 9.4 `src/digest.c`
//! `digest_check`/`split_3`, probed byte-for-byte against WSL coreutils
//! 9.4): `-c/--check` reads checksum lines from every operand (default
//! `-`) and verifies each named file. Line forms: `HEX[ ]*[name]`,
//! `HEX *name`, BSD-reversed `HEX name` (one space; once seen, later
//! standard lines keep their separator in the name and once a standard
//! line is seen a later reversed line is improper — the `bsd_reversed`
//! latch is shared across all operands of the invocation, as in GNU),
//! and the `--tag` forms `ALGO[(name)] = HEX` / `ALGO-N (name) = HEX`
//! (the `-N` length suffix is b2sum-only, 1..=512, multiple of 8; for
//! regular lines b2sum auto-derives the digest length from the hex run
//! 2..128 digits, even). A leading `\` marks an escaped name
//! (`\\`, `\n`, `\r`). Comment (`#...`) and empty lines are skipped,
//! CRLF is tolerated. The digest length is part of line validity
//! (uppercase hex is accepted — `hex_equal` is case-insensitive).
//!
//! Output contract (all confirmed by probe): per line `<name>: OK`
//! (suppressed by `--quiet`) / `<name>: FAILED` / `<name>: FAILED open
//! or read`, names escaped when they contain `\`, `\n` or `\r`;
//! `--status` silences stdout entirely but keeps hard errors. Summary
//! stderr: `WARNING: N line(s) is/are improperly formatted`, `WARNING:
//! N listed file(s) could not be read`, `WARNING: N computed
//! checksum(s) did NOT match` (not silenced by `--quiet`), per-file
//! `<file>: no properly formatted checksum lines found` (also under
//! `--status`), `<file>: no file was verified` under `--ignore-missing`
//! when nothing matched. `-w` reports each bad line as
//! `<file>: <lineno>: improperly formatted ALGO checksum line` (also
//! under `--status`). rc 1 when nothing matched, any mismatch, any
//! open/read failure, no properly formatted line, or — with `--strict`
//! — any improperly formatted line. Flag validation mirrors GNU's
//! order: `-z`/`--tag`/`-b`/`-t` are rejected *with* `-c`, and
//! `--quiet`/`--status`/`--strict`/`-w`/`--ignore-missing` are rejected
//! *without* it, both with rc 1.
//!
//! Text vs binary hashing are the same bytes on this platform (raw file
//! reads), matching GNU's documented no-CRLF-translation behavior.

use std::ffi::OsString;

use crate::argopt::{self, OptSpec};
use crate::digest::{blake2b, hex, md5, sha1, sha224, sha256, sha384, sha512};
use crate::fsutil::resolve;
use crate::gnuhelp;
use winux_core::{tr, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "binary",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "text",
        takes_value: false,
    },
    OptSpec {
        short: Some('z'),
        long: "zero",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "tag",
        takes_value: false,
    },
    OptSpec {
        short: Some('l'),
        long: "length",
        takes_value: true,
    },
    OptSpec {
        short: Some('c'),
        long: "check",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "status",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "strict",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "warn",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "ignore-missing",
        takes_value: false,
    },
];

#[derive(Clone, Copy, PartialEq)]
pub enum Algo {
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
    Blake2b,
}

impl Algo {
    fn name(self) -> &'static str {
        match self {
            Algo::Md5 => "MD5",
            Algo::Sha1 => "SHA1",
            Algo::Blake2b => "BLAKE2b",
            Algo::Sha224 => "SHA224",
            Algo::Sha256 => "SHA256",
            Algo::Sha384 => "SHA384",
            Algo::Sha512 => "SHA512",
        }
    }

    fn digest(self, data: &[u8], bits: usize) -> Vec<u8> {
        match self {
            Algo::Md5 => md5(data).to_vec(),
            Algo::Sha1 => sha1(data).to_vec(),
            Algo::Blake2b => blake2b(data, bits / 8),
            Algo::Sha224 => sha224(data).to_vec(),
            Algo::Sha256 => sha256(data).to_vec(),
            Algo::Sha384 => sha384(data).to_vec(),
            Algo::Sha512 => sha512(data).to_vec(),
        }
    }

    fn default_bits(self) -> usize {
        match self {
            Algo::Md5 => 128,
            Algo::Sha1 => 160,
            Algo::Blake2b => 512,
            Algo::Sha224 => 224,
            Algo::Sha256 => 256,
            Algo::Sha384 => 384,
            Algo::Sha512 => 512,
        }
    }

    /// `DIGEST_TYPE_STRING`: the tag/warn algorithm name.
    fn tag(self) -> &'static str {
        self.name()
    }

    /// Hex digits per digest (`DIGEST_HEX_BYTES`); b2sum's is the 512-bit
    /// default — regular check lines override it by auto-length.
    fn hex_bytes(self) -> usize {
        match self {
            Algo::Md5 => 32,
            Algo::Sha1 => 40,
            Algo::Blake2b => 128,
            Algo::Sha224 => 56,
            Algo::Sha256 => 64,
            Algo::Sha384 => 96,
            Algo::Sha512 => 128,
        }
    }

    /// `MIN_DIGEST_LINE_LENGTH` (coreutils generated headers: hex + 2
    /// separator chars). BLAKE2's is sized for its smallest digest
    /// (2 hex digits + 2), probed: 4-char `b2sum -c` lines parse, 3-char
    /// cannot.
    fn min_line_len(self) -> usize {
        match self {
            Algo::Md5 => 34,
            Algo::Sha1 => 42,
            Algo::Blake2b => 4,
            Algo::Sha224 => 58,
            Algo::Sha256 => 66,
            Algo::Sha384 => 98,
            Algo::Sha512 => 130,
        }
    }
}

pub fn b2sum_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run(Algo::Blake2b, true, "b2sum", args, io, ctx)
}

pub fn sha224sum_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run(Algo::Sha224, false, "sha224sum", args, io, ctx)
}

pub fn sha384sum_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run(Algo::Sha384, false, "sha384sum", args, io, ctx)
}

pub fn md5sum_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run(Algo::Md5, false, "md5sum", args, io, ctx)
}

pub fn sha1sum_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run(Algo::Sha1, false, "sha1sum", args, io, ctx)
}

pub fn sha256sum_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run(Algo::Sha256, false, "sha256sum", args, io, ctx)
}

pub fn sha512sum_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    run(Algo::Sha512, false, "sha512sum", args, io, ctx)
}

/// Authors line of the GNU `--version` block (probed coreutils 9.4).
fn authors(prog: &str) -> &'static str {
    match prog {
        "b2sum" => "P\u{00e1}draig Brady and Samuel Neves",
        // sha224sum / sha384sum
        _ => "Ulrich Drepper, Scott Miller, and David Madore",
    }
}

/// The texinfo node of the `--help` footer: the sha2 family shares the
/// `sha2 utilities` node; b2sum/md5sum/sha1sum have their own (probed
/// coreutils 9.4 tails).
fn info_node(prog: &str) -> &'static str {
    match prog {
        "b2sum" => "b2sum invocation",
        "md5sum" => "md5sum invocation",
        "sha1sum" => "sha1sum invocation",
        _ => "sha2 utilities",
    }
}

// `--help` bodies verbatim from `env <cmd> --help` under WSL coreutils
// 9.4, minus the shared gnuhelp::footer tail (verified byte-for-byte by
// the strict gate rows b2a19/b2a23, s224a12/s224a19, s384a12/s384a19).

const B2SUM_HELP_BODY: &str = r#"Usage: b2sum [OPTION]... [FILE]...
Print or check BLAKE2b (512-bit) checksums.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
  -l, --length=BITS     digest length in bits; must not exceed the max for
                          the blake2 algorithm and must be a multiple of 8
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in RFC 7693.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

"#;

const SHA224_HELP_BODY: &str = r#"Usage: sha224sum [OPTION]... [FILE]...
Print or check SHA224 (224-bit) checksums.

With no FILE, or when FILE is -, read standard input.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in RFC 3874.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

"#;

const SHA384_HELP_BODY: &str = r#"Usage: sha384sum [OPTION]... [FILE]...
Print or check SHA384 (384-bit) checksums.

With no FILE, or when FILE is -, read standard input.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in FIPS-180-2.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

"#;

const MD5_HELP_BODY: &str = r#"Usage: md5sum [OPTION]... [FILE]...
Print or check MD5 (128-bit) checksums.

With no FILE, or when FILE is -, read standard input.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in RFC 1321.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

"#;

const SHA1_HELP_BODY: &str = r#"Usage: sha1sum [OPTION]... [FILE]...
Print or check SHA1 (160-bit) checksums.

With no FILE, or when FILE is -, read standard input.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in FIPS-180-1.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

"#;

const SHA256_HELP_BODY: &str = r#"Usage: sha256sum [OPTION]... [FILE]...
Print or check SHA256 (256-bit) checksums.

With no FILE, or when FILE is -, read standard input.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in FIPS-180-2.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

"#;

const SHA512_HELP_BODY: &str = r#"Usage: sha512sum [OPTION]... [FILE]...
Print or check SHA512 (512-bit) checksums.

With no FILE, or when FILE is -, read standard input.
  -b, --binary          read in binary mode
  -c, --check           read checksums from the FILEs and check them
      --tag             create a BSD-style checksum
  -t, --text            read in text mode (default)
  -z, --zero            end each output line with NUL, not newline,
                          and disable file name escaping

The following five options are useful only when verifying checksums:
      --ignore-missing  don't fail or report status for missing files
      --quiet           don't print OK for each successfully verified file
      --status          don't output anything, status code shows success
      --strict          exit non-zero for improperly formatted checksum lines
  -w, --warn            warn about improperly formatted checksum lines

      --help        display this help and exit
      --version     output version information and exit

The sums are computed as described in FIPS-180-2.
When checking, the input should be a former output of this program.
The default mode is to print a line with: checksum, a space,
a character indicating input mode ('*' for binary, ' ' for text
or where binary is insignificant), and name for each FILE.

Note: There is no difference between binary mode and text mode on GNU systems.

"#;

fn help_text(algo: Algo) -> &'static str {
    match algo {
        Algo::Blake2b => B2SUM_HELP_BODY,
        Algo::Md5 => MD5_HELP_BODY,
        Algo::Sha1 => SHA1_HELP_BODY,
        Algo::Sha224 => SHA224_HELP_BODY,
        Algo::Sha256 => SHA256_HELP_BODY,
        Algo::Sha384 => SHA384_HELP_BODY,
        Algo::Sha512 => SHA512_HELP_BODY,
    }
}

fn run(
    algo: Algo,
    allows_length: bool,
    prog: &str,
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
) -> CmdResult {
    let p = match argopt::parse(prog, args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    // GNU exits at the first --help/--version getopt_long encounters; the
    // ordered find reproduces that for `--version --help` (version wins).
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    help_text(algo),
                    gnuhelp::footer(prog, info_node(prog))
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version(prog, authors(prog))
                )?;
                0
            }
        });
    }
    // GNU digest.c parses -l with xdectoumax at its getopt position (the
    // GETOPT_LENGTH case), so an invalid length is diagnosed before
    // main()'s post-getopt option-combination checks and before any file
    // is opened; the 1.x body parsed it in build_config ahead of the combo
    // errors the same way (`b2sum --tag --check -l bogus` reports
    // `invalid length`, probed byte-equal on GNU/old/new).
    let mut bits = algo.default_bits();
    if allows_length {
        if let Some(raw) = p.value_of("length") {
            match parse_length(raw) {
                // GNU digest.c (post-getopt, BLAKE2 branch): a length of 0
                // is "unspecified" and falls back to the 512-bit default —
                // `b2sum -l 0 f` prints the same 512-bit hex as `-l 512`
                // with rc 0 (probed WSL coreutils 9.4). xdectoumax accepts
                // 0 at the option position (no error there); only the
                // multiple-of-8 check runs during getopt, the 0 -> default
                // fold and the >512 check run after it.
                Ok(0) => {}
                Ok(v) => bits = v,
                Err(kind) => {
                    // -l is b2sum-only (allows_length gates the parse), so
                    // these keys live under command.b2sum — no family match.
                    let _ = writeln!(
                        io.stderr,
                        "{prog}: {}",
                        tr!(
                            ctx,
                            "command.b2sum.error.invalid_length",
                            "invalid length: '{value}'",
                            value = raw
                        )
                    );
                    match kind {
                        LengthError::NotMultiple => {
                            let _ = writeln!(
                                io.stderr,
                                "{prog}: {}",
                                tr!(
                                    ctx,
                                    "command.b2sum.error.length_not_multiple",
                                    "length is not a multiple of 8"
                                )
                            );
                        }
                        LengthError::TooLong => {
                            let _ = writeln!(
                                io.stderr,
                                "{prog}: {}",
                                tr!(
                                    ctx,
                                    "command.b2sum.error.max_digest_length",
                                    "maximum digest length for '{algo}' is 512 bits",
                                    algo = algo.name()
                                )
                            );
                        }
                        LengthError::NotANumber => {}
                    }
                    return Ok(1);
                }
            }
        }
    }
    // -b / -t: last wins (GNU digest.c toggles binary_mode per getopt
    // occurrence); --tag overrides the mode marker entirely.
    // None = neither given (GNU's binary == -1).
    let mut mode_flag: Option<bool> = None;
    for f in &p.flags {
        match f.as_str() {
            "text" => mode_flag = Some(false),
            "binary" => mode_flag = Some(true),
            _ => {}
        }
    }
    let binary = mode_flag == Some(true);
    let tag = p.has("tag");
    let zero = p.has("zero");
    let check = p.has("check");
    let status = p.has("status");
    let quiet = p.has("quiet");
    let warn = p.has("warn");
    let strict = p.has("strict");
    let ignore_missing = p.has("ignore-missing");

    // GNU main() option-validation order (coreutils digest.c:1495-1586);
    // each violation is a usage error with status 1.
    if zero && check {
        return usage_fail(ctx, prog, &family::zero_with_check(ctx, prog), io);
    }
    if tag && check {
        return usage_fail(ctx, prog, &family::tag_with_check(ctx, prog), io);
    }
    if mode_flag.is_some() && check {
        return usage_fail(ctx, prog, &family::binary_text_with_check(ctx, prog), io);
    }
    for (set, opt) in [
        (ignore_missing, "--ignore-missing"),
        (status, "--status"),
        (warn, "--warn"),
        (quiet, "--quiet"),
        (strict, "--strict"),
    ] {
        if set && !check {
            return usage_fail(ctx, prog, &family::option_needs_check(ctx, prog, opt), io);
        }
    }

    let files: Vec<String> = if p.positionals.is_empty() {
        vec!["-".to_string()]
    } else {
        // Operands stay LITERAL (the b2sum_wildcard contract): GNU digest.c
        // receives shell-expanded operands and `digest '*.txt'` reports the
        // quotef-quoted ENOENT; the 1.x md5sum body glob-expanded, a GNU
        // deviation the rust2 port does not carry.
        p.positionals
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };

    if check {
        // The BSD-reversed latch is a GNU process-global shared across
        // operands of one invocation (digest.c `static int bsd_reversed`).
        let mut bsd_reversed: Option<bool> = None;
        let flags = CheckFlags {
            status,
            quiet,
            warn,
            strict,
            ignore_missing,
        };
        let mut ok = true;
        for file in &files {
            ok &= check_file(algo, prog, file, &flags, &mut bsd_reversed, io, ctx);
        }
        return Ok(if ok { 0 } else { 1 });
    }

    let term: &[u8] = if zero { b"\0" } else { b"\n" };
    let mut failed = false;
    let out = &mut *io.stdout;
    for file in &files {
        let data = if file == "-" {
            let mut buf = Vec::new();
            if std::io::copy(&mut io.stdin, &mut buf).is_err() {
                failed = true;
                continue;
            }
            buf
        } else {
            match open_operand(ctx, file) {
                Ok(mut f) => {
                    let mut buf = Vec::new();
                    if std::io::copy(&mut f, &mut buf).is_err() {
                        let _ =
                            writeln!(io.stderr, "{prog}: {}", family::read_error(ctx, prog, file));
                        failed = true;
                        continue;
                    }
                    buf
                }
                Err(e) => {
                    // GNU digest_file: a directory operand reports
                    // `%s: Is a directory` in hash mode (the read dies with
                    // EISDIR), every other open failure is
                    // `%s: <strerror>` with quotef quoting — including the
                    // empty name (`b2sum: '': No such file or directory`)
                    // and literal `*.txt` globs. Windows-native opens fail
                    // with EACCES/ERROR_INVALID_NAME, so the reason comes
                    // from the shared GNU recovery helper.
                    let reason = crate::fsutil::gnu_open_reason(ctx, file, &e, false);
                    let _ = writeln!(
                        io.stderr,
                        "{prog}: {}",
                        family::open_failed(ctx, prog, &quotef(file.as_bytes()), &reason)
                    );
                    failed = true;
                    continue;
                }
            }
        };
        let digest = hex(&algo.digest(&data, bits));
        if tag {
            // `term` already carries the newline (or NUL with -z)
            write!(
                out,
                "{} ({}) = {}{}",
                algo.name(),
                file,
                digest,
                String::from_utf8_lossy(term)
            )?;
        } else {
            let marker = if binary { " *" } else { "  " };
            out.write_all(digest.as_bytes())?;
            out.write_all(marker.as_bytes())?;
            out.write_all(file.as_bytes())?;
            out.write_all(term)?;
        }
    }
    Ok(if failed { 1 } else { 0 })
}

enum LengthError {
    NotANumber,
    NotMultiple,
    TooLong,
}

/// `-l` value validation (GNU digest.c: xdectoumax(0..) at the option
/// position, then the post-getopt BLAKE2 checks). 0 is VALID here: the
/// caller folds it onto the algorithm default. A leading `+` matches
/// xstrtoumax's number grammar.
fn parse_length(raw: &str) -> Result<usize, LengthError> {
    let s = raw.strip_prefix('+').unwrap_or(raw);
    let Ok(v) = s.parse::<usize>() else {
        return Err(LengthError::NotANumber);
    };
    if v > 512 {
        return Err(LengthError::TooLong);
    }
    if v != 0 && v % 8 != 0 {
        return Err(LengthError::NotMultiple);
    }
    Ok(v)
}

// ---------------------------------------------------------------------------
// --check machinery — port of coreutils 9.4 digest.c `digest_check`,
// `split_3`, `bsd_split_3`, `filename_unescape`, `valid_digits`,
// `hex_equal`, `print_filename`. Probed against WSL coreutils 9.4; see
// the module header for the confirmed contract.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct CheckFlags {
    status: bool,
    quiet: bool,
    warn: bool,
    strict: bool,
    ignore_missing: bool,
}

fn usage_fail(ctx: &Ctx, prog: &str, msg: &str, io: &mut Io) -> CmdResult {
    let _ = winux_core::usage_error(ctx, io, prog, msg);
    Ok(1)
}

fn is_white(b: u8) -> bool {
    b == b' ' || b == b'\t'
}

fn is_xdigit(b: u8) -> bool {
    b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || (b'A'..=b'F').contains(&b)
}

/// One parsed, properly formatted checksum line.
struct CheckLine {
    hex: Vec<u8>,
    hex_bytes: usize,
    name: Vec<u8>,
}

/// Split a checksum line into digest + name, mirroring `split_3`.
/// `bsd_reversed` carries the format latch across lines (None = unseen,
/// Some(true) = BSD-reversed seen, Some(false) = standard seen).
fn split_3(line: &[u8], algo: Algo, bsd_reversed: &mut Option<bool>) -> Option<CheckLine> {
    let is_b2 = algo == Algo::Blake2b;
    let mut i = 0usize;
    while i < line.len() && is_white(line[i]) {
        i += 1;
    }
    let mut escaped = false;
    if i < line.len() && line[i] == b'\\' {
        i += 1;
        escaped = true;
    }

    // BSD/tag format: TAG[ ... (name) = HEX]; the -N length suffix and
    // the auto-length below are BLAKE2-only in GNU (#if HASH_ALGO_BLAKE2).
    let tag = algo.tag().as_bytes();
    if line.len() >= i + tag.len() && &line[i..i + tag.len()] == tag {
        let mut j = i + tag.len();
        let mut hex_bytes = algo.hex_bytes();
        if is_b2 && j < line.len() && line[j] == b'-' {
            let start = j + 1;
            let mut k = start;
            while k < line.len() && line[k].is_ascii_digit() {
                k += 1;
            }
            if k == start {
                return None;
            }
            let bits = parse_dec(&line[start..k])?;
            if bits == 0 || bits > 512 || bits % 8 != 0 {
                return None;
            }
            hex_bytes = bits / 4;
            j = k;
        }
        if j < line.len() && line[j] == b' ' {
            j += 1;
        }
        if j >= line.len() || line[j] != b'(' {
            return None;
        }
        let (name, hex) = bsd_split(&line[j + 1..], hex_bytes, escaped)?;
        return Some(CheckLine {
            hex: hex.to_vec(),
            hex_bytes,
            name,
        });
    }

    // Regular format. Minimum length fast check (digest.c:843-848): the
    // +1 applies when another backslash follows the escape marker.
    let min_len = algo.min_line_len() + usize::from(i < line.len() && line[i] == b'\\');
    if line.len() - i < min_len {
        return None;
    }

    let digest_start = i;
    let mut hex_bytes = algo.hex_bytes();
    if is_b2 {
        // Auto-determine the digest length from the leading hex run
        // (digest.c:852-864): 2..=128 digits, even.
        let mut hb = 0usize;
        while digest_start + hb < line.len() && is_xdigit(line[digest_start + hb]) {
            hb += 1;
        }
        if hb < 2 || hb % 2 != 0 || hb > 128 {
            return None;
        }
        hex_bytes = hb;
    }

    let mut j = digest_start;
    while j < line.len() && !is_white(line[j]) {
        j += 1;
    }
    // The digest must be followed by at least one whitespace character.
    if j == line.len() {
        return None;
    }
    let hex = &line[digest_start..j];
    if hex.len() != hex_bytes || !hex.iter().all(|&b| is_xdigit(b)) {
        return None;
    }
    j += 1; // the whitespace consumed as the digest terminator

    // BSD-reversed detection (digest.c:885-902). The latch applies to
    // this and all following lines of the check file.
    let at_end = j >= line.len();
    if at_end || line.len() - j == 1 || !(line[j] == b' ' || line[j] == b'*') {
        if *bsd_reversed == Some(false) {
            return None;
        }
        *bsd_reversed = Some(true);
    } else if *bsd_reversed != Some(true) {
        *bsd_reversed = Some(false);
        j += 1; // consume the one-char ' '/'*' marker
    }

    let mut name = line[j..].to_vec();
    if escaped {
        name = filename_unescape(&name)?;
    }
    Some(CheckLine {
        hex: hex.to_vec(),
        hex_bytes,
        name,
    })
}

fn parse_dec(b: &[u8]) -> Option<usize> {
    let mut v: usize = 0;
    for &c in b {
        v = v.checked_mul(10)?.checked_add(usize::from(c - b'0'))?;
    }
    Some(v)
}

/// Port of `bsd_split_3`: `name) = HEX` with the name ending at the LAST
/// `)`; whitespace around `=` is skipped; the digest must be exactly
/// `hex_bytes` hex digits.
fn bsd_split(s: &[u8], hex_bytes: usize, escaped: bool) -> Option<(Vec<u8>, &[u8])> {
    if s.is_empty() {
        return None;
    }
    let mut i = s.len() - 1;
    while i > 0 && s[i] != b')' {
        i -= 1;
    }
    if s[i] != b')' {
        return None;
    }
    let mut name = s[..i].to_vec();
    if escaped {
        name = filename_unescape(&name)?;
    }
    let mut j = i + 1;
    while j < s.len() && is_white(s[j]) {
        j += 1;
    }
    if j >= s.len() || s[j] != b'=' {
        return None;
    }
    j += 1;
    while j < s.len() && is_white(s[j]) {
        j += 1;
    }
    let hex = &s[j..];
    if hex.len() != hex_bytes || !hex.iter().all(|&b| is_xdigit(b)) {
        return None;
    }
    Some((name, hex))
}

/// Port of `filename_unescape`: only `\\`, `\n`, `\r` may follow a
/// backslash; a trailing lone backslash or a NUL is invalid.
fn filename_unescape(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0usize;
    while i < b.len() {
        if b[i] == b'\\' {
            i += 1;
            if i == b.len() {
                return None;
            }
            match b[i] {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b'\\' => out.push(b'\\'),
                _ => return None,
            }
        } else if b[i] == 0 {
            return None;
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    Some(out)
}

/// Port of `hex_equal`: case-insensitive hex comparison.
fn hex_eq(computed_lower: &[u8], recorded: &[u8]) -> bool {
    computed_lower.len() == recorded.len()
        && computed_lower
            .iter()
            .zip(recorded.iter())
            .all(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase())
}

/// `problematic_chars`: the name needs `\`-prefixed escaping on output.
fn problematic(name: &[u8]) -> bool {
    name.contains(&b'\\') || name.contains(&b'\n') || name.contains(&b'\r')
}

/// Port of `print_filename` with the leading-`\` escape marker.
fn write_escaped<W: std::io::Write + ?Sized>(out: &mut W, name: &[u8]) -> std::io::Result<()> {
    if problematic(name) {
        out.write_all(b"\\")?;
    }
    for &b in name {
        match b {
            b'\\' => out.write_all(b"\\\\")?,
            b'\n' => out.write_all(b"\\n")?,
            b'\r' => out.write_all(b"\\r")?,
            b => out.write_all(&[b])?,
        }
    }
    Ok(())
}

/// Approximation of gnulib `quotef` for stderr diagnostics: quote with
/// `'...'` when the name is empty or contains characters outside the
/// common safe set. Delegates to the shared fsutil helper (the same rule
/// basenc quotes with).
pub(crate) fn quotef(name: &[u8]) -> String {
    crate::fsutil::quotef(&String::from_utf8_lossy(name))
}

// ---------------------------------------------------------------------------
// tr! message table. The whole family shares GNU digest.c's wording and tr!
// needs literal keys, so each command spells its own `command.<cmd>.*` key —
// the same per-command duplication fsutil's preserve-root refusal lines use
// (a locale catalog keeps each command's strings under its own namespace).
// The `prog:` prefix stays in code; only the inner message is keyed.
// ---------------------------------------------------------------------------
mod family {
    use winux_core::{tr, Ctx};

    pub fn zero_with_check(ctx: &Ctx, prog: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.zero_with_check",
                "the --zero option is not supported when verifying checksums"
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.zero_with_check",
                "the --zero option is not supported when verifying checksums"
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.zero_with_check",
                "the --zero option is not supported when verifying checksums"
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.zero_with_check",
                "the --zero option is not supported when verifying checksums"
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.zero_with_check",
                "the --zero option is not supported when verifying checksums"
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.zero_with_check",
                "the --zero option is not supported when verifying checksums"
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.zero_with_check",
                "the --zero option is not supported when verifying checksums"
            ),
        }
    }

    pub fn tag_with_check(ctx: &Ctx, prog: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.tag_with_check",
                "the --tag option is meaningless when verifying checksums"
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.tag_with_check",
                "the --tag option is meaningless when verifying checksums"
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.tag_with_check",
                "the --tag option is meaningless when verifying checksums"
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.tag_with_check",
                "the --tag option is meaningless when verifying checksums"
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.tag_with_check",
                "the --tag option is meaningless when verifying checksums"
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.tag_with_check",
                "the --tag option is meaningless when verifying checksums"
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.tag_with_check",
                "the --tag option is meaningless when verifying checksums"
            ),
        }
    }

    pub fn binary_text_with_check(ctx: &Ctx, prog: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.binary_text_with_check",
                "the --binary and --text options are meaningless when verifying checksums"
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.binary_text_with_check",
                "the --binary and --text options are meaningless when verifying checksums"
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.binary_text_with_check",
                "the --binary and --text options are meaningless when verifying checksums"
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.binary_text_with_check",
                "the --binary and --text options are meaningless when verifying checksums"
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.binary_text_with_check",
                "the --binary and --text options are meaningless when verifying checksums"
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.binary_text_with_check",
                "the --binary and --text options are meaningless when verifying checksums"
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.binary_text_with_check",
                "the --binary and --text options are meaningless when verifying checksums"
            ),
        }
    }

    pub fn option_needs_check(ctx: &Ctx, prog: &str, option: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.option_needs_check",
                "the {option} option is meaningful only when verifying checksums",
                option = option
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.option_needs_check",
                "the {option} option is meaningful only when verifying checksums",
                option = option
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.option_needs_check",
                "the {option} option is meaningful only when verifying checksums",
                option = option
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.option_needs_check",
                "the {option} option is meaningful only when verifying checksums",
                option = option
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.option_needs_check",
                "the {option} option is meaningful only when verifying checksums",
                option = option
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.option_needs_check",
                "the {option} option is meaningful only when verifying checksums",
                option = option
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.option_needs_check",
                "the {option} option is meaningful only when verifying checksums",
                option = option
            ),
        }
    }

    pub fn read_error(ctx: &Ctx, prog: &str, file: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.read_error",
                "{file}: read error",
                file = file
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.read_error",
                "{file}: read error",
                file = file
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.read_error",
                "{file}: read error",
                file = file
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.read_error",
                "{file}: read error",
                file = file
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.read_error",
                "{file}: read error",
                file = file
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.read_error",
                "{file}: read error",
                file = file
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.read_error",
                "{file}: read error",
                file = file
            ),
        }
    }

    pub fn open_failed(ctx: &Ctx, prog: &str, file: &str, reason: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.open_failed",
                "{file}: {reason}",
                file = file,
                reason = reason
            ),
        }
    }

    pub fn misformatted_line(ctx: &Ctx, prog: &str, file: &str, line: usize, algo: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.warning.misformatted_line",
                "{file}: {line}: improperly formatted {algo} checksum line",
                file = file,
                line = line,
                algo = algo
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.warning.misformatted_line",
                "{file}: {line}: improperly formatted {algo} checksum line",
                file = file,
                line = line,
                algo = algo
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.warning.misformatted_line",
                "{file}: {line}: improperly formatted {algo} checksum line",
                file = file,
                line = line,
                algo = algo
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.warning.misformatted_line",
                "{file}: {line}: improperly formatted {algo} checksum line",
                file = file,
                line = line,
                algo = algo
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.warning.misformatted_line",
                "{file}: {line}: improperly formatted {algo} checksum line",
                file = file,
                line = line,
                algo = algo
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.warning.misformatted_line",
                "{file}: {line}: improperly formatted {algo} checksum line",
                file = file,
                line = line,
                algo = algo
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.warning.misformatted_line",
                "{file}: {line}: improperly formatted {algo} checksum line",
                file = file,
                line = line,
                algo = algo
            ),
        }
    }

    pub fn no_proper_lines(ctx: &Ctx, prog: &str, file: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.no_proper_lines",
                "{file}: no properly formatted checksum lines found",
                file = file
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.no_proper_lines",
                "{file}: no properly formatted checksum lines found",
                file = file
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.no_proper_lines",
                "{file}: no properly formatted checksum lines found",
                file = file
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.no_proper_lines",
                "{file}: no properly formatted checksum lines found",
                file = file
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.no_proper_lines",
                "{file}: no properly formatted checksum lines found",
                file = file
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.no_proper_lines",
                "{file}: no properly formatted checksum lines found",
                file = file
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.no_proper_lines",
                "{file}: no properly formatted checksum lines found",
                file = file
            ),
        }
    }

    pub fn no_file_verified(ctx: &Ctx, prog: &str, file: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.error.no_file_verified",
                "{file}: no file was verified",
                file = file
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.error.no_file_verified",
                "{file}: no file was verified",
                file = file
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.error.no_file_verified",
                "{file}: no file was verified",
                file = file
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.error.no_file_verified",
                "{file}: no file was verified",
                file = file
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.error.no_file_verified",
                "{file}: no file was verified",
                file = file
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.error.no_file_verified",
                "{file}: no file was verified",
                file = file
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.error.no_file_verified",
                "{file}: no file was verified",
                file = file
            ),
        }
    }

    pub fn status_ok(ctx: &Ctx, prog: &str) -> String {
        match prog {
            "b2sum" => tr!(ctx, "command.b2sum.status.ok", ": OK"),
            "md5sum" => tr!(ctx, "command.md5sum.status.ok", ": OK"),
            "sha1sum" => tr!(ctx, "command.sha1sum.status.ok", ": OK"),
            "sha224sum" => tr!(ctx, "command.sha224sum.status.ok", ": OK"),
            "sha256sum" => tr!(ctx, "command.sha256sum.status.ok", ": OK"),
            "sha384sum" => tr!(ctx, "command.sha384sum.status.ok", ": OK"),
            _ => tr!(ctx, "command.sha512sum.status.ok", ": OK"),
        }
    }

    pub fn status_failed(ctx: &Ctx, prog: &str) -> String {
        match prog {
            "b2sum" => tr!(ctx, "command.b2sum.status.failed", ": FAILED"),
            "md5sum" => tr!(ctx, "command.md5sum.status.failed", ": FAILED"),
            "sha1sum" => tr!(ctx, "command.sha1sum.status.failed", ": FAILED"),
            "sha224sum" => tr!(ctx, "command.sha224sum.status.failed", ": FAILED"),
            "sha256sum" => tr!(ctx, "command.sha256sum.status.failed", ": FAILED"),
            "sha384sum" => tr!(ctx, "command.sha384sum.status.failed", ": FAILED"),
            _ => tr!(ctx, "command.sha512sum.status.failed", ": FAILED"),
        }
    }

    pub fn status_failed_open_read(ctx: &Ctx, prog: &str) -> String {
        match prog {
            "b2sum" => tr!(
                ctx,
                "command.b2sum.status.failed_open_read",
                ": FAILED open or read"
            ),
            "md5sum" => tr!(
                ctx,
                "command.md5sum.status.failed_open_read",
                ": FAILED open or read"
            ),
            "sha1sum" => tr!(
                ctx,
                "command.sha1sum.status.failed_open_read",
                ": FAILED open or read"
            ),
            "sha224sum" => tr!(
                ctx,
                "command.sha224sum.status.failed_open_read",
                ": FAILED open or read"
            ),
            "sha256sum" => tr!(
                ctx,
                "command.sha256sum.status.failed_open_read",
                ": FAILED open or read"
            ),
            "sha384sum" => tr!(
                ctx,
                "command.sha384sum.status.failed_open_read",
                ": FAILED open or read"
            ),
            _ => tr!(
                ctx,
                "command.sha512sum.status.failed_open_read",
                ": FAILED open or read"
            ),
        }
    }

    pub fn misformatted_count(ctx: &Ctx, prog: &str, count: u64) -> String {
        if count == 1 {
            match prog {
                "b2sum" => tr!(
                    ctx,
                    "command.b2sum.warning.misformatted_one",
                    "WARNING: {count} line is improperly formatted",
                    count = count
                ),
                "md5sum" => tr!(
                    ctx,
                    "command.md5sum.warning.misformatted_one",
                    "WARNING: {count} line is improperly formatted",
                    count = count
                ),
                "sha1sum" => tr!(
                    ctx,
                    "command.sha1sum.warning.misformatted_one",
                    "WARNING: {count} line is improperly formatted",
                    count = count
                ),
                "sha224sum" => tr!(
                    ctx,
                    "command.sha224sum.warning.misformatted_one",
                    "WARNING: {count} line is improperly formatted",
                    count = count
                ),
                "sha256sum" => tr!(
                    ctx,
                    "command.sha256sum.warning.misformatted_one",
                    "WARNING: {count} line is improperly formatted",
                    count = count
                ),
                "sha384sum" => tr!(
                    ctx,
                    "command.sha384sum.warning.misformatted_one",
                    "WARNING: {count} line is improperly formatted",
                    count = count
                ),
                _ => tr!(
                    ctx,
                    "command.sha512sum.warning.misformatted_one",
                    "WARNING: {count} line is improperly formatted",
                    count = count
                ),
            }
        } else {
            match prog {
                "b2sum" => tr!(
                    ctx,
                    "command.b2sum.warning.misformatted_other",
                    "WARNING: {count} lines are improperly formatted",
                    count = count
                ),
                "md5sum" => tr!(
                    ctx,
                    "command.md5sum.warning.misformatted_other",
                    "WARNING: {count} lines are improperly formatted",
                    count = count
                ),
                "sha1sum" => tr!(
                    ctx,
                    "command.sha1sum.warning.misformatted_other",
                    "WARNING: {count} lines are improperly formatted",
                    count = count
                ),
                "sha224sum" => tr!(
                    ctx,
                    "command.sha224sum.warning.misformatted_other",
                    "WARNING: {count} lines are improperly formatted",
                    count = count
                ),
                "sha256sum" => tr!(
                    ctx,
                    "command.sha256sum.warning.misformatted_other",
                    "WARNING: {count} lines are improperly formatted",
                    count = count
                ),
                "sha384sum" => tr!(
                    ctx,
                    "command.sha384sum.warning.misformatted_other",
                    "WARNING: {count} lines are improperly formatted",
                    count = count
                ),
                _ => tr!(
                    ctx,
                    "command.sha512sum.warning.misformatted_other",
                    "WARNING: {count} lines are improperly formatted",
                    count = count
                ),
            }
        }
    }

    pub fn unreadable_count(ctx: &Ctx, prog: &str, count: u64) -> String {
        if count == 1 {
            match prog {
                "b2sum" => tr!(
                    ctx,
                    "command.b2sum.warning.unreadable_one",
                    "WARNING: {count} listed file could not be read",
                    count = count
                ),
                "md5sum" => tr!(
                    ctx,
                    "command.md5sum.warning.unreadable_one",
                    "WARNING: {count} listed file could not be read",
                    count = count
                ),
                "sha1sum" => tr!(
                    ctx,
                    "command.sha1sum.warning.unreadable_one",
                    "WARNING: {count} listed file could not be read",
                    count = count
                ),
                "sha224sum" => tr!(
                    ctx,
                    "command.sha224sum.warning.unreadable_one",
                    "WARNING: {count} listed file could not be read",
                    count = count
                ),
                "sha256sum" => tr!(
                    ctx,
                    "command.sha256sum.warning.unreadable_one",
                    "WARNING: {count} listed file could not be read",
                    count = count
                ),
                "sha384sum" => tr!(
                    ctx,
                    "command.sha384sum.warning.unreadable_one",
                    "WARNING: {count} listed file could not be read",
                    count = count
                ),
                _ => tr!(
                    ctx,
                    "command.sha512sum.warning.unreadable_one",
                    "WARNING: {count} listed file could not be read",
                    count = count
                ),
            }
        } else {
            match prog {
                "b2sum" => tr!(
                    ctx,
                    "command.b2sum.warning.unreadable_other",
                    "WARNING: {count} listed files could not be read",
                    count = count
                ),
                "md5sum" => tr!(
                    ctx,
                    "command.md5sum.warning.unreadable_other",
                    "WARNING: {count} listed files could not be read",
                    count = count
                ),
                "sha1sum" => tr!(
                    ctx,
                    "command.sha1sum.warning.unreadable_other",
                    "WARNING: {count} listed files could not be read",
                    count = count
                ),
                "sha224sum" => tr!(
                    ctx,
                    "command.sha224sum.warning.unreadable_other",
                    "WARNING: {count} listed files could not be read",
                    count = count
                ),
                "sha256sum" => tr!(
                    ctx,
                    "command.sha256sum.warning.unreadable_other",
                    "WARNING: {count} listed files could not be read",
                    count = count
                ),
                "sha384sum" => tr!(
                    ctx,
                    "command.sha384sum.warning.unreadable_other",
                    "WARNING: {count} listed files could not be read",
                    count = count
                ),
                _ => tr!(
                    ctx,
                    "command.sha512sum.warning.unreadable_other",
                    "WARNING: {count} listed files could not be read",
                    count = count
                ),
            }
        }
    }

    pub fn mismatch_count(ctx: &Ctx, prog: &str, count: u64) -> String {
        if count == 1 {
            match prog {
                "b2sum" => tr!(
                    ctx,
                    "command.b2sum.warning.mismatch_one",
                    "WARNING: {count} computed checksum did NOT match",
                    count = count
                ),
                "md5sum" => tr!(
                    ctx,
                    "command.md5sum.warning.mismatch_one",
                    "WARNING: {count} computed checksum did NOT match",
                    count = count
                ),
                "sha1sum" => tr!(
                    ctx,
                    "command.sha1sum.warning.mismatch_one",
                    "WARNING: {count} computed checksum did NOT match",
                    count = count
                ),
                "sha224sum" => tr!(
                    ctx,
                    "command.sha224sum.warning.mismatch_one",
                    "WARNING: {count} computed checksum did NOT match",
                    count = count
                ),
                "sha256sum" => tr!(
                    ctx,
                    "command.sha256sum.warning.mismatch_one",
                    "WARNING: {count} computed checksum did NOT match",
                    count = count
                ),
                "sha384sum" => tr!(
                    ctx,
                    "command.sha384sum.warning.mismatch_one",
                    "WARNING: {count} computed checksum did NOT match",
                    count = count
                ),
                _ => tr!(
                    ctx,
                    "command.sha512sum.warning.mismatch_one",
                    "WARNING: {count} computed checksum did NOT match",
                    count = count
                ),
            }
        } else {
            match prog {
                "b2sum" => tr!(
                    ctx,
                    "command.b2sum.warning.mismatch_other",
                    "WARNING: {count} computed checksums did NOT match",
                    count = count
                ),
                "md5sum" => tr!(
                    ctx,
                    "command.md5sum.warning.mismatch_other",
                    "WARNING: {count} computed checksums did NOT match",
                    count = count
                ),
                "sha1sum" => tr!(
                    ctx,
                    "command.sha1sum.warning.mismatch_other",
                    "WARNING: {count} computed checksums did NOT match",
                    count = count
                ),
                "sha224sum" => tr!(
                    ctx,
                    "command.sha224sum.warning.mismatch_other",
                    "WARNING: {count} computed checksums did NOT match",
                    count = count
                ),
                "sha256sum" => tr!(
                    ctx,
                    "command.sha256sum.warning.mismatch_other",
                    "WARNING: {count} computed checksums did NOT match",
                    count = count
                ),
                "sha384sum" => tr!(
                    ctx,
                    "command.sha384sum.warning.mismatch_other",
                    "WARNING: {count} computed checksums did NOT match",
                    count = count
                ),
                _ => tr!(
                    ctx,
                    "command.sha512sum.warning.mismatch_other",
                    "WARNING: {count} computed checksums did NOT match",
                    count = count
                ),
            }
        }
    }
}

/// GNU reason text for a failed target open. On Windows a directory open
/// fails outright, so recover GNU's "Is a directory" via a metadata check
/// (same approach as the print path above).
fn target_open_reason(e: &std::io::Error, name: &str, ctx: &Ctx) -> String {
    let is_dir = std::fs::metadata(resolve(ctx, name))
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if is_dir {
        "Is a directory".to_string()
    } else {
        crate::fsutil::reason(e).to_string()
    }
}

/// Open a file operand for reading. A `!<fifo>` marker rendezvous through
/// the #1038 named-pipe bridge (the paste.rs precedent; the 1.x
/// file_io::open_binary_file branch the wave5 mkfifo cross-checks pin — a
/// plain open would read the marker's 7 bytes and strand the writer),
/// everything else is a plain open.
fn open_operand(ctx: &Ctx, name: &str) -> std::io::Result<Box<dyn std::io::Read>> {
    crate::fsutil::open_read_operand(ctx, name)
}

/// Read one check file (operand, `-` = stdin) and verify each of its
/// lines; returns the `digest_check` success value.
fn check_file(
    algo: Algo,
    prog: &str,
    operand: &str,
    flags: &CheckFlags,
    bsd_reversed: &mut Option<bool>,
    io: &mut Io,
    ctx: &Ctx,
) -> bool {
    let is_stdin = operand == "-";
    let display: &str = if is_stdin { "standard input" } else { operand };

    let data: Vec<u8> = if is_stdin {
        let mut buf = Vec::new();
        match std::io::copy(&mut io.stdin, &mut buf) {
            Ok(_) => buf,
            Err(_) => {
                let _ = writeln!(
                    io.stderr,
                    "{prog}: {}",
                    family::read_error(ctx, prog, display)
                );
                return false;
            }
        }
    } else {
        match open_operand(ctx, operand) {
            Ok(mut f) => {
                let mut buf = Vec::new();
                match std::io::copy(&mut f, &mut buf) {
                    Ok(_) => buf,
                    Err(_) => {
                        let _ = writeln!(
                            io.stderr,
                            "{prog}: {}",
                            family::read_error(ctx, prog, operand)
                        );
                        return false;
                    }
                }
            }
            Err(e) => {
                // GNU digest_check reads the checkfile with getline: a
                // directory "opens" on Linux and dies at read time, which
                // reports the shared `%s: read error` site (probed
                // byte-identical on WSL 9.4 + MSYS). Windows-native opens
                // fail outright, so recover the read-error shape via a
                // metadata check like target_open_reason does.
                let is_dir = std::fs::metadata(resolve(ctx, operand))
                    .map(|m| m.is_dir())
                    .unwrap_or(false);
                let reason = if is_dir {
                    "read error".to_string()
                } else {
                    crate::fsutil::gnu_open_reason(ctx, operand, &e, false)
                };
                let _ = writeln!(
                    io.stderr,
                    "{prog}: {}",
                    family::open_failed(ctx, prog, &quotef(operand.as_bytes()), &reason)
                );
                return false;
            }
        }
    };

    // getline-shaped lines: split on '\n', dropping only the phantom
    // segment after a final newline.
    let mut lines: Vec<&[u8]> = data.split(|&b| b == b'\n').collect();
    if data.is_empty() || data.last() == Some(&b'\n') {
        lines.pop();
    }

    let mut misformatted: u64 = 0;
    let mut mismatched: u64 = 0;
    let mut open_fail: u64 = 0;
    let mut any_proper = false;
    let mut matched_any = false;

    for (idx, raw) in lines.iter().enumerate() {
        let line_number = idx + 1;
        // Remove any trailing carriage return (CRLF tolerated), skip
        // comments and empty lines (digest.c:1184-1196).
        let mut line: &[u8] = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() {
            continue;
        }
        if line[0] == b'#' {
            continue;
        }
        // Truncate at an embedded NUL: C's in-buffer terminator makes all
        // later scans stop there.
        if let Some(p) = line.iter().position(|&b| b == 0) {
            line = &line[..p];
        }

        match split_3(line, algo, bsd_reversed) {
            // A line naming "-" is improper when checking stdin itself
            // (digest.c:1200-1201), preventing a self-referential loop.
            Some(cl) if is_stdin && cl.name == b"-" => {
                misformatted += 1;
                if flags.warn {
                    let _ = writeln!(
                        io.stderr,
                        "{prog}: {}",
                        family::misformatted_line(
                            ctx,
                            prog,
                            &quotef(display.as_bytes()),
                            line_number,
                            algo.tag()
                        )
                    );
                }
            }
            Some(cl) => {
                any_proper = true;
                let name = String::from_utf8_lossy(&cl.name).into_owned();
                let bits = cl.hex_bytes * 4;
                let read = if name == "-" {
                    let mut buf = Vec::new();
                    std::io::copy(&mut io.stdin, &mut buf).map(|_| buf)
                } else {
                    std::fs::read(resolve(ctx, &name))
                };
                match read {
                    // --ignore-missing: ENOENT targets are skipped silently
                    // (digest_file returns success with missing=true).
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound && flags.ignore_missing => {}
                    Err(e) => {
                        open_fail += 1;
                        let reason = target_open_reason(&e, &name, ctx);
                        let _ = writeln!(
                            io.stderr,
                            "{prog}: {}",
                            family::open_failed(ctx, prog, &quotef(&cl.name), &reason)
                        );
                        if !flags.status {
                            let _ = write_escaped(io.stdout, &cl.name);
                            let _ = writeln!(
                                io.stdout,
                                "{}",
                                family::status_failed_open_read(ctx, prog)
                            );
                        }
                    }
                    Ok(content) => {
                        let digest = hex(&algo.digest(&content, bits));
                        let m = hex_eq(digest.as_bytes(), &cl.hex);
                        if m {
                            matched_any = true;
                        } else {
                            mismatched += 1;
                        }
                        if !flags.status {
                            if !m || !flags.quiet {
                                let _ = write_escaped(io.stdout, &cl.name);
                            }
                            if !m {
                                let _ = writeln!(io.stdout, "{}", family::status_failed(ctx, prog));
                            } else if !flags.quiet {
                                let _ = writeln!(io.stdout, "{}", family::status_ok(ctx, prog));
                            }
                        }
                    }
                }
            }
            None => {
                misformatted += 1;
                if flags.warn {
                    let _ = writeln!(
                        io.stderr,
                        "{prog}: {}",
                        family::misformatted_line(
                            ctx,
                            prog,
                            &quotef(display.as_bytes()),
                            line_number,
                            algo.tag()
                        )
                    );
                }
            }
        }
    }

    if !any_proper {
        let _ = writeln!(
            io.stderr,
            "{prog}: {}",
            family::no_proper_lines(ctx, prog, &quotef(display.as_bytes()))
        );
        return false;
    }
    if !flags.status {
        if misformatted > 0 {
            let _ = writeln!(
                io.stderr,
                "{prog}: {}",
                family::misformatted_count(ctx, prog, misformatted)
            );
        }
        if open_fail > 0 {
            let _ = writeln!(
                io.stderr,
                "{prog}: {}",
                family::unreadable_count(ctx, prog, open_fail)
            );
        }
        if mismatched > 0 {
            let _ = writeln!(
                io.stderr,
                "{prog}: {}",
                family::mismatch_count(ctx, prog, mismatched)
            );
        }
        if flags.ignore_missing && !matched_any {
            let _ = writeln!(
                io.stderr,
                "{prog}: {}",
                family::no_file_verified(ctx, prog, &quotef(display.as_bytes()))
            );
        }
    }

    any_proper
        && matched_any
        && mismatched == 0
        && open_fail == 0
        && (!flags.strict || misformatted == 0)
}

#[cfg(test)]
mod tests;
