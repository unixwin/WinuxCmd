//! `dircolors` — output commands to set the `LS_COLORS` environment variable
//! (`#1488` port; GNU coreutils 9.4 compatibility, `#1971`).
//!
//! Oracle: coreutils 9.4 `src/dircolors.c` and `src/dircolors.hin`, probed
//! byte-for-byte under WSL (Ubuntu 24.04, `dircolors (GNU coreutils) 9.4`).
//!
//! * `--help` is the 9.4 usage (merged `-b, --sh, --bourne-shell` lines,
//!   the `--print-database` pointer and the coreutils ancillary block);
//!   `--version` is the coreutils block written by H. Peter Anvin.
//! * The precompiled database is 9.4's `dircolors.hin`, exactly as
//!   `dircolors -p` prints it ([`DEFAULT_DATABASE`]).
//! * Without `-b`/`-c` (and without `--print-ls-colors`) the syntax comes
//!   from `$SHELL`: a last component of `csh`/`tcsh` selects the C shell,
//!   anything else the Bourne shell, and an unset or empty `SHELL` is
//!   `no SHELL environment variable, and no shell type option given`, rc 1.
//!   (Windows: `\` also ends a component.)
//! * `TERM`/`COLORTERM` lines match with glibc `fnmatch (pattern, value, 0)`
//!   in the C locale ([`fnmatch`]): backslash escapes (a trailing one never
//!   matches), bracket expressions (`!`, and `^` unless `POSIXLY_CORRECT`;
//!   ranges; `[:class:]`, `[=c=]`, `[.c.]`), an unterminated `[` as a
//!   plain character.
//! * The database is read as bytes, a line at a time (any byte values,
//!   CRLF tolerated). A read error stops the parse with
//!   `<file>: read error: <reason>` (a directory operand: `Is a
//!   directory`); a closed stdin also fails the close (`-: Bad file
//!   descriptor`), as `fclose (stdin)` does. Both are rc 1. File names in
//!   diagnostics are `quotef`-quoted.

use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};

use winux_core::{tr, try_help, usage_error, CmdResult, Ctx, Io};

use crate::argopt::{self, OptSpec};
use crate::{fs_win, fsutil, gnuhelp};

/// GNU `long_options` order: `bourne-shell`/`sh` both yield 'b',
/// `csh`/`c-shell` both 'c'.
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "bourne-shell",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "sh",
        takes_value: false,
    },
    OptSpec {
        short: Some('c'),
        long: "csh",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "c-shell",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "print-database",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "print-ls-colors",
        takes_value: false,
    },
];

/// `usage (EXIT_SUCCESS)` up to `emit_ancillary_info`, whose leading
/// newline is the final empty line here.
const HELP_BODY: &str = "\
Usage: dircolors [OPTION]... [FILE]
Output commands to set the LS_COLORS environment variable.

Determine format of output:
  -b, --sh, --bourne-shell    output Bourne shell code to set LS_COLORS
  -c, --csh, --c-shell        output C shell code to set LS_COLORS
  -p, --print-database        output defaults
      --print-ls-colors       output fully escaped colors for display
      --help        display this help and exit
      --version     output version information and exit

If FILE is specified, read it to determine which colors to use for which
file types and extensions.  Otherwise, a precompiled database is used.
For details on the format of these files, run 'dircolors --print-database'.

";

/// coreutils 9.4 `dircolors.hin` as `dircolors -p` prints it (the build's
/// dcgen pass drops blank lines and squeezes blanks).
const DEFAULT_DATABASE: &str = include_str!("dircolors/dircolors.hin");

/// `slack_codes[]` -> `ls_codes[]`.
const SLACK_CODES: &[(&str, &str)] = &[
    ("NORMAL", "no"),
    ("NORM", "no"),
    ("FILE", "fi"),
    ("RESET", "rs"),
    ("DIR", "di"),
    ("LNK", "ln"),
    ("LINK", "ln"),
    ("SYMLINK", "ln"),
    ("ORPHAN", "or"),
    ("MISSING", "mi"),
    ("FIFO", "pi"),
    ("PIPE", "pi"),
    ("SOCK", "so"),
    ("BLK", "bd"),
    ("BLOCK", "bd"),
    ("CHR", "cd"),
    ("CHAR", "cd"),
    ("DOOR", "do"),
    ("EXEC", "ex"),
    ("LEFT", "lc"),
    ("LEFTCODE", "lc"),
    ("RIGHT", "rc"),
    ("RIGHTCODE", "rc"),
    ("END", "ec"),
    ("ENDCODE", "ec"),
    ("SUID", "su"),
    ("SETUID", "su"),
    ("SGID", "sg"),
    ("SETGID", "sg"),
    ("STICKY", "st"),
    ("OTHER_WRITABLE", "ow"),
    ("OWR", "ow"),
    ("STICKY_OTHER_WRITABLE", "tw"),
    ("OWT", "tw"),
    ("CAPABILITY", "ca"),
    ("MULTIHARDLINK", "mh"),
    ("CLRTOEOL", "cl"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Syntax {
    Bourne,
    C,
}

/// `guess_shell_syntax`: `None` for an unset or empty `SHELL`.
fn guess_shell_syntax(ctx: &Ctx) -> Option<Syntax> {
    let shell = ctx.env.get("SHELL")?;
    let shell = shell.to_string_lossy();
    if shell.is_empty() {
        return None;
    }
    let base = match shell.rfind(['/', '\\']) {
        Some(pos) => &shell[pos + 1..],
        None => &shell,
    };
    Some(if matches!(base, "csh" | "tcsh") {
        Syntax::C
    } else {
        Syntax::Bourne
    })
}

/// GNU getopt_long resolves `--c` to `--csh`: its two prefix matches (csh
/// and c-shell) return the same value, which is no ambiguity. The shared
/// parser compares names, so that one abbreviation is spelled out before
/// parsing (option tokens only: `--` ends the rewrite).
fn spell_out_c_shell_abbreviation(args: &[OsString]) -> Vec<OsString> {
    let mut out = Vec::with_capacity(args.len());
    let mut options = true;
    for arg in args {
        if options {
            if arg == "--" {
                options = false;
            } else if arg == "--c" {
                out.push(OsString::from("--csh"));
                continue;
            } else if let Some(value) = arg.to_str().and_then(|s| s.strip_prefix("--c=")) {
                out.push(OsString::from(format!("--csh={value}")));
                continue;
            }
        }
        out.push(arg.clone());
    }
    out
}

/// `c_isspace`.
fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `parse_line`: the keyword and its argument, `None` when absent. The
/// line is a C string (it ends at the first NUL); the keyword may contain
/// `#` (`*#`), the argument runs up to a `#` with trailing blanks trimmed.
fn parse_line(line: &[u8]) -> (Option<&[u8]>, Option<&[u8]>) {
    let line = &line[..line.iter().position(|&b| b == 0).unwrap_or(line.len())];
    let mut p = 0;
    while p < line.len() && is_c_space(line[p]) {
        p += 1;
    }
    if p == line.len() || line[p] == b'#' {
        return (None, None);
    }
    let keyword_start = p;
    while p < line.len() && !is_c_space(line[p]) {
        p += 1;
    }
    let keyword = &line[keyword_start..p];
    while p < line.len() && is_c_space(line[p]) {
        p += 1;
    }
    if p == line.len() || line[p] == b'#' {
        return (Some(keyword), None);
    }
    let arg_start = p;
    while p < line.len() && line[p] != b'#' {
        p += 1;
    }
    while p > arg_start && is_c_space(line[p - 1]) {
        p -= 1;
    }
    (Some(keyword), Some(&line[arg_start..p]))
}

// ---------------------------------------------------------------------------
// glibc fnmatch (pattern, string, 0), C locale, bytes
// ---------------------------------------------------------------------------

/// glibc `CHAR_CLASS_MAX_LENGTH`: a longer `[:name:]` is malformed.
const CHAR_CLASS_MAX_LENGTH: usize = 256;

/// The pattern byte at `i`, with the C string terminator past the end
/// (database arguments never contain NUL: lines end at the first one).
fn pat_at(pat: &[u8], i: usize) -> u8 {
    pat.get(i).copied().unwrap_or(0)
}

/// glibc `fnmatch (pattern, string, 0)` in the C locale: `*`, `?`, bracket
/// expressions and backslash escapes; no `FNM_PATHNAME`/`FNM_PERIOD`
/// special cases. `posixly_correct` is `getenv ("POSIXLY_CORRECT")`,
/// which turns `[^...]` from a negation into a literal `^` member.
fn fnmatch(pattern: &[u8], string: &[u8], posixly_correct: bool) -> bool {
    fnmatch_from(pattern, 0, string, 0, posixly_correct)
}

fn fnmatch_from(pat: &[u8], mut p: usize, s: &[u8], mut n: usize, pc: bool) -> bool {
    loop {
        let c = pat_at(pat, p);
        p += 1;
        match c {
            0 => return n == s.len(),
            b'?' => {
                if n == s.len() {
                    return false;
                }
            }
            b'\\' => {
                // FNM_NOESCAPE is off: the next byte is literal, and a
                // trailing backslash never matches.
                let lit = pat_at(pat, p);
                p += 1;
                if lit == 0 || n == s.len() || s[n] != lit {
                    return false;
                }
            }
            b'*' => {
                // A run of `*` and `?` collapses; every `?` still needs a byte.
                let mut c = pat_at(pat, p);
                p += 1;
                while c == b'?' || c == b'*' {
                    if c == b'?' {
                        if n == s.len() {
                            return false;
                        }
                        n += 1;
                    }
                    c = pat_at(pat, p);
                    p += 1;
                }
                if c == 0 {
                    return true;
                }
                // Every remaining pattern element consumes a byte, so the
                // empty tail can never match.
                return (n..s.len()).any(|i| fnmatch_from(pat, p - 1, s, i, pc));
            }
            b'[' => {
                if n == s.len() {
                    return false;
                }
                match bracket(pat, p, s[n], pc) {
                    Bracket::Match(after) => p = after,
                    Bracket::NoMatch => return false,
                    // `[` without its `]` is an ordinary character.
                    Bracket::Unterminated => {
                        if s[n] != b'[' {
                            return false;
                        }
                    }
                }
            }
            _ => {
                if n == s.len() || s[n] != c {
                    return false;
                }
            }
        }
        n += 1;
    }
}

enum Bracket {
    /// The byte matched; the pattern resumes at this index (after `]`).
    Match(usize),
    NoMatch,
    /// No member matched before the pattern ended: the `[` is literal.
    Unterminated,
}

/// The `[:name:]` classes of the C locale.
fn class_matches(name: &[u8], ch: u8) -> Option<bool> {
    Some(match name {
        b"alnum" => ch.is_ascii_alphanumeric(),
        b"alpha" => ch.is_ascii_alphabetic(),
        b"blank" => ch == b' ' || ch == b'\t',
        b"cntrl" => ch.is_ascii_control(),
        b"digit" => ch.is_ascii_digit(),
        b"graph" => ch.is_ascii_graphic(),
        b"lower" => ch.is_ascii_lowercase(),
        b"print" => ch.is_ascii_graphic() || ch == b' ',
        b"punct" => ch.is_ascii_punctuation(),
        b"space" => is_c_space(ch),
        b"upper" => ch.is_ascii_uppercase(),
        b"xdigit" => ch.is_ascii_hexdigit(),
        _ => return None,
    })
}

/// glibc's bracket loop (fnmatch_loop.c): `p` is the index after `[`.
fn bracket(pat: &[u8], mut p: usize, ch: u8, pc: bool) -> Bracket {
    let at = |i: usize| pat_at(pat, i);
    let negate = at(p) == b'!' || (!pc && at(p) == b'^');
    if negate {
        p += 1;
    }
    let mut c = at(p);
    p += 1;
    loop {
        // The member that may start a range, and whether a range follows.
        let (lo, is_range) = if c == b'\\' {
            if at(p) == 0 {
                return Bracket::NoMatch;
            }
            let lo = at(p);
            p += 1;
            (lo, at(p) == b'-' && at(p + 1) != 0 && at(p + 1) != b']')
        } else if c == b'[' && at(p) == b':' {
            let start = p;
            let mut name = Vec::new();
            let closed = loop {
                if name.len() == CHAR_CLASS_MAX_LENGTH {
                    return Bracket::NoMatch;
                }
                p += 1;
                let cc = at(p);
                if cc == b':' && at(p + 1) == b']' {
                    p += 2;
                    break true;
                }
                // glibc tests `c < 'a' || c >= 'z'`: `z` never belongs.
                if !(b'a'..=b'y').contains(&cc) {
                    break false;
                }
                name.push(cc);
            };
            if closed {
                match class_matches(&name, ch) {
                    None => return Bracket::NoMatch,
                    Some(true) => return skip_matched(pat, p, negate),
                    Some(false) => {}
                }
                c = at(p);
                p += 1;
                if c == b']' {
                    break;
                }
                continue;
            }
            // Not a class name: the `[` is an ordinary member.
            p = start;
            (b'[', false)
        } else if c == b'[' && at(p) == b'=' {
            let e = at(p + 1);
            if e != 0 && at(p + 2) == b'=' && at(p + 3) == b']' {
                p += 4;
                if ch == e {
                    return skip_matched(pat, p, negate);
                }
                c = at(p);
                p += 1;
                if c == b']' {
                    break;
                }
                continue;
            }
            (b'[', false)
        } else if c == 0 {
            return Bracket::Unterminated;
        } else if c == b'[' && at(p) == b'.' {
            match collating_symbol(pat, p) {
                Some((sym, after)) => {
                    p = after;
                    (sym, at(p) == b'-' && at(p + 1) != 0)
                }
                None => return Bracket::NoMatch,
            }
        } else {
            (c, at(p) == b'-' && at(p + 1) != 0 && at(p + 1) != b']')
        };

        if !is_range && lo == ch {
            return skip_matched(pat, p, negate);
        }
        c = at(p);
        p += 1;
        if c == b'-' && at(p) != b']' {
            let mut hi = at(p);
            p += 1;
            if hi == b'[' && at(p) == b'.' {
                match collating_symbol(pat, p) {
                    Some((sym, after)) => {
                        hi = sym;
                        p = after;
                    }
                    None => return Bracket::NoMatch,
                }
            } else {
                if hi == b'\\' {
                    hi = at(p);
                    p += 1;
                }
                if hi == 0 {
                    return Bracket::NoMatch;
                }
            }
            if lo <= ch && ch <= hi {
                return skip_matched(pat, p, negate);
            }
            c = at(p);
            p += 1;
        }
        if c == b']' {
            break;
        }
    }
    if negate {
        Bracket::Match(p)
    } else {
        Bracket::NoMatch
    }
}

/// `[.c.]` with `p` at the `.`: the C locale has only one-byte names.
/// `None` is FNM_NOMATCH (unterminated, or a longer name).
fn collating_symbol(pat: &[u8], p: usize) -> Option<(u8, usize)> {
    let mut q = p;
    let mut len = 0;
    loop {
        q += 1;
        let c = pat_at(pat, q);
        if c == b'.' && pat_at(pat, q + 1) == b']' {
            break;
        }
        if c == 0 {
            return None;
        }
        len += 1;
    }
    (len == 1).then_some((pat_at(pat, p + 1), q + 2))
}

/// glibc's `matched:` loop: skip the rest of a bracket that matched. An
/// unterminated bracket loses.
fn skip_matched(pat: &[u8], mut p: usize, negate: bool) -> Bracket {
    let at = |i: usize| pat_at(pat, i);
    loop {
        let c = at(p);
        p += 1;
        match c {
            0 => return Bracket::NoMatch,
            b'\\' => {
                if at(p) == 0 {
                    return Bracket::NoMatch;
                }
                p += 1;
            }
            b'[' if at(p) == b':' => {
                let start = p;
                let mut len = 0;
                loop {
                    p += 1;
                    let cc = at(p);
                    len += 1;
                    if len == CHAR_CLASS_MAX_LENGTH {
                        return Bracket::NoMatch;
                    }
                    if cc == b':' && at(p + 1) == b']' {
                        p += 2;
                        break;
                    }
                    // The same `c >= 'z'` bound as the class-name scan.
                    if !(b'a'..=b'y').contains(&cc) {
                        p = start;
                        break;
                    }
                }
            }
            b'[' if at(p) == b'=' => {
                if at(p + 1) == 0 || at(p + 2) != b'=' || at(p + 3) != b']' {
                    return Bracket::NoMatch;
                }
                p += 4;
            }
            b'[' if at(p) == b'.' => loop {
                p += 1;
                let cc = at(p);
                if cc == 0 {
                    return Bracket::NoMatch;
                }
                if cc == b'.' && at(p + 1) == b']' {
                    p += 2;
                    break;
                }
            },
            b']' => break,
            _ => {}
        }
    }
    if negate {
        Bracket::NoMatch
    } else {
        Bracket::Match(p)
    }
}

// ---------------------------------------------------------------------------
// Database parsing (dc_parse_stream)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum TermState {
    Global,
    TermNo,
    TermYes,
    TermSure,
}

/// How a database stream ended.
enum StreamEnd {
    /// Read to EOF; `false` when a line was diagnosed.
    Eof(bool),
    /// The read failed (`getline` <= 0 with `ferror`).
    ReadError(io::Error),
}

/// The accumulating `LS_COLORS` value (GNU's `lsc_obstack`).
struct Parser {
    term: Vec<u8>,
    colorterm: Vec<u8>,
    posixly_correct: bool,
    print_ls_colors: bool,
    out: Vec<u8>,
}

impl Parser {
    fn new(ctx: &Ctx, print_ls_colors: bool) -> Self {
        let var = |name: &str| {
            ctx.env
                .get(name)
                .map(|v| v.to_string_lossy().into_owned().into_bytes())
        };
        let term = var("TERM")
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| b"none".to_vec());
        // An unset COLORTERM must not match the database's "?*".
        let colorterm = var("COLORTERM").unwrap_or_default();
        Parser {
            term,
            colorterm,
            posixly_correct: ctx.env.get("POSIXLY_CORRECT").is_some(),
            print_ls_colors,
            out: Vec::new(),
        }
    }

    /// `append_quoted`: shell-escape `'`, and `:`/`=` unless the preceding
    /// `\`/`^` run already escapes them.
    fn append_quoted(&mut self, s: &[u8]) {
        let mut need_backslash = true;
        for &c in s {
            if !self.print_ls_colors {
                match c {
                    b'\'' => {
                        self.out.extend_from_slice(b"'\\'");
                        need_backslash = true;
                    }
                    b'\\' | b'^' => need_backslash = !need_backslash,
                    b':' | b'=' => {
                        if need_backslash {
                            self.out.push(b'\\');
                        }
                        need_backslash = true;
                    }
                    _ => need_backslash = true,
                }
            }
            self.out.push(c);
        }
    }

    fn append_entry(&mut self, prefix: Option<u8>, item: &[u8], arg: &[u8]) {
        if self.print_ls_colors {
            self.append_quoted(b"\x1B[");
            self.append_quoted(arg);
            self.out.push(b'm');
        }
        if let Some(prefix) = prefix {
            self.out.push(prefix);
        }
        self.append_quoted(item);
        self.out
            .push(if self.print_ls_colors { b'\t' } else { b'=' });
        self.append_quoted(arg);
        if self.print_ls_colors {
            self.append_quoted(b"\x1B[0m");
        }
        self.out
            .push(if self.print_ls_colors { b'\n' } else { b':' });
    }

    /// `dc_parse_stream`. `name` is the operand (`None` for the built-in
    /// database, which diagnoses as `<internal>`).
    fn parse_stream(
        &mut self,
        reader: &mut dyn BufRead,
        name: Option<&str>,
        ctx: &Ctx,
        stderr: &mut dyn Write,
    ) -> io::Result<StreamEnd> {
        let shown = match name {
            Some(name) => fsutil::quotef(name),
            None => "<internal>".to_string(),
        };
        let mut state = TermState::Global;
        let mut ok = true;
        let mut line = Vec::new();
        let mut line_number = 0usize;
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line) {
                Ok(0) => break,
                Ok(_) => {}
                Err(e) => return Ok(StreamEnd::ReadError(e)),
            }
            line_number += 1;
            let (Some(keyword), arg) = parse_line(&line) else {
                continue;
            };
            let Some(arg) = arg else {
                let msg = tr!(
                    ctx,
                    "command.dircolors.error.missing_second_token",
                    "{file}:{line}: invalid line;  missing second token",
                    file = shown,
                    line = line_number
                );
                writeln!(stderr, "dircolors: {msg}")?;
                ok = false;
                continue;
            };

            let mut unrecognized = false;
            if keyword.eq_ignore_ascii_case(b"TERM") {
                if state != TermState::TermSure {
                    state = if fnmatch(arg, &self.term, self.posixly_correct) {
                        TermState::TermSure
                    } else {
                        TermState::TermNo
                    };
                }
            } else if keyword.eq_ignore_ascii_case(b"COLORTERM") {
                if state != TermState::TermSure {
                    state = if fnmatch(arg, &self.colorterm, self.posixly_correct) {
                        TermState::TermSure
                    } else {
                        TermState::TermNo
                    };
                }
            } else {
                if state == TermState::TermSure {
                    // Another {COLOR,}TERM line can cancel.
                    state = TermState::TermYes;
                }
                if state != TermState::TermNo {
                    if keyword[0] == b'.' {
                        self.append_entry(Some(b'*'), keyword, arg);
                    } else if keyword[0] == b'*' {
                        self.append_entry(None, keyword, arg);
                    } else if keyword.eq_ignore_ascii_case(b"OPTIONS")
                        || keyword.eq_ignore_ascii_case(b"COLOR")
                        || keyword.eq_ignore_ascii_case(b"EIGHTBIT")
                    {
                        // Recognized but ignored (slackware keywords).
                    } else if let Some((_, code)) = SLACK_CODES
                        .iter()
                        .find(|(slack, _)| keyword.eq_ignore_ascii_case(slack.as_bytes()))
                    {
                        self.append_entry(None, code.as_bytes(), arg);
                    } else {
                        unrecognized = true;
                    }
                } else {
                    unrecognized = true;
                }
            }

            if unrecognized && matches!(state, TermState::TermSure | TermState::TermYes) {
                let msg = tr!(
                    ctx,
                    "command.dircolors.error.unrecognized_keyword",
                    "{file}:{line}: unrecognized keyword {keyword}",
                    file = shown,
                    line = line_number,
                    keyword = String::from_utf8_lossy(keyword)
                );
                writeln!(stderr, "dircolors: {msg}")?;
                ok = false;
            }
        }
        Ok(StreamEnd::Eof(ok))
    }
}

/// strerror text for a failed read of the database stream.
fn read_reason(e: &io::Error) -> &'static str {
    // A directory can open successfully on Unix and fail on the first read.
    if e.kind() == io::ErrorKind::IsADirectory {
        return fsutil::reason(e);
    }
    match e.raw_os_error() {
        Some(code) => fs_win::win32_reason(code as u32),
        None => fsutil::reason(e),
    }
}

/// `error (0, errno, _("%s: read error"), quotef (filename))`.
fn report_read_error(
    ctx: &Ctx,
    stderr: &mut dyn Write,
    name: &str,
    reason: &str,
) -> io::Result<()> {
    let msg = tr!(
        ctx,
        "command.dircolors.error.read_error",
        "{file}: read error",
        file = fsutil::quotef(name)
    );
    writeln!(stderr, "dircolors: {msg}: {reason}")
}

/// `dc_parse_file`: open the operand (`-` is stdin), parse it, close it.
fn parse_file(parser: &mut Parser, name: &str, io: &mut Io, ctx: &Ctx) -> io::Result<bool> {
    if name == "-" {
        let mut reader = BufReader::new(&mut *io.stdin);
        return match parser.parse_stream(&mut reader, Some(name), ctx, &mut *io.stderr)? {
            StreamEnd::Eof(ok) => Ok(ok),
            StreamEnd::ReadError(e) => {
                report_read_error(ctx, &mut *io.stderr, name, read_reason(&e))?;
                // `fclose (stdin)` fails again on a closed descriptor
                // (ERROR_INVALID_HANDLE is EBADF).
                if e.raw_os_error() == Some(fs_win::ERROR_INVALID_HANDLE as i32) {
                    writeln!(
                        io.stderr,
                        "dircolors: {}: {}",
                        fsutil::quotef(name),
                        read_reason(&e)
                    )?;
                }
                Ok(false)
            }
        };
    }
    match fsutil::open_read_operand(ctx, name) {
        Ok(file) => {
            let mut reader = BufReader::new(file);
            match parser.parse_stream(&mut reader, Some(name), ctx, &mut *io.stderr)? {
                StreamEnd::Eof(ok) => Ok(ok),
                StreamEnd::ReadError(e) => {
                    report_read_error(ctx, &mut *io.stderr, name, read_reason(&e))?;
                    Ok(false)
                }
            }
        }
        // A directory opens on Linux and fails at the first read (EISDIR);
        // Windows refuses the open itself.
        Err(_) if fsutil::failed_open_is_directory(ctx, name) => {
            report_read_error(ctx, &mut *io.stderr, name, "Is a directory")?;
            Ok(false)
        }
        Err(e) => {
            writeln!(
                io.stderr,
                "dircolors: {}: {}",
                fsutil::quotef(name),
                fsutil::gnu_open_reason(ctx, name, &e, false)
            )?;
            Ok(false)
        }
    }
}

pub fn dircolors_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let args = spell_out_c_shell_abbreviation(args);
    let parsed = match argopt::parse("dircolors", &args, OPTS, io, ctx, 1) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has(argopt::HELP) {
        write!(
            io.stdout,
            "{HELP_BODY}{}",
            gnuhelp::footer("dircolors", "dircolors invocation")
        )?;
        return Ok(0);
    }
    if parsed.has(argopt::VERSION) {
        write!(
            io.stdout,
            "{}",
            gnuhelp::coreutils_version("dircolors", "H. Peter Anvin")
        )?;
        return Ok(0);
    }

    // Each -b/-c assigns the syntax, so the last one wins.
    let mut syntax = None;
    for ev in &parsed.events {
        match ev.key.as_str() {
            "bourne-shell" | "sh" => syntax = Some(Syntax::Bourne),
            "csh" | "c-shell" => syntax = Some(Syntax::C),
            _ => {}
        }
    }
    let print_database = parsed.has("print-database");
    let print_ls_colors = parsed.has("print-ls-colors");

    if (print_database || print_ls_colors) && syntax.is_some() {
        usage_error(
            ctx,
            io,
            "dircolors",
            "the options to output non shell syntax,\n\
             and to select a shell syntax are mutually exclusive",
        )?;
        return Ok(1);
    }
    if print_database && print_ls_colors {
        usage_error(
            ctx,
            io,
            "dircolors",
            "options --print-database and --print-ls-colors are mutually exclusive",
        )?;
        return Ok(1);
    }

    let operand_limit = usize::from(!print_database);
    if parsed.positionals.len() > operand_limit {
        let extra = parsed.positionals[operand_limit].to_string_lossy();
        writeln!(io.stderr, "dircolors: extra operand '{extra}'")?;
        if print_database {
            writeln!(
                io.stderr,
                "file operands cannot be combined with --print-database (-p)"
            )?;
        }
        writeln!(io.stderr, "{}", try_help(ctx, "dircolors"))?;
        return Ok(1);
    }

    if print_database {
        io.stdout.write_all(DEFAULT_DATABASE.as_bytes())?;
        return Ok(0);
    }

    let syntax = match syntax {
        Some(syntax) => syntax,
        // --print-ls-colors never prints shell syntax.
        None if print_ls_colors => Syntax::Bourne,
        None => match guess_shell_syntax(ctx) {
            Some(syntax) => syntax,
            None => {
                let msg = tr!(
                    ctx,
                    "command.dircolors.error.no_shell",
                    "no SHELL environment variable, and no shell type option given"
                );
                writeln!(io.stderr, "dircolors: {msg}")?;
                return Ok(1);
            }
        },
    };

    let mut parser = Parser::new(ctx, print_ls_colors);
    let ok = match parsed.positionals.first() {
        None => {
            let mut db = DEFAULT_DATABASE.as_bytes();
            match parser.parse_stream(&mut db, None, ctx, &mut *io.stderr)? {
                StreamEnd::Eof(ok) => ok,
                StreamEnd::ReadError(_) => false,
            }
        }
        Some(operand) => {
            let name = operand.to_string_lossy().into_owned();
            parse_file(&mut parser, &name, io, ctx)?
        }
    };
    if !ok {
        return Ok(1);
    }

    if !print_ls_colors {
        io.stdout.write_all(match syntax {
            Syntax::Bourne => b"LS_COLORS='",
            Syntax::C => b"setenv LS_COLORS '",
        })?;
    }
    io.stdout.write_all(&parser.out)?;
    if !print_ls_colors {
        io.stdout.write_all(match syntax {
            Syntax::Bourne => b"';\nexport LS_COLORS\n",
            Syntax::C => b"'\n",
        })?;
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_env(env: &[(&str, &str)], args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut sc = ScratchCtx::new("dircolors-test");
        for (k, v) in env {
            sc.env.set(k, v);
        }
        run_in(&sc, args, stdin)
    }

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let ctx = sc.ctx();
        let mut io = MemIo::new(stdin);
        let os: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = dircolors_cmd(&os, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    const SH_XTERM: &[(&str, &str)] = &[("SHELL", "/bin/sh"), ("TERM", "xterm")];

    #[test]
    fn default_bourne_and_last_syntax_wins() {
        let (rc, out, _) = run_env(SH_XTERM, &[], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("LS_COLORS='rs=0:di=01;34:ln=01;36:mh=00:"));
        assert!(out.ends_with(":*.ucf-old=00;90:';\nexport LS_COLORS\n"));

        let (rc, out, _) = run_env(SH_XTERM, &["-b", "-c"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("setenv LS_COLORS 'rs=0:"));
        assert!(out.ends_with(":'\n"));

        let (rc, out, _) = run_env(&[("SHELL", "/usr/bin/tcsh"), ("TERM", "xterm")], &[], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("setenv LS_COLORS '"));
        // A Windows path ends its last component at `\` too.
        let (rc, out, _) = run_env(
            &[("SHELL", r"C:\cygwin\bin\csh"), ("TERM", "xterm")],
            &[],
            "",
        );
        assert_eq!(rc, 0);
        assert!(out.starts_with("setenv LS_COLORS '"));
    }

    #[test]
    fn unset_or_empty_shell_without_a_syntax_option_fails() {
        // #1971: GNU guesses only from $SHELL and never falls back.
        for env in [
            &[("TERM", "xterm")][..],
            &[("SHELL", ""), ("TERM", "xterm")],
        ] {
            let (rc, out, err) = run_env(env, &[], "");
            assert_eq!((rc, out.as_str()), (1, ""));
            assert_eq!(
                err,
                "dircolors: no SHELL environment variable, and no shell type option given\n"
            );
        }
        // An explicit syntax, --print-ls-colors and -p need no SHELL.
        for args in [&["-b"][..], &["--print-ls-colors"], &["-p"], &["--c"]] {
            let (rc, _, err) = run_env(&[("TERM", "xterm")], args, "");
            assert_eq!((rc, err.as_str()), (0, ""), "{args:?}");
        }
    }

    #[test]
    fn c_abbreviation_is_the_c_shell() {
        let (rc, out, _) = run_env(SH_XTERM, &["--c"], "DIR 01;33\n");
        assert_eq!(rc, 0);
        assert!(out.starts_with("setenv LS_COLORS '"));
        let (rc, _, err) = run_env(SH_XTERM, &["--p"], "");
        assert_eq!(rc, 1);
        assert!(
            err.contains("'--print-database' '--print-ls-colors'"),
            "{err}"
        );
    }

    #[test]
    fn help_and_version_are_the_coreutils_9_4_texts() {
        let (rc, out, _) = run_env(&[], &["--help"], "");
        assert_eq!(rc, 0);
        assert!(out
            .contains("  -b, --sh, --bourne-shell    output Bourne shell code to set LS_COLORS\n"));
        assert!(
            out.contains("  -c, --csh, --c-shell        output C shell code to set LS_COLORS\n")
        );
        assert!(out.contains(
            "For details on the format of these files, run 'dircolors --print-database'.\n\n\
             GNU coreutils online help: <https://www.gnu.org/software/coreutils/>\n"
        ));
        assert!(
            out.ends_with("or available locally via: info '(coreutils) dircolors invocation'\n")
        );

        let (rc, out, _) = run_env(&[], &["--version"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("dircolors (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("\nWritten by H. Peter Anvin.\n"));
    }

    #[test]
    fn print_database_is_the_9_4_hin() {
        let (rc, out, _) = run_env(&[], &["-p"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, DEFAULT_DATABASE);
        assert_eq!(out.lines().count(), 236);
        assert!(out.starts_with("# Configuration file for dircolors"));
        assert!(out.contains("# Copyright (C) 1996-2023 Free Software Foundation, Inc.\n"));
        assert!(
            out.contains("TERM vt100\nTERM xterm*\n"),
            "9.4 has no vt220 entry"
        );
        assert!(
            !out.contains(".crate ") && !out.contains(".jxl "),
            "9.11-only extensions"
        );
        assert!(out.ends_with("# config specific to those matching environment variables.\n"));
    }

    #[test]
    fn custom_database_from_stdin_and_print_ls_colors() {
        let db = "DIR 01;33\n.rs 00;32\n";
        let (rc, out, _) = run_env(SH_XTERM, &["-"], db);
        assert_eq!(rc, 0);
        assert_eq!(out, "LS_COLORS='di=01;33:*.rs=00;32:';\nexport LS_COLORS\n");

        let (rc, out, _) = run_env(&[("TERM", "xterm")], &["--print-ls-colors", "-"], db);
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "\x1b[01;33mdi\t01;33\x1b[0m\n\x1b[00;32m*.rs\t00;32\x1b[0m\n"
        );
    }

    #[test]
    fn line_diagnostics_name_the_stream() {
        let (rc, out, err) = run_env(SH_XTERM, &["-"], "DIR\n");
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(err, "dircolors: -:1: invalid line;  missing second token\n");

        let (rc, _, err) = run_env(SH_XTERM, &["-"], "TERM xterm\nBOGUS 1\n");
        assert_eq!(rc, 1);
        assert_eq!(err, "dircolors: -:2: unrecognized keyword BOGUS\n");

        // Before any TERM line an unknown keyword is silently ignored.
        let (rc, out, err) = run_env(SH_XTERM, &["-"], "BOGUS 1\nDIR 01\n");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "LS_COLORS='di=01:';\nexport LS_COLORS\n");
    }

    #[test]
    fn database_bytes_are_not_required_to_be_utf8() {
        let mut sc = ScratchCtx::new("dircolors-latin1");
        sc.env.set("SHELL", "/bin/sh");
        sc.env.set("TERM", "xterm");
        std::fs::write(sc.dir.join("latin1"), b"DIR 01;33\n# caf\xe9\n.x 01\r\n").unwrap();
        let (rc, out, err) = run_in(&sc, &["latin1"], "");
        assert_eq!((rc, err.as_str()), (0, ""));
        assert_eq!(out, "LS_COLORS='di=01;33:*.x=01:';\nexport LS_COLORS\n");
    }

    #[test]
    fn open_and_read_errors_are_reported() {
        let mut sc = ScratchCtx::new("dircolors-errors");
        sc.env.set("SHELL", "/bin/sh");
        std::fs::create_dir(sc.dir.join("adir")).unwrap();
        let (rc, out, err) = run_in(&sc, &["adir"], "");
        assert_eq!((rc, out.as_str()), (1, ""));
        assert_eq!(err, "dircolors: adir: read error: Is a directory\n");

        let (rc, _, err) = run_in(&sc, &["nosuch"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "dircolors: nosuch: No such file or directory\n");

        let (rc, _, err) = run_in(&sc, &["no such"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "dircolors: 'no such': No such file or directory\n");
    }

    /// A stdin whose descriptor is gone: the read fails, and so does GNU's
    /// `fclose (stdin)`.
    struct ClosedStdin;
    impl Read for ClosedStdin {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::Error::from_raw_os_error(
                fs_win::ERROR_INVALID_HANDLE as i32,
            ))
        }
    }

    #[test]
    fn a_closed_stdin_fails_the_read_and_the_close() {
        let mut sc = ScratchCtx::new("dircolors-closed");
        sc.env.set("SHELL", "/bin/sh");
        let ctx = sc.ctx();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut stdin = ClosedStdin;
        let mut io = Io::new(&mut stdin, &mut out, &mut err);
        let rc = dircolors_cmd(&[OsString::from("-")], &mut io, &ctx).unwrap();
        assert_eq!(rc, 1);
        assert!(out.is_empty());
        assert_eq!(
            String::from_utf8(err).unwrap(),
            "dircolors: -: read error: Bad file descriptor\ndircolors: -: Bad file descriptor\n"
        );
    }

    #[test]
    fn term_and_colorterm_select_sections() {
        let db = "TERM xterm*\nDIR 01;33\nTERM vt*\nDIR 01;35\n";
        let (_, out, _) = run_env(
            &[("SHELL", "/bin/sh"), ("TERM", "xterm-256color")],
            &["-"],
            db,
        );
        assert_eq!(out, "LS_COLORS='di=01;33:';\nexport LS_COLORS\n");
        // Unset TERM is "none"; an unset COLORTERM never matches "?*".
        let db = "COLORTERM ?*\nDIR 01;33\n";
        let (_, out, _) = run_env(&[("SHELL", "/bin/sh")], &["-"], db);
        assert_eq!(out, "LS_COLORS='';\nexport LS_COLORS\n");
        let (_, out, _) = run_env(
            &[("SHELL", "/bin/sh"), ("COLORTERM", "truecolor")],
            &["-"],
            db,
        );
        assert_eq!(out, "LS_COLORS='di=01;33:';\nexport LS_COLORS\n");
        let (_, out, _) = run_env(&[("SHELL", "/bin/sh")], &["-"], "TERM none\nDIR 1\n");
        assert_eq!(out, "LS_COLORS='di=1:';\nexport LS_COLORS\n");
    }

    #[test]
    fn term_patterns_use_fnmatch_escapes() {
        // #1971: `\*` is a literal star, so only TERM=xterm* matches.
        let db = "TERM xterm\\*\nDIR 01;33\n";
        for (term, expected) in [("xterm*", "di=01;33:"), ("xterm-256color", "")] {
            let (_, out, _) = run_env(&[("SHELL", "/bin/sh"), ("TERM", term)], &["-"], db);
            assert_eq!(
                out,
                format!("LS_COLORS='{expected}';\nexport LS_COLORS\n"),
                "{term}"
            );
        }
    }

    #[test]
    fn fnmatch_follows_glibc() {
        let m = |p: &str, s: &str| fnmatch(p.as_bytes(), s.as_bytes(), false);
        assert!(m("xterm*", "xterm-256color"));
        assert!(m("con[0-9]*x[0-9]*", "con132x43"));
        assert!(!m("con[0-9]*x[0-9]*", "conx43"));
        assert!(m("?*", "x") && !m("?*", ""));
        assert!(m("*", "") && m("", "") && !m("", "x"));
        assert!(m("a*b*c", "aXbYbc") && !m("a*b*c", "aXbY"));
        // Backslash escapes; a trailing backslash never matches.
        assert!(m("xterm\\*", "xterm*") && !m("xterm\\*", "xterms"));
        assert!(!m("abc\\", "abc\\") && !m("abc\\", "abc"));
        assert!(m("a\\[b", "a[b"));
        // Brackets: negation, a leading `]`, `-` at the edges, escapes.
        assert!(m("[!a]b", "cb") && !m("[!a]b", "ab"));
        assert!(m("[^a]b", "cb") && !m("[^a]b", "ab"));
        assert!(m("[]a]", "]") && m("[]a]", "a"));
        assert!(m("[a-]", "-") && m("[-a]", "-"));
        assert!(m("[\\]]", "]") && m("[a\\-z]", "-") && !m("[a\\-z]", "m"));
        assert!(m("[a-c]x", "bx") && !m("[c-a]x", "bx"));
        // Classes, equivalence classes and collating symbols (C locale).
        assert!(m("xterm[[:digit:]]", "xterm1") && !m("xterm[[:digit:]]", "xtermx"));
        assert!(m("[[:alpha:][:digit:]]", "7"));
        assert!(!m("[[:nosuch:]]", "a"));
        assert!(m("[[=a=]]", "a") && m("[[.-.]]", "-") && m("[[.a.]-c]", "b"));
        // An unterminated bracket is a literal `[`; one that matched loses.
        assert!(m("xterm[", "xterm[") && m("[ab", "[ab") && !m("[ab", "a"));
        assert!(!m("[", ""));
        // POSIXLY_CORRECT: `^` is an ordinary member.
        let pc = |p: &str, s: &str| fnmatch(p.as_bytes(), s.as_bytes(), true);
        assert!(pc("[^a]b", "^b") && !pc("[^a]b", "cb") && pc("[!a]b", "cb"));
    }

    #[test]
    fn quoting_escapes_colons_equals_and_quotes() {
        let (rc, out, _) = run_env(SH_XTERM, &["-"], "*a:b=c 01\n*x'y 02\n*p\\:q 03\n");
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "LS_COLORS='*a\\:b\\=c=01:*x'\\''y=02:*p\\:q=03:';\nexport LS_COLORS\n"
        );
    }

    #[test]
    fn operand_and_option_conflicts() {
        let (rc, _, err) = run_env(SH_XTERM, &["-p", "x"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "dircolors: extra operand 'x'\n\
             file operands cannot be combined with --print-database (-p)\n\
             Try 'dircolors --help' for more information.\n"
        );
        let (rc, _, err) = run_env(SH_XTERM, &["-b", "x", "y"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "dircolors: extra operand 'y'\nTry 'dircolors --help' for more information.\n"
        );
        let (rc, _, err) = run_env(SH_XTERM, &["-p", "-b"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "dircolors: the options to output non shell syntax,\n\
             and to select a shell syntax are mutually exclusive\n\
             Try 'dircolors --help' for more information.\n"
        );
    }
}
