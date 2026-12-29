//! `pr` — GNU coreutils pr.c (9.4) semantics, ported function-by-function
//! from the C source and probed byte-for-byte against WSL coreutils 9.4.
//!
//! Owning GNU functions (coreutils 9.4 pr.c):
//! * `main` — the getopt_long run with the leading-'-' optstring (so
//!   non-options come back as `case 1` and `pr f -2` still sees `-2`), the
//!   digit-accumulated `-COLUMN` grammar (`-3 -2`, `-a3`, `-30`), the
//!   old-option translation of `-w`/`-s` into `-W`/`-J`/`-S`, and the
//!   `-m`-vs-`-COLUMN`/`-a` conflicts                  (pr.c:1004-1148)
//! * `first_last_page` — `+FIRST[:LAST]` / `--pages=` with the xstrtoumax
//!   error classes; an operand that starts with '+' but does not parse
//!   falls through to a FILE name                  (pr.c:804-833)
//! * `getoptnum`/`getoptarg` — the xdectoimax bounds diagnostics
//!   ("invalid number of lines", "Value too large for defined data type"
//!   vs "Numerical result out of range") and the `-e`/`-i`/`-n`
//!   `[CHAR[WIDTH]]` optional arguments               (pr.c:1155-1205)
//! * `init_parameters`/`init_fps`/`init_funcs` — page geometry: 5 header and
//!   5 footer lines, `lines_per_body = -l - 10` (implicit `-t` when that is
//!   not positive), the per-column `start_position` chain, and the
//!   parallel-number first-column widening            (pr.c:1477-1740)
//! * `print_page`/`init_page`/`store_columns`/`balance` — one page of rows,
//!   including the down-column buffering with `line_vector`/`end_vector`
//!   and the last-page balance                        (pr.c:1944-2132)
//! * `read_line`/`print_stored`/`read_rest_of_line` — the line state machine
//!   (EOF, `\n`, an input `\f` page break, the FF-coincidence elimination,
//!   truncation)                                     (pr.c:2425-2622)
//! * `char_to_clump` — tab expansion to the input tab width, `-c` hat
//!   notation / `-v` octal escapes, and the `\b` negative width
//!   (pr.c:2636-2729)
//! * `print_char`/`print_white_space`/`print_sep_string`/`pad_across_to` —
//!   the lazy-whitespace output model that tabifies padding instead of
//!   emitting runs of spaces                          (pr.c:2074-2320)
//! * `print_header`/`pad_down` — the centred
//!   `date <lhs> file <rhs> Page N` line and the form-feed page break
//!   (pr.c:2094-2102, 2371-2402)
//! * `skip_to_page`/`skip_read` — `+FIRST` skipping, including the
//!   "starting page number N exceeds page count M" warning that leaves the
//!   exit status alone                                (pr.c:2144-2364)
//! * `open_file`/`close_file`/`hold_file`/`reset_status` — the per-column
//!   OPEN/FF_FOUND/ON_HOLD/CLOSED status machine      (pr.c:1470-1603)
//!
//! Windows value model:
//! * A FILE operand opens through `std::fs::File::open` after
//!   `fsutil::resolve`, so the operand boundary (drive dialect, carrier
//!   colons, the shell tree) is the shared one. A failed open is mapped to
//!   GNU's fopen/read split: GNU's fopen on a directory SUCCEEDS and the
//!   READ fails with EISDIR, which is why `pr dir` prints "Is a directory"
//!   and no output.
//! * The header date comes from the file's last-write time through the
//!   shared `date::effective_zone`/`date::strftime` pair, so `TZ` selects
//!   the zone like GNU's localtime_rz; stdin and `-m` use "now", as pr.c
//!   does. The gate pins `-D` to a literal so every header row is
//!   deterministic.
//! * Text is bytes end to end: a raw `\r` and a UTF-8 BOM are content, and
//!   `-c`/`-v` classify the high half as non-printing like GNU's C-locale
//!   `isprint`.

use std::cell::RefCell;
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::rc::Rc;

use crate::argopt;
use crate::date;
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{tr, usage_error, CmdResult, Ctx, Io};

// ---------------------------------------------------------------- help text

const PR_HELP_BODY: &str = include_str!("pr-help.txt");

// ---------------------------------------------------------------- constants

const LINES_PER_HEADER: i64 = 5;
const LINES_PER_FOOTER: i64 = 5;
/// `command.pr.error.page_width_narrow`'s English text, which already carries
/// the `pr: ` prefix the 1.x body printed inline. Kept byte-identical so the
/// catalog entry stays in sync (and so the loaded translation, which also
/// carries the prefix, renders once).
const PAGE_WIDTH_NARROW_PREFIXED: &str = "pr: page width too narrow";
/// pr.c's `ANYWHERE`: "we aren't truncating columns and can begin printing a
/// column anywhere".
const ANYWHERE: i64 = 0;

// ---------------------------------------------------------------- getopt

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArgKind {
    None,
    Required,
    Optional,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Opt {
    Pages,
    Columns,
    Across,
    ShowControlChars,
    DoubleSpace,
    DateFormat,
    ExpandTabs,
    FormFeed,
    Header,
    OutputTabs,
    JoinLines,
    Length,
    Merge,
    NumberLines,
    FirstLineNumber,
    Indent,
    NoFileWarnings,
    Separator,
    SepString,
    OmitHeader,
    OmitPagination,
    ShowNonprinting,
    Width,
    PageWidth,
    /// `-b` is in the short optstring but NOT in `long_options`
    /// (pr.c:1050-1085), so no long token ever reaches it.
    BalanceColumns,
    Help,
    Version,
}

struct LongOpt {
    name: &'static str,
    arg: ArgKind,
    opt: Opt,
}

/// pr.c:1050-1085 `long_options`, in table order — the order glibc lists
/// candidates in "option '--x' is ambiguous; possibilities: ...".
const LONG_OPTS: &[LongOpt] = &[
    LongOpt {
        name: "pages",
        arg: ArgKind::Required,
        opt: Opt::Pages,
    },
    LongOpt {
        name: "columns",
        arg: ArgKind::Required,
        opt: Opt::Columns,
    },
    LongOpt {
        name: "across",
        arg: ArgKind::None,
        opt: Opt::Across,
    },
    LongOpt {
        name: "show-control-chars",
        arg: ArgKind::None,
        opt: Opt::ShowControlChars,
    },
    LongOpt {
        name: "double-space",
        arg: ArgKind::None,
        opt: Opt::DoubleSpace,
    },
    LongOpt {
        name: "date-format",
        arg: ArgKind::Required,
        opt: Opt::DateFormat,
    },
    LongOpt {
        name: "expand-tabs",
        arg: ArgKind::Optional,
        opt: Opt::ExpandTabs,
    },
    LongOpt {
        name: "form-feed",
        arg: ArgKind::None,
        opt: Opt::FormFeed,
    },
    LongOpt {
        name: "header",
        arg: ArgKind::Required,
        opt: Opt::Header,
    },
    LongOpt {
        name: "output-tabs",
        arg: ArgKind::Optional,
        opt: Opt::OutputTabs,
    },
    LongOpt {
        name: "join-lines",
        arg: ArgKind::None,
        opt: Opt::JoinLines,
    },
    LongOpt {
        name: "length",
        arg: ArgKind::Required,
        opt: Opt::Length,
    },
    LongOpt {
        name: "merge",
        arg: ArgKind::None,
        opt: Opt::Merge,
    },
    LongOpt {
        name: "number-lines",
        arg: ArgKind::Optional,
        opt: Opt::NumberLines,
    },
    LongOpt {
        name: "first-line-number",
        arg: ArgKind::Required,
        opt: Opt::FirstLineNumber,
    },
    LongOpt {
        name: "indent",
        arg: ArgKind::Required,
        opt: Opt::Indent,
    },
    LongOpt {
        name: "no-file-warnings",
        arg: ArgKind::None,
        opt: Opt::NoFileWarnings,
    },
    LongOpt {
        name: "separator",
        arg: ArgKind::Optional,
        opt: Opt::Separator,
    },
    LongOpt {
        name: "sep-string",
        arg: ArgKind::Optional,
        opt: Opt::SepString,
    },
    LongOpt {
        name: "omit-header",
        arg: ArgKind::None,
        opt: Opt::OmitHeader,
    },
    LongOpt {
        name: "omit-pagination",
        arg: ArgKind::None,
        opt: Opt::OmitPagination,
    },
    LongOpt {
        name: "show-nonprinting",
        arg: ArgKind::None,
        opt: Opt::ShowNonprinting,
    },
    LongOpt {
        name: "width",
        arg: ArgKind::Required,
        opt: Opt::Width,
    },
    LongOpt {
        name: "page-width",
        arg: ArgKind::Required,
        opt: Opt::PageWidth,
    },
];

// ---------------------------------------------------------------- numeric parse

/// gnulib `strtol_error`, at the detail xdectoint distinguishes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum XErr {
    Ok,
    /// No digits at all (`xstrtoumax`'s `endptr == nptr`).
    Invalid,
    /// Digits followed by a non-NUL byte ("3x").
    InvalidSuffix,
    /// Out of the parse type's range.
    Overflow,
    /// Overflowed AND a suffix follows
    /// (`LONGINT_INVALID_SUFFIX_CHAR_WITH_OVERFLOW`), which xdectoint
    /// reports with errno cleared — no ": <reason>" tail.
    OverflowSuffix,
}

/// gnulib `xstrtol` over base 10 into an `i64`: leading blanks, an optional
/// sign, then decimal digits. Returns the verdict, the value and the byte
/// index where the digit run stopped.
fn xstrtoimax(s: &str) -> (XErr, i64, usize) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n') {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let start = i;
    let mut mag: u128 = 0;
    let mut overflow = false;
    while i < b.len() && b[i].is_ascii_digit() {
        mag = mag * 10 + (b[i] - b'0') as u128;
        if mag > (i64::MAX as u128) + 1 {
            overflow = true;
            mag = (i64::MAX as u128) + 1;
        }
        i += 1;
    }
    if i == start {
        return (XErr::Invalid, 0, 0);
    }
    let suffix = i != b.len();
    if overflow {
        return (
            if suffix {
                XErr::OverflowSuffix
            } else {
                XErr::Overflow
            },
            if neg { i64::MIN } else { i64::MAX },
            i,
        );
    }
    let value = if neg {
        if mag == (i64::MAX as u128) + 1 {
            i64::MIN
        } else {
            -(mag as i64)
        }
    } else {
        mag as i64
    };
    (
        if suffix {
            XErr::InvalidSuffix
        } else {
            XErr::Ok
        },
        value,
        i,
    )
}

/// gnulib `xstrtoumax` over base 10, plus the byte index it stopped at.
fn xstrtoumax(s: &str) -> (XErr, u64, usize) {
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n') {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        neg = b[i] == b'-';
        i += 1;
    }
    let start = i;
    let mut mag: u128 = 0;
    let mut overflow = false;
    while i < b.len() && b[i].is_ascii_digit() {
        mag = mag * 10 + (b[i] - b'0') as u128;
        if mag > u64::MAX as u128 {
            overflow = true;
            mag = u64::MAX as u128;
        }
        i += 1;
    }
    if i == start {
        return (XErr::Invalid, 0, 0);
    }
    let suffix = i != b.len();
    // A negative magnitude is out of range for an unsigned target, which
    // gnulib reports as LONGINT_OVERFLOW (strtoumax saturates).
    if overflow || (neg && mag != 0) {
        return (
            if suffix {
                XErr::OverflowSuffix
            } else {
                XErr::Overflow
            },
            u64::MAX,
            i,
        );
    }
    (
        if suffix {
            XErr::InvalidSuffix
        } else {
            XErr::Ok
        },
        mag as u64,
        i,
    )
}

/// strerror text for the two errno values xdectoint selects.
fn errno_text(overflow: bool) -> &'static str {
    if overflow {
        "Value too large for defined data type"
    } else {
        "Numerical result out of range"
    }
}

/// `xdectoimax(n_str, min, INT_MAX, "", err, 0)`: the value, or the rendered
/// `<label> invalid number of <what>: '<value>'[: <reason>]` diagnostic body
/// (the catalog key `command.pr.error.invalid_number`, the same one the 1.x
/// body used). `ctx` is threaded in so the text actually goes through the
/// catalog — without it the key would be dead metadata.
fn dec_to_int(
    ctx: &Ctx,
    s: &str,
    min: i64,
    max: i64,
    label: &str,
    what: &str,
) -> Result<i64, String> {
    let (e, v, _) = xstrtoimax(s);
    // xdectoint distinguishes three bad classes:
    //   LONGINT_INVALID / *_INVALID_SUFFIX_CHAR -> EINVAL, which the caller
    //     suppresses ("EINVAL error message is redundant in this context"),
    //     so the diagnostic has no ": <reason>" tail;
    //   LONGINT_OVERFLOW -> EOVERFLOW ("Value too large for defined data
    //     type");
    //   a value outside [MIN, MAX] -> the half-int-range heuristic picks
    //     EOVERFLOW or ERANGE ("Numerical result out of range").
    let failure: Option<Option<bool>> = match e {
        XErr::Ok => {
            if v < min || v > max {
                Some(Some(v > i32::MAX as i64 / 2 || v < i32::MIN as i64 / 2))
            } else {
                None
            }
        }
        XErr::Overflow => Some(Some(true)),
        XErr::OverflowSuffix => Some(None),
        XErr::Invalid | XErr::InvalidSuffix => Some(None),
    };
    match failure {
        None => Ok(v),
        Some(tail) => {
            let mut msg = match label {
                "'-o MARGIN'" => tr!(
                    ctx,
                    "command.pr.error.invalid_line_offset",
                    "'-o MARGIN' invalid line offset: '{value}'",
                    value = s
                ),
                "'-N NUMBER'" => tr!(
                    ctx,
                    "command.pr.error.invalid_starting_line",
                    "'-N NUMBER' invalid starting line number: '{value}'",
                    value = s
                ),
                _ => tr!(
                    ctx,
                    "command.pr.error.invalid_number",
                    "{label} invalid number of {what}: '{value}'",
                    label = label,
                    what = what,
                    value = s
                )
                .trim_start()
                .to_owned(),
            };
            if let Some(overflow) = tail {
                msg.push_str(": ");
                msg.push_str(errno_text(overflow));
            }
            Err(msg)
        }
    }
}

/// `getoptnum(n_str, min, num, err)` — `INT_MAX` is the ceiling. `label` and
/// `what` render the shared `command.pr.error.invalid_number` catalog text.
fn getoptnum(ctx: &Ctx, s: &str, min: i64, label: &str, what: &str) -> Result<i64, String> {
    dec_to_int(ctx, s, min, i32::MAX as i64, label, what)
}

/// `getoptarg(arg, switch_char, &character, &number)` for the
/// `[CHAR[WIDTH]]` optional arguments of `-e`/`-i`/`-n`.
fn getoptarg(raw: &str, switch_char: char, ctx: &Ctx) -> Result<(Option<u8>, Option<i64>), String> {
    if raw.is_empty() {
        return Err(format!("'-{switch_char}': Invalid argument: '{raw}'"));
    }
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    let mut character = None;
    if !bytes[0].is_ascii_digit() {
        character = Some(bytes[0]);
        i = 1;
    }
    if i >= bytes.len() {
        return Ok((character, None));
    }
    let rest = &raw[i..];
    let (e, v, _) = xstrtoimax(rest);
    let err = if e == XErr::Ok && v <= 0 {
        XErr::Invalid
    } else {
        e
    };
    if err != XErr::Ok {
        // command.pr.error.extra_characters, the catalog key the 1.x body
        // already owned (positioned placeholders: label, value).
        let mut msg = tr!(
            ctx,
            "command.pr.error.extra_characters",
            "'{label}' extra characters or invalid number in the argument: '{value}'",
            label = format!("-{switch_char}"),
            value = rest.to_string()
        );
        if err == XErr::Overflow {
            msg.push_str(": ");
            msg.push_str(errno_text(true));
        }
        return Err(msg);
    }
    Ok((character, Some(v)))
}

// ---------------------------------------------------------------- page range

/// gnulib `xstrtol-error.c`'s message body. `hyphens` is what the opt_idx
/// dance yields: `""` for the `+` operand form (opt_idx -2 advances past
/// both hyphens) and `"--"` for a long option.
fn xstrtol_body(e: XErr, hyphens: &str, option: &str, arg: &str) -> String {
    match e {
        XErr::Overflow | XErr::OverflowSuffix => {
            format!("{hyphens}{option} argument '{arg}' too large")
        }
        _ => format!("invalid {hyphens}{option} argument '{arg}'"),
    }
}

/// pr.c:804-833 `first_last_page`: `Some((first, last))` for a valid range,
/// `Err(body)` for the fatal xstrtol classes, `None` for the shapes that
/// fall through to a FILE name.
fn first_last_page(pages: &str, hyphens: &str, option: &str) -> Result<Option<(u64, u64)>, String> {
    let (e, first, used) = xstrtoumax(pages);
    if e != XErr::Ok && e != XErr::InvalidSuffix {
        return Err(xstrtol_body(e, hyphens, option, pages));
    }
    if used == 0 || first == 0 {
        return Ok(None);
    }
    let rest = &pages[used..];
    let mut last = u64::MAX;
    if let Some(after) = rest.strip_prefix(':') {
        let (e2, last_v, used2) = xstrtoumax(after);
        if e2 != XErr::Ok {
            return Err(xstrtol_body(e2, hyphens, option, pages));
        }
        if used2 == 0 || last_v < first {
            return Ok(None);
        }
        last = last_v;
        if !after[used2..].is_empty() {
            return Ok(None);
        }
    } else if !rest.is_empty() {
        return Ok(None);
    }
    Ok(Some((first, last)))
}

// ---------------------------------------------------------------- long options

enum LongMatch {
    Spec(&'static LongOpt),
    Help,
    Version,
    Unknown,
    Ambiguous,
}

fn match_long(name: &str) -> LongMatch {
    if name == argopt::HELP {
        return LongMatch::Help;
    }
    if name == argopt::VERSION {
        return LongMatch::Version;
    }
    if let Some(spec) = LONG_OPTS.iter().find(|o| o.name == name) {
        return LongMatch::Spec(spec);
    }
    let candidates: Vec<&'static LongOpt> = LONG_OPTS
        .iter()
        .filter(|o| o.name.starts_with(name))
        .collect();
    let help = argopt::HELP.starts_with(name);
    let version = argopt::VERSION.starts_with(name);
    if candidates.is_empty() && !help && !version {
        return LongMatch::Unknown;
    }
    // glibc's rule: several candidate names that all select the SAME option
    // value are not ambiguous (pr has no such pair today, but the rule is
    // what getopt_long implements).
    let mut distinct: Vec<Opt> = candidates.iter().map(|o| o.opt).collect();
    distinct.sort_by_key(|o| format!("{o:?}"));
    distinct.dedup();
    let total = distinct.len() + usize::from(help) + usize::from(version);
    if total == 1 {
        if let Some(spec) = candidates.first() {
            return LongMatch::Spec(spec);
        }
        if help {
            return LongMatch::Help;
        }
        return LongMatch::Version;
    }
    LongMatch::Ambiguous
}

// ---------------------------------------------------------------- config

struct Config {
    // options as parsed
    print_across_flag: bool,
    storing_columns: bool,
    balance_columns: bool,
    explicit_columns: bool,
    lines_per_page: i64,
    chars_per_line: i64,
    truncate_lines: bool,
    join_lines: bool,
    untabify_input: bool,
    input_tab_char: u8,
    chars_per_input_tab: i64,
    tabify_output: bool,
    output_tab_char: u8,
    chars_per_output_tab: i64,
    chars_per_margin: i64,
    columns: i64,
    first_page_number: u64,
    last_page_number: u64,
    numbered_lines: bool,
    number_separator: u8,
    chars_per_number: i64,
    start_line_num: i64,
    skip_count: bool,
    use_esc_sequence: bool,
    use_cntrl_prefix: bool,
    double_space: bool,
    ignore_failed_opens: bool,
    use_col_separator: bool,
    col_sep_string: Vec<u8>,
    col_sep_length: i64,
    custom_header: Option<Vec<u8>>,
    /// `None` until `-D` is seen; `-D ""` is a real empty format, so this is
    /// an Option rather than an empty Vec (pr.c:1093 `if (! date_format)`).
    date_format: Option<Vec<u8>>,
    // derived page geometry (init_parameters)
    extremities: bool,
    keep_ff: bool,
    use_form_feed: bool,
    parallel_files: bool,
    lines_per_body: i64,
    chars_per_column: i64,
    number_width: i64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            print_across_flag: false,
            storing_columns: true,
            balance_columns: false,
            explicit_columns: false,
            lines_per_page: 66,
            chars_per_line: 72,
            truncate_lines: false,
            join_lines: false,
            untabify_input: false,
            input_tab_char: b'\t',
            chars_per_input_tab: 8,
            tabify_output: false,
            output_tab_char: b'\t',
            chars_per_output_tab: 8,
            chars_per_margin: 0,
            columns: 1,
            first_page_number: 1,
            last_page_number: u64::MAX,
            numbered_lines: false,
            number_separator: b'\t',
            chars_per_number: 5,
            start_line_num: 1,
            skip_count: true,
            use_esc_sequence: false,
            use_cntrl_prefix: false,
            double_space: false,
            ignore_failed_opens: false,
            use_col_separator: false,
            col_sep_string: Vec::new(),
            col_sep_length: 0,
            custom_header: None,
            date_format: None,
            extremities: true,
            keep_ff: false,
            use_form_feed: false,
            parallel_files: false,
            lines_per_body: 0,
            chars_per_column: 0,
            number_width: 0,
        }
    }
}

// ---------------------------------------------------------------- parsing

struct ParseState {
    /// pr.c's `column_count_string` plus `n_digits`: the digits accumulate
    /// while consecutive digit options arrive, and every non-digit getopt
    /// return resets the write cursor (so `-3 -2` is 32, while `-3 f -2`
    /// ends at 2). The buffer is only applied when it is non-empty.
    column_digits: String,
    column_write_pos: usize,
    old_options: bool,
    old_w: bool,
    old_s: bool,
    page_set: bool,
}

impl ParseState {
    fn new() -> Self {
        ParseState {
            column_digits: String::new(),
            column_write_pos: 0,
            old_options: false,
            old_w: false,
            old_s: false,
            page_set: false,
        }
    }

    /// pr.c:1010 `n_digits = 0;` after any non-digit option/operand.
    fn reset_column_cursor(&mut self) {
        self.column_write_pos = 0;
    }

    /// pr.c:1006-1013 digit accumulation.
    fn push_column_digit(&mut self, c: char) {
        self.column_digits.truncate(self.column_write_pos);
        self.column_digits.push(c);
        self.column_write_pos = self.column_digits.len();
    }
}

/// The parse outcome: either the config to run with, or the help/version
/// answer (getopt hands those to main(), which exits at that argv position).
enum Parsed {
    Run(Config, Vec<OsString>),
    Help,
    Version,
}

fn apply_opt(
    ctx: &Ctx,
    cfg: &mut Config,
    state: &mut ParseState,
    opt: Opt,
    value: Option<&str>,
) -> Result<(), String> {
    match opt {
        Opt::Pages => {
            let pages = value.unwrap_or("");
            match first_last_page(pages, "--", "pages") {
                Ok(Some((first, last))) => {
                    cfg.first_page_number = first;
                    cfg.last_page_number = last;
                    state.page_set = true;
                }
                Ok(None) => return Err(format!("invalid page range '{pages}'")),
                Err(body) => return Err(body),
            }
        }
        Opt::Columns => {
            let s = value.unwrap_or("");
            cfg.columns = getoptnum(ctx, s, 1, "", "columns")?;
            cfg.explicit_columns = true;
            state.column_digits.clear();
        }
        Opt::Across => {
            cfg.print_across_flag = true;
            cfg.storing_columns = false;
        }
        Opt::BalanceColumns => cfg.balance_columns = true,
        Opt::ShowControlChars => cfg.use_cntrl_prefix = true,
        Opt::DoubleSpace => cfg.double_space = true,
        // -D "" is a real (empty) format; only an UNSET option takes the
        // default (pr.c:1093: `if (! date_format)`).
        Opt::DateFormat => cfg.date_format = Some(value.unwrap_or("").as_bytes().to_vec()),
        Opt::ExpandTabs => {
            if let Some(raw) = value {
                let (ch, width) = getoptarg(raw, 'e', ctx)?;
                if let Some(ch) = ch {
                    cfg.input_tab_char = ch;
                }
                if let Some(w) = width {
                    cfg.chars_per_input_tab = w;
                }
            }
            cfg.untabify_input = true;
        }
        Opt::FormFeed => cfg.use_form_feed = true,
        Opt::Header => cfg.custom_header = Some(value.unwrap_or("").as_bytes().to_vec()),
        Opt::OutputTabs => {
            if let Some(raw) = value {
                let (ch, width) = getoptarg(raw, 'i', ctx)?;
                if let Some(ch) = ch {
                    cfg.output_tab_char = ch;
                }
                if let Some(w) = width {
                    cfg.chars_per_output_tab = w;
                }
            }
            cfg.tabify_output = true;
        }
        Opt::JoinLines => cfg.join_lines = true,
        Opt::Length => {
            cfg.lines_per_page =
                getoptnum(ctx, value.unwrap_or(""), 1, "'-l PAGE_LENGTH'", "lines")?;
        }
        Opt::Merge => {
            cfg.parallel_files = true;
            cfg.storing_columns = false;
        }
        Opt::NumberLines => {
            cfg.numbered_lines = true;
            if let Some(raw) = value {
                let (ch, width) = getoptarg(raw, 'n', ctx)?;
                if let Some(ch) = ch {
                    cfg.number_separator = ch;
                }
                if let Some(w) = width {
                    cfg.chars_per_number = w;
                }
            }
        }
        Opt::FirstLineNumber => {
            cfg.skip_count = false;
            cfg.start_line_num = getoptnum(
                ctx,
                value.unwrap_or(""),
                i32::MIN as i64,
                "'-N NUMBER'",
                "starting line number",
            )?;
        }
        Opt::Indent => {
            cfg.chars_per_margin =
                getoptnum(ctx, value.unwrap_or(""), 0, "'-o MARGIN'", "line offset")?;
        }
        Opt::NoFileWarnings => cfg.ignore_failed_opens = true,
        Opt::Separator => {
            state.old_options = true;
            state.old_s = true;
            if !cfg.use_col_separator {
                if let Some(raw) = value {
                    cfg.col_sep_string = raw.as_bytes().to_vec();
                    cfg.col_sep_length = raw.len() as i64;
                }
            }
        }
        Opt::SepString => {
            state.old_s = false;
            cfg.col_sep_string.clear();
            cfg.col_sep_length = 0;
            cfg.use_col_separator = true;
            if let Some(raw) = value {
                cfg.col_sep_string = raw.as_bytes().to_vec();
                cfg.col_sep_length = raw.len() as i64;
            }
        }
        Opt::OmitHeader => {
            cfg.extremities = false;
            cfg.keep_ff = true;
        }
        Opt::OmitPagination => {
            cfg.extremities = false;
            cfg.keep_ff = false;
        }
        Opt::ShowNonprinting => cfg.use_esc_sequence = true,
        Opt::Width => {
            state.old_options = true;
            state.old_w = true;
            let v = getoptnum(ctx, value.unwrap_or(""), 1, "'-w PAGE_WIDTH'", "characters")?;
            if !cfg.truncate_lines {
                cfg.chars_per_line = v;
            }
        }
        Opt::PageWidth => {
            state.old_w = false;
            cfg.truncate_lines = true;
            cfg.chars_per_line =
                getoptnum(ctx, value.unwrap_or(""), 1, "'-W PAGE_WIDTH'", "characters")?;
        }
        Opt::Help | Opt::Version => {}
    }
    Ok(())
}

fn parse(args: &[OsString], io: &mut Io<'_>, ctx: &Ctx) -> Result<Parsed, u32> {
    let mut cfg = Config::default();
    let mut files: Vec<OsString> = Vec::new();
    let mut state = ParseState::new();

    let mut i = 0usize;
    let mut no_more = false;

    // Usage errors include a hint. Numeric conversions via xdectoimax
    // terminate directly, before usage() can append that hint.
    let option_error = |io: &mut Io, opt: Opt, body: &str| {
        if matches!(
            opt,
            Opt::Length
                | Opt::Columns
                | Opt::FirstLineNumber
                | Opt::Indent
                | Opt::Width
                | Opt::PageWidth
        ) {
            let _ = writeln!(io.stderr, "pr: {body}");
        } else {
            let _ = usage_error(ctx, io, "pr", body);
        }
        1u32
    };
    macro_rules! fail {
        ($body:expr) => {{
            let _ = usage_error(ctx, io, "pr", &$body);
            return Err(1u32);
        }};
    }

    while i < args.len() {
        let arg = args[i].to_string_lossy().into_owned();
        if no_more {
            files.push(args[i].clone());
            i += 1;
            continue;
        }
        if arg == "--" {
            // getopt's end-of-options marker: everything after is an operand.
            no_more = true;
            i += 1;
            continue;
        }
        if arg.len() >= 2 && arg.starts_with("--") {
            let rest = &arg[2..];
            let (name, inline) = match rest.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (rest.to_string(), None),
            };
            let (opt, value, consumed_next) = match match_long(&name) {
                LongMatch::Spec(spec) => match spec.arg {
                    ArgKind::None => {
                        if inline.is_some() {
                            fail!(argopt::option_no_argument(ctx, &format!("--{name}")));
                        }
                        (spec.opt, None, false)
                    }
                    ArgKind::Required => match inline {
                        Some(v) => (spec.opt, Some(v), false),
                        None => {
                            if i + 1 >= args.len() {
                                fail!(argopt::option_requires_argument(ctx, &format!("--{name}")));
                            }
                            (
                                spec.opt,
                                Some(args[i + 1].to_string_lossy().into_owned()),
                                true,
                            )
                        }
                    },
                    ArgKind::Optional => (spec.opt, inline, false),
                },
                LongMatch::Help => (Opt::Help, None, false),
                LongMatch::Version => (Opt::Version, None, false),
                LongMatch::Unknown => {
                    fail!(argopt::unrecognized_option(ctx, &format!("--{rest}")));
                }
                LongMatch::Ambiguous => {
                    let mut cands: Vec<String> = LONG_OPTS
                        .iter()
                        .filter(|o| o.name.starts_with(&name))
                        .map(|o| format!("'--{}'", o.name))
                        .collect();
                    if argopt::HELP.starts_with(&name) {
                        cands.push(format!("'--{}'", argopt::HELP));
                    }
                    if argopt::VERSION.starts_with(&name) {
                        cands.push(format!("'--{}'", argopt::VERSION));
                    }
                    fail!(argopt::ambiguous_option(
                        ctx,
                        &format!("--{name}"),
                        &cands.join(" ")
                    ));
                }
            };
            if let Err(body) = apply_opt(ctx, &mut cfg, &mut state, opt, value.as_deref()) {
                return Err(option_error(io, opt, &body));
            }
            // getopt hands help/version to main(), which exits immediately:
            // nothing later in argv is validated.
            match opt {
                Opt::Help => return Ok(Parsed::Help),
                Opt::Version => return Ok(Parsed::Version),
                _ => {}
            }
            i += if consumed_next { 2 } else { 1 };
            continue;
        }
        if arg.len() > 1 && arg.starts_with('-') {
            let chars: Vec<char> = arg.chars().skip(1).collect();
            let mut ci = 0usize;
            let mut consumed_next = false;
            while ci < chars.len() {
                let c = chars[ci];
                if c.is_ascii_digit() {
                    // Old-style "-99" column-count digits accumulate across
                    // consecutive digit options (pr.c:1006-1018).
                    state.push_column_digit(c);
                    ci += 1;
                    continue;
                }
                state.reset_column_cursor();
                let opt = match c {
                    'a' => Opt::Across,
                    'b' => Opt::BalanceColumns,
                    'c' => Opt::ShowControlChars,
                    'd' => Opt::DoubleSpace,
                    'D' => Opt::DateFormat,
                    'e' => Opt::ExpandTabs,
                    'f' | 'F' => Opt::FormFeed,
                    'h' => Opt::Header,
                    'i' => Opt::OutputTabs,
                    'J' => Opt::JoinLines,
                    'l' => Opt::Length,
                    'm' => Opt::Merge,
                    'n' => Opt::NumberLines,
                    'N' => Opt::FirstLineNumber,
                    'o' => Opt::Indent,
                    'r' => Opt::NoFileWarnings,
                    's' => Opt::Separator,
                    'S' => Opt::SepString,
                    't' => Opt::OmitHeader,
                    'T' => Opt::OmitPagination,
                    'v' => Opt::ShowNonprinting,
                    'w' => Opt::Width,
                    'W' => Opt::PageWidth,
                    _ => {
                        fail!(argopt::invalid_option(ctx, &c.to_string()));
                    }
                };
                let rest: String = chars[ci + 1..].iter().collect();
                let kind = match opt {
                    Opt::DateFormat
                    | Opt::Header
                    | Opt::Length
                    | Opt::FirstLineNumber
                    | Opt::Indent
                    | Opt::Width
                    | Opt::PageWidth => ArgKind::Required,
                    Opt::ExpandTabs
                    | Opt::OutputTabs
                    | Opt::NumberLines
                    | Opt::Separator
                    | Opt::SepString => ArgKind::Optional,
                    _ => ArgKind::None,
                };
                let value = match kind {
                    ArgKind::None => None,
                    // An optional short argument is only ever attached: a
                    // separate word stays an operand (probed: `pr -e 8 f`
                    // tries to open "8").
                    ArgKind::Optional => {
                        if rest.is_empty() {
                            None
                        } else {
                            Some(rest)
                        }
                    }
                    ArgKind::Required => {
                        if !rest.is_empty() {
                            Some(rest)
                        } else {
                            if i + 1 >= args.len() {
                                fail!(argopt::short_option_requires_argument(ctx, &c.to_string()));
                            }
                            consumed_next = true;
                            Some(args[i + 1].to_string_lossy().into_owned())
                        }
                    }
                };
                if let Err(body) = apply_opt(ctx, &mut cfg, &mut state, opt, value.as_deref()) {
                    return Err(option_error(io, opt, &body));
                }
                match opt {
                    Opt::Help => return Ok(Parsed::Help),
                    Opt::Version => return Ok(Parsed::Version),
                    _ => {}
                }
                // A value-taking short option consumes the rest of the
                // cluster (getopt semantics); a plain flag lets the scan
                // continue, so `-a3` yields 'a' and then the digit option 3.
                if kind == ArgKind::None {
                    ci += 1;
                } else {
                    ci = chars.len();
                }
            }
            i += if consumed_next { 2 } else { 1 };
            continue;
        }
        // Non-option argument (getopt's leading-'-' `case 1`). Any token
        // starting with '+' is tried as a page spec, a bare "+" included
        // (`pr +` -> "invalid + argument ''").
        state.reset_column_cursor();
        if !state.page_set && arg.starts_with('+') {
            match first_last_page(&arg[1..], "", "+") {
                Ok(Some((first, last))) => {
                    cfg.first_page_number = first;
                    cfg.last_page_number = last;
                    state.page_set = true;
                    i += 1;
                    continue;
                }
                Ok(None) => {}
                Err(body) => fail!(body),
            }
        }
        files.push(args[i].clone());
        i += 1;
    }

    // Trailing "-COLUMN" digits (pr.c:1103-1108). The buffer survives a
    // reset of the write cursor — pr.c keeps `column_count_string` and only
    // zeroes `n_digits`, so `-3 -2` accumulates "32" while `-3 f -2` ends
    // as "2" — hence the whole string, not the segment after the last reset.
    if !state.column_digits.is_empty() {
        let digits = state.column_digits.clone();
        cfg.columns = match getoptnum(ctx, &digits, 1, "", "columns") {
            Ok(v) => v,
            Err(body) => return Err(option_error(io, Opt::Columns, &body)),
        };
        cfg.explicit_columns = true;
    }

    if cfg.date_format.is_none() {
        cfg.date_format = Some(default_date_format(ctx));
    }
    if cfg.first_page_number == 0 {
        cfg.first_page_number = 1;
    }
    // The two -m conflicts have no semantic catalog key: the 1.x body emitted
    // them as std::unexpected() literals, which the extractor hashed into the
    // stable `legacy.<fnv>` keys the published zh-CN catalog already carries.
    // Naming those keys here keeps both the English fallback and the loaded
    // translation working after the body deletion (an unnamed literal would
    // leave the catalog entry orphaned and grow the drift ratchet).
    if cfg.parallel_files && cfg.explicit_columns {
        fail!(tr!(
            ctx,
            "legacy.22a6f58d484f42b3",
            "cannot specify number of columns when printing in parallel"
        ));
    }
    if cfg.parallel_files && cfg.print_across_flag {
        fail!(tr!(
            ctx,
            "legacy.b674d300c9a8966e",
            "cannot specify both printing across and printing in parallel"
        ));
    }

    // Old option translation (pr.c:1110-1148).
    if state.old_options {
        if state.old_w {
            if cfg.parallel_files || cfg.explicit_columns {
                cfg.truncate_lines = true;
                if state.old_s {
                    cfg.use_col_separator = true;
                }
            } else {
                cfg.join_lines = true;
            }
        } else if !cfg.use_col_separator
            && state.old_s
            && (cfg.parallel_files || cfg.explicit_columns)
            && !cfg.truncate_lines
        {
            cfg.join_lines = true;
            if cfg.col_sep_length > 0 {
                cfg.use_col_separator = true;
            }
        }
    }
    Ok(Parsed::Run(cfg, files))
}

/// pr.c:1093-1098: the default date format is the POSIX one only under
/// POSIXLY_CORRECT with a non-hard LC_TIME locale; the hard-locale half is
/// the documented simplification (the same choice date.rs makes), and the
/// gate pins `-D` so every header row is deterministic.
fn default_date_format(ctx: &Ctx) -> Vec<u8> {
    let posixly = ctx
        .env
        .get("POSIXLY_CORRECT")
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    if posixly {
        b"%b %e %H:%M %Y".to_vec()
    } else {
        b"%Y-%m-%d %H:%M".to_vec()
    }
}

// ---------------------------------------------------------------- input

/// One input byte source with the single-byte pushback GNU gets from ungetc().
struct Stream<'s> {
    reader: Box<dyn Read + 's>,
    pending: Option<u8>,
    /// A read error, reported by close_file exactly where pr.c checks
    /// ferror().
    error: Option<u8>,
}

impl<'s> Stream<'s> {
    fn new(reader: Box<dyn Read + 's>) -> Self {
        Stream {
            reader,
            pending: None,
            error: None,
        }
    }

    fn getc(&mut self) -> Option<u8> {
        if let Some(b) = self.pending.take() {
            return Some(b);
        }
        if self.error.is_some() {
            return None;
        }
        let mut buf = [0u8; 1];
        loop {
            match self.reader.read(&mut buf) {
                Ok(0) => return None,
                Ok(_) => return Some(buf[0]),
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    self.error = Some(e.raw_os_error().unwrap_or(5).clamp(0, 255) as u8);
                    return None;
                }
            }
        }
    }

    fn ungetc(&mut self, c: u8) {
        self.pending = Some(c);
    }
}

// ---------------------------------------------------------------- columns

/// A reborrow of the injected stdin so the `Io` bundle keeps its ownership:
/// `Io::stdin` is `&'a mut dyn Read`, and `StdinRef` hands out the same
/// borrow for as long as the stream lives inside one `pr_cmd` call.
struct StdinRef<'a>(&'a mut dyn Read);

impl Read for StdinRef<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    Open,
    FfFound,
    OnHold,
    Closed,
}

struct Col<'s> {
    status: Status,
    stream: Option<Rc<RefCell<Stream<'s>>>>,
    /// print via store_char (buffered) rather than straight to stdout
    store: bool,
    numbered: bool,
    start_position: i64,
    current_line: usize,
    lines_stored: i64,
    lines_to_print: i64,
    full_page_printed: bool,
    /// the operand as the user wrote it (diagnostics)
    name: Vec<u8>,
}

impl Col<'_> {
    fn new() -> Self {
        Col {
            status: Status::Open,
            stream: None,
            store: false,
            numbered: false,
            start_position: 0,
            current_line: 0,
            lines_stored: 0,
            lines_to_print: 0,
            full_page_printed: false,
            name: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------- driver

/// A fatal write-side failure (pr.c's error(EXIT_FAILURE, ...) paths and the
/// close_stdout contract both end the process).
struct Abort;

impl From<std::io::Error> for Abort {
    fn from(_: std::io::Error) -> Self {
        Abort
    }
}

struct Pr<'a, 'e, 's> {
    cfg: Config,
    cols: Vec<Col<'s>>,
    buff: Vec<u8>,
    line_vector: Vec<usize>,
    end_vector: Vec<i64>,
    stdin: Option<Rc<RefCell<Stream<'s>>>>,
    // transient output state (pr.c globals)
    print_a_ff: bool,
    print_a_header: bool,
    align_empty_cols: bool,
    empty_line: bool,
    ff_only: bool,
    spaces_not_printed: i64,
    output_position: i64,
    input_position: i64,
    separators_not_printed: i64,
    padding_not_printed: i64,
    pad_vertically: bool,
    files_ready_to_read: i64,
    total_files: i64,
    page_number: u64,
    line_number: i64,
    line_count: i64,
    last_line: bool,
    failed_opens: bool,
    date_text: Vec<u8>,
    file_text: Vec<u8>,
    header_width_available: i64,
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
    ctx: &'e Ctx<'e>,
}

impl<'a, 'e, 's> Pr<'a, 'e, 's> {
    fn new(cfg: Config, out: &'a mut dyn Write, err: &'a mut dyn Write, ctx: &'e Ctx<'e>) -> Self {
        Pr {
            cfg,
            cols: Vec::new(),
            buff: Vec::new(),
            line_vector: Vec::new(),
            end_vector: Vec::new(),
            stdin: None,
            print_a_ff: false,
            print_a_header: false,
            align_empty_cols: false,
            empty_line: true,
            ff_only: false,
            spaces_not_printed: 0,
            output_position: 0,
            input_position: 0,
            separators_not_printed: 0,
            padding_not_printed: 0,
            pad_vertically: false,
            files_ready_to_read: 0,
            total_files: 0,
            page_number: 0,
            line_number: 1,
            line_count: 1,
            last_line: false,
            failed_opens: false,
            date_text: Vec::new(),
            file_text: Vec::new(),
            header_width_available: 0,
            out,
            err,
            ctx,
        }
    }

    /// Write one diagnostic with the program-name prefix pr.c's error()
    /// supplies ("pr: "). Anything whose catalog text already carries the
    /// prefix goes through [`Self::diag_ready`] instead.
    fn diag(&mut self, body: &[u8]) -> Result<(), Abort> {
        let mut line = Vec::with_capacity(body.len() + 6);
        line.extend_from_slice(b"pr: ");
        line.extend_from_slice(body);
        line.push(b'\n');
        self.err.write_all(&line)?;
        Ok(())
    }

    /// Write a diagnostic whose text is already fully prefixed.
    fn diag_ready(&mut self, body: &[u8]) -> Result<(), Abort> {
        self.err.write_all(body)?;
        self.err.write_all(b"\n")?;
        Ok(())
    }

    // ---- page geometry -------------------------------------------------

    /// pr.c:1477-1560 `init_parameters`.
    fn init_parameters(&mut self, number_of_files: usize) -> Result<(), String> {
        let cfg = &mut self.cfg;
        cfg.lines_per_body = cfg.lines_per_page - LINES_PER_HEADER - LINES_PER_FOOTER;
        if cfg.lines_per_body <= 0 {
            cfg.extremities = false;
            cfg.keep_ff = true;
        }
        if !cfg.extremities {
            cfg.lines_per_body = cfg.lines_per_page;
        }
        if cfg.double_space {
            cfg.lines_per_body = std::cmp::max(1, cfg.lines_per_body / 2);
        }
        if number_of_files == 0 {
            cfg.parallel_files = false;
        }
        if cfg.parallel_files {
            cfg.columns = number_of_files as i64;
        }
        if cfg.storing_columns {
            cfg.balance_columns = true;
        }
        if cfg.columns > 1 {
            if !cfg.use_col_separator {
                // Default separator: TAB when joining, space otherwise.
                cfg.col_sep_string = if cfg.join_lines {
                    b"\t".to_vec()
                } else {
                    b" ".to_vec()
                };
                cfg.col_sep_length = 1;
                cfg.use_col_separator = true;
            } else if !cfg.join_lines && cfg.col_sep_length == 1 && cfg.col_sep_string == b"\t" {
                // "It's rather pointless to define a TAB separator with
                // column alignment" (pr.c:1524).
                cfg.col_sep_string = b" ".to_vec();
            }
            cfg.truncate_lines = true;
            if !(cfg.col_sep_length == 1 && cfg.col_sep_string == b"\t") {
                cfg.untabify_input = true;
            }
            cfg.tabify_output = true;
        } else {
            cfg.storing_columns = false;
        }
        // -J dominates -w in any case.
        if cfg.join_lines {
            cfg.truncate_lines = false;
        }
        let mut chars_used_by_number = 0i64;
        if cfg.numbered_lines {
            let chars_per_default_tab = 8i64;
            self.line_count = cfg.start_line_num;
            cfg.number_width = if cfg.number_separator == b'\t' {
                cfg.chars_per_number + tab_width(chars_per_default_tab, cfg.chars_per_number)
            } else {
                cfg.chars_per_number + 1
            };
            if cfg.parallel_files {
                chars_used_by_number = cfg.number_width;
            }
        }
        let sep_chars = (cfg.columns - 1).saturating_mul(cfg.col_sep_length);
        let useful_chars = cfg.chars_per_line - chars_used_by_number - sep_chars;
        cfg.chars_per_column = useful_chars / cfg.columns;
        if cfg.chars_per_column < 1 {
            // `command.pr.error.page_width_narrow` already carries the
            // "pr: " prefix in the catalog (the 1.x body printed it inline),
            // so this body is written verbatim rather than through diag().
            return Err(PAGE_WIDTH_NARROW_PREFIXED.to_string());
        }
        Ok(())
    }

    /// pr.c:1644-1687 `init_header`: the date text and the centred-header
    /// width budget.
    fn init_header(&mut self, file: &[u8], mtime: Option<std::time::SystemTime>) {
        let secs = match mtime {
            Some(t) => match t.duration_since(std::time::UNIX_EPOCH) {
                Ok(d) => d.as_secs() as i64,
                Err(e) => -(e.duration().as_secs() as i64),
            },
            None => std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0),
        };
        let zone = date::effective_zone(false, self.ctx.env);
        let (off, name) = zone.at(secs);
        let dt = date::DateTime::from_epoch(secs, off, name);
        let fmt =
            String::from_utf8_lossy(self.cfg.date_format.as_deref().unwrap_or(b"")).into_owned();
        self.date_text = date::strftime(&dt, &fmt).into_bytes();
        self.file_text = match &self.cfg.custom_header {
            Some(h) => h.clone(),
            None => file.to_vec(),
        };
        self.header_width_available = self.cfg.chars_per_line
            - display_width(&self.date_text) as i64
            - display_width(&self.file_text) as i64;
    }

    /// pr.c:1699-1738 `init_page`.
    fn init_page(&mut self) -> Result<(), Abort> {
        if self.cfg.storing_columns {
            self.store_columns()?;
            let columns = self.cfg.columns as usize;
            for col in self.cols.iter_mut().take(columns - 1) {
                col.lines_to_print = col.lines_stored;
            }
            let last = columns - 1;
            if self.cfg.balance_columns {
                self.cols[last].lines_to_print = self.cols[last].lines_stored;
            } else if self.cols[last].status == Status::Open {
                self.cols[last].lines_to_print = self.cfg.lines_per_body;
            } else {
                self.cols[last].lines_to_print = 0;
            }
        } else {
            let body = self.cfg.lines_per_body;
            for col in self.cols.iter_mut() {
                col.lines_to_print = if col.status == Status::Open { body } else { 0 };
            }
        }
        Ok(())
    }

    /// pr.c:1737-1740 `init_funcs` (the start_position chain and which
    /// columns store their lines).
    fn init_funcs(&mut self) {
        let cfg = &self.cfg;
        let mut h = cfg.chars_per_margin;
        let mut h_next = if !cfg.truncate_lines {
            ANYWHERE
        } else if cfg.parallel_files && cfg.numbered_lines {
            h + cfg.chars_per_column + cfg.number_width
        } else {
            h + cfg.chars_per_column
        };
        // The first column's start_position includes the separator slot so
        // one padding form serves every column.
        h += cfg.col_sep_length;
        let columns = cfg.columns as usize;
        for i in 1..columns {
            let col = &mut self.cols[i - 1];
            col.store = cfg.storing_columns;
            col.numbered = cfg.numbered_lines && (!cfg.parallel_files || i == 1);
            col.start_position = h;
            if !cfg.truncate_lines {
                h = ANYWHERE;
                h_next = ANYWHERE;
            } else {
                h = h_next + cfg.col_sep_length;
                h_next = h + cfg.chars_per_column;
            }
        }
        let last = columns - 1;
        let balanced = cfg.storing_columns && cfg.balance_columns;
        let col = &mut self.cols[last];
        col.store = balanced;
        col.numbered = cfg.numbered_lines && (!cfg.parallel_files || columns == 1);
        col.start_position = h;
    }

    // ---- status helpers ------------------------------------------------

    fn cols_ready_to_print(&self) -> usize {
        let mut n = 0usize;
        for col in &self.cols {
            let stored = self.cfg.storing_columns && col.lines_stored > 0 && col.lines_to_print > 0;
            if col.status == Status::Open || col.status == Status::FfFound || stored {
                n += 1;
            }
        }
        n
    }

    /// pr.c:1513-1550 `close_file`.
    fn close_file(&mut self, c: usize) -> Result<(), Abort> {
        if self.cols[c].status == Status::Closed {
            return Ok(());
        }
        let read_errno = self.cols[c].stream.as_ref().and_then(|s| s.borrow().error);
        if let Some(errno) = read_errno {
            // pr.c: ferror() -> error(EXIT_FAILURE, err, name).
            let body = open_failure_body(self.cols[c].name.clone(), errno);
            self.diag(&body)?;
            self.failed_opens = true;
            return Err(Abort);
        }
        if !self.cfg.parallel_files {
            for col in self.cols.iter_mut() {
                col.status = Status::Closed;
                if col.lines_stored == 0 {
                    col.lines_to_print = 0;
                }
            }
        } else {
            self.cols[c].status = Status::Closed;
            self.cols[c].lines_to_print = 0;
        }
        self.files_ready_to_read -= 1;
        Ok(())
    }

    /// pr.c:1558-1577 `hold_file`.
    fn hold_file(&mut self, c: usize) {
        if !self.cfg.parallel_files {
            let storing = self.cfg.storing_columns;
            for col in self.cols.iter_mut() {
                col.status = if storing {
                    Status::FfFound
                } else {
                    Status::OnHold
                };
            }
        } else {
            self.cols[c].status = Status::OnHold;
        }
        self.cols[c].lines_to_print = 0;
        self.files_ready_to_read -= 1;
    }

    /// pr.c:1582-1603 `reset_status`.
    fn reset_status(&mut self) {
        let mut reopened = 0i64;
        for col in self.cols.iter_mut() {
            if col.status == Status::OnHold {
                col.status = Status::Open;
                reopened += 1;
            }
        }
        self.files_ready_to_read += reopened;
        if self.cfg.storing_columns {
            self.files_ready_to_read = if self.cols[0].status == Status::Closed {
                0
            } else {
                1
            };
        }
    }

    // ---- character conversion -----------------------------------------

    /// pr.c:2636-2729 `char_to_clump`: convert one input byte into its output
    /// clump, advancing `input_position` by the clump's width.
    fn char_to_clump(&mut self, c: u8) -> Vec<u8> {
        let cfg = &self.cfg;
        let mut chars_per_c = 8i64;
        if c == cfg.input_tab_char {
            chars_per_c = cfg.chars_per_input_tab;
        }
        let (width, clump): (i64, Vec<u8>) = if c == cfg.input_tab_char || c == b'\t' {
            let width = tab_width(chars_per_c, self.input_position);
            if cfg.untabify_input {
                (width, vec![b' '; width.max(0) as usize])
            } else {
                (width, vec![c])
            }
        } else if !isprint(c) {
            if cfg.use_esc_sequence {
                (4, format!("\\{c:03o}").into_bytes())
            } else if cfg.use_cntrl_prefix {
                if c < 0o200 {
                    (2, vec![b'^', c ^ 0o100])
                } else {
                    (4, format!("\\{c:03o}").into_bytes())
                }
            } else if c == b'\x08' {
                (-1, vec![c])
            } else {
                (0, vec![c])
            }
        } else {
            (1, vec![c])
        };
        // Too many backspaces must rest at position 0, never negative.
        if width < 0 && self.input_position == 0 {
            return Vec::new();
        }
        if width < 0 && self.input_position <= -width {
            self.input_position = 0;
        } else {
            self.input_position += width;
        }
        clump
    }

    // ---- output primitives ---------------------------------------------

    /// pr.c:2074-2087 `pad_across_to`.
    fn pad_across_to(&mut self, position: i64) -> Result<(), Abort> {
        if self.cfg.tabify_output {
            self.spaces_not_printed = position - self.output_position;
        } else {
            let mut h = self.output_position;
            while h + 1 <= position {
                self.out.write_all(b" ")?;
                h += 1;
            }
            self.output_position = position;
        }
        Ok(())
    }

    /// pr.c:2211-2229 `print_white_space`.
    fn print_white_space(&mut self) -> Result<(), Abort> {
        let mut h_old = self.output_position;
        let goal = h_old + self.spaces_not_printed;
        while goal - h_old > 1 {
            let h_new = pos_after_tab(self.cfg.chars_per_output_tab, h_old);
            if h_new > goal {
                break;
            }
            self.out.write_all(&[self.cfg.output_tab_char])?;
            h_old = h_new;
        }
        while h_old + 1 <= goal {
            self.out.write_all(b" ")?;
            h_old += 1;
        }
        self.output_position = goal;
        self.spaces_not_printed = 0;
        Ok(())
    }

    /// pr.c:2236-2276 `print_sep_string`.
    fn print_sep_string(&mut self) -> Result<(), Abort> {
        if self.separators_not_printed <= 0 {
            if self.spaces_not_printed > 0 {
                self.print_white_space()?;
            }
            return Ok(());
        }
        while self.separators_not_printed > 0 {
            let sep = self.cfg.col_sep_string.clone();
            for &s in &sep {
                if s == b' ' {
                    self.spaces_not_printed += 1;
                } else {
                    if self.spaces_not_printed > 0 {
                        self.print_white_space()?;
                    }
                    self.out.write_all(&[s])?;
                    self.output_position += 1;
                }
            }
            if self.spaces_not_printed > 0 {
                self.print_white_space()?;
            }
            self.separators_not_printed -= 1;
        }
        Ok(())
    }

    /// pr.c:2297-2320 `print_char`: tabifying mode defers spaces and tracks
    /// the logical column.
    fn print_char(&mut self, c: u8) -> Result<(), Abort> {
        if self.cfg.tabify_output {
            if c == b' ' {
                self.spaces_not_printed += 1;
                return Ok(());
            } else if self.spaces_not_printed > 0 {
                self.print_white_space()?;
            }
            // Nonprintables have width 0, except '\b'.
            if !isprint(c) {
                if c == b'\x08' {
                    self.output_position -= 1;
                }
            } else {
                self.output_position += 1;
            }
        }
        self.out.write_all(&[c])?;
        Ok(())
    }

    /// pr.c:2016-2025 `store_char`.
    fn store_char(&mut self, c: u8) {
        self.buff.push(c);
    }

    /// pr.c:2281-2286 `print_clump`.
    fn print_clump(&mut self, store: bool, clump: &[u8]) -> Result<(), Abort> {
        for &c in clump {
            if store {
                self.store_char(c);
            } else {
                self.print_char(c)?;
            }
        }
        Ok(())
    }

    // ---- header / page breaks ------------------------------------------

    /// pr.c:2371-2402 `print_header`.
    ///
    /// The margin appears TWICE: once tabified before the two blank lines
    /// (`pad_across_to` + `print_white_space`, pr.c:2379-2381) and once as
    /// the `%*s` literal in the printf format (pr.c:2395-2398), which is
    /// plain spaces.
    fn print_header(&mut self) -> Result<(), Abort> {
        self.output_position = 0;
        self.pad_across_to(self.cfg.chars_per_margin)?;
        self.print_white_space()?;

        let page_text = format!("Page {}", self.page_number);
        let available = std::cmp::max(
            0,
            self.header_width_available - display_width(page_text.as_bytes()) as i64,
        );
        let lhs = available >> 1;
        let rhs = available - lhs;
        // `printf ("%*s", w, "")` prints max(w, 0) spaces plus nothing, so a
        // zero-or-negative width still yields the one literal space the
        // format string carries between the conversions.
        let lhs = std::cmp::max(1, lhs) as usize;
        let rhs = std::cmp::max(1, rhs) as usize;

        let date = std::mem::take(&mut self.date_text);
        let file = std::mem::take(&mut self.file_text);
        self.out.write_all(b"\n\n")?;
        for _ in 0..self.cfg.chars_per_margin.max(0) {
            self.out.write_all(b" ")?;
        }
        self.out.write_all(&date)?;
        for _ in 0..lhs {
            self.out.write_all(b" ")?;
        }
        self.out.write_all(&file)?;
        for _ in 0..rhs {
            self.out.write_all(b" ")?;
        }
        self.out.write_all(page_text.as_bytes())?;
        self.out.write_all(b"\n\n\n")?;
        self.file_text = file;
        self.date_text = date;
        self.print_a_header = false;
        self.output_position = 0;
        Ok(())
    }

    /// pr.c:2094-2102 `pad_down`.
    fn pad_down(&mut self, lines: i64) -> Result<(), Abort> {
        if self.cfg.use_form_feed {
            self.out.write_all(b"\x0c")?;
        } else {
            for _ in 0..lines {
                self.out.write_all(b"\n")?;
            }
        }
        Ok(())
    }

    // ---- reading -------------------------------------------------------

    fn getc(&mut self, c: usize) -> Option<u8> {
        let stream = self.cols[c].stream.clone()?;
        let byte = stream.borrow_mut().getc();
        byte
    }

    fn ungetc(&mut self, c: usize, byte: u8) {
        if let Some(stream) = self.cols[c].stream.clone() {
            stream.borrow_mut().ungetc(byte);
        }
    }

    /// pr.c:2144-2203 `skip_read`.
    fn skip_read(&mut self, c: usize, column_number: usize) -> Result<(), Abort> {
        let mut ch = self.getc(c);
        if ch == Some(b'\x0c') && self.cols[c].full_page_printed {
            // A FF coinciding with a previous full_page_printed: drop it so
            // no extra empty page appears.
            ch = self.getc(c);
            if ch == Some(b'\n') {
                ch = self.getc(c);
            }
        }
        self.cols[c].full_page_printed = false;
        let mut single_ff = false;
        if ch == Some(b'\x0c') {
            single_ff = true;
        }
        if self.last_line {
            self.cols[c].full_page_printed = true;
        }
        while ch != Some(b'\n') {
            match ch {
                Some(b'\x0c') => {
                    if self.last_line {
                        if !self.cfg.parallel_files {
                            for col in self.cols.iter_mut() {
                                col.full_page_printed = false;
                            }
                        } else {
                            self.cols[c].full_page_printed = false;
                        }
                    }
                    let next = self.getc(c);
                    if next != Some(b'\n') {
                        if let Some(b) = next {
                            self.ungetc(c, b);
                        }
                    }
                    self.hold_file(c);
                    break;
                }
                None => {
                    self.close_file(c)?;
                    break;
                }
                _ => {}
            }
            ch = self.getc(c);
        }
        if self.cfg.skip_count && (!self.cfg.parallel_files || column_number == 1) && !single_ff {
            self.line_count += 1;
        }
        Ok(())
    }

    /// pr.c:2325-2364 `skip_to_page`.
    fn skip_to_page(&mut self, page: u64) -> Result<bool, Abort> {
        for n in 1..page {
            for _ in 1..self.cfg.lines_per_body {
                let columns = self.cols.len();
                for j in 0..columns {
                    if self.cols[j].status == Status::Open {
                        self.skip_read(j, j + 1)?;
                    }
                }
            }
            self.last_line = true;
            let columns = self.cols.len();
            for j in 0..columns {
                if self.cols[j].status == Status::Open {
                    self.skip_read(j, j + 1)?;
                }
            }
            if self.cfg.storing_columns {
                for col in self.cols.iter_mut() {
                    if col.status != Status::Closed {
                        col.status = Status::OnHold;
                    }
                }
            }
            self.reset_status();
            self.last_line = false;
            if self.files_ready_to_read < 1 {
                // The catalog text is `command.pr.error.page_exceeds` and
                // already carries the `pr: ` prefix (the 1.x body printed it
                // inline), so it goes out verbatim.
                let body = format!("pr: starting page number {page} exceeds page count {n}");
                self.diag_ready(body.as_bytes())?;
                break;
            }
        }
        Ok(self.files_ready_to_read > 0)
    }

    /// pr.c:2104-2132 `read_rest_of_line`.
    fn read_rest_of_line(&mut self, c: usize) -> Result<(), Abort> {
        loop {
            match self.getc(c) {
                None => return self.close_file(c),
                Some(b'\n') => return Ok(()),
                Some(b'\x0c') => {
                    let next = self.getc(c);
                    if next != Some(b'\n') {
                        if let Some(b) = next {
                            self.ungetc(c, b);
                        }
                    }
                    if self.cfg.keep_ff {
                        self.print_a_ff = true;
                    }
                    self.hold_file(c);
                    return Ok(());
                }
                Some(_) => {}
            }
        }
    }

    /// pr.c:2027-2069 `add_line_number`.
    fn add_line_number(&mut self, c: usize) -> Result<(), Abort> {
        let chars_per_number = self.cfg.chars_per_number;
        let text = format!(
            "{:>width$}",
            self.line_number,
            width = chars_per_number as usize
        );
        self.line_number += 1;
        // "Cutting off the higher-order digits is more informative than
        // lower-order cut off": keep the trailing DIGITS bytes.
        let bytes: Vec<u8> = if text.len() > chars_per_number as usize {
            text.bytes()
                .skip(text.len() - chars_per_number as usize)
                .collect()
        } else {
            text.into_bytes()
        };
        let store = self.cols[c].store;
        for b in bytes {
            if store {
                self.store_char(b);
            } else {
                self.print_char(b)?;
            }
        }
        if self.cfg.columns > 1 {
            // Tabification is assumed for multiple columns, also for the
            // number separator.
            if self.cfg.number_separator == b'\t' {
                let pad = self.cfg.number_width - chars_per_number;
                for _ in 0..pad {
                    if store {
                        self.store_char(b' ');
                    } else {
                        self.print_char(b' ')?;
                    }
                }
            } else {
                let sep = self.cfg.number_separator;
                if store {
                    self.store_char(sep);
                } else {
                    self.print_char(sep)?;
                }
            }
        } else {
            let sep = self.cfg.number_separator;
            if store {
                self.store_char(sep);
            } else {
                self.print_char(sep)?;
                if sep == b'\t' {
                    // POSIX: a single-column TAB separator keeps its tab
                    // width at the current output position.
                    self.output_position =
                        pos_after_tab(self.cfg.chars_per_output_tab, self.output_position);
                }
            }
        }
        if self.cfg.truncate_lines && !self.cfg.parallel_files {
            self.input_position += self.cfg.number_width;
        }
        Ok(())
    }

    /// pr.c:1744-1759 `align_column`.
    fn align_column(&mut self, c: usize) -> Result<(), Abort> {
        self.padding_not_printed = self.cols[c].start_position;
        if self.cfg.col_sep_length < self.padding_not_printed {
            self.pad_across_to(self.padding_not_printed - self.cfg.col_sep_length)?;
            self.padding_not_printed = ANYWHERE;
        }
        if self.cfg.use_col_separator {
            self.print_sep_string()?;
        }
        if self.cols[c].numbered {
            self.add_line_number(c)?;
        }
        Ok(())
    }

    /// pr.c:2425-2548 `read_line`. Returns false when the line was truncated
    /// before its end, so the caller must read the rest.
    fn read_line(&mut self, c: usize) -> Result<bool, Abort> {
        let mut ch = self.getc(c);
        let mut last_input_position = self.input_position;
        if ch == Some(b'\x0c') && self.cols[c].full_page_printed {
            ch = self.getc(c);
            if ch == Some(b'\n') {
                ch = self.getc(c);
            }
        }
        self.cols[c].full_page_printed = false;

        let mut clump: Vec<u8>;
        match ch {
            Some(b'\x0c') => {
                let next = self.getc(c);
                if next != Some(b'\n') {
                    if let Some(b) = next {
                        self.ungetc(c, b);
                    }
                }
                self.ff_only = true;
                if self.print_a_header && !self.cfg.storing_columns {
                    self.pad_vertically = true;
                    self.print_header()?;
                } else if self.cfg.keep_ff {
                    self.print_a_ff = true;
                }
                self.hold_file(c);
                return Ok(true);
            }
            None => {
                self.close_file(c)?;
                return Ok(true);
            }
            Some(b'\n') => clump = Vec::new(),
            Some(b) => clump = self.char_to_clump(b),
        }

        if self.cfg.truncate_lines && self.input_position > self.cfg.chars_per_column {
            self.input_position = last_input_position;
            return Ok(false);
        }

        let store = self.cols[c].store;
        if !store {
            self.pad_vertically = true;
            if self.print_a_header && !self.cfg.storing_columns {
                self.print_header()?;
            }
            if self.cfg.parallel_files && self.align_empty_cols {
                // Align the empty columns at the start of the line.
                let k = self.separators_not_printed;
                self.separators_not_printed = 0;
                for q in 0..k.max(0) as usize {
                    self.align_column(q)?;
                    self.separators_not_printed += 1;
                }
                self.padding_not_printed = self.cols[c].start_position;
                if self.cfg.truncate_lines {
                    self.spaces_not_printed = self.cfg.chars_per_column;
                } else {
                    self.spaces_not_printed = 0;
                }
                self.align_empty_cols = false;
            }
            if self.cfg.col_sep_length < self.padding_not_printed {
                self.pad_across_to(self.padding_not_printed - self.cfg.col_sep_length)?;
                self.padding_not_printed = ANYWHERE;
            }
            if self.cfg.use_col_separator {
                self.print_sep_string()?;
            }
        }

        if self.cols[c].numbered {
            self.add_line_number(c)?;
        }

        self.empty_line = false;
        if ch == Some(b'\n') {
            return Ok(true);
        }

        self.print_clump(store, &clump)?;

        loop {
            match self.getc(c) {
                Some(b'\n') => return Ok(true),
                Some(b'\x0c') => {
                    let after = self.getc(c);
                    if after != Some(b'\n') {
                        if let Some(b) = after {
                            self.ungetc(c, b);
                        }
                    }
                    if self.cfg.keep_ff {
                        self.print_a_ff = true;
                    }
                    self.hold_file(c);
                    return Ok(true);
                }
                None => {
                    self.close_file(c)?;
                    return Ok(true);
                }
                Some(b) => {
                    last_input_position = self.input_position;
                    clump = self.char_to_clump(b);
                }
            }
            if self.cfg.truncate_lines && self.input_position > self.cfg.chars_per_column {
                self.input_position = last_input_position;
                return Ok(false);
            }
            self.print_clump(store, &clump)?;
        }
    }

    /// pr.c:2564-2622 `print_stored`.
    fn print_stored(&mut self, c: usize) -> Result<bool, Abort> {
        let line = self.cols[c].current_line;
        self.cols[c].current_line += 1;
        let first = self.line_vector[line];
        let last = self.line_vector[line + 1];

        self.pad_vertically = true;
        if self.print_a_header {
            self.print_header()?;
        }

        if self.cols[c].status == Status::FfFound {
            let first_lines_to_print = self.cols[0].lines_to_print;
            for col in self.cols.iter_mut() {
                col.status = Status::OnHold;
            }
            if first_lines_to_print <= 0 {
                if !self.cfg.extremities {
                    self.pad_vertically = false;
                }
                return Ok(true);
            }
        }

        if self.cfg.col_sep_length < self.padding_not_printed {
            self.pad_across_to(self.padding_not_printed - self.cfg.col_sep_length)?;
            self.padding_not_printed = ANYWHERE;
        }
        if self.cfg.use_col_separator {
            self.print_sep_string()?;
        }

        let text: Vec<u8> = self.buff[first..last].to_vec();
        for b in text {
            self.print_char(b)?;
        }

        if self.spaces_not_printed == 0 {
            let mut pos = self.cols[c].start_position + self.end_vector[line];
            if self.cols[c].start_position - self.cfg.col_sep_length == self.cfg.chars_per_margin {
                pos -= self.cfg.col_sep_length;
            }
            self.output_position = pos;
        }
        Ok(true)
    }

    /// pr.c:1931-1992 `store_columns`.
    fn store_columns(&mut self) -> Result<(), Abort> {
        self.buff.clear();
        let mut buff_start = 0usize;
        let mut line = 0usize;
        let columns = self.cfg.columns as usize;
        let last_col = if self.cfg.balance_columns {
            columns
        } else {
            columns - 1
        };
        for i in 0..last_col {
            self.cols[i].lines_stored = 0;
        }
        let cap = (self.cfg.lines_per_body.max(0) as usize)
            .saturating_mul(columns)
            .saturating_add(1);
        if self.line_vector.len() < cap.max(1) {
            self.line_vector.resize(cap.max(1), 0);
            self.end_vector.resize(cap.max(1), 0);
        }

        let mut i = 0usize;
        while i < last_col && self.files_ready_to_read > 0 {
            self.cols[i].current_line = line;
            let mut j = self.cfg.lines_per_body;
            while j > 0 && self.files_ready_to_read > 0 {
                if self.cols[i].status == Status::Open {
                    self.input_position = 0;
                    let full = self.read_line(i)?;
                    if !full {
                        self.read_rest_of_line(i)?;
                    }
                    if self.cols[i].status == Status::Open || buff_start != self.buff.len() {
                        self.cols[i].lines_stored += 1;
                        self.line_vector[line] = buff_start;
                        self.end_vector[line] = self.input_position;
                        line += 1;
                        buff_start = self.buff.len();
                    }
                }
                j -= 1;
            }
            i += 1;
        }
        // Keep track of the location of the last char in buff.
        if line < self.line_vector.len() {
            self.line_vector[line] = buff_start;
        }
        if self.cfg.balance_columns {
            self.balance(line);
        }
        Ok(())
    }

    /// pr.c:1994-2012 `balance`.
    fn balance(&mut self, total_stored: usize) {
        let columns = self.cfg.columns as usize;
        let mut first_line = 0usize;
        for i in 1..=columns {
            let mut lines = total_stored / columns;
            if i <= total_stored % columns {
                lines += 1;
            }
            self.cols[i - 1].lines_stored = lines as i64;
            self.cols[i - 1].current_line = first_line;
            first_line += lines;
        }
    }

    // ---- pages ---------------------------------------------------------

    /// pr.c:1772-1892 `print_page`.
    fn print_page(&mut self) -> Result<bool, Abort> {
        self.init_page()?;
        if self.cols_ready_to_print() == 0 {
            return Ok(false);
        }
        if self.cfg.extremities {
            self.print_a_header = true;
        }
        self.pad_vertically = false;
        let mut pv = false;
        let mut lines_left_on_page = self.cfg.lines_per_body;
        if self.cfg.double_space {
            lines_left_on_page *= 2;
        }
        while lines_left_on_page > 0 && self.cols_ready_to_print() > 0 {
            self.output_position = 0;
            self.spaces_not_printed = 0;
            self.separators_not_printed = 0;
            self.pad_vertically = false;
            self.align_empty_cols = false;
            self.empty_line = true;

            let columns = self.cfg.columns as usize;
            for j in 0..columns {
                self.input_position = 0;
                if self.cols[j].lines_to_print > 0 || self.cols[j].status == Status::FfFound {
                    self.ff_only = false;
                    self.padding_not_printed = self.cols[j].start_position;
                    let store = self.cols[j].store;
                    let full = if store {
                        self.print_stored(j)?
                    } else {
                        self.read_line(j)?
                    };
                    if !full {
                        self.read_rest_of_line(j)?;
                    }
                    pv |= self.pad_vertically;
                    self.cols[j].lines_to_print -= 1;
                    if self.cols[j].lines_to_print <= 0 && self.cols_ready_to_print() == 0 {
                        break;
                    }
                    if self.cfg.parallel_files && self.cols[j].status != Status::Open {
                        if self.empty_line {
                            self.align_empty_cols = true;
                        } else if self.cols[j].status == Status::Closed
                            || (self.cols[j].status == Status::OnHold && self.ff_only)
                        {
                            self.align_column(j)?;
                        }
                    }
                } else if self.cfg.parallel_files {
                    if self.empty_line {
                        self.align_empty_cols = true;
                    } else {
                        self.align_column(j)?;
                    }
                }
                if self.cfg.use_col_separator {
                    self.separators_not_printed += 1;
                }
            }

            if self.pad_vertically {
                self.out.write_all(b"\n")?;
                lines_left_on_page -= 1;
            }
            if self.cols_ready_to_print() == 0 && !self.cfg.extremities {
                break;
            }
            if self.cfg.double_space && pv {
                self.out.write_all(b"\n")?;
                lines_left_on_page -= 1;
            }
        }

        if lines_left_on_page == 0 {
            for col in self.cols.iter_mut() {
                if col.status == Status::Open {
                    col.full_page_printed = true;
                }
            }
        }
        self.pad_vertically = pv;
        if self.pad_vertically && self.cfg.extremities {
            self.pad_down(lines_left_on_page + LINES_PER_FOOTER)?;
        } else if self.cfg.keep_ff && self.print_a_ff {
            self.out.write_all(b"\x0c")?;
            self.print_a_ff = false;
        }

        self.page_number += 1;
        if self.cfg.last_page_number < self.page_number {
            return Ok(false);
        }
        self.reset_status();
        Ok(true)
    }

    /// pr.c:1614-1638 `print_files`.
    fn print_files(&mut self, files: &[Operand]) -> Result<(), Abort> {
        if let Err(body) = self.init_parameters(files.len()) {
            // init_parameters' only failure is the pre-prefixed page-width
            // text, so it is written verbatim (see diag_ready).
            self.diag_ready(body.as_bytes())?;
            self.failed_opens = true;
            return Ok(());
        }
        if !self.init_fps(files) {
            return Ok(());
        }
        if self.cfg.first_page_number > 1 {
            let page = self.cfg.first_page_number;
            if !self.skip_to_page(page)? {
                return Ok(());
            }
            self.page_number = page;
        } else {
            self.page_number = 1;
        }
        self.init_funcs();
        self.line_number = self.line_count;
        while self.print_page()? {}
        Ok(())
    }

    /// pr.c:1466-1506 `init_fps`: build the column vector and open the
    /// streams (one per file with -m, one shared stream otherwise).
    fn init_fps(&mut self, files: &[Operand]) -> bool {
        self.total_files = 0;
        if self.cfg.parallel_files {
            // Each surviving file becomes its own column; a failed open
            // removes that column entirely (pr.c:1490-1499).
            let mut opened: Vec<Col<'s>> = Vec::new();
            for op in files {
                match self.open_col(op) {
                    Ok(mut col) => {
                        col.status = Status::Open;
                        opened.push(col);
                        self.total_files += 1;
                    }
                    Err(errno) => {
                        self.failed_opens = true;
                        if !self.cfg.ignore_failed_opens {
                            let body = open_failure_body(op.name.clone(), errno);
                            let _ = self.diag(&body);
                        }
                    }
                }
            }
            if opened.is_empty() {
                return false;
            }
            self.cfg.columns = opened.len() as i64;
            self.cols = opened;
            self.init_header(b"", None);
            self.files_ready_to_read = self.total_files;
            return true;
        }

        let mut first = Col::new();
        if let Some(op) = files.first() {
            match self.open_col(op) {
                Ok(mut col) => {
                    col.status = Status::Open;
                    col.full_page_printed = false;
                    col.lines_stored = 0;
                    self.total_files += 1;
                    self.init_header(&op.name, op.mtime());
                    first = col;
                }
                Err(errno) => {
                    self.failed_opens = true;
                    if !self.cfg.ignore_failed_opens {
                        let body = open_failure_body(op.name.clone(), errno);
                        let _ = self.diag(&body);
                    }
                    return false;
                }
            }
        } else {
            // No operand: standard input is the column's stream.
            first.name = b"standard input".to_vec();
            first.stream = self.stdin.clone();
            first.status = Status::Open;
            self.total_files += 1;
            self.init_header(b"", None);
        }
        first.lines_stored = 0;
        let shared = first.stream.clone();
        self.cols = vec![first];
        for _ in 1..self.cfg.columns.max(1) as usize {
            let mut col = Col::new();
            col.status = Status::Open;
            col.stream = shared.clone();
            col.lines_stored = 0;
            col.full_page_printed = false;
            self.cols.push(col);
        }
        self.files_ready_to_read = self.total_files;
        true
    }

    /// Open one operand into a fresh column. A `-` operand (no path) shares
    /// the injected stdin, which every column then sees through one FILE*.
    fn open_col(&self, op: &Operand) -> Result<Col<'s>, u8> {
        let mut col = Col::new();
        col.name = op.name.clone();
        match &op.path {
            Some(_) => {
                let reader = open_operand(op)?;
                col.stream = Some(Rc::new(RefCell::new(Stream::new(reader))));
            }
            None => col.stream = self.stdin.clone(),
        }
        Ok(col)
    }
}

/// One FILE operand: the bytes the user wrote plus its resolved path. `None`
/// path is "-", which names the injected stdin.
struct Operand {
    name: Vec<u8>,
    path: Option<PathBuf>,
}

impl Operand {
    /// The header date source: the file's mtime, or "now" for stdin (pr.c's
    /// `init_header("", -1)`).
    fn mtime(&self) -> Option<std::time::SystemTime> {
        let p = self.path.as_ref()?;
        std::fs::metadata(p).ok().and_then(|m| m.modified().ok())
    }
}

/// Open one operand the way pr.c's fopen does, mapping the Win32 failure to
/// the errno GNU's fopen/read split would report.
fn open_operand(op: &Operand) -> Result<Box<dyn Read + 'static>, u8> {
    let path = match &op.path {
        Some(p) => p,
        None => return Err(9), // "-" is wired by the caller
    };
    match std::fs::File::open(path) {
        Ok(f) => Ok(Box::new(f)),
        Err(e) => Err(posix_errno(&op.name, &e, path)),
    }
}

/// Recover the errno GNU reports for this operand. GNU's fopen on a
/// directory SUCCEEDS and the first read is EISDIR, which is why `pr dir`
/// prints "Is a directory" and no output; an empty name is ENOENT; an
/// invalid name is ENOENT because open(2) never accepts it.
fn posix_errno(name: &[u8], e: &std::io::Error, path: &std::path::Path) -> u8 {
    if name.is_empty() {
        return 2; // ENOENT
    }
    // The directory test comes FIRST: Windows refuses to open a directory with
    // access-denied (or path-not-found for a drive root), but GNU's fopen on a
    // directory SUCCEEDS and the first read is what reports EISDIR.
    let is_dir = std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
        || path.to_string_lossy().ends_with(['/', '\\']);
    if is_dir {
        return 21;
    }
    match e.kind() {
        std::io::ErrorKind::PermissionDenied => 13, // EACCES
        std::io::ErrorKind::NotFound => 2,          // ENOENT
        std::io::ErrorKind::InvalidInput => 2,      // ENOENT: open(2) rejects it
        _ => 2,
    }
}

fn errno_reason(errno: u8) -> &'static str {
    match errno {
        2 => "No such file or directory",
        9 => "Bad file descriptor",
        13 => "Permission denied",
        21 => "Is a directory",
        _ => "Invalid argument",
    }
}

/// GNU's `<quotef(name)>: <reason>` body for an open/read failure.
fn open_failure_body(name: Vec<u8>, errno: u8) -> Vec<u8> {
    let text = String::from_utf8_lossy(&name).into_owned();
    format!("{}: {}", fsutil::quotef(&text), errno_reason(errno)).into_bytes()
}

/// GNU's C-locale `isprint`.
fn isprint(c: u8) -> bool {
    (0x20..0x7f).contains(&c)
}

/// `mbswidth` for the header budget. The corpus is fixed-width ASCII, so the
/// byte count is the column count; a byte above 0x7F inside `-h`/`-D` is one
/// column, the documented approximation (GNU measures with mbrtowc).
fn display_width(s: &[u8]) -> usize {
    s.len()
}

fn tab_width(c: i64, h: i64) -> i64 {
    c - (h % c)
}

fn pos_after_tab(c: i64, h: i64) -> i64 {
    h + tab_width(c, h)
}

// ---------------------------------------------------------------- entry point

pub fn pr_cmd(args: &[OsString], io: &mut Io<'_>, ctx: &Ctx) -> CmdResult {
    let parsed = match parse(args, io, ctx) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    let (cfg, file_args) = match parsed {
        Parsed::Help => {
            write!(
                io.stdout,
                "{}{}",
                PR_HELP_BODY,
                gnuhelp::footer("pr", "pr invocation")
            )?;
            return Ok(0);
        }
        Parsed::Version => {
            write!(
                io.stdout,
                "{}",
                gnuhelp::coreutils_version("pr", "Pete TerMaat and Roland Huebner")
            )?;
            return Ok(0);
        }
        Parsed::Run(cfg, files) => (cfg, files),
    };

    let operands: Vec<Operand> = file_args
        .iter()
        .map(|f| {
            let name = f.to_string_lossy().into_owned().into_bytes();
            let text = String::from_utf8_lossy(&name).into_owned();
            let path = if text == "-" {
                None
            } else {
                Some(fsutil::resolve(ctx, &text))
            };
            Operand { name, path }
        })
        .collect();

    // The injected stdin is shared by every "-" operand (GNU's shared FILE*)
    // and by the no-operand form.
    let stdin_stream: Rc<RefCell<Stream<'_>>> = Rc::new(RefCell::new(Stream::new(Box::new(
        StdinRef(&mut *io.stdin),
    ))));

    let mut run = |cfg: Config, files: &[Operand]| -> Result<bool, Abort> {
        let mut pr = Pr::new(cfg, io.stdout, io.stderr, ctx);
        pr.stdin = Some(stdin_stream.clone());
        if pr.cfg.parallel_files {
            // -m: every operand is a column in one print_files run.
            pr.print_files(files)?;
        } else if files.is_empty() {
            // No operand: standard input, exactly pr.c's print_files(0, ..).
            pr.print_files(&[])?;
        } else {
            // Without -m pr.c calls print_files(1, &file_names[i]) per file,
            // so each gets its own header, Page 1, and +PAGE selection.
            for one in files {
                pr.print_files(std::slice::from_ref(one))?;
            }
        }
        Ok(pr.failed_opens)
    };

    let failed = match run(cfg, &operands) {
        Ok(f) => f,
        Err(Abort) => return Ok(1),
    };
    Ok(if failed { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn setup(tag: &str) -> ScratchCtx {
        let sc = ScratchCtx::new(tag);
        std::fs::write(sc.path("f3"), "alpha\nbeta\ngamma\n").unwrap();
        std::fs::write(sc.path("f8"), "a\nb\nc\nd\ne\nf\ng\nh\n").unwrap();
        std::fs::write(sc.path("fl"), "aaaaaaaaaa\nbbbbbbbbbb\n").unwrap();
        std::fs::write(sc.path("fe"), "").unwrap();
        sc
    }

    fn run_sc(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = pr_cmd(&owned, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    fn run(args: &[&str], stdin: &str) -> (u32, String, String) {
        let sc = setup("pr");
        run_sc(&sc, args, stdin)
    }

    /// The default page: 5 header lines (2 blank, the centred header, 2
    /// blank), the body, then pad_down to the page length and the 5-line
    /// trailer. `-D` is pinned, so the header is deterministic.
    #[test]
    fn default_page_shape() {
        let (rc, out, err) = run(&["-D", "X", "f3"], "");
        assert_eq!(rc, 0);
        assert_eq!(err, "");
        let lines: Vec<&str> = out.split('\n').collect();
        // 66-line page: the trailing split leaves one empty element.
        assert_eq!(lines.len(), 67, "page length");
        assert_eq!(lines[0], "");
        assert_eq!(lines[1], "");
        assert_eq!(
            lines[2],
            "X                               f3                                Page 1"
        );
        assert_eq!(&lines[3..5], &["", ""]);
        assert_eq!(&lines[5..8], &["alpha", "beta", "gamma"]);
        // The body is 56 lines, so everything after the 3 content lines up to
        // the header block is blank.
        for line in &lines[8..66] {
            assert_eq!(*line, "", "padding after the body");
        }
    }

    /// A 66-line page ends WITHOUT a form feed under the default (GNU pads
    /// with newlines); the header block plus the 5-line trailer account for
    /// the 66th..66th lines exactly.
    #[test]
    fn default_page_has_no_form_feed() {
        let (_, out, _) = run(&["-D", "X", "f3"], "");
        assert!(!out.contains('\u{0c}'), "-F/-f is what selects a form feed");
    }

    /// -F replaces the whole newline padding of the page end with one form
    /// feed (pad_down), so the body runs straight into it.
    #[test]
    fn form_feed_page_break() {
        let (rc, out, _) = run(&["-D", "X", "-F", "f3"], "");
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "\n\nX                               f3                                Page 1\n\n\nalpha\nbeta\ngamma\n\u{0c}"
        );
    }

    /// -t drops the header block and the trailer entirely: the body is the
    /// whole output.
    #[test]
    fn omit_header_prints_body_only() {
        let (rc, out, _) = run(&["-D", "X", "-t", "f3"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "alpha\nbeta\ngamma\n");
    }

    /// -w/-COLUMN: two columns of a 72-wide page are 35 chars each plus the
    /// one-space separator, padded with a TAB where it lands on a tab stop.
    #[test]
    fn column_layout_two_columns() {
        let (rc, out, _) = run(&["-D", "X", "-t", "-2", "f8"], "");
        assert_eq!(rc, 0);
        assert_eq!(
            out,
            "a\t\t\t\t    e\nb\t\t\t\t    f\nc\t\t\t\t    g\nd\t\t\t\t    h\n"
        );
    }

    /// -w sets the page width for multiple text-column output only; -W sets
    /// it always and truncates.
    #[test]
    fn width_and_truncation() {
        let (_, wide, _) = run(&["-D", "X", "-t", "-2", "-w", "10", "fl"], "");
        assert_eq!(wide, "aaaa bbbb\n");
        let (_, narrow, _) = run(&["-D", "X", "-t", "-W", "5", "fl"], "");
        assert_eq!(narrow, "aaaaa\nbbbbb\n");
    }

    /// -N starts the numbering at NUMBER; the default field is 5 digits plus
    /// the TAB separator.
    #[test]
    fn line_numbering() {
        let (_, out, _) = run(&["-D", "X", "-t", "-n", "f3"], "");
        assert_eq!(out, "    1\talpha\n    2\tbeta\n    3\tgamma\n");
        let (_, out, _) = run(&["-D", "X", "-t", "-n", "-N", "10", "f3"], "");
        assert_eq!(out, "   10\talpha\n   11\tbeta\n   12\tgamma\n");
    }

    /// -l PAGE_LENGTH: the body is length - 10 lines; a length at or below 10
    /// implies -t (pr.c init_parameters).
    #[test]
    fn page_length_and_implied_omit_header() {
        let (_, out, _) = run(&["-D", "X", "-l", "12", "f3"], "");
        assert_eq!(
            out,
            "\n\nX                               f3                                Page 1\n\n\nalpha\nbeta\n\n\n\n\n\n\n\nX                               f3                                Page 2\n\n\ngamma\n\n\n\n\n\n\n"
        );
        let (_, out, _) = run(&["-D", "X", "-l", "10", "f3"], "");
        assert_eq!(out, "alpha\nbeta\ngamma\n");
    }

    /// -h replaces the file name in the centred header; `-h ""` is a real
    /// empty header (pr.c keeps custom_header set even when empty).
    #[test]
    fn header_text() {
        let (_, out, _) = run(&["-D", "X", "-h", "HDR", "f3"], "");
        assert!(out
            .contains("X                               HDR                               Page 1"));
        let (_, out, _) = run(&["-D", "X", "-h", "", "f3"], "");
        assert!(out
            .contains("X                                                                 Page 1"));
    }

    /// -D "" is an empty format, not the default: only an UNSET -D takes the
    /// default (pr.c:1093 `if (! date_format)`).
    #[test]
    fn empty_date_format_is_not_default() {
        let (_, out, _) = run(&["-D", "", "f3"], "");
        let header = out.split('\n').nth(2).unwrap();
        assert_eq!(
            header,
            "                                f3                                Page 1"
        );
    }

    /// The file-open diagnostic: a missing operand is ENOENT (pr.c's fopen
    /// failure), reported once and leaving rc 1.
    #[test]
    fn missing_file_diagnostic() {
        let (rc, out, err) = run(&["-D", "X", "nosuch"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(err, "pr: nosuch: No such file or directory\n");
    }

    /// A directory operand is EISDIR at the read (GNU's fopen succeeds), so
    /// nothing is printed and the diagnostic is the directory class.
    #[test]
    fn directory_operand_diagnostic() {
        let sc = setup("pr-dir");
        std::fs::create_dir(sc.path("d")).unwrap();
        let (rc, out, err) = run_sc(&sc, &["-D", "X", "d"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(err, "pr: d: Is a directory\n");
    }

    /// -r suppresses the diagnostic but keeps the failed-open status.
    #[test]
    fn quiet_missing_file_keeps_status() {
        let (rc, out, err) = run(&["-D", "X", "-r", "nosuch"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(err, "");
    }

    /// `-l 0` / `-l abc` are the two xdectoint classes: a range error carries
    /// the reason, an unparseable number does not.
    #[test]
    fn invalid_page_length_diagnostics() {
        let (rc, _, err) = run(&["-l", "0", "f3"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "pr: '-l PAGE_LENGTH' invalid number of lines: '0': Numerical result out of range\n"
        );
        let (rc, _, err) = run(&["-l", "abc", "f3"], "");
        assert_eq!(rc, 1);
        assert_eq!(err, "pr: '-l PAGE_LENGTH' invalid number of lines: 'abc'\n");
    }

    #[test]
    fn conversion_labels_match_the_option() {
        for (arg, message) in [
            ("-oX", "'-o MARGIN' invalid line offset: 'X'"),
            ("-Nfoo", "'-N NUMBER' invalid starting line number: 'foo'"),
            ("--columns=x", "invalid number of columns: 'x'"),
            ("-0", "invalid number of columns: '0': Numerical result out of range"),
        ] {
            assert_eq!(run(&[arg], ""), (1, String::new(), format!("pr: {message}\n")));
        }
    }

    /// A page width that leaves no room for a column is fatal up front.
    #[test]
    fn page_width_too_narrow() {
        let (rc, out, err) = run(&["-D", "X", "-w", "2", "-2", "f8"], "");
        assert_eq!(rc, 1);
        assert_eq!(out, "");
        assert_eq!(err, "pr: page width too narrow\n");
    }

    /// The digit-accumulated -COLUMN grammar: `-3 -2` is 32 columns, not 2.
    #[test]
    fn digit_columns_accumulate() {
        let (_, out, _) = run(&["-D", "X", "-t", "-3", "-2", "f8"], "");
        assert_eq!(out, "a b c d e f g h\n");
    }

    /// -m conflicts with an explicit column count and with -a.
    #[test]
    fn merge_conflicts() {
        let (rc, _, err) = run(&["-m", "-2", "f3"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "pr: cannot specify number of columns when printing in parallel\nTry 'pr --help' for more information.\n"
        );
        let (rc, _, err) = run(&["-m", "-a", "f3"], "");
        assert_eq!(rc, 1);
        assert_eq!(
            err,
            "pr: cannot specify both printing across and printing in parallel\nTry 'pr --help' for more information.\n"
        );
    }

    /// Help and version are the probed GNU 9.4 text, byte for byte.
    #[test]
    fn help_and_version_surface() {
        let (rc, out, _) = run(&["--help"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("Usage: pr [OPTION]... [FILE]...\n"));
        assert!(out.ends_with("or available locally via: info '(coreutils) pr invocation'\n"));
        let (rc, out, _) = run(&["--version"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("pr (GNU coreutils) 9.4\n"));
        assert!(out.ends_with("Written by Pete TerMaat and Roland Huebner.\n"));
    }

    /// Stdin is the input for the no-operand form and for a "-" operand; two
    /// "-" operands share the one stream, as GNU's shared FILE* does.
    #[test]
    fn stdin_operand() {
        let (rc, out, _) = run(&["-D", "X", "-t"], "q\nr\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "q\nr\n");
        let (rc, out, _) = run(&["-D", "X", "-t", "-"], "q\nr\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "q\nr\n");
    }

    /// An input form feed ends the page under -t (which keeps the FF) and is
    /// dropped under -T.
    #[test]
    fn input_form_feed() {
        let (_, out, _) = run(&["-D", "X", "-t"], "a\n\u{0c}b\n");
        assert_eq!(out, "a\n\u{0c}b\n");
        let (_, out, _) = run(&["-D", "X", "-T"], "a\n\u{0c}b\n");
        assert_eq!(out, "a\nb\n");
    }

    /// An empty operand set with empty stdin prints nothing and succeeds.
    #[test]
    fn empty_stdin() {
        let (rc, out, err) = run(&["-D", "X", "-t"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "");
        assert_eq!(err, "");
    }

    /// An empty FILE prints nothing at all (not even a header), because no
    /// page ever gets something to print.
    #[test]
    fn empty_file() {
        let (rc, out, _) = run(&["-D", "X", "fe"], "");
        assert_eq!(rc, 0);
        assert_eq!(out, "");
    }
}
