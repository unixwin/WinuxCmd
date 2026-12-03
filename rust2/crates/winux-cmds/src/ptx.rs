//! `ptx` — GNU coreutils `ptx` (probe base: coreutils 9.4 on WSL, the gate
//! oracle). The permuted index is computed with ptx.c's own data flow, so
//! the dumb-terminal, roff and TeX outputs are byte-identical with GNU
//! (#1906; the 1.x C++ subset was line-bound with a `width/2` grid).
//!
//! What "ptx.c's data flow" means here, function by function:
//! * `find_occurs_in_text`: a keyword's context is its *sentence* in GNU
//!   mode — the end-of-sentence regexp `[.?!][]"')}]*\($\|\t\|  \)[ \t\n]*`
//!   delimits contexts, so a multi-line text without sentence punctuation is
//!   one context and the before/after fields cross line ends. `-G` and `-r`
//!   use lines; `-S ''` turns delimiting off (one context per file).
//!   Words are runs of `isalpha` bytes (C/C.UTF-8 locale: ASCII letters),
//!   non-blank runs under `-G`, or everything outside the `-b` break file.
//! * `sort_found_occurs`: byte order; `-f` folds through `toupper`, so
//!   `_x` sorts after `a` (a lower-case fold would put it first); equal keys
//!   keep input order.
//! * `fix_output_parameters` + `define_all_fields`: signed field arithmetic
//!   ported verbatim. The keyword column is `width/2 + gap`: without
//!   references the dumb line still prints the (empty) reference field and
//!   its gap. At small widths the keyword itself is never cut (the keyafter
//!   loop only *extends* the key), and a before field that skipped to the
//!   keyword can end up shorter than empty, which the padding absorbs.
//!   Context that does not fit is wrapped: the right context continues as a
//!   `tail` field at the line start and the left context as a `head` field
//!   at the line end, each with its own truncation flag.
//! * `output_one_{dumb,roff,tex}_line` + `print_field`: blanks print as one
//!   space, roff doubles `"`, TeX escapes `$%&#_`, `{}` and `\`.
//! * Options: `-g`/`-w` are `xstrtoimax` base 0 (`0x14`, `010` accepted,
//!   trailing bytes refused); `-F/-S/-W` go through `unescape_string`;
//!   `-i/-o` hold one word per line; `-t` is a no-op ("Yet to understand"
//!   in 9.4); `-G` defaults to roff output, takes `INPUT [OUTPUT]` and
//!   refuses a third operand; `--format` is gnulib argmatch (an empty value
//!   is ambiguous).
//! * Errors: `ptx: FILE: reason` for unreadable input/break/word files,
//!   `invalid gap width: 'V'`, `invalid line width: 'V'`, the argmatch block.
//!
//! Documented deviations (kept out of `strict` gate rows):
//! * `-S`/`-W` regexps are applied when they are literal strings — no
//!   Emacs-syntax operator among `\ . * + ? [ ^ $` — which covers the
//!   common `-S '\n'` line-context idiom; a pattern with operators falls
//!   back to the default sentence / word rule (GNU compiles it with
//!   re_compile_pattern).
//! * Diagnostics use ASCII quotes (GNU's C-locale spelling; GNU's quote()
//!   prints curly quotes under a UTF-8 locale).
//! * The `-C/--copyright` WinuxCmd extension prints the product banner
//!   (GNU has no such option; win-classified).

use std::cmp::Ordering;
use std::ffi::OsString;
use std::io::Write;

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{tr, CmdResult, Ctx, Io};

const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('A'),
        long: "auto-reference",
        takes_value: false,
    },
    // [EXT] WinuxCmd extension; GNU ptx has no -C/--copyright.
    OptSpec {
        short: Some('C'),
        long: "copyright",
        takes_value: false,
    },
    OptSpec {
        short: Some('G'),
        long: "traditional",
        takes_value: false,
    },
    OptSpec {
        short: Some('F'),
        long: "flag-truncation",
        takes_value: true,
    },
    OptSpec {
        short: Some('M'),
        long: "macro-name",
        takes_value: true,
    },
    // -O/-T have no long spelling of their own in ptx.c (the long form is
    // --format=roff|tex), so `--format-roff` stays unrecognized and
    // `--form` abbreviates --format unambiguously.
    OptSpec {
        short: Some('O'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: Some('R'),
        long: "right-side-refs",
        takes_value: false,
    },
    OptSpec {
        short: Some('S'),
        long: "sentence-regexp",
        takes_value: true,
    },
    OptSpec {
        short: Some('T'),
        long: "",
        takes_value: false,
    },
    OptSpec {
        short: None,
        long: "format",
        takes_value: true,
    },
    OptSpec {
        short: Some('W'),
        long: "word-regexp",
        takes_value: true,
    },
    OptSpec {
        short: Some('b'),
        long: "break-file",
        takes_value: true,
    },
    OptSpec {
        short: Some('f'),
        long: "ignore-case",
        takes_value: false,
    },
    OptSpec {
        short: Some('g'),
        long: "gap-size",
        takes_value: true,
    },
    OptSpec {
        short: Some('i'),
        long: "ignore-file",
        takes_value: true,
    },
    OptSpec {
        short: Some('o'),
        long: "only-file",
        takes_value: true,
    },
    OptSpec {
        short: Some('r'),
        long: "references",
        takes_value: false,
    },
    OptSpec {
        short: Some('t'),
        long: "typeset-mode",
        takes_value: false,
    },
    OptSpec {
        short: Some('w'),
        long: "width",
        takes_value: true,
    },
    // GNU ptx has no -h: reject it like getopt_long does.
    argopt::H_REJECT_SPEC,
];

const PTX_HELP_BODY: &str = r#"Usage: ptx [OPTION]... [INPUT]...   (without -G)
  or:  ptx -G [OPTION]... [INPUT [OUTPUT]]
Output a permuted index, including context, of the words in the input files.

With no FILE, or when FILE is -, read standard input.

Mandatory arguments to long options are mandatory for short options too.
  -A, --auto-reference           output automatically generated references
  -G, --traditional              behave more like System V 'ptx'
  -F, --flag-truncation=STRING   use STRING for flagging line truncations.
                                 The default is '/'
  -M, --macro-name=STRING        macro name to use instead of 'xx'
  -O, --format=roff              generate output as roff directives
  -R, --right-side-refs          put references at right, not counted in -w
  -S, --sentence-regexp=REGEXP   for end of lines or end of sentences
  -T, --format=tex               generate output as TeX directives
  -W, --word-regexp=REGEXP       use REGEXP to match each keyword
  -b, --break-file=FILE          word break characters in this FILE
  -f, --ignore-case              fold lower case to upper case for sorting
  -g, --gap-size=NUMBER          gap size in columns between output fields
  -i, --ignore-file=FILE         read ignore word list from FILE
  -o, --only-file=FILE           read only word list from this FILE
  -r, --references               first field of each line is a reference
  -t, --typeset-mode               - not implemented -
  -w, --width=NUMBER             output width in columns, reference excluded
      --help        display this help and exit
      --version     output version information and exit

"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputFormat {
    Dumb,
    Roff,
    Tex,
}

/// `--format` values (ptx.c format_args/format_vals).
const FORMAT_ARGS: [(&str, OutputFormat); 2] =
    [("roff", OutputFormat::Roff), ("tex", OutputFormat::Tex)];

/// How a context ends (ptx.c `context_regex`).
enum ContextRule {
    /// The GNU-mode default: end of sentence.
    Sentence,
    /// A literal separator: `\n` under -G/-r, or a literal `-S`.
    Literal(Vec<u8>),
    /// `-S ''`: no separator, each file is one context.
    Unbounded,
}

/// How a keyword is recognised (ptx.c `word_regex` / `word_fastmap`).
enum WordRule {
    Fastmap(Box<[bool; 256]>),
    /// A literal `-W`: every occurrence is a keyword.
    Literal(Vec<u8>),
}

/// A keyword occurrence (ptx.c OCCURS). Offsets are absolute positions in
/// the file's buffer: `left`/`right` bound the context, `reference` is the
/// line count (-A) or the reference field's start (-r).
struct Occurrence {
    file: usize,
    key_start: usize,
    key_len: usize,
    left: usize,
    right: usize,
    reference: i64,
}

/// The scan state ptx.c keeps in globals across input files.
#[derive(Default)]
struct ScanTotals {
    total_line_count: i64,
    maximum_word_length: i64,
    reference_max_width: i64,
}

/// Everything the options decide (ptx.c's option globals).
struct Settings {
    gnu_extensions: bool,
    auto_reference: bool,
    input_reference: bool,
    right_reference: bool,
    ignore_case: bool,
    output_format: OutputFormat,
    gap_size: i64,
    line_width: i64,
    /// `None` when -F gave the empty string (no truncation marks).
    truncation: Option<Vec<u8>>,
    macro_name: Vec<u8>,
    context: ContextRule,
    word: WordRule,
    ignore_table: Option<Vec<Vec<u8>>>,
    only_table: Option<Vec<Vec<u8>>>,
}

/// The output geometry fix_output_parameters derives.
struct Layout {
    half_line_width: i64,
    before_max_width: i64,
    keyafter_max_width: i64,
    truncation_length: i64,
    reference_max_width: i64,
}

/// A field as a half-open byte range of a buffer; `start >= end` prints
/// nothing (ptx.c also lets a field end *before* it starts).
#[derive(Clone, Copy, Default)]
struct Field {
    start: i64,
    end: i64,
}

impl Field {
    fn len(self) -> i64 {
        self.end - self.start
    }
}

/// All output fields of one occurrence (define_all_fields).
struct Fields {
    tail: Field,
    tail_truncation: bool,
    before: Field,
    before_truncation: bool,
    keyafter: Field,
    keyafter_truncation: bool,
    head: Field,
    head_truncation: bool,
    reference: Vec<u8>,
}

fn is_c_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn fold(b: u8, ignore_case: bool) -> u8 {
    if ignore_case {
        b.to_ascii_uppercase()
    } else {
        b
    }
}

/// ptx.c compare_words: folded bytes, then the shorter word first.
fn compare_words(a: &[u8], b: &[u8], ignore_case: bool) -> Ordering {
    for (&x, &y) in a.iter().zip(b) {
        let order = fold(x, ignore_case).cmp(&fold(y, ignore_case));
        if order != Ordering::Equal {
            return order;
        }
    }
    a.len().cmp(&b.len())
}

/// ptx.c unescape_string: `\xHHH`, `\0OOO`, `\a\b\f\n\r\t\v`, `\c` cuts the
/// rest, a lone trailing backslash is dropped, anything else keeps its
/// backslash. The result is a C string, so it ends at the first NUL.
fn unescape(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] != b'\\' {
            out.push(text[i]);
            i += 1;
            continue;
        }
        i += 1;
        match text.get(i) {
            Some(b'x') => {
                i += 1;
                let mut value: u32 = 0;
                let mut length = 0;
                while length < 3 && i < text.len() && text[i].is_ascii_hexdigit() {
                    value = value * 16 + (text[i] as char).to_digit(16).unwrap_or(0);
                    i += 1;
                    length += 1;
                }
                if length == 0 {
                    out.extend_from_slice(b"\\x");
                } else {
                    out.push(value as u8);
                }
            }
            Some(b'0') => {
                i += 1;
                let mut value: u32 = 0;
                let mut length = 0;
                while length < 3 && i < text.len() && (b'0'..=b'7').contains(&text[i]) {
                    value = value * 8 + u32::from(text[i] - b'0');
                    i += 1;
                    length += 1;
                }
                out.push(value as u8);
            }
            Some(&c @ (b'a' | b'b' | b'f' | b'n' | b'r' | b't' | b'v')) => {
                out.push(match c {
                    b'a' => 0x07,
                    b'b' => 0x08,
                    b'f' => 0x0c,
                    b'n' => b'\n',
                    b'r' => b'\r',
                    b't' => b'\t',
                    _ => 0x0b,
                });
                i += 1;
            }
            Some(b'c') => i = text.len(),
            None => {}
            Some(&c) => {
                out.push(b'\\');
                out.push(c);
                i += 1;
            }
        }
    }
    if let Some(nul) = out.iter().position(|&b| b == 0) {
        out.truncate(nul);
    }
    out
}

/// gnulib `xstrtoimax (arg, NULL, 0, &v, "") == LONGINT_OK`: strtoimax in
/// base 0 (leading white space, a sign, `0x` hex, `0` octal) with nothing
/// after the number and no overflow.
fn parse_c_intmax(text: &str) -> Option<i64> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() && is_c_space(b[i]) {
        i += 1;
    }
    let negative = i < b.len() && b[i] == b'-';
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    let radix: u32 = if b.len() > i + 2
        && b[i] == b'0'
        && (b[i + 1] | 0x20) == b'x'
        && b[i + 2].is_ascii_hexdigit()
    {
        i += 2;
        16
    } else if i < b.len() && b[i] == b'0' {
        8
    } else {
        10
    };
    let digits_start = i;
    let mut magnitude: u64 = 0;
    while i < b.len() {
        let Some(digit) = (b[i] as char).to_digit(radix) else {
            break;
        };
        magnitude = magnitude
            .checked_mul(u64::from(radix))?
            .checked_add(u64::from(digit))?;
        i += 1;
    }
    if i == digits_start || i != b.len() {
        return None;
    }
    if negative {
        if magnitude > i64::MAX as u64 + 1 {
            return None;
        }
        Some((magnitude as i64).wrapping_neg())
    } else {
        i64::try_from(magnitude).ok()
    }
}

/// gnulib argmatch over FORMAT_ARGS: exact or unambiguous prefix;
/// `Err(true)` is ambiguous (an empty value prefixes both), `Err(false)`
/// invalid.
fn match_format(value: &str) -> Result<OutputFormat, bool> {
    let mut hit = None;
    let mut ambiguous = false;
    for (name, format) in FORMAT_ARGS {
        if name == value {
            return Ok(format);
        }
        if name.starts_with(value) {
            match hit {
                None => hit = Some(format),
                Some(previous) if previous == format => {}
                Some(_) => ambiguous = true,
            }
        }
    }
    if ambiguous {
        return Err(true);
    }
    hit.ok_or(false)
}

fn write_format_error(io: &mut Io, ctx: &Ctx, value: &str, ambiguous: bool) {
    let headline = if ambiguous {
        tr!(
            ctx,
            "command.ptx.error.ambiguous_argument",
            "ambiguous argument '{value}' for '{option}'",
            value = value,
            option = "--format"
        )
    } else {
        tr!(
            ctx,
            "command.ptx.error.invalid_argument",
            "invalid argument '{value}' for '{option}'",
            value = value,
            option = "--format"
        )
    };
    let valid = tr!(
        ctx,
        "command.ptx.error.valid_arguments",
        "Valid arguments are:"
    );
    let _ = writeln!(
        io.stderr,
        "ptx: {headline}\n{valid}\n  - 'roff'\n  - 'tex'\n{}",
        winux_core::try_help(ctx, "ptx")
    );
}

/// The getopt-time validation of ptx.c's main loop: a bad `-g`, `-w` or
/// `--format` value exits at its own argv position.
fn validate_value(key: &str, value: &str, io: &mut Io, ctx: &Ctx, _prog: &str) -> Option<u32> {
    let valid_width = || parse_c_intmax(value).is_some_and(|v| v > 0);
    match key {
        "gap-size" if !valid_width() => {
            let msg = tr!(
                ctx,
                "command.ptx.error.invalid_gap_width",
                "invalid gap width: '{value}'",
                value = value
            );
            let _ = writeln!(io.stderr, "ptx: {msg}");
            Some(1)
        }
        "width" if !valid_width() => {
            let msg = tr!(
                ctx,
                "command.ptx.error.invalid_line_width",
                "invalid line width: '{value}'",
                value = value
            );
            let _ = writeln!(io.stderr, "ptx: {msg}");
            Some(1)
        }
        "format" => match match_format(value) {
            Ok(_) => None,
            Err(ambiguous) => {
                write_format_error(io, ctx, value, ambiguous);
                Some(1)
            }
        },
        _ => None,
    }
}

/// An Emacs-syntax regexp without operators matches itself.
fn is_literal_regexp(pattern: &[u8]) -> bool {
    !pattern
        .iter()
        .any(|b| matches!(b, b'\\' | b'.' | b'*' | b'+' | b'?' | b'[' | b'^' | b'$'))
}

/// `pattern` at `pos`, ending at or before `limit` (re_match of a literal,
/// through the -f translate table).
fn literal_at(text: &[u8], pos: usize, limit: usize, pattern: &[u8], ignore_case: bool) -> bool {
    pos + pattern.len() <= limit
        && text[pos..pos + pattern.len()]
            .iter()
            .zip(pattern)
            .all(|(&t, &p)| fold(t, ignore_case) == fold(p, ignore_case))
}

/// Leftmost occurrence of `pattern` in `[from, limit)` (re_search).
fn find_literal(
    text: &[u8],
    from: usize,
    limit: usize,
    pattern: &[u8],
    ignore_case: bool,
) -> Option<usize> {
    (from..limit).find(|&pos| literal_at(text, pos, limit, pattern, ignore_case))
}

/// End of the leftmost match of ptx.c's default context regexp
/// `[.?!][]"')}]*\($\|\t\|  \)[ \t\n]*` at or after `from`. The closers
/// can only be followed by the terminator after their maximal run, and the
/// trailing blank run absorbs the terminator itself, so the longest match
/// ends after every blank that follows. `$` matches at the end of the
/// buffer and before a newline (re_compile_pattern sets newline_anchor).
fn sentence_end(text: &[u8], from: usize) -> Option<usize> {
    let end = text.len();
    (from..end).find_map(|p| {
        if !matches!(text[p], b'.' | b'?' | b'!') {
            return None;
        }
        let mut q = p + 1;
        while q < end && matches!(text[q], b']' | b'"' | b'\'' | b')' | b'}') {
            q += 1;
        }
        let terminated = q == end
            || text[q] == b'\n'
            || text[q] == b'\t'
            || (text[q] == b' ' && q + 1 < end && text[q + 1] == b' ');
        if !terminated {
            return None;
        }
        while q < end && matches!(text[q], b' ' | b'\t' | b'\n') {
            q += 1;
        }
        Some(q)
    })
}

impl Settings {
    /// Where the context that starts at `cursor` ends (the next one starts).
    fn next_context_start(&self, text: &[u8], cursor: usize) -> usize {
        match &self.context {
            ContextRule::Sentence => sentence_end(text, cursor).unwrap_or(text.len()),
            ContextRule::Literal(pattern) => {
                find_literal(text, cursor, text.len(), pattern, self.ignore_case)
                    .map_or(text.len(), |start| start + pattern.len())
            }
            ContextRule::Unbounded => text.len(),
        }
    }

    /// The next keyword in `[cursor, limit)`.
    fn next_word(&self, text: &[u8], cursor: usize, limit: usize) -> Option<(usize, usize)> {
        match &self.word {
            WordRule::Fastmap(map) => {
                let start = (cursor..limit).find(|&i| map[text[i] as usize])?;
                let end = (start..limit)
                    .find(|&i| !map[text[i] as usize])
                    .unwrap_or(limit);
                Some((start, end))
            }
            WordRule::Literal(pattern) => {
                find_literal(text, cursor, limit, pattern, self.ignore_case)
                    .map(|start| (start, start + pattern.len()))
            }
        }
    }

    /// ptx.c SKIP_SOMETHING: one whole word, or one byte.
    fn skip_something(&self, text: &[u8], cursor: &mut i64, limit: i64) {
        let at = *cursor as usize;
        match &self.word {
            WordRule::Fastmap(map) => {
                if at < text.len() && map[text[at] as usize] {
                    while *cursor < limit && map[text[*cursor as usize] as usize] {
                        *cursor += 1;
                    }
                } else {
                    *cursor += 1;
                }
            }
            WordRule::Literal(pattern) => {
                if literal_at(text, at, limit.max(0) as usize, pattern, self.ignore_case) {
                    *cursor += pattern.len() as i64;
                } else {
                    *cursor += 1;
                }
            }
        }
    }

    fn table_contains(table: &[Vec<u8>], word: &[u8], ignore_case: bool) -> bool {
        table
            .binary_search_by(|probe| compare_words(probe, word, ignore_case))
            .is_ok()
    }

    /// ptx.c find_occurs_in_text for one buffer.
    fn find_occurs(
        &self,
        file: usize,
        text: &[u8],
        totals: &mut ScanTotals,
        occurs: &mut Vec<Occurrence>,
    ) {
        let end = text.len();
        let skip_non_white = |cursor: &mut usize, limit: usize| {
            while *cursor < limit && !is_c_space(text[*cursor]) {
                *cursor += 1;
            }
        };
        let skip_white = |cursor: &mut usize, limit: usize| {
            while *cursor < limit && is_c_space(text[*cursor]) {
                *cursor += 1;
            }
        };

        let mut line_start = 0usize;
        let mut line_scan = 0usize;
        let mut reference_length = 0i64;
        if self.input_reference {
            skip_non_white(&mut line_scan, end);
            reference_length = (line_scan - line_start) as i64;
            skip_white(&mut line_scan, end);
        }

        let mut cursor = 0usize;
        while cursor < end {
            let mut context_start = cursor;
            let next_context_start = self.next_context_start(text, cursor);
            let mut context_end = next_context_start;
            while context_end > context_start && is_c_space(text[context_end - 1]) {
                context_end -= 1;
            }

            while let Some((word_start, word_end)) = self.next_word(text, cursor, context_end) {
                cursor = word_start;
                if word_end == word_start {
                    cursor += 1;
                    continue;
                }
                let key_len = word_end - word_start;
                cursor += key_len;
                totals.maximum_word_length = totals.maximum_word_length.max(key_len as i64);

                if self.input_reference {
                    while line_scan < word_start {
                        if text[line_scan] == b'\n' {
                            totals.total_line_count += 1;
                            line_scan += 1;
                            line_start = line_scan;
                            skip_non_white(&mut line_scan, end);
                            reference_length = (line_scan - line_start) as i64;
                        } else {
                            line_scan += 1;
                        }
                    }
                    if line_scan > word_start {
                        continue;
                    }
                }

                let word = &text[word_start..word_end];
                if let Some(table) = &self.ignore_table {
                    if Self::table_contains(table, word, self.ignore_case) {
                        continue;
                    }
                }
                if let Some(table) = &self.only_table {
                    if !Self::table_contains(table, word, self.ignore_case) {
                        continue;
                    }
                }

                let mut reference = 0i64;
                if self.auto_reference {
                    while line_scan < word_start {
                        if text[line_scan] == b'\n' {
                            totals.total_line_count += 1;
                            line_scan += 1;
                            line_start = line_scan;
                            skip_non_white(&mut line_scan, end);
                        } else {
                            line_scan += 1;
                        }
                    }
                    reference = totals.total_line_count;
                } else if self.input_reference {
                    reference = line_start as i64;
                    totals.reference_max_width = totals.reference_max_width.max(reference_length);
                }

                if self.input_reference && line_start == context_start {
                    skip_non_white(&mut context_start, context_end);
                    skip_white(&mut context_start, context_end);
                }

                occurs.push(Occurrence {
                    file,
                    key_start: word_start,
                    key_len,
                    left: context_start,
                    right: context_end,
                    reference,
                });
            }
            cursor = next_context_start;
        }
    }

    /// ptx.c fix_output_parameters.
    fn layout(&mut self, totals: &ScanTotals, inputs: &[Input]) -> Layout {
        let mut reference_max_width = totals.reference_max_width;
        if self.auto_reference {
            reference_max_width = 0;
            for (index, input) in inputs.iter().enumerate() {
                let mut line_ordinal = input.line_count + 1;
                if index > 0 {
                    line_ordinal -= inputs[index - 1].line_count;
                }
                let width = line_ordinal.to_string().len() as i64
                    + input.name.as_ref().map_or(0, |n| n.len() as i64);
                reference_max_width = reference_max_width.max(width);
            }
            reference_max_width += 1;
        }
        if (self.auto_reference || self.input_reference) && !self.right_reference {
            self.line_width = self
                .line_width
                .saturating_sub(reference_max_width.saturating_add(self.gap_size));
        }
        if self.line_width < 0 {
            self.line_width = 0;
        }
        let half_line_width = self.line_width / 2;
        let mut before_max_width = half_line_width.saturating_sub(self.gap_size);
        let mut keyafter_max_width = half_line_width;
        let truncation_length = self.truncation.as_ref().map_or(0, |t| t.len() as i64);
        if self.gnu_extensions {
            before_max_width -= 2 * truncation_length;
            before_max_width = before_max_width.max(0);
            keyafter_max_width -= 2 * truncation_length;
        } else {
            keyafter_max_width -= 2 * truncation_length + 1;
        }
        Layout {
            half_line_width,
            before_max_width,
            keyafter_max_width,
            truncation_length,
            reference_max_width,
        }
    }

    /// ptx.c define_all_fields.
    fn define_all_fields(
        &self,
        occ: &Occurrence,
        inputs: &[Input],
        totals: &ScanTotals,
        layout: &Layout,
    ) -> Fields {
        let input = &inputs[occ.file];
        let text = input.text.as_slice();
        let buffer_end = text.len() as i64;
        let skip_white = |cursor: &mut i64, limit: i64| {
            while *cursor < limit && is_c_space(text[*cursor as usize]) {
                *cursor += 1;
            }
        };
        let skip_white_backwards = |cursor: &mut i64, start: i64| {
            while *cursor > start && is_c_space(text[(*cursor - 1) as usize]) {
                *cursor -= 1;
            }
        };
        let truncating = self.truncation.is_some();
        let gap = self.gap_size;
        let half = layout.half_line_width;
        let before_max_width = layout.before_max_width;
        let keyafter_max_width = layout.keyafter_max_width;

        // keyafter: the keyword, extended by whole words or single
        // separators while it fits; it is never cut inside the keyword.
        let key_start = occ.key_start as i64;
        let left_context_start = occ.left as i64;
        let right_context_end = occ.right as i64;
        let mut keyafter = Field {
            start: key_start,
            end: key_start + occ.key_len as i64,
        };
        let keyafter_limit = keyafter.start.saturating_add(keyafter_max_width);
        let mut cursor = keyafter.end;
        while cursor < right_context_end && cursor <= keyafter_limit {
            keyafter.end = cursor;
            self.skip_something(text, &mut cursor, right_context_end);
        }
        if cursor <= keyafter_limit {
            keyafter.end = cursor;
        }
        let mut keyafter_truncation = truncating && keyafter.end < right_context_end;
        skip_white_backwards(&mut keyafter.end, keyafter.start);

        // A wide left context is caught up with a secure backward jump.
        let jump = half.saturating_add(totals.maximum_word_length);
        let left_field_start = if key_start - left_context_start > jump {
            let mut start = key_start - jump;
            self.skip_something(text, &mut start, key_start);
            start
        } else {
            left_context_start
        };

        // before: ends at the keyword (minus blanks), advanced by words
        // until it fits.
        let mut before = Field {
            start: left_field_start,
            end: key_start,
        };
        skip_white_backwards(&mut before.end, before.start);
        while before.start.saturating_add(before_max_width) < before.end {
            self.skip_something(text, &mut before.start, before.end);
        }
        let mut before_truncation = if truncating {
            let mut probe = before.start;
            skip_white_backwards(&mut probe, 0);
            probe > left_context_start
        } else {
            false
        };
        skip_white(&mut before.start, buffer_end);

        // tail: the right context wrapped to the line start.
        let mut tail = Field::default();
        let mut tail_truncation = false;
        let tail_max_width = before_max_width
            .saturating_sub(before.len())
            .saturating_sub(gap);
        if tail_max_width > 0 {
            tail.start = keyafter.end;
            skip_white(&mut tail.start, buffer_end);
            tail.end = tail.start;
            let tail_limit = tail.start.saturating_add(tail_max_width);
            let mut cursor = tail.end;
            while cursor < right_context_end && cursor < tail_limit {
                tail.end = cursor;
                self.skip_something(text, &mut cursor, right_context_end);
            }
            if cursor < tail_limit {
                tail.end = cursor;
            }
            if tail.end > tail.start {
                keyafter_truncation = false;
                tail_truncation = truncating && tail.end < right_context_end;
            }
            skip_white_backwards(&mut tail.end, tail.start);
        }

        // head: the left context wrapped to the line end.
        let mut head = Field::default();
        let mut head_truncation = false;
        let head_max_width = keyafter_max_width
            .saturating_sub(keyafter.len())
            .saturating_sub(gap);
        if head_max_width > 0 {
            head.end = before.start;
            skip_white_backwards(&mut head.end, 0);
            head.start = left_field_start;
            while head.start.saturating_add(head_max_width) < head.end {
                self.skip_something(text, &mut head.start, head.end);
            }
            if head.end > head.start {
                before_truncation = false;
                head_truncation = truncating && head.start > left_context_start;
            }
            skip_white(&mut head.start, head.end);
        }

        let reference = if self.auto_reference {
            let mut line_ordinal = occ.reference + 1;
            if occ.file > 0 {
                line_ordinal -= inputs[occ.file - 1].line_count;
            }
            let mut text = input.name.clone().unwrap_or_default().into_bytes();
            text.extend_from_slice(format!(":{line_ordinal}").as_bytes());
            text
        } else if self.input_reference {
            let start = occ.reference as usize;
            let mut end = start;
            while (end as i64) < right_context_end && !is_c_space(text[end]) {
                end += 1;
            }
            text[start..end.max(start)].to_vec()
        } else {
            Vec::new()
        };

        Fields {
            tail,
            tail_truncation,
            before,
            before_truncation,
            keyafter,
            keyafter_truncation,
            head,
            head_truncation,
            reference,
        }
    }
}

/// One input buffer with what fix_output_parameters needs to know.
struct Input {
    /// The operand as GNU names it in references; `None` for stdin.
    name: Option<String>,
    text: Vec<u8>,
    /// ptx.c file_line_count: cumulative lines at this file's end.
    line_count: i64,
}

/// ptx.c print_field: blanks print as one space; roff doubles `"`; TeX
/// escapes its specials.
fn print_field(out: &mut dyn Write, bytes: &[u8], format: OutputFormat) -> std::io::Result<()> {
    let mut plain = 0;
    for (i, &b) in bytes.iter().enumerate() {
        let edited: &[u8] = match b {
            b'"' if format == OutputFormat::Roff => b"\"\"",
            b'$' if format == OutputFormat::Tex => b"\\$",
            b'%' if format == OutputFormat::Tex => b"\\%",
            b'&' if format == OutputFormat::Tex => b"\\&",
            b'#' if format == OutputFormat::Tex => b"\\#",
            b'_' if format == OutputFormat::Tex => b"\\_",
            b'{' if format == OutputFormat::Tex => b"$\\{$",
            b'}' if format == OutputFormat::Tex => b"$\\}$",
            b'\\' if format == OutputFormat::Tex => b"\\backslash{}",
            _ if is_c_space(b) => b" ",
            _ => continue,
        };
        out.write_all(&bytes[plain..i])?;
        out.write_all(edited)?;
        plain = i + 1;
    }
    out.write_all(&bytes[plain..])
}

fn field_bytes(text: &[u8], field: Field) -> &[u8] {
    if field.start < field.end {
        &text[field.start as usize..field.end as usize]
    } else {
        &[]
    }
}

/// ptx.c print_spaces: a non-positive count prints nothing. Streamed, so
/// an absurd -g/-w behaves like GNU (spaces until the reader stops).
fn print_spaces(out: &mut dyn Write, count: i64) -> std::io::Result<()> {
    const SPACES: [u8; 64] = [b' '; 64];
    let mut left = count.max(0) as u64;
    while left > 0 {
        let chunk = left.min(SPACES.len() as u64) as usize;
        out.write_all(&SPACES[..chunk])?;
        left -= chunk as u64;
    }
    Ok(())
}

/// `base` minus every term, saturating (ptx.c's ptrdiff_t arithmetic,
/// which only overflows for widths no output could hold anyway).
fn minus(base: i64, terms: &[i64]) -> i64 {
    terms.iter().fold(base, |acc, &t| acc.saturating_sub(t))
}

impl Settings {
    fn has_references(&self) -> bool {
        self.auto_reference || self.input_reference
    }

    /// ptx.c output_one_dumb_line.
    fn dumb_line(
        &self,
        out: &mut dyn Write,
        text: &[u8],
        f: &Fields,
        layout: &Layout,
    ) -> std::io::Result<()> {
        let format = OutputFormat::Dumb;
        let trunc = self.truncation.as_deref().unwrap_or(b"");
        let tl = layout.truncation_length;
        let flag = |on: bool| if on { tl } else { 0 };
        let gap = self.gap_size;
        let half = layout.half_line_width;
        let reference_len = f.reference.len() as i64;
        let reference_span = layout.reference_max_width.saturating_add(gap);

        if !self.right_reference {
            // Printed even without references: the empty field and its gap.
            print_field(out, &f.reference, format)?;
            if self.auto_reference {
                out.write_all(b":")?;
                print_spaces(out, minus(reference_span, &[reference_len, 1]))?;
            } else {
                print_spaces(out, minus(reference_span, &[reference_len]))?;
            }
        }

        if f.tail.start < f.tail.end {
            print_field(out, field_bytes(text, f.tail), format)?;
            if f.tail_truncation {
                out.write_all(trunc)?;
            }
            print_spaces(
                out,
                minus(
                    half,
                    &[
                        gap,
                        f.before.len(),
                        flag(f.before_truncation),
                        f.tail.len(),
                        flag(f.tail_truncation),
                    ],
                ),
            )?;
        } else {
            print_spaces(
                out,
                minus(half, &[gap, f.before.len(), flag(f.before_truncation)]),
            )?;
        }

        if f.before_truncation {
            out.write_all(trunc)?;
        }
        print_field(out, field_bytes(text, f.before), format)?;
        print_spaces(out, gap)?;

        print_field(out, field_bytes(text, f.keyafter), format)?;
        if f.keyafter_truncation {
            out.write_all(trunc)?;
        }

        if f.head.start < f.head.end {
            print_spaces(
                out,
                minus(
                    half,
                    &[
                        f.keyafter.len(),
                        flag(f.keyafter_truncation),
                        f.head.len(),
                        flag(f.head_truncation),
                    ],
                ),
            )?;
            if f.head_truncation {
                out.write_all(trunc)?;
            }
            print_field(out, field_bytes(text, f.head), format)?;
        } else if self.has_references() && self.right_reference {
            print_spaces(
                out,
                minus(half, &[f.keyafter.len(), flag(f.keyafter_truncation)]),
            )?;
        }

        if self.has_references() && self.right_reference {
            print_spaces(out, gap)?;
            print_field(out, &f.reference, format)?;
        }
        out.write_all(b"\n")
    }

    /// ptx.c output_one_roff_line.
    fn roff_line(&self, out: &mut dyn Write, text: &[u8], f: &Fields) -> std::io::Result<()> {
        let format = OutputFormat::Roff;
        let trunc = self.truncation.as_deref().unwrap_or(b"");
        let mark = |on: bool| if on { trunc } else { b"" as &[u8] };
        out.write_all(b".")?;
        out.write_all(&self.macro_name)?;
        out.write_all(b" \"")?;
        print_field(out, field_bytes(text, f.tail), format)?;
        out.write_all(mark(f.tail_truncation))?;
        out.write_all(b"\" \"")?;
        out.write_all(mark(f.before_truncation))?;
        print_field(out, field_bytes(text, f.before), format)?;
        out.write_all(b"\" \"")?;
        print_field(out, field_bytes(text, f.keyafter), format)?;
        out.write_all(mark(f.keyafter_truncation))?;
        out.write_all(b"\" \"")?;
        out.write_all(mark(f.head_truncation))?;
        print_field(out, field_bytes(text, f.head), format)?;
        out.write_all(b"\"")?;
        if self.has_references() {
            out.write_all(b" \"")?;
            print_field(out, &f.reference, format)?;
            out.write_all(b"\"")?;
        }
        out.write_all(b"\n")
    }

    /// ptx.c output_one_tex_line: the keyafter field splits into the key
    /// (one SKIP_SOMETHING) and the rest; TeX prints no truncation marks.
    fn tex_line(&self, out: &mut dyn Write, text: &[u8], f: &Fields) -> std::io::Result<()> {
        let format = OutputFormat::Tex;
        let mut key_end = f.keyafter.start;
        self.skip_something(text, &mut key_end, f.keyafter.end);
        let key = Field {
            start: f.keyafter.start,
            end: key_end,
        };
        let after = Field {
            start: key_end,
            end: f.keyafter.end,
        };
        out.write_all(b"\\")?;
        out.write_all(&self.macro_name)?;
        out.write_all(b" {")?;
        print_field(out, field_bytes(text, f.tail), format)?;
        out.write_all(b"}{")?;
        print_field(out, field_bytes(text, f.before), format)?;
        out.write_all(b"}{")?;
        print_field(out, field_bytes(text, key), format)?;
        out.write_all(b"}{")?;
        print_field(out, field_bytes(text, after), format)?;
        out.write_all(b"}{")?;
        print_field(out, field_bytes(text, f.head), format)?;
        out.write_all(b"}")?;
        if self.has_references() {
            out.write_all(b"{")?;
            print_field(out, &f.reference, format)?;
            out.write_all(b"}")?;
        }
        out.write_all(b"\n")
    }
}

/// Read an input operand (`None` = stdin) the way swallow_file_in_memory
/// does; the error is ptx.c's `quotef (name): strerror`.
fn swallow(name: Option<&str>, io: &mut Io, ctx: &Ctx) -> Result<Vec<u8>, String> {
    match name {
        None => {
            let mut buf = Vec::new();
            io.stdin
                .read_to_end(&mut buf)
                .map(|_| buf)
                .map_err(|e| format!("-: {}", fsutil::reason(&e)))
        }
        Some(file) => fsutil::read_operand_all(ctx, file).map_err(|e| {
            format!(
                "{}: {}",
                fsutil::quotef(file),
                fsutil::gnu_open_reason(ctx, file, &e, false)
            )
        }),
    }
}

/// ptx.c digest_word_file: one word per line, sorted with compare_words;
/// an empty table disables the filter.
fn word_table(content: &[u8], ignore_case: bool) -> Option<Vec<Vec<u8>>> {
    let mut words: Vec<Vec<u8>> = content
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .map(<[u8]>::to_vec)
        .collect();
    words.sort_by(|a, b| compare_words(a, b, ignore_case));
    (!words.is_empty()).then_some(words)
}

pub fn ptx_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse_ex("ptx", args, OPTS, io, ctx, 1, None, Some(&validate_value)) {
        Ok(p) => p,
        Err(s) => return Ok(s),
    };
    if let Some(status) = argopt::rejected_short_h(ctx, io, "ptx", &p, 1) {
        return Ok(status);
    }
    if let Some(which) = p
        .flags
        .iter()
        .find(|f| f.as_str() == argopt::HELP || f.as_str() == argopt::VERSION)
    {
        if which == argopt::HELP {
            write!(
                io.stdout,
                "{}{}",
                PTX_HELP_BODY,
                gnuhelp::footer("ptx", "ptx invocation")
            )?;
        } else {
            write!(
                io.stdout,
                "{}",
                gnuhelp::coreutils_version("ptx", "François Pinard")
            )?;
        }
        return Ok(0);
    }

    // ptx.c's option loop, in argv order (values were validated by the
    // parse hook at their own positions, so they convert cleanly here).
    let mut gnu_extensions = true;
    let mut auto_reference = false;
    let mut input_reference = false;
    let mut right_reference = false;
    let mut ignore_case = false;
    let mut copyright = false;
    let mut gap_size = 3i64;
    let mut line_width = 72i64;
    let mut truncation = b"/".to_vec();
    let mut macro_name = b"xx".to_vec();
    let mut output_format = None;
    let mut context_regex: Option<Vec<u8>> = None;
    let mut word_regex: Option<Vec<u8>> = None;
    let mut break_file: Option<String> = None;
    let mut ignore_file: Option<String> = None;
    let mut only_file: Option<String> = None;
    for event in &p.events {
        let value = event.value.as_deref().unwrap_or("");
        match event.key.as_str() {
            "auto-reference" => auto_reference = true,
            "copyright" => copyright = true,
            "traditional" => gnu_extensions = false,
            "flag-truncation" => truncation = unescape(value.as_bytes()),
            "macro-name" => macro_name = value.as_bytes().to_vec(),
            "O" => output_format = Some(OutputFormat::Roff),
            "T" => output_format = Some(OutputFormat::Tex),
            "format" => output_format = match_format(value).ok(),
            "right-side-refs" => right_reference = true,
            "sentence-regexp" => context_regex = Some(unescape(value.as_bytes())),
            "word-regexp" => {
                let pattern = unescape(value.as_bytes());
                word_regex = (!pattern.is_empty()).then_some(pattern);
            }
            "break-file" => break_file = Some(value.to_string()),
            "ignore-case" => ignore_case = true,
            "gap-size" => gap_size = parse_c_intmax(value).unwrap_or(gap_size),
            "ignore-file" => ignore_file = Some(value.to_string()),
            "only-file" => only_file = Some(value.to_string()),
            "references" => input_reference = true,
            // coreutils 9.4: "Yet to understand..." - accepted, no effect.
            "typeset-mode" => {}
            "width" => line_width = parse_c_intmax(value).unwrap_or(line_width),
            _ => {}
        }
    }

    if copyright {
        // [EXT] WinuxCmd extension banner.
        writeln!(io.stdout, "ptx (GNU coreutils compatible subset) 0.1.0")?;
        writeln!(io.stdout, "Copyright 2026 WinuxCmd")?;
        return Ok(0);
    }

    // Operands: every one is an input with GNU extensions; -G takes
    // `INPUT [OUTPUT]` and refuses a third (the output file is opened
    // first, as freopen runs before the extra-operand check).
    let operands: Vec<String> = p
        .positionals
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let as_input = |operand: &String| -> Option<String> {
        (!operand.is_empty() && operand != "-").then(|| operand.clone())
    };
    let mut inputs: Vec<Option<String>> = Vec::new();
    let mut output: Option<Box<dyn Write>> = None;
    if operands.is_empty() {
        inputs.push(None);
    } else if gnu_extensions {
        inputs.extend(operands.iter().map(as_input));
    } else {
        inputs.push(as_input(&operands[0]));
        if let Some(target) = operands.get(1) {
            match fsutil::open_write_operand(ctx, target, false) {
                Ok(file) => output = Some(file),
                Err(e) => {
                    let reason = fsutil::gnu_open_reason(ctx, target, &e, true);
                    writeln!(io.stderr, "ptx: {}: {reason}", fsutil::quotef(target))?;
                    return Ok(1);
                }
            }
        }
        if let Some(extra) = operands.get(2) {
            let msg = tr!(
                ctx,
                "command.ptx.error.extra_operand",
                "extra operand '{operand}'",
                operand = extra
            );
            writeln!(
                io.stderr,
                "ptx: {msg}\n{}",
                winux_core::try_help(ctx, "ptx")
            )?;
            return Ok(1);
        }
    }

    // initialize_regex: the context and word rules.
    let default_context = || {
        if gnu_extensions && !input_reference {
            ContextRule::Sentence
        } else {
            ContextRule::Literal(b"\n".to_vec())
        }
    };
    let context = match context_regex {
        Some(pattern) if pattern.is_empty() => ContextRule::Unbounded,
        Some(pattern) if is_literal_regexp(&pattern) => ContextRule::Literal(pattern),
        _ => default_context(),
    };
    let mut fastmap = Box::new([false; 256]);
    for (byte, slot) in fastmap.iter_mut().enumerate() {
        let byte = byte as u8;
        *slot = if gnu_extensions {
            byte.is_ascii_alphabetic()
        } else {
            !matches!(byte, b' ' | b'\t' | b'\n')
        };
    }
    if let Some(file) = &break_file {
        let content = match swallow(Some(file), io, ctx) {
            Ok(content) => content,
            Err(msg) => {
                writeln!(io.stderr, "ptx: {msg}")?;
                return Ok(1);
            }
        };
        fastmap.fill(true);
        for &b in &content {
            fastmap[b as usize] = false;
        }
        if !gnu_extensions {
            for &b in b" \t\n" {
                fastmap[b as usize] = false;
            }
        }
    }
    let word = match word_regex {
        Some(pattern) if is_literal_regexp(&pattern) => WordRule::Literal(pattern),
        _ => WordRule::Fastmap(fastmap),
    };

    let mut tables = [None, None];
    for (slot, file) in tables.iter_mut().zip([&ignore_file, &only_file]) {
        if let Some(file) = file {
            match swallow(Some(file), io, ctx) {
                Ok(content) => *slot = word_table(&content, ignore_case),
                Err(msg) => {
                    writeln!(io.stderr, "ptx: {msg}")?;
                    return Ok(1);
                }
            }
        }
    }
    let [ignore_table, only_table] = tables;

    let mut settings = Settings {
        gnu_extensions,
        auto_reference,
        input_reference,
        right_reference,
        ignore_case,
        output_format: output_format.unwrap_or(if gnu_extensions {
            OutputFormat::Dumb
        } else {
            OutputFormat::Roff
        }),
        gap_size,
        line_width,
        truncation: (!truncation.is_empty()).then_some(truncation),
        macro_name,
        context,
        word,
        ignore_table,
        only_table,
    };

    // Read and study every input, in order.
    let mut totals = ScanTotals::default();
    let mut occurs = Vec::new();
    let mut buffers: Vec<Input> = Vec::with_capacity(inputs.len());
    for (index, name) in inputs.into_iter().enumerate() {
        let text = match swallow(name.as_deref(), io, ctx) {
            Ok(text) => text,
            Err(msg) => {
                writeln!(io.stderr, "ptx: {msg}")?;
                return Ok(1);
            }
        };
        settings.find_occurs(index, &text, &mut totals, &mut occurs);
        totals.total_line_count += 1;
        buffers.push(Input {
            name,
            text,
            line_count: totals.total_line_count,
        });
    }

    // sort_found_occurs: equal keys keep their input order.
    occurs.sort_by(|a, b| {
        let key_a = &buffers[a.file].text[a.key_start..a.key_start + a.key_len];
        let key_b = &buffers[b.file].text[b.key_start..b.key_start + b.key_len];
        compare_words(key_a, key_b, settings.ignore_case)
            .then((a.file, a.key_start).cmp(&(b.file, b.key_start)))
    });

    let layout = settings.layout(&totals, &buffers);
    let destination: Box<dyn Write + '_> = match output {
        Some(file) => file,
        None => Box::new(&mut *io.stdout),
    };
    let mut writer = std::io::BufWriter::new(destination);
    for occ in &occurs {
        let fields = settings.define_all_fields(occ, &buffers, &totals, &layout);
        let text = buffers[occ.file].text.as_slice();
        match settings.output_format {
            OutputFormat::Dumb => settings.dumb_line(&mut writer, text, &fields, &layout)?,
            OutputFormat::Roff => settings.roff_line(&mut writer, text, &fields)?,
            OutputFormat::Tex => settings.tex_line(&mut writer, text, &fields)?,
        }
    }
    writer.flush()?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use winux_core::test_support::{MemIo, ScratchCtx};

    struct Run {
        rc: u32,
        raw_out: Vec<u8>,
        out: String,
        err: String,
        dir: std::path::PathBuf,
        _sc: ScratchCtx,
    }

    fn run(setup: &[(&str, &str)], stdin: &str, args: &[&str]) -> Run {
        let sc = ScratchCtx::new("ptx");
        for (name, content) in setup {
            std::fs::write(sc.path(name), content).unwrap();
        }
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let owned: Vec<OsString> = args.iter().map(Into::into).collect();
        let rc = super::ptx_cmd(&owned, &mut io.split(), &ctx).unwrap();
        let out = io.out();
        let err = io.err();
        Run {
            rc,
            raw_out: io.output,
            out,
            err,
            dir: sc.dir.clone(),
            _sc: sc,
        }
    }

    /// Assert GNU coreutils 9.4's exact stdout (probed on WSL, LC_ALL=C).
    fn assert_gnu(setup: &[(&str, &str)], stdin: &str, args: &[&str], expected: &[u8]) {
        let r = run(setup, stdin, args);
        assert_eq!(r.rc, 0, "ptx {args:?}: err={}", r.err);
        assert_eq!(
            String::from_utf8_lossy(&r.raw_out),
            String::from_utf8_lossy(expected),
            "ptx {args:?}"
        );
        assert_eq!(r.raw_out, expected, "ptx {args:?} (raw bytes)");
    }

    const HW: &str = "hello world\n";
    const FOX: &str = "The quick brown fox\njumps over the lazy dog\n";
    const AB: &str = "aaa bbb ccc ddd\n";
    const SIX: &str = "one two three four five six\n";
    const SENT: &str = "First one. Second two!\nThird three?  Fourth four.\n";
    const REFS: &str = "ref1 alpha beta\nref22 gamma delta epsilon\n";

    #[test]
    fn dumb_default_matches_gnu_bytes() {
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["hw.txt"],
            b"                                       hello world\n                               hello   world\n",
        );
    }

    #[test]
    fn keyword_column_is_half_width_plus_gap() {
        // #1906 L1: without references the empty reference field and its
        // gap are still printed, so the keyword sits at width/2 + gap.
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-g", "1", "hw.txt"],
            b"                                     hello world\n                               hello world\n",
        );
        // -R alone drops that left reference block: the column is width/2.
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-R", "hw.txt"],
            b"                                    hello world\n                            hello   world\n",
        );
    }

    #[test]
    fn small_widths_keep_the_keyword_whole() {
        // #1906 L2: the keyafter loop only extends the keyword, so a width
        // below the keyword length still prints it whole; a before field
        // that skipped up to the keyword keeps only its truncation flag.
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-w", "10", "hw.txt"],
            b"        hello/\n     /   world\n",
        );
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-w", "1", "hw.txt"],
            b"      hello/\n   /   world\n",
        );
    }

    #[test]
    fn context_spans_lines_and_wraps_like_gnu() {
        // #1906 L3: GNU's context is the sentence, not the line; what does
        // not fit wraps into the tail (line start) and head (line end).
        assert_gnu(
            &[("t1.txt", FOX)],
            "",
            &["t1.txt"],
            b"   lazy dog                            The quick brown fox jumps over the\n                           The quick   brown fox jumps over the lazy dog\n       brown fox jumps over the lazy   dog                        The quick\n                     The quick brown   fox jumps over the lazy dog\n                 The quick brown fox   jumps over the lazy dog\n      quick brown fox jumps over the   lazy dog                         The\n           The quick brown fox jumps   over the lazy dog\n   lazy dog                      The   quick brown fox jumps over the\n      The quick brown fox jumps over   the lazy dog\n",
        );
        assert_gnu(
            &[("t1.txt", FOX)],
            "",
            &["-w", "40", "t1.txt"],
            b"   fox jumps/          The quick brown\n           The quick   brown fox jumps/\n       over the lazy   dog       /fox jumps\n     The quick brown   fox jumps over the/\n    /quick brown fox   jumps over the/\n      jumps over the   lazy dog        /fox\n    /brown fox jumps   over the lazy dog\n   jumps/        The   quick brown fox\n     /fox jumps over   the lazy dog\n",
        );
        assert_gnu(
            &[("s.txt", SIX)],
            "",
            &["-w", "30", "s.txt"],
            b"    /three four   five six\n     /two three   four five six\n   four/          one two three\n      four five   six      /three\n        one two   three four/\n            one   two three/\n",
        );
    }

    #[test]
    fn narrow_grids_match_gnu() {
        assert_gnu(
            &[("ab.txt", AB)],
            "",
            &["-w", "40", "ab.txt"],
            b"                       aaa bbb ccc ddd\n                 aaa   bbb ccc ddd\n             aaa bbb   ccc ddd\n         aaa bbb ccc   ddd\n",
        );
        assert_gnu(
            &[("ab.txt", AB)],
            "",
            &["-F", "...", "-w", "20", "ab.txt"],
            b"             aaa...\n        ...   bbb...\n        ...   ccc...\n        ...   ddd\n",
        );
        assert_gnu(
            &[("ab.txt", AB)],
            "",
            &["-g", "1", "-w", "40", "ab.txt"],
            b"                     aaa bbb ccc ddd\n                 aaa bbb ccc ddd\n             aaa bbb ccc ddd\n         aaa bbb ccc ddd\n",
        );
        // A long left context is caught up through the secure backward jump.
        assert_gnu(
            &[],
            "aaaa bbbb cccc dddd eeee ffff gggg hhhh iiii jjjj kkkk llll mmmm nnnn oooo pppp qqqq\n",
            &["-w", "40"],
            b"   dddd eeee/          aaaa bbbb cccc\n   eeee/        aaaa   bbbb cccc dddd\n           aaaa bbbb   cccc dddd eeee/\n      aaaa bbbb cccc   dddd eeee ffff/\n     /bbbb cccc dddd   eeee ffff gggg/\n     /cccc dddd eeee   ffff gggg hhhh/\n     /dddd eeee ffff   gggg hhhh iiii/\n     /eeee ffff gggg   hhhh iiii jjjj/\n     /ffff gggg hhhh   iiii jjjj kkkk/\n     /gggg hhhh iiii   jjjj kkkk llll/\n     /hhhh iiii jjjj   kkkk llll mmmm/\n     /iiii jjjj kkkk   llll mmmm nnnn/\n     /jjjj kkkk llll   mmmm nnnn oooo/\n     /kkkk llll mmmm   nnnn oooo pppp/\n     /llll mmmm nnnn   oooo pppp qqqq\n      mmmm nnnn oooo   pppp qqqq      /llll\n      nnnn oooo pppp   qqqq           /mmmm\n",
        );
    }

    #[test]
    fn sentences_delimit_contexts() {
        assert_gnu(
            &[("st.txt", SENT)],
            "",
            &["st.txt"],
            b"                                       First one. Second two!\n                                       Fourth four.\n                          First one.   Second two!\n                                       Third three?\n                              Fourth   four.\n                               First   one. Second two!\n                               Third   three?\n                   First one. Second   two!\n",
        );
        // -S '\n' (unescaped to a newline) makes lines the contexts.
        assert_gnu(
            &[("st.txt", SENT)],
            "",
            &["-S", "\\n", "st.txt"],
            b"                                       First one. Second two!\n                        Third three?   Fourth four.\n                          First one.   Second two!\n                                       Third three?  Fourth four.\n                Third three?  Fourth   four.\n                               First   one. Second two!\n                               Third   three?  Fourth four.\n                   First one. Second   two!\n",
        );
        // -S '' disables delimiting: one context per file.
        assert_gnu(
            &[("st.txt", SENT)],
            "",
            &["-S", "", "-w", "50", "st.txt"],
            b"   Third three?/            First one. Second two!\n        two! Third three?   Fourth four.    /. Second\n   ?/          First one.   Second two! Third three\n        /one. Second two!   Third three?  Fourth/\n     Third three?  Fourth   four.               /two!\n   three?/          First   one. Second two! Third\n     /. Second two! Third   three?  Fourth four.\n        First one. Second   two! Third three?/\n",
        );
        // CR is a blank: CRLF lines join into one context like any other.
        assert_gnu(
            &[],
            "alpha beta\r\ngamma\r\n",
            &[],
            b"                                       alpha beta  gamma\n                               alpha   beta  gamma\n                          alpha beta   gamma\n",
        );
    }

    #[test]
    fn roff_and_tex_match_gnu_bytes() {
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-O", "hw.txt"],
            b".xx \"\" \"\" \"hello world\" \"\"\n.xx \"\" \"hello\" \"world\" \"\"\n",
        );
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-T", "hw.txt"],
            b"\\xx {}{}{hello}{ world}{}\n\\xx {}{hello}{world}{}{}\n",
        );
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-M", "zz", "-T", "hw.txt"],
            b"\\zz {}{}{hello}{ world}{}\n\\zz {}{hello}{world}{}{}\n",
        );
        // Wrapped fields and truncation marks appear in roff too; TeX
        // prints the fields without marks.
        assert_gnu(
            &[("s.txt", SIX)],
            "",
            &["-O", "-w", "30", "s.txt"],
            b".xx \"\" \"/three four\" \"five six\" \"\"\n.xx \"\" \"/two three\" \"four five six\" \"\"\n.xx \"four/\" \"\" \"one two three\" \"\"\n.xx \"\" \"four five\" \"six\" \"/three\"\n.xx \"\" \"one two\" \"three four/\" \"\"\n.xx \"\" \"one\" \"two three/\" \"\"\n",
        );
        assert_gnu(
            &[("s.txt", SIX)],
            "",
            &["-T", "-w", "30", "s.txt"],
            b"\\xx {}{three four}{five}{ six}{}\n\\xx {}{two three}{four}{ five six}{}\n\\xx {four}{}{one}{ two three}{}\n\\xx {}{four five}{six}{}{three}\n\\xx {}{one two}{three}{ four}{}\n\\xx {}{one}{two}{ three}{}\n",
        );
        // roff doubles quotes; TeX escapes its specials.
        assert_gnu(
            &[],
            "say \"hi\" now\n",
            &["-O"],
            b".xx \"\" \"say \"\"\" \"hi\"\" now\" \"\"\n.xx \"\" \"say \"\"hi\"\"\" \"now\" \"\"\n.xx \"\" \"\" \"say \"\"hi\"\" now\" \"\"\n",
        );
        assert_gnu(
            &[("x.txt", "cost $5 & 10% off {now} at a_b\n")],
            "",
            &["-T", "x.txt"],
            b"\\xx {}{cost \\$5 \\& 10\\% off $\\{$now$\\}$ at}{a}{\\_b}{}\n\\xx {}{cost \\$5 \\& 10\\% off $\\{$now$\\}$}{at}{ a\\_b}{}\n\\xx {}{cost \\$5 \\& 10\\% off $\\{$now$\\}$ at a\\_}{b}{}{}\n\\xx {}{}{cost}{ \\$5 \\& 10\\% off $\\{$now$\\}$ at a\\_b}{}\n\\xx {}{cost \\$5 \\& 10\\% off $\\{$}{now}{$\\}$ at a\\_b}{}\n\\xx {}{cost \\$5 \\& 10\\%}{off}{ $\\{$now$\\}$ at a\\_b}{}\n",
        );
    }

    #[test]
    fn format_option_resolution() {
        // --format abbreviates (argmatch), and --form abbreviates --format.
        for args in [["--format=r", "hw.txt"], ["--form=roff", "hw.txt"]] {
            let r = run(&[("hw.txt", HW)], "", &args);
            assert_eq!(r.rc, 0, "{args:?}");
            assert!(r.out.starts_with(".xx "), "{args:?}: {}", r.out);
        }
        let r = run(&[("hw.txt", HW)], "", &["--format=t", "hw.txt"]);
        assert!(r.out.starts_with("\\xx "));
        // The last of -O/-T/--format wins.
        let r = run(&[("hw.txt", HW)], "", &["-T", "-O", "hw.txt"]);
        assert!(r.out.starts_with(".xx "));
        let r = run(&[("hw.txt", HW)], "", &["--format=roff", "-T", "hw.txt"]);
        assert!(r.out.starts_with("\\xx "));
        // -t is a no-op in coreutils 9.4: dumb output.
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-t", "hw.txt"],
            b"                                       hello world\n                               hello   world\n",
        );
    }

    #[test]
    fn references_match_gnu() {
        assert_gnu(
            &[("o.txt", "one\n")],
            "",
            &["-A", "o.txt"],
            b"o.txt:1:                                 one\n",
        );
        assert_gnu(
            &[("o.txt", "one\n"), ("hw.txt", HW)],
            "",
            &["-A", "o.txt", "hw.txt"],
            b"hw.txt:1:                                hello world\no.txt:1:                                 one\nhw.txt:1:                        hello   world\n",
        );
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-R", "-A", "hw.txt"],
            b"                                    hello world                            hw.txt:1\n                            hello   world                                  hw.txt:1\n",
        );
        // Standard input has an empty name: the reference is ":LINE".
        assert_gnu(
            &[],
            HW,
            &["-A"],
            b":1:                                   hello world\n:1:                           hello   world\n",
        );
        assert_gnu(
            &[("r.txt", REFS)],
            "",
            &["-r", "r.txt"],
            b"ref1                                    alpha beta\nref1                            alpha   beta\nref22                           gamma   delta epsilon\nref22                     gamma delta   epsilon\nref22                                   gamma delta epsilon\n",
        );
        assert_gnu(
            &[("r.txt", REFS)],
            "",
            &["-r", "-R", "-O", "r.txt"],
            b".xx \"\" \"\" \"alpha beta\" \"\" \"ref1\"\n.xx \"\" \"alpha\" \"beta\" \"\" \"ref1\"\n.xx \"\" \"gamma\" \"delta epsilon\" \"\" \"ref22\"\n.xx \"\" \"gamma delta\" \"epsilon\" \"\" \"ref22\"\n.xx \"\" \"\" \"gamma delta epsilon\" \"\" \"ref22\"\n",
        );
    }

    #[test]
    fn traditional_mode_matches_gnu() {
        // -G: roff output by default, blank-delimited words, line contexts.
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-G", "hw.txt"],
            b".xx \"\" \"\" \"hello world\" \"\"\n.xx \"\" \"hello\" \"world\" \"\"\n",
        );
        assert_gnu(
            &[("t1.txt", FOX)],
            "",
            &["-G", "--format=roff", "-w", "40", "t1.txt"],
            b".xx \"fox\" \"\" \"The quick brown\" \"\"\n.xx \"\" \"The quick\" \"brown fox\" \"\"\n.xx \"\" \"over the lazy\" \"dog\" \"jumps\"\n.xx \"\" \"The quick brown\" \"fox\" \"\"\n.xx \"lazy dog\" \"\" \"jumps over the\" \"\"\n.xx \"\" \"jumps over the\" \"lazy dog\" \"\"\n.xx \"\" \"jumps\" \"over the lazy dog\" \"\"\n.xx \"\" \"The\" \"quick brown fox\" \"\"\n.xx \"\" \"jumps over\" \"the lazy dog\" \"\"\n",
        );
        // `ptx -G IN OUT` writes OUT; a third operand is refused after OUT
        // was already opened (freopen runs first).
        let r = run(&[("hw.txt", HW)], "", &["-G", "hw.txt", "out.txt"]);
        assert_eq!((r.rc, r.out.as_str()), (0, ""));
        assert_eq!(
            std::fs::read(r.dir.join("out.txt")).unwrap(),
            b".xx \"\" \"\" \"hello world\" \"\"\n.xx \"\" \"hello\" \"world\" \"\"\n"
        );
        let r = run(&[("hw.txt", HW)], "", &["-G", "hw.txt", "o2.txt", "extra"]);
        assert_eq!(r.rc, 1);
        assert_eq!(
            r.err,
            "ptx: extra operand 'extra'\nTry 'ptx --help' for more information.\n"
        );
        assert!(r.dir.join("o2.txt").exists());
    }

    #[test]
    fn ignore_case_folds_to_upper_case() {
        // toupper folding puts `_x` (0x5F) after `a` -> `A` (0x41).
        assert_gnu(
            &[],
            "_x a B\n",
            &["-G", "-f", "-O"],
            b".xx \"\" \"_x\" \"a B\" \"\"\n.xx \"\" \"_x a\" \"B\" \"\"\n.xx \"\" \"\" \"_x a B\" \"\"\n",
        );
        assert_gnu(
            &[],
            "_x a B\n",
            &["-G", "-O"],
            b".xx \"\" \"_x a\" \"B\" \"\"\n.xx \"\" \"\" \"_x a B\" \"\"\n.xx \"\" \"_x\" \"a B\" \"\"\n",
        );
    }

    #[test]
    fn word_files_hold_one_word_per_line() {
        // "hello world" is one (never matching) entry; only `foo` is ignored.
        assert_gnu(
            &[("ig.txt", "hello world\nfoo\n")],
            "hello foo bar\n",
            &["-i", "ig.txt"],
            b"                           hello foo   bar\n                                       hello foo bar\n",
        );
        assert_gnu(
            &[("on.txt", "bar\nhello\n")],
            "hello foo bar\n",
            &["-o", "on.txt"],
            b"                           hello foo   bar\n                                       hello foo bar\n",
        );
        assert_gnu(
            &[("on.txt", "BAR\n")],
            "hello foo bar\n",
            &["-f", "-o", "on.txt"],
            b"                           hello foo   bar\n",
        );
        // A break file: every byte not in it is a word byte.
        assert_gnu(
            &[("brk", ":")],
            "ab:cd ef\n",
            &["-b", "brk"],
            b"                                       ab:cd ef\n                                 ab:   cd ef\n",
        );
        // A literal -W: every occurrence is a keyword.
        assert_gnu(
            &[],
            "a-b c-d a-b\n",
            &["-W", "-"],
            b"                                   a   -b c-d a-b\n                               a-b c   -d a-b\n                           a-b c-d a   -b\n",
        );
    }

    #[test]
    fn truncation_flag_and_numbers_follow_ptx_c() {
        // -F is unescaped; an empty -F turns the marks off.
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-F", "\\t", "-w", "10", "hw.txt"],
            b"        hello\t\n     \t   world\n",
        );
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-F", "", "-w", "10", "hw.txt"],
            b"        hello\n         world\n",
        );
        // -g/-w are xstrtoimax base 0: hex and octal spellings count.
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-g", "0x2", "hw.txt"],
            b"                                      hello world\n                               hello  world\n",
        );
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-g", "010", "hw.txt"],
            b"                                            hello world\n                               hello        world\n",
        );
        assert_gnu(
            &[("hw.txt", HW)],
            "",
            &["-w", "0x14", "hw.txt"],
            b"             hello/\n     hello   world\n",
        );
        assert_eq!(super::parse_c_intmax(" 7"), Some(7));
        assert_eq!(super::parse_c_intmax("7 "), None);
        assert_eq!(super::parse_c_intmax("0x"), None);
        assert_eq!(super::parse_c_intmax("08"), None);
        assert_eq!(super::parse_c_intmax("99999999999999999999"), None);
        assert_eq!(
            super::unescape(b"a\\x41\\101\\0101\\c-tail"),
            b"aA\\101A".to_vec()
        );
        assert_eq!(super::unescape(b"x\\0y"), b"x".to_vec());
    }

    #[test]
    fn errors_match_gnu() {
        let r = run(&[], "", &["nofile.txt"]);
        assert_eq!(r.rc, 1);
        assert_eq!(r.err, "ptx: nofile.txt: No such file or directory\n");
        let r = run(&[], "", &["."]);
        assert_eq!(r.rc, 1);
        assert_eq!(r.err, "ptx: .: Is a directory\n");
        let r = run(&[("hw.txt", HW)], "", &["-i", "nope.txt", "hw.txt"]);
        assert_eq!(r.rc, 1);
        assert_eq!(r.err, "ptx: nope.txt: No such file or directory\n");
        for (args, expected) in [
            (["-g", "0"], "ptx: invalid gap width: '0'\n"),
            (["-g", "2 "], "ptx: invalid gap width: '2 '\n"),
            (["-w", "xyz"], "ptx: invalid line width: 'xyz'\n"),
            (["-w", "-3"], "ptx: invalid line width: '-3'\n"),
        ] {
            let r = run(&[("hw.txt", HW)], "", &[args[0], args[1], "hw.txt"]);
            assert_eq!((r.rc, r.out.as_str(), r.err.as_str()), (1, "", expected));
        }
        let r = run(&[("hw.txt", HW)], "", &["--format=bad", "hw.txt"]);
        assert_eq!(r.rc, 1);
        assert_eq!(
            r.err,
            "ptx: invalid argument 'bad' for '--format'\nValid arguments are:\n  - 'roff'\n  - 'tex'\nTry 'ptx --help' for more information.\n"
        );
        let r = run(&[("hw.txt", HW)], "", &["--format=", "hw.txt"]);
        assert_eq!(r.rc, 1);
        assert!(r
            .err
            .starts_with("ptx: ambiguous argument '' for '--format'\n"));
        // getopt order: the first bad value wins.
        let r = run(&[], "", &["-w", "0", "-g", "0"]);
        assert_eq!(r.err, "ptx: invalid line width: '0'\n");
        let r = run(&[], "", &["--format-roff"]);
        assert_eq!(r.rc, 1);
        assert!(r.err.contains("unrecognized option '--format-roff'"));
    }

    #[test]
    fn inputs_and_options() {
        // empty input: no output, rc 0
        let r = run(&[("empty.txt", "")], "", &["empty.txt"]);
        assert_eq!((r.rc, r.out.as_str()), (0, ""));
        // stdin default, and an empty operand reads stdin too
        let r = run(&[], "x y\n", &[]);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out.lines().count(), 2);
        assert_gnu(
            &[],
            HW,
            &[""],
            b"                                       hello world\n                               hello   world\n",
        );
        // Two files: equal keys keep input order; contexts stay per file.
        assert_gnu(
            &[("o.txt", "one\n"), ("hw.txt", HW)],
            "",
            &["o.txt", "hw.txt"],
            b"                                       hello world\n                                       one\n                               hello   world\n",
        );
        // -C extension banner
        let r = run(&[], "", &["-C"]);
        assert_eq!(r.rc, 0);
        assert!(r.out.contains("ptx (GNU coreutils compatible subset)"));
        // help/version surfaces
        let r = run(&[], "", &["--help"]);
        assert_eq!(r.rc, 0);
        assert!(r
            .out
            .starts_with("Usage: ptx [OPTION]... [INPUT]...   (without -G)\n"));
        assert!(r.out.ends_with("info '(coreutils) ptx invocation'\n"));
        let r = run(&[], "", &["--version"]);
        assert_eq!(r.rc, 0);
        assert!(r.out.ends_with("Written by François Pinard.\n"));
    }

    #[test]
    fn short_h_is_rejected_like_gnu() {
        // GNU coreutils 9.4 probed: `-h` is "invalid option -- 'h'" rc 1.
        let r = run(&[], "", &["-h"]);
        assert_eq!(r.rc, 1);
        assert_eq!(r.out, "");
        assert_eq!(
            r.err,
            "ptx: invalid option -- 'h'\nTry 'ptx --help' for more information.\n"
        );
    }

    #[test]
    fn utf8_multibyte_truncation_slices_raw_bytes_like_gnu() {
        // GNU ptx slices fields by raw byte offset, so a cut can land inside
        // a UTF-8 sequence (probed on GNU 9.4).
        let after = "hello\u{2014}\u{4e2d}\u{6587}\n";
        assert_gnu(&[], after, &["-w", "14"], b"          hello/\n");
        assert_gnu(&[], after, &["-w", "16"], b"           hello\xe2/\n");
        assert_gnu(&[], after, &["-w", "18"], b"            hello\xe2\x80/\n");
        let before = "\u{4e2d}\u{6587}\u{2014} hello\n";
        assert_gnu(
            &[],
            before,
            &["-w", "18"],
            b"    /\x87\xe2\x80\x94   hello\n",
        );
        assert_gnu(
            &[],
            before,
            &["-w", "20"],
            b"    /\x96\x87\xe2\x80\x94   hello\n",
        );
    }
}
