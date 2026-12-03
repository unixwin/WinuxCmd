//! `split` — split a file into pieces (`#1488`; #1977 GNU parity).
//!
//! Ported from `src/commands/split.cpp` (`std`-only, explicit `Io`/`Ctx`).
//! Supports `-l`/`-NUM` (lines), `-b` (bytes), `-C` (line-bytes),
//! `-n` (`N`, `k/N`, `l/N`, `l/k/N`, `r/N`, `r/k/N`), `-d`/`-x` suffixes
//! with auto-widening and `-a`, `--additional-suffix`, `--filter`, `-e`,
//! `-t`, `-u`, `--verbose`, and `---io-blksize`.
//!
//! #1977 (coreutils 9.4 `src/split.c`, probed against the WSL oracle):
//! * `--help`/`--version` are the GNU texts.
//! * SIZE values follow gnulib xstrtoimax with split's multipliers
//!   "bEGKkMmPQRTYZ0": `kB`/`mB` are powers of 1000, `KiB`/`kiB` of 1024,
//!   a bare unit means one of it (`-b K`), `g`/`t`/`B`/`c`/`w` are
//!   invalid, overflow saturates.
//! * A failing `--filter` reports `with FILE=xaa, exit N from command: CMD`
//!   and split exits with the filter's status; `--verbose` prints
//!   `executing with FILE=...` for filters and quoteaf-quoted
//!   `creating file 'NAME'` otherwise.
//! * Diagnostics quote their argument like gnulib quote() (`-t "a'b"` is
//!   `'a\'b'`), with the ASCII quote pair the product prints everywhere.
//! * `-u` streams `-n r/...`: every record is written to its output (or
//!   stdout for `r/K/N`) the moment it is read, with no buffering; the
//!   round-robin mode streams in both cases and keeps one output (file or
//!   filter process) open per chunk, like lines_rr.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Read, Write};
use std::process::{Child, Command, Stdio};

use winux_core::{CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "bytes",
        takes_value: true,
    },
    OptSpec {
        short: Some('C'),
        long: "line-bytes",
        takes_value: true,
    },
    OptSpec {
        short: Some('l'),
        long: "lines",
        takes_value: true,
    },
    OptSpec {
        short: Some('n'),
        long: "number",
        takes_value: true,
    },
    OptSpec {
        short: Some('d'),
        long: "numeric-suffixes",
        takes_value: false,
    },
    OptSpec {
        short: Some('x'),
        long: "hex-suffixes",
        takes_value: false,
    },
    OptSpec {
        short: Some('a'),
        long: "suffix-length",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "additional-suffix",
        takes_value: true,
    },
    OptSpec {
        short: None,
        long: "filter",
        takes_value: true,
    },
    OptSpec {
        short: Some('e'),
        long: "elide-empty-files",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "verbose",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "separator",
        takes_value: true,
    },
    OptSpec {
        short: Some('u'),
        long: "unbuffered",
        takes_value: false,
    },
];

/// `split --help` body, coreutils 9.4 (probed byte-for-byte; the GNU
/// footer is appended by [`gnuhelp::footer`]).
const HELP: &str = "\
Usage: split [OPTION]... [FILE [PREFIX]]
Output pieces of FILE to PREFIXaa, PREFIXab, ...;
default size is 1000 lines, and default PREFIX is 'x'.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -a, --suffix-length=N   generate suffixes of length N (default 2)
      --additional-suffix=SUFFIX  append an additional SUFFIX to file names
  -b, --bytes=SIZE        put SIZE bytes per output file
  -C, --line-bytes=SIZE   put at most SIZE bytes of records per output file
  -d                      use numeric suffixes starting at 0, not alphabetic
      --numeric-suffixes[=FROM]  same as -d, but allow setting the start value
  -x                      use hex suffixes starting at 0, not alphabetic
      --hex-suffixes[=FROM]  same as -x, but allow setting the start value
  -e, --elide-empty-files  do not generate empty output files with '-n'
      --filter=COMMAND    write to shell COMMAND; file name is $FILE
  -l, --lines=NUMBER      put NUMBER lines/records per output file
  -n, --number=CHUNKS     generate CHUNKS output files; see explanation below
  -t, --separator=SEP     use SEP instead of newline as the record separator;
                            '\\0' (zero) specifies the NUL character
  -u, --unbuffered        immediately copy input to output with '-n r/...'
      --verbose           print a diagnostic just before each
                            output file is opened
      --help        display this help and exit
      --version     output version information and exit

The SIZE argument is an integer and optional unit (example: 10K is 10*1024).
Units are K,M,G,T,P,E,Z,Y,R,Q (powers of 1024) or KB,MB,... (powers of 1000).
Binary prefixes can be used, too: KiB=K, MiB=M, and so on.

CHUNKS may be:
  N       split into N files based on size of input
  K/N     output Kth of N to stdout
  l/N     split into N files without splitting lines/records
  l/K/N   output Kth of N to stdout without splitting lines/records
  r/N     like 'l' but use round robin distribution
  r/K/N   likewise but only output Kth of N to stdout

";

/// split.c AUTHORS (proper_name_lite: the UTF-8 spelling, as du/factor).
const AUTHORS: &str = "Torbj\u{f6}rn Granlund and Richard M. Stallman";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Lines,
    Bytes,
    LineBytes,
    Number,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SuffixKind {
    Alpha,
    Numeric,
    Hex,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumberMode {
    ApproximateBytes,
    PreserveRecords,
    RoundRobin,
}

struct Config {
    mode: Mode,
    chunk_size: i64,
    chunk_lines: i64,
    num_chunks: i64,
    selected_chunk: Option<i64>,
    number_mode: NumberMode,
    suffix_kind: SuffixKind,
    suffix_length: i64,
    suffix_length_explicit: bool,
    suffix_auto: bool,
    suffix_start: u64,
    suffix_start_explicit: bool,
    additional_suffix: String,
    prefix: String,
    input_file: String,
    filter_command: String,
    elide_empty: bool,
    verbose: bool,
    separator: u8,
    unbuffered: bool,
}

/// A failure that ends split: the diagnostic (without the `split: `
/// prefix) and the exit status (a failing filter's own status).
struct SplitError {
    msg: String,
    status: u32,
}

impl From<String> for SplitError {
    fn from(msg: String) -> Self {
        SplitError { msg, status: 1 }
    }
}

impl From<&str> for SplitError {
    fn from(msg: &str) -> Self {
        SplitError {
            msg: msg.to_string(),
            status: 1,
        }
    }
}

/// Effective LC_CTYPE codeset (LC_ALL > LC_CTYPE > LANG; unset counts as
/// UTF-8 on Windows, the ls #1883 rule).
fn utf8_locale(ctx: &Ctx) -> bool {
    let pick = ["LC_ALL", "LC_CTYPE", "LANG"].iter().find_map(|k| {
        ctx.env
            .get(k)
            .map(|v| v.to_string_lossy().into_owned())
            .filter(|v| !v.is_empty())
    });
    match pick {
        Some(v) => {
            let v = v.to_ascii_lowercase();
            v.contains("utf-8") || v.contains("utf8")
        }
        None => cfg!(windows),
    }
}

/// gnulib quote() (locale_quoting_style) with the ASCII quote pair the
/// product prints: `\` and `'` are backslash-escaped, controls use their
/// C escapes, other non-printables octal; printable non-ASCII stays
/// literal under a UTF-8 codeset and is octal under C (probed:
/// `LC_ALL=C split -t "a'b"` -> 'a\'b', `-t aé` -> 'a\303\251').
fn quote(s: &str, utf8: bool) -> String {
    let mut out = String::from("'");
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\u{7}' => out.push_str("\\a"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{b}' => out.push_str("\\v"),
            c if (c as u32) < 0x20 || c == '\u{7f}' || (!utf8 && !c.is_ascii()) => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("\\{b:03o}"));
                }
            }
            c if (0x80..0xa0).contains(&(c as u32)) => {
                let mut buf = [0u8; 4];
                for b in c.encode_utf8(&mut buf).bytes() {
                    out.push_str(&format!("\\{b:03o}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// coreutils quoteaf (shell-escape-always): `creating file 'xaa'`.
fn quoteaf(name: &str) -> String {
    crate::ls::shell_escape_quote_display_name(name, true)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumberErrno {
    None,
    Range,
    Overflow,
}

fn quoted_number_error(msgid: &str, arg: &str, errnum: NumberErrno, utf8: bool) -> String {
    let mut message = format!("{msgid}: {}", quote(arg, utf8));
    match errnum {
        NumberErrno::Range => message.push_str(": Numerical result out of range"),
        NumberErrno::Overflow => message.push_str(": Value too large for defined data type"),
        NumberErrno::None => {}
    }
    message
}

struct IntmaxScan {
    value: i64,
    consumed: usize,
    any_digits: bool,
    overflow: bool,
}

fn scan_intmax(text: &str) -> IntmaxScan {
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    let mut negative = false;
    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
        negative = bytes[i] == b'-';
        i += 1;
    }
    let limit = (i64::MAX as u64) + if negative { 1 } else { 0 };
    let mut magnitude = 0u64;
    let mut any_digits = false;
    let mut overflow = false;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        any_digits = true;
        let digit = (bytes[i] - b'0') as u64;
        if !overflow {
            if magnitude > (limit - digit) / 10 {
                overflow = true;
                magnitude = limit;
            } else {
                magnitude = magnitude * 10 + digit;
            }
        }
        i += 1;
    }
    let value = if negative {
        if magnitude == (1u64 << 63) {
            i64::MIN
        } else {
            -(magnitude as i64)
        }
    } else {
        magnitude as i64
    };
    IntmaxScan {
        value,
        consumed: i,
        any_digits,
        overflow,
    }
}

fn strtoint_errno(text: &str) -> NumberErrno {
    let scan = scan_intmax(text);
    if scan.overflow && scan.any_digits {
        NumberErrno::Range
    } else {
        NumberErrno::None
    }
}

fn parse_positive_units(text: &str) -> Result<i64, ()> {
    let scan = scan_intmax(text);
    if !scan.any_digits || scan.consumed != text.len() || scan.value < 1 {
        Err(())
    } else {
        Ok(scan.value)
    }
}

/// split.c's SIZE multipliers (main: "bEGKkMmPQRTYZ0"; the trailing '0'
/// admits the "iB"/"B"/"D" second suffixes).
const MULTIPLIERS: &str = "bEGKkMmPQRTYZ0";

/// gnulib xstrtoimax(arg, 10, MULTIPLIERS) as parse_n_units reads it:
/// `Ok` with the value saturated on overflow (OVERFLOW_OK), `Err` for an
/// invalid number or suffix. A bare unit counts one of it (`-b K` is
/// 1024); `K`/`kiB` scale by 1024, `KB`/`kB`/`KD` by 1000; lowercase `g`,
/// `t`, `p`, `e` and the `B`, `c`, `w` units are not split's.
fn parse_size(size_str: &str) -> Result<i64, ()> {
    let scan = scan_intmax(size_str);
    let (mut value, pos) = if scan.any_digits {
        (scan.value, scan.consumed)
    } else {
        // strtoimax converted nothing: only a valid unit right at the
        // start of the string makes the number 1
        match size_str.chars().next() {
            Some(c) if c != '0' && MULTIPLIERS.contains(c) => (1, 0),
            _ => return Err(()),
        }
    };
    let rest = &size_str.as_bytes()[pos..];
    let Some(&unit) = rest.first() else {
        return Ok(value);
    };
    if unit == b'0' || !MULTIPLIERS.as_bytes().contains(&unit) {
        return Err(());
    }
    let mut base: i64 = 1024;
    let mut used = 1;
    if b"EGgkKMmPQRTtYZ".contains(&unit) {
        match rest.get(1) {
            Some(b'i') if rest.get(2) == Some(&b'B') => used += 2,
            Some(b'B') | Some(b'D') => {
                base = 1000;
                used += 1;
            }
            _ => {}
        }
    }
    let power = match unit {
        b'b' => {
            value = value.saturating_mul(512);
            0
        }
        b'k' | b'K' => 1,
        b'M' | b'm' => 2,
        b'G' => 3,
        b'T' => 4,
        b'P' => 5,
        b'E' => 6,
        b'Z' => 7,
        b'Y' => 8,
        b'R' => 9,
        b'Q' => 10,
        _ => return Err(()),
    };
    for _ in 0..power {
        value = value.saturating_mul(base);
    }
    if rest.len() > used {
        return Err(());
    }
    Ok(value)
}

fn parse_suffix_start(value: &str, base: u32) -> Result<u64, &'static str> {
    if value.is_empty() {
        return Ok(0);
    }
    let mut text = value.strip_prefix('+').unwrap_or(value);
    if base == 16 {
        if let Some(rest) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
            text = rest;
        }
    }
    u64::from_str_radix(text, base).map_err(|_| "invalid suffix start")
}

fn suffix_alphabet(kind: SuffixKind) -> &'static [u8] {
    match kind {
        SuffixKind::Hex => b"0123456789abcdef",
        SuffixKind::Numeric => b"0123456789",
        SuffixKind::Alpha => b"abcdefghijklmnopqrstuvwxyz",
    }
}

fn render_suffix(mut value: u64, alphabet: &[u8], width: usize) -> String {
    let mut buf = vec![alphabet[0]; width];
    let base = alphabet.len() as u64;
    for slot in buf.iter_mut().rev() {
        *slot = alphabet[(value % base) as usize];
        value /= base;
    }
    String::from_utf8(buf).unwrap_or_default()
}

fn auto_suffix(cfg: &Config, part_num: u64) -> String {
    let alphabet = suffix_alphabet(cfg.suffix_kind);
    let base = alphabet.len() as u64;
    let width0 = cfg.suffix_length as usize;
    let mut width = width0;
    let mut p = 1u64;
    for _ in 1..width {
        p = p.saturating_mul(base);
    }
    let mut lo = 0u64;
    while p <= u64::MAX / base && part_num >= p * base - base {
        lo = p * base - base;
        p *= base;
        width += 1;
    }
    let offset = part_num - lo;
    let mut out = String::new();
    for _ in 0..(width - width0) {
        out.push(*alphabet.last().unwrap() as char);
    }
    out.push_str(&render_suffix(offset, alphabet, width));
    out
}

fn generate_suffix(cfg: &Config, part_num: u64) -> Result<String, &'static str> {
    if cfg.suffix_auto {
        return Ok(auto_suffix(cfg, part_num));
    }
    let Some(value) = cfg.suffix_start.checked_add(part_num) else {
        return Err("output file suffixes exhausted");
    };
    let length = cfg.suffix_length as usize;
    if cfg.suffix_kind == SuffixKind::Alpha {
        let mut buf = Vec::new();
        if buf.try_reserve_exact(length).is_err() {
            return Err("memory exhausted");
        }
        buf.resize(length, b'a');
        let mut v = value;
        for slot in buf.iter_mut().rev() {
            *slot = b'a' + (v % 26) as u8;
            v /= 26;
        }
        if v > 0 {
            return Err("output file suffixes exhausted");
        }
        return Ok(String::from_utf8(buf).unwrap_or_default());
    }
    let base = if cfg.suffix_kind == SuffixKind::Hex {
        16
    } else {
        10
    };
    let s = if base == 16 {
        format!("{value:x}")
    } else {
        format!("{value}")
    };
    if s.len() > length {
        return Err("output file suffixes exhausted");
    }
    let mut out = String::new();
    if out.try_reserve_exact(length).is_err() {
        return Err("memory exhausted");
    }
    for _ in 0..(length - s.len()) {
        out.push('0');
    }
    out.push_str(&s);
    Ok(out)
}

fn output_name(cfg: &Config, part_num: u64) -> Result<String, SplitError> {
    let suffix = generate_suffix(cfg, part_num)?;
    Ok(format!("{}{suffix}{}", cfg.prefix, cfg.additional_suffix))
}

/// split.c create(): the --verbose line for an output about to open.
fn announce(cfg: &Config, filename: &str, stdout: &mut dyn Write) {
    if !cfg.verbose {
        return;
    }
    if cfg.filter_command.is_empty() {
        let _ = writeln!(stdout, "creating file {}", quoteaf(filename));
    } else {
        let _ = writeln!(stdout, "executing with FILE={}", fsutil::quotef(filename));
    }
}

/// Start the filter for one output with FILE set (the command line runs
/// through the platform shell, `$FILE` also substituted textually for
/// cmd.exe, as the 1.x body did).
fn spawn_filter(cfg: &Config, filename: &str, ctx: &Ctx) -> Result<Child, SplitError> {
    let cmd_str = cfg.filter_command.replace("$FILE", filename);
    #[cfg(windows)]
    let mut cmd = {
        // cmd.exe does not read MSVCRT backslash-escaped quotes: hand it
        // the command line verbatim behind /s /c so a filter such as
        // powershell -Command "..." keeps its own quoting (#1214 tests).
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd.exe");
        c.raw_arg(format!("/d /s /c \"{cmd_str}\""));
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = Command::new("sh");
        c.arg("-c").arg(&cmd_str);
        c
    };
    cmd.current_dir(&ctx.cwd)
        .env("FILE", filename)
        .stdin(Stdio::piped());
    cmd.spawn()
        .map_err(|_| SplitError::from("cannot run filter command"))
}

/// split.c closeout() for a filter: wait, and turn a failure into GNU's
/// diagnostic with the filter's own exit status.
fn reap_filter(cfg: &Config, filename: &str, mut child: Child) -> Result<(), SplitError> {
    drop(child.stdin.take());
    let status = child
        .wait()
        .map_err(|_| SplitError::from("waiting for child process"))?;
    if status.success() {
        return Ok(());
    }
    let code = status.code().unwrap_or(1);
    Err(SplitError {
        msg: format!(
            "with FILE={}, exit {code} from command: {}",
            fsutil::quotef(filename),
            cfg.filter_command
        ),
        status: if code > 0 { code as u32 } else { 1 },
    })
}

fn write_chunk(
    cfg: &Config,
    part_num: u64,
    chunk: &[u8],
    stdout: &mut dyn Write,
    ctx: &Ctx,
) -> Result<bool, SplitError> {
    let filename = output_name(cfg, part_num)?;
    if cfg.elide_empty && chunk.is_empty() {
        return Ok(false);
    }
    announce(cfg, &filename, stdout);

    if !cfg.filter_command.is_empty() {
        let mut child = spawn_filter(cfg, &filename, ctx)?;
        if let Some(stdin) = child.stdin.as_mut() {
            // a filter that stops reading early is not an error (EPIPE is
            // ignorable with --filter)
            let _ = stdin.write_all(chunk);
        }
        reap_filter(cfg, &filename, child)?;
        return Ok(true);
    }

    let resolved = fsutil::resolve(ctx, &filename);
    let mut out = File::create(resolved).map_err(|_| format!("cannot create '{filename}'"))?;
    out.write_all(chunk)
        .map_err(|_| format!("error writing '{filename}'"))?;
    Ok(true)
}

/// One output of the round-robin mode (split.c of_t).
enum RrOutput {
    Unopened,
    File(Box<dyn Write>),
    Filter(Child),
}

/// split.c lines_rr: stream records from `source` round robin into `n`
/// outputs, or (`k`) copy every n-th record starting at the k-th to
/// stdout. Outputs open lazily in order (the --verbose order) and stay
/// open; `-u` writes each record through at once instead of buffering.
fn lines_rr(
    cfg: &Config,
    k: Option<i64>,
    n: usize,
    source: &mut dyn Read,
    stdout: &mut dyn Write,
    ctx: &Ctx,
) -> Result<(), SplitError> {
    let sep = cfg.separator;
    let mut buf = vec![0u8; 64 * 1024];
    if let Some(k) = k {
        let mut line_no: i64 = 1;
        loop {
            let got = match source.read(&mut buf) {
                Ok(0) => break,
                Ok(got) => got,
                Err(_) => return Err("error reading from file".into()),
            };
            let mut pos = 0;
            while pos < got {
                let (end, next) = match buf[pos..got].iter().position(|&b| b == sep) {
                    Some(i) => (pos + i + 1, true),
                    None => (got, false),
                };
                if line_no == k {
                    stdout
                        .write_all(&buf[pos..end])
                        .map_err(|_| SplitError::from("write error"))?;
                    if cfg.unbuffered {
                        stdout
                            .flush()
                            .map_err(|_| SplitError::from("write error"))?;
                    }
                }
                if next {
                    line_no = if line_no as usize == n {
                        1
                    } else {
                        line_no + 1
                    };
                }
                pos = end;
            }
        }
        return Ok(());
    }

    // next_file_name for every output first: an exhausted suffix space
    // fails before any output exists
    let mut names = Vec::with_capacity(n);
    for i in 0..n {
        names.push(output_name(cfg, i as u64)?);
    }
    let mut outputs: Vec<RrOutput> = (0..n).map(|_| RrOutput::Unopened).collect();
    let open =
        |i: usize, outputs: &mut Vec<RrOutput>, stdout: &mut dyn Write| -> Result<(), SplitError> {
            if !matches!(outputs[i], RrOutput::Unopened) {
                return Ok(());
            }
            announce(cfg, &names[i], stdout);
            outputs[i] = if cfg.filter_command.is_empty() {
                let resolved = fsutil::resolve(ctx, &names[i]);
                let f =
                    File::create(resolved).map_err(|_| format!("cannot create '{}'", names[i]))?;
                if cfg.unbuffered {
                    RrOutput::File(Box::new(f))
                } else {
                    RrOutput::File(Box::new(BufWriter::new(f)))
                }
            } else {
                RrOutput::Filter(spawn_filter(cfg, &names[i], ctx)?)
            };
            Ok(())
        };

    let mut i_file = 0usize;
    let mut wrapped = false;
    let mut wrote = false;
    'read: loop {
        let got = match source.read(&mut buf) {
            Ok(0) => break,
            Ok(got) => got,
            Err(_) => return Err("error reading from file".into()),
        };
        let mut pos = 0;
        while pos < got {
            let (end, next) = match buf[pos..got].iter().position(|&b| b == sep) {
                Some(i) => (pos + i + 1, true),
                None => (got, false),
            };
            open(i_file, &mut outputs, stdout)?;
            let piece = &buf[pos..end];
            let ok = match &mut outputs[i_file] {
                RrOutput::File(w) => {
                    w.write_all(piece)
                        .map_err(|_| format!("error writing '{}'", names[i_file]))?;
                    true
                }
                // EPIPE from a filter that quit is ignorable
                RrOutput::Filter(child) => child
                    .stdin
                    .as_mut()
                    .is_some_and(|s| s.write_all(piece).and_then(|()| s.flush()).is_ok()),
                RrOutput::Unopened => false,
            };
            wrote |= ok;
            pos = end;
            if next {
                i_file += 1;
                if i_file == n {
                    wrapped = true;
                    // no filter accepted a record this round: stop reading
                    if !wrote {
                        break 'read;
                    }
                    wrote = false;
                    i_file = 0;
                }
            }
        }
    }

    // every chunk exists afterwards (unless elided); close in order, the
    // first failing filter decides the status
    let ceiling = if wrapped { n } else { i_file };
    let mut first_err: Option<SplitError> = None;
    for i in 0..n {
        if i >= ceiling && !cfg.elide_empty {
            open(i, &mut outputs, stdout)?;
        }
        match std::mem::replace(&mut outputs[i], RrOutput::Unopened) {
            RrOutput::File(mut w) => {
                w.flush()
                    .map_err(|_| format!("error writing '{}'", names[i]))?;
            }
            RrOutput::Filter(child) => {
                if let Err(e) = reap_filter(cfg, &names[i], child) {
                    first_err.get_or_insert(e);
                }
            }
            RrOutput::Unopened => {}
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Open the input operand (`None` is stdin); a failure is reported with
/// split.c's quoteaf wording and returned as the exit status.
fn open_input(
    cfg: &Config,
    ctx: &Ctx,
    stderr: &mut dyn Write,
) -> Result<Option<BufReader<File>>, u32> {
    if cfg.input_file.is_empty() || cfg.input_file == "-" {
        return Ok(None);
    }
    let resolved = fsutil::resolve(ctx, &cfg.input_file);
    let shown = quoteaf(&cfg.input_file);
    if fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
        let _ = writeln!(
            stderr,
            "split: cannot open {shown} for reading: Is a directory"
        );
        return Err(1);
    }
    match File::open(&resolved) {
        Ok(f) => Ok(Some(BufReader::new(f))),
        Err(e) => {
            let reason = fsutil::reason(&e);
            let _ = writeln!(stderr, "split: cannot open {shown} for reading: {reason}");
            Err(1)
        }
    }
}

fn collect_record_spans(input: &[u8], sep: u8) -> Vec<(usize, usize)> {
    let mut records = Vec::new();
    let mut pos = 0usize;
    while pos < input.len() {
        let next = input[pos..]
            .iter()
            .position(|&b| b == sep)
            .map(|rel| pos + rel);
        let end = next.map_or(input.len(), |i| i + 1);
        records.push((pos, end));
        pos = end;
    }
    records
}

pub fn split_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // Pre-extract ---io-blksize, -NUM, and --numeric-suffixes[=]/--hex-suffixes[=]
    let mut io_blksize_vals: Vec<String> = Vec::new();
    let mut numeric_lines_vals: Vec<i64> = Vec::new();
    let mut suffix_events: Vec<(SuffixKind, bool, String)> = Vec::new();
    let mut cleaned: Vec<OsString> = Vec::with_capacity(args.len());
    let mut after_dd = false;

    let mut expect_value = false;
    for arg in args {
        let s = arg.to_string_lossy();
        if expect_value {
            expect_value = false;
            cleaned.push(arg.clone());
            continue;
        }
        if !after_dd && s == "--" {
            after_dd = true;
            cleaned.push(arg.clone());
            continue;
        }
        if !after_dd {
            if let Some(v) = s.strip_prefix("---io-blksize=") {
                io_blksize_vals.push(v.to_string());
                continue;
            }
            if let Some(v) = s.strip_prefix("--numeric-suffixes=") {
                suffix_events.push((SuffixKind::Numeric, true, v.to_string()));
                continue;
            }
            if s == "--numeric-suffixes" || s == "-d" {
                suffix_events.push((SuffixKind::Numeric, false, String::new()));
                cleaned.push(arg.clone());
                continue;
            }
            if let Some(v) = s.strip_prefix("--hex-suffixes=") {
                suffix_events.push((SuffixKind::Hex, true, v.to_string()));
                continue;
            }
            if s == "--hex-suffixes" || s == "-x" {
                suffix_events.push((SuffixKind::Hex, false, String::new()));
                cleaned.push(arg.clone());
                continue;
            }
            if s.len() > 1 && s.starts_with('-') && !s.starts_with("--") {
                // split.c's optstring "0123456789C:a:b:del:n:t:ux": digits,
                // -d and -x may sit anywhere in a cluster (-d5, -5d, -dl 5)
                // and the digits of one argv element accumulate into the
                // obsolete -NUM line count (saturating). They are taken out
                // here; argopt sees the remaining letters in order.
                let chars: Vec<char> = s[1..].chars().collect();
                if chars
                    .iter()
                    .any(|c| c.is_ascii_digit() || *c == 'd' || *c == 'x')
                {
                    let mut kept = String::from("-");
                    let mut digits: Option<i64> = None;
                    let mut value_follows = false;
                    for (k, &c) in chars.iter().enumerate() {
                        if let Some(d) = c.to_digit(10) {
                            digits = Some(
                                digits
                                    .unwrap_or(0)
                                    .saturating_mul(10)
                                    .saturating_add(i64::from(d)),
                            );
                        } else if c == 'd' {
                            suffix_events.push((SuffixKind::Numeric, false, String::new()));
                        } else if c == 'x' {
                            suffix_events.push((SuffixKind::Hex, false, String::new()));
                        } else {
                            kept.push(c);
                            if "Cablnt".contains(c) {
                                // a value option takes the rest of the cluster
                                let rest: String = chars[k + 1..].iter().collect();
                                value_follows = rest.is_empty();
                                kept.push_str(&rest);
                                break;
                            }
                        }
                    }
                    if let Some(v) = digits {
                        numeric_lines_vals.push(v);
                    }
                    if kept.len() > 1 {
                        cleaned.push(OsString::from(kept));
                        expect_value = value_follows;
                    }
                    continue;
                }
            }
        }
        if !after_dd
            && (matches!(
                s.as_ref(),
                "-b" | "--bytes"
                    | "-C"
                    | "--line-bytes"
                    | "-l"
                    | "--lines"
                    | "-n"
                    | "--number"
                    | "-a"
                    | "--suffix-length"
                    | "--additional-suffix"
                    | "--filter"
                    | "-t"
                    | "--separator"
            ))
        {
            expect_value = true;
        }
        cleaned.push(arg.clone());
    }

    let parsed = match argopt::parse("split", &cleaned, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(
            io.stdout,
            "{HELP}{}",
            gnuhelp::footer("split", "split invocation")
        );
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("split", AUTHORS)
        );
        return Ok(0);
    }
    let utf8 = utf8_locale(ctx);

    if parsed.positionals.len() > 2 {
        let extra = parsed.positionals[2].to_string_lossy();
        let _ = writeln!(io.stderr, "split: extra operand {}", quote(&extra, utf8));
        let _ = writeln!(io.stderr, "Try 'split --help' for more information.");
        return Ok(1);
    }

    let bytes_count = parsed.events.iter().filter(|e| e.key == "bytes").count();
    let line_bytes_count = parsed
        .events
        .iter()
        .filter(|e| e.key == "line-bytes")
        .count();
    let lines_count = parsed.events.iter().filter(|e| e.key == "lines").count();
    let number_count = parsed.events.iter().filter(|e| e.key == "number").count();
    // every -NUM is one digits mode (a later element restarts the count)
    let total_modes = bytes_count
        + line_bytes_count
        + lines_count
        + number_count
        + usize::from(!numeric_lines_vals.is_empty());
    if total_modes > 1 {
        let _ = writeln!(io.stderr, "split: cannot split in more than one way");
        let _ = writeln!(io.stderr, "Try 'split --help' for more information.");
        return Ok(1);
    }

    let mut cfg = Config {
        mode: Mode::Lines,
        chunk_size: 0,
        chunk_lines: 1000,
        num_chunks: 0,
        selected_chunk: None,
        number_mode: NumberMode::ApproximateBytes,
        suffix_kind: SuffixKind::Alpha,
        suffix_length: 2,
        suffix_length_explicit: false,
        suffix_auto: true,
        suffix_start: 0,
        suffix_start_explicit: false,
        additional_suffix: String::new(),
        prefix: "x".to_string(),
        input_file: "-".to_string(),
        filter_command: String::new(),
        elide_empty: false,
        verbose: false,
        separator: b'\n',
        unbuffered: false,
    };

    if let Some(b_opt) = parsed.value_of("bytes") {
        match parse_size(b_opt) {
            Ok(v) if v > 0 => {
                cfg.chunk_size = v;
                cfg.mode = Mode::Bytes;
            }
            _ => {
                let _ = writeln!(
                    io.stderr,
                    "split: {}",
                    quoted_number_error(
                        "invalid number of bytes",
                        b_opt,
                        strtoint_errno(b_opt),
                        utf8
                    )
                );
                return Ok(1);
            }
        }
    }

    if let Some(c_opt) = parsed.value_of("line-bytes") {
        match parse_size(c_opt) {
            Ok(v) if v > 0 => {
                cfg.chunk_size = v;
                cfg.mode = Mode::LineBytes;
            }
            _ => {
                let _ = writeln!(
                    io.stderr,
                    "split: {}",
                    quoted_number_error(
                        "invalid number of lines",
                        c_opt,
                        strtoint_errno(c_opt),
                        utf8
                    )
                );
                return Ok(1);
            }
        }
    }

    if let Some(l_opt) = parsed.value_of("lines") {
        match parse_positive_units(l_opt) {
            Ok(v) if v > 0 => {
                cfg.chunk_lines = v;
                cfg.mode = Mode::Lines;
            }
            _ => {
                let _ = writeln!(
                    io.stderr,
                    "split: {}",
                    quoted_number_error(
                        "invalid number of lines",
                        l_opt,
                        strtoint_errno(l_opt),
                        utf8
                    )
                );
                return Ok(1);
            }
        }
    }

    if let Some(&nl) = numeric_lines_vals.last() {
        if nl <= 0 {
            let _ = writeln!(
                io.stderr,
                "split: {}",
                quoted_number_error(
                    "invalid number of lines",
                    &nl.to_string(),
                    NumberErrno::None,
                    utf8
                )
            );
            return Ok(1);
        }
        cfg.chunk_lines = nl;
        cfg.mode = Mode::Lines;
    }

    if let Some(n_opt) = parsed.value_of("number") {
        let mut val = n_opt.trim_start();
        let mut line_mode = false;
        let mut round_robin = false;
        if let Some(rest) = val.strip_prefix("l/") {
            line_mode = true;
            val = rest;
        } else if let Some(rest) = val.strip_prefix("r/") {
            round_robin = true;
            val = rest;
        }
        let fail_chunks = |arg: &str| {
            quoted_number_error("invalid number of chunks", arg, strtoint_errno(arg), utf8)
        };
        let head = scan_intmax(val);
        let rest = &val[head.consumed..];
        if head.any_digits && !head.overflow && rest.starts_with('/') {
            let k_text = &val[..head.consumed];
            let n_text = &rest[1..];
            let Ok(n_val) = parse_positive_units(n_text) else {
                let _ = writeln!(io.stderr, "split: {}", fail_chunks(n_text));
                return Ok(1);
            };
            if head.value <= 0 || head.value > n_val {
                let _ = writeln!(
                    io.stderr,
                    "split: {}",
                    quoted_number_error("invalid chunk number", k_text, NumberErrno::None, utf8)
                );
                return Ok(1);
            }
            cfg.selected_chunk = Some(head.value);
            cfg.num_chunks = n_val;
        } else {
            if !head.any_digits || !rest.is_empty() || head.value <= 0 {
                let _ = writeln!(io.stderr, "split: {}", fail_chunks(val));
                return Ok(1);
            }
            cfg.num_chunks = head.value;
        }
        cfg.mode = Mode::Number;
        cfg.number_mode = if round_robin {
            NumberMode::RoundRobin
        } else if line_mode {
            NumberMode::PreserveRecords
        } else {
            NumberMode::ApproximateBytes
        };
    }

    if let Some((kind, explicit, start_str)) = suffix_events.last() {
        cfg.suffix_kind = *kind;
        let base = if *kind == SuffixKind::Hex { 16 } else { 10 };
        match parse_suffix_start(start_str, base) {
            Ok(v) => {
                cfg.suffix_start = v;
                cfg.suffix_start_explicit = *explicit;
            }
            Err(e) => {
                let _ = writeln!(io.stderr, "split: {e}");
                return Ok(1);
            }
        }
    }

    if let Some(a_opt) = parsed.value_of("suffix-length") {
        let scan = scan_intmax(a_opt);
        let errnum = if scan.overflow {
            NumberErrno::Overflow
        } else if !scan.any_digits || scan.consumed != a_opt.len() {
            NumberErrno::None
        } else if scan.value < 0 {
            NumberErrno::Range
        } else {
            NumberErrno::None
        };
        if scan.overflow || !scan.any_digits || scan.consumed != a_opt.len() || scan.value < 0 {
            let _ = writeln!(
                io.stderr,
                "split: {}",
                quoted_number_error("invalid suffix length", a_opt, errnum, utf8)
            );
            return Ok(1);
        }
        cfg.suffix_length = scan.value;
        cfg.suffix_length_explicit = cfg.suffix_length != 0;
        if cfg.suffix_length == 0 {
            cfg.suffix_length = 2;
        }
    }
    cfg.suffix_auto =
        !cfg.suffix_length_explicit && !cfg.suffix_start_explicit && cfg.num_chunks == 0;

    if cfg.num_chunks > 0 {
        let alphabet_len = match cfg.suffix_kind {
            SuffixKind::Alpha => 26i64,
            SuffixKind::Hex => 16i64,
            SuffixKind::Numeric => 10i64,
        };
        let mut n_units_end = cfg.num_chunks - 1;
        if cfg.suffix_start_explicit && cfg.suffix_start < (cfg.num_chunks as u64) {
            let s = (cfg.suffix_start.min(i64::MAX as u64)) as i64;
            n_units_end = s.saturating_add(n_units_end);
        }
        let mut needed = 0i64;
        loop {
            needed += 1;
            n_units_end /= alphabet_len;
            if n_units_end == 0 {
                break;
            }
        }
        if cfg.suffix_length_explicit {
            if cfg.suffix_length < needed {
                let needed_s = needed.to_string();
                let msg = winux_core::i18n::format_with_fallback(
                    ctx.host.message("command.split.error.suffix_length_min"),
                    format!("the suffix length needs to be at least {needed}"),
                    &[("0", &needed_s)],
                );
                let _ = writeln!(io.stderr, "split: {msg}");
                return Ok(1);
            }
        } else {
            cfg.suffix_length = needed.max(2);
        }
    }

    cfg.additional_suffix = parsed
        .value_of("additional-suffix")
        .unwrap_or("")
        .to_string();
    if cfg.additional_suffix.contains(['/', '\\']) {
        let _ = writeln!(io.stderr, "split: additional suffix must not contain slash");
        return Ok(1);
    }

    for blk in &io_blksize_vals {
        match parse_size(blk) {
            Ok(v) if v > 0 => {}
            _ => {
                let _ = writeln!(
                    io.stderr,
                    "split: {}",
                    quoted_number_error("invalid IO block size", blk, strtoint_errno(blk), utf8)
                );
                return Ok(1);
            }
        }
    }

    cfg.filter_command = parsed.value_of("filter").unwrap_or("").to_string();
    cfg.elide_empty = parsed.has("elide-empty-files");
    cfg.verbose = parsed.has("verbose");
    cfg.unbuffered = parsed.has("unbuffered");

    if parsed.has("separator") {
        let mut sep_opt: Option<&str> = None;
        for ev in &parsed.events {
            if ev.key == "separator" {
                let v = ev.value.as_deref().unwrap_or("");
                if let Some(prev) = sep_opt {
                    if prev != v {
                        let _ =
                            writeln!(io.stderr, "split: multiple separator characters specified");
                        return Ok(1);
                    }
                }
                sep_opt = Some(v);
            }
        }
        let s = sep_opt.unwrap_or("");
        if s.is_empty() {
            let _ = writeln!(io.stderr, "split: empty record separator");
            return Ok(1);
        } else if s == "\\0" {
            cfg.separator = 0;
        } else if s.len() == 1 {
            cfg.separator = s.as_bytes()[0];
        } else {
            let _ = writeln!(
                io.stderr,
                "split: multi-character separator {}",
                quote(s, utf8)
            );
            return Ok(1);
        }
    }

    if let Some(pos0) = parsed.positionals.first() {
        let arg = pos0.to_string_lossy();
        if glob::contains_wildcard(&arg) {
            if let Some(files) = glob::glob_expand_in(ctx, &arg) {
                if !files.is_empty() {
                    if files.len() != 1 {
                        let _ = writeln!(
                            io.stderr,
                            "split: wildcard input must match exactly one file"
                        );
                        return Ok(1);
                    }
                    cfg.input_file = files[0].clone();
                } else {
                    cfg.input_file = arg.into_owned();
                }
            } else {
                cfg.input_file = arg.into_owned();
            }
        } else {
            cfg.input_file = arg.into_owned();
        }
    }

    if let Some(pos1) = parsed.positionals.get(1) {
        cfg.prefix = pos1.to_string_lossy().into_owned();
    }

    // -n r/[K/]N streams (split.c lines_rr), -u included.
    if cfg.mode == Mode::Number && cfg.number_mode == NumberMode::RoundRobin {
        let mut file_reader = match open_input(&cfg, ctx, &mut *io.stderr) {
            Ok(r) => r,
            Err(rc) => return Ok(rc),
        };
        let source: &mut dyn Read = match file_reader.as_mut() {
            Some(r) => r,
            None => &mut io.stdin,
        };
        let n = cfg.num_chunks as usize;
        return match lines_rr(&cfg, cfg.selected_chunk, n, source, &mut *io.stdout, ctx) {
            Ok(()) => Ok(0),
            Err(e) => {
                let _ = writeln!(io.stderr, "split: {}", e.msg);
                Ok(e.status)
            }
        };
    }

    // Stream common fixed-size modes without filter.
    if cfg.filter_command.is_empty()
        && matches!(cfg.mode, Mode::Lines | Mode::Bytes | Mode::LineBytes)
    {
        let mut file_reader = match open_input(&cfg, ctx, &mut *io.stderr) {
            Ok(r) => r,
            Err(rc) => return Ok(rc),
        };
        let stdout = &mut io.stdout;
        let stderr = &mut io.stderr;
        let source: &mut dyn Read = match file_reader.as_mut() {
            Some(r) => r,
            None => &mut io.stdin,
        };

        let mut part_num = 0u64;
        let mut chunk: Vec<u8> = Vec::new();
        let mut records = 0i64;
        let mut buf = [0u8; 64 * 1024];

        let flush = |chunk: &mut Vec<u8>,
                     part_num: &mut u64,
                     records: &mut i64,
                     stdout: &mut dyn Write|
         -> Result<(), SplitError> {
            if chunk.is_empty() {
                return Ok(());
            }
            if write_chunk(&cfg, *part_num, chunk, stdout, ctx)? {
                *part_num += 1;
            }
            chunk.clear();
            *records = 0;
            Ok(())
        };

        if cfg.mode == Mode::Bytes {
            let limit = cfg.chunk_size as usize;
            loop {
                match source.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for &b in &buf[..n] {
                            chunk.push(b);
                            if chunk.len() == limit {
                                if let Err(e) =
                                    flush(&mut chunk, &mut part_num, &mut records, stdout)
                                {
                                    let _ = writeln!(stderr, "split: {}", e.msg);
                                    return Ok(e.status);
                                }
                            }
                        }
                    }
                    Err(_) => {
                        let _ = writeln!(stderr, "split: error reading from file");
                        return Ok(1);
                    }
                }
            }
        } else {
            let mut record: Vec<u8> = Vec::new();
            let limit = cfg.chunk_size as usize;
            let add_record = |rec: &[u8],
                              chunk: &mut Vec<u8>,
                              part_num: &mut u64,
                              records: &mut i64,
                              stdout: &mut dyn Write|
             -> Result<(), SplitError> {
                if !chunk.is_empty() && chunk.len() + rec.len() > limit {
                    flush(chunk, part_num, records, stdout)?;
                }
                if rec.len() <= limit {
                    chunk.extend_from_slice(rec);
                    return Ok(());
                }
                let mut pos = 0usize;
                if !chunk.is_empty() {
                    let take = limit - chunk.len();
                    chunk.extend_from_slice(&rec[..take]);
                    pos = take;
                    flush(chunk, part_num, records, stdout)?;
                }
                while rec.len() - pos >= limit {
                    chunk.extend_from_slice(&rec[pos..pos + limit]);
                    pos += limit;
                    flush(chunk, part_num, records, stdout)?;
                }
                chunk.extend_from_slice(&rec[pos..]);
                Ok(())
            };

            loop {
                match source.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        for &b in &buf[..n] {
                            record.push(b);
                            if b != cfg.separator {
                                continue;
                            }
                            if cfg.mode == Mode::Lines {
                                chunk.extend_from_slice(&record);
                                record.clear();
                                records += 1;
                                if records >= cfg.chunk_lines {
                                    if let Err(e) =
                                        flush(&mut chunk, &mut part_num, &mut records, stdout)
                                    {
                                        let _ = writeln!(stderr, "split: {}", e.msg);
                                        return Ok(e.status);
                                    }
                                }
                            } else {
                                if let Err(e) = add_record(
                                    &record,
                                    &mut chunk,
                                    &mut part_num,
                                    &mut records,
                                    stdout,
                                ) {
                                    let _ = writeln!(stderr, "split: {}", e.msg);
                                    return Ok(e.status);
                                }
                                record.clear();
                            }
                        }
                    }
                    Err(_) => {
                        let _ = writeln!(stderr, "split: error reading from file");
                        return Ok(1);
                    }
                }
            }
            if !record.is_empty() {
                if cfg.mode == Mode::LineBytes {
                    if let Err(e) =
                        add_record(&record, &mut chunk, &mut part_num, &mut records, stdout)
                    {
                        let _ = writeln!(stderr, "split: {}", e.msg);
                        return Ok(e.status);
                    }
                } else {
                    chunk.extend_from_slice(&record);
                }
            }
        }
        if let Err(e) = flush(&mut chunk, &mut part_num, &mut records, stdout) {
            let _ = writeln!(stderr, "split: {}", e.msg);
            return Ok(e.status);
        }
        return Ok(0);
    }

    // In-memory path for --filter or -n (Number) mode.
    let mut input: Vec<u8> = Vec::new();
    if cfg.input_file.is_empty() || cfg.input_file == "-" {
        if io.stdin.read_to_end(&mut input).is_err() {
            let _ = writeln!(io.stderr, "split: error reading from file");
            return Ok(1);
        }
    } else {
        let opened = match open_input(&cfg, ctx, &mut *io.stderr) {
            Ok(r) => r,
            Err(rc) => return Ok(rc),
        };
        if let Some(mut reader) = opened {
            if reader.read_to_end(&mut input).is_err() {
                let _ = writeln!(io.stderr, "split: error reading from file");
                return Ok(1);
            }
        }
    }

    if input.is_empty() && cfg.mode != Mode::Number {
        return Ok(0);
    }

    let mut part_num = 0u64;
    if cfg.mode == Mode::Number {
        match cfg.number_mode {
            NumberMode::PreserveRecords => {
                let records = collect_record_spans(&input, cfg.separator);
                let total_bytes = input.len();
                let n = cfg.num_chunks as usize;
                let base = total_bytes / n;
                let rem = total_bytes % n;
                let range_start = |i: usize| i * base + i.min(rem);
                let record_chunk = |index: i64| -> &[u8] {
                    let lo = range_start(index as usize);
                    let hi = range_start(index as usize + 1);
                    let mut start: Option<usize> = None;
                    let mut end = 0usize;
                    for &(rs, re) in &records {
                        if rs >= lo && rs < hi {
                            if start.is_none() {
                                start = Some(rs);
                            }
                            end = re;
                        }
                    }
                    match start {
                        Some(s) => &input[s..end],
                        None => &[],
                    }
                };
                if let Some(sel) = cfg.selected_chunk {
                    io.stdout.write_all(record_chunk(sel - 1))?;
                } else {
                    for i in 0..cfg.num_chunks {
                        match write_chunk(&cfg, part_num, record_chunk(i), &mut io.stdout, ctx) {
                            Ok(true) => part_num += 1,
                            Ok(false) => {}
                            Err(e) => {
                                let _ = writeln!(io.stderr, "split: {}", e.msg);
                                return Ok(e.status);
                            }
                        }
                    }
                }
            }
            // streamed by lines_rr before the input is read into memory
            NumberMode::RoundRobin => {}
            NumberMode::ApproximateBytes => {
                let total_bytes = input.len();
                let n = cfg.num_chunks as usize;
                let base = total_bytes / n;
                let rem = total_bytes % n;
                let range_start = |i: usize| i * base + i.min(rem);
                let byte_chunk = |index: i64| -> &[u8] {
                    let start = range_start(index as usize);
                    let end = range_start(index as usize + 1).min(total_bytes);
                    if start >= total_bytes {
                        &[]
                    } else {
                        &input[start..end]
                    }
                };
                if let Some(sel) = cfg.selected_chunk {
                    io.stdout.write_all(byte_chunk(sel - 1))?;
                } else {
                    for i in 0..cfg.num_chunks {
                        match write_chunk(&cfg, part_num, byte_chunk(i), &mut io.stdout, ctx) {
                            Ok(true) => part_num += 1,
                            Ok(false) => {}
                            Err(e) => {
                                let _ = writeln!(io.stderr, "split: {}", e.msg);
                                return Ok(e.status);
                            }
                        }
                    }
                }
            }
        }
    } else if cfg.mode == Mode::Lines {
        let mut start = 0usize;
        let mut lines_in_chunk = 0i64;
        let mut pos = 0usize;
        while pos < input.len() {
            let next = input[pos..]
                .iter()
                .position(|&b| b == cfg.separator)
                .map(|r| pos + r);
            let record_end = next.map_or(input.len(), |i| i + 1);
            lines_in_chunk += 1;
            pos = record_end;
            if lines_in_chunk == cfg.chunk_lines || pos == input.len() {
                match write_chunk(
                    &cfg,
                    part_num,
                    &input[start..record_end],
                    &mut io.stdout,
                    ctx,
                ) {
                    Ok(true) => part_num += 1,
                    Ok(false) => {}
                    Err(e) => {
                        let _ = writeln!(io.stderr, "split: {}", e.msg);
                        return Ok(e.status);
                    }
                }
                start = record_end;
                lines_in_chunk = 0;
            }
        }
    } else if cfg.mode == Mode::Bytes {
        let mut pos = 0usize;
        while pos < input.len() {
            let chunk_size = (cfg.chunk_size as usize).min(input.len() - pos);
            match write_chunk(
                &cfg,
                part_num,
                &input[pos..pos + chunk_size],
                &mut io.stdout,
                ctx,
            ) {
                Ok(true) => part_num += 1,
                Ok(false) => {}
                Err(e) => {
                    let _ = writeln!(io.stderr, "split: {}", e.msg);
                    return Ok(e.status);
                }
            }
            pos += chunk_size;
        }
    } else {
        let mut pos = 0usize;
        while pos < input.len() {
            let start = pos;
            let mut used = 0usize;
            while pos < input.len() {
                let next = input[pos..]
                    .iter()
                    .position(|&b| b == cfg.separator)
                    .map(|r| pos + r);
                let record_end = next.map_or(input.len(), |i| i + 1);
                let record_size = record_end - pos;
                let limit = cfg.chunk_size as usize;
                if record_size > limit {
                    if used == 0 {
                        pos += limit;
                    }
                    break;
                }
                if used != 0 && used + record_size > limit {
                    break;
                }
                used += record_size;
                pos = record_end;
                if used == limit {
                    break;
                }
            }
            match write_chunk(&cfg, part_num, &input[start..pos], &mut io.stdout, ctx) {
                Ok(true) => part_num += 1,
                Ok(false) => {}
                Err(e) => {
                    let _ = writeln!(io.stderr, "split: {}", e.msg);
                    return Ok(e.status);
                }
            }
        }
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn lines_and_numeric_suffixes() {
        let sc = ScratchCtx::new("split-lines");
        let ctx = sc.ctx();
        let mut io = MemIo::new("a\nb\nc\nd\ne\n");
        let args = vec![
            OsString::from("-l"),
            OsString::from("2"),
            OsString::from("-d"),
            OsString::from("-"),
            OsString::from("p_"),
        ];
        assert_eq!(split_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(std::fs::read_to_string(sc.path("p_00")).unwrap(), "a\nb\n");
        assert_eq!(std::fs::read_to_string(sc.path("p_01")).unwrap(), "c\nd\n");
        assert_eq!(std::fs::read_to_string(sc.path("p_02")).unwrap(), "e\n");
    }

    #[test]
    fn number_modes_and_selected_chunk() {
        let sc = ScratchCtx::new("split-num");
        let ctx = sc.ctx();
        let mut io = MemIo::new("0123456789");
        let args = vec![OsString::from("-n"), OsString::from("1/3")];
        assert_eq!(split_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(io.out(), "0123");

        let mut io2 = MemIo::new("");
        let args2 = vec![
            OsString::from("-a"),
            OsString::from("-1"),
            OsString::from("in.txt"),
        ];
        assert_eq!(split_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 1);
        assert!(io2
            .err()
            .contains("invalid suffix length: '-1': Numerical result out of range"));
    }

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let ctx = sc.ctx();
        let mut io = MemIo::new(stdin);
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = split_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    fn sizes(sc: &ScratchCtx) -> Vec<(String, u64)> {
        let mut v: Vec<(String, u64)> = std::fs::read_dir(&sc.dir)
            .unwrap()
            .flatten()
            .map(|e| {
                let len = e.metadata().unwrap().len();
                (e.file_name().to_string_lossy().into_owned(), len)
            })
            .collect();
        v.sort();
        v
    }

    #[test]
    fn help_and_version_are_gnu_text() {
        let sc = ScratchCtx::new("split-help");
        let (rc, out, _) = run_in(&sc, &["--help"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with(
            "Usage: split [OPTION]... [FILE [PREFIX]]\nOutput pieces of FILE to PREFIXaa, PREFIXab, ...;\n"
        ));
        assert!(out.contains(
            "  -u, --unbuffered        immediately copy input to output with '-n r/...'\n"
        ));
        assert!(out.contains(
            "Units are K,M,G,T,P,E,Z,Y,R,Q (powers of 1024) or KB,MB,... (powers of 1000).\n"
        ));
        assert!(out.ends_with("or available locally via: info '(coreutils) split invocation'\n"));
        let (rc, out, _) = run_in(&sc, &["--version"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("split (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by Torbj\u{f6}rn Granlund and Richard M. Stallman.\n"));
    }

    #[test]
    fn size_units_follow_xstrtoimax() {
        assert_eq!(parse_size("1kB"), Ok(1000));
        assert_eq!(parse_size("1mB"), Ok(1_000_000));
        assert_eq!(parse_size("1KB"), Ok(1000));
        assert_eq!(parse_size("1kD"), Ok(1000));
        assert_eq!(parse_size("1kiB"), Ok(1024));
        assert_eq!(parse_size("1KiB"), Ok(1024));
        assert_eq!(parse_size("1miB"), Ok(1 << 20));
        assert_eq!(parse_size("2b"), Ok(1024));
        assert_eq!(parse_size("K"), Ok(1024));
        assert_eq!(parse_size("kB"), Ok(1000));
        assert_eq!(parse_size(" 5"), Ok(5));
        assert_eq!(parse_size("+5"), Ok(5));
        assert_eq!(parse_size("1Q"), Ok(i64::MAX));
        assert_eq!(parse_size("1ZB"), Ok(i64::MAX));
        assert_eq!(parse_size("99999999999999999999"), Ok(i64::MAX));
        for bad in [
            "1g", "1gB", "1giB", "1t", "1tB", "1pB", "1eB", "1B", "1bB", "1c", "1w", "0x10", "1e3",
            "1Kx", "",
        ] {
            assert_eq!(parse_size(bad), Err(()), "{bad}");
        }
        let sc = ScratchCtx::new("split-units");
        let data = "x".repeat(3000);
        assert_eq!(run_in(&sc, &["-b", "1kB"], &data).0, 0);
        assert_eq!(
            sizes(&sc),
            vec![
                ("xaa".into(), 1000),
                ("xab".into(), 1000),
                ("xac".into(), 1000)
            ]
        );
        let (rc, _, err) = run_in(&sc, &["-b", "1gB"], &data);
        assert_eq!(rc, 1);
        assert_eq!(err, "split: invalid number of bytes: '1gB'\n");
        let (rc, _, err) = run_in(&sc, &["-b", "99999999999999999999x"], &data);
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "split: invalid number of bytes: '99999999999999999999x': Numerical result out of range\n"
        );
        let (_, _, err) = run_in(&sc, &["-C", "1gB"], &data);
        assert_eq!(err, "split: invalid number of lines: '1gB'\n");
    }

    #[test]
    fn diagnostics_quote_like_gnulib() {
        let sc = ScratchCtx::new("split-quote");
        let (rc, _, err) = run_in(&sc, &["-t", "a'b"], "x\n");
        assert_eq!(rc, 1);
        assert_eq!(err, "split: multi-character separator 'a\\'b'\n");
        assert_eq!(
            run_in(&sc, &["-t", "\t\t"], "x\n").2,
            "split: multi-character separator '\\t\\t'\n"
        );
        assert_eq!(
            run_in(&sc, &["-t", "a\\"], "x\n").2,
            "split: multi-character separator 'a\\\\'\n"
        );
        assert_eq!(quote("a\u{e9}", false), "'a\\303\\251'");
        assert_eq!(quote("a\u{e9}", true), "'a\u{e9}'");
        assert_eq!(
            run_in(&sc, &["-b", "a'b"], "x\n").2,
            "split: invalid number of bytes: 'a\\'b'\n"
        );
        let (_, _, err) = run_in(&sc, &["-", "p", "q"], "x\n");
        assert_eq!(
            err,
            "split: extra operand 'q'\nTry 'split --help' for more information.\n"
        );
    }

    #[test]
    fn verbose_names_use_quoteaf() {
        let sc = ScratchCtx::new("split-verbose");
        let (rc, out, _) = run_in(&sc, &["-l", "2", "--verbose", "-", "x"], "l1\nl2\nl3\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "creating file 'xaa'\ncreating file 'xab'\n");
        let (_, out, _) = run_in(&sc, &["-l", "2", "--verbose", "-", "a'b"], "l1\nl2\nl3\n");
        assert_eq!(out, "creating file \"a'baa\"\ncreating file \"a'bab\"\n");
        let (_, out, _) = run_in(&sc, &["-l", "2", "--verbose", "-", "a b"], "l1\n");
        assert_eq!(out, "creating file 'a baa'\n");
    }

    #[cfg(windows)]
    #[test]
    fn failing_filter_reports_its_status() {
        let sc = ScratchCtx::new("split-filter");
        let (rc, out, err) = run_in(&sc, &["-l", "1", "--filter=exit 3"], "a\nb\n");
        assert_eq!(rc, 3);
        assert_eq!(out, "");
        assert_eq!(err, "split: with FILE=xaa, exit 3 from command: exit 3\n");
        let (rc, out, err) = run_in(&sc, &["-l", "1", "--verbose", "--filter=exit 0"], "a\nb\n");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "executing with FILE=xaa\nexecuting with FILE=xab\n");
        let (rc, _, err) = run_in(&sc, &["-n", "r/2", "--filter=exit 4"], "a\nb\nc\n");
        assert_eq!(rc, 4);
        assert_eq!(err, "split: with FILE=xaa, exit 4 from command: exit 4\n");
    }

    #[test]
    fn clusters_mix_digits_and_suffix_flags() {
        let input: String = (1..=12).map(|i| format!("{i}\n")).collect();
        // -d5: numeric suffixes plus the obsolete 5-line count
        let sc = ScratchCtx::new("split-d5");
        assert_eq!(run_in(&sc, &["-d5"], &input).0, 0);
        assert_eq!(
            std::fs::read_to_string(sc.path("x00")).unwrap(),
            "1\n2\n3\n4\n5\n"
        );
        assert_eq!(std::fs::read_to_string(sc.path("x02")).unwrap(), "11\n12\n");
        // -dl 5: the flag, then -l taking the next argument
        let sc = ScratchCtx::new("split-dl");
        assert_eq!(run_in(&sc, &["-dl", "5"], &input).0, 0);
        assert_eq!(
            std::fs::read_to_string(sc.path("x01")).unwrap(),
            "6\n7\n8\n9\n10\n"
        );
        // -1 -2: a later element restarts the count, no mode conflict
        let sc = ScratchCtx::new("split-digits");
        assert_eq!(run_in(&sc, &["-1", "-2"], "a\nb\nc\n").0, 0);
        assert_eq!(std::fs::read_to_string(sc.path("xaa")).unwrap(), "a\nb\n");
        // a letter split does not know is still diagnosed in order
        let (rc, _, err) = run_in(&sc, &["-dfoo"], "a\n");
        assert_eq!(rc, 1);
        assert!(err.contains("invalid option -- 'f'"));
        let (rc, _, err) = run_in(&sc, &["-5", "-l", "3"], "a\n");
        assert_eq!(rc, 1);
        assert!(err.contains("cannot split in more than one way"));
    }

    #[cfg(windows)]
    #[test]
    fn filter_command_line_keeps_its_quotes() {
        let sc = ScratchCtx::new("split-filter-quotes");
        let (rc, _, err) = run_in(&sc, &["-l", "1", "--filter=cmd /c \"exit 5\""], "a\n");
        assert_eq!(rc, 5);
        assert_eq!(
            err,
            "split: with FILE=xaa, exit 5 from command: cmd /c \"exit 5\"\n"
        );
    }

    #[test]
    fn round_robin_streams_with_and_without_u() {
        let input = "l1\nl2\nl3\nl4\nl5\n";
        for u in [false, true] {
            let sc = ScratchCtx::new("split-rr");
            let mut args = vec!["-n", "r/2"];
            if u {
                args.insert(0, "-u");
            }
            assert_eq!(run_in(&sc, &args, input).0, 0);
            assert_eq!(
                std::fs::read_to_string(sc.path("xaa")).unwrap(),
                "l1\nl3\nl5\n"
            );
            assert_eq!(std::fs::read_to_string(sc.path("xab")).unwrap(), "l2\nl4\n");
            let mut args = vec!["-n", "r/2/2"];
            if u {
                args.insert(0, "-u");
            }
            assert_eq!(run_in(&sc, &args, input).1, "l2\nl4\n");
        }
        // fewer records than chunks: the rest exist empty unless -e
        let sc = ScratchCtx::new("split-rr-empty");
        let (_, out, _) = run_in(&sc, &["--verbose", "-n", "r/4"], "a\nb\n");
        assert_eq!(
            out,
            "creating file 'xaa'\ncreating file 'xab'\ncreating file 'xac'\ncreating file 'xad'\n"
        );
        assert_eq!(
            sizes(&sc),
            vec![
                ("xaa".into(), 2),
                ("xab".into(), 2),
                ("xac".into(), 0),
                ("xad".into(), 0)
            ]
        );
        let sc = ScratchCtx::new("split-rr-elide");
        assert_eq!(run_in(&sc, &["-e", "-n", "r/4"], "a\nb\n").0, 0);
        assert_eq!(sizes(&sc), vec![("xaa".into(), 2), ("xab".into(), 2)]);
        // a record without its separator still lands whole
        let sc = ScratchCtx::new("split-rr-tail");
        assert_eq!(run_in(&sc, &["-u", "-n", "r/2"], "a\nb\nc").0, 0);
        assert_eq!(std::fs::read_to_string(sc.path("xaa")).unwrap(), "a\nc");
    }
}
