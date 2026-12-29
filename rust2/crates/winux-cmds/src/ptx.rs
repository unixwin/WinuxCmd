//! `ptx` — the WinuxCmd ptx compatible subset (probe base: coreutils 9.4,
//! target/probe/pt2.sh+gcmp.sh; C++ value model: `src/commands/ptx.cpp` on
//! main, "ptx compatible subset based on GNU coreutils ptx data flow").
//!
//! GNU contract implemented here (verified byte-for-byte against GNU 9.4
//! for the subset's shapes):
//! * Default ("dumb") layout reserves a leading gap, then centers the
//!   keyword on a 72-column grid. Overflow from either side can occupy
//!   spare space on the opposite side, separated by another gap.
//! * `-O` roff: `.xx "" "before" "keyafter" ""` with printable-ized
//!   (whitespace->space) trimmed fields; `-T` TeX:
//!   `\xx {}{before}{keyword}{ after}{}`. `-M` renames the macro.
//! * Word splitting: alnum runs by default; `-G` (traditional) splits on
//!   whitespace; `-b FILE` supplies break characters (word chars are
//!   everything NOT in the file). `-f` folds the sort key to lower case.
//! * `-i FILE` ignore words / `-o FILE` only-words are alphabetic tokens
//!   from the file, compared case-folded when -f.
//! * `-r` takes the first input field as the reference instead of the
//!   word; `-A` prepends `file:line:` references; `-R` moves references
//!   right. `-g`/`-w` set the gap/width (GNU lower bounds: gap >= 1 after
//!   max(0,..), width >= 1; `-g 0` dies "invalid gap width: '0'").
//! * Sorting: key, then source order, then position (GNU's default output
//!   ordering for same-key occurrences of one file matches this probe).
//! * Errors: "ptx: cannot open 'F' for reading: No such file or
//!   directory" rc 1; a directory is "ptx: F: Is a directory" rc 1
//!   (both probed GNU-equal wording, rc-gated). `--format=NAME` accepts
//!   roff/tex abbreviations; anything else is GNU's "invalid argument"
//!   block rc 1. `-w xyz` dies "invalid line width: 'xyz'"; a -g below 1
//!   dies "invalid gap width: 'V'".
//! * GNU has no -h short option (getopt_long matches --help only long):
//!   `-h` is "invalid option -- 'h'" rc 1 (argopt H_REJECT_MARKER).
//!
//! Documented deviations (kept out of `strict` gate rows; the C++ subset
//! carries the same gaps, so `win` rows hold byte parity with the product):
//! * Default text output uses sentence contexts. Other formats and custom
//!   word or sentence rules still use line contexts.
//! * `-G` changes GNU's OUTPUT format to the traditional `.xx "" "before"
//!   "keyword" "after"` roff-like layout; here (as in the C++ subset) -G
//!   only switches word splitting, so -G rows are win-classified.
//! * `-S/-W` sentence/word regexps are accepted and validated as regexp
//!   text but not applied (GNU uses them to delimit sentences/words).
//! * `-t` (typeset mode) maps to roff output as in the C++ subset; GNU
//!   help itself calls -t "- not implemented -".
//! * The `-C/--copyright` WinuxCmd extension prints the product banner
//!   (GNU has no such option; win-classified).

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{Read as _, Write as _};

use crate::argopt::{self, OptSpec};
use crate::fsutil;
use crate::gnuhelp;
use winux_core::{CmdError, CmdResult, Ctx, Io};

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
    OptSpec {
        short: Some('O'),
        long: "format-roff",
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
        long: "format-tex",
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

struct Config {
    auto_reference: bool,
    copyright: bool,
    traditional: bool,
    truncation: String,
    macro_name: String,
    output_format: OutputFormat,
    right_side_refs: bool,
    ignore_case: bool,
    gap_size: usize,
    ignore_file: String,
    only_file: String,
    break_file: String,
    input_references: bool,
    width: usize,
    files: Vec<String>,
}

struct SourceText {
    name: String,
    text: Vec<u8>,
    line_starts: Vec<usize>,
}

struct Occurrence {
    source_index: usize,
    start: usize,
    end: usize,
    context_start: usize,
    context_end: usize,
    line_number: usize,
    key: Vec<u8>,
}

fn is_word_char(ch: u8, breaks: &BTreeSet<u8>, traditional: bool) -> bool {
    if !breaks.is_empty() {
        return !breaks.contains(&ch);
    }
    if traditional {
        return !ch.is_ascii_whitespace();
    }
    ch.is_ascii_alphabetic()
}

fn key_for(value: &[u8], ignore_case: bool) -> Vec<u8> {
    if ignore_case {
        value.to_ascii_lowercase()
    } else {
        value.to_vec()
    }
}

fn word_set_from_file(content: Option<&[u8]>, ignore_case: bool) -> BTreeSet<Vec<u8>> {
    let mut words = BTreeSet::new();
    if let Some(data) = content {
        let mut current = Vec::new();
        for &ch in data {
            if ch.is_ascii_alphabetic() {
                current.push(ch);
            } else if !current.is_empty() {
                words.insert(key_for(&current, ignore_case));
                current.clear();
            }
        }
        if !current.is_empty() {
            words.insert(key_for(&current, ignore_case));
        }
    }
    words
}

fn printable(value: &[u8]) -> Vec<u8> {
    value
        .iter()
        .map(|&b| if b.is_ascii_whitespace() { b' ' } else { b })
        .collect()
}

fn trim_left(mut value: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = value.split_first() {
        if first.is_ascii_whitespace() {
            value = rest;
        } else {
            break;
        }
    }
    value
}

fn trim_right(mut value: &[u8]) -> &[u8] {
    while let Some((&last, rest)) = value.split_last() {
        if last.is_ascii_whitespace() {
            value = rest;
        } else {
            break;
        }
    }
    value
}

// Never cut a word at a field boundary. Separators (including non-ASCII
// bytes in the default C locale) can be split at any byte offset.
fn split_field(
    text: &[u8],
    mut cut: usize,
    keep_left: bool,
    word: impl Fn(u8) -> bool,
) -> (&[u8], &[u8]) {
    while cut > 0 && cut < text.len() && word(text[cut - 1]) && word(text[cut]) {
        if keep_left {
            cut -= 1;
        } else {
            cut += 1;
        }
    }
    let (left, right) = text.split_at(cut);
    (trim_right(left), trim_left(right))
}

// GNU's default sentence separator includes closing punctuation, then
// a line boundary, tab or two spaces, and any following horizontal or
// newline whitespace. A newline alone stays inside the context.
fn sentence_end(text: &[u8]) -> usize {
    for (i, byte) in text.iter().enumerate() {
        if !matches!(byte, b'.' | b'?' | b'!') {
            continue;
        }
        let mut end = i + 1;
        while end < text.len() && b"]\"')}".contains(&text[end]) {
            end += 1;
        }
        let rest = &text[end..];
        if rest.starts_with(b"  ") || matches!(rest.first(), Some(b'\n' | b'\t')) {
            while end < text.len() && matches!(text[end], b' ' | b'\t' | b'\n') {
                end += 1;
            }
            return end;
        }
    }
    text.len()
}

fn read_input_bytes(
    file: &str,
    io: &mut Io,
    ctx: &Ctx,
) -> Result<Vec<u8>, Result<String, std::io::Error>> {
    if file == "-" {
        let mut buf = Vec::new();
        match io.stdin.read_to_end(&mut buf) {
            Ok(_) => Ok(buf),
            Err(e) => Err(Err(e)),
        }
    } else {
        let full = fsutil::resolve(ctx, file);
        match std::fs::read(&full) {
            Ok(d) => Ok(d),
            // GNU ptx swallow_file_in_memory: `error (EXIT_FAILURE, errno,
            // "%s", quotef (file_name))` — the bare, quotef-quoted name and
            // strerror, with no "cannot open ... for reading" template.
            Err(e) => Err(Ok(format!(
                "{}: {}",
                fsutil::quotef(file),
                crate::fsutil::reason(&e)
            ))),
        }
    }
}

fn read_input_string(file: &str, io: &mut Io, ctx: &Ctx) -> Option<Vec<u8>> {
    read_input_bytes(file, io, ctx).ok()
}

pub fn ptx_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let p = match argopt::parse("ptx", args, OPTS, io, ctx, 1) {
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
        return Ok(match which.as_str() {
            "help" => {
                write!(
                    io.stdout,
                    "{}{}",
                    PTX_HELP_BODY,
                    gnuhelp::footer("ptx", "ptx invocation")
                )?;
                0
            }
            _ => {
                write!(
                    io.stdout,
                    "{}",
                    gnuhelp::coreutils_version("ptx", "François Pinard")
                )?;
                0
            }
        });
    }

    // --format resolves LAST-wins in argv order over -O/-T/--format (C++
    // occurrence model); argopt keeps per-flag order in `flags`.
    let mut output_format = OutputFormat::Dumb;
    if p.has("typeset-mode") {
        output_format = OutputFormat::Roff;
    }
    let mut format_values: Vec<&str> = Vec::new();
    let mut order: Vec<String> = Vec::new();
    for f in &p.flags {
        order.push(f.clone());
    }
    for (k, _) in &p.values {
        order.push(k.clone());
    }
    // resolve in argv order: typeset < -O < -T < --format
    if p.has("format-roff") {
        output_format = OutputFormat::Roff;
    }
    if p.has("format-tex") {
        output_format = OutputFormat::Tex;
    }
    for (k, v) in &p.values {
        if k == "format" {
            format_values.push(v);
        }
    }
    for value in format_values {
        let matches_roff = "roff".starts_with(value) && !value.is_empty();
        let matches_tex = "tex".starts_with(value) && !value.is_empty();
        if matches_roff && !matches_tex {
            output_format = OutputFormat::Roff;
        } else if matches_tex && !matches_roff {
            output_format = OutputFormat::Tex;
        } else {
            let _ = writeln!(
                io.stderr,
                "ptx: invalid argument '{value}' for '--format'\nValid arguments are:\n  - 'roff'\n  - 'tex'\n{}",
                winux_core::try_help(ctx, "ptx")
            );
            return Ok(1);
        }
    }

    // GNU wordings (probed): "invalid gap width: 'V'" for -g < 1 and
    // "invalid line width: 'xyz'" for a non-numeric -w.
    let gap_raw = p.value_of("gap-size");
    let gap_size = match gap_raw {
        None => 3usize,
        Some(text) => match text.parse::<usize>() {
            Ok(v) => v,
            Err(_) => {
                let _ = writeln!(io.stderr, "ptx: invalid gap width: '{text}'");
                return Ok(1);
            }
        },
    };
    if gap_size < 1 {
        let raw = gap_raw.unwrap_or("0").to_string();
        let _ = writeln!(io.stderr, "ptx: invalid gap width: '{raw}'");
        return Ok(1);
    }
    let width = match p.value_of("width") {
        None => 72usize,
        Some(text) => match text.parse::<usize>() {
            Ok(v) if v > 0 => v,
            _ => {
                let _ = writeln!(
                    io.stderr,
                    "ptx: {}",
                    winux_core::tr!(
                        ctx,
                        "command.ptx.error.invalid_line_width",
                        "invalid line width: '{width}'",
                        width = text
                    )
                );
                return Ok(1);
            }
        },
    };

    let cfg = Config {
        auto_reference: p.has("auto-reference"),
        copyright: p.has("copyright"),
        traditional: p.has("traditional"),
        truncation: p.value_of("flag-truncation").unwrap_or("/").to_string(),
        macro_name: p
            .value_of("macro-name")
            .filter(|s| !s.is_empty())
            .unwrap_or("xx")
            .to_string(),
        output_format,
        right_side_refs: p.has("right-side-refs"),
        ignore_case: p.has("ignore-case"),
        gap_size,
        ignore_file: p.value_of("ignore-file").unwrap_or("").to_string(),
        only_file: p.value_of("only-file").unwrap_or("").to_string(),
        break_file: p.value_of("break-file").unwrap_or("").to_string(),
        input_references: p.has("references"),
        width,
        files: {
            let mut files: Vec<String> = p
                .positionals
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect();
            if files.is_empty() {
                files.push("-".to_string());
            }
            files
        },
    };

    if cfg.copyright {
        // [EXT] WinuxCmd extension banner.
        let _ = writeln!(io.stdout, "ptx (GNU coreutils compatible subset) 0.1.0");
        let _ = writeln!(io.stdout, "Copyright 2026 WinuxCmd");
        return Ok(0);
    }

    // Load sources.
    let mut sources: Vec<SourceText> = Vec::new();
    for file in &cfg.files {
        let data = match read_input_bytes(file, io, ctx) {
            Ok(d) => d,
            Err(Ok(message)) => {
                // A directory is reported GNU-style before the open error;
                // ptx uses quotef for the name on both paths.
                let full = fsutil::resolve(ctx, file);
                if full.is_dir() {
                    let _ = writeln!(io.stderr, "ptx: {}: Is a directory", fsutil::quotef(file));
                    return Ok(1);
                }
                let _ = writeln!(io.stderr, "ptx: {message}");
                return Ok(1);
            }
            Err(Err(e)) => return Err(CmdError::Io(e)),
        };
        let mut line_starts = vec![0usize];
        for (i, &b) in data.iter().enumerate() {
            if b == b'\n' && i + 1 < data.len() {
                line_starts.push(i + 1);
            }
        }
        sources.push(SourceText {
            name: if file == "-" { "" } else { file }.to_string(),
            text: data,
            line_starts,
        });
    }

    let breaks: BTreeSet<u8> = if cfg.break_file.is_empty() {
        BTreeSet::new()
    } else {
        match read_input_string(&cfg.break_file, io, ctx) {
            Some(d) => d.into_iter().collect(),
            None => BTreeSet::new(),
        }
    };
    let ignore_words = word_set_from_file(
        read_input_string(&cfg.ignore_file, io, ctx).as_deref(),
        cfg.ignore_case,
    );
    let only_words = word_set_from_file(
        read_input_string(&cfg.only_file, io, ctx).as_deref(),
        cfg.ignore_case,
    );

    // Keep physical line numbers for references even when the context
    // crosses lines. Only the default text mode uses this separator.
    let use_sentences = cfg.output_format == OutputFormat::Dumb
        && !cfg.traditional
        && !cfg.input_references
        && cfg.break_file.is_empty()
        && p.value_of("sentence-regexp").is_none()
        && p.value_of("word-regexp").is_none();

    // Collect occurrences.
    let mut longest_word = 0;
    let mut left_reference_width = 0;
    let mut occurrences: Vec<Occurrence> = Vec::new();
    for (source_index, source) in sources.iter().enumerate() {
        let first = occurrences.len();
        let bytes = &source.text;
        let text_end = trim_right(bytes).len();
        let mut sentence = 0..0;
        let mut pos = 0usize;
        while pos < text_end {
            while pos < text_end && !is_word_char(bytes[pos], &breaks, cfg.traditional) {
                pos += 1;
            }
            if pos >= text_end {
                break;
            }
            let start = pos;
            while pos < text_end && is_word_char(bytes[pos], &breaks, cfg.traditional) {
                pos += 1;
            }
            let end = pos;
            let word = &bytes[start..end];
            longest_word = longest_word.max(word.len());
            let lookup = key_for(word, cfg.ignore_case);
            if !ignore_words.is_empty() && ignore_words.contains(&lookup) {
                continue;
            }
            if !only_words.is_empty() && !only_words.contains(&lookup) {
                continue;
            }
            let line_number = source
                .line_starts
                .binary_search(&start)
                .unwrap_or_else(|i| i - 1)
                + 1;
            let context = if use_sentences {
                while start >= sentence.end {
                    let offset = sentence.end;
                    sentence = offset..offset + sentence_end(&bytes[offset..text_end]);
                }
                sentence.clone()
            } else {
                let next = source
                    .line_starts
                    .get(line_number)
                    .copied()
                    .unwrap_or(text_end);
                source.line_starts[line_number - 1]..next.min(text_end)
            };
            occurrences.push(Occurrence {
                source_index,
                start,
                end,
                context_start: context.start,
                context_end: context.end,
                line_number,
                key: lookup,
            });
        }
        if cfg.auto_reference && !cfg.right_side_refs {
            // GNU sizes the shared left field from the last indexed line
            // in each input, reserving one extra ordinal for an incomplete line.
            let last = occurrences[first..].last().map_or(1, |occ| occ.line_number);
            let digits = (last + 1).to_string().len();
            left_reference_width = left_reference_width.max(source.name.len() + 1 + digits);
        }
    }

    occurrences.sort_by(|a, b| {
        (a.key.as_slice(), a.source_index, a.start).cmp(&(
            b.key.as_slice(),
            b.source_index,
            b.start,
        ))
    });

    for occ in &occurrences {
        let source = &sources[occ.source_index];
        match cfg.output_format {
            OutputFormat::Dumb => emit_dumb_line(
                source,
                occ,
                &cfg,
                &breaks,
                longest_word,
                left_reference_width,
                &mut io.stdout,
            ),
            OutputFormat::Roff => emit_roff_line(source, occ, &cfg, &mut io.stdout),
            OutputFormat::Tex => emit_tex_line(source, occ, &cfg, &mut io.stdout),
        }?;
    }
    Ok(0)
}

fn reference_text(source: &SourceText, occ: &Occurrence) -> String {
    format!("{}:{}", source.name, occ.line_number)
}

fn append_spaces(line: &mut Vec<u8>, count: usize) {
    line.extend(std::iter::repeat_n(b' ', count));
}

fn emit_dumb_line(
    source: &SourceText,
    occ: &Occurrence,
    cfg: &Config,
    breaks: &BTreeSet<u8>,
    longest_word: usize,
    left_reference_width: usize,
    out: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let gap = cfg.gap_size;
    let mark = cfg.truncation.as_bytes();
    let mut line = Vec::new();
    let mut width = cfg.width;
    if !cfg.right_side_refs {
        // Even an empty reference field has a following gap.
        if cfg.auto_reference {
            let reference = reference_text(source, occ);
            line.extend_from_slice(reference.as_bytes());
            line.push(b':');
            // The colon occupies the first column of the gap.
            let padding = left_reference_width.saturating_sub(reference.len());
            append_spaces(&mut line, padding + gap - 1);
            width = width.saturating_sub(line.len());
        } else {
            append_spaces(&mut line, gap);
        }
    }
    let half = width / 2;
    let right_limit = half.saturating_sub(2 * mark.len());
    let left_limit = right_limit.saturating_sub(gap);
    let word = |b| is_word_char(b, breaks, cfg.traditional);
    let full_left = &source.text[occ.context_start..occ.start];
    // Bound the left scan as GNU does. Skip the first token in a
    // clipped window because it may begin partway through a word.
    let skip = full_left.len().saturating_sub(half + longest_word);
    let context = if skip > 0 {
        let rest = &full_left[skip..];
        let first = if word(rest[0]) {
            rest.iter().take_while(|&&b| word(b)).count()
        } else {
            1
        };
        &rest[first..]
    } else {
        full_left
    };
    let left = trim_right(context);
    let right = trim_right(&source.text[occ.start..occ.context_end]);
    let (prefix, before) = split_field(left, left.len().saturating_sub(left_limit), false, word);
    // A narrow grid may overflow, but the keyword itself must remain intact.
    let key_len = occ.end - occ.start;
    let (keyafter, suffix) =
        split_field(right, right_limit.max(key_len).min(right.len()), true, word);

    // GNU uses a strict upper bound for the tail and an inclusive one
    // for the head. Each wrap moves its truncation mark to the outer edge.
    // With no before field, GNU counts the skipped whitespace next
    // to the keyword as extra padding (and available wrap space).
    let extra = if before.is_empty() {
        context.len() - left.len()
    } else {
        0
    };
    let tail_room = (left_limit + extra)
        .saturating_sub(before.len())
        .saturating_sub(gap);
    let (tail, omitted_right) = split_field(
        suffix,
        tail_room.saturating_sub(1).min(suffix.len()),
        true,
        word,
    );
    let head_room = right_limit
        .saturating_sub(keyafter.len())
        .saturating_sub(gap);
    let (_, head) = split_field(prefix, prefix.len().saturating_sub(head_room), false, word);
    // Before the keyword, dropping only leading whitespace does not
    // truncate text. A wrapped head instead marks a clipped field edge.
    let left_truncated = if head.is_empty() {
        !prefix.is_empty() || !trim_right(&full_left[..full_left.len() - context.len()]).is_empty()
    } else {
        skip > 0 || prefix.len() > head_room
    };
    let left_mark = if left_truncated { mark } else { &[] };
    let right_mark = if omitted_right.is_empty() {
        &[][..]
    } else {
        mark
    };

    let left_start = line.len();
    if !tail.is_empty() {
        line.extend(printable(tail));
        line.extend_from_slice(right_mark);
    }
    let before_mark = if head.is_empty() { left_mark } else { &[] };
    let used = line.len() - left_start + before_mark.len() + before.len();
    append_spaces(
        &mut line,
        (half + extra).saturating_sub(gap).saturating_sub(used),
    );
    line.extend_from_slice(before_mark);
    line.extend(printable(before));
    append_spaces(&mut line, gap);

    let right_start = line.len();
    line.extend(printable(keyafter));
    if tail.is_empty() {
        line.extend_from_slice(right_mark);
    }
    if !head.is_empty() || (cfg.auto_reference && cfg.right_side_refs) {
        let head_mark = if head.is_empty() { &[][..] } else { left_mark };
        let used = line.len() - right_start + head_mark.len() + head.len();
        append_spaces(&mut line, half.saturating_sub(used));
        line.extend_from_slice(head_mark);
        line.extend(printable(head));
    }
    if cfg.auto_reference && cfg.right_side_refs {
        append_spaces(&mut line, gap);
        line.extend_from_slice(reference_text(source, occ).as_bytes());
    }
    line.push(b'\n');
    out.write_all(&line)
}

fn emit_roff_line(
    source: &SourceText,
    occ: &Occurrence,
    cfg: &Config,
    out: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let before = printable(trim_left(trim_right(
        &source.text[occ.context_start..occ.start.min(source.text.len())],
    )));
    let end = occ.context_end.min(source.text.len());
    let key_start = occ.start.min(end);
    let keyafter = printable(trim_left(trim_right(&source.text[key_start..end])));
    let mut line = Vec::new();
    line.push(b'.');
    line.extend_from_slice(cfg.macro_name.as_bytes());
    line.extend_from_slice(b" \"\" \"");
    line.extend_from_slice(&before);
    line.extend_from_slice(b"\" \"");
    line.extend_from_slice(&keyafter);
    line.extend_from_slice(b"\" \"\"\n");
    out.write_all(&line)
}

fn emit_tex_line(
    source: &SourceText,
    occ: &Occurrence,
    cfg: &Config,
    out: &mut dyn std::io::Write,
) -> std::io::Result<()> {
    let before = printable(trim_left(trim_right(
        &source.text[occ.context_start..occ.start.min(source.text.len())],
    )));
    let text = &source.text;
    let key_end = occ.end.min(text.len());
    let key = printable(&text[occ.start.min(key_end)..key_end]);
    let end = occ.context_end.min(text.len());
    let after = printable(trim_right(&text[key_end..end]));
    let mut line = Vec::new();
    line.push(b'\\');
    line.extend_from_slice(cfg.macro_name.as_bytes());
    line.extend_from_slice(b" {}{");
    line.extend_from_slice(&before);
    line.extend_from_slice(b"}{");
    line.extend_from_slice(&key);
    line.extend_from_slice(b"}{");
    line.extend_from_slice(&after);
    line.extend_from_slice(b"}{}\n");
    out.write_all(&line)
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

    // GNU byte-verified shapes (probed in target/probe/pt2.sh: these exact
    // inputs printed exactly these lines).
    const HW: &str = "hello world\n";
    const AB: &str = "aaa bbb ccc ddd\n";

    #[test]
    fn zero_line_width_is_fatal() {
        let r = run(&[], "abc\n", &["-w", "0"]);
        assert_eq!(
            (r.rc, r.out, r.err),
            (1, String::new(), "ptx: invalid line width: '0'\n".into())
        );
    }

    #[test]
    fn indexed_layout_propagates_a_full_output_stream() {
        let sc = ScratchCtx::new("ptx-write");
        let mut h = MemIo::new("longkeyword one two three four");
        let mut io = h.split();
        let mut full = &mut [][..];
        io.stdout = &mut full;
        assert!(super::ptx_cmd(&["-w8".into()], &mut io, &sc.ctx()).is_err());
    }

    #[test]
    fn dumb_default_matches_gnu_bytes() {
        // GNU: 39 spaces + "hello world"; 31 spaces + hello + 3 + world
        let r = run(&[("hw.txt", HW)], "", &["hw.txt"]);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out, "                                       hello world\n                               hello   world\n");
    }

    #[test]
    fn dumb_layout_matches_gnu_94() {
        for (args, expected) in [
            (&["-w", "8"][..], "       aaa/\n    /   bbb/\n    /   ccc/\n    /   ddd\n"),
            (&["-w", "24"][..], "   ccc/        aaa bbb\n         aaa   bbb ccc/\n     aaa bbb   ccc ddd\n     bbb ccc   ddd      aaa\n"),
            (&["-w", "30"][..], "   ddd            aaa bbb ccc\n            aaa   bbb ccc ddd\n        aaa bbb   ccc ddd\n        bbb ccc   ddd         aaa\n"),
        ] {
            let r = run(&[], AB, args);
            assert_eq!(r.rc, 0);
            assert_eq!(r.out, expected, "{args:?}");
        }
        let r = run(&[], "keyword\n", &["-g", "1", "-w", "8", "-F", ""]);
        assert_eq!(r.out, "     keyword\n");
    }

    #[test]
    fn oversized_keyword_keeps_the_marker_for_omitted_context() {
        let r = run(&[], "supercalifragilistic alpha\n", &["-w", "8"]);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out, "    /   alpha\n       supercalifragilistic/\n");
    }

    #[test]
    fn leading_spaces_and_wrapped_head_have_distinct_truncation_rules() {
        let r = run(&[], "  a b", &["-w", "1", "-R"]);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out, "   a/\n/   b\n");
        let r = run(&[], " a   b   cd ", &["-w", "14", "-g", "2"]);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out, "          a   b/\n      a  b/\n      b  cd   /a\n");
    }

    #[test]
    fn default_context_follows_sentences_but_references_follow_lines() {
        for (input, expected) in [
            ("a\nb\n", "         a b\n     a   b\n"),
            ("a.  b\n", "         a.\n         b\n"),
            ("a?\"\n  b\n", "         a?\"\n         b\n"),
            ("a!\tb\n", "         a!\n         b\n"),
        ] {
            let r = run(&[], input, &["-w", "12"]);
            assert_eq!(r.rc, 0);
            assert_eq!(r.out, expected, "{input:?}");
        }
        let r = run(&[], "a\nb\n", &["-A", "-w", "24"]);
        assert_eq!(r.out, ":1:           a b\n:2:       a   b\n");
    }

    #[test]
    fn roff_and_tex_match_gnu_bytes() {
        let r = run(&[("hw.txt", HW)], "", &["-O", "hw.txt"]);
        assert_eq!(r.rc, 0);
        assert_eq!(
            r.out,
            ".xx \"\" \"\" \"hello world\" \"\"\n.xx \"\" \"hello\" \"world\" \"\"\n"
        );

        let r = run(&[("hw.txt", HW)], "", &["-T", "hw.txt"]);
        assert_eq!(r.rc, 0);
        assert_eq!(
            r.out,
            "\\xx {}{}{hello}{ world}{}\n\\xx {}{hello}{world}{}{}\n"
        );

        // -M renames the macro (GNU probed .zz)
        let r = run(&[("hw.txt", HW)], "", &["-M", "zz", "-O", "hw.txt"]);
        assert_eq!(r.rc, 0);
        assert!(r.out.starts_with(".zz \"\" \"\" \"hello world\" \"\"\n"));

        // --format=r abbreviates to roff (GNU probed)
        let r = run(&[("hw.txt", HW)], "", &["--format=r", "hw.txt"]);
        assert_eq!(r.rc, 0);
        assert!(r.out.starts_with(".xx "));
        // --format=t abbreviates to tex
        let r = run(&[("hw.txt", HW)], "", &["--format=t", "hw.txt"]);
        assert_eq!(r.rc, 0);
        assert!(r.out.starts_with("\\xx "));
        // invalid --format: GNU block, rc 1
        let r = run(&[("hw.txt", HW)], "", &["--format=bad", "hw.txt"]);
        assert_eq!(r.rc, 1);
        assert!(r.err.contains("invalid argument 'bad' for '--format'"));
        assert!(r.err.contains("Valid arguments are:"));
        // -t maps to roff (subset model)
        let r = run(&[("hw.txt", HW)], "", &["-t", "hw.txt"]);
        assert_eq!(r.rc, 0);
        assert!(r.out.starts_with(".xx "));
    }

    #[test]
    fn auto_reference_reserves_a_shared_left_column() {
        // GNU 9.4 reserves one extra line ordinal, including the 9 -> 10 boundary.
        for (last, label) in [(9, ":9:            "), (10, ":10:           ")] {
            let input = format!("alpha.{}zebra.\n", "\n".repeat(last - 1));
            let r = run(&[], &input, &["-A", "-w", "24"]);
            assert_eq!(r.rc, 0);
            assert!(r.err.is_empty());
            assert_eq!(r.out, format!(":1:            alpha.\n{label}zebra.\n"));
        }

        let r = run(
            &[("m", "a.\n"), ("long.txt", "z.\n")],
            "",
            &["-A", "-w", "24", "m", "long.txt"],
        );
        assert_eq!(r.rc, 0);
        assert!(r.err.is_empty());
        assert_eq!(r.out, "m:1:              a.\nlong.txt:1:       z.\n");
    }

    #[test]
    fn break_file_keeps_reference_width_across_the_digit_boundary() {
        let r = run(
            &[("brk", " \n")],
            "alpha.\n\n\n\n\n\n\n\nzebra.\n",
            &["-A", "-w24", "-b", "brk"],
        );
        assert_eq!(r.out, ":1:            alpha.\n:9:            zebra.\n");
    }

    #[test]
    fn auto_reference_and_right_side() {
        let r = run(&[("o.txt", "one\n")], "", &["-A", "o.txt"]);
        assert_eq!(r.rc, 0);
        let expected = "o.txt:1:                                 one\n";
        assert_eq!(r.out, expected);

        let r = run(&[], "one\n", &["-A", "-w", "20"]);
        assert_eq!(r.out, ":1:         one\n");

        // -R moves the reference to the right edge
        let r = run(&[("hw.txt", HW)], "", &["-R", "-A", "hw.txt"]);
        assert_eq!(r.rc, 0);
        let lines: Vec<&str> = r.out.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with("hw.txt:1"));
        assert!(lines[1].ends_with("hw.txt:1"));
    }

    #[test]
    fn word_splitting_models() {
        // default: alphabetic words only -> digits are separators
        let r = run(&[("d.txt", "ab12cd\n")], "", &["d.txt"]);
        assert_eq!(r.rc, 0);
        let mut sorted: Vec<&str> = r.out.trim_end().lines().collect();
        sorted.sort();
        // keys: ab, cd; each line right-aligns its before-field
        assert_eq!(sorted.len(), 2);
        assert!(r.out.contains("cd"));
        assert!(r.out.contains("ab"));

        // -G traditional: whitespace-delimited words -> "ab12cd" is one word
        let r = run(&[("d.txt", "ab12cd\n")], "", &["-G", "d.txt"]);
        assert_eq!(r.rc, 0);
        assert!(r.out.contains("ab12cd"));

        // -b break file: chars in the file break words
        let r = run(
            &[("d.txt", "ab:cd\n"), ("brk", ":")],
            "",
            &["-b", "brk", "d.txt"],
        );
        assert_eq!(r.rc, 0);
        assert!(r.out.contains("cd"));
        assert!(r.out.contains("ab"));
    }

    #[test]
    fn ignore_and_only_files() {
        let r = run(
            &[("hw.txt", HW), ("ig", "hello")],
            "",
            &["-i", "ig", "hw.txt"],
        );
        assert_eq!(r.rc, 0);
        // only "world" remains
        assert_eq!(r.out.lines().count(), 1);
        assert!(r.out.contains("world"));

        let r = run(
            &[("hw.txt", HW), ("on", "hello")],
            "",
            &["-o", "on", "hw.txt"],
        );
        assert_eq!(r.rc, 0);
        assert_eq!(r.out.lines().count(), 1);
        assert!(r.out.contains("hello"));
    }

    #[test]
    fn ignore_case_folds_the_sort_key() {
        let content = "Apple banana\napple cherry\n";
        let plain = run(&[("c.txt", content)], "", &["c.txt"]);
        let folded = run(&[("c.txt", content)], "", &["-f", "c.txt"]);
        assert_eq!(plain.rc, 0);
        assert_eq!(folded.rc, 0);
        // With -f, "Apple" and "apple" share one sort key ("apple") so the
        // two apple-key rows are the first two output lines; the keyword
        // column starts at `half` (39) in the dumb layout.
        let fp: Vec<&str> = folded.out.lines().collect();
        assert_eq!(fp.len(), 4, "folded={}", folded.out);
        let keyword = |l: &str| -> String {
            let col = 39.min(l.len());
            l[col..].split_whitespace().next().unwrap_or("").to_string()
        };
        assert!(
            keyword(fp[0]).eq_ignore_ascii_case("apple"),
            "{}",
            folded.out
        );
        assert!(
            keyword(fp[1]).eq_ignore_ascii_case("apple"),
            "{}",
            folded.out
        );
        assert_ne!(keyword(fp[2]), keyword(fp[0]), "{}", folded.out);
    }

    #[test]
    fn errors_and_options() {
        // missing file: GNU ptx swallow_file_in_memory prints the bare,
        // quotef-quoted name and strerror (`error (..., "%s", quotef
        // (file_name))`), NOT a "cannot open ... for reading" template.
        // Probed coreutils 9.4, WSL: "ptx: nofile.txt: No such file or
        // directory" rc 1.
        let r = run(&[], "", &["nofile.txt"]);
        assert_eq!(r.rc, 1);
        assert_eq!(r.err, "ptx: nofile.txt: No such file or directory\n");
        // a name with shell-special bytes is quotef-quoted (probed:
        // "ptx: 'a b.txt': No such file or directory")
        let r = run(&[], "", &["a b.txt"]);
        assert_eq!(r.rc, 1);
        assert_eq!(r.err, "ptx: 'a b.txt': No such file or directory\n");
        // directory (GNU probed: "ptx: .: Is a directory")
        let r = run(&[], "", &["."]);
        assert_eq!(r.rc, 1);
        assert!(r.err.contains("Is a directory"));
        // empty input: no output, rc 0
        let r = run(&[("empty.txt", "")], "", &["empty.txt"]);
        assert_eq!((r.rc, r.out.as_str()), (0, ""));
        // stdin default
        let r = run(&[], "x y\n", &[]);
        assert_eq!(r.rc, 0);
        assert_eq!(r.out.lines().count(), 2);
        // bad width (GNU probed "invalid line width: 'xyz'")
        let r = run(&[("hw.txt", HW)], "", &["-w", "xyz", "hw.txt"]);
        assert_eq!(r.rc, 1);
        assert!(r.err.contains("invalid line width: 'xyz'"));
        // gap 0 (GNU probed "invalid gap width: '0'")
        let r = run(&[("hw.txt", HW)], "", &["-g", "0", "hw.txt"]);
        assert_eq!(r.rc, 1);
        assert!(r.err.contains("invalid gap width: '0'"));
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
    fn gap_and_truncation_flags_render() {
        // -F changes the marker on truncated fields.
        let r = run(&[("ab.txt", AB)], "", &["-F", "...", "-w", "20", "ab.txt"]);
        assert_eq!(r.rc, 0);
        // fields truncate at these widths (probed GNU identical rows 1-2)
        assert!(r.out.contains("..."));
    }

    #[test]
    fn multiple_files_concatenate_occurrences() {
        let r = run(
            &[("o.txt", "one\n"), ("hw.txt", HW)],
            "",
            &["o.txt", "hw.txt"],
        );
        assert_eq!(r.rc, 0);
        // keys sorted: hello, one, world
        let keys: Vec<&str> = r
            .out
            .lines()
            .map(|l| {
                let idx = l.trim_start().len();
                l.trim_start()
            })
            .flat_map(|l| l.split_whitespace())
            .collect();
        assert!(keys.contains(&"hello") && keys.contains(&"one") && keys.contains(&"world"));
        // GNU's default multi-file output wraps context across the file
        // boundary (probed divergence) -> classification win, rc-only there.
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
        // GNU coreutils ptx slices fallback non-whitespace fields by raw byte
        // offset (producing partial UTF-8 bytes when `limit` lands mid-codepoint):
        // - `printf 'hello—中文\n' | ptx -w 14` -> limit=5 -> `hello/`
        // - `printf 'hello—中文\n' | ptx -w 16` -> limit=6 -> `hello\xe2/`
        // - `printf 'hello—中文\n' | ptx -w 18` -> limit=7 -> `hello\xe2\x80/`
        let r14 = run(&[], "hello—中文\n", &["-w", "14"]);
        assert_eq!(r14.rc, 0);
        assert!(
            r14.raw_out.windows(6).any(|w| w == b"hello/"),
            "raw_out={:?}",
            r14.raw_out
        );

        let r16 = run(&[], "hello—中文\n", &["-w", "16"]);
        assert_eq!(r16.rc, 0);
        assert!(
            r16.raw_out.windows(7).any(|w| w == b"hello\xe2/"),
            "raw_out={:?}",
            r16.raw_out
        );

        let r18 = run(&[], "hello—中文\n", &["-w", "18"]);
        assert_eq!(r18.rc, 0);
        assert!(
            r18.raw_out.windows(8).any(|w| w == b"hello\xe2\x80/"),
            "raw_out={:?}",
            r18.raw_out
        );

        // Before-field fallback byte truncation (GNU probed):
        // - `printf '中文— hello\n' | ptx -w 18` -> limit=4 -> `/\x87\xe2\x80\x94   hello`
        // - `printf '中文— hello\n' | ptx -w 20` -> limit=5 -> `/\x96\x87\xe2\x80\x94   hello`
        let b18 = run(&[], "中文— hello\n", &["-w", "18"]);
        assert_eq!(b18.rc, 0);
        assert!(
            b18.raw_out
                .windows(13)
                .any(|w| w == b"/\x87\xe2\x80\x94   hello"),
            "raw_out={:?}",
            b18.raw_out
        );

        let b20 = run(&[], "中文— hello\n", &["-w", "20"]);
        assert_eq!(b20.rc, 0);
        assert!(
            b20.raw_out
                .windows(14)
                .any(|w| w == b"/\x96\x87\xe2\x80\x94   hello"),
            "raw_out={:?}",
            b20.raw_out
        );
    }
}
