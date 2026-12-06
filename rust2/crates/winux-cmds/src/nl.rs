//! `nl` — number lines of files (GNU coreutils 9.4 semantics).

use std::ffi::OsString;
use std::io::Read;

use crate::argopt::{self, OptSpec};
use crate::gnuhelp;
use winux_core::{tr, CmdResult, Ctx, Io};
use winux_regex::{Regex, Syntax};

// Declaration order mirrors nl.c's `longopts` table exactly: the
// ambiguity diagnostic enumerates candidates in table order, so
// `nl --number` must list separator, width, format (not format first).
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('h'),
        long: "header-numbering",
        takes_value: true,
    },
    OptSpec {
        short: Some('b'),
        long: "body-numbering",
        takes_value: true,
    },
    OptSpec {
        short: Some('f'),
        long: "footer-numbering",
        takes_value: true,
    },
    OptSpec {
        short: Some('v'),
        long: "starting-line-number",
        takes_value: true,
    },
    OptSpec {
        short: Some('i'),
        long: "line-increment",
        takes_value: true,
    },
    OptSpec {
        short: Some('p'),
        long: "no-renumber",
        takes_value: false,
    },
    OptSpec {
        short: Some('l'),
        long: "join-blank-lines",
        takes_value: true,
    },
    OptSpec {
        short: Some('s'),
        long: "number-separator",
        takes_value: true,
    },
    OptSpec {
        short: Some('w'),
        long: "number-width",
        takes_value: true,
    },
    OptSpec {
        short: Some('n'),
        long: "number-format",
        takes_value: true,
    },
    OptSpec {
        short: Some('d'),
        long: "section-delimiter",
        takes_value: true,
    },
];

// `--help` body verbatim from `env nl --help` under WSL coreutils 9.4, minus
// the shared gnuhelp::footer tail. A raw string, like head/cut, because the
// body's indentation and its trailing blank line before the ancillary block
// are part of the bytes GNU prints (a `"..\`-continued literal would strip
// the option-line indent, and the plain string form ate the second newline).
const NL_HELP_BODY: &str = r#"Usage: nl [OPTION]... [FILE]...
Write each FILE to standard output, with line numbers added.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -b, --body-numbering=STYLE      use STYLE for numbering body lines
  -d, --section-delimiter=CC      use CC for logical page delimiters
  -f, --footer-numbering=STYLE    use STYLE for numbering footer lines
  -h, --header-numbering=STYLE    use STYLE for numbering header lines
  -i, --line-increment=NUMBER     line number increment at each line
  -l, --join-blank-lines=NUMBER   group of NUMBER empty lines counted as one
  -n, --number-format=FORMAT      insert line numbers according to FORMAT
  -p, --no-renumber               do not reset line numbers for each section
  -s, --number-separator=STRING   add STRING after (possible) line number
  -v, --starting-line-number=NUMBER  first line number for each section
  -w, --number-width=NUMBER       use NUMBER columns for line numbers
      --help        display this help and exit
      --version     output version information and exit

Default options are: -bt -d'\:' -fn -hn -i1 -l1 -n'rn' -s<TAB> -v1 -w6

CC are two delimiter characters used to construct logical page delimiters;
a missing second character implies ':'.  As a GNU extension one can specify
more than two characters, and also specifying the empty string (-d '')
disables section matching.

STYLE is one of:

  a      number all lines
  t      number only nonempty lines
  n      number no lines
  pBRE   number only lines that contain a match for the basic regular
         expression, BRE

FORMAT is one of:

  ln     left justified, no leading zeros
  rn     right justified, no leading zeros
  rz     right justified, leading zeros


"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Header,
    Body,
    Footer,
}

enum NumberStyle {
    All,
    NonEmpty,
    None,
    Regex(Regex),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumberFormat {
    Ln,
    Rn,
    Rz,
}

struct Config {
    body: NumberStyle,
    header: NumberStyle,
    footer: NumberStyle,
    increment: i64,
    join_blank_lines: i64,
    format: NumberFormat,
    no_renumber: bool,
    section_delimiter: Vec<u8>,
    separator: Vec<u8>,
    starting_number: i64,
    width: usize,
    files: Vec<String>,
}

fn parse_i64_strict(text: &str) -> Result<i64, bool> {
    // Returns Err(true) on overflow, Err(false) on syntax error.
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let mut neg = false;
    if pos < bytes.len() && (bytes[pos] == b'+' || bytes[pos] == b'-') {
        neg = bytes[pos] == b'-';
        pos += 1;
    }
    let digits_start = pos;
    let mut mag: u64 = 0;
    let mut overflow = false;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        let d = (bytes[pos] - b'0') as u64;
        if mag > (u64::MAX - d) / 10 {
            overflow = true;
        } else {
            mag = mag * 10 + d;
        }
        pos += 1;
    }
    if pos == digits_start || pos != bytes.len() {
        return Err(false);
    }
    let max_pos = i64::MAX as u64;
    if overflow || (!neg && mag > max_pos) || (neg && mag > max_pos + 1) {
        return Err(true);
    }
    if neg {
        if mag == max_pos + 1 {
            Ok(i64::MIN)
        } else {
            Ok(-(mag as i64))
        }
    } else {
        Ok(mag as i64)
    }
}

/// What a rejected numbering style means for the run.
enum StyleError {
    /// `build_type_arg` returned false: `error (0, ...)` and `ok = false`,
    /// so parsing continues and the ONE `Try 'nl --help'` line closes it.
    Invalid(String),
    /// A `pBRE` failed to compile. GNU's `build_type_arg` calls
    /// `error (EXIT_FAILURE, ...)` there, so the run dies immediately with
    /// glibc's regerror text and NO Try line.
    Fatal(String),
}

/// `nl.c` `build_type_arg`: the first character selects `a`/`t`/`n` (so
/// `-b ax` is "all", not an error); `p` compiles the REST as a GNU BRE
/// under `RE_SYNTAX_POSIX_BASIC & ~RE_CONTEXT_INVALID_DUP &
/// ~RE_NO_EMPTY_RANGES`. A bad style is reported by the caller — GNU keeps
/// parsing the remaining options and prints ONE `Try 'nl --help'` line at
/// the end — so this returns the already-formatted diagnostic instead of
/// writing it and exiting.
fn parse_style(raw: &str, section: &str, ctx: &Ctx) -> Result<NumberStyle, StyleError> {
    match raw.chars().next() {
        Some('a') => Ok(NumberStyle::All),
        Some('t') => Ok(NumberStyle::NonEmpty),
        Some('n') => Ok(NumberStyle::None),
        Some('p') => match Regex::compile(Syntax::Basic, &raw[1..]) {
            Ok(re) => Ok(NumberStyle::Regex(re)),
            // GNU prints glibc's regerror text verbatim here, not a generic
            // "invalid style" line: `nl: Unmatched ( or \(` (probed 9.4).
            Err(e) => Err(StyleError::Fatal(regerror_text(&e))),
        },
        _ => Err(StyleError::Invalid(tr!(
            ctx,
            "command.nl.error.numbering_style",
            // Straight quotes, not gnulib's locale curly marks: this key is
            // shared with the C++ catalog, and i18n_rust's merge requires
            // both fallbacks to have the same literal shape. The gate
            // compares stdout+rc only, so the quoting shape stays a
            // documented stderr divergence (cut/tr's keys behave the same).
            "invalid {section} numbering style: '{value}'",
            section = section,
            value = raw
        ))),
    }
}

/// glibc `regerror`'s GNU-BRE texts for the compile failures the shared
/// engine reports when `nl -b 'pBRE'` fails. Anything unmapped keeps the
/// generic wording (glibc's catch-all is "Invalid regular expression").
fn regerror_text(e: &winux_regex::Error) -> String {
    use winux_regex::ErrorKind;
    match e.kind() {
        ErrorKind::UnmatchedOpen => "Unmatched ( or \\(".to_string(),
        ErrorKind::UnmatchedClose => "Unmatched ) or \\)".to_string(),
        ErrorKind::UnmatchedBracket => "Unmatched [, [^, [:, [., or [=".to_string(),
        ErrorKind::InvalidInterval | ErrorKind::IntervalTooBig => {
            "Invalid content of \\{\\}".to_string()
        }
        ErrorKind::InvalidBackReference => "Invalid back reference".to_string(),
        ErrorKind::InvalidClassName => "Invalid character class name".to_string(),
        ErrorKind::InvalidCollation => "Invalid collation character".to_string(),
        ErrorKind::InvalidRangeEnd => "Invalid range end".to_string(),
        _ => "Invalid regular expression".to_string(),
    }
}

/// The three `nl.c` line-number formats, built by hand instead of through
/// Rust's `{:width$}` machinery.
///
/// `-w` accepts anything up to INT_MAX, and Rust's format-spec width is
/// capped far lower (a `format!("{:>65536$}")` panics with "Formatting
/// argument out of range"): GNU prints a 64 KiB field without complaint
/// (probed `-w 65536` and `-w 200000`). `String` padding has no such cap.
fn format_line_number(n: i64, format: NumberFormat, width: usize) -> String {
    let digits = n.unsigned_abs().to_string();
    match format {
        // "%*" PRIdMAX: right justified, blank fill.
        NumberFormat::Rn => {
            let render = if n < 0 { format!("-{digits}") } else { digits };
            let pad = width.saturating_sub(render.len());
            format!("{}{render}", " ".repeat(pad))
        }
        // "%-*" PRIdMAX: left justified, blank fill.
        NumberFormat::Ln => {
            let render = if n < 0 { format!("-{digits}") } else { digits };
            let pad = width.saturating_sub(render.len());
            format!("{render}{}", " ".repeat(pad))
        }
        // "%0*" PRIdMAX: right justified, zero fill. printf writes the sign
        // first and then pads, so a value that does not fit keeps its own
        // width and the field simply grows (probed: -w 1 -v 10 -> "10").
        NumberFormat::Rz => {
            let sign_len = usize::from(n < 0);
            let pad = width.saturating_sub(sign_len + digits.len());
            if n < 0 {
                format!("-{}{digits}", "0".repeat(pad))
            } else {
                format!("{}{digits}", "0".repeat(pad))
            }
        }
    }
}

/// One logical input line in GNU `readlinebuffer`'s shape.
///
/// `readlinebuffer_delim` keeps the delimiter and *appends* one when the
/// last line of a file ends in something else, so `line_buf.length` always
/// counts a terminator. Every numbering test in `nl.c` reads that length:
/// `-b t` numbers a lone `abc`, `-b a -l N` counts a blank final line, and
/// the appended byte is copied to stdout like any other. The old driver
/// tracked a separate `terminated` flag instead, which printed a
/// newline-less final fragment verbatim and made `-b t` see a blank line.
struct Line<'a> {
    text: &'a [u8],
}

impl Line<'_> {
    /// `1 < line_buf.length`: the line carries nothing but its terminator.
    fn is_blank(&self) -> bool {
        self.text.is_empty()
    }
}

/// Split `data` into `readlinebuffer` lines and call `f` for each. A final
/// fragment without `'\n'` is one line, exactly as GNU counts it.
fn for_each_line<'a, F>(data: &'a [u8], mut f: F) -> std::io::Result<()>
where
    F: FnMut(Line<'a>) -> std::io::Result<()>,
{
    let mut start = 0usize;
    while start < data.len() {
        let (text, next) = match data[start..].iter().position(|&b| b == b'\n') {
            Some(rel) => (&data[start..start + rel], start + rel + 1),
            None => (&data[start..], data.len()),
        };
        f(Line { text })?;
        start = next;
    }
    Ok(())
}

/// `nl.c` `check_section`: a delimiter line needs at least two bytes, an
/// effective delimiter of at least two bytes, and a two-byte prefix match.
/// The three lengths then pick header / body / footer. `-d ''` makes the
/// delimiter empty, which disables section matching entirely
/// (`footer_del_len < 2`).
fn check_section(line: &Line, d: &[u8]) -> Option<Section> {
    let text = line.text;
    if text.len() < 2 || d.len() < 2 || text[..2] != d[..2] {
        return None;
    }
    if text.len() == d.len() && text == d {
        Some(Section::Footer)
    } else if text.len() == d.len() * 2 && text[..d.len()] == *d && text[d.len()..] == *d {
        Some(Section::Body)
    } else if text.len() == d.len() * 3
        && text[..d.len()] == *d
        && text[d.len()..d.len() * 2] == *d
        && text[d.len() * 2..] == *d
    {
        Some(Section::Header)
    } else {
        None
    }
}

/// `nl.c` `proc_text`'s numbering decision. `blank_lines` is the C
/// function's `static` counter: it lives for the whole invocation, only the
/// `'a'` style touches it, and — unlike the line number — a delimiter does
/// NOT reset it. That is why the counter is threaded through here instead
/// of sitting in the per-section state.
fn should_number(style: &NumberStyle, line: &Line, blank_lines: &mut i64, join: i64) -> bool {
    match style {
        NumberStyle::None => false,
        NumberStyle::NonEmpty => !line.is_blank(),
        NumberStyle::Regex(re) => {
            let mut cache = re.new_cache();
            re.is_match_with(&mut cache, line.text)
        }
        NumberStyle::All => {
            if join > 1 {
                if !line.is_blank() {
                    *blank_lines = 0;
                    true
                } else {
                    *blank_lines += 1;
                    if *blank_lines == join {
                        *blank_lines = 0;
                        true
                    } else {
                        false
                    }
                }
            } else {
                true
            }
        }
    }
}

/// The `print_no_line_fmt` fill: `lineno_width + strlen(separator)` spaces.
fn unnumbered_prefix(cfg: &Config) -> Vec<u8> {
    vec![b' '; cfg.width + cfg.separator.len()]
}

/// GNU's `error (EXIT_FAILURE, 0, "line number overflow")` death, carried
/// through the `io::Result` plumbing so it maps to status 1 instead of the
/// boundary's 125 ("broken handle").
#[derive(Debug)]
struct OverflowSignal;

impl std::fmt::Display for OverflowSignal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("line number overflow")
    }
}

impl std::error::Error for OverflowSignal {}

struct State {
    section: Section,
    line_number: i64,
    /// GNU's `line_no_overflow` latch: `line_no + page_incr` left the
    /// intmax_t range, and the next `print_lineno` reports it.
    overflow: bool,
    /// `proc_text`'s function-static `blank_lines`.
    blank_lines: i64,
}

/// One input stream, split into `readlinebuffer` lines.
fn process_bytes(
    data: &[u8],
    cfg: &Config,
    state: &mut State,
    io: &mut Io,
    ctx: &Ctx,
) -> std::io::Result<()> {
    for_each_line(data, |line| {
        if !cfg.section_delimiter.is_empty() {
            if let Some(sec) = check_section(&line, &cfg.section_delimiter) {
                state.section = sec;
                // `reset_lineno`: only under -p does the number (and its
                // overflow latch) survive a section switch.
                if !cfg.no_renumber {
                    state.line_number = cfg.starting_number;
                    state.overflow = false;
                }
                io.stdout.write_all(b"\n")?;
                return Ok(());
            }
        }

        let style = match state.section {
            Section::Header => &cfg.header,
            Section::Body => &cfg.body,
            Section::Footer => &cfg.footer,
        };
        if should_number(style, &line, &mut state.blank_lines, cfg.join_blank_lines) {
            // `print_lineno` tests the latch BEFORE printing, so the line
            // that overflowed still rendered and the death lands on the
            // next numbered line (probed: q01/q06).
            if state.overflow {
                let _ = writeln!(
                    io.stderr,
                    "nl: {}",
                    tr!(
                        ctx,
                        "command.nl.error.line_number_overflow",
                        "line number overflow"
                    )
                );
                return Err(std::io::Error::other(OverflowSignal));
            }
            let num = format_line_number(state.line_number, cfg.format, cfg.width);
            io.stdout.write_all(num.as_bytes())?;
            io.stdout.write_all(&cfg.separator)?;
            match state.line_number.checked_add(cfg.increment) {
                Some(next) => state.line_number = next,
                None => state.overflow = true,
            }
        } else {
            io.stdout.write_all(&unnumbered_prefix(cfg))?;
        }
        io.stdout.write_all(line.text)?;
        io.stdout.write_all(b"\n")?;
        Ok(())
    })
}

pub fn nl_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("nl", args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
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
                    NL_HELP_BODY,
                    gnuhelp::footer("nl", "nl invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("nl", "Scott Bartram and David MacKenzie")
                )?;
                0
            }
        });
    }

    // GNU parses strictly left to right. `-b`/`-h`/`-f` and `-n` report a
    // bad value and keep going (`ok = false`), so ONE `Try 'nl --help'`
    // line lands after the last of them; `-v`/`-i`/`-l`/`-w` go through
    // xdectoimax, which dies on the spot and prints no Try line.
    let mut ok = true;
    let mut body = NumberStyle::NonEmpty;
    let mut header = NumberStyle::None;
    let mut footer = NumberStyle::None;
    let mut format = NumberFormat::Rn;
    let mut no_renumber = false;
    // `-d` writes into GNU's mutable C buffer, whose initial content is the
    // 2-byte "\\:" default. A 1- or 2-character argument overwrites it in
    // place (leaving any tail); anything longer rebinds the pointer. The
    // in-place write is observable: `-d ABC -d X` leaves the 3-byte "XBC"
    // and `-d Z` alone leaves "Z:" (probed 9.4).
    let mut section_delimiter = b"\\:".to_vec();
    let mut separator = b"\t".to_vec();
    let mut starting_number = 1i64;
    let mut increment = 1i64;
    let mut join_blank_lines = 1i64;
    let mut width = 6usize;

    for ev in &p.events {
        match ev.key.as_str() {
            "body-numbering" | "header-numbering" | "footer-numbering" => {
                let section = match ev.key.as_str() {
                    "body-numbering" => "body",
                    "header-numbering" => "header",
                    _ => "footer",
                };
                let raw = ev.value.as_deref().unwrap_or("");
                match parse_style(raw, section, ctx) {
                    Ok(style) => match ev.key.as_str() {
                        "body-numbering" => body = style,
                        "header-numbering" => header = style,
                        _ => footer = style,
                    },
                    Err(StyleError::Fatal(msg)) => {
                        let _ = writeln!(io.stderr, "nl: {msg}");
                        return Ok(1);
                    }
                    Err(StyleError::Invalid(msg)) => {
                        let _ = writeln!(io.stderr, "nl: {msg}");
                        ok = false;
                    }
                }
            }
            "number-format" => {
                let raw = ev.value.as_deref().unwrap_or("");
                match raw {
                    "ln" => format = NumberFormat::Ln,
                    "rn" => format = NumberFormat::Rn,
                    "rz" => format = NumberFormat::Rz,
                    _ => {
                        let _ = writeln!(
                            io.stderr,
                            "nl: {}",
                            tr!(
                                ctx,
                                "command.nl.error.numbering_format",
                                "invalid line numbering format: '{value}'",
                                value = raw
                            )
                        );
                        ok = false;
                    }
                }
            }
            "starting-line-number" => {
                let raw = ev.value.as_deref().unwrap_or("");
                match parse_i64_strict(raw) {
                    Ok(n) => starting_number = n,
                    Err(overflow) => {
                        let mut msg = tr!(
                            ctx,
                            "command.nl.error.invalid_start",
                            "invalid starting line number: '{value}'",
                            value = raw
                        );
                        if overflow {
                            msg.push_str(": Value too large for defined data type");
                        }
                        let _ = writeln!(io.stderr, "nl: {msg}");
                        return Ok(1);
                    }
                }
            }
            "line-increment" => {
                let raw = ev.value.as_deref().unwrap_or("");
                match parse_i64_strict(raw) {
                    Ok(n) => increment = n,
                    Err(overflow) => {
                        let mut msg = tr!(
                            ctx,
                            "command.nl.error.invalid_increment",
                            "invalid line number increment: '{value}'",
                            value = raw
                        );
                        if overflow {
                            msg.push_str(": Value too large for defined data type");
                        }
                        let _ = writeln!(io.stderr, "nl: {msg}");
                        return Ok(1);
                    }
                }
            }
            "join-blank-lines" => {
                // xdectoimax (optarg, 1, INTMAX_MAX): below the floor is
                // ERANGE, an unrepresentable magnitude is EOVERFLOW.
                let raw = ev.value.as_deref().unwrap_or("");
                let msg = tr!(
                    ctx,
                    "command.nl.error.invalid_join",
                    "invalid line number of blank lines: '{value}'",
                    value = raw
                );
                match parse_i64_strict(raw) {
                    Ok(n) if n >= 1 => join_blank_lines = n,
                    Ok(_) => {
                        let _ = writeln!(io.stderr, "nl: {msg}: Numerical result out of range");
                        return Ok(1);
                    }
                    Err(true) => {
                        let _ = writeln!(
                            io.stderr,
                            "nl: {msg}: Value too large for defined data type"
                        );
                        return Ok(1);
                    }
                    Err(false) => {
                        let _ = writeln!(io.stderr, "nl: {msg}");
                        return Ok(1);
                    }
                }
            }
            "number-width" => {
                // xdectoimax (optarg, 1, INT_MAX): the ceiling is int, not
                // intmax_t, so a value in (INT_MAX, INTMAX_MAX] is EOVERFLOW
                // rather than ERANGE (probed: -w 2147483648 vs -w 0).
                let raw = ev.value.as_deref().unwrap_or("");
                let msg = tr!(
                    ctx,
                    "command.nl.error.invalid_width",
                    "invalid line number field width: '{value}'",
                    value = raw
                );
                match parse_i64_strict(raw) {
                    Ok(n) if n >= 1 && n <= i32::MAX as i64 => width = n as usize,
                    Ok(n) if n < 1 => {
                        let _ = writeln!(io.stderr, "nl: {msg}: Numerical result out of range");
                        return Ok(1);
                    }
                    Ok(_) | Err(true) => {
                        let _ = writeln!(
                            io.stderr,
                            "nl: {msg}: Value too large for defined data type"
                        );
                        return Ok(1);
                    }
                    Err(false) => {
                        let _ = writeln!(io.stderr, "nl: {msg}");
                        return Ok(1);
                    }
                }
            }
            "number-separator" => {
                separator = ev.value.clone().unwrap_or_default().into_bytes();
            }
            "section-delimiter" => {
                let bytes = ev.value.as_deref().unwrap_or("").as_bytes();
                if bytes.len() == 1 || bytes.len() == 2 {
                    // In-place overwrite of the live buffer, tail preserved.
                    // Growing past the current content means writing over
                    // the C string's NUL, so the NUL scan below reproduces
                    // strlen's answer for that shape.
                    if section_delimiter.len() < bytes.len() {
                        section_delimiter.resize(bytes.len(), 0);
                    }
                    section_delimiter[..bytes.len()].copy_from_slice(bytes);
                } else {
                    section_delimiter = bytes.to_vec();
                }
                // GNU stores C strings, so an embedded NUL ends the value.
                if let Some(nul) = section_delimiter.iter().position(|&b| b == 0) {
                    section_delimiter.truncate(nul);
                }
            }
            "no-renumber" => no_renumber = true,
            _ => {}
        }
    }

    if !ok {
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "nl"));
        return Ok(1);
    }

    let files: Vec<String> = if p.positionals.is_empty() {
        vec!["-".to_string()]
    } else {
        p.positionals
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    };

    let cfg = Config {
        body,
        header,
        footer,
        increment,
        join_blank_lines,
        format,
        no_renumber,
        section_delimiter,
        separator,
        starting_number,
        width,
        files,
    };
    let mut state = State {
        section: Section::Body,
        line_number: cfg.starting_number,
        overflow: false,
        blank_lines: 0,
    };
    let mut all_ok = true;

    for file in &cfg.files {
        let mut buf = Vec::new();
        let mut failed = false;
        if file == "-" {
            if let Err(e) = io.stdin.read_to_end(&mut buf) {
                let reason = crate::fsutil::reason(&e);
                let _ = writeln!(
                    io.stderr,
                    "nl: {}",
                    tr!(
                        ctx,
                        "command.nl.error.operand_reason",
                        "{file}: {reason}",
                        file = "-",
                        reason = reason
                    )
                );
                failed = true;
            }
        } else {
            match crate::fsutil::open_read_operand(ctx, file) {
                Ok(mut f) => {
                    if let Err(e) = f.read_to_end(&mut buf) {
                        let reason = crate::fsutil::reason(&e);
                        let _ = writeln!(
                            io.stderr,
                            "nl: {}",
                            tr!(
                                ctx,
                                "command.nl.error.operand_reason",
                                "{file}: {reason}",
                                file = crate::fsutil::quotef(file),
                                reason = reason
                            )
                        );
                        failed = true;
                    }
                }
                Err(e) => {
                    // GNU prints errno through quotef after the failed open:
                    // `nl: 'a b': No such file or directory`. The shared
                    // helper recovers the GNU error class from the
                    // Windows-native failure (directories read EISDIR,
                    // trailing-slash and empty names are ENOENT).
                    let reason = crate::fsutil::gnu_open_reason(ctx, file, &e, false);
                    let _ = writeln!(
                        io.stderr,
                        "nl: {}",
                        tr!(
                            ctx,
                            "command.nl.error.operand_reason",
                            "{file}: {reason}",
                            file = crate::fsutil::quotef(file),
                            reason = reason
                        )
                    );
                    failed = true;
                }
            }
        }
        if failed {
            all_ok = false;
            continue;
        }
        match process_bytes(&buf, &cfg, &mut state, io, ctx) {
            Ok(()) => {}
            Err(e)
                if e.get_ref()
                    .is_some_and(|inner| inner.is::<OverflowSignal>()) =>
            {
                return Ok(1);
            }
            Err(e) => return Err(e.into()),
        }
    }

    Ok(if all_ok { 0 } else { 1 })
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
        let r = nl_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn default_and_styles() {
        let sc = ScratchCtx::new("nl-basic");
        let (r, out, err) = run_in(&sc, &[], "alpha\n\nbeta\n");
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert_eq!(out, "     1\talpha\n       \n     2\tbeta\n");

        let (r, out, _) = run_in(
            &sc,
            &["-b", "a", "-n", "rz", "-w", "3", "-s", ": "],
            "a\n\nb\n",
        );
        assert_eq!(r, 0);
        assert_eq!(out, "001: a\n002: \n003: b\n");
    }

    #[test]
    fn section_delimiters_and_regex() {
        let sc = ScratchCtx::new("nl-sec");
        let (r, out, _) = run_in(&sc, &["-h", "a"], "\\:\\:\\:\nh1\n\\:\\:\nb1\n");
        assert_eq!(r, 0);
        assert_eq!(out, "\n     1\th1\n\n     1\tb1\n");

        let (r, out, _) = run_in(&sc, &["-b", "p^foo"], "bar\nfoobar\nbaz\n");
        assert_eq!(r, 0);
        assert_eq!(out, "       bar\n     1\tfoobar\n       baz\n");
    }

    // GNU `readlinebuffer` appends the terminator a final fragment lacks, so
    // `nl` prints that newline and every length-based test sees a normal
    // line. The driver used to echo the fragment without one (probed 9.4:
    // `printf abc | nl` -> "     1\tabc\n", `-b t` numbers it too).
    #[test]
    fn unterminated_final_line_gets_gnu_newline() {
        let sc = ScratchCtx::new("nl-noeol");
        let (r, out, _) = run_in(&sc, &[], "abc");
        assert_eq!(r, 0);
        assert_eq!(out, "     1\tabc\n");

        let (r, out, _) = run_in(&sc, &["-b", "t"], "x");
        assert_eq!(r, 0);
        assert_eq!(out, "     1\tx\n");

        let (r, out, _) = run_in(&sc, &[], "a\nb");
        assert_eq!(r, 0);
        assert_eq!(out, "     1\ta\n     2\tb\n");
    }

    // nl.c keeps `line_no_overflow` across the line that overflowed: that
    // line still prints, and the death lands on the NEXT numbered line with
    // `nl: line number overflow`. `wrapping_add` used to roll into i64::MIN.
    #[test]
    fn line_number_overflow_reports_after_the_overflowing_line() {
        let sc = ScratchCtx::new("nl-ovf");
        let (r, out, err) = run_in(
            &sc,
            &["-b", "a", "-v", "9223372036854775807", "-i", "1"],
            "a\nb\n",
        );
        assert_eq!(r, 1);
        assert_eq!(out, "9223372036854775807\ta\n");
        assert!(err.contains("line number overflow"), "{err}");

        // An increment of 0 never overflows, so the second line prints and
        // the run is clean (probed 9.4, q02).
        let (r, out, err) = run_in(
            &sc,
            &["-b", "a", "-v", "9223372036854775807", "-i", "0"],
            "a\nb\n",
        );
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert_eq!(out, "9223372036854775807\ta\n9223372036854775807\tb\n");
    }

    // `-w` reaches INT_MAX, and Rust's `{:width$}` panics well below that
    // ("Formatting argument out of range"); GNU prints the field.
    #[test]
    fn wide_number_field_does_not_panic() {
        let sc = ScratchCtx::new("nl-wide");
        let (r, out, err) = run_in(&sc, &["-w", "65536"], "a\n");
        assert_eq!(r, 0);
        assert!(err.is_empty());
        assert_eq!(out.len(), 65536 + 1 + 1 + 1);
        assert!(out.ends_with("1\ta\n"));
        assert!(out.starts_with(' '));
    }

    // `-b`/`-h`/`-f`/`-n` reject a bad value but keep parsing; one Try line
    // closes the run. The quoting is straight (see parse_style's note): the
    // key is shared with the C++ catalog.
    #[test]
    fn cascading_style_errors_share_one_try_line() {
        let sc = ScratchCtx::new("nl-cascade");
        let (r, _, err) = run_in(&sc, &["-h", "z", "-f", "q", "-b", "w"], "");
        assert_eq!(r, 1);
        assert_eq!(
            err,
            "nl: invalid header numbering style: 'z'\n\
             nl: invalid footer numbering style: 'q'\n\
             nl: invalid body numbering style: 'w'\n\
             Try 'nl --help' for more information.\n"
        );

        // A pBRE that fails to compile is an immediate death (no Try line):
        // nl.c's build_type_arg calls error(EXIT_FAILURE) there, unlike the
        // "invalid style" path which only clears ok.
        let (r, _, err) = run_in(&sc, &["-b", "p\\("], "");
        assert_eq!(r, 1);
        assert_eq!(err, "nl: Unmatched ( or \\(\n");
    }

    // nl.c's `-d` buffer is a mutable C string seeded with "\\:": a short
    // argument overwrites it in place and leaves the tail behind, which is
    // visible on the command line (`-d ABC -d X` -> "XBC").
    #[test]
    fn section_delimiter_keeps_the_gnu_buffer_tail() {
        let sc = ScratchCtx::new("nl-dbuf");
        let (r, out, _) = run_in(&sc, &["-d", "ABC", "-d", "X", "-h", "a"], "XBCXBCXBC\nb\n");
        assert_eq!(r, 0);
        assert_eq!(out, "\n     1\tb\n");
    }

    // The blank-line counter is a function-static in nl.c: a delimiter does
    // NOT reset it, so a join spanning a section switch counts through.
    #[test]
    fn join_blank_lines_survives_a_section_switch() {
        let sc = ScratchCtx::new("nl-join");
        let (r, out, _) = run_in(&sc, &["-b", "a", "-l", "3"], "\n\n\\:\\:\n\n\n");
        assert_eq!(r, 0);
        assert_eq!(out, "       \n       \n\n     1\t\n       \n");
    }

    // GNU prints operands through quotef, so a name with a space is quoted
    // and a directory reads EISDIR without inventing a bare name.
    #[test]
    fn operand_diagnostics_are_quoted_like_gnu() {
        let sc = ScratchCtx::new("nl-quote");
        let (r, _, err) = run_in(&sc, &["a b"], "");
        assert_eq!(r, 1);
        assert_eq!(err, "nl: 'a b': No such file or directory\n");
    }

    // #2029 R1: GNU reports a closed stdin TWICE — once at read time and
    // again from main()'s `have_read_stdin && fclose (stdin) == EOF` tail:
    //
    //     nl: -: Bad file descriptor
    //     nl: -: Bad file descriptor
    //
    // This port emits the read-time report ONCE and nothing else, and that
    // is the recorded decision (gate/note-registry.tsv, nl81/nl82), not an
    // accident: the library never owns fd 0 (`Io.stdin` is an injected
    // `dyn Read`, the #1487 red line) and never closes it, so GNU's
    // close-time report has no event to attach to. Fabricating a second
    // line would also miscount the multi-operand forms (`nl - - <&-` is
    // THREE lines on GNU — one read report per "-" plus the one fclose —
    // which a naive per-failure doubling turns into four).
    //
    // The count asserted here is what the library can honestly produce for
    // a failing stdin read: exactly one diagnostic, rc 1. The reason word
    // comes from fsutil::reason; a bare host read failure arrives as
    // ErrorKind::Other (winux-core's StreamReader), which maps to
    // "Invalid argument" — a wording gap tracked separately from R1's
    // count (GNU's word for a closed descriptor is "Bad file descriptor").
    #[test]
    fn closed_stdin_reports_once() {
        struct Failing(std::io::Error);
        impl Read for Failing {
            fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::new(self.0.kind(), self.0.to_string()))
            }
        }

        let sc = ScratchCtx::new("nl-closed-stdin");
        let ctx = sc.ctx();
        for args in [&[][..], &["-"][..]] {
            let owned: Vec<OsString> = args.iter().map(Into::into).collect();
            let mut fail = Failing(std::io::Error::from_raw_os_error(6));
            let mut out: Vec<u8> = Vec::new();
            let mut errout: Vec<u8> = Vec::new();
            let mut io = Io {
                stdin: &mut fail,
                stdout: &mut out,
                stderr: &mut errout,
            };
            let rc = nl_cmd(&owned, &mut io, &ctx).unwrap();
            let err = String::from_utf8_lossy(&errout);
            assert_eq!(rc, 1, "{args:?}");
            assert!(out.is_empty(), "{args:?}");
            let lines: Vec<&str> = err.lines().collect();
            assert_eq!(
                lines.len(),
                1,
                "{args:?}: GNU prints two lines (read + fclose), the port one: {err:?}"
            );
            assert!(lines[0].starts_with("nl: -: "), "{args:?}: {err:?}");
        }
    }
}
