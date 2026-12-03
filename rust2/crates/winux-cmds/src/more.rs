//! `more` — util-linux 2.39.3 compatible pager (#1488 port, #1994
//! upstream fidelity).
//!
//! Argument handling follows text-utils/more.c. `$MORE` is scanned first
//! (`env_argscan`: split on space/tab/newline, getopt's argv[0] is "MORE
//! environment variable", its operands are discarded), then argv
//! (`argscan`): a pre-pass takes `-NUM` (strtos16, then abs), `+NUM`
//! (strtos32) and `+/PATTERN` out of the vector wherever they stand, and
//! getopt_long (`dflcpsun:eVh`, GNU permutation) reads the rest, with
//! `-n`/`--lines` parsed by strtou16 (0 means "screen height - 1"). Bad
//! numbers end more with util-linux's `err`/`errx` diagnostics, rc 1.
//!
//! Output not a terminal: piped stdin is copied first, then every file
//! (`copy_file`); a file gets the `::::::::::::::` banner when there is
//! more than one file or stdin was piped. `-` is an ordinary file name.
//! Output a terminal: a small pager; with `exit_on_eof` (the default
//! unless POSIXLY_CORRECT is set; forced when stderr is not a terminal)
//! the end of a file needs no keypress. With stdin a terminal and no file
//! operand, more fails with "bad usage".
//!
//! Console facts arrive injected through [`StdioMeta`]; [`more_cmd`] (the
//! registry/ABI entry) sees the all-pipe default.

use std::ffi::OsString;
use std::io::{Read, Write};

use winux_core::{i18n, tr, try_help, CmdResult, Ctx, Io, StdioMeta};
use winux_regex::{Regex, Syntax};

use crate::argopt;
use crate::fsutil;

const USAGE: &str = "
Usage:
 more [options] <file>...

Display the contents of a file in a terminal.

Options:
 -d, --silent          display help instead of ringing bell
 -f, --logical         count logical rather than screen lines
 -l, --no-pause        suppress pause after form feed
 -c, --print-over      do not scroll, display text and clean line ends
 -p, --clean-print     do not scroll, clean screen and display text
 -e, --exit-on-eof     exit on end-of-file
 -s, --squeeze         squeeze multiple blank lines into one
 -u, --plain           suppress underlining and bold
 -n, --lines <number>  the number of lines per screenful
 -<number>             same as --lines
 +<number>             display file beginning from line number
 +/<pattern>           display file beginning from pattern match

 -h, --help            display this help
 -V, --version         display version

For more details see more(1).
";

/// c.h `print_version`.
const VERSION_TEXT: &str = "more from util-linux 2.39.3\n";

/// more.c LINES_PER_PAGE: the page height without a terminal to ask.
const LINES_PER_PAGE: i64 = 24;

/// getopt_long's table: `dflcpsun:eVh` and more.c `longopts[]`.
const LONGOPTS: &[(&str, bool, u8)] = &[
    ("silent", false, b'd'),
    ("logical", false, b'f'),
    ("no-pause", false, b'l'),
    ("print-over", false, b'c'),
    ("clean-print", false, b'p'),
    ("exit-on-eof", false, b'e'),
    ("squeeze", false, b's'),
    ("plain", false, b'u'),
    ("lines", true, b'n'),
    ("version", false, b'V'),
    ("help", false, b'h'),
];
const SHORTOPTS: &[u8] = b"dflcpsuneVh";

/// The more.c `struct more_control` fields this pager uses.
struct Ctl {
    suppress_bell: bool,
    squeeze_spaces: bool,
    exit_on_eof: bool,
    lines_per_screen: i64,
    next_jump: i64,
    next_search: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NumError {
    Inval,
    Range,
}

/// strtoimax() as used by util-linux: leading white space, an optional
/// sign, base-10 digits. Err(Range) on overflow, Err(Inval) without
/// digits; Ok also returns where the digits ended.
fn strtoimax(s: &[u8]) -> Result<(i128, usize), NumError> {
    let mut i = 0usize;
    while i < s.len() && (s[i] == b' ' || (b'\t'..=b'\r').contains(&s[i])) {
        i += 1;
    }
    let mut neg = false;
    if i < s.len() && (s[i] == b'+' || s[i] == b'-') {
        neg = s[i] == b'-';
        i += 1;
    }
    let start = i;
    let mut val: i128 = 0;
    let mut overflow = false;
    while i < s.len() && s[i].is_ascii_digit() {
        if !overflow {
            val = val * 10 + i128::from(s[i] - b'0');
            if val > i128::from(u64::MAX) {
                overflow = true;
            }
        }
        i += 1;
    }
    if i == start {
        return Err(NumError::Inval);
    }
    if overflow {
        return Err(NumError::Range);
    }
    Ok((if neg { -val } else { val }, i))
}

/// strutils.c `str2num_or_err` (strtos16/strtos32_or_err): signed with
/// bounds.
fn str2num(s: &str, low: i64, up: i64) -> Result<i64, NumError> {
    if s.is_empty() {
        return Err(NumError::Inval);
    }
    let (v, end) = strtoimax(s.as_bytes())?;
    if v < i128::from(i64::MIN) || v > i128::from(i64::MAX) {
        return Err(NumError::Range);
    }
    if end != s.len() {
        return Err(NumError::Inval);
    }
    let v = v as i64;
    if v < low || v > up {
        return Err(NumError::Range);
    }
    Ok(v)
}

/// strutils.c `str2unum_or_err` (strtou16_or_err): ul_strtou64 rejects
/// any negative number with ERANGE before it looks at trailing garbage.
fn str2unum(s: &str, up: u64) -> Result<u64, NumError> {
    if s.is_empty() {
        return Err(NumError::Inval);
    }
    let b = s.as_bytes();
    let v = match strtoimax(b) {
        Ok((v, _)) if v < 0 => return Err(NumError::Range),
        Ok((v, end)) => {
            if v > i128::from(u64::MAX) {
                return Err(NumError::Range);
            }
            if end != b.len() {
                return Err(NumError::Inval);
            }
            v as u64
        }
        // strtoimax overflowed: strtoumax decides (only "-0"-like and
        // in-range unsigned text survive, which strtoimax already took)
        Err(e) => return Err(e),
    };
    if v > up {
        return Err(NumError::Range);
    }
    Ok(v)
}

/// isdigit_string(): non-empty and all ASCII digits.
fn isdigit_string(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())
}

/// `more: <msg>` on stderr.
fn warn(io: &mut Io, msg: &str) {
    let _ = writeln!(io.stderr, "more: {msg}");
}

/// The strtoxx_or_err() failure: `err` (with strerror) for ERANGE,
/// `errx` otherwise.
fn number_error(ctx: &Ctx, io: &mut Io, prefix_parse: bool, value: &str, e: NumError) {
    let msg = match (prefix_parse, e) {
        (true, _) => tr!(
            ctx,
            "command.more.error.number_range",
            "failed to parse number: '{value}': Numerical result out of range",
            value = value
        ),
        (false, NumError::Range) => tr!(
            ctx,
            "command.more.error.argument_range",
            "argument error: '{value}': Numerical result out of range",
            value = value
        ),
        (false, NumError::Inval) => tr!(
            ctx,
            "command.more.error.argument",
            "argument error: '{value}'",
            value = value
        ),
    };
    warn(io, &msg);
}

/// A getopt diagnostic: `<argv0>: <msg>` then util-linux `errtryhelp`,
/// which names the program itself.
fn getopt_error(ctx: &Ctx, io: &mut Io, argv0: &str, msg: &str) -> u32 {
    let _ = writeln!(io.stderr, "{argv0}: {msg}");
    let _ = writeln!(io.stderr, "{}", try_help(ctx, "more"));
    1
}

/// more.c `argscan`: Ok(operands), or Err(exit status) once an option
/// ended more (`-h`, `-V`, a bad option or number).
fn argscan(
    ctl: &mut Ctl,
    argv0: &str,
    args: Vec<String>,
    posixly_correct: bool,
    io: &mut Io,
    ctx: &Ctx,
) -> Result<Vec<String>, u32> {
    // the number options and +args, wherever they stand
    let mut rest: Vec<String> = Vec::with_capacity(args.len());
    for a in args {
        if a.strip_prefix('-').is_some_and(isdigit_string) {
            match str2num(&a, i64::from(i16::MIN), i64::from(i16::MAX)) {
                Ok(v) => ctl.lines_per_screen = v.abs(),
                Err(e) => {
                    number_error(ctx, io, true, &a, e);
                    return Err(1);
                }
            }
            continue;
        }
        if let Some(plus) = a.strip_prefix('+') {
            if isdigit_string(plus) {
                match str2num(&a, i64::from(i32::MIN), i64::from(i32::MAX)) {
                    Ok(v) => ctl.next_jump = v - 1,
                    Err(e) => {
                        number_error(ctx, io, true, &a, e);
                        return Err(1);
                    }
                }
                continue;
            }
            if let Some(pattern) = plus.strip_prefix('/') {
                ctl.next_search = Some(pattern.to_string());
                continue;
            }
        }
        rest.push(a);
    }

    // getopt_long("dflcpsun:eVh"), GNU argument permutation
    let mut operands = Vec::new();
    let mut i = 0usize;
    while i < rest.len() {
        let arg = rest[i].clone();
        i += 1;
        if arg == "--" {
            operands.extend(rest[i..].iter().cloned());
            break;
        }
        if let Some(body) = arg.strip_prefix("--") {
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (body, None),
            };
            let exact = LONGOPTS.iter().find(|(n, _, _)| *n == name);
            let matches: Vec<&(&str, bool, u8)> = LONGOPTS
                .iter()
                .filter(|(n, _, _)| n.starts_with(name))
                .collect();
            let found = match (exact, matches.len()) {
                (Some(o), _) => *o,
                (None, 1) => *matches[0],
                (None, 0) => {
                    let msg = argopt::unrecognized_option(ctx, &arg);
                    return Err(getopt_error(ctx, io, argv0, &msg));
                }
                (None, _) => {
                    let list: Vec<String> =
                        matches.iter().map(|(n, _, _)| format!("'--{n}'")).collect();
                    let msg = argopt::ambiguous_option(ctx, &format!("--{name}"), &list.join(" "));
                    return Err(getopt_error(ctx, io, argv0, &msg));
                }
            };
            let (long, has_arg, key) = found;
            let value = if has_arg {
                match inline {
                    Some(v) => Some(v.to_string()),
                    None if i < rest.len() => {
                        i += 1;
                        Some(rest[i - 1].clone())
                    }
                    None => {
                        let msg = argopt::option_requires_argument(ctx, &format!("--{long}"));
                        return Err(getopt_error(ctx, io, argv0, &msg));
                    }
                }
            } else {
                if inline.is_some() {
                    let msg = argopt::option_no_argument(ctx, &format!("--{long}"));
                    return Err(getopt_error(ctx, io, argv0, &msg));
                }
                None
            };
            option(ctl, key, value.as_deref(), io, ctx)?;
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            let cluster = arg.as_bytes();
            let mut k = 1usize;
            while k < cluster.len() {
                let c = cluster[k];
                k += 1;
                if !SHORTOPTS.contains(&c) {
                    let shown = String::from_utf8_lossy(&cluster[k - 1..k]).into_owned();
                    let msg = argopt::invalid_option(ctx, &shown);
                    return Err(getopt_error(ctx, io, argv0, &msg));
                }
                if c == b'n' {
                    let value = if k < cluster.len() {
                        String::from_utf8_lossy(&cluster[k..]).into_owned()
                    } else if i < rest.len() {
                        i += 1;
                        rest[i - 1].clone()
                    } else {
                        let msg = argopt::short_option_requires_argument(ctx, "n");
                        return Err(getopt_error(ctx, io, argv0, &msg));
                    };
                    option(ctl, b'n', Some(&value), io, ctx)?;
                    break;
                }
                option(ctl, c, None, io, ctx)?;
            }
            continue;
        }
        if posixly_correct {
            // REQUIRE_ORDER: the first operand ends the options
            operands.push(arg);
            operands.extend(rest[i..].iter().cloned());
            break;
        }
        operands.push(arg);
    }
    Ok(operands)
}

/// One option returned by getopt (more.c's switch).
fn option(ctl: &mut Ctl, key: u8, value: Option<&str>, io: &mut Io, ctx: &Ctx) -> Result<(), u32> {
    match key {
        b'd' => ctl.suppress_bell = true,
        b's' => ctl.squeeze_spaces = true,
        b'e' => ctl.exit_on_eof = true,
        // -l, -f, -c, -p and -u are terminal-capability modes; this pager
        // writes plain lines, so they are accepted with no further effect.
        b'l' | b'f' | b'c' | b'p' | b'u' => {}
        b'n' => {
            let v = value.unwrap_or("");
            match str2unum(v, u64::from(u16::MAX)) {
                Ok(n) => ctl.lines_per_screen = n as i64,
                Err(e) => {
                    number_error(ctx, io, false, v, e);
                    return Err(1);
                }
            }
        }
        b'V' => {
            let _ = io.stdout.write_all(VERSION_TEXT.as_bytes());
            return Err(0);
        }
        _ => {
            // 'h'
            let _ = io
                .stdout
                .write_all(i18n::text(ctx, "command.more.usage", USAGE).as_bytes());
            return Err(0);
        }
    }
    Ok(())
}

pub fn more_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    more_with_meta(args, io, ctx, &StdioMeta::pipe())
}

pub fn more_with_meta(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> CmdResult {
    let posixly_correct = ctx.env.get("POSIXLY_CORRECT").is_some();
    let mut ctl = Ctl {
        suppress_bell: false,
        squeeze_spaces: false,
        exit_on_eof: !posixly_correct,
        lines_per_screen: 0,
        next_jump: 0,
        next_search: None,
    };

    if let Some(env) = ctx.env.get("MORE") {
        let env = env.to_string_lossy().into_owned();
        let tokens: Vec<String> = env
            .split([' ', '\n', '\t'])
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect();
        let argv0 = tr!(ctx, "command.more.env_argv0", "MORE environment variable");
        // the environment's operands are replaced by argv's (more.c)
        if let Err(rc) = argscan(&mut ctl, &argv0, tokens, posixly_correct, io, ctx) {
            return Ok(rc);
        }
    }
    let args: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let files = match argscan(&mut ctl, "more", args, posixly_correct, io, ctx) {
        Ok(f) => f,
        Err(rc) => return Ok(rc),
    };

    // more.c initterm()/main()
    let no_tty_out = !stdio.is_tty(1);
    let no_tty_in = !stdio.is_tty(0);
    if !stdio.is_tty(2) {
        // the keys cannot be read: never wait at end of file
        ctl.exit_on_eof = true;
    }
    let lines_per_page = if no_tty_out {
        LINES_PER_PAGE
    } else {
        ctx.env
            .get("LINES")
            .and_then(|v| v.to_string_lossy().trim().parse::<i64>().ok())
            .filter(|&n| n > 0)
            .unwrap_or(LINES_PER_PAGE)
    };
    if ctl.lines_per_screen == 0 {
        ctl.lines_per_screen = lines_per_page - 1;
    }
    let mut more = More {
        ctl,
        lines_per_page,
        print_banner: files.len() > 1,
        first_file: true,
        no_tty_in,
    };
    if !no_tty_in && files.is_empty() {
        let msg = tr!(ctx, "command.more.error.bad_usage", "bad usage");
        warn(io, &msg);
        let _ = writeln!(io.stderr, "{}", try_help(ctx, "more"));
        return Ok(1);
    }
    if no_tty_in {
        if no_tty_out {
            let _ = copy_stream(&mut *io.stdin, &mut *io.stdout);
        } else {
            let mut data = Vec::new();
            let _ = io.stdin.read_to_end(&mut data);
            if more.display(&data, None, io, ctx) == Flow::Quit {
                return Ok(0);
            }
        }
        more.no_tty_in = false;
        more.print_banner = true;
        more.first_file = false;
    }
    for name in &files {
        let Some(mut data) = more.checkf(name, io, ctx) else {
            more.first_file = false;
            continue;
        };
        if no_tty_out {
            more.copy_display(data, name, io, ctx);
        } else {
            if !more.first_file && more.next_file_prompt(name, io, ctx) == Flow::Quit {
                return Ok(0);
            }
            let mut bytes = Vec::new();
            let _ = data.read_to_end(&mut bytes);
            if more.display(&bytes, Some(name), io, ctx) == Flow::Quit {
                return Ok(0);
            }
        }
        more.first_file = false;
    }
    Ok(0)
}

fn copy_stream(reader: &mut dyn Read, writer: &mut dyn Write) -> std::io::Result<()> {
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        writer.write_all(&buf[..n])?;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Flow {
    Next,
    Quit,
}

/// Where the first-file positioning (+NUM, +/PATTERN) leaves the input:
/// text written before the banner, and the byte offset to show from.
struct Start {
    preamble: String,
    offset: usize,
    /// The matched line of a piped input, written after the banner and
    /// before the rest (search(): `puts(line_buf)`).
    shown_line: Option<String>,
}

struct More {
    ctl: Ctl,
    lines_per_page: i64,
    print_banner: bool,
    first_file: bool,
    no_tty_in: bool,
}

/// The byte offset of every line start in `data`.
fn line_starts(data: &[u8]) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (i, &c) in data.iter().enumerate() {
        if c == b'\n' && i + 1 < data.len() {
            starts.push(i + 1);
        }
    }
    if data.is_empty() {
        starts.clear();
    }
    starts
}

fn line_at<'d>(data: &'d [u8], starts: &[usize], i: usize) -> &'d [u8] {
    let end = starts.get(i + 1).copied().unwrap_or(data.len());
    let l = &data[starts[i]..end];
    l.strip_suffix(b"\n").unwrap_or(l)
}

fn banner(name: &str) -> String {
    format!("::::::::::::::\n{name}\n::::::::::::::\n")
}

impl More {
    /// more.c `checkf`: open the file; a directory is announced on stdout
    /// and skipped, an open failure is a warning.
    fn checkf(&self, name: &str, io: &mut Io, ctx: &Ctx) -> Option<Box<dyn Read>> {
        let path = fsutil::resolve(ctx, name);
        if std::fs::metadata(&path)
            .map(|m| m.is_dir())
            .unwrap_or(false)
        {
            let text = tr!(
                ctx,
                "command.more.directory",
                "\n*** {file}: directory ***\n\n",
                file = name
            );
            let _ = io.stdout.write_all(text.as_bytes());
            return None;
        }
        match fsutil::open_read_operand(ctx, name) {
            Ok(r) => Some(r),
            Err(e) => {
                let msg = tr!(
                    ctx,
                    "command.more.error.cannot_open",
                    "cannot open {file}",
                    file = name
                );
                warn(
                    io,
                    &format!("{msg}: {}", fsutil::gnu_open_reason(ctx, name, &e, false)),
                );
                None
            }
        }
    }

    /// more.c `display_file`'s first-file preamble: `skip_lines` (+NUM)
    /// then `search` (+/PATTERN), over the whole input.
    fn position(&self, data: &[u8], ctx: &Ctx) -> Start {
        let starts = line_starts(data);
        let mut start = Start {
            preamble: String::new(),
            offset: 0,
            shown_line: None,
        };
        if !self.first_file {
            return start;
        }
        let mut idx = 0usize;
        if self.ctl.next_jump > 0 {
            // skip_lines(): whole lines, stopping at end of file
            idx = usize::try_from(self.ctl.next_jump)
                .unwrap_or(usize::MAX)
                .min(starts.len());
            start.offset = starts.get(idx).copied().unwrap_or(data.len());
        }
        let Some(pattern) = self.ctl.next_search.as_deref() else {
            return start;
        };
        let re = if pattern.is_empty() {
            None
        } else {
            match Regex::compile(Syntax::Basic, pattern) {
                Ok(re) => Some(re),
                Err(e) => {
                    // more_error(): the regerror text, no newline
                    start.preamble.push_str(e.message());
                    return start;
                }
            }
        };
        let found = (idx..starts.len()).find(|&i| match &re {
            None => true,
            Some(re) => re.find_at_bytes(line_at(data, &starts, i), 0).is_some(),
        });
        match found {
            Some(m) => {
                let lncount = m - idx + 1;
                if (lncount > 1 && self.no_tty_in) || lncount > 3 {
                    let skipping = tr!(ctx, "command.more.skipping", "...skipping");
                    start.preamble.push_str(&format!("\n{skipping}\n"));
                }
                if self.no_tty_in {
                    // a pipe cannot seek back: the matched line is printed
                    // and the display continues after it
                    let line = String::from_utf8_lossy(line_at(data, &starts, m)).into_owned();
                    start.shown_line = Some(line);
                    start.offset = starts.get(m + 1).copied().unwrap_or(data.len());
                } else {
                    start.offset = starts[m.saturating_sub(2).max(idx)];
                }
            }
            None => {
                let msg = tr!(ctx, "command.more.pattern_not_found", "Pattern not found");
                if self.no_tty_in {
                    start.preamble.push_str(&format!("\n{msg}\n"));
                    start.offset = usize::MAX;
                } else {
                    start.preamble.push_str(&msg);
                }
            }
        }
        start
    }

    /// The not-a-terminal `display_file`: positioning (first file only),
    /// the banner, then `copy_file`.
    fn copy_display(&mut self, mut data: Box<dyn Read + '_>, name: &str, io: &mut Io, ctx: &Ctx) {
        let positioned =
            self.first_file && (self.ctl.next_jump > 0 || self.ctl.next_search.is_some());
        if !positioned {
            if self.print_banner {
                let _ = io.stdout.write_all(banner(name).as_bytes());
            }
            let _ = copy_stream(&mut *data, &mut *io.stdout);
            return;
        }
        let mut bytes = Vec::new();
        let _ = data.read_to_end(&mut bytes);
        let start = self.position(&bytes, ctx);
        let _ = io.stdout.write_all(start.preamble.as_bytes());
        if start.offset == usize::MAX {
            return;
        }
        if self.print_banner {
            let _ = io.stdout.write_all(banner(name).as_bytes());
        }
        if let Some(line) = start.shown_line {
            let _ = writeln!(io.stdout, "{line}");
        }
        let _ = io.stdout.write_all(&bytes[start.offset.min(bytes.len())..]);
    }

    fn read_key(&self, io: &mut Io) -> Option<u8> {
        let mut b = [0u8; 1];
        match io.stdin.read(&mut b) {
            Ok(1) => Some(b[0]),
            _ => None,
        }
    }

    /// more.c `output_prompt`.
    fn prompt(&self, suffix: &str, io: &mut Io, ctx: &Ctx) {
        let mut p = tr!(ctx, "command.more.prompt.more", "--More--");
        p.push_str(suffix);
        if self.ctl.suppress_bell {
            p.push_str(&tr!(
                ctx,
                "command.more.prompt.press_space",
                "[Press space to continue, 'q' to quit.]"
            ));
        }
        let _ = io.stdout.write_all(p.as_bytes());
    }

    /// The prompt shown before every file after the first.
    fn next_file_prompt(&mut self, name: &str, io: &mut Io, ctx: &Ctx) -> Flow {
        let suffix = tr!(
            ctx,
            "command.more.prompt.next_file",
            "(Next file: {file})",
            file = name
        );
        self.prompt(&suffix, io, ctx);
        let key = self.read_key(io);
        let _ = io.stdout.write_all(b"\r\x1b[K");
        match key {
            None | Some(b'q' | b'Q') => Flow::Quit,
            _ => Flow::Next,
        }
    }

    /// The terminal `display_file` + `screen`: a screenful at a time; at
    /// end of file exit_on_eof moves on without a prompt.
    fn display(&mut self, data: &[u8], name: Option<&str>, io: &mut Io, ctx: &Ctx) -> Flow {
        let start = self.position(data, ctx);
        let _ = io.stdout.write_all(start.preamble.as_bytes());
        if start.offset == usize::MAX {
            return Flow::Quit;
        }
        let mut left = self.ctl.lines_per_screen.max(1);
        if self.print_banner {
            if let Some(name) = name {
                let _ = io.stdout.write_all(banner(name).as_bytes());
                // the banner's three lines come out of the first screen
                left = left.min(self.lines_per_page - 4);
            }
        }
        if let Some(line) = &start.shown_line {
            let _ = writeln!(io.stdout, "{line}");
        }
        let body = &data[start.offset.min(data.len())..];
        let starts = line_starts(body);
        let mut i = 0usize;
        let mut prev_blank = false;
        let mut is_eof = false;
        loop {
            let mut shown = 0i64;
            while shown < left {
                if i >= starts.len() {
                    is_eof = true;
                    if self.ctl.exit_on_eof {
                        return Flow::Next;
                    }
                    // screen(): an exhausted file prints empty lines
                    let _ = io.stdout.write_all(b"\n");
                    shown += 1;
                    continue;
                }
                let line = line_at(body, &starts, i);
                i += 1;
                let blank = line.is_empty();
                if self.ctl.squeeze_spaces && blank && prev_blank {
                    continue;
                }
                prev_blank = blank;
                let _ = io.stdout.write_all(line);
                let _ = io.stdout.write_all(b"\n");
                shown += 1;
            }
            if i >= starts.len() {
                is_eof = true;
                if self.ctl.exit_on_eof {
                    return Flow::Next;
                }
            }
            // output_prompt(): the percentage of a file, "(END)" at its end
            let suffix = if !self.no_tty_in && !data.is_empty() {
                let pos = start.offset + starts.get(i).copied().unwrap_or(body.len());
                let pct = pos * 100 / data.len();
                if pct >= 100 {
                    format!("\r\x1b[K{}", tr!(ctx, "command.more.prompt.end", "(END)"))
                } else {
                    tr!(
                        ctx,
                        "command.more.prompt.percent",
                        "({percent}%)",
                        percent = pct
                    )
                }
            } else if is_eof {
                format!("\r\x1b[K{}", tr!(ctx, "command.more.prompt.end", "(END)"))
            } else {
                String::new()
            };
            self.prompt(&suffix, io, ctx);
            let key = self.read_key(io);
            let _ = io.stdout.write_all(b"\r\x1b[K");
            match key {
                None | Some(b'q' | b'Q') => return Flow::Quit,
                Some(b'\n' | b'\r' | b'j') => left = 1,
                Some(b'd' | 0x04) => left = (self.lines_per_page / 2 - 1).max(1),
                Some(b':') => match self.read_key(io) {
                    Some(b'n') => return Flow::Next,
                    Some(b'q' | b'Q') | None => return Flow::Quit,
                    _ => left = 0,
                },
                Some(b' ' | b'z' | b'f') => left = self.ctl.lines_per_screen.max(1),
                _ => left = 0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{more_cmd, more_with_meta};
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};
    use winux_core::StdioMeta;

    const BANNER_A: &str = "::::::::::::::\na.txt\n::::::::::::::\n";

    fn scratch(tag: &str) -> ScratchCtx {
        let sc = ScratchCtx::new(tag);
        fs::write(sc.path("a.txt"), b"hello\n").unwrap();
        fs::write(sc.path("b.txt"), b"world\n").unwrap();
        sc
    }

    fn run(sc: &ScratchCtx, args: &[&str], stdin: &str, tty: [bool; 3]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new(stdin);
        let rc = more_with_meta(
            &owned,
            &mut io.split(),
            &sc.ctx(),
            &StdioMeta::with_tty(tty),
        )
        .unwrap();
        (rc, io.out(), io.err())
    }

    /// stdin a terminal, stdout a pipe: the files are copied.
    const OUT_PIPE: [bool; 3] = [true, false, true];
    const ALL_PIPE: [bool; 3] = [false, false, false];
    const ALL_TTY: [bool; 3] = [true, true, true];

    #[test]
    fn non_tty_stdin_and_file_positioning() {
        let sc = scratch("more_pipe");
        let mut io = MemIo::new("line1\nline2\n");
        let rc = more_cmd(&[], &mut io.split(), &sc.ctx()).unwrap();
        assert_eq!((rc, io.out()), (0, "line1\nline2\n".to_string()));

        fs::write(sc.path("n.txt"), b"one\ntwo\nthree\n").unwrap();
        assert_eq!(
            run(&sc, &["+2", "n.txt"], "", OUT_PIPE),
            (0, "two\nthree\n".into(), String::new())
        );
        // piped stdin comes first, then every file gets the banner and no
        // positioning (first_file was used up by stdin)
        assert_eq!(
            run(&sc, &["+2", "a.txt"], "in\n", ALL_PIPE),
            (0, format!("in\n{BANNER_A}hello\n"), String::new())
        );
    }

    #[test]
    fn directory_banner_and_missing_file_exit_zero() {
        let sc = scratch("more_dir_missing");
        fs::create_dir(sc.path("sub")).unwrap();
        assert_eq!(
            run(&sc, &["sub", "nope.txt"], "", OUT_PIPE),
            (
                0,
                "\n*** sub: directory ***\n\n".into(),
                "more: cannot open nope.txt: No such file or directory\n".into()
            )
        );
    }

    #[test]
    fn zero_lines_is_accepted() {
        // #1994 item 1: -n 0 / --lines=0 / -0 mean "screen height - 1"
        let sc = scratch("more_zero");
        for args in [
            &["-n", "0", "a.txt"][..],
            &["--lines=0", "a.txt"],
            &["-0", "a.txt"],
        ] {
            assert_eq!(
                run(&sc, args, "", OUT_PIPE),
                (0, "hello\n".into(), String::new()),
                "{args:?}"
            );
        }
    }

    #[test]
    fn lines_value_is_strtou16() {
        // #1994 item 2
        let sc = scratch("more_u16");
        assert_eq!(run(&sc, &["-n", "65535", "a.txt"], "", OUT_PIPE).0, 0);
        assert_eq!(
            run(&sc, &["-n", "65536", "a.txt"], "", OUT_PIPE),
            (
                1,
                String::new(),
                "more: argument error: '65536': Numerical result out of range\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["-n", "4294967295", "a.txt"], "", OUT_PIPE).2,
            "more: argument error: '4294967295': Numerical result out of range\n"
        );
        assert_eq!(
            run(&sc, &["--lines=-1", "a.txt"], "", OUT_PIPE).2,
            "more: argument error: '-1': Numerical result out of range\n"
        );
        assert_eq!(
            run(&sc, &["-nabc", "a.txt"], "", OUT_PIPE).2,
            "more: argument error: 'abc'\n"
        );
        // the -NUM pre-pass runs first: "-5" is taken, -n gets "a.txt"
        assert_eq!(
            run(&sc, &["-n", "-5", "a.txt"], "", OUT_PIPE),
            (1, String::new(), "more: argument error: 'a.txt'\n".into())
        );
    }

    #[test]
    fn number_and_plus_options_are_range_checked() {
        // #1994 items 3+4
        let sc = scratch("more_s16");
        assert_eq!(run(&sc, &["-32768", "a.txt"], "", OUT_PIPE).0, 0);
        assert_eq!(
            run(&sc, &["-32769", "a.txt"], "", OUT_PIPE),
            (
                1,
                String::new(),
                "more: failed to parse number: '-32769': Numerical result out of range\n".into()
            )
        );
        assert_eq!(
            run(&sc, &["-40000", "a.txt"], "", OUT_PIPE).2,
            "more: failed to parse number: '-40000': Numerical result out of range\n"
        );
        assert_eq!(
            run(&sc, &["+2147483647", "a.txt"], "", OUT_PIPE),
            (0, String::new(), String::new())
        );
        assert_eq!(
            run(&sc, &["+2147483648", "a.txt"], "", OUT_PIPE),
            (
                1,
                String::new(),
                "more: failed to parse number: '+2147483648': Numerical result out of range\n"
                    .into()
            )
        );
        assert_eq!(
            run(&sc, &["+4000000000", "a.txt"], "", OUT_PIPE).2,
            "more: failed to parse number: '+4000000000': Numerical result out of range\n"
        );
    }

    #[test]
    fn dash_is_a_file_name() {
        // #1994 item 5: piped stdin is copied, "-" is then a missing file
        let sc = scratch("more_dash");
        assert_eq!(
            run(&sc, &["-"], "in\n", ALL_PIPE),
            (
                0,
                "in\n".into(),
                "more: cannot open -: No such file or directory\n".into()
            )
        );
        fs::write(sc.path("-"), b"dash\n").unwrap();
        assert_eq!(run(&sc, &["-"], "", OUT_PIPE).1, "dash\n");
    }

    #[test]
    fn two_files_get_banners_without_piped_stdin() {
        // #1994 item 6
        let sc = scratch("more_banner");
        assert_eq!(
            run(&sc, &["a.txt", "b.txt"], "", OUT_PIPE),
            (
                0,
                format!("{BANNER_A}hello\n::::::::::::::\nb.txt\n::::::::::::::\nworld\n"),
                String::new()
            )
        );
        // one file and a terminal stdin: no banner
        assert_eq!(run(&sc, &["a.txt"], "", OUT_PIPE).1, "hello\n");
    }

    #[test]
    fn more_environment_variable_is_scanned_first() {
        // #1994 item 7
        let mut sc = scratch("more_env");
        sc.env.set("MORE", "-n 70000");
        assert_eq!(
            run(&sc, &["a.txt"], "", OUT_PIPE),
            (
                1,
                String::new(),
                "more: argument error: '70000': Numerical result out of range\n".into()
            )
        );
        let mut sc = scratch("more_env_bad");
        sc.env.set("MORE", "--bogus");
        assert_eq!(
            run(&sc, &["a.txt"], "", OUT_PIPE),
            (
                1,
                String::new(),
                "MORE environment variable: unrecognized option '--bogus'\n\
                 Try 'more --help' for more information.\n"
                    .into()
            )
        );
        // operands in MORE are discarded; options apply
        let mut sc = scratch("more_env_ok");
        sc.env.set("MORE", "-s\tb.txt\n-d");
        assert_eq!(
            run(&sc, &["a.txt"], "", OUT_PIPE),
            (0, "hello\n".into(), String::new())
        );
        let mut sc = scratch("more_env_version");
        sc.env.set("MORE", "-V");
        assert_eq!(
            run(&sc, &["a.txt"], "", OUT_PIPE).1,
            "more from util-linux 2.39.3\n"
        );
    }

    #[test]
    fn no_file_with_terminal_stdin_is_bad_usage() {
        // #1994 item 8
        let sc = scratch("more_bad_usage");
        let expected = (
            1,
            String::new(),
            "more: bad usage\nTry 'more --help' for more information.\n".to_string(),
        );
        assert_eq!(run(&sc, &[], "", OUT_PIPE), expected);
        assert_eq!(run(&sc, &[], "", ALL_TTY), expected);
    }

    #[test]
    fn end_of_file_needs_no_key_by_default() {
        // #1994 item 9: exit_on_eof unless POSIXLY_CORRECT
        let sc = scratch("more_eof");
        assert_eq!(
            run(&sc, &["a.txt"], "", ALL_TTY),
            (0, "hello\n".into(), String::new())
        );
        let mut sc = scratch("more_eof_posix");
        sc.env.set("POSIXLY_CORRECT", "1");
        sc.env.set("LINES", "4");
        let (rc, out, _) = run(&sc, &["a.txt"], "q", ALL_TTY);
        assert_eq!(rc, 0);
        assert_eq!(out, "hello\n\n\n--More--\r\x1b[K(END)\r\x1b[K");
        // stderr not a terminal forces exit_on_eof again
        assert_eq!(run(&sc, &["a.txt"], "", [true, true, false]).1, "hello\n");
        // -e also forces it
        assert_eq!(run(&sc, &["-e", "a.txt"], "", ALL_TTY).1, "hello\n");
    }

    #[test]
    fn interactive_pages_and_next_file_prompt() {
        let mut sc = scratch("more_tty");
        sc.env.set("LINES", "3");
        fs::write(sc.path("five.txt"), b"1\n2\n3\n4\n5\n").unwrap();
        // two lines per screen, percent prompt, -d hint
        let (_, out, _) = run(&sc, &["-d", "five.txt"], "  ", ALL_TTY);
        assert_eq!(
            out,
            "1\n2\n--More--(40%)[Press space to continue, 'q' to quit.]\r\x1b[K3\n4\n\
             --More--(80%)[Press space to continue, 'q' to quit.]\r\x1b[K5\n"
        );
        // between files: banner, then "(Next file: ...)" before the next
        sc.env.set("LINES", "10");
        let (_, out, _) = run(&sc, &["a.txt", "b.txt"], " ", ALL_TTY);
        assert_eq!(
            out,
            format!("{BANNER_A}hello\n--More--(Next file: b.txt)\r\x1b[K::::::::::::::\nb.txt\n::::::::::::::\nworld\n")
        );
        // q at the prompt ends more
        sc.env.set("LINES", "3");
        let (rc, out, _) = run(&sc, &["five.txt"], "q", ALL_TTY);
        assert_eq!((rc, out.as_str()), (0, "1\n2\n--More--(40%)\r\x1b[K"));
    }

    #[test]
    fn plus_pattern_positions_like_more_search() {
        let sc = scratch("more_search");
        fs::write(sc.path("p.txt"), b"alpha\nbeta\nneedle here\nomega\n").unwrap();
        // match on line 3: two lines of context, no "...skipping"
        assert_eq!(
            run(&sc, &["+/needle", "p.txt"], "", OUT_PIPE).1,
            "alpha\nbeta\nneedle here\nomega\n"
        );
        fs::write(sc.path("q.txt"), b"1\n2\n3\n4\nx5\n6\n").unwrap();
        assert_eq!(
            run(&sc, &["+/x", "q.txt"], "", OUT_PIPE).1,
            "\n...skipping\n3\n4\nx5\n6\n"
        );
        assert_eq!(
            run(&sc, &["+/zz", "q.txt"], "", OUT_PIPE).1,
            "Pattern not found1\n2\n3\n4\nx5\n6\n"
        );
        // the pattern is a POSIX basic regular expression
        assert_eq!(
            run(&sc, &["+/^x[0-9]", "q.txt"], "", OUT_PIPE).1,
            "\n...skipping\n3\n4\nx5\n6\n"
        );
    }

    #[test]
    fn getopt_diagnostics_and_help() {
        let sc = scratch("more_getopt");
        let tail = "Try 'more --help' for more information.\n";
        assert_eq!(
            run(&sc, &["--bogus", "a.txt"], "", OUT_PIPE),
            (
                1,
                String::new(),
                format!("more: unrecognized option '--bogus'\n{tail}")
            )
        );
        assert_eq!(
            run(&sc, &["-x", "a.txt"], "", OUT_PIPE).2,
            format!("more: invalid option -- 'x'\n{tail}")
        );
        assert_eq!(
            run(&sc, &["--s", "a.txt"], "", OUT_PIPE).2,
            format!(
                "more: option '--s' is ambiguous; possibilities: '--silent' '--squeeze'\n{tail}"
            )
        );
        assert_eq!(
            run(&sc, &["a.txt", "--lines"], "", OUT_PIPE).2,
            format!("more: option '--lines' requires an argument\n{tail}")
        );
        assert_eq!(
            run(&sc, &["a.txt", "-n"], "", OUT_PIPE).2,
            format!("more: option requires an argument -- 'n'\n{tail}")
        );
        assert_eq!(
            run(&sc, &["--silent=1", "a.txt"], "", OUT_PIPE).2,
            format!("more: option '--silent' doesn't allow an argument\n{tail}")
        );
        let (rc, out, _) = run(&sc, &["-h"], "", OUT_PIPE);
        assert_eq!(rc, 0);
        assert!(out.starts_with("\nUsage:\n more [options] <file>...\n"));
        assert!(out.contains(" -h, --help            display this help\n"));
        assert_eq!(run(&sc, &["--help"], "", OUT_PIPE).1, out);
        assert_eq!(
            run(&sc, &["--vers"], "", OUT_PIPE).1,
            "more from util-linux 2.39.3\n"
        );
        // abbreviations and clusters
        assert_eq!(
            run(&sc, &["--sq", "-sun5", "a.txt"], "", OUT_PIPE),
            (0, "hello\n".into(), String::new())
        );
        // POSIXLY_CORRECT stops at the first operand
        let mut sc = scratch("more_posix_order");
        sc.env.set("POSIXLY_CORRECT", "1");
        assert_eq!(
            run(&sc, &["a.txt", "-s"], "", OUT_PIPE).2,
            "more: cannot open -s: No such file or directory\n"
        );
    }
}
