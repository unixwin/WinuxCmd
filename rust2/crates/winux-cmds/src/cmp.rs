//! `cmp` — compare two files byte by byte (GNU diffutils semantics).
//!
//! Diagnostics go through the `tr!` seam so a locale catalog reaches them
//! (`command.cmp.*` keys, English fallbacks byte-identical to diffutils
//! 3.10 as probed under WSL). The stdout comparison report ("differ: ...")
//! deliberately stays a literal: it is the gated output format, its own
//! wording is locale-dependent in GNU (`hard_locale (LC_CTYPE)` picks
//! "byte" over "char"), and the gate compares those bytes.

use std::ffi::OsString;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::argopt::{self, OptSpec};
use crate::fsutil::resolve;
use crate::gnuhelp;
use crate::messages;
use winux_core::{tr, CmdResult, Ctx, Io, TryHelpFamily};

const RC_TROUBLE: u32 = 2;

/// cmp is a **diffutils** program: its usage diagnostics (and the `-h`
/// rejection) end with the family-prefixed `<prog>: Try '<prog> --help' …`
/// line, unlike coreutils/findutils/util-linux. The rule itself lives in
/// `winux_core::TryHelpFamily` so the future `diff`/`diff3`/`sdiff` ports
/// pick the same family without a second copy.
const TRY_HELP: TryHelpFamily = TryHelpFamily::Prefixed;

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "print-bytes",
        takes_value: false,
    },
    // diffutils' getopt_long table carries `print-chars` as a HIDDEN alias of
    // -c (cmp.c: {"print-chars", no_argument, 0, 'c'}), so `--print-chars`
    // works while `--help` never mentions it. Registering the name also makes
    // `--print` genuinely ambiguous between `--print-bytes` and
    // `--print-chars`, which is what diffutils 3.10 reports (probed 2026-12-06:
    // `cmp --print` -> "option '--print' is ambiguous; possibilities:
    // '--print-bytes' '--print-chars'", rc 2). Without the name the port
    // said "unrecognized option '--print-chars'" and silently resolved
    // `--print` to print-bytes.
    OptSpec {
        short: Some('c'),
        long: "print-chars",
        takes_value: false,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore-initial",
        takes_value: true,
    },
    OptSpec {
        short: Some('l'),
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: Some('n'),
        long: "bytes",
        takes_value: true,
    },
    OptSpec {
        short: Some('s'),
        long: "quiet",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "silent",
        takes_value: false,
    },
    // diffutils cmp's optstring is "bci:ln:sv": `-v` is --version, which the
    // shared parser only reaches as `--version` unless a spec claims the
    // letter. Registering it keeps `cmp -v` printing the version block
    // (a script that passes -v expects a version string; probed 3.10).
    OptSpec {
        short: Some('v'),
        long: "version",
        takes_value: false,
    },
    // ...and the same optstring has no `-h`: getopt_long rejects a bare -h
    // with "invalid option -- 'h'", which the argopt default would otherwise
    // hijack into --help. The marker puts the rejection back in argv order.
    argopt::H_REJECT_SPEC,
];

const CMP_HELP_BODY: &str = "\
Usage: cmp [OPTION]... FILE1 [FILE2 [SKIP1 [SKIP2]]]
Compare two files byte by byte.

The optional SKIP1 and SKIP2 specify the number of bytes to skip
at the beginning of each file (zero by default).

Mandatory arguments to long options are mandatory for short options too.
  -b, --print-bytes          print differing bytes
  -i, --ignore-initial=SKIP         skip first SKIP bytes of both inputs
  -i, --ignore-initial=SKIP1:SKIP2  skip first SKIP1 bytes of FILE1 and
                                      first SKIP2 bytes of FILE2
  -l, --verbose              output byte numbers and differing byte values
  -n, --bytes=LIMIT          compare at most LIMIT bytes
  -s, --quiet, --silent      suppress all normal output
      --help                 display this help and exit
  -v, --version              output version information and exit

SKIP values may be followed by the following multiplicative suffixes:
kB 1000, K 1024, MB 1,000,000, M 1,048,576,
GB 1,000,000,000, G 1,073,741,824, and so on for T, P, E, Z, Y.

If a FILE is '-' or missing, read standard input.
Exit status is 0 if inputs are the same, 1 if different, 2 if trouble.

";

fn parse_unsigned_with_base(text: &str) -> Option<u64> {
    if text.is_empty() {
        return None;
    }
    let (base, digits) = if let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        (16u32, rest)
    } else if text.len() > 1 && text.starts_with('0') {
        (8u32, &text[1..])
    } else {
        (10u32, text)
    };
    if digits.is_empty() {
        return None;
    }
    u64::from_str_radix(digits, base).ok()
}

fn parse_byte_count(raw: &str) -> Option<u64> {
    let text = raw.trim_start();
    if text.is_empty() {
        return None;
    }
    let suffixes: &[(&str, u64)] = &[
        ("KiB", 1024),
        ("MiB", 1024 * 1024),
        ("GiB", 1024 * 1024 * 1024),
        ("TiB", 1024u64.pow(4)),
        ("PiB", 1024u64.pow(5)),
        ("EiB", 1024u64.pow(6)),
        ("kB", 1000),
        ("KB", 1000),
        ("MB", 1000 * 1000),
        ("GB", 1000 * 1000 * 1000),
        ("TB", 1000u64.pow(4)),
        ("PB", 1000u64.pow(5)),
        ("EB", 1000u64.pow(6)),
        ("K", 1024),
        ("k", 1024),
        ("M", 1024 * 1024),
        ("G", 1024 * 1024 * 1024),
        ("T", 1024u64.pow(4)),
        ("P", 1024u64.pow(5)),
        ("E", 1024u64.pow(6)),
    ];
    for &(sfx, mult) in suffixes {
        if text.len() > sfx.len() && text.ends_with(sfx) {
            let num = &text[..text.len() - sfx.len()];
            let v = parse_unsigned_with_base(num)?;
            return v.checked_mul(mult);
        }
    }
    parse_unsigned_with_base(text)
}

fn byte_glyph(c: u8) -> String {
    if c >= 0x80 {
        return format!("M-{}", byte_glyph(c - 0x80));
    }
    if c == 0x7f {
        return "^?".to_string();
    }
    if c < 0x20 {
        return format!("^{}", (c + 0x40) as char);
    }
    (c as char).to_string()
}

/// `cmp: invalid --ignore-initial value '<value>'` — one key for both the
/// option form and the SKIP1/SKIP2 positionals (diffutils spells it the
/// same way in every branch).
fn invalid_ignore_initial(ctx: &Ctx, io: &mut Io, value: &str) -> std::io::Result<()> {
    let msg = tr!(
        ctx,
        "command.cmp.error.invalid_ignore_initial",
        "invalid --ignore-initial value '{value}'",
        value = value
    );
    winux_core::usage_error_in(ctx, io, "cmp", &msg, TRY_HELP)
}

/// The plain (`differ: …`) report. `-b` always speaks of "byte" because it
/// goes on to print the byte values; without `-b` diffutils picks "byte"
/// over "char" on `hard_locale (LC_CTYPE)` (cmp.c), so the caller passes the
/// unit in. The number is the 1-based BYTE offset in every mode - the locale
/// only changes the noun (probed diffutils 3.10: C says "char N", C.UTF-8
/// says "byte N", both with the same N).
fn print_diff(
    io: &mut Io,
    verbose: bool,
    print_bytes: bool,
    unit: &str,
    file1: &str,
    file2: &str,
    pos: u64,
    line: u64,
    c1: u8,
    c2: u8,
    offset_width: usize,
) -> std::io::Result<()> {
    if verbose {
        if print_bytes {
            let g1 = byte_glyph(c1);
            let g2 = byte_glyph(c2);
            writeln!(io.stdout, "{pos:>offset_width$} {c1:3o} {g1:<4} {c2:3o} {g2}")
        } else {
            writeln!(io.stdout, "{pos:>offset_width$} {c1:3o} {c2:3o}")
        }
    } else {
        let noun = if print_bytes { "byte" } else { unit };
        if print_bytes {
            let g1 = byte_glyph(c1);
            let g2 = byte_glyph(c2);
            writeln!(
                io.stdout,
                "{file1} {file2} differ: {noun} {pos}, line {line} is {c1:3o} {g1} {c2:3o} {g2}"
            )
        } else {
            writeln!(io.stdout, "{file1} {file2} differ: {noun} {pos}, line {line}")
        }
    }
}

fn open_error_reason(err: &std::io::Error, path: &Path) -> &'static str {
    if std::fs::metadata(path).is_ok_and(|m| m.is_dir()) {
        "Is a directory"
    } else if err.kind() == std::io::ErrorKind::PermissionDenied {
        "Permission denied"
    } else {
        "No such file or directory"
    }
}

/// `cmp: EOF on <name> ...` — the four shapes diffutils' cmp.c picks from
/// (the compared-byte count and the newline-derived line are already
/// resolved by the caller).
fn eof_message(ctx: &Ctx, file: &str, compared: u64, line: Option<u64>, is_empty: bool) -> String {
    if is_empty {
        return tr!(
            ctx,
            "command.cmp.error.eof_empty",
            "EOF on {file} which is empty",
            file = file
        );
    }
    match line {
        None => tr!(
            ctx,
            "command.cmp.error.eof_after_byte",
            "EOF on {file} after byte {byte}",
            file = file,
            byte = compared
        ),
        Some(line) => tr!(
            ctx,
            "command.cmp.error.eof_after_byte_line",
            "EOF on {file} after byte {byte}, line {line}",
            file = file,
            byte = compared,
            line = line
        ),
    }
}

enum InputSource {
    Stdin,
    File(std::fs::File, Option<u64>),
}

fn read_exact_up_to(src: &mut InputSource, io: &mut Io, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0usize;
    while total < buf.len() {
        let n = match src {
            InputSource::Stdin => io.stdin.read(&mut buf[total..])?,
            InputSource::File(f, _) => f.read(&mut buf[total..])?,
        };
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

fn skip_bytes(src: &mut InputSource, io: &mut Io, skip: u64) -> std::io::Result<()> {
    if skip == 0 {
        return Ok(());
    }
    match src {
        InputSource::File(f, _) => {
            f.seek(SeekFrom::Start(skip))?;
            Ok(())
        }
        InputSource::Stdin => {
            let mut rem = skip;
            let mut scratch = [0u8; 65536];
            while rem > 0 {
                let want = (rem as usize).min(scratch.len());
                let n = io.stdin.read(&mut scratch[..want])?;
                if n == 0 {
                    break;
                }
                rem -= n as u64;
            }
            Ok(())
        }
    }
}

pub fn cmp_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse_family("cmp", args, OPTS, io, ctx, RC_TROUBLE, TRY_HELP) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(status) = argopt::rejected_short_h_in(ctx, io, "cmp", &p, RC_TROUBLE, TRY_HELP) {
        return Ok(status);
    }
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
                    CMP_HELP_BODY,
                    gnuhelp::diffutils_footer()
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::diffutils_version("cmp", "Torbj\u{f6}rn Granlund and David MacKenzie")
                )?;
                0
            }
        });
    }

    let mut cmp_type = 0u8; // 1 = -l, 2 = -s
    let mut verbose = false;
    let mut quiet = false;
    let mut print_bytes = false;
    let mut skip1: u64 = 0;
    let mut skip2: u64 = 0;
    let mut max_bytes: Option<u64> = None;
    // The plain report's noun for "the Nth byte": "byte" on a hard LC_CTYPE,
    // "char" under C/POSIX (diffutils 3.10's hard_locale check). `-b` ignores
    // this and always says "byte" because it prints the values themselves.
    let unit = if crate::fsutil::hard_locale(ctx) {
        "byte"
    } else {
        "char"
    };

    for ev in &p.events {
        match ev.key.as_str() {
            "verbose" => {
                if cmp_type == 2 {
                    let msg = tr!(
                        ctx,
                        "command.cmp.error.incompatible_l_s",
                        "options -l and -s are incompatible"
                    );
                    let _ = winux_core::usage_error_in(ctx, io, "cmp", &msg, TRY_HELP);
                    return Ok(RC_TROUBLE);
                }
                cmp_type = 1;
                verbose = true;
            }
            "quiet" | "silent" => {
                if cmp_type == 1 {
                    let msg = tr!(
                        ctx,
                        "command.cmp.error.incompatible_l_s",
                        "options -l and -s are incompatible"
                    );
                    let _ = winux_core::usage_error_in(ctx, io, "cmp", &msg, TRY_HELP);
                    return Ok(RC_TROUBLE);
                }
                cmp_type = 2;
                quiet = true;
            }
            "print-bytes" | "print-chars" => {
                print_bytes = true;
            }
            "ignore-initial" => {
                let Some(val) = ev.value.as_deref() else { continue };
                if let Some((a, b)) = val.split_once(':') {
                    let Some(s1) = parse_byte_count(a) else {
                        let _ = invalid_ignore_initial(ctx, io, val);
                        return Ok(RC_TROUBLE);
                    };
                    let Some(s2) = parse_byte_count(b) else {
                        let _ = invalid_ignore_initial(ctx, io, b);
                        return Ok(RC_TROUBLE);
                    };
                    skip1 = skip1.max(s1);
                    skip2 = skip2.max(s2);
                } else {
                    let Some(s1) = parse_byte_count(val) else {
                        let _ = invalid_ignore_initial(ctx, io, val);
                        return Ok(RC_TROUBLE);
                    };
                    skip1 = skip1.max(s1);
                    skip2 = skip2.max(skip1);
                }
            }
            "bytes" => {
                let Some(val) = ev.value.as_deref() else { continue };
                let Some(limit) = parse_byte_count(val) else {
                    let msg = tr!(
                        ctx,
                        "command.cmp.error.invalid_bytes",
                        "invalid --bytes value '{value}'",
                        value = val
                    );
                    let _ = winux_core::usage_error_in(ctx, io, "cmp", &msg, TRY_HELP);
                    return Ok(RC_TROUBLE);
                };
                max_bytes = Some(match max_bytes {
                    Some(prev) => prev.min(limit),
                    None => limit,
                });
            }
            _ => {}
        }
    }

    if p.positionals.is_empty() {
        let last = args
            .last()
            .map(|a| a.to_string_lossy().into_owned())
            .unwrap_or_else(|| "cmp".to_string());
        let msg = messages::missing_after(ctx, &last);
        let _ = winux_core::usage_error_in(ctx, io, "cmp", &msg, TRY_HELP);
        return Ok(RC_TROUBLE);
    }

    if p.positionals.len() >= 3 {
        let s = p.positionals[2].to_string_lossy();
        let Some(v) = parse_byte_count(&s) else {
            let _ = invalid_ignore_initial(ctx, io, &s);
            return Ok(RC_TROUBLE);
        };
        skip1 = skip1.max(v);
    }
    if p.positionals.len() >= 4 {
        let s = p.positionals[3].to_string_lossy();
        let Some(v) = parse_byte_count(&s) else {
            let _ = invalid_ignore_initial(ctx, io, &s);
            return Ok(RC_TROUBLE);
        };
        skip2 = skip2.max(v);
    }
    if p.positionals.len() > 4 {
        let extra = p.positionals[4].to_string_lossy();
        let msg = messages::extra_operand(ctx, &extra);
        let _ = winux_core::usage_error_in(ctx, io, "cmp", &msg, TRY_HELP);
        return Ok(RC_TROUBLE);
    }

    // Direct-invocation glob contract (1.x utils/wildcard.cppm glob_expand,
    // shell_owns_glob_expansion): a Windows shell does not expand `*.txt`
    // before the applet sees it, so the two FILE operands are expanded when
    // WINUX_SHELL_GLOB=native opts into the native fallback; an unmatched
    // pattern stays literal so the open diagnostic names what the user
    // typed. A FILE1 pattern that expands past FILE2 is the same "extra
    // operand" error the pre-port C++ body reported (`cmp *.txt c.txt` with
    // three matches). SKIP1/SKIP2 are never globbed: cmp.c reads them as
    // counts, never as file operands.
    let native_glob = winux_core::win32_env_get(ctx.env, "WINUX_SHELL_GLOB")
        .map(|v| v.to_string_lossy() == "native")
        .unwrap_or(false);
    let mut files: Vec<String> = Vec::new();
    for arg in p.positionals.iter().take(2) {
        let s = arg.to_string_lossy().into_owned();
        if native_glob && crate::glob::contains_wildcard(&s) {
            if let Some(matches) = crate::glob::glob_expand_in(ctx, &s) {
                files.extend(matches);
                continue;
            }
        }
        files.push(s);
    }
    if files.len() > 2 {
        let extra = &files[2];
        let msg = messages::extra_operand(ctx, extra);
        let _ = winux_core::usage_error_in(ctx, io, "cmp", &msg, TRY_HELP);
        return Ok(RC_TROUBLE);
    }
    if files.len() == 1 {
        files.push("-".to_string());
    }
    let file1 = files[0].clone();
    let file2 = files[1].clone();

    if file1 == "-" && file2 == "-" && skip1 == skip2 {
        return Ok(0);
    }

    // cmp.c's same-file shortcut: when both operands resolve to the same
    // device+inode it may return 0 without reading. GNU 3.10 does exactly
    // that for two spells of one directory (`cmp dir dir`, `cmp dir ./dir`,
    // `cmp dir dir/`) and for a symlink/hardlink to the same object, even
    // though neither side could be OPENED as a file - so the check has to
    // come before the open, and it is what turns `cmp dir dir` from the
    // "Is a directory" trouble exit into a silent 0.
    if file1 != "-" && file2 != "-" && skip1 == skip2 {
        let l =
            crate::cp::winfs::meta_follow(ctx, &resolve(ctx, Path::new(&file1)).to_string_lossy());
        let r =
            crate::cp::winfs::meta_follow(ctx, &resolve(ctx, Path::new(&file2)).to_string_lossy());
        if let (Ok(a), Ok(b)) = (l, r) {
            if a.id() == b.id() {
                return Ok(0);
            }
        }
    }

    // A directory operand is diagnosed even under -s: diffutils silences the
    // open() failure text with -s but keeps "Is a directory" (probed 3.10:
    // `cmp -s dir file` prints it and exits 2). Only the same-object case
    // above escapes, because it never reaches this open.
    let mut src1 = if file1 == "-" {
        InputSource::Stdin
    } else {
        let r1 = resolve(ctx, Path::new(&file1));
        if std::fs::metadata(&r1).is_ok_and(|m| m.is_dir()) {
            let msg = tr!(
                ctx,
                "command.cmp.error.is_a_directory",
                "{file}: Is a directory",
                file = file1
            );
            let _ = writeln!(io.stderr, "cmp: {msg}");
            return Ok(RC_TROUBLE);
        }
        match std::fs::File::open(&r1) {
            Ok(f) => {
                let rem = f
                    .metadata()
                    .ok()
                    .filter(|m| m.is_file())
                    .map(|m| m.len().saturating_sub(skip1));
                InputSource::File(f, rem)
            }
            Err(e) => {
                if !quiet {
                    let msg = tr!(
                        ctx,
                        "command.cmp.error.open",
                        "{file}: {reason}",
                        file = file1,
                        reason = open_error_reason(&e, &r1)
                    );
                    let _ = writeln!(io.stderr, "cmp: {msg}");
                }
                return Ok(RC_TROUBLE);
            }
        }
    };

    let mut src2 = if file2 == "-" {
        InputSource::Stdin
    } else {
        let r2 = resolve(ctx, Path::new(&file2));
        if std::fs::metadata(&r2).is_ok_and(|m| m.is_dir()) {
            let msg = tr!(
                ctx,
                "command.cmp.error.is_a_directory",
                "{file}: Is a directory",
                file = file2
            );
            let _ = writeln!(io.stderr, "cmp: {msg}");
            return Ok(RC_TROUBLE);
        }
        match std::fs::File::open(&r2) {
            Ok(f) => {
                let rem = f
                    .metadata()
                    .ok()
                    .filter(|m| m.is_file())
                    .map(|m| m.len().saturating_sub(skip2));
                InputSource::File(f, rem)
            }
            Err(e) => {
                if !quiet {
                    let msg = tr!(
                        ctx,
                        "command.cmp.error.open",
                        "{file}: {reason}",
                        file = file2,
                        reason = open_error_reason(&e, &r2)
                    );
                    let _ = writeln!(io.stderr, "cmp: {msg}");
                }
                return Ok(RC_TROUBLE);
            }
        }
    };

    let rem1 = match &src1 {
        InputSource::File(_, r) => *r,
        InputSource::Stdin => None,
    };
    let rem2 = match &src2 {
        InputSource::File(_, r) => *r,
        InputSource::Stdin => None,
    };
    let limit = max_bytes.unwrap_or(u64::MAX);
    if quiet {
        if let (Some(a), Some(b)) = (rem1, rem2) {
            if a != b && a.min(b) < limit {
                return Ok(1);
            }
        }
    }

    let mut widest = max_bytes.unwrap_or(i64::MAX as u64);
    if let Some(a) = rem1 {
        widest = widest.min(a);
    }
    if let Some(b) = rem2 {
        widest = widest.min(b);
    }
    let mut offset_width = 1usize;
    while widest >= 10 {
        widest /= 10;
        offset_width += 1;
    }

    skip_bytes(&mut src1, io, skip1)?;
    skip_bytes(&mut src2, io, skip2)?;

    const BUF: usize = 64 * 1024;
    let mut b1 = vec![0u8; BUF];
    let mut b2 = vec![0u8; BUF];

    let mut line_number: u64 = 1;
    let mut compared: u64 = 0;
    let mut eof_newlines: u64 = 0;
    let mut found_diff = false;
    let mut remaining = limit;

    while remaining > 0 {
        let want = (remaining as usize).min(BUF);
        let n1 = read_exact_up_to(&mut src1, io, &mut b1[..want])?;
        let n2 = read_exact_up_to(&mut src2, io, &mut b2[..want])?;
        let smaller = n1.min(n2);

        if smaller > 0 && b1[..smaller] != b2[..smaller] {
            let diff = b1[..smaller]
                .iter()
                .zip(&b2[..smaller])
                .position(|(x, y)| x != y)
                .unwrap();
            line_number += b1[..diff].iter().filter(|&&b| b == b'\n').count() as u64;
            if quiet {
                return Ok(1);
            }
            if !verbose {
                print_diff(
                    io,
                    false,
                    print_bytes,
                    unit,
                    &file1,
                    &file2,
                    compared + diff as u64 + 1,
                    line_number,
                    b1[diff],
                    b2[diff],
                    offset_width,
                )?;
                return Ok(1);
            }
            found_diff = true;
            for i in diff..smaller {
                if b1[i] != b2[i] {
                    print_diff(
                        io,
                        true,
                        print_bytes,
                        unit,
                        &file1,
                        &file2,
                        compared + i as u64 + 1,
                        line_number,
                        b1[i],
                        b2[i],
                        offset_width,
                    )?;
                }
            }
        } else if !verbose {
            line_number += b1[..smaller].iter().filter(|&&b| b == b'\n').count() as u64;
        }

        compared += smaller as u64;
        remaining -= smaller as u64;
        let short_buf = if n1 < n2 { &b1[..smaller] } else { &b2[..smaller] };
        eof_newlines += short_buf.iter().filter(|&&b| b == b'\n').count() as u64;

        if n1 != n2 {
            if !quiet {
                let eof_file = if n1 < n2 { &file1 } else { &file2 };
                let msg = if compared == 0 {
                    eof_message(ctx, eof_file, 0, None, true)
                } else if verbose {
                    eof_message(ctx, eof_file, compared, None, false)
                } else if smaller > 0 && short_buf[smaller - 1] == b'\n' {
                    eof_message(ctx, eof_file, compared, Some(eof_newlines), false)
                } else {
                    tr!(
                        ctx,
                        "command.cmp.error.eof_in_line",
                        "EOF on {file} after byte {byte}, in line {line}",
                        file = eof_file,
                        byte = compared,
                        line = eof_newlines + 1
                    )
                };
                let _ = writeln!(io.stderr, "cmp: {msg}");
            }
            return Ok(1);
        }
        if n1 == 0 || n1 < want {
            break;
        }
    }

    Ok(if found_diff { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = cmp_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn equal_differ_and_eof() {
        let sc = ScratchCtx::new("cmp-basic");
        std::fs::write(sc.path("a"), "hello\nworld\n").unwrap();
        std::fs::write(sc.path("b"), "hello\nworxd\n").unwrap();
        std::fs::write(sc.path("c"), "hello\n").unwrap();

        let (r, out, err) = run_in(&sc, &["a", "a"], "");
        assert_eq!(r, 0);
        assert!(out.is_empty());
        assert!(err.is_empty());

        let (r, out, err) = run_in(&sc, &["a", "b"], "");
        assert_eq!(r, 1);
        assert_eq!(out, "a b differ: char 10, line 2\n");
        assert!(err.is_empty());

        let (r, out, err) = run_in(&sc, &["-b", "a", "b"], "");
        assert_eq!(r, 1);
        assert_eq!(out, "a b differ: byte 10, line 2 is 154 l 170 x\n");
        assert!(err.is_empty());

        let (r, _, err) = run_in(&sc, &["a", "c"], "");
        assert_eq!(r, 1);
        assert_eq!(err, "cmp: EOF on c after byte 6, line 1\n");
    }

    #[test]
    fn wildcard_expansion_reports_extra_operand() {
        let mut sc = ScratchCtx::new("cmp-glob");
        std::fs::write(sc.path("a.txt"), "a").unwrap();
        std::fs::write(sc.path("b.txt"), "b").unwrap();
        std::fs::write(sc.path("c.txt"), "c").unwrap();

        // WINUX_SHELL_GLOB=native is the direct-invocation contract the
        // pipeline harness opts into: `*.txt` expands to three files, so the
        // second operand is a surplus file and cmp.c's extra-operand
        // diagnostic (not an open failure on a literal `*.txt`) is due.
        sc.env.set("WINUX_SHELL_GLOB", "native");
        let (r, out, err) = run_in(&sc, &["*.txt", "c.txt"], "");
        assert_eq!(r, 2);
        assert!(out.is_empty());
        assert!(err.contains("extra operand"));
    }

    #[test]
    fn verbose_and_skip_and_errors() {
        let sc = ScratchCtx::new("cmp-verbose");
        std::fs::write(sc.path("a"), "abc\n").unwrap();
        std::fs::write(sc.path("b"), "axc\n").unwrap();

        let (r, out, _) = run_in(&sc, &["-l", "a", "b"], "");
        assert_eq!(r, 1);
        assert_eq!(out, "2 142 170\n");

        let (r, _, _) = run_in(&sc, &["-i", "2", "a", "b"], "");
        assert_eq!(r, 0);

        let (r, _, err) = run_in(&sc, &["-l", "-s", "a", "b"], "");
        assert_eq!(r, 2);
        assert!(err.contains("incompatible"));
    }

    /// The diagnostics are catalog-driven: each live shape resolves its
    /// `command.cmp.error.*` key through the injected host, renders the
    /// named bindings, and falls back to the English diffutils wording when
    /// the catalog has no entry. Pins the #2030 `tr!` wiring so a later
    /// edit cannot silently go back to hardcoded stderr text.
    #[test]
    fn diagnostics_go_through_the_catalog() {
        use winux_core::host::MapHost;
        use winux_core::{Ctx, MapEnv};

        let sc = ScratchCtx::new("cmp-i18n");
        std::fs::write(sc.path("a"), "hello\nworld\n").unwrap();
        std::fs::write(sc.path("b"), "hello\nworxd\n").unwrap();
        std::fs::write(sc.path("c"), "hello\n").unwrap();
        std::fs::write(sc.path("short"), "abc").unwrap();
        std::fs::write(sc.path("six"), "abcdef\n").unwrap();

        let mut host = MapHost::default();
        host.messages.insert(
            "command.cmp.error.eof_after_byte_line".to_string(),
            "EOF zh {file} byte {byte} line {line}".to_string(),
        );
        host.messages.insert(
            "command.cmp.error.eof_in_line".to_string(),
            "EOF zh {file} byte {byte} in {line}".to_string(),
        );
        host.messages.insert(
            "command.cmp.error.eof_empty".to_string(),
            "EOF zh {file} empty".to_string(),
        );
        host.messages.insert(
            "command.cmp.error.is_a_directory".to_string(),
            "zh {file} dir".to_string(),
        );
        host.messages.insert(
            "command.cmp.error.open".to_string(),
            "zh {file} open {reason}".to_string(),
        );
        host.messages.insert(
            "command.cmp.error.incompatible_l_s".to_string(),
            "zh incompatible".to_string(),
        );
        host.messages.insert(
            "command.cmp.error.invalid_bytes".to_string(),
            "zh bytes {value}".to_string(),
        );
        host.messages.insert(
            "command.cmp.error.invalid_ignore_initial".to_string(),
            "zh skip {value}".to_string(),
        );

        let env = MapEnv::new();
        let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);
        let run = |args: &[&str]| {
            let mut io = MemIo::new("");
            let owned: Vec<OsString> = args.iter().map(Into::into).collect();
            let rc = cmp_cmd(&owned, &mut io.split(), &ctx).unwrap();
            (rc, io.err())
        };

        // EOF on a newline-terminated shorter file.
        let (rc, err) = run(&["a", "c"]);
        assert_eq!(rc, 1);
        assert_eq!(err, "cmp: EOF zh c byte 6 line 1\n");

        // EOF without the trailing newline ("in line N").
        let (rc, err) = run(&["short", "six"]);
        assert_eq!(rc, 1);
        assert_eq!(err, "cmp: EOF zh short byte 3 in 1\n");

        // EOF on an empty operand.
        std::fs::write(sc.path("empty"), "").unwrap();
        let (rc, err) = run(&["empty", "a"]);
        assert_eq!(rc, 1);
        assert_eq!(err, "cmp: EOF zh empty empty\n");

        // Directory operand and a failed open.
        let (rc, err) = run(&[".", "a"]);
        assert_eq!(rc, 2);
        assert_eq!(err, "cmp: zh . dir\n");
        let (rc, err) = run(&["nosuch", "a"]);
        assert_eq!(rc, 2);
        assert_eq!(err, "cmp: zh nosuch open No such file or directory\n");

        // Option diagnostics still end with the shared try-help line.
        let (rc, err) = run(&["-l", "-s", "a", "b"]);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "cmp: zh incompatible\ncmp: Try 'cmp --help' for more information.\n"
        );
        let (rc, err) = run(&["-n", "xyz", "a", "b"]);
        assert_eq!(rc, 2);
        assert!(err.starts_with("cmp: zh bytes xyz\n"));
        let (rc, err) = run(&["a", "b", "xyz"]);
        assert_eq!(rc, 2);
        assert!(err.starts_with("cmp: zh skip xyz\n"));

        // No host entry -> the English fallback renders identically.
        let plain = sc.ctx();
        let mut io = MemIo::new("");
        let args: Vec<OsString> = vec!["-l".into(), "-s".into(), "a".into(), "b".into()];
        let rc = cmp_cmd(&args, &mut io.split(), &plain).unwrap();
        assert_eq!(rc, 2);
        assert_eq!(
            io.err(),
            "cmp: options -l and -s are incompatible\ncmp: Try 'cmp --help' for more information.\n"
        );
    }

    /// #2030 (1): diffutils' optstring is "bci:ln:sv", so `-v` is
    /// --version and a bare `-h` is rejected. Both were swapped in the port
    /// (argopt claimed -h for help and had no -v spec). Probed 3.10:
    /// `cmp -v` -> version block rc 0, `cmp -h` -> "invalid option -- 'h'"
    /// rc 2. cmp is a DIFFUTILS program, so its banner is
    /// "cmp (GNU diffutils) 3.10", not the coreutils one.
    #[test]
    fn short_v_is_version_and_short_h_is_rejected() {
        let sc = ScratchCtx::new("cmp-short-vh");
        std::fs::write(sc.path("a"), "abc\n").unwrap();
        std::fs::write(sc.path("b"), "abX\n").unwrap();

        let (r, out, err) = run_in(&sc, &["-v"], "");
        assert_eq!(r, 0);
        assert!(
            out.starts_with("cmp (GNU diffutils) 3.10\n"),
            "diffutils banner, got {out:?}"
        );
        assert!(
            out.contains("Written by Torbj\u{f6}rn Granlund and David MacKenzie.\n"),
            "author line, got {out:?}"
        );
        assert!(err.is_empty());

        // -v short-circuits operands exactly like --version (GNU exit 0
        // before any comparison), and renders the same bytes.
        let (r, out_v, _) = run_in(&sc, &["-v", "a", "b"], "");
        let (r2, out_long, _) = run_in(&sc, &["--version"], "");
        assert_eq!((r, r2), (0, 0));
        assert_eq!(out_v, out_long);

        let (r, out, err) = run_in(&sc, &["-h"], "");
        assert_eq!(r, 2);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "cmp: invalid option -- 'h'\ncmp: Try 'cmp --help' for more information.\n"
        );

        // --help is the diffutils block, and still works.
        let (r, out, _) = run_in(&sc, &["--help"], "");
        assert_eq!(r, 0);
        assert!(out.starts_with("Usage: cmp"));
        assert!(
            out.ends_with(
                "Report bugs to: bug-diffutils@gnu.org\n\
                 GNU diffutils home page: <https://www.gnu.org/software/diffutils/>\n\
                 General help using GNU software: <https://www.gnu.org/gethelp/>\n"
            ),
            "diffutils footer, got tail {out:?}"
        );

        // [#2030] `cmp --vers` is an unambiguous prefix of `--version` in
        // diffutils 3.10 (it prints the version, rc 0), while `cmp --ver`
        // stays genuinely ambiguous between --verbose and --version. Before
        // the argopt dedup, cmp's registered `long="version"` spec doubled the
        // virtual candidate: `--vers` wrongly said "ambiguous" (rc 2) and
        // `--ver` listed '--version' twice (probed 2026-12-06).
        let (r, out, err) = run_in(&sc, &["--vers", "a", "b"], "");
        assert_eq!(r, 0);
        assert!(err.is_empty(), "--vers must not be ambiguous: {err:?}");
        assert_eq!(out, out_long);

        let (r, _, err) = run_in(&sc, &["--ver", "a", "b"], "");
        assert_eq!(r, 2);
        assert_eq!(
            err,
            "cmp: option '--ver' is ambiguous; possibilities: '--verbose' '--version'\n\
             cmp: Try 'cmp --help' for more information.\n"
        );

        // The empty long name (`--=v`) lists every long ONCE — no duplicate
        // `--version`, and no internal `--winux-h-reject` marker leak.
        let (r, _, err) = run_in(&sc, &["--=v", "a", "b"], "");
        assert_eq!(r, 2);
        assert!(
            err.contains("possibilities: '--print-bytes'")
                && err.contains("'--silent' '--help' '--version'\n"),
            "unexpected list: {err:?}"
        );
        assert!(!err.contains("--winux-h-reject"), "marker leaked: {err:?}");
        let n_version = err.matches("'--version'").count();
        assert_eq!(
            n_version, 1,
            "'--version' listed {n_version} times: {err:?}"
        );
    }

    fn run_in_env(sc: &ScratchCtx, envs: &[(&str, &str)], args: &[&str]) -> (u32, String) {
        let mut env = winux_core::MapEnv::new();
        for (k, v) in envs {
            env.set(k, *v);
        }
        let mut io = MemIo::new("");
        let ctx = Ctx::new(sc.dir.clone(), &env);
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = cmp_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out())
    }

    /// #2030 (5): diffutils registers `print-chars` as a HIDDEN long alias of
    /// `-c` (cmp.c's longopts table), so `--print-chars` compares like `-c`
    /// while `--help` never lists it — and, because the name exists, `--print`
    /// is genuinely ambiguous between `--print-bytes` and `--print-chars`
    /// (probed 3.10, 2026-12-06). Registering -c with an empty long name made
    /// `--print-chars` "unrecognized" and silently resolved `--print` to
    /// print-bytes; both are pinned here.
    #[test]
    fn print_chars_is_the_hidden_c_alias_and_makes_print_ambiguous() {
        let sc = ScratchCtx::new("cmp-print-chars");
        std::fs::write(sc.path("a"), "abc\n").unwrap();
        std::fs::write(sc.path("b"), "abX\n").unwrap();

        let (r_c, out_c, err_c) = run_in(&sc, &["-c", "a", "b"], "");
        let (r_long, out_long, err_long) = run_in(&sc, &["--print-chars", "a", "b"], "");
        assert_eq!((r_c, r_long), (1, 1));
        assert_eq!(out_c, out_long, "--print-chars must render exactly like -c");
        assert_eq!(out_long, "a b differ: byte 3, line 1 is 143 c 130 X\n");
        assert!(err_c.is_empty() && err_long.is_empty());

        // --print is ambiguous between the two print options, in GNU's order.
        let (r, out, err) = run_in(&sc, &["--print", "a", "b"], "");
        assert_eq!(r, 2);
        assert!(out.is_empty());
        assert_eq!(
            err,
            "cmp: option '--print' is ambiguous; possibilities: \
             '--print-bytes' '--print-chars'\ncmp: Try 'cmp --help' for more information.\n"
        );

        // An unambiguous prefix still resolves (probed 3.10: --print-c works).
        let (r, out, _) = run_in(&sc, &["--print-c", "a", "b"], "");
        assert_eq!(r, 1);
        assert_eq!(out, out_c);
    }

    /// #2030 (2): the plain report's noun is `hard_locale (LC_CTYPE)`'s,
    /// not the data's. Probed diffutils 3.10: identical ASCII and multibyte
    /// pairs both say "byte N" under C.UTF-8 and "char N" under C, with the
    /// SAME 1-based byte offset N. `-b` always says "byte".
    #[test]
    fn differ_noun_follows_the_locale_not_the_data() {
        let sc = ScratchCtx::new("cmp-noun");
        // ASCII, difference at byte 3.
        std::fs::write(sc.path("a_ascii"), "abc\n").unwrap();
        std::fs::write(sc.path("b_ascii"), "abX\n").unwrap();
        // Multibyte: U+00E9 U+00E9 'a' vs ... 'b' -> difference at byte 5.
        std::fs::write(sc.path("a_mb"), b"\xc3\xa9\xc3\xa9a\n").unwrap();
        std::fs::write(sc.path("b_mb"), b"\xc3\xa9\xc3\xa9b\n").unwrap();

        let (r, out) = run_in_env(&sc, &[("LC_ALL", "C.UTF-8")], &["a_ascii", "b_ascii"]);
        assert_eq!(r, 1);
        assert_eq!(out, "a_ascii b_ascii differ: byte 3, line 1\n");

        let (r, out) = run_in_env(&sc, &[("LC_ALL", "C")], &["a_ascii", "b_ascii"]);
        assert_eq!(r, 1);
        assert_eq!(out, "a_ascii b_ascii differ: char 3, line 1\n");

        let (r, out) = run_in_env(&sc, &[("LC_ALL", "C.UTF-8")], &["a_mb", "b_mb"]);
        assert_eq!(r, 1);
        assert_eq!(out, "a_mb b_mb differ: byte 5, line 1\n");

        let (r, out) = run_in_env(&sc, &[("LC_ALL", "C")], &["a_mb", "b_mb"]);
        assert_eq!(r, 1);
        assert_eq!(out, "a_mb b_mb differ: char 5, line 1\n");

        // -b keeps "byte" regardless of the locale.
        let (r, out) = run_in_env(&sc, &[("LC_ALL", "C")], &["-b", "a_mb", "b_mb"]);
        assert_eq!(r, 1);
        assert_eq!(out, "a_mb b_mb differ: byte 5, line 1 is 141 a 142 b\n");
    }

    /// #2030 (3): diffutils keeps the directory diagnostic under -s (it
    /// silences only the open() failure text) and returns 0 without reading
    /// when both operands are the same device+inode - including two spells
    /// of one directory.
    #[test]
    fn directory_operand_is_diagnosed_even_under_s_and_same_dir_is_zero() {
        let sc = ScratchCtx::new("cmp-dir-s");
        std::fs::create_dir(sc.path("dirA")).unwrap();
        std::fs::create_dir(sc.path("dirB")).unwrap();
        std::fs::write(sc.path("f"), "abc\n").unwrap();

        // A directory operand is reported under -s, rc 2.
        let (r, out, err) = run_in(&sc, &["-s", "dirA", "f"], "");
        assert_eq!(r, 2);
        assert!(out.is_empty());
        assert_eq!(err, "cmp: dirA: Is a directory\n");

        // ...and the same one the other way round names it too.
        let (r, _, err) = run_in(&sc, &["-s", "f", "dirA"], "");
        assert_eq!(r, 2);
        assert_eq!(err, "cmp: dirA: Is a directory\n");

        // Two different directories: one diagnostic, rc 2.
        let (r, _, err) = run_in(&sc, &["-s", "dirA", "dirB"], "");
        assert_eq!(r, 2);
        assert_eq!(err, "cmp: dirA: Is a directory\n");

        // The SAME object is GNU's rc-0 shortcut, every mode, every skip.
        for argv in [
            vec!["dirA", "dirA"],
            vec!["-s", "dirA", "dirA"],
            vec!["-l", "dirA", "dirA"],
            vec!["-b", "dirA", "dirA"],
            vec!["-i", "5", "dirA", "dirA"],
            vec![".", "."],
        ] {
            let (r, out, err) = run_in(&sc, &argv, "");
            assert_eq!(r, 0, "{argv:?} should be the same-object shortcut");
            assert!(out.is_empty(), "{argv:?} out={out:?}");
            assert!(err.is_empty(), "{argv:?} err={err:?}");
        }

        // The missing-file text stays silenced under -s (GNU contract).
        let (r, _, err) = run_in(&sc, &["-s", "nosuch", "f"], "");
        assert_eq!(r, 2);
        assert!(err.is_empty());
    }
}
