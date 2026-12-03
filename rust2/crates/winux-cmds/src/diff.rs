//! `diff` — compare files line by line (#1488; GNU diffutils 3.10).
//!
//! Structure mirrors GNU `src/diff.c`:
//!
//! * [`diff_with_meta`] is `main`: a getopt loop ([`crate::gnu_getopt`])
//!   that validates every option value at its argv position with GNU's
//!   wording, then the post-processing of `main` (default style, context
//!   arithmetic, side-by-side columns, `switch_string`, ...).
//! * `Session::compare_files` is `compare_files`: stat/lstat, `-N`/`-P`,
//!   `DIR FILE` -> `DIR/basename(FILE)`, directory recursion
//!   (`dirs.rs`, GNU `dir.c`), symlinks under `--no-dereference`, the
//!   `-q` size shortcut, then `diff_2_files`.
//! * `Session::diff_2_files` is `analyze.c:diff_2_files`: the binary
//!   check (a NUL in the first 4096 bytes, unless `-a`), the comparison
//!   core ([`crate::diff_engine`]), and the output styles (`output.rs`:
//!   GNU `normal.c`, `context.c`, `ed.c`, `ifdef.c`, `side.c`, `util.c`).
//!
//! `sdiff` and `diff3` call [`diff_with_meta`] in-process with the argv
//! GNU's sdiff/diff3 hand to their subsidiary `diff`, so every diagnostic
//! they relay is this program's (`diff: ...`), exactly like GNU.

mod dirs;
mod output;
#[cfg(test)]
mod tests;

use std::ffi::OsString;

use winux_core::{i18n, tr, CmdResult, Ctx, Io, StdioMeta};
use winux_regex::{CompileOptions, Regex, Syntax};

use crate::diff_engine::{self as de, Change, Comparison, Equivalence, FileText, WhiteSpace};
use crate::gnu_getopt::{self as getopt, Getopt, HasArg, LongOpt, Next};
use crate::{fs_win, glob};

pub(crate) const PROG: &str = "diff";

/// Bytes GNU `sip` inspects for a NUL before deciding a file is binary
/// (one `st_blksize` buffer; 4096 on the oracle's file systems).
const BINARY_SNIFF_BYTES: usize = 4096;

/// GNU `CONTEXT_MAX`: `(LIN_MAX - 1) / 2`, so `2 * context + 1` never
/// overflows.
const CONTEXT_MAX: i64 = (i64::MAX - 1) / 2;

const GUTTER_WIDTH_MINIMUM: usize = 3;

const HELP: &str = "\
Usage: diff [OPTION]... FILES
Compare FILES line by line.

Mandatory arguments to long options are mandatory for short options too.
      --normal                  output a normal diff (the default)
  -q, --brief                   report only when files differ
  -s, --report-identical-files  report when two files are the same
  -c, -C NUM, --context[=NUM]   output NUM (default 3) lines of copied context
  -u, -U NUM, --unified[=NUM]   output NUM (default 3) lines of unified context
  -e, --ed                      output an ed script
  -n, --rcs                     output an RCS format diff
  -y, --side-by-side            output in two columns
  -W, --width=NUM               output at most NUM (default 130) print columns
      --left-column             output only the left column of common lines
      --suppress-common-lines   do not output common lines

  -p, --show-c-function         show which C function each change is in
  -F, --show-function-line=RE   show the most recent line matching RE
      --label LABEL             use LABEL instead of file name and timestamp
                                  (can be repeated)

  -t, --expand-tabs             expand tabs to spaces in output
  -T, --initial-tab             make tabs line up by prepending a tab
      --tabsize=NUM             tab stops every NUM (default 8) print columns
      --suppress-blank-empty    suppress space or tab before empty output lines
  -l, --paginate                pass output through 'pr' to paginate it

  -r, --recursive                 recursively compare any subdirectories found
      --no-dereference            don't follow symbolic links
  -N, --new-file                  treat absent files as empty
      --unidirectional-new-file   treat absent first files as empty
      --ignore-file-name-case     ignore case when comparing file names
      --no-ignore-file-name-case  consider case when comparing file names
  -x, --exclude=PAT               exclude files that match PAT
  -X, --exclude-from=FILE         exclude files that match any pattern in FILE
  -S, --starting-file=FILE        start with FILE when comparing directories
      --from-file=FILE1           compare FILE1 to all operands;
                                    FILE1 can be a directory
      --to-file=FILE2             compare all operands to FILE2;
                                    FILE2 can be a directory

  -i, --ignore-case               ignore case differences in file contents
  -E, --ignore-tab-expansion      ignore changes due to tab expansion
  -Z, --ignore-trailing-space     ignore white space at line end
  -b, --ignore-space-change       ignore changes in the amount of white space
  -w, --ignore-all-space          ignore all white space
  -B, --ignore-blank-lines        ignore changes where lines are all blank
  -I, --ignore-matching-lines=RE  ignore changes where all lines match RE

  -a, --text                      treat all files as text
      --strip-trailing-cr         strip trailing carriage return on input

  -D, --ifdef=NAME                output merged file with '#ifdef NAME' diffs
      --GTYPE-group-format=GFMT   format GTYPE input groups with GFMT
      --line-format=LFMT          format all input lines with LFMT
      --LTYPE-line-format=LFMT    format LTYPE input lines with LFMT
    These format options provide fine-grained control over the output
      of diff, generalizing -D/--ifdef.
    LTYPE is 'old', 'new', or 'unchanged'.  GTYPE is LTYPE or 'changed'.
    GFMT (only) may contain:
      %<  lines from FILE1
      %>  lines from FILE2
      %=  lines common to FILE1 and FILE2
      %[-][WIDTH][.[PREC]]{doxX}LETTER  printf-style spec for LETTER
        LETTERs are as follows for new group, lower case for old group:
          F  first line number
          L  last line number
          N  number of lines = L-F+1
          E  F-1
          M  L+1
      %(A=B?T:E)  if A equals B then T else E
    LFMT (only) may contain:
      %L  contents of line
      %l  contents of line, excluding any trailing newline
      %[-][WIDTH][.[PREC]]{doxX}n  printf-style spec for input line number
    Both GFMT and LFMT may contain:
      %%  %
      %c'C'  the single character C
      %c'\\OOO'  the character with octal code OOO
      C    the character C (other characters represent themselves)

  -d, --minimal            try hard to find a smaller set of changes
      --horizon-lines=NUM  keep NUM lines of the common prefix and suffix
      --speed-large-files  assume large files and many scattered small changes
      --color[=WHEN]       color output; WHEN is 'never', 'always', or 'auto';
                             plain --color means --color='auto'
      --palette=PALETTE    the colors to use when --color is active; PALETTE is
                             a colon-separated list of terminfo capabilities

      --help               display this help and exit
  -v, --version            output version information and exit

FILES are 'FILE1 FILE2' or 'DIR1 DIR2' or 'DIR FILE' or 'FILE DIR'.
If --from-file or --to-file is given, there are no restrictions on FILE(s).
If a FILE is '-', read standard input.
Exit status is 0 if inputs are the same, 1 if different, 2 if trouble.

Report bugs to: bug-diffutils@gnu.org
GNU diffutils home page: <https://www.gnu.org/software/diffutils/>
General help using GNU software: <https://www.gnu.org/gethelp/>
";

const VERSION: &str = "\
diff (GNU diffutils) 3.10
Copyright (C) 2023 Free Software Foundation, Inc.
License GPLv3+: GNU GPL version 3 or later <https://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Paul Eggert, Mike Haertel, David Hayes,
Richard Stallman, and Len Tower.
";

// Values for long options without a short equivalent (GNU diff.c enum).
const BINARY_OPTION: u32 = 0x100;
const FROM_FILE_OPTION: u32 = 0x101;
const HELP_OPTION: u32 = 0x102;
const HORIZON_LINES_OPTION: u32 = 0x103;
const IGNORE_FILE_NAME_CASE_OPTION: u32 = 0x104;
const INHIBIT_HUNK_MERGE_OPTION: u32 = 0x105;
const LEFT_COLUMN_OPTION: u32 = 0x106;
const LINE_FORMAT_OPTION: u32 = 0x107;
const NO_DEREFERENCE_OPTION: u32 = 0x108;
const NO_IGNORE_FILE_NAME_CASE_OPTION: u32 = 0x109;
const NORMAL_OPTION: u32 = 0x10a;
const SDIFF_MERGE_ASSIST_OPTION: u32 = 0x10b;
const STRIP_TRAILING_CR_OPTION: u32 = 0x10c;
const SUPPRESS_BLANK_EMPTY_OPTION: u32 = 0x10d;
const SUPPRESS_COMMON_LINES_OPTION: u32 = 0x10e;
const TABSIZE_OPTION: u32 = 0x10f;
const TO_FILE_OPTION: u32 = 0x110;
/// `--unchanged-line-format`; OLD and NEW follow in sequence.
const UNCHANGED_LINE_FORMAT_OPTION: u32 = 0x111;
/// `--unchanged-group-format`; OLD, NEW and CHANGED follow in sequence.
const UNCHANGED_GROUP_FORMAT_OPTION: u32 = 0x114;
const COLOR_OPTION: u32 = 0x118;
const COLOR_PALETTE_OPTION: u32 = 0x119;
const NO_DIRECTORY_OPTION: u32 = 0x11a;
const PRESUME_OUTPUT_TTY_OPTION: u32 = 0x11b;

const SHORTOPTS: &str = "0123456789abBcC:dD:eEfF:hHiI:lL:nNpPqrsS:tTuU:vwW:x:X:yZ";

const fn lo(name: &'static str, has_arg: HasArg, val: u32) -> LongOpt {
    LongOpt { name, has_arg, val }
}

const fn ch(c: char) -> u32 {
    c as u32
}

/// GNU diff.c `longopts`, in table order (the ambiguity diagnostic lists
/// candidates in this order).
const LONGOPTS: &[LongOpt] = &[
    lo("binary", HasArg::No, BINARY_OPTION),
    lo("brief", HasArg::No, ch('q')),
    lo(
        "changed-group-format",
        HasArg::Required,
        UNCHANGED_GROUP_FORMAT_OPTION + 3,
    ),
    lo("color", HasArg::Optional, COLOR_OPTION),
    lo("context", HasArg::Optional, ch('C')),
    lo("ed", HasArg::No, ch('e')),
    lo("exclude", HasArg::Required, ch('x')),
    lo("exclude-from", HasArg::Required, ch('X')),
    lo("expand-tabs", HasArg::No, ch('t')),
    lo("forward-ed", HasArg::No, ch('f')),
    lo("from-file", HasArg::Required, FROM_FILE_OPTION),
    lo("help", HasArg::No, HELP_OPTION),
    lo("horizon-lines", HasArg::Required, HORIZON_LINES_OPTION),
    lo("ifdef", HasArg::Required, ch('D')),
    lo("ignore-all-space", HasArg::No, ch('w')),
    lo("ignore-blank-lines", HasArg::No, ch('B')),
    lo("ignore-case", HasArg::No, ch('i')),
    lo(
        "ignore-file-name-case",
        HasArg::No,
        IGNORE_FILE_NAME_CASE_OPTION,
    ),
    lo("ignore-matching-lines", HasArg::Required, ch('I')),
    lo("ignore-space-change", HasArg::No, ch('b')),
    lo("ignore-tab-expansion", HasArg::No, ch('E')),
    lo("ignore-trailing-space", HasArg::No, ch('Z')),
    lo("inhibit-hunk-merge", HasArg::No, INHIBIT_HUNK_MERGE_OPTION),
    lo("initial-tab", HasArg::No, ch('T')),
    lo("label", HasArg::Required, ch('L')),
    lo("left-column", HasArg::No, LEFT_COLUMN_OPTION),
    lo("line-format", HasArg::Required, LINE_FORMAT_OPTION),
    lo("minimal", HasArg::No, ch('d')),
    lo("new-file", HasArg::No, ch('N')),
    lo(
        "new-group-format",
        HasArg::Required,
        UNCHANGED_GROUP_FORMAT_OPTION + 2,
    ),
    lo(
        "new-line-format",
        HasArg::Required,
        UNCHANGED_LINE_FORMAT_OPTION + 2,
    ),
    lo("no-dereference", HasArg::No, NO_DEREFERENCE_OPTION),
    lo(
        "no-ignore-file-name-case",
        HasArg::No,
        NO_IGNORE_FILE_NAME_CASE_OPTION,
    ),
    lo("normal", HasArg::No, NORMAL_OPTION),
    lo(
        "old-group-format",
        HasArg::Required,
        UNCHANGED_GROUP_FORMAT_OPTION + 1,
    ),
    lo(
        "old-line-format",
        HasArg::Required,
        UNCHANGED_LINE_FORMAT_OPTION + 1,
    ),
    lo("paginate", HasArg::No, ch('l')),
    lo("palette", HasArg::Required, COLOR_PALETTE_OPTION),
    lo("rcs", HasArg::No, ch('n')),
    lo("recursive", HasArg::No, ch('r')),
    lo("report-identical-files", HasArg::No, ch('s')),
    lo("sdiff-merge-assist", HasArg::No, SDIFF_MERGE_ASSIST_OPTION),
    lo("show-c-function", HasArg::No, ch('p')),
    lo("show-function-line", HasArg::Required, ch('F')),
    lo("side-by-side", HasArg::No, ch('y')),
    lo("speed-large-files", HasArg::No, ch('H')),
    lo("starting-file", HasArg::Required, ch('S')),
    lo("strip-trailing-cr", HasArg::No, STRIP_TRAILING_CR_OPTION),
    lo(
        "suppress-blank-empty",
        HasArg::No,
        SUPPRESS_BLANK_EMPTY_OPTION,
    ),
    lo(
        "suppress-common-lines",
        HasArg::No,
        SUPPRESS_COMMON_LINES_OPTION,
    ),
    lo("tabsize", HasArg::Required, TABSIZE_OPTION),
    lo("text", HasArg::No, ch('a')),
    lo("to-file", HasArg::Required, TO_FILE_OPTION),
    lo(
        "unchanged-group-format",
        HasArg::Required,
        UNCHANGED_GROUP_FORMAT_OPTION,
    ),
    lo(
        "unchanged-line-format",
        HasArg::Required,
        UNCHANGED_LINE_FORMAT_OPTION,
    ),
    lo("unidirectional-new-file", HasArg::No, ch('P')),
    lo("unified", HasArg::Optional, ch('U')),
    lo("version", HasArg::No, ch('v')),
    lo("width", HasArg::Required, ch('W')),
    // Solely for diff3 (undocumented, like GNU).
    lo("-no-directory", HasArg::No, NO_DIRECTORY_OPTION),
    // Solely for testing (undocumented, like GNU).
    lo("-presume-output-tty", HasArg::No, PRESUME_OUTPUT_TTY_OPTION),
];

const GROUP_FORMAT_OPTION_NAMES: [&str; 4] = [
    "--unchanged-group-format",
    "--old-group-format",
    "--new-group-format",
    "--changed-group-format",
];
const LINE_FORMAT_OPTION_NAMES: [&str; 3] = [
    "--unchanged-line-format",
    "--old-line-format",
    "--new-line-format",
];

/// GNU `enum output_style`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Style {
    Unspecified,
    Normal,
    Context,
    Unified,
    Ed,
    ForwardEd,
    Rcs,
    Ifdef,
    Sdiff,
}

impl Style {
    /// GNU `robust_output_style`.
    fn robust(self) -> bool {
        !matches!(self, Style::Ed | Style::ForwardEd)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ColorsStyle {
    Never,
    Auto,
    Always,
}

/// Everything `main` decides before comparing (GNU's option globals).
pub(crate) struct Opts {
    pub style: Style,
    pub context: i64,
    pub initial_tab: bool,
    pub expand_tabs: bool,
    pub tabsize: usize,
    pub suppress_blank_empty: bool,
    pub sdiff_half_width: usize,
    pub sdiff_column2_offset: usize,
    pub left_column: bool,
    pub suppress_common_lines: bool,
    pub sdiff_merge_assist: bool,
    pub file_label: [Option<String>; 2],
    /// UNCHANGED, OLD, NEW, CHANGED (GNU `enum changes` order).
    pub group_format: [Vec<u8>; 4],
    /// UNCHANGED, OLD, NEW.
    pub line_format: [Vec<u8>; 3],
    pub function_regexps: Vec<Regex>,
    pub ignore_regexps: Vec<Regex>,
    pub equivalence: Equivalence,
    pub ignore_blank_lines: bool,
    pub strip_trailing_cr: bool,
    pub text: bool,
    pub brief: bool,
    pub minimal: bool,
    pub speed_large_files: bool,
    pub horizon_lines: i64,
    pub new_file: bool,
    pub unidirectional_new_file: bool,
    pub report_identical_files: bool,
    pub recursive: bool,
    pub no_dereference_symlinks: bool,
    pub no_directory: bool,
    pub ignore_file_name_case: bool,
    /// `-x`/`-X` patterns with the case folding in effect when each was
    /// given (GNU `exclude_options()` is evaluated per option).
    pub excluded: Vec<(Vec<u8>, bool)>,
    pub starting_file: Option<String>,
    pub colors_style: ColorsStyle,
    pub color_palette: Option<String>,
    pub presume_output_tty: bool,
    pub no_diff_means_no_output: bool,
    pub files_can_be_treated_as_binary: bool,
    pub switch_string: String,
    /// `-c` in a C/POSIX LC_TIME prints the POSIX `%a %b %e %T %Y` stamp.
    pub posix_time_format: bool,
    /// Multibyte (UTF-8) side-by-side column arithmetic.
    pub utf8: bool,
}

/// Why the run stops early: a GNU `fatal`/`pfatal` already reported.
pub(crate) struct Fatal;

/// GNU `try_help` with diff's program name.
fn try_help(ctx: &Ctx, io: &mut Io, reason: Option<&str>) -> u32 {
    getopt::try_help(ctx, io, PROG, reason)
}

fn fatal(io: &mut Io, msg: &str) -> u32 {
    let _ = writeln!(io.stderr, "{PROG}: {msg}");
    2
}

/// GNU `specify_value`: a second, different value is a usage error.
fn specify_value(
    ctx: &Ctx,
    io: &mut Io,
    var: &mut Option<Vec<u8>>,
    value: &str,
    option: &str,
) -> Result<(), u32> {
    if let Some(old) = var {
        if old.as_slice() != value.as_bytes() {
            let _ = writeln!(
                io.stderr,
                "{PROG}: {}",
                tr!(
                    ctx,
                    "command.diff.error.conflicting_value",
                    "conflicting {option} option value '{value}'",
                    option = option,
                    value = value
                )
            );
            return Err(try_help(ctx, io, None));
        }
    }
    *var = Some(value.as_bytes().to_vec());
    Ok(())
}

/// GNU `specify_style`: a second, different output style is a usage error.
fn specify_style(ctx: &Ctx, io: &mut Io, style: &mut Style, value: Style) -> Result<(), u32> {
    if *style != value {
        if *style != Style::Unspecified {
            let msg = tr!(
                ctx,
                "command.diff.error.conflicting_styles",
                "conflicting output style options"
            );
            return Err(try_help(ctx, io, Some(&msg)));
        }
        *style = value;
    }
    Ok(())
}

/// The effective locale category value (LC_ALL > category > LANG).
fn locale_value(ctx: &Ctx, category: &str) -> Option<String> {
    ["LC_ALL", category, "LANG"].iter().find_map(|k| {
        ctx.env
            .get(k)
            .map(|v| v.to_string_lossy().into_owned())
            .filter(|v| !v.is_empty())
    })
}

/// Multibyte (UTF-8) unless the effective LC_CTYPE names another codeset;
/// an unset locale is UTF-8 on Windows (the product's narrow plane), as
/// in `ls`/`sed`.
fn utf8_locale(ctx: &Ctx) -> bool {
    match locale_value(ctx, "LC_CTYPE") {
        Some(v) => {
            let v = v.to_ascii_lowercase();
            v.contains("utf-8") || v.contains("utf8")
        }
        None => cfg!(windows),
    }
}

/// GNU `hard_locale (LC_TIME)`: anything but C/POSIX.
fn hard_time_locale(ctx: &Ctx) -> bool {
    match locale_value(ctx, "LC_TIME") {
        Some(v) => v != "C" && v != "POSIX",
        None => false,
    }
}

/// gnulib `shell_quote` for `switch_string`: words made only of safe
/// characters stay bare, others are single-quoted.
fn shell_quote(arg: &str) -> String {
    let safe = !arg.is_empty()
        && arg.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'%' | b'+' | b',' | b'-' | b'.' | b'/' | b':' | b'=' | b'@' | b'_' | b'^'
                )
        });
    if safe {
        return arg.to_string();
    }
    let mut out = String::from("'");
    for c in arg.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// glibc regerror text for a `-I`/`-F` pattern (`diff: PAT: MSG`).
fn compile_regexp(ctx: &Ctx, io: &mut Io, pattern: &str) -> Result<Regex, u32> {
    match Regex::compile_with(Syntax::Basic, pattern.as_bytes(), CompileOptions::default()) {
        Ok(r) => Ok(r),
        Err(e) => {
            let msg = crate::grep::gnu_regex_message(ctx, &e, pattern.as_bytes());
            let _ = writeln!(io.stderr, "{PROG}: {pattern}: {msg}");
            Err(2)
        }
    }
}

/// GNU `add_exclude_file`: one pattern per line, trailing white space
/// trimmed, blank lines skipped.
fn read_exclude_file(
    ctx: &Ctx,
    io: &mut Io,
    name: &str,
    casefold: bool,
    out: &mut Vec<(Vec<u8>, bool)>,
) -> Result<(), u32> {
    let bytes = if name == "-" {
        let mut v = Vec::new();
        if let Err(e) = io.stdin.read_to_end(&mut v) {
            let _ = writeln!(io.stderr, "{PROG}: {name}: {}", crate::fsutil::reason(&e));
            return Err(2);
        }
        v
    } else {
        match std::fs::read(fs_win::api_path(ctx, name)) {
            Ok(v) => v,
            Err(e) => {
                let _ = writeln!(io.stderr, "{PROG}: {name}: {}", crate::fsutil::reason(&e));
                return Err(2);
            }
        }
    };
    for line in bytes.split(|&b| b == b'\n') {
        let mut end = line.len();
        while end > 0 && de::c_isspace(line[end - 1]) {
            end -= 1;
        }
        if end > 0 {
            out.push((line[..end].to_vec(), casefold));
        }
    }
    Ok(())
}

pub fn diff_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    diff_with_meta(args, io, ctx, &StdioMeta::pipe())
}

pub fn diff_with_meta(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> CmdResult {
    Ok(run(args, io, ctx, stdio))
}

fn run(args: &[OsString], io: &mut Io, ctx: &Ctx, stdio: &StdioMeta) -> u32 {
    let mut g = Getopt::new(args, SHORTOPTS, LONGOPTS, ctx);

    let mut style = Style::Unspecified;
    let mut ocontext: i64 = -1;
    let mut context: i64 = 0;
    let mut explicit_context = false;
    let mut width: i64 = 0;
    let mut tabsize: i64 = 0;
    let mut horizon_lines: i64 = 0;
    let mut show_c_function = false;
    let mut from_file: Option<Vec<u8>> = None;
    let mut to_file: Option<Vec<u8>> = None;
    let mut starting_file: Option<Vec<u8>> = None;
    let mut group_format: [Option<Vec<u8>>; 4] = [None, None, None, None];
    let mut line_format: [Option<Vec<u8>>; 3] = [None, None, None];
    let mut file_label: [Option<String>; 2] = [None, None];
    let mut function_regexps = Vec::new();
    let mut ignore_regexps = Vec::new();
    let mut excluded: Vec<(Vec<u8>, bool)> = Vec::new();
    let mut white_space = WhiteSpace::None;
    let mut colors_style = ColorsStyle::Never;
    let mut color_palette: Option<String> = None;
    let mut flags = Flags::default();
    let mut prev: u32 = u32::MAX;

    // Keeps the option arms short; the I18N message lives in
    // `specify_style` (the catalog extractor does not read macro bodies).
    macro_rules! style {
        ($s:expr) => {
            if let Err(rc) = specify_style(ctx, io, &mut style, $s) {
                return rc;
            }
        };
    }

    loop {
        let (c, optarg) = match g.next(ctx) {
            Next::Done => break,
            Next::Error(msg) => return try_help(ctx, io, Some(&msg)),
            Next::Opt(c, a) => (c, a),
        };
        let arg = optarg.clone().unwrap_or_default();
        match c {
            d if (ch('0')..=ch('9')).contains(&d) => {
                let digit = i64::from(d - ch('0'));
                let prev_digit = (ch('0')..=ch('9')).contains(&prev);
                ocontext = if !prev_digit {
                    digit
                } else if ocontext - i64::from(digit <= CONTEXT_MAX % 10) < CONTEXT_MAX / 10 {
                    10 * ocontext + digit
                } else {
                    CONTEXT_MAX
                };
            }
            x if x == ch('a') => flags.text = true,
            x if x == ch('b') => white_space = white_space.with_space_change(),
            x if x == ch('Z') => white_space = white_space.with_trailing_space(),
            x if x == ch('B') => flags.ignore_blank_lines = true,
            x if x == ch('C') || x == ch('U') => {
                let numval = match &optarg {
                    Some(v) => {
                        let (n, whole) = getopt::strtoimax(v);
                        if !whole || n < 0 {
                            let msg = tr!(
                                ctx,
                                "command.diff.error.invalid_context",
                                "invalid context length '{value}'",
                                value = v
                            );
                            return try_help(ctx, io, Some(&msg));
                        }
                        n.min(CONTEXT_MAX)
                    }
                    None => 3,
                };
                style!(if x == ch('U') {
                    Style::Unified
                } else {
                    Style::Context
                });
                context = context.max(numval);
                explicit_context = true;
            }
            x if x == ch('c') => {
                style!(Style::Context);
                context = context.max(3);
            }
            x if x == ch('d') => flags.minimal = true,
            x if x == ch('D') => {
                style!(Style::Ifdef);
                let formats = [
                    "%=".to_string(),
                    format!("#ifndef {arg}\n%<#endif /* ! {arg} */\n"),
                    format!("#ifdef {arg}\n%>#endif /* {arg} */\n"),
                    format!("#ifndef {arg}\n%<#else /* {arg} */\n%>#endif /* {arg} */\n"),
                ];
                for (slot, value) in group_format.iter_mut().zip(formats.iter()) {
                    if let Err(rc) = specify_value(ctx, io, slot, value, "-D") {
                        return rc;
                    }
                }
            }
            x if x == ch('e') => style!(Style::Ed),
            x if x == ch('E') => white_space = white_space.with_tab_expansion(),
            x if x == ch('f') => style!(Style::ForwardEd),
            x if x == ch('F') => match compile_regexp(ctx, io, &arg) {
                Ok(r) => function_regexps.push(r),
                Err(rc) => return rc,
            },
            x if x == ch('h') => {}
            x if x == ch('H') => flags.speed_large_files = true,
            x if x == ch('i') => flags.ignore_case = true,
            x if x == ch('I') => match compile_regexp(ctx, io, &arg) {
                Ok(r) => ignore_regexps.push(r),
                Err(rc) => return rc,
            },
            // -l is accepted; the output is not piped through pr(1).
            x if x == ch('l') => {}
            x if x == ch('L') => {
                if file_label[0].is_none() {
                    file_label[0] = Some(arg);
                } else if file_label[1].is_none() {
                    file_label[1] = Some(arg);
                } else {
                    let msg = tr!(
                        ctx,
                        "command.diff.error.too_many_labels",
                        "too many file label options"
                    );
                    return fatal(io, &msg);
                }
            }
            x if x == ch('n') => style!(Style::Rcs),
            x if x == ch('N') => flags.new_file = true,
            x if x == ch('p') => {
                show_c_function = true;
                match compile_regexp(ctx, io, "^[[:alpha:]$_]") {
                    Ok(r) => function_regexps.push(r),
                    Err(rc) => return rc,
                }
            }
            x if x == ch('P') => flags.unidirectional_new_file = true,
            x if x == ch('q') => flags.brief = true,
            x if x == ch('r') => flags.recursive = true,
            x if x == ch('s') => flags.report_identical_files = true,
            x if x == ch('S') => {
                if let Err(rc) = specify_value(ctx, io, &mut starting_file, &arg, "-S") {
                    return rc;
                }
            }
            x if x == ch('t') => flags.expand_tabs = true,
            x if x == ch('T') => flags.initial_tab = true,
            x if x == ch('u') => {
                style!(Style::Unified);
                context = context.max(3);
            }
            x if x == ch('v') => {
                let _ = io
                    .stdout
                    .write_all(i18n::text(ctx, "command.diff.version", VERSION).as_bytes());
                return 0;
            }
            x if x == ch('w') => white_space = WhiteSpace::AllSpace,
            x if x == ch('x') => excluded.push((arg.into_bytes(), flags.ignore_file_name_case)),
            x if x == ch('X') => {
                let casefold = flags.ignore_file_name_case;
                if let Err(rc) = read_exclude_file(ctx, io, &arg, casefold, &mut excluded) {
                    return rc;
                }
            }
            x if x == ch('y') => style!(Style::Sdiff),
            x if x == ch('W') => {
                let (n, whole) = getopt::strtoimax(&arg);
                if n <= 0 || !whole {
                    let msg = tr!(
                        ctx,
                        "command.diff.error.invalid_width",
                        "invalid width '{value}'",
                        value = arg
                    );
                    return try_help(ctx, io, Some(&msg));
                }
                if width != n {
                    if width != 0 {
                        let msg = tr!(
                            ctx,
                            "command.diff.error.conflicting_width",
                            "conflicting width options"
                        );
                        return fatal(io, &msg);
                    }
                    width = n;
                }
            }
            BINARY_OPTION => {}
            FROM_FILE_OPTION => {
                if let Err(rc) = specify_value(ctx, io, &mut from_file, &arg, "--from-file") {
                    return rc;
                }
            }
            HELP_OPTION => {
                let _ = io
                    .stdout
                    .write_all(i18n::text(ctx, "command.diff.usage", HELP).as_bytes());
                return 0;
            }
            HORIZON_LINES_OPTION => {
                let (n, whole) = getopt::strtoimax(&arg);
                if !whole || n < 0 {
                    let msg = tr!(
                        ctx,
                        "command.diff.error.invalid_horizon",
                        "invalid horizon length '{value}'",
                        value = arg
                    );
                    return try_help(ctx, io, Some(&msg));
                }
                horizon_lines = horizon_lines.max(n);
            }
            IGNORE_FILE_NAME_CASE_OPTION => flags.ignore_file_name_case = true,
            INHIBIT_HUNK_MERGE_OPTION => {}
            LEFT_COLUMN_OPTION => flags.left_column = true,
            LINE_FORMAT_OPTION => {
                style!(Style::Ifdef);
                for slot in line_format.iter_mut() {
                    if let Err(rc) = specify_value(ctx, io, slot, &arg, "--line-format") {
                        return rc;
                    }
                }
            }
            NO_DEREFERENCE_OPTION => flags.no_dereference = true,
            NO_IGNORE_FILE_NAME_CASE_OPTION => flags.ignore_file_name_case = false,
            NORMAL_OPTION => style!(Style::Normal),
            SDIFF_MERGE_ASSIST_OPTION => {
                style!(Style::Sdiff);
                flags.sdiff_merge_assist = true;
            }
            STRIP_TRAILING_CR_OPTION => flags.strip_trailing_cr = true,
            SUPPRESS_BLANK_EMPTY_OPTION => flags.suppress_blank_empty = true,
            SUPPRESS_COMMON_LINES_OPTION => flags.suppress_common_lines = true,
            TABSIZE_OPTION => {
                let (n, whole) = getopt::strtoimax(&arg);
                if n <= 0 || !whole {
                    let msg = tr!(
                        ctx,
                        "command.diff.error.invalid_tabsize",
                        "invalid tabsize '{value}'",
                        value = arg
                    );
                    return try_help(ctx, io, Some(&msg));
                }
                if tabsize != n {
                    if tabsize != 0 {
                        let msg = tr!(
                            ctx,
                            "command.diff.error.conflicting_tabsize",
                            "conflicting tabsize options"
                        );
                        return fatal(io, &msg);
                    }
                    tabsize = n;
                }
            }
            TO_FILE_OPTION => {
                if let Err(rc) = specify_value(ctx, io, &mut to_file, &arg, "--to-file") {
                    return rc;
                }
            }
            x if (UNCHANGED_LINE_FORMAT_OPTION..UNCHANGED_LINE_FORMAT_OPTION + 3).contains(&x) => {
                style!(Style::Ifdef);
                let i = (x - UNCHANGED_LINE_FORMAT_OPTION) as usize;
                if let Err(rc) = specify_value(
                    ctx,
                    io,
                    &mut line_format[i],
                    &arg,
                    LINE_FORMAT_OPTION_NAMES[i],
                ) {
                    return rc;
                }
            }
            x if (UNCHANGED_GROUP_FORMAT_OPTION..UNCHANGED_GROUP_FORMAT_OPTION + 4)
                .contains(&x) =>
            {
                style!(Style::Ifdef);
                let i = (x - UNCHANGED_GROUP_FORMAT_OPTION) as usize;
                if let Err(rc) = specify_value(
                    ctx,
                    io,
                    &mut group_format[i],
                    &arg,
                    GROUP_FORMAT_OPTION_NAMES[i],
                ) {
                    return rc;
                }
            }
            COLOR_OPTION => {
                colors_style = match optarg.as_deref() {
                    None | Some("auto") => ColorsStyle::Auto,
                    Some("always") => ColorsStyle::Always,
                    Some("never") => ColorsStyle::Never,
                    Some(other) => {
                        let msg = tr!(
                            ctx,
                            "command.diff.error.invalid_color",
                            "invalid color '{value}'",
                            value = other
                        );
                        return try_help(ctx, io, Some(&msg));
                    }
                };
            }
            COLOR_PALETTE_OPTION => color_palette = Some(arg),
            NO_DIRECTORY_OPTION => flags.no_directory = true,
            PRESUME_OUTPUT_TTY_OPTION => flags.presume_output_tty = true,
            _ => return try_help(ctx, io, None),
        }
        prev = c;
    }

    if colors_style == ColorsStyle::Auto
        && ctx
            .env
            .get("TERM")
            .is_some_and(|t| t.to_string_lossy() == "dumb")
    {
        colors_style = ColorsStyle::Never;
    }

    if style == Style::Unspecified {
        if show_c_function {
            style = Style::Context;
            if ocontext < 0 {
                context = 3;
            }
        } else {
            style = Style::Normal;
        }
    }

    let posix_time_format = style == Style::Context && !hard_time_locale(ctx);

    if 0 <= ocontext
        && (style == Style::Context || style == Style::Unified)
        && (context < ocontext || (ocontext < context && !explicit_context))
    {
        context = ocontext;
    }

    let tabsize = if tabsize == 0 {
        8usize
    } else {
        tabsize as usize
    };
    let width = if width == 0 { 130usize } else { width as usize };

    // Maximize first the half line width, and then the gutter width.
    let (sdiff_half_width, sdiff_column2_offset) = {
        let t = if flags.expand_tabs { 1 } else { tabsize };
        let w = width;
        let t_plus_g = t + GUTTER_WIDTH_MINIMUM;
        let unaligned_off = (w >> 1) + (t_plus_g >> 1) + (w & t_plus_g & 1);
        let off = unaligned_off - unaligned_off % t;
        let half = if off <= GUTTER_WIDTH_MINIMUM || w <= off {
            0
        } else {
            (off - GUTTER_WIDTH_MINIMUM).min(w - off)
        };
        (half, if half != 0 { off } else { w })
    };

    // Make the horizon at least as large as the context.
    if horizon_lines < context {
        horizon_lines = context;
    }

    let mut final_group: [Vec<u8>; 4] = Default::default();
    let mut final_line: [Vec<u8>; 3] = Default::default();
    if style == Style::Ifdef {
        for (i, f) in line_format.iter().enumerate() {
            final_line[i] = f.clone().unwrap_or_else(|| b"%l\n".to_vec());
        }
        let changed = group_format[3].clone();
        final_group[1] = group_format[1]
            .clone()
            .or_else(|| changed.clone())
            .unwrap_or_else(|| b"%<".to_vec());
        final_group[2] = group_format[2]
            .clone()
            .or_else(|| changed.clone())
            .unwrap_or_else(|| b"%>".to_vec());
        final_group[0] = group_format[0].clone().unwrap_or_else(|| b"%=".to_vec());
        final_group[3] = match changed {
            Some(c) => c,
            None => {
                let mut v = final_group[1].clone();
                v.extend_from_slice(&final_group[2]);
                v
            }
        };
    }

    let no_diff_means_no_output = if style == Style::Ifdef {
        final_group[0].is_empty() || (final_group[0] == b"%=" && final_line[0].is_empty())
    } else {
        style != Style::Sdiff || flags.suppress_common_lines
    };

    let files_can_be_treated_as_binary = flags.brief
        && !(flags.ignore_blank_lines
            || flags.ignore_case
            || flags.strip_trailing_cr
            || !ignore_regexps.is_empty()
            || white_space != WhiteSpace::None);

    let mut switch_string = String::new();
    for tok in g.option_tokens() {
        switch_string.push(' ');
        switch_string.push_str(&shell_quote(tok));
    }

    let opts = Opts {
        style,
        context,
        initial_tab: flags.initial_tab,
        expand_tabs: flags.expand_tabs,
        tabsize,
        suppress_blank_empty: flags.suppress_blank_empty,
        sdiff_half_width,
        sdiff_column2_offset,
        left_column: flags.left_column,
        suppress_common_lines: flags.suppress_common_lines,
        sdiff_merge_assist: flags.sdiff_merge_assist,
        file_label,
        group_format: final_group,
        line_format: final_line,
        function_regexps,
        ignore_regexps,
        equivalence: Equivalence {
            ignore_case: flags.ignore_case,
            white_space,
            tabsize,
        },
        ignore_blank_lines: flags.ignore_blank_lines,
        strip_trailing_cr: flags.strip_trailing_cr,
        text: flags.text,
        brief: flags.brief,
        minimal: flags.minimal,
        speed_large_files: flags.speed_large_files,
        horizon_lines,
        new_file: flags.new_file,
        unidirectional_new_file: flags.unidirectional_new_file,
        report_identical_files: flags.report_identical_files,
        recursive: flags.recursive,
        no_dereference_symlinks: flags.no_dereference,
        no_directory: flags.no_directory,
        ignore_file_name_case: flags.ignore_file_name_case,
        excluded,
        starting_file: starting_file.map(|s| String::from_utf8_lossy(&s).into_owned()),
        colors_style,
        color_palette,
        presume_output_tty: flags.presume_output_tty,
        no_diff_means_no_output,
        files_can_be_treated_as_binary,
        switch_string,
        posix_time_format,
        utf8: utf8_locale(ctx),
    };

    // Operands, with the product's direct-invocation wildcard expansion.
    let mut operands: Vec<String> = Vec::new();
    for arg in g.operands() {
        if glob::contains_wildcard(arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, arg) {
                if !expanded.is_empty() {
                    operands.extend(expanded);
                    continue;
                }
            }
        }
        operands.push(arg.clone());
    }

    let from_file = from_file.map(|v| String::from_utf8_lossy(&v).into_owned());
    let to_file = to_file.map(|v| String::from_utf8_lossy(&v).into_owned());
    if from_file.is_none() && to_file.is_none() && operands.len() != 2 {
        let msg = if operands.len() < 2 {
            tr!(
                ctx,
                "command.diff.error.missing_operand_after",
                "missing operand after '{operand}'",
                operand = g.last_argv(PROG)
            )
        } else {
            tr!(
                ctx,
                "command.diff.error.extra_operand",
                "extra operand '{operand}'",
                operand = operands[2]
            )
        };
        return try_help(ctx, io, Some(&msg));
    }

    // A GNU fatal() has already been reported when compare_operands fails.
    let mut session = Session::new(&opts, io, ctx, stdio);
    session
        .compare_operands(&operands, from_file.as_deref(), to_file.as_deref())
        .unwrap_or(2)
}

#[derive(Default)]
struct Flags {
    text: bool,
    ignore_blank_lines: bool,
    minimal: bool,
    speed_large_files: bool,
    ignore_case: bool,
    new_file: bool,
    unidirectional_new_file: bool,
    brief: bool,
    recursive: bool,
    report_identical_files: bool,
    expand_tabs: bool,
    initial_tab: bool,
    ignore_file_name_case: bool,
    left_column: bool,
    no_dereference: bool,
    sdiff_merge_assist: bool,
    strip_trailing_cr: bool,
    suppress_blank_empty: bool,
    suppress_common_lines: bool,
    no_directory: bool,
    presume_output_tty: bool,
}

// ---------------------------------------------------------------------------
// compare_files (GNU diff.c)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Regular,
    Directory,
    Symlink,
    Fifo,
    CharDevice,
}

#[derive(Clone, Debug)]
pub(crate) struct Stat {
    pub kind: Kind,
    pub size: u64,
    /// Seconds since the epoch and nanoseconds.
    pub mtime: (i64, u32),
    /// (volume serial, file index): GNU's (st_dev, st_ino).
    pub id: Option<(u32, u64)>,
}

impl Stat {
    fn empty(kind: Kind) -> Stat {
        Stat {
            kind,
            size: 0,
            mtime: (0, 0),
            id: None,
        }
    }

    /// gnulib `file_type`.
    fn file_type(&self, ctx: &Ctx) -> String {
        match self.kind {
            Kind::Regular if self.size == 0 => {
                tr!(ctx, "command.diff.type.regular_empty", "regular empty file")
            }
            Kind::Regular => tr!(ctx, "command.diff.type.regular", "regular file"),
            Kind::Directory => tr!(ctx, "command.diff.type.directory", "directory"),
            Kind::Symlink => tr!(ctx, "command.diff.type.symlink", "symbolic link"),
            Kind::Fifo => tr!(ctx, "command.diff.type.fifo", "fifo"),
            Kind::CharDevice => tr!(ctx, "command.diff.type.chardev", "character special file"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Desc {
    Unopened,
    Nonexistent,
    Stdin,
    /// A failed stat: the reason text, and whether it was ENOENT.
    Error(String, bool),
}

#[derive(Clone, Debug)]
pub(crate) struct FileSlot {
    pub name: String,
    pub desc: Desc,
    pub stat: Stat,
}

/// GNU `struct comparison`.
pub(crate) struct Cmp<'p> {
    pub parent: Option<&'p Cmp<'p>>,
    pub file: [FileSlot; 2],
}

impl Cmp<'_> {
    fn dir_p(&self, f: usize) -> bool {
        self.file[f].stat.kind == Kind::Directory
    }
}

fn now_epoch() -> (i64, u32) {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (d.as_secs() as i64, d.subsec_nanos())
}

/// `stat`/`lstat` through the product's path layer.
pub(crate) fn stat_path(ctx: &Ctx, name: &str, lstat: bool) -> Result<Stat, (String, bool)> {
    match fs_win::file_meta(ctx, name, lstat) {
        Ok(m) => {
            let (secs, ticks) = m.mtime.to_epoch();
            let kind = if m.is_symlink && lstat {
                Kind::Symlink
            } else if m.is_dir {
                Kind::Directory
            } else if m.character_device {
                Kind::CharDevice
            } else {
                Kind::Regular
            };
            let id = (m.index != 0).then_some((m.volume_serial, m.index));
            Ok(Stat {
                kind,
                size: m.size,
                mtime: (secs, (ticks * 100) as u32),
                id,
            })
        }
        Err(code) => {
            let reason = fs_win::win32_reason(code);
            Err((reason.to_string(), matches!(code, 2 | 3)))
        }
    }
}

/// gnulib `file_name_concat` with the Windows separators.
pub(crate) fn file_name_concat(dir: &str, base: &str) -> String {
    if dir.is_empty() || dir.ends_with('/') || dir.ends_with('\\') {
        format!("{dir}{base}")
    } else {
        format!("{dir}/{base}")
    }
}

/// gnulib `last_component` (drive prefix and both separators on Windows).
pub(crate) fn last_component(name: &str) -> &str {
    let bytes = name.as_bytes();
    let mut start = 0usize;
    if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
        start = 2;
    }
    let mut base = start;
    let mut saw_slash = false;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if b == b'/' || b == b'\\' {
            saw_slash = true;
        } else if saw_slash {
            base = i;
            saw_slash = false;
        }
    }
    &name[base..]
}

/// Per-run state shared by every compared pair (GNU's file-scope globals).
pub(crate) struct Session<'s, 'io, 'c> {
    pub opts: &'s Opts,
    pub io: &'s mut Io<'io>,
    pub ctx: &'s Ctx<'c>,
    pub stdio: &'s StdioMeta,
    pub colors: output::ColorState,
}

impl<'s, 'io, 'c> Session<'s, 'io, 'c> {
    fn new(opts: &'s Opts, io: &'s mut Io<'io>, ctx: &'s Ctx<'c>, stdio: &'s StdioMeta) -> Self {
        Session {
            opts,
            io,
            ctx,
            stdio,
            colors: output::ColorState::new(opts.color_palette.as_deref()),
        }
    }

    /// The tail of GNU `main`: `--from-file`/`--to-file` fan-out or the
    /// one FILE1 FILE2 comparison; the worst status wins.
    fn compare_operands(
        &mut self,
        operands: &[String],
        from_file: Option<&str>,
        to_file: Option<&str>,
    ) -> Result<u32, Fatal> {
        let ctx = self.ctx;
        let mut exit_status = 0u32;
        if let Some(from) = from_file {
            if to_file.is_some() {
                let msg = tr!(
                    ctx,
                    "command.diff.error.from_and_to_file",
                    "--from-file and --to-file both specified"
                );
                fatal(self.io, &msg);
                return Err(Fatal);
            }
            for op in operands {
                exit_status = exit_status.max(self.compare_files(None, Some(from), Some(op))?);
            }
        } else if let Some(to) = to_file {
            for op in operands {
                exit_status = exit_status.max(self.compare_files(None, Some(op), Some(to))?);
            }
        } else {
            exit_status = self.compare_files(None, Some(&operands[0]), Some(&operands[1]))?;
        }
        Ok(exit_status)
    }

    /// GNU `message`: stdout text (a leading space under
    /// `--sdiff-merge-assist`).
    pub(crate) fn message(&mut self, text: &str) {
        if self.opts.sdiff_merge_assist {
            let _ = self.io.stdout.write_all(b" ");
        }
        let _ = self.io.stdout.write_all(text.as_bytes());
    }

    fn perror(&mut self, name: &str, reason: &str) {
        let _ = writeln!(self.io.stderr, "{PROG}: {name}: {reason}");
    }

    fn label_or_name<'a>(&'a self, cmp: &'a Cmp<'_>, f: usize) -> &'a str {
        self.opts.file_label[f]
            .as_deref()
            .unwrap_or(&cmp.file[f].name)
    }

    pub(crate) fn compare_files(
        &mut self,
        parent: Option<&Cmp<'_>>,
        name0: Option<&str>,
        name1: Option<&str>,
    ) -> Result<u32, Fatal> {
        let ctx = self.ctx;
        let opts = self.opts;

        if !((name0.is_some() && name1.is_some())
            || (opts.unidirectional_new_file && name1.is_some())
            || opts.new_file)
        {
            let name = name0.or(name1).unwrap_or_default();
            let dir = parent
                .map(|p| p.file[usize::from(name0.is_none())].name.clone())
                .unwrap_or_default();
            let msg = tr!(
                ctx,
                "command.diff.only_in",
                "Only in {dir}: {name}",
                dir = dir,
                name = name
            );
            self.message(&format!("{msg}\n"));
            return Ok(1);
        }

        let desc0 = if name0.is_some() {
            Desc::Unopened
        } else {
            Desc::Nonexistent
        };
        let desc1 = if name1.is_some() {
            Desc::Unopened
        } else {
            Desc::Nonexistent
        };
        let n0 = name0.or(name1).unwrap_or_default().to_string();
        let n1 = name1.or(name0).unwrap_or_default().to_string();
        let (full0, full1) = match parent {
            None => (n0.clone(), n1.clone()),
            Some(p) => (
                file_name_concat(&p.file[0].name, &n0),
                file_name_concat(&p.file[1].name, &n1),
            ),
        };

        let mut cmp = Cmp {
            parent,
            file: [
                FileSlot {
                    name: full0,
                    desc: desc0,
                    stat: Stat::empty(Kind::Regular),
                },
                FileSlot {
                    name: full1,
                    desc: desc1,
                    stat: Stat::empty(Kind::Regular),
                },
            ],
        };

        // Stat the files.
        for f in 0..2 {
            if cmp.file[f].desc == Desc::Nonexistent {
                continue;
            }
            if f == 1 && cmp.file[1].name == cmp.file[0].name {
                cmp.file[1].desc = cmp.file[0].desc.clone();
                cmp.file[1].stat = cmp.file[0].stat.clone();
            } else if cmp.file[f].name == "-" {
                cmp.file[f].desc = Desc::Stdin;
                cmp.file[f].stat = Stat {
                    kind: Kind::Fifo,
                    size: 0,
                    mtime: now_epoch(),
                    id: None,
                };
            } else {
                match stat_path(ctx, &cmp.file[f].name, opts.no_dereference_symlinks) {
                    Ok(st) => cmp.file[f].stat = st,
                    Err((reason, enoent)) => cmp.file[f].desc = Desc::Error(reason, enoent),
                }
            }
        }

        // -N / -P: a top-level operand that does not exist while its
        // counterpart does is treated as empty.
        for f in 0..2 {
            if opts.new_file || (f == 0 && opts.unidirectional_new_file) {
                let other = &cmp.file[1 - f].desc;
                if let Desc::Error(_, true) = cmp.file[f].desc {
                    if parent.is_none() && matches!(other, Desc::Unopened | Desc::Stdin) {
                        cmp.file[f].desc = Desc::Nonexistent;
                    }
                }
            }
        }
        for f in 0..2 {
            if cmp.file[f].desc == Desc::Nonexistent {
                let kind = cmp.file[1 - f].stat.kind;
                cmp.file[f].stat = Stat::empty(kind);
            }
        }

        let mut status = 0u32;
        for f in 0..2 {
            if let Desc::Error(reason, _) = &cmp.file[f].desc {
                let (name, reason) = (cmp.file[f].name.clone(), reason.clone());
                self.perror(&name, &reason);
                status = 2;
            }
        }

        if status == 0 && parent.is_none() && !opts.no_directory && cmp.dir_p(0) != cmp.dir_p(1) {
            // DIR FILE: compare DIR/basename(FILE) with FILE.
            let fnm_arg = usize::from(cmp.dir_p(0));
            let dir_arg = 1 - fnm_arg;
            let fnm = cmp.file[fnm_arg].name.clone();
            let dir = cmp.file[dir_arg].name.clone();
            let filename = dirs::find_dir_file_pathname(self, &dir, last_component(&fnm));
            cmp.file[dir_arg].name = filename.clone();
            if fnm == "-" {
                let msg = tr!(
                    ctx,
                    "command.diff.error.dash_to_directory",
                    "cannot compare '-' to a directory"
                );
                fatal(self.io, &msg);
                return Err(Fatal);
            }
            match stat_path(ctx, &filename, opts.no_dereference_symlinks) {
                Ok(st) => cmp.file[dir_arg].stat = st,
                Err((reason, _)) => {
                    self.perror(&filename, &reason);
                    status = 2;
                }
            }
        }

        let same_files = cmp.file[0].desc != Desc::Nonexistent
            && cmp.file[1].desc != Desc::Nonexistent
            && (cmp.file[0].name == cmp.file[1].name
                || (cmp.file[0].stat.id.is_some() && cmp.file[0].stat.id == cmp.file[1].stat.id));

        if status != 0 {
            // One of the files should exist but does not.
        } else if cmp.file[0].desc == Desc::Nonexistent && cmp.file[1].desc == Desc::Nonexistent {
            // Neither file "exists", so there's nothing to compare.
        } else if same_files && opts.no_diff_means_no_output {
            // The same physical file: identical without reading.
        } else if cmp.dir_p(0) && cmp.dir_p(1) {
            if opts.style == Style::Ifdef {
                let msg = tr!(
                    ctx,
                    "command.diff.error.ifdef_directories",
                    "-D option not supported with directories"
                );
                fatal(self.io, &msg);
                return Err(Fatal);
            }
            if parent.is_some() && !opts.recursive {
                let msg = tr!(
                    ctx,
                    "command.diff.common_subdirectories",
                    "Common subdirectories: {dir0} and {dir1}",
                    dir0 = cmp.file[0].name,
                    dir1 = cmp.file[1].name
                );
                self.message(&format!("{msg}\n"));
            } else {
                status = dirs::diff_dirs(self, &cmp)?;
            }
        } else if cmp.dir_p(0)
            || cmp.dir_p(1)
            || (parent.is_some()
                && !(matches!(cmp.file[0].stat.kind, Kind::Regular | Kind::Symlink)
                    && matches!(cmp.file[1].stat.kind, Kind::Regular | Kind::Symlink)))
        {
            if cmp.file[0].desc == Desc::Nonexistent || cmp.file[1].desc == Desc::Nonexistent {
                if (cmp.dir_p(0) || cmp.dir_p(1))
                    && opts.recursive
                    && (opts.new_file
                        || (opts.unidirectional_new_file && cmp.file[0].desc == Desc::Nonexistent))
                {
                    status = dirs::diff_dirs(self, &cmp)?;
                } else {
                    let dir = parent
                        .map(|p| {
                            p.file[usize::from(cmp.file[0].desc == Desc::Nonexistent)]
                                .name
                                .clone()
                        })
                        .unwrap_or_default();
                    let msg = tr!(
                        ctx,
                        "command.diff.only_in",
                        "Only in {dir}: {name}",
                        dir = dir,
                        name = n0
                    );
                    self.message(&format!("{msg}\n"));
                    status = 1;
                }
            } else {
                self.different_types(&cmp);
                status = 1;
            }
        } else if cmp.file[0].stat.kind == Kind::Symlink || cmp.file[1].stat.kind == Kind::Symlink {
            // Only reachable under --no-dereference.
            if cmp.file[0].stat.kind == Kind::Symlink && cmp.file[1].stat.kind == Kind::Symlink {
                let mut values = [String::new(), String::new()];
                for (value, slot) in values.iter_mut().zip(cmp.file.iter()) {
                    match fs_win::read_symlink_target(&fs_win::api_path(ctx, &slot.name)) {
                        Some(v) => *value = v,
                        None => {
                            self.perror(&slot.name, "Invalid argument");
                            status = 2;
                            break;
                        }
                    }
                }
                if status == 0 && values[0] != values[1] {
                    let msg = tr!(
                        ctx,
                        "command.diff.symlinks_differ",
                        "Symbolic links {name0} and {name1} differ",
                        name0 = cmp.file[0].name,
                        name1 = cmp.file[1].name
                    );
                    self.message(&format!("{msg}\n"));
                    status = 1;
                }
            } else {
                self.different_types(&cmp);
                status = 1;
            }
        } else if opts.files_can_be_treated_as_binary
            && cmp.file[0].stat.kind == Kind::Regular
            && cmp.file[1].stat.kind == Kind::Regular
            && cmp.file[0].stat.size != cmp.file[1].stat.size
            && 0 < cmp.file[0].stat.size
            && 0 < cmp.file[1].stat.size
        {
            let msg = tr!(
                ctx,
                "command.diff.files_differ",
                "Files {name0} and {name1} differ",
                name0 = self.label_or_name(&cmp, 0),
                name1 = self.label_or_name(&cmp, 1)
            );
            self.message(&format!("{msg}\n"));
            status = 1;
        } else {
            status = self.diff_2_files(&cmp, same_files)?;
        }

        if status == 0 {
            if opts.report_identical_files && !cmp.dir_p(0) {
                let msg = tr!(
                    ctx,
                    "command.diff.files_identical",
                    "Files {name0} and {name1} are identical",
                    name0 = self.label_or_name(&cmp, 0),
                    name1 = self.label_or_name(&cmp, 1)
                );
                self.message(&format!("{msg}\n"));
            }
        } else {
            let _ = self.io.stdout.flush();
        }
        Ok(status)
    }

    fn different_types(&mut self, cmp: &Cmp<'_>) {
        let ctx = self.ctx;
        let msg = tr!(
            ctx,
            "command.diff.different_types",
            "File {name0} is a {type0} while file {name1} is a {type1}",
            name0 = self.label_or_name(cmp, 0),
            type0 = cmp.file[0].stat.file_type(ctx),
            name1 = self.label_or_name(cmp, 1),
            type1 = cmp.file[1].stat.file_type(ctx)
        );
        self.message(&format!("{msg}\n"));
    }

    /// Read one operand; `Err` is the GNU perror reason.
    fn read_operand(&mut self, slot: &FileSlot) -> Result<Vec<u8>, String> {
        match slot.desc {
            Desc::Nonexistent => Ok(Vec::new()),
            Desc::Stdin => {
                let mut v = Vec::new();
                self.io
                    .stdin
                    .read_to_end(&mut v)
                    .map_err(|e| crate::fsutil::reason(&e).to_string())?;
                Ok(v)
            }
            _ => std::fs::read(fs_win::api_path(self.ctx, &slot.name))
                .map_err(|e| crate::fsutil::reason(&e).to_string()),
        }
    }

    /// GNU `briefly_report`.
    fn briefly_report(&mut self, changes: bool, cmp: &Cmp<'_>) {
        if !changes {
            return;
        }
        let ctx = self.ctx;
        let (name0, name1) = (
            self.label_or_name(cmp, 0).to_string(),
            self.label_or_name(cmp, 1).to_string(),
        );
        let msg = if self.opts.brief {
            tr!(
                ctx,
                "command.diff.files_differ",
                "Files {name0} and {name1} differ",
                name0 = name0,
                name1 = name1
            )
        } else {
            tr!(
                ctx,
                "command.diff.binary_files_differ",
                "Binary files {name0} and {name1} differ",
                name0 = name0,
                name1 = name1
            )
        };
        self.message(&format!("{msg}\n"));
    }

    /// GNU `analyze.c:diff_2_files`.
    fn diff_2_files(&mut self, cmp: &Cmp<'_>, same_files: bool) -> Result<u32, Fatal> {
        let opts = self.opts;
        let shared =
            same_files || (cmp.file[0].desc == Desc::Stdin && cmp.file[1].desc == Desc::Stdin);

        let raw0 = match self.read_operand(&cmp.file[0]) {
            Ok(v) => v,
            Err(reason) => {
                let name = cmp.file[0].name.clone();
                self.perror(&name, &reason);
                return Ok(2);
            }
        };
        let raw1 = if shared {
            None
        } else {
            match self.read_operand(&cmp.file[1]) {
                Ok(v) => Some(v),
                Err(reason) => {
                    let name = cmp.file[1].name.clone();
                    self.perror(&name, &reason);
                    return Ok(2);
                }
            }
        };

        let sniff = |b: &[u8]| b[..b.len().min(BINARY_SNIFF_BYTES)].contains(&0);
        let appears_binary = opts.files_can_be_treated_as_binary
            || (!opts.text && (sniff(&raw0) || raw1.as_deref().is_some_and(sniff)));

        if appears_binary {
            let changes = match &raw1 {
                None => false,
                Some(r1) => *r1 != raw0,
            };
            self.briefly_report(changes, cmp);
            return Ok(u32::from(changes));
        }

        let t0 = FileText::new(raw0, opts.strip_trailing_cr);
        let t1_owned = raw1.map(|r| FileText::new(r, opts.strip_trailing_cr));
        let t1: &FileText = t1_owned.as_ref().unwrap_or(&t0);

        let build = de::BuildOptions {
            equivalence: opts.equivalence,
            robust: opts.style.robust(),
            horizon_lines: usize::try_from(opts.horizon_lines).unwrap_or(usize::MAX),
        };
        let mut comparison = Comparison::new(&t0, t1, &build);
        let script: Vec<Change> = comparison.analyze(
            opts.minimal,
            opts.speed_large_files,
            opts.style == Style::Ed,
        );

        let changes = if opts.ignore_blank_lines || !opts.ignore_regexps.is_empty() {
            script.iter().any(|c| {
                output::analyze_hunk(opts, &comparison, std::slice::from_ref(c)).changes != 0
            })
        } else {
            !script.is_empty()
        };

        let mut status = u32::from(changes);
        if opts.brief {
            self.briefly_report(changes, cmp);
        } else if changes || !opts.no_diff_means_no_output {
            let names = [
                self.label_or_name(cmp, 0).to_string(),
                self.label_or_name(cmp, 1).to_string(),
            ];
            let mtimes = [cmp.file[0].stat.mtime, cmp.file[1].stat.mtime];
            let mut printer =
                output::Printer::new(self, &comparison, names, mtimes, cmp.parent.is_some());
            printer.print_script(script);
        }

        if !opts.style.robust() {
            for f in 0..2 {
                let missing = if f == 0 {
                    t0.missing_newline
                } else {
                    t1.missing_newline
                };
                if missing {
                    let name = self.label_or_name(cmp, f).to_string();
                    let ctx = self.ctx;
                    let msg = tr!(ctx, "command.diff.no_newline", "No newline at end of file");
                    let _ = writeln!(self.io.stderr, "{PROG}: {name}: {msg}\n");
                    status = 2;
                }
            }
        }
        Ok(status)
    }
}
