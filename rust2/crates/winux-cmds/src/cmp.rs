//! `cmp` — compare two files byte by byte (`#1488`).
//!
//! Ported from `src/commands/cmp.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals) with GNU diffutils 3.10 diagnostics and exit codes
//! (`0` equal, `1` differ, `2` trouble).

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "print-bytes",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "",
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
    OptSpec {
        short: Some('v'),
        long: "version",
        takes_value: false,
    },
];

const HELP: &str = "\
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
GB 1,000,000,000, G 1,073,741,824, and so on for T, P, E.

If a FILE is '-' or missing, read standard input.
Exit status is 0 if inputs are the same, 1 if different, 2 if trouble.
";

#[derive(Default)]
struct Config {
    print_bytes: bool,
    verbose: bool,
    quiet: bool,
    skip1: u64,
    skip2: u64,
    max_bytes: Option<u64>,
    files: Vec<String>,
}

fn err_try(io: &mut Io, msg: &str) -> CmdResult {
    writeln!(io.stderr, "cmp: {msg}")?;
    writeln!(io.stderr, "Try 'cmp --help' for more information.")?;
    Ok(2)
}

fn parse_unsigned_with_base(text: &str) -> Option<u64> {
    if text.is_empty() {
        return None;
    }
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return u64::from_str_radix(hex, 16).ok();
    }
    if text.len() > 1 && text.starts_with('0') {
        if !text.bytes().all(|b| (b'0'..=b'7').contains(&b)) {
            return None;
        }
        return u64::from_str_radix(text, 8).ok();
    }
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u64>().ok()
}

fn parse_byte_count(raw: &str) -> Option<u64> {
    let text = raw.trim_start();
    if text.is_empty() {
        return None;
    }

    const SUFFIXES: &[(&str, u64)] = &[
        ("KiB", 1024),
        ("MiB", 1024 * 1024),
        ("GiB", 1024 * 1024 * 1024),
        ("TiB", 1024_u64.pow(4)),
        ("PiB", 1024_u64.pow(5)),
        ("EiB", 1024_u64.pow(6)),
        ("kB", 1000),
        ("KB", 1000),
        ("MB", 1000 * 1000),
        ("GB", 1000_u64.pow(3)),
        ("TB", 1000_u64.pow(4)),
        ("PB", 1000_u64.pow(5)),
        ("EB", 1000_u64.pow(6)),
        ("K", 1024),
        ("k", 1024),
        ("M", 1024 * 1024),
        ("G", 1024 * 1024 * 1024),
        ("T", 1024_u64.pow(4)),
        ("P", 1024_u64.pow(5)),
        ("E", 1024_u64.pow(6)),
    ];

    for &(suffix, mult) in SUFFIXES {
        if text.len() > suffix.len() && text.ends_with(suffix) {
            let num_part = &text[..text.len() - suffix.len()];
            if let Some(v) = parse_unsigned_with_base(num_part) {
                return v.checked_mul(mult);
            }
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

fn regular_remaining_after_skip(ctx: &Ctx, file: &str, skip: u64) -> Option<u64> {
    if file == "-" {
        return None;
    }
    let resolved = fsutil::resolve(ctx, file);
    let meta = fs::metadata(resolved).ok()?;
    if !meta.is_file() {
        return None;
    }
    Some(meta.len().saturating_sub(skip))
}

fn digit_width(mut v: u64) -> usize {
    let mut w = 1;
    while v >= 10 {
        v /= 10;
        w += 1;
    }
    w
}

fn read_chunk(reader: &mut dyn Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        match reader.read(&mut buf[total..]) {
            Ok(0) => break,
            Ok(n) => total += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(total)
}

fn discard_prefix(reader: &mut dyn Read, mut skip: u64) -> std::io::Result<()> {
    let mut scratch = [0u8; 64 * 1024];
    while skip > 0 {
        let want = (skip as usize).min(scratch.len());
        let got = reader.read(&mut scratch[..want])?;
        if got == 0 {
            break;
        }
        skip -= got as u64;
    }
    Ok(())
}

fn print_difference(
    cfg: &Config,
    io: &mut Io,
    file1: &str,
    file2: &str,
    display_pos: u64,
    line_number: u64,
    c1: u8,
    c2: u8,
    offset_width: usize,
) -> std::io::Result<()> {
    if cfg.verbose {
        if cfg.print_bytes {
            let g1 = byte_glyph(c1);
            let g2 = byte_glyph(c2);
            writeln!(
                io.stdout,
                "{display_pos:>offset_width$} {c1:3o} {g1:<4} {c2:3o} {g2}"
            )?;
        } else {
            writeln!(io.stdout, "{display_pos:>offset_width$} {c1:3o} {c2:3o}")?;
        }
        return Ok(());
    }

    if cfg.print_bytes {
        let g1 = byte_glyph(c1);
        let g2 = byte_glyph(c2);
        writeln!(
            io.stdout,
            "{file1} {file2} differ: byte {display_pos}, line {line_number} is {c1:3o} {g1} {c2:3o} {g2}"
        )
    } else {
        writeln!(
            io.stdout,
            "{file1} {file2} differ: char {display_pos}, line {line_number}"
        )
    }
}

pub fn cmp_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let parsed = match argopt::parse("cmp", args, OPTS, io, ctx, 2) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        io.stdout.write_all(HELP.as_bytes())?;
        return Ok(0);
    }
    if parsed.has("version") {
        writeln!(io.stdout, "cmp (GNU diffutils) 3.10")?;
        return Ok(0);
    }

    let mut cfg = Config::default();
    let mut comparison_type = 0u8; // 1 = -l, 2 = -s
    for ev in &parsed.events {
        match ev.key.as_str() {
            "l" | "verbose" => {
                if comparison_type == 2 {
                    return err_try(io, "options -l and -s are incompatible");
                }
                comparison_type = 1;
                cfg.verbose = true;
            }
            "s" | "quiet" | "silent" => {
                if comparison_type == 1 {
                    return err_try(io, "options -l and -s are incompatible");
                }
                comparison_type = 2;
                cfg.quiet = true;
            }
            "b" | "c" | "print-bytes" => cfg.print_bytes = true,
            "i" | "ignore-initial" => {
                let text = ev.value.as_deref().unwrap_or("");
                if let Some((first, rest)) = text.split_once(':') {
                    let Some(s1) = parse_byte_count(first) else {
                        return err_try(io, &format!("invalid --ignore-initial value '{text}'"));
                    };
                    cfg.skip1 = cfg.skip1.max(s1);
                    let Some(s2) = parse_byte_count(rest) else {
                        return err_try(io, &format!("invalid --ignore-initial value '{rest}'"));
                    };
                    cfg.skip2 = cfg.skip2.max(s2);
                } else {
                    let Some(s1) = parse_byte_count(text) else {
                        return err_try(io, &format!("invalid --ignore-initial value '{text}'"));
                    };
                    cfg.skip1 = cfg.skip1.max(s1);
                    if cfg.skip2 < cfg.skip1 {
                        cfg.skip2 = cfg.skip1;
                    }
                }
            }
            "n" | "bytes" => {
                let text = ev.value.as_deref().unwrap_or("");
                let Some(limit) = parse_byte_count(text) else {
                    return err_try(io, &format!("invalid --bytes value '{text}'"));
                };
                cfg.max_bytes = Some(match cfg.max_bytes {
                    Some(prev) => prev.min(limit),
                    None => limit,
                });
            }
            "v" => {
                writeln!(io.stdout, "cmp (GNU diffutils) 3.10")?;
                return Ok(0);
            }
            _ => {}
        }
    }

    let positionals: Vec<String> = parsed
        .positionals
        .iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect();

    if positionals.is_empty() {
        let last = args
            .last()
            .map(|a| a.to_string_lossy().into_owned())
            .unwrap_or_else(|| "cmp".to_string());
        return err_try(io, &format!("missing operand after '{last}'"));
    }

    if positionals.len() >= 3 {
        let s1_str = &positionals[2];
        let Some(s1) = parse_byte_count(s1_str) else {
            return err_try(io, &format!("invalid --ignore-initial value '{s1_str}'"));
        };
        cfg.skip1 = cfg.skip1.max(s1);
    }
    if positionals.len() >= 4 {
        let s2_str = &positionals[3];
        let Some(s2) = parse_byte_count(s2_str) else {
            return err_try(io, &format!("invalid --ignore-initial value '{s2_str}'"));
        };
        cfg.skip2 = cfg.skip2.max(s2);
    }
    if positionals.len() > 4 {
        return err_try(
            io,
            &format!("extra operand '{}'", positionals[4]),
        );
    }

    for arg in positionals.iter().take(2) {
        if glob::contains_wildcard(arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, arg) {
                cfg.files.extend(expanded);
                continue;
            }
        }
        cfg.files.push(arg.clone());
    }
    if cfg.files.len() > 2 {
        return err_try(io, &format!("extra operand '{}'", cfg.files[2]));
    }
    if cfg.files.len() < 2 {
        cfg.files.push("-".to_string());
    }

    let file1 = cfg.files[0].clone();
    let file2 = cfg.files[1].clone();

    if file1 == "-" && file2 == "-" && cfg.skip1 == cfg.skip2 {
        return Ok(0);
    }

    let mut f1: Option<File> = None;
    let mut f2: Option<File> = None;

    if file1 != "-" {
        let p1 = fsutil::resolve(ctx, &file1);
        match File::open(&p1) {
            Ok(f) => f1 = Some(f),
            Err(e) => {
                if !cfg.quiet {
                    let reason = fsutil::gnu_open_reason(ctx, &file1, &e, false);
                    writeln!(io.stderr, "cmp: {file1}: {reason}")?;
                }
                return Ok(2);
            }
        }
    }

    if file2 != "-" {
        let p2 = fsutil::resolve(ctx, &file2);
        match File::open(&p2) {
            Ok(f) => f2 = Some(f),
            Err(e) => {
                if !cfg.quiet {
                    let reason = fsutil::gnu_open_reason(ctx, &file2, &e, false);
                    writeln!(io.stderr, "cmp: {file2}: {reason}")?;
                }
                return Ok(2);
            }
        }
    }

    if file1 != "-" && file2 != "-" && cfg.skip1 == cfg.skip2 {
        let p1 = fsutil::resolve(ctx, &file1);
        let p2 = fsutil::resolve(ctx, &file2);
        if let (Ok(c1), Ok(c2)) = (fs::canonicalize(p1), fs::canonicalize(p2)) {
            if c1 == c2 {
                return Ok(0);
            }
        }
    }

    // Linux accepts a directory in File::open. Keep the identity shortcut
    // above, then reject it before a read can escape as an injected IO error.
    #[cfg(target_os = "linux")]
    for (name, file) in [(&file1, &f1), (&file2, &f2)] {
        if let Some(f) = file {
            if f.metadata().is_ok_and(|m| m.is_dir()) {
                let reason = fsutil::reason(&std::io::ErrorKind::IsADirectory.into());
                writeln!(io.stderr, "cmp: {name}: {reason}")?;
                return Ok(2);
            }
        }
    }

    let rem1 = regular_remaining_after_skip(ctx, &file1, cfg.skip1);
    let rem2 = regular_remaining_after_skip(ctx, &file2, cfg.skip2);
    let max_bytes = cfg.max_bytes.unwrap_or(u64::MAX);
    if cfg.quiet {
        if let (Some(r1), Some(r2)) = (rem1, rem2) {
            if r1 != r2 && r1.min(r2) < max_bytes {
                return Ok(1);
            }
        }
    }

    let mut widest = if cfg.max_bytes.is_some() {
        max_bytes
    } else {
        i64::MAX as u64
    };
    if let Some(r1) = rem1 {
        widest = widest.min(r1);
    }
    if let Some(r2) = rem2 {
        widest = widest.min(r2);
    }
    let offset_width = digit_width(widest);

    if let Some(ref mut file) = f1 {
        if cfg.skip1 > 0 {
            let _ = file.seek(SeekFrom::Start(cfg.skip1));
        }
    } else if cfg.skip1 > 0 {
        discard_prefix(io.stdin, cfg.skip1)?;
    }

    if let Some(ref mut file) = f2 {
        if cfg.skip2 > 0 {
            let _ = file.seek(SeekFrom::Start(cfg.skip2));
        }
    } else if cfg.skip2 > 0 {
        discard_prefix(io.stdin, cfg.skip2)?;
    }

    const BUF_SIZE: usize = 64 * 1024;
    let mut buf1 = vec![0u8; BUF_SIZE];
    let mut buf2 = vec![0u8; BUF_SIZE];

    let mut line_number: u64 = 1;
    let mut compared: u64 = 0;
    let mut eof_newlines: u64 = 0;
    let mut found_difference = false;
    let mut remaining_limit = max_bytes;

    while remaining_limit > 0 {
        let want = (BUF_SIZE as u64).min(remaining_limit) as usize;
        let read1 = match f1.as_mut() {
            Some(f) => read_chunk(f, &mut buf1[..want])?,
            None => read_chunk(io.stdin, &mut buf1[..want])?,
        };
        let read2 = match f2.as_mut() {
            Some(f) => read_chunk(f, &mut buf2[..want])?,
            None => read_chunk(io.stdin, &mut buf2[..want])?,
        };
        let smaller = read1.min(read2);

        if smaller > 0 && buf1[..smaller] != buf2[..smaller] {
            let diff = buf1[..smaller]
                .iter()
                .zip(&buf2[..smaller])
                .position(|(a, b)| a != b)
                .unwrap_or(smaller);
            line_number += buf1[..diff].iter().filter(|&&b| b == b'\n').count() as u64;

            if cfg.quiet {
                return Ok(1);
            }
            if !cfg.verbose {
                print_difference(
                    &cfg,
                    io,
                    &file1,
                    &file2,
                    compared + diff as u64 + 1,
                    line_number,
                    buf1[diff],
                    buf2[diff],
                    offset_width,
                )?;
                return Ok(1);
            }

            found_difference = true;
            for i in diff..smaller {
                let c1 = buf1[i];
                let c2 = buf2[i];
                if c1 != c2 {
                    print_difference(
                        &cfg,
                        io,
                        &file1,
                        &file2,
                        compared + i as u64 + 1,
                        line_number,
                        c1,
                        c2,
                        offset_width,
                    )?;
                }
            }
        } else if !cfg.verbose {
            line_number += buf1[..smaller].iter().filter(|&&b| b == b'\n').count() as u64;
        }

        compared += smaller as u64;
        remaining_limit -= smaller as u64;
        let short_slice = if read1 < read2 {
            &buf1[..smaller]
        } else {
            &buf2[..smaller]
        };
        eof_newlines += short_slice.iter().filter(|&&b| b == b'\n').count() as u64;

        if read1 != read2 {
            if !cfg.quiet {
                let eof_file = if read1 < read2 { &file1 } else { &file2 };
                if compared == 0 {
                    writeln!(io.stderr, "cmp: EOF on {eof_file} which is empty")?;
                } else if cfg.verbose {
                    writeln!(io.stderr, "cmp: EOF on {eof_file} after byte {compared}")?;
                } else {
                    let at_line_end = smaller > 0 && short_slice[smaller - 1] == b'\n';
                    if at_line_end {
                        writeln!(
                            io.stderr,
                            "cmp: EOF on {eof_file} after byte {compared}, line {eof_newlines}"
                        )?;
                    } else {
                        writeln!(
                            io.stderr,
                            "cmp: EOF on {eof_file} after byte {compared}, in line {}",
                            eof_newlines + 1
                        )?;
                    }
                }
            }
            return Ok(1);
        }

        if read1 == 0 || read1 < want {
            break;
        }
    }

    Ok(if found_difference { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = cmp_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn directory_input_preserves_the_identity_shortcut() {
        let sc = ScratchCtx::new("cmp-dir");
        fs::write(sc.path("other"), b"x").unwrap();
        assert_eq!(run(&sc, &[".", "."]).0, 0);
        for args in [[".", "other"], ["other", "."]] {
            let (rc, out, err) = run(&sc, &args);
            assert_eq!(rc, 2);
            assert!(out.is_empty());
            assert!(!err.is_empty());
        }
    }

    #[test]
    fn equal_and_differing_files() {
        let sc = ScratchCtx::new("cmp-basic");
        let a = sc.path("a.bin");
        let b = sc.path("b.bin");
        fs::write(&a, b"hello\nworld\n").unwrap();
        fs::write(&b, b"hello\nWorld\n").unwrap();

        let (rc1, out1, _) = run(&sc, &[a.to_str().unwrap(), a.to_str().unwrap()]);
        assert_eq!(rc1, 0);
        assert!(out1.is_empty());

        let (rc2, out2, _) = run(&sc, &[a.to_str().unwrap(), b.to_str().unwrap()]);
        assert_eq!(rc2, 1);
        assert!(out2.contains("differ: char 7, line 2"), "out2={out2}");
    }

    #[test]
    fn verbose_and_print_bytes_and_skip() {
        let sc = ScratchCtx::new("cmp-opts");
        let a = sc.path("a.txt");
        let b = sc.path("b.txt");
        fs::write(&a, b"XXab\x00").unwrap();
        fs::write(&b, b"YYac\x7f").unwrap();

        let (rc, out, _) = run(
            &sc,
            &["-l", "-b", "-i", "2", a.to_str().unwrap(), b.to_str().unwrap()],
        );
        assert_eq!(rc, 1);
        assert!(out.contains("2 142 b    143 c"), "out={out}");
        assert!(out.contains("3   0 ^@   177 ^?"), "out={out}");
    }

    #[test]
    fn eof_and_incompatible_flags() {
        let sc = ScratchCtx::new("cmp-eof");
        let a = sc.path("a.txt");
        let b = sc.path("b.txt");
        fs::write(&a, b"abc\n").unwrap();
        fs::write(&b, b"abc\ndef").unwrap();

        let (rc, _, err) = run(&sc, &[a.to_str().unwrap(), b.to_str().unwrap()]);
        assert_eq!(rc, 1);
        assert!(
            err.contains("EOF on") && err.contains("after byte 4, line 1"),
            "err={err}"
        );

        let (rc_bad, _, err_bad) = run(&sc, &["-l", "-s", "a", "b"]);
        assert_eq!(rc_bad, 2);
        assert!(
            err_bad.contains("options -l and -s are incompatible"),
            "err_bad={err_bad}"
        );
    }
}
