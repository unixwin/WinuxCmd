//! `split` — split a file into pieces (`#1488`).
//!
//! Ported from `src/commands/split.cpp` (`std`-only, explicit `Io`/`Ctx`).
//! Supports `-l`/`-NUM` (lines), `-b` (bytes), `-C` (line-bytes),
//! `-n` (`N`, `k/N`, `l/N`, `l/k/N`, `r/N`, `r/k/N`), `-d`/`-x` suffixes
//! with auto-widening and `-a`, `--additional-suffix`, `--filter`, `-e`,
//! `-t`, `-u`, `--verbose`, and `---io-blksize`.

use std::ffi::OsString;
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
#[cfg(windows)]
use std::os::windows::process::CommandExt as _;
use std::process::{Command, Stdio};

use winux_core::{usage_error, CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
#[cfg(windows)]
use crate::childproc;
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

const HELP: &str = r#"Usage: split [OPTION]... [FILE [PREFIX]]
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
                            '\0' (zero) specifies the NUL character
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

GNU coreutils online help: <https://www.gnu.org/software/coreutils/>
Report any translation bugs to <https://translationproject.org/team/>
Full documentation <https://www.gnu.org/software/coreutils/split>
or available locally via: info '(coreutils) split invocation'
"#;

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
    unbuffered: bool,
    verbose: bool,
    separator: u8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumberErrno {
    None,
    Range,
    Overflow,
}

fn quoted_number_error(msgid: &str, arg: &str, errnum: NumberErrno) -> String {
    let mut message = format!("{msgid}: '{arg}'");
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

fn parse_size(size_str: &str) -> Result<i64, ()> {
    if size_str.is_empty() {
        return Err(());
    }
    const K1000: i64 = 1000;
    const K1024: i64 = 1024;
    // Suffix table measured against GNU split 9.4 by probing every form:
    // `b` is 512, a trailing `B` or `D` is decimal, `iB` is binary, and a bare
    // unit is binary. The letter set is asymmetric - `k` and `m` are accepted
    // lower case while `g`/`t`/`p`/`e`/`z`/`y` are not - so the table is
    // written out rather than derived. Entries are longest first because
    // strip_suffix takes the first match. Z and Y do not fit in i64, so they
    // saturate: any realistic file still yields a single chunk either way.
    const SATURATE: i64 = i64::MAX;
    const SUFFIXES: &[(&str, i64)] = &[
        ("KiB", K1024),
        ("kiB", K1024),
        ("MiB", K1024 * K1024),
        ("miB", K1024 * K1024),
        ("GiB", K1024 * K1024 * K1024),
        ("giB", K1024 * K1024 * K1024),
        ("TiB", K1024 * K1024 * K1024 * K1024),
        ("tiB", K1024 * K1024 * K1024 * K1024),
        ("PiB", K1024 * K1024 * K1024 * K1024 * K1024),
        ("piB", K1024 * K1024 * K1024 * K1024 * K1024),
        ("EiB", K1024 * K1024 * K1024 * K1024 * K1024 * K1024),
        ("eiB", K1024 * K1024 * K1024 * K1024 * K1024 * K1024),
        ("ZiB", SATURATE),
        ("YiB", SATURATE),
        ("QiB", SATURATE),
        ("RiB", SATURATE),
        ("kB", K1000),
        ("KB", K1000),
        ("kD", K1000),
        ("MB", K1000 * K1000),
        ("mB", K1000 * K1000),
        ("mD", K1000 * K1000),
        ("GB", K1000 * K1000 * K1000),
        ("GD", K1000 * K1000 * K1000),
        ("TB", K1000 * K1000 * K1000 * K1000),
        ("TD", K1000 * K1000 * K1000 * K1000),
        ("PB", K1000 * K1000 * K1000 * K1000 * K1000),
        ("PD", K1000 * K1000 * K1000 * K1000 * K1000),
        ("EB", K1000 * K1000 * K1000 * K1000 * K1000 * K1000),
        ("ED", K1000 * K1000 * K1000 * K1000 * K1000 * K1000),
        ("ZB", SATURATE),
        ("ZD", SATURATE),
        ("YB", SATURATE),
        ("YD", SATURATE),
        ("QB", SATURATE),
        ("QD", SATURATE),
        ("RB", SATURATE),
        ("RD", SATURATE),
        ("K", K1024),
        ("k", K1024),
        ("M", K1024 * K1024),
        ("m", K1024 * K1024),
        ("G", K1024 * K1024 * K1024),
        ("T", K1024 * K1024 * K1024 * K1024),
        ("P", K1024 * K1024 * K1024 * K1024 * K1024),
        ("E", K1024 * K1024 * K1024 * K1024 * K1024 * K1024),
        ("Z", SATURATE),
        ("Y", SATURATE),
        ("Q", SATURATE),
        ("R", SATURATE),
        ("b", 512),
    ];

    let mut digits = size_str;
    let mut multiplier = 1i64;
    let mut matched = false;
    for &(suf, factor) in SUFFIXES {
        if let Some(prefix) = digits.strip_suffix(suf) {
            digits = prefix;
            multiplier = factor;
            matched = true;
            break;
        }
    }

    // GNU reads a bare unit as one of it, so `-b K` means one kibibyte.
    let value_text = digits.strip_prefix('+').unwrap_or(digits);
    let value: i64 = if value_text.is_empty() {
        if !matched {
            return Err(());
        }
        1
    } else {
        match value_text.parse::<i64>() {
            Ok(v) => v,
            Err(_) => {
                if !value_text.starts_with('-') && value_text.bytes().all(|b| b.is_ascii_digit()) {
                    i64::MAX
                } else {
                    return Err(());
                }
            }
        }
    };
    Ok(value.saturating_mul(multiplier))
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

struct ChunkError {
    code: u32,
    message: String,
}

impl ChunkError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }
}

/// Double quotes save an escape for an apostrophe only if the shell
/// would not expand any other part of the name inside them.
fn quoteaf_verbose(name: &str) -> String {
    if name.contains('\'') && !name.contains(['"', '$', '!', '`', '\\', '&', '|', ';', '<', '>', '*', '?', '(', ')', '[', ']']) {
        format!("\"{name}\"")
    } else {
        format!("'{}'", name.replace('\'', "'\\''"))
    }
}

/// GNU `quote()` (gnulib C-locale quoting) for multi-character `-t`
/// separator diagnostics (#1977): wrap in ASCII single quotes and escape
/// embedded `'`, `\`, and ASCII control bytes like GNU coreutils `split`.
fn quote_separator(s: &str, ctx: &Ctx) -> String {
    let byte_locale = matches!(
        winux_core::locale::effective_locale_ci(ctx.env).as_deref(),
        Some("C" | "POSIX")
    );
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        match ch {
            '\'' => out.push_str("\\'"),
            '\\' => out.push_str("\\\\"),
            '\x07' => out.push_str("\\a"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0b' => out.push_str("\\v"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                use std::fmt::Write;
                let _ = write!(out, "\\{:03o}", c as u32);
            }
            // In the C locale gnulib quotes each non-ASCII byte separately.
            c if byte_locale && !c.is_ascii() => {
                use std::fmt::Write;
                for b in c.encode_utf8(&mut [0; 4]).bytes() {
                    let _ = write!(out, "\\{:03o}", b);
                }
            }
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

fn write_chunk(
    cfg: &Config,
    part_num: u64,
    chunk: &[u8],
    stdout: &mut dyn Write,
    ctx: &Ctx,
) -> Result<bool, ChunkError> {
    let suffix = generate_suffix(cfg, part_num).map_err(ChunkError::new)?;
    let filename = format!("{}{suffix}{}", cfg.prefix, cfg.additional_suffix);
    if cfg.elide_empty && chunk.is_empty() {
        return Ok(false);
    }
    if cfg.verbose {
        let _ = writeln!(stdout, "creating file {}", quoteaf_verbose(&filename));
    }

    if !cfg.filter_command.is_empty() {
        let mut cmd = {
            #[cfg(windows)]
            {
                let resolved_command =
                    childproc::resolve_shell_command_first_word(&cfg.filter_command, ctx);
                let cmd_str = resolved_command.replace("$FILE", &filename);
                let mut c = Command::new("cmd.exe");
                c.raw_arg("/c").raw_arg(&cmd_str);
                c
            }
            #[cfg(not(windows))]
            {
                let mut c = Command::new("sh");
                // Let the shell expand FILE as data, not as shell source.
                c.arg("-c").arg(&cfg.filter_command);
                c
            }
        };
        cmd.current_dir(&ctx.cwd)
            .env("FILE", &filename)
            .stdin(Stdio::piped());
        let mut child = cmd
            .spawn()
            .map_err(|_| ChunkError::new("cannot run filter command"))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(chunk);
        }
        let status = child
            .wait()
            .map_err(|_| ChunkError::new("cannot run filter command"))?;
        if !status.success() {
            let code = status.code().unwrap_or(1);
            return Err(ChunkError {
                code: code as u32,
                message: format!(
                    "with FILE={}, exit {code} from command: {}",
                    winux_core::quote::quotef(&filename),
                    cfg.filter_command
                ),
            });
        }
        return Ok(true);
    }

    let resolved = fsutil::resolve(ctx, &filename);
    let mut out = File::create(resolved)
        .map_err(|_| ChunkError::new(format!("cannot create '{filename}'")))?;
    out.write_all(chunk)
        .map_err(|_| ChunkError::new(format!("error writing '{filename}'")))?;
    Ok(true)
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

fn split_long_option(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return None;
    }
    if let Some(spec) = OPTS.iter().find(|o| o.long == name) {
        return Some(spec.long);
    }
    if name == "help" {
        return Some("help");
    }
    if name == "version" {
        return Some("version");
    }
    let mut candidates: Vec<&'static str> = OPTS
        .iter()
        .filter(|o| o.long.starts_with(name))
        .map(|o| o.long)
        .collect();
    if "help".starts_with(name) {
        candidates.push("help");
    }
    if "version".starts_with(name) {
        candidates.push("version");
    }
    (candidates.len() == 1).then(|| candidates[0])
}

pub fn split_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // Pre-extract ---io-blksize, -NUM, and --numeric-suffixes[=]/--hex-suffixes[=]
    let mut io_blksize_vals: Vec<String> = Vec::new();
    let mut numeric_lines_vals: Vec<i64> = Vec::new();
    let mut suffix_events: Vec<(SuffixKind, bool, String)> = Vec::new();
    let mut cleaned: Vec<OsString> = Vec::with_capacity(args.len());
    let mut after_dd = false;

    let mut i = 0usize;
    while i < args.len() {
        let arg = &args[i];
        let s = arg.to_string_lossy();
        if after_dd {
            cleaned.push(arg.clone());
            i += 1;
            continue;
        }
        if s == "--" {
            after_dd = true;
            cleaned.push(arg.clone());
            i += 1;
            continue;
        }
        if let Some(v) = s.strip_prefix("---io-blksize=") {
            io_blksize_vals.push(v.to_string());
            i += 1;
            continue;
        }
        // GNU's getopt_long accepts the three-dash form with a detached value
        // too (`---io-blksize 4096`); only the `=` spelling used to work here.
        if s == "---io-blksize" {
            match args.get(i + 1) {
                Some(v) => {
                    io_blksize_vals.push(v.to_string_lossy().into_owned());
                    i += 2;
                }
                None => {
                    let msg = argopt::option_requires_argument(ctx, "---io-blksize");
                    let _ = usage_error(ctx, io, "split", &msg);
                    return Ok(1);
                }
            }
            continue;
        }
        if let Some(rest) = s.strip_prefix("--") {
            let (name, inline_val) = match rest.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (rest, None),
            };
            let resolved = split_long_option(name);
            if matches!(resolved, Some("numeric-suffixes") | Some("hex-suffixes")) {
                let kind = if resolved == Some("numeric-suffixes") {
                    SuffixKind::Numeric
                } else {
                    SuffixKind::Hex
                };
                if let Some(v) = inline_val {
                    suffix_events.push((kind, true, v.to_string()));
                    i += 1;
                    continue;
                }
                suffix_events.push((kind, false, String::new()));
            }
            cleaned.push(arg.clone());
            if inline_val.is_none()
                && matches!(
                    resolved,
                    Some("bytes")
                        | Some("line-bytes")
                        | Some("lines")
                        | Some("number")
                        | Some("suffix-length")
                        | Some("additional-suffix")
                        | Some("filter")
                        | Some("separator")
                )
            {
                if let Some(next) = args.get(i + 1) {
                    cleaned.push(next.clone());
                    i += 1;
                }
            }
            i += 1;
            continue;
        }
        if s.len() > 1 && s.starts_with('-') {
            let chars: Vec<char> = s.chars().skip(1).collect();
            let mut out = String::from("-");
            let mut digit_text = String::new();
            let mut consume_next = false;
            let mut ci = 0usize;
            while ci < chars.len() {
                let c = chars[ci];
                if c.is_ascii_digit() {
                    digit_text.push(c);
                    ci += 1;
                    continue;
                }
                out.push(c);
                match c {
                    'C' | 'a' | 'b' | 'l' | 'n' | 't' => {
                        let rest: String = chars[ci + 1..].iter().collect();
                        out.push_str(&rest);
                        consume_next = rest.is_empty();
                        break;
                    }
                    'd' => {
                        suffix_events.push((SuffixKind::Numeric, false, String::new()));
                        ci += 1;
                    }
                    'x' => {
                        suffix_events.push((SuffixKind::Hex, false, String::new()));
                        ci += 1;
                    }
                    'e' | 'u' => {
                        ci += 1;
                    }
                    _ => {
                        out.extend(chars[ci + 1..].iter());
                        break;
                    }
                }
            }
            if !digit_text.is_empty() {
                let mut value = 0i64;
                for digit in digit_text.bytes() {
                    value = value
                        .checked_mul(10)
                        .and_then(|v| v.checked_add((digit - b'0') as i64))
                        .unwrap_or(i64::MAX);
                }
                numeric_lines_vals.push(value);
            }
            if out != "-" {
                cleaned.push(OsString::from(out));
            }
            if consume_next {
                if let Some(next) = args.get(i + 1) {
                    cleaned.push(next.clone());
                    i += 1;
                }
            }
            i += 1;
            continue;
        }
        cleaned.push(arg.clone());
        i += 1;
    }

    let parsed = match argopt::parse("split", &cleaned, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let help = winux_core::i18n::text(ctx, "command.split.help", HELP);
        let _ = write!(io.stdout, "{help}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("split", "Torbjorn Granlund and Richard M. Stallman")
        );
        return Ok(0);
    }

    if parsed.positionals.len() > 2 {
        let extra = parsed.positionals[2].to_string_lossy();
        let _ = writeln!(io.stderr, "split: extra operand '{extra}'");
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
        unbuffered: false,
        verbose: false,
        separator: b'\n',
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
                    quoted_number_error("invalid number of bytes", b_opt, strtoint_errno(b_opt))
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
                    quoted_number_error("invalid number of lines", c_opt, strtoint_errno(c_opt))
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
                    quoted_number_error("invalid number of lines", l_opt, strtoint_errno(l_opt))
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
                    NumberErrno::None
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
        let fail_chunks =
            |arg: &str| quoted_number_error("invalid number of chunks", arg, strtoint_errno(arg));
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
                    quoted_number_error("invalid chunk number", k_text, NumberErrno::None)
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
                quoted_number_error("invalid suffix length", a_opt, errnum)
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
                    quoted_number_error("invalid IO block size", blk, strtoint_errno(blk))
                );
                return Ok(1);
            }
        }
    }

    cfg.filter_command = parsed.value_of("filter").unwrap_or("").to_string();
    cfg.elide_empty = parsed.has("elide-empty-files");
    cfg.unbuffered = parsed.has("unbuffered");
    cfg.verbose = parsed.has("verbose");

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
                quote_separator(s, ctx)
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

    // Stream common fixed-size modes without filter.
    if cfg.filter_command.is_empty()
        && matches!(cfg.mode, Mode::Lines | Mode::Bytes | Mode::LineBytes)
    {
        let mut file_reader: Option<BufReader<File>> = None;
        if !cfg.input_file.is_empty() && cfg.input_file != "-" {
            let resolved = fsutil::resolve(ctx, &cfg.input_file);
            if fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
                let _ = writeln!(
                    io.stderr,
                    "split: cannot open '{}' for reading: Is a directory",
                    cfg.input_file
                );
                return Ok(1);
            }
            match File::open(&resolved) {
                Ok(f) => file_reader = Some(BufReader::new(f)),
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "split: cannot open '{}' for reading: {}",
                        cfg.input_file,
                        fsutil::reason(&e)
                    );
                    return Ok(1);
                }
            }
        }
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
         -> Result<(), ChunkError> {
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
                                    let _ = writeln!(stderr, "split: {}", e.message);
                                    return Ok(e.code);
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
             -> Result<(), ChunkError> {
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
                                        let _ = writeln!(stderr, "split: {}", e.message);
                                        return Ok(e.code);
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
                                    let _ = writeln!(stderr, "split: {}", e.message);
                                    return Ok(e.code);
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
                        let _ = writeln!(stderr, "split: {}", e.message);
                        return Ok(e.code);
                    }
                } else {
                    chunk.extend_from_slice(&record);
                }
            }
        }
        if let Err(e) = flush(&mut chunk, &mut part_num, &mut records, stdout) {
            let _ = writeln!(stderr, "split: {}", e.message);
            return Ok(e.code);
        }
        return Ok(0);
    }

    // Dispatch partial records as each input buffer arrives, even before a separator.
    if cfg.unbuffered
        && cfg.filter_command.is_empty()
        && cfg.mode == Mode::Number
        && cfg.number_mode == NumberMode::RoundRobin
    {
        let mut file_reader: Option<File> = None;
        if !cfg.input_file.is_empty() && cfg.input_file != "-" {
            let resolved = fsutil::resolve(ctx, &cfg.input_file);
            if fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
                let _ = writeln!(
                    io.stderr,
                    "split: cannot open '{}' for reading: Is a directory",
                    cfg.input_file
                );
                return Ok(1);
            }
            match File::open(&resolved) {
                Ok(f) => file_reader = Some(f),
                Err(e) => {
                    let _ = writeln!(
                        io.stderr,
                        "split: cannot open '{}' for reading: {}",
                        cfg.input_file,
                        fsutil::reason(&e)
                    );
                    return Ok(1);
                }
            }
        }
        let target = cfg.selected_chunk.map(|sel| (sel - 1) as usize);
        // Allocate only for buckets actually reached (N may be very large).
        let mut outputs: Vec<(String, File)> = Vec::new();
        let num_chunks = cfg.num_chunks as usize;
        let mut bucket = 0usize;
        let mut buf = [0u8; 4096];
        let source: &mut dyn Read = match file_reader.as_mut() {
            Some(f) => f,
            None => &mut io.stdin,
        };
        loop {
            let n = match source.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    if cfg.input_file.is_empty() || cfg.input_file == "-" {
                        let _ = writeln!(io.stderr, "split: error reading from file");
                    } else {
                        let _ = writeln!(
                            io.stderr,
                            "split: cannot open '{}' for reading: {}",
                            cfg.input_file,
                            fsutil::reason(&e)
                        );
                    }
                    return Ok(1);
                }
            };
            for piece in buf[..n].split_inclusive(|&byte| byte == cfg.separator) {
                if target == Some(bucket) {
                    io.stdout.write_all(piece)?;
                    io.stdout.flush()?;
                } else if target.is_none() {
                    if bucket == outputs.len() {
                        let suffix = match generate_suffix(&cfg, bucket as u64) {
                            Ok(suffix) => suffix,
                            Err(reason) => {
                                writeln!(io.stderr, "split: {reason}")?;
                                return Ok(1);
                            }
                        };
                        let name = format!("{}{suffix}{}", cfg.prefix, cfg.additional_suffix);
                        if cfg.verbose {
                            writeln!(io.stdout, "creating file {}", quoteaf_verbose(&name))?;
                        }
                        let Ok(file) = File::create(fsutil::resolve(ctx, &name)) else {
                            writeln!(io.stderr, "split: cannot create '{name}'")?;
                            return Ok(1);
                        };
                        outputs.push((name, file));
                    }
                    let (name, file) = &mut outputs[bucket];
                    if file.write_all(piece).is_err() {
                        writeln!(io.stderr, "split: error writing '{name}'")?;
                        return Ok(1);
                    }
                }
                if piece.last() == Some(&cfg.separator) {
                    bucket = (bucket + 1) % num_chunks;
                }
            }
        }
        if target.is_none() && !cfg.elide_empty {
            for part in outputs.len()..num_chunks {
                if let Err(e) = write_chunk(&cfg, part as u64, &[], &mut io.stdout, ctx) {
                    writeln!(io.stderr, "split: {}", e.message)?;
                    return Ok(e.code);
                }
            }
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
        let resolved = fsutil::resolve(ctx, &cfg.input_file);
        if fs::metadata(&resolved).is_ok_and(|m| m.is_dir()) {
            let _ = writeln!(
                io.stderr,
                "split: cannot open '{}' for reading: Is a directory",
                cfg.input_file
            );
            return Ok(1);
        }
        match fs::read(&resolved) {
            Ok(data) => input = data,
            Err(e) => {
                let _ = writeln!(
                    io.stderr,
                    "split: cannot open '{}' for reading: {}",
                    cfg.input_file,
                    fsutil::reason(&e)
                );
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
                                let _ = writeln!(io.stderr, "split: {}", e.message);
                                return Ok(e.code);
                            }
                        }
                    }
                }
            }
            NumberMode::RoundRobin => {
                let records = collect_record_spans(&input, cfg.separator);
                let num_chunks = cfg.num_chunks as usize;
                if let Some(sel) = cfg.selected_chunk {
                    let mut i = (sel - 1) as usize;
                    while i < records.len() {
                        let (rs, re) = records[i];
                        io.stdout.write_all(&input[rs..re])?;
                        i += num_chunks;
                    }
                } else {
                    let bucket_count = num_chunks.min(records.len());
                    let mut chunks: Vec<Vec<u8>> = vec![Vec::new(); bucket_count];
                    for (i, &(rs, re)) in records.iter().enumerate() {
                        chunks[i % bucket_count].extend_from_slice(&input[rs..re]);
                    }
                    for chunk in &chunks {
                        match write_chunk(&cfg, part_num, chunk, &mut io.stdout, ctx) {
                            Ok(true) => part_num += 1,
                            Ok(false) => {}
                            Err(e) => {
                                let _ = writeln!(io.stderr, "split: {}", e.message);
                                return Ok(e.code);
                            }
                        }
                    }
                    for _ in bucket_count..num_chunks {
                        match write_chunk(&cfg, part_num, &[], &mut io.stdout, ctx) {
                            Ok(true) => part_num += 1,
                            Ok(false) => {}
                            Err(e) => {
                                let _ = writeln!(io.stderr, "split: {}", e.message);
                                return Ok(e.code);
                            }
                        }
                    }
                }
            }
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
                                let _ = writeln!(io.stderr, "split: {}", e.message);
                                return Ok(e.code);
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
                        let _ = writeln!(io.stderr, "split: {}", e.message);
                        return Ok(e.code);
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
                    let _ = writeln!(io.stderr, "split: {}", e.message);
                    return Ok(e.code);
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
                    let _ = writeln!(io.stderr, "split: {}", e.message);
                    return Ok(e.code);
                }
            }
        }
    }

    Ok(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn verbose_shell_quotes() {
        assert_eq!(super::quoteaf_verbose("a'b"), "\"a'b\"");
        for c in ['$', '&', '!'] {
            assert_eq!(super::quoteaf_verbose(&format!("a'b{c}aa")), format!("'a'\\''b{c}aa'"));
        }
    }

    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    #[test]
    fn gnu_banners() {
        let sc = ScratchCtx::new("split-banners");
        for (flag, expected) in [
            ("--help", HELP.to_owned()),
            (
                "--version",
                gnuhelp::coreutils_version("split", "Torbjorn Granlund and Richard M. Stallman"),
            ),
        ] {
            let mut io = MemIo::new("");
            assert_eq!(
                split_cmd(&[flag.into()], &mut io.split(), &sc.ctx()).unwrap(),
                0
            );
            assert_eq!(io.out(), expected);
            assert_eq!(io.err(), "");
        }
    }

    #[test]
    fn three_dash_blksize_accepts_a_detached_value() {
        // GNU's getopt_long takes both `---io-blksize=4096` and
        // `---io-blksize 4096`; only the first used to work here, and the
        // detached form was rejected as an unrecognized option.
        let sc = ScratchCtx::new("split-io-blksize");
        let ctx = sc.ctx();
        for args in [
            vec!["-b", "1", "---io-blksize=4096", "-", "a_"],
            vec!["-b", "1", "---io-blksize", "4096", "-", "b_"],
        ] {
            let mut io = MemIo::new("abcdefghij\n");
            let argv: Vec<OsString> = args.iter().map(Into::into).collect();
            assert_eq!(
                split_cmd(&argv, &mut io.split(), &ctx).unwrap(),
                0,
                "{args:?}"
            );
        }
        assert_eq!(std::fs::read_to_string(sc.path("a_aa")).unwrap(), "a");
        assert_eq!(std::fs::read_to_string(sc.path("b_aa")).unwrap(), "a");

        // A missing value is a usage error with GNU's wording.
        let mut io = MemIo::new("");
        let argv: Vec<OsString> = ["---io-blksize"].iter().map(Into::into).collect();
        assert_eq!(split_cmd(&argv, &mut io.split(), &ctx).unwrap(), 1);
        assert!(io
            .err()
            .contains("option '---io-blksize' requires an argument"));
    }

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

    #[test]
    fn clustered_digits_and_value_options() {
        let sc = ScratchCtx::new("split-clusters");
        let ctx = sc.ctx();
        let input = "1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n11\n12\n";
        std::fs::write(sc.path("input.txt"), input).unwrap();

        let mut io = MemIo::new("");
        let args = vec![OsString::from("-d5"), OsString::from("input.txt")];
        assert_eq!(split_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(
            std::fs::read_to_string(sc.path("x00")).unwrap(),
            "1\n2\n3\n4\n5\n"
        );
        assert_eq!(
            std::fs::read_to_string(sc.path("x01")).unwrap(),
            "6\n7\n8\n9\n10\n"
        );
        assert_eq!(std::fs::read_to_string(sc.path("x02")).unwrap(), "11\n12\n");

        let mut io2 = MemIo::new("");
        let args2 = vec![
            OsString::from("-dl"),
            OsString::from("5"),
            OsString::from("input.txt"),
            OsString::from("y"),
        ];
        assert_eq!(split_cmd(&args2, &mut io2.split(), &ctx).unwrap(), 0);
        assert_eq!(
            std::fs::read_to_string(sc.path("y00")).unwrap(),
            "1\n2\n3\n4\n5\n"
        );
        assert_eq!(
            std::fs::read_to_string(sc.path("y01")).unwrap(),
            "6\n7\n8\n9\n10\n"
        );
        assert_eq!(std::fs::read_to_string(sc.path("y02")).unwrap(), "11\n12\n");
    }

    #[test]
    fn filter_preserves_embedded_quotes_and_exports_file() {
        let mut sc = ScratchCtx::new("split-filter-quotes");
        if let Some(path) = std::env::var_os("PATH") {
            sc.env.set("PATH", &path.to_string_lossy());
        }
        let ctx = sc.ctx();
        std::fs::write(sc.path("input.txt"), "a\nb\n").unwrap();
        #[cfg(not(windows))]
        let filter = r#"cat > "$FILE""#;
        #[cfg(windows)]
        let filter = "powershell -NoProfile -Command \"$out=[System.IO.File]::Open($env:FILE,[System.IO.FileMode]::Create,[System.IO.FileAccess]::Write);[Console]::OpenStandardInput().CopyTo($out);$out.Dispose()\"";
        let args = vec![
            OsString::from(format!("--filter={filter}")),
            OsString::from("-l"),
            OsString::from("1"),
            OsString::from("input.txt"),
            OsString::from("part"),
        ];
        let mut io = MemIo::new("");
        assert_eq!(split_cmd(&args, &mut io.split(), &ctx).unwrap(), 0);
        assert_eq!(std::fs::read(sc.path("partaa")).unwrap(), b"a\n");
        assert_eq!(std::fs::read(sc.path("partab")).unwrap(), b"b\n");
    }

    #[test]
    fn filter_failure_reports_gnu_wording_and_propagates_exit_code() {
        let mut sc = ScratchCtx::new("split-filter-fail");
        if let Some(path) = std::env::var_os("PATH") {
            sc.env.set("PATH", &path.to_string_lossy());
        }
        let ctx = sc.ctx();
        std::fs::write(sc.path("input.txt"), "a\nb\n").unwrap();
        #[cfg(windows)]
        let filter = "cmd /c exit 2";
        #[cfg(not(windows))]
        let filter = "exit 2";
        let args = vec![
            OsString::from(format!("--filter={filter}")),
            OsString::from("-l"),
            OsString::from("1"),
            OsString::from("input.txt"),
            OsString::from("part"),
        ];
        let mut io = MemIo::new("");
        let rc = split_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 2);
        assert!(
            io.err().contains(&format!(
                "split: with FILE=partaa, exit 2 from command: {filter}"
            )),
            "unexpected stderr: {}",
            io.err()
        );
    }

    #[test]
    fn verbose_quotes_filenames_with_quoteaf() {
        let sc = ScratchCtx::new("split-verbose-quoteaf");
        let ctx = sc.ctx();
        std::fs::write(sc.path("input.txt"), "a\nb\n").unwrap();
        let args = vec![
            OsString::from("--verbose"),
            OsString::from("-l"),
            OsString::from("1"),
            OsString::from("input.txt"),
            OsString::from("q'p"),
        ];
        let mut io = MemIo::new("");
        let rc = split_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0);
        assert_eq!(
            io.out(),
            "creating file \"q'paa\"\ncreating file \"q'pab\"\n"
        );
        let args_plain = vec![
            OsString::from("--verbose"),
            OsString::from("-l"),
            OsString::from("1"),
            OsString::from("input.txt"),
            OsString::from("part"),
        ];
        let mut io_plain = MemIo::new("");
        let rc_plain = split_cmd(&args_plain, &mut io_plain.split(), &ctx).unwrap();
        assert_eq!(rc_plain, 0);
        assert_eq!(
            io_plain.out(),
            "creating file 'partaa'\ncreating file 'partab'\n"
        );
    }

    #[test]
    fn multi_character_separator_uses_gnu_quote() {
        let sc = ScratchCtx::new("split-multi-char-sep-quote");
        let ctx = sc.ctx();
        for (sep, expected) in [
            ("ab", "split: multi-character separator 'ab'"),
            ("a'b", "split: multi-character separator 'a\\'b'"),
            ("a\nb", "split: multi-character separator 'a\\nb'"),
            ("a\x01b", "split: multi-character separator 'a\\001b'"),
        ] {
            let args = vec![OsString::from("-t"), OsString::from(sep)];
            let mut io = MemIo::new("");
            let rc = split_cmd(&args, &mut io.split(), &ctx).unwrap();
            assert_eq!(rc, 1, "sep={sep:?}");
            assert_eq!(io.err().trim_end(), expected, "sep={sep:?}");
        }
    }

    #[test]
    fn separator_quotes_non_ascii_bytes_in_c_locale() {
        let sc = ScratchCtx::new("split-sep-locale");
        for locale in ["C", "POSIX"] {
            let mut env = winux_core::MapEnv::new();
            env.set("LC_ALL", locale);
            env.set("LANG", "C.UTF-8");
            let ctx = Ctx::new(sc.ctx().cwd, &env);
            let mut io = MemIo::new("");
            let args = [OsString::from("-t"), OsString::from("é")];
            assert_eq!(split_cmd(&args, &mut io.split(), &ctx).unwrap(), 1);
            assert_eq!(
                io.err().trim_end(),
                r"split: multi-character separator '\303\251'"
            );
        }
    }

    #[test]
    fn unbuffered_partial_record_is_visible_before_next_read() {
        struct Probe(std::path::PathBuf, bool);
        impl Read for Probe {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if buf.is_empty() {
                    return Ok(0);
                }
                if self.1 {
                    assert_eq!(fs::read(&self.0)?, b"x");
                    return Ok(0);
                }
                self.1 = true;
                buf[0] = b'x';
                Ok(1)
            }
        }
        let sc = ScratchCtx::new("split-before-eof");
        let mut input = Probe(sc.path("xaa"), false);
        let mut out = Vec::new();
        let mut err = Vec::new();
        let mut io = Io::new(&mut input, &mut out, &mut err);
        let args = ["-u", "-n", "r/2"].map(OsString::from);
        assert_eq!(split_cmd(&args, &mut io, &sc.ctx()).unwrap(), 0);
        assert!(input.1);
    }

    #[test]
    fn unbuffered_files_keep_partial_records_and_empty_buckets() {
        let sc = ScratchCtx::new("split-unbuffered-files");
        let args = ["-u", "-t", ":", "-n", "r/3"].map(OsString::from);
        let long = "a".repeat(5000);
        let mut io = MemIo::new(&format!("{long}:b"));
        assert_eq!(split_cmd(&args, &mut io.split(), &sc.ctx()).unwrap(), 0);
        assert_eq!(
            fs::read(sc.path("xaa")).unwrap(),
            format!("{long}:").as_bytes()
        );
        assert_eq!(fs::read(sc.path("xab")).unwrap(), b"b");
        assert_eq!(fs::read(sc.path("xac")).unwrap(), b"");
    }

    #[test]
    fn unbuffered_round_robin_streams_selected_chunk() {
        let sc = ScratchCtx::new("split-unbuffered-rr");
        let ctx = sc.ctx();
        let args = vec![
            OsString::from("-u"),
            OsString::from("-n"),
            OsString::from("r/2/3"),
        ];
        let mut io = MemIo::new("r1\nr2\nr3\nr4\nr5\nr6\n");
        let rc = split_cmd(&args, &mut io.split(), &ctx).unwrap();
        assert_eq!(rc, 0, "err={}", io.err());
        assert_eq!(io.out(), "r2\nr5\n");

        // Partial trailing record without separator.
        let args_tail = vec![
            OsString::from("--unbuffered"),
            OsString::from("-n"),
            OsString::from("r/1/2"),
        ];
        let mut io_tail = MemIo::new("a\nb\nc");
        let rc_tail = split_cmd(&args_tail, &mut io_tail.split(), &ctx).unwrap();
        assert_eq!(rc_tail, 0, "err={}", io_tail.err());
        assert_eq!(io_tail.out(), "a\nc");
    }
}
