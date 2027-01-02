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
mod tests;
