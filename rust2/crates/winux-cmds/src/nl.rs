//! `nl` — number lines of files (GNU coreutils 9.4 semantics).

use std::ffi::OsString;
use std::io::Read;
use std::path::Path;

use crate::argopt::{self, OptSpec};
use crate::fsutil::resolve;
use crate::gnuhelp;
use winux_core::{tr, CmdResult, Ctx, Io};
use winux_regex::{Regex, Syntax};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "body-numbering",
        takes_value: true,
    },
    OptSpec {
        short: Some('d'),
        long: "section-delimiter",
        takes_value: true,
    },
    OptSpec {
        short: Some('f'),
        long: "footer-numbering",
        takes_value: true,
    },
    OptSpec {
        short: Some('h'),
        long: "header-numbering",
        takes_value: true,
    },
    OptSpec {
        short: Some('i'),
        long: "line-increment",
        takes_value: true,
    },
    OptSpec {
        short: Some('l'),
        long: "join-blank-lines",
        takes_value: true,
    },
    OptSpec {
        short: Some('n'),
        long: "number-format",
        takes_value: true,
    },
    OptSpec {
        short: Some('p'),
        long: "no-renumber",
        takes_value: false,
    },
    OptSpec {
        short: Some('s'),
        long: "number-separator",
        takes_value: true,
    },
    OptSpec {
        short: Some('v'),
        long: "starting-line-number",
        takes_value: true,
    },
    OptSpec {
        short: Some('w'),
        long: "number-width",
        takes_value: true,
    },
];

const NL_HELP_BODY: &str = "\
Usage: nl [OPTION]... [FILE]...
Write each FILE to standard output, with line numbers added.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -b, --body-numbering=STYLE      use STYLE for numbering body's lines
  -d, --section-delimiter=CC      use CC for logical page delimiters
  -f, --footer-numbering=STYLE    use STYLE for numbering footer's lines
  -h, --header-numbering=STYLE    use STYLE for numbering header's lines
  -i, --line-increment=NUMBER     line number increment at each line
  -l, --join-blank-lines=NUMBER   group of NUMBER empty lines counted as one
  -n, --number-format=FORMAT      insert line numbers according to FORMAT
  -p, --no-renumber               do not reset line numbers for each section
  -s, --number-separator=STRING   add STRING after (possible) line number
  -v, --starting-line-number=NUMBER  first line number for each section
  -w, --number-width=NUMBER       use NUMBER columns for line numbers
      --help        display this help and exit
      --version     output version information and exit

Default options are: -bt -d'\\:' -fn -hn -i1 -l1 -n'rn' -s<TAB> -v1 -w6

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

";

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
    join_blank_lines: u64,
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

fn parse_style(raw: &str, section: &str, ctx: &Ctx, io: &mut Io) -> Result<NumberStyle, u32> {
    if let Some(rest) = raw.strip_prefix('p') {
        match Regex::compile(Syntax::Basic, rest) {
            Ok(re) => return Ok(NumberStyle::Regex(re)),
            Err(_) => {}
        }
    } else if let Some(first) = raw.chars().next() {
        match first {
            'a' => return Ok(NumberStyle::All),
            't' => return Ok(NumberStyle::NonEmpty),
            'n' => return Ok(NumberStyle::None),
            _ => {}
        }
    }
    let _ = writeln!(
        io.stderr,
        "nl: {}",
        tr!(
            ctx,
            "command.nl.error.numbering_style",
            "invalid {section} numbering style: '{value}'",
            section = section,
            value = raw
        )
    );
    let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "nl"));
    Err(1)
}

fn format_line_number(n: i64, format: NumberFormat, width: usize) -> String {
    match format {
        NumberFormat::Ln => format!("{:<width$}", n, width = width),
        NumberFormat::Rn => format!("{:>width$}", n, width = width),
        NumberFormat::Rz => {
            if n < 0 {
                let digits = n.unsigned_abs().to_string();
                if digits.len() + 1 >= width {
                    format!("-{digits}")
                } else {
                    let zeros = width - 1 - digits.len();
                    format!("-{}{}", "0".repeat(zeros), digits)
                }
            } else {
                format!("{:0>width$}", n, width = width)
            }
        }
    }
}

fn should_number(
    style: &NumberStyle,
    line: &[u8],
    terminated: bool,
    blank_count: &mut u64,
    join_blank_lines: u64,
) -> bool {
    match style {
        NumberStyle::None => {
            *blank_count = 0;
            false
        }
        NumberStyle::NonEmpty => {
            *blank_count = 0;
            line.len() + usize::from(terminated) > 1
        }
        NumberStyle::Regex(re) => {
            *blank_count = 0;
            let mut cache = re.new_cache();
            re.is_match_with(&mut cache, line)
        }
        NumberStyle::All => {
            if !line.is_empty() {
                *blank_count = 0;
                return true;
            }
            *blank_count += 1;
            if *blank_count == join_blank_lines {
                *blank_count = 0;
                true
            } else {
                false
            }
        }
    }
}

fn process_bytes(data: &[u8], cfg: &Config, state: &mut State, io: &mut Io) -> std::io::Result<()> {
    let mut start = 0usize;
    while start < data.len() {
        let (line, terminated, next_start) =
            if let Some(rel) = data[start..].iter().position(|&b| b == b'\n') {
                (&data[start..start + rel], true, start + rel + 1)
            } else {
                (&data[start..], false, data.len())
            };
        start = next_start;

        if !cfg.section_delimiter.is_empty() {
            let d = &cfg.section_delimiter;
            let switched = if line.len() == d.len() * 3
                && line.starts_with(d)
                && line[d.len()..].starts_with(d)
                && line[d.len() * 2..] == *d
            {
                Some(Section::Header)
            } else if line.len() == d.len() * 2 && line.starts_with(d) && line[d.len()..] == *d {
                Some(Section::Body)
            } else if line == d.as_slice() {
                Some(Section::Footer)
            } else {
                None
            };
            if let Some(sec) = switched {
                state.section = sec;
                state.blank_count = 0;
                if !cfg.no_renumber {
                    state.line_number = cfg.starting_number;
                }
                io.stdout.write_all(b"\n")?;
                continue;
            }
        }

        let style = match state.section {
            Section::Header => &cfg.header,
            Section::Body => &cfg.body,
            Section::Footer => &cfg.footer,
        };
        let numbered = should_number(
            style,
            line,
            terminated,
            &mut state.blank_count,
            cfg.join_blank_lines,
        );
        if numbered {
            let num = format_line_number(state.line_number, cfg.format, cfg.width);
            io.stdout.write_all(num.as_bytes())?;
            io.stdout.write_all(&cfg.separator)?;
            state.line_number = state.line_number.wrapping_add(cfg.increment);
        } else {
            let pad = vec![b' '; cfg.width + cfg.separator.len()];
            io.stdout.write_all(&pad)?;
        }
        io.stdout.write_all(line)?;
        if terminated {
            io.stdout.write_all(b"\n")?;
        }
    }
    Ok(())
}

struct State {
    section: Section,
    line_number: i64,
    blank_count: u64,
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

    let body = match p.value_of("body-numbering") {
        Some(v) => match parse_style(v, "body", ctx, io) {
            Ok(s) => s,
            Err(rc) => return Ok(rc),
        },
        None => NumberStyle::NonEmpty,
    };
    let header = match p.value_of("header-numbering") {
        Some(v) => match parse_style(v, "header", ctx, io) {
            Ok(s) => s,
            Err(rc) => return Ok(rc),
        },
        None => NumberStyle::None,
    };
    let footer = match p.value_of("footer-numbering") {
        Some(v) => match parse_style(v, "footer", ctx, io) {
            Ok(s) => s,
            Err(rc) => return Ok(rc),
        },
        None => NumberStyle::None,
    };

    let increment = match p.value_of("line-increment") {
        Some(v) => match parse_i64_strict(v) {
            Ok(n) => n,
            Err(overflow) => {
                let mut msg = tr!(
                    ctx,
                    "command.nl.error.invalid_increment",
                    "invalid line number increment: '{value}'",
                    value = v
                );
                if overflow {
                    msg.push_str(": Value too large for defined data type");
                }
                let _ = writeln!(io.stderr, "nl: {msg}");
                return Ok(1);
            }
        },
        None => 1,
    };

    let join_blank_lines = match p.value_of("join-blank-lines") {
        Some(v) => match parse_i64_strict(v) {
            Ok(n) if n >= 1 => n as u64,
            Ok(_) | Err(true) => {
                let msg = tr!(
                    ctx,
                    "command.nl.error.invalid_join",
                    "invalid line number of blank lines: '{value}'",
                    value = v
                );
                let _ = writeln!(io.stderr, "nl: {msg}: Numerical result out of range");
                return Ok(1);
            }
            Err(false) => {
                let msg = tr!(
                    ctx,
                    "command.nl.error.invalid_join",
                    "invalid line number of blank lines: '{value}'",
                    value = v
                );
                let _ = writeln!(io.stderr, "nl: {msg}");
                return Ok(1);
            }
        },
        None => 1,
    };

    let format = match p.value_of("number-format") {
        Some("ln") => NumberFormat::Ln,
        Some("rn") | None => NumberFormat::Rn,
        Some("rz") => NumberFormat::Rz,
        Some(v) => {
            let _ = writeln!(
                io.stderr,
                "nl: {}",
                tr!(
                    ctx,
                    "command.nl.error.numbering_format",
                    "invalid line numbering format: '{value}'",
                    value = v
                )
            );
            let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "nl"));
            return Ok(1);
        }
    };

    let no_renumber = p.has("no-renumber");
    let section_delimiter = match p.value_of("section-delimiter") {
        Some("") => Vec::new(),
        Some(v) if v.len() == 1 => {
            let mut b = v.as_bytes().to_vec();
            b.push(b':');
            b
        }
        Some(v) => v.as_bytes().to_vec(),
        None => b"\\:".to_vec(),
    };
    let separator = p
        .value_of("number-separator")
        .map(|s| s.as_bytes().to_vec())
        .unwrap_or_else(|| b"\t".to_vec());

    let starting_number = match p.value_of("starting-line-number") {
        Some(v) => match parse_i64_strict(v) {
            Ok(n) => n,
            Err(overflow) => {
                let mut msg = tr!(
                    ctx,
                    "command.nl.error.invalid_start",
                    "invalid starting line number: '{value}'",
                    value = v
                );
                if overflow {
                    msg.push_str(": Value too large for defined data type");
                }
                let _ = writeln!(io.stderr, "nl: {msg}");
                return Ok(1);
            }
        },
        None => 1,
    };

    let width = match p.value_of("number-width") {
        Some(v) => match parse_i64_strict(v) {
            Ok(n) if n >= 1 => n as usize,
            Ok(_) | Err(true) => {
                let msg = tr!(
                    ctx,
                    "command.nl.error.invalid_width",
                    "invalid line number field width: '{value}'",
                    value = v
                );
                let _ = writeln!(io.stderr, "nl: {msg}: Numerical result out of range");
                return Ok(1);
            }
            Err(false) => {
                let msg = tr!(
                    ctx,
                    "command.nl.error.invalid_width",
                    "invalid line number field width: '{value}'",
                    value = v
                );
                let _ = writeln!(io.stderr, "nl: {msg}");
                return Ok(1);
            }
        },
        None => 6,
    };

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
        blank_count: 0,
    };
    let mut all_ok = true;

    for file in &cfg.files {
        if file == "-" {
            if !crate::fs_win::stdin_is_open() {
                let _ = writeln!(io.stderr, "nl: -: Bad file descriptor");
                all_ok = false;
                continue;
            }
            let mut buf = Vec::new();
            if let Err(e) = io.stdin.read_to_end(&mut buf) {
                let _ = writeln!(io.stderr, "nl: -: {e}");
                all_ok = false;
                continue;
            }
            process_bytes(&buf, &cfg, &mut state, io)?;
        } else {
            let path = resolve(ctx, Path::new(file));
            if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                let _ = writeln!(io.stderr, "nl: {file}: Is a directory");
                all_ok = false;
                continue;
            }
            match crate::fs_win::read_file_or_fifo(&path) {
                Ok(buf) => process_bytes(&buf, &cfg, &mut state, io)?,
                Err(e) => {
                    let reason = if e.kind() == std::io::ErrorKind::PermissionDenied {
                        "Permission denied"
                    } else {
                        "No such file or directory"
                    };
                    let _ = writeln!(io.stderr, "nl: {file}: {reason}");
                    all_ok = false;
                }
            }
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

        let (r, out, _) = run_in(&sc, &["-b", "a", "-n", "rz", "-w", "3", "-s", ": "], "a\n\nb\n");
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
}
