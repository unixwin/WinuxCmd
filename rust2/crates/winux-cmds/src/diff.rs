//! `diff` — compare files line by line (`#1488`).
//!
//! Ported from `src/commands/diff.cpp` (`std`-only, explicit `Io`/`Ctx`,
//! zero process globals).

use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::Path;

use winux_core::{CmdResult, Ctx, Io, StdioMeta};

use crate::argopt::{self, OptSpec};
use crate::bre::Regex;
use crate::diff_engine as de;
use crate::{fsutil, glob, gnuhelp};

const OPTS: &[OptSpec] = &[
    OptSpec { short: None, long: "normal", takes_value: false },
    OptSpec { short: Some('q'), long: "brief", takes_value: false },
    OptSpec { short: Some('s'), long: "report-identical-files", takes_value: false },
    OptSpec { short: Some('c'), long: "context", takes_value: true },
    OptSpec { short: Some('C'), long: "", takes_value: true },
    OptSpec { short: Some('u'), long: "unified", takes_value: true },
    OptSpec { short: Some('U'), long: "", takes_value: true },
    OptSpec { short: Some('e'), long: "ed", takes_value: false },
    OptSpec { short: Some('f'), long: "forward-ed", takes_value: false },
    OptSpec { short: Some('n'), long: "rcs", takes_value: false },
    OptSpec { short: Some('y'), long: "side-by-side", takes_value: false },
    OptSpec { short: Some('W'), long: "width", takes_value: true },
    OptSpec { short: None, long: "left-column", takes_value: false },
    OptSpec { short: None, long: "suppress-common-lines", takes_value: false },
    OptSpec { short: Some('p'), long: "show-c-function", takes_value: false },
    OptSpec { short: Some('F'), long: "show-function-line", takes_value: true },
    OptSpec { short: None, long: "label", takes_value: true },
    OptSpec { short: Some('t'), long: "expand-tabs", takes_value: false },
    OptSpec { short: Some('T'), long: "initial-tab", takes_value: false },
    OptSpec { short: None, long: "tabsize", takes_value: true },
    OptSpec { short: None, long: "suppress-blank-empty", takes_value: false },
    OptSpec { short: Some('l'), long: "paginate", takes_value: false },
    OptSpec { short: Some('r'), long: "recursive", takes_value: false },
    OptSpec { short: None, long: "no-dereference", takes_value: false },
    OptSpec { short: Some('N'), long: "new-file", takes_value: false },
    OptSpec { short: None, long: "unidirectional-new-file", takes_value: false },
    OptSpec { short: None, long: "ignore-file-name-case", takes_value: false },
    OptSpec { short: None, long: "no-ignore-file-name-case", takes_value: false },
    OptSpec { short: Some('x'), long: "exclude", takes_value: true },
    OptSpec { short: Some('X'), long: "exclude-from", takes_value: true },
    OptSpec { short: Some('S'), long: "starting-file", takes_value: true },
    OptSpec { short: None, long: "from-file", takes_value: true },
    OptSpec { short: None, long: "to-file", takes_value: true },
    OptSpec { short: Some('i'), long: "ignore-case", takes_value: false },
    OptSpec { short: Some('E'), long: "ignore-tab-expansion", takes_value: false },
    OptSpec { short: Some('Z'), long: "ignore-trailing-space", takes_value: false },
    OptSpec { short: Some('b'), long: "ignore-space-change", takes_value: false },
    OptSpec { short: Some('w'), long: "ignore-all-space", takes_value: false },
    OptSpec { short: Some('B'), long: "ignore-blank-lines", takes_value: false },
    OptSpec { short: Some('I'), long: "ignore-matching-lines", takes_value: true },
    OptSpec { short: Some('a'), long: "text", takes_value: false },
    OptSpec { short: None, long: "strip-trailing-cr", takes_value: false },
    OptSpec { short: Some('D'), long: "ifdef", takes_value: true },
    OptSpec { short: None, long: "old-group-format", takes_value: true },
    OptSpec { short: None, long: "new-group-format", takes_value: true },
    OptSpec { short: None, long: "changed-group-format", takes_value: true },
    OptSpec { short: None, long: "unchanged-group-format", takes_value: true },
    OptSpec { short: None, long: "line-format", takes_value: true },
    OptSpec { short: None, long: "old-line-format", takes_value: true },
    OptSpec { short: None, long: "new-line-format", takes_value: true },
    OptSpec { short: None, long: "unchanged-line-format", takes_value: true },
    OptSpec { short: Some('d'), long: "minimal", takes_value: false },
    OptSpec { short: None, long: "horizon-lines", takes_value: true },
    OptSpec { short: None, long: "speed-large-files", takes_value: false },
    OptSpec { short: None, long: "color", takes_value: true },
    OptSpec { short: None, long: "palette", takes_value: true },
    OptSpec { short: None, long: "binary", takes_value: false },
    OptSpec { short: Some('v'), long: "version", takes_value: false },
];

const HELP: &str = "\
Usage: diff [OPTION]... FILES
Compare FILES line by line.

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
  -t, --expand-tabs             expand tabs to spaces in output
  -T, --initial-tab             make tabs line up by prepending a tab
      --tabsize=NUM             tab stops every NUM (default 8) print columns
  -l, --paginate                pass output through 'pr' to paginate it
  -r, --recursive               recursively compare any subdirectories found
  -N, --new-file                treat absent files as empty
      --unidirectional-new-file treat absent first files as empty
  -x, --exclude=PAT             exclude files that match PAT
  -X, --exclude-from=FILE       exclude files that match any pattern in FILE
  -S, --starting-file=FILE      start with FILE when comparing directories
      --from-file=FILE1         compare FILE1 to all operands
      --to-file=FILE2           compare all operands to FILE2
  -i, --ignore-case             ignore case differences in file contents
  -E, --ignore-tab-expansion    ignore changes due to tab expansion
  -Z, --ignore-trailing-space   ignore white space at line end
  -b, --ignore-space-change     ignore changes in the amount of white space
  -w, --ignore-all-space        ignore all white space
  -B, --ignore-blank-lines      ignore changes where lines are all blank
  -I, --ignore-matching-lines=RE  ignore changes where all lines match RE
  -a, --text                    treat all files as text
      --strip-trailing-cr       strip trailing carriage return on input
  -D, --ifdef=NAME              output merged file with '#ifdef NAME' diffs
      --help                    display this help and exit
  -v, --version                 output version information and exit
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum OutputMode {
    Normal,
    Unified,
    Context,
    SideBySide,
    Ed,
    ForwardEd,
    Rcs,
    Format,
}

#[derive(Default, Clone)]
struct FormatDirectives {
    changed_group: String,
    old_group: String,
    new_group: String,
    unchanged_group: String,
    line: String,
    old_line: String,
    new_line: String,
    unchanged_line: String,
}

impl FormatDirectives {
    fn has_any(&self) -> bool {
        !self.changed_group.is_empty()
            || !self.old_group.is_empty()
            || !self.new_group.is_empty()
            || !self.unchanged_group.is_empty()
            || !self.line.is_empty()
            || !self.old_line.is_empty()
            || !self.new_line.is_empty()
            || !self.unchanged_line.is_empty()
    }
}

struct DiffColors {
    on: bool,
}

impl DiffColors {
    fn bold(&self, s: &str) -> String {
        if self.on { format!("\x1b[1m{s}\x1b[0m") } else { s.to_string() }
    }
    fn cyan(&self, s: &str) -> String {
        if self.on { format!("\x1b[36m{s}\x1b[0m") } else { s.to_string() }
    }
    fn red(&self, s: &str) -> String {
        if self.on { format!("\x1b[31m{s}\x1b[0m") } else { s.to_string() }
    }
    fn green(&self, s: &str) -> String {
        if self.on { format!("\x1b[32m{s}\x1b[0m") } else { s.to_string() }
    }
}

struct PairConfig {
    brief: bool,
    ignore_all_space: bool,
    ignore_blank_lines: bool,
    ignore_space_change: bool,
    ignore_case: bool,
    ignore_trailing_space: bool,
    ignore_tab_expansion: bool,
    strip_trailing_cr: bool,
    report_identical: bool,
    new_file: bool,
    unidirectional_new_file: bool,
    tabsize: i32,
    expand_tabs: bool,
    ignore_matching: de::IgnoreMatchingPatterns,
    output_mode: OutputMode,
    context: usize,
    side_width: i32,
    suppress_common: bool,
    left_column: bool,
    colors: DiffColors,
    func_re: Option<Regex>,
    func_show_c: bool,
    formats: FormatDirectives,
}

#[derive(Clone)]
struct DiffLabel {
    text: String,
    custom: bool,
}

struct DiffHunk {
    edit_start: usize,
    edit_end: usize,
    file1_start: usize,
    file1_end: usize,
    file2_start: usize,
    file2_end: usize,
}

fn build_diff_hunks(
    edits: &[de::Edit],
    line1_count: usize,
    line2_count: usize,
    context: usize,
) -> Vec<DiffHunk> {
    if edits.is_empty() {
        return Vec::new();
    }
    let mut groups: Vec<(usize, usize)> = Vec::new();
    if context == 0 {
        let mut in_run = false;
        let mut run_start = 0usize;
        for (i, e) in edits.iter().enumerate() {
            if e.kind == de::EditType::Keep {
                if in_run {
                    groups.push((run_start, i));
                    in_run = false;
                }
            } else if !in_run {
                run_start = i;
                in_run = true;
            }
        }
        if in_run {
            groups.push((run_start, edits.len()));
        }
    } else {
        let mut hunk_start = 0usize;
        let mut have_prev = false;
        let mut prev1 = 0usize;
        let mut prev2 = 0usize;
        for (i, e) in edits.iter().enumerate() {
            if e.kind == de::EditType::Keep {
                continue;
            }
            if have_prev {
                let gap1 = e.line1_index.saturating_sub(prev1 + 1);
                let gap2 = e.line2_index.saturating_sub(prev2 + 1);
                if gap1.max(gap2) > context.saturating_mul(2) {
                    groups.push((hunk_start, i));
                    hunk_start = i;
                }
            }
            have_prev = true;
            prev1 = e.line1_index;
            prev2 = e.line2_index;
        }
        groups.push((hunk_start, edits.len()));
    }

    let mut hunks = Vec::with_capacity(groups.len());
    for (gs, ge) in groups {
        let mut f1s = line1_count;
        let mut f1e = 0usize;
        let mut f2s = line2_count;
        let mut f2e = 0usize;
        for e in &edits[gs..ge] {
            if e.kind == de::EditType::Del {
                f1s = f1s.min(e.line1_index);
                f1e = f1e.max(e.line1_index + 1);
            } else if e.kind == de::EditType::Ins {
                f2s = f2s.min(e.line2_index);
                f2e = f2e.max(e.line2_index + 1);
            }
        }
        if f1s == line1_count {
            f1s = edits[gs].line1_index;
            f1e = f1s;
        }
        if f2s == line2_count {
            f2s = edits[gs].line2_index;
            f2e = f2s;
        }
        hunks.push(DiffHunk {
            edit_start: gs,
            edit_end: ge,
            file1_start: f1s.saturating_sub(context),
            file1_end: (f1e + context).min(line1_count),
            file2_start: f2s.saturating_sub(context),
            file2_end: (f2e + context).min(line2_count),
        });
    }
    hunks
}

fn find_function_line(
    lines: &[String],
    bound: usize,
    func_re: Option<&Regex>,
    func_show_c: bool,
) -> String {
    let mut i = bound.min(lines.len());
    while i > 0 {
        i -= 1;
        let line = &lines[i];
        let matched = if let Some(re) = func_re {
            re.matches_anywhere(line.as_bytes())
        } else if func_show_c && !line.is_empty() {
            let b = line.as_bytes()[0];
            b.is_ascii_alphabetic() || b == b'_' || b == b'$'
        } else {
            false
        };
        if matched {
            let mut text = line.clone();
            if text.len() > 40 {
                text.truncate(40);
            }
            while text.ends_with([' ', '\r']) {
                text.pop();
            }
            return text;
        }
    }
    String::new()
}

fn format_unified_range(start: usize, count: usize) -> String {
    if count == 1 {
        start.to_string()
    } else {
        format!("{start},{count}")
    }
}

fn format_context_range(start: usize, count: usize) -> String {
    if count == 1 {
        start.to_string()
    } else if count == 0 {
        format!("{start},0")
    } else {
        format!("{start},{}", start + count - 1)
    }
}

fn drop_ignored_hunks(
    edits: &[de::Edit],
    lines1: &[String],
    lines2: &[String],
    ignore_blank: bool,
    ignore_matching: &de::IgnoreMatchingPatterns,
) -> Vec<de::Edit> {
    if !ignore_blank && ignore_matching.empty() {
        return edits.to_vec();
    }
    let mut result = Vec::with_capacity(edits.len());
    let mut pending_l: Vec<usize> = Vec::new();
    let mut pending_r: Vec<usize> = Vec::new();
    let mut k = 0usize;
    while k < edits.len() {
        if edits[k].kind == de::EditType::Keep {
            let start = k;
            while k < edits.len() && edits[k].kind == de::EditType::Keep {
                k += 1;
            }
            let mut left = std::mem::take(&mut pending_l);
            let mut right = std::mem::take(&mut pending_r);
            for e in &edits[start..k] {
                left.push(e.line1_index);
                right.push(e.line2_index);
            }
            let paired = left.len().min(right.len());
            for i in 0..paired {
                result.push(de::Edit {
                    kind: de::EditType::Keep,
                    line1_index: left[i],
                    line2_index: right[i],
                });
            }
            pending_l.extend_from_slice(&left[paired..]);
            pending_r.extend_from_slice(&right[paired..]);
            continue;
        }
        let start = k;
        while k < edits.len() && edits[k].kind != de::EditType::Keep {
            k += 1;
        }
        let all_ignored = edits[start..k].iter().all(|e| {
            let line = if e.kind == de::EditType::Del {
                &lines1[e.line1_index]
            } else {
                &lines2[e.line2_index]
            };
            (ignore_blank && de::line_is_blank(line)) || ignore_matching.matches_line(line)
        });
        if all_ignored {
            for e in &edits[start..k] {
                if e.kind == de::EditType::Del {
                    pending_l.push(e.line1_index);
                } else {
                    pending_r.push(e.line2_index);
                }
            }
            continue;
        }
        result.extend_from_slice(&edits[start..k]);
    }
    result
}

/// [GNU] diff.c prints each file header as the name followed by the
/// file's mtime, unless --label replaced the name
/// (print_context_label/print_context_header): local time, nanoseconds and
/// the numeric zone as `%Y-%m-%d %H:%M:%S.%N %z` (3.10 probe). An
/// unreadable path - the "-" stdin operand included - gets the bare name.
fn diff_header_text(label: &DiffLabel, path: &str, ctx: &Ctx) -> String {
    if label.custom || de::operand_is_stdin(path) {
        return label.text.clone();
    }
    let Ok(md) = fs::metadata(fsutil::resolve(ctx, path)) else {
        return label.text.clone();
    };
    let Ok(mtime) = md.modified() else {
        return label.text.clone();
    };
    let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) else {
        return label.text.clone();
    };
    let epoch = dur.as_secs() as i64;
    let zone = crate::date::effective_zone(false, ctx.env);
    let (offset, name) = zone.at(epoch);
    let dt = crate::date::DateTime::from_epoch_ns(epoch, offset, name, dur.subsec_nanos());
    format!(
        "{}\t{}",
        label.text,
        crate::date::strftime(&dt, "%Y-%m-%d %H:%M:%S.%N %z")
    )
}

fn output_unified_diff(
    path1: &str,
    path2: &str,
    lines1: &[String],
    lines2: &[String],
    edits: &[de::Edit],
    context: usize,
    label1: &DiffLabel,
    label2: &DiffLabel,
    cfg: &PairConfig,
    ctx: &Ctx,
    out: &mut String,
) {
    let hunks = build_diff_hunks(edits, lines1.len(), lines2.len(), context);
    if hunks.is_empty() {
        return;
    }
    out.push_str(
        &cfg
            .colors
            .bold(&format!("--- {}", diff_header_text(label1, path1, ctx))),
    );
    out.push('\n');
    out.push_str(
        &cfg
            .colors
            .bold(&format!("+++ {}", diff_header_text(label2, path2, ctx))),
    );
    out.push('\n');

    for hunk in &hunks {
        let mut header = format!(
            "@@ -{} +{} @@",
            format_unified_range(hunk.file1_start + 1, hunk.file1_end - hunk.file1_start),
            format_unified_range(hunk.file2_start + 1, hunk.file2_end - hunk.file2_start),
        );
        if cfg.func_re.is_some() || cfg.func_show_c {
            let func = find_function_line(lines1, hunk.file1_start, cfg.func_re.as_ref(), cfg.func_show_c);
            if !func.is_empty() {
                header.push(' ');
                header.push_str(&func);
            }
        }
        out.push_str(&cfg.colors.cyan(&header));
        out.push('\n');

        let mut i1 = hunk.file1_start;
        let mut i2 = hunk.file2_start;
        for edit in &edits[hunk.edit_start..hunk.edit_end] {
            match edit.kind {
                de::EditType::Keep => {
                    if edit.line1_index < hunk.file1_start
                        || edit.line1_index >= hunk.file1_end
                        || edit.line2_index < hunk.file2_start
                        || edit.line2_index >= hunk.file2_end
                    {
                        continue;
                    }
                    while i1 < edit.line1_index && i1 < hunk.file1_end {
                        out.push(' ');
                        out.push_str(&lines1[i1]);
                        out.push('\n');
                        i1 += 1;
                        i2 += 1;
                    }
                    out.push(' ');
                    out.push_str(&lines1[edit.line1_index]);
                    out.push('\n');
                    i1 += 1;
                    i2 += 1;
                }
                de::EditType::Del => {
                    if edit.line1_index < hunk.file1_start || edit.line1_index >= hunk.file1_end {
                        continue;
                    }
                    while i1 < edit.line1_index && i1 < hunk.file1_end {
                        out.push(' ');
                        out.push_str(&lines1[i1]);
                        out.push('\n');
                        i1 += 1;
                        i2 += 1;
                    }
                    out.push_str(&cfg.colors.red(&format!("-{}", lines1[edit.line1_index])));
                    out.push('\n');
                    i1 += 1;
                }
                de::EditType::Ins => {
                    if edit.line2_index < hunk.file2_start || edit.line2_index >= hunk.file2_end {
                        continue;
                    }
                    while i2 < edit.line2_index && i2 < hunk.file2_end {
                        out.push(' ');
                        out.push_str(&lines2[i2]);
                        out.push('\n');
                        i1 += 1;
                        i2 += 1;
                    }
                    out.push_str(&cfg.colors.green(&format!("+{}", lines2[edit.line2_index])));
                    out.push('\n');
                    i2 += 1;
                }
            }
        }
        while i1 < hunk.file1_end && i2 < hunk.file2_end {
            out.push(' ');
            out.push_str(&lines1[i1]);
            out.push('\n');
            i1 += 1;
            i2 += 1;
        }
    }
}

fn output_context_diff(
    path1: &str,
    path2: &str,
    lines1: &[String],
    lines2: &[String],
    edits: &[de::Edit],
    context: usize,
    label1: &DiffLabel,
    label2: &DiffLabel,
    cfg: &PairConfig,
    ctx: &Ctx,
    out: &mut String,
) {
    let hunks = build_diff_hunks(edits, lines1.len(), lines2.len(), context);
    if hunks.is_empty() {
        return;
    }
    // [GNU] the context header carries the same name-plus-mtime shape as the
    // unified one (print_context_label in diffutils 3.10). Printing the bare
    // label here dropped the timestamp the oracle always shows.
    out.push_str(&cfg.colors.bold(&format!(
        "*** {}",
        diff_header_text(label1, path1, ctx)
    )));
    out.push('\n');
    out.push_str(&cfg.colors.bold(&format!(
        "--- {}",
        diff_header_text(label2, path2, ctx)
    )));
    out.push('\n');

    for hunk in &hunks {
        let has_del = edits[hunk.edit_start..hunk.edit_end]
            .iter()
            .any(|e| e.kind == de::EditType::Del);
        let has_ins = edits[hunk.edit_start..hunk.edit_end]
            .iter()
            .any(|e| e.kind == de::EditType::Ins);
        let mixed = has_del && has_ins;

        out.push_str(&cfg.colors.bold("***************"));
        out.push('\n');
        let mut old_hdr = format!(
            "*** {} ****",
            format_context_range(hunk.file1_start + 1, hunk.file1_end - hunk.file1_start)
        );
        if cfg.func_re.is_some() || cfg.func_show_c {
            let func = find_function_line(lines1, hunk.file1_start, cfg.func_re.as_ref(), cfg.func_show_c);
            if !func.is_empty() {
                old_hdr.push(' ');
                old_hdr.push_str(&func);
            }
        }
        out.push_str(&cfg.colors.cyan(&old_hdr));
        out.push('\n');

        let mut i1 = hunk.file1_start;
        for edit in &edits[hunk.edit_start..hunk.edit_end] {
            if edit.kind == de::EditType::Ins {
                continue;
            }
            if edit.line1_index < hunk.file1_start || edit.line1_index >= hunk.file1_end {
                continue;
            }
            while i1 < edit.line1_index && i1 < hunk.file1_end {
                out.push_str("  ");
                out.push_str(&lines1[i1]);
                out.push('\n');
                i1 += 1;
            }
            if edit.kind == de::EditType::Keep {
                out.push_str("  ");
            } else {
                out.push_str(if mixed { "! " } else { "- " });
            }
            out.push_str(&lines1[edit.line1_index]);
            out.push('\n');
            i1 += 1;
        }
        while i1 < hunk.file1_end {
            out.push_str("  ");
            out.push_str(&lines1[i1]);
            out.push('\n');
            i1 += 1;
        }

        let new_hdr = format!(
            "--- {} ----",
            format_context_range(hunk.file2_start + 1, hunk.file2_end - hunk.file2_start)
        );
        out.push_str(&cfg.colors.cyan(&new_hdr));
        out.push('\n');

        let mut i2 = hunk.file2_start;
        for edit in &edits[hunk.edit_start..hunk.edit_end] {
            if edit.kind == de::EditType::Del {
                continue;
            }
            if edit.line2_index < hunk.file2_start || edit.line2_index >= hunk.file2_end {
                continue;
            }
            while i2 < edit.line2_index && i2 < hunk.file2_end {
                out.push_str("  ");
                out.push_str(&lines2[i2]);
                out.push('\n');
                i2 += 1;
            }
            if edit.kind == de::EditType::Keep {
                out.push_str("  ");
            } else {
                out.push_str(if mixed { "! " } else { "+ " });
            }
            out.push_str(&lines2[edit.line2_index]);
            out.push('\n');
            i2 += 1;
        }
        while i2 < hunk.file2_end {
            out.push_str("  ");
            out.push_str(&lines2[i2]);
            out.push('\n');
            i2 += 1;
        }
    }
}

fn output_ed_script(edits: &[de::Edit], lines2: &[String], forward: bool, out: &mut String) {
    let hunks = de::build_script_hunks(edits);
    let fmt_ed = |s: usize, c: usize| {
        if c > 1 { format!("{s},{}", s + c - 1) } else { s.to_string() }
    };
    let fmt_fwd = |s: usize, c: usize| {
        if c > 1 { format!("{s} {}", s + c - 1) } else { s.to_string() }
    };
    if forward {
        for h in &hunks {
            if h.old_count > 0 && h.new_count > 0 {
                out.push_str(&format!("c{}\n", fmt_fwd(h.old_start, h.old_count)));
                for &idx in &h.ins_idx {
                    out.push_str(&lines2[idx]);
                    out.push('\n');
                }
                out.push_str(".\n");
            } else if h.new_count > 0 {
                out.push_str(&format!("a{}\n", fmt_fwd(h.ins_anchor, 1)));
                for &idx in &h.ins_idx {
                    out.push_str(&lines2[idx]);
                    out.push('\n');
                }
                out.push_str(".\n");
            } else {
                out.push_str(&format!("d{}\n", fmt_fwd(h.old_start, h.old_count)));
            }
        }
    } else {
        for h in hunks.iter().rev() {
            if h.old_count > 0 && h.new_count > 0 {
                out.push_str(&format!("{}c\n", fmt_ed(h.old_start, h.old_count)));
                for &idx in &h.ins_idx {
                    out.push_str(&lines2[idx]);
                    out.push('\n');
                }
                out.push_str(".\n");
            } else if h.new_count > 0 {
                out.push_str(&format!("{}a\n", h.ins_anchor));
                for &idx in &h.ins_idx {
                    out.push_str(&lines2[idx]);
                    out.push('\n');
                }
                out.push_str(".\n");
            } else {
                out.push_str(&format!("{}d\n", fmt_ed(h.old_start, h.old_count)));
            }
        }
    }
}

fn output_rcs_diff(edits: &[de::Edit], lines2: &[String], out: &mut String) {
    let hunks = de::build_script_hunks(edits);
    for h in &hunks {
        if h.old_count > 0 {
            out.push_str(&format!("d{} {}\n", h.old_start, h.old_count));
        }
        if h.new_count > 0 {
            let anchor = if h.old_count > 0 {
                h.old_start + h.old_count - 1
            } else {
                h.old_start.saturating_sub(1)
            };
            out.push_str(&format!("a{anchor} {}\n", h.new_count));
            for &idx in &h.ins_idx {
                out.push_str(&lines2[idx]);
                out.push('\n');
            }
        }
    }
}

#[derive(Default, Clone, Copy)]
struct GroupInfo {
    old_start: usize,
    old_count: usize,
    new_start: usize,
    new_count: usize,
}

fn expand_format(
    fmt: &str,
    lines1: &[String],
    lines2: &[String],
    group: GroupInfo,
    single_line: Option<(&str, usize, bool)>,
) -> String {
    let mut out = String::new();
    let bytes = fmt.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            out.push(bytes[i] as char);
            i += 1;
            continue;
        }
        i += 1;
        if i >= bytes.len() {
            out.push('%');
            break;
        }
        match bytes[i] {
            b'%' => {
                out.push('%');
                i += 1;
            }
            b'<' => {
                if let Some((sl, _, from_old)) = single_line {
                    if from_old {
                        out.push_str(sl);
                    }
                } else {
                    for k in 0..group.old_count {
                        out.push_str(&lines1[group.old_start - 1 + k]);
                        out.push('\n');
                    }
                }
                i += 1;
            }
            b'>' => {
                if let Some((sl, _, from_old)) = single_line {
                    if !from_old {
                        out.push_str(sl);
                    }
                } else {
                    for k in 0..group.new_count {
                        out.push_str(&lines2[group.new_start - 1 + k]);
                        out.push('\n');
                    }
                }
                i += 1;
            }
            b'=' => {
                if let Some((sl, _, _)) = single_line {
                    out.push_str(sl);
                } else {
                    for k in 0..group.old_count {
                        out.push_str(&lines1[group.old_start - 1 + k]);
                        out.push('\n');
                    }
                }
                i += 1;
            }
            b'L' => {
                if let Some((sl, _, _)) = single_line {
                    out.push_str(sl);
                }
                i += 1;
            }
            b'l' => {
                if let Some((sl, _, _)) = single_line {
                    out.push_str(sl.strip_suffix('\n').unwrap_or(sl));
                }
                i += 1;
            }
            other => {
                out.push('%');
                out.push(other as char);
                i += 1;
            }
        }
    }
    out
}

fn output_format_diff(
    edits: &[de::Edit],
    lines1: &[String],
    lines2: &[String],
    formats: &FormatDirectives,
    out: &mut String,
) {
    let mut i = 0usize;
    while i < edits.len() {
        if edits[i].kind == de::EditType::Keep {
            let mut j = i;
            while j < edits.len() && edits[j].kind == de::EditType::Keep {
                j += 1;
            }
            let group = GroupInfo {
                old_start: edits[i].line1_index + 1,
                old_count: j - i,
                new_start: edits[i].line2_index + 1,
                new_count: j - i,
            };
            if !formats.unchanged_group.is_empty() {
                out.push_str(&expand_format(
                    &formats.unchanged_group,
                    lines1,
                    lines2,
                    group,
                    None,
                ));
            } else {
                let lf = if !formats.unchanged_line.is_empty() {
                    &formats.unchanged_line
                } else {
                    &formats.line
                };
                for e in &edits[i..j] {
                    let mut line = lines1[e.line1_index].clone();
                    if !line.ends_with('\n') {
                        line.push('\n');
                    }
                    if lf.is_empty() {
                        out.push_str(&line);
                    } else {
                        let one = GroupInfo {
                            old_start: e.line1_index + 1,
                            new_start: e.line1_index + 1,
                            ..Default::default()
                        };
                        out.push_str(&expand_format(
                            lf,
                            lines1,
                            lines2,
                            one,
                            Some((&line, e.line1_index + 1, true)),
                        ));
                    }
                }
            }
            i = j;
            continue;
        }
        let mut j = i;
        let mut group = GroupInfo::default();
        while j < edits.len() && edits[j].kind != de::EditType::Keep {
            if edits[j].kind == de::EditType::Del {
                if group.old_count == 0 {
                    group.old_start = edits[j].line1_index + 1;
                }
                group.old_count += 1;
            } else {
                if group.new_count == 0 {
                    group.new_start = edits[j].line2_index + 1;
                }
                group.new_count += 1;
            }
            j += 1;
        }
        let chosen = if group.old_count > 0 && group.new_count > 0 {
            &formats.changed_group
        } else if group.old_count > 0 {
            &formats.old_group
        } else {
            &formats.new_group
        };
        if !chosen.is_empty() {
            out.push_str(&expand_format(chosen, lines1, lines2, group, None));
        } else {
            let old_lf = if !formats.old_line.is_empty() {
                &formats.old_line
            } else {
                &formats.line
            };
            let new_lf = if !formats.new_line.is_empty() {
                &formats.new_line
            } else {
                &formats.line
            };
            for e in &edits[i..j] {
                let from_old = e.kind == de::EditType::Del;
                let mut line = if from_old {
                    lines1[e.line1_index].clone()
                } else {
                    lines2[e.line2_index].clone()
                };
                if !line.ends_with('\n') {
                    line.push('\n');
                }
                let lf = if from_old { old_lf } else { new_lf };
                if lf.is_empty() {
                    out.push_str(&line);
                } else {
                    let ln = if from_old { e.line1_index + 1 } else { e.line2_index + 1 };
                    out.push_str(&expand_format(
                        lf,
                        lines1,
                        lines2,
                        GroupInfo {
                            old_start: e.line1_index + 1,
                            new_start: e.line2_index + 1,
                            ..Default::default()
                        },
                        Some((&line, ln, from_old)),
                    ));
                }
            }
        }
        i = j;
    }
}

fn output_normal_diff(
    lines1: &[String],
    lines2: &[String],
    edits: &[de::Edit],
    out: &mut String,
) {
    let mut hunks = build_diff_hunks(edits, lines1.len(), lines2.len(), 0);
    if hunks.is_empty() {
        return;
    }
    hunks.sort_by_key(|h| (h.file1_start, h.file2_start));
    let fmt_range = |start: usize, count: usize| {
        if count > 1 {
            format!("{start},{}", start + count - 1)
        } else {
            start.to_string()
        }
    };
    for hunk in &hunks {
        let mut dels = Vec::new();
        let mut inss = Vec::new();
        for e in &edits[hunk.edit_start..hunk.edit_end] {
            if e.kind == de::EditType::Del {
                dels.push(e.line1_index);
            } else if e.kind == de::EditType::Ins {
                inss.push(e.line2_index);
            }
        }
        dels.sort_unstable();
        inss.sort_unstable();
        if dels.is_empty() && inss.is_empty() {
            continue;
        }
        let n_del = hunk.file1_end - hunk.file1_start;
        let n_ins = hunk.file2_end - hunk.file2_start;
        if n_del == 0 {
            out.push_str(&format!(
                "{}a{}\n",
                hunk.file1_start,
                fmt_range(hunk.file2_start + 1, n_ins)
            ));
        } else if n_ins == 0 {
            out.push_str(&format!(
                "{}d{}\n",
                fmt_range(hunk.file1_start + 1, n_del),
                hunk.file2_start
            ));
        } else {
            out.push_str(&format!(
                "{}c{}\n",
                fmt_range(hunk.file1_start + 1, n_del),
                fmt_range(hunk.file2_start + 1, n_ins)
            ));
        }
        for idx in &dels {
            out.push_str("< ");
            out.push_str(&lines1[*idx]);
            out.push('\n');
        }
        if !dels.is_empty() && !inss.is_empty() {
            out.push_str("---\n");
        }
        for idx in &inss {
            out.push_str("> ");
            out.push_str(&lines2[*idx]);
            out.push('\n');
        }
    }
}

fn compare_file_pair(
    file1: &str,
    file2: &str,
    label1: &DiffLabel,
    label2: &DiffLabel,
    cfg: &PairConfig,
    ctx: &Ctx,
    io: &mut Io,
    out: &mut String,
) -> u32 {
    let in1 = match de::read_file_lines_result(ctx, io, file1) {
        Ok(v) => v,
        Err(e) => {
            if cfg.new_file || cfg.unidirectional_new_file {
                de::FileLines::default()
            } else {
                let _ = writeln!(io.stderr, "diff: {e}");
                return 2;
            }
        }
    };
    let in2 = match de::read_file_lines_result(ctx, io, file2) {
        Ok(v) => v,
        Err(e) => {
            if cfg.new_file {
                de::FileLines::default()
            } else {
                let _ = writeln!(io.stderr, "diff: {e}");
                return 2;
            }
        }
    };

    let normalize = |lines: &[String]| -> Vec<String> {
        let mut c = lines.to_vec();
        if cfg.strip_trailing_cr {
            c = de::strip_trailing_cr_lines(&c);
        }
        if cfg.ignore_trailing_space {
            c = de::strip_trailing_space_lines(&c);
        }
        if cfg.ignore_tab_expansion {
            c = de::normalize_tab_expansion_lines(&c, cfg.tabsize.max(1) as usize);
        }
        c = de::normalize_lines_for_compare(&c, cfg.ignore_all_space);
        if cfg.ignore_space_change {
            c = de::normalize_lines_space_change(&c);
        }
        if cfg.ignore_case {
            c = de::normalize_lines_case(&c);
        }
        c
    };

    let mut cmp1 = normalize(&in1.lines);
    let mut cmp2 = normalize(&in2.lines);
    let nl_insens = cfg.ignore_trailing_space || cfg.ignore_space_change || cfg.ignore_all_space;
    de::mark_incomplete_last_line(&mut cmp1, in1.ends_with_newline, nl_insens);
    de::mark_incomplete_last_line(&mut cmp2, in2.ends_with_newline, nl_insens);

    if cfg.brief {
        if cmp1 != cmp2 {
            out.push_str(&format!("Files {file1} and {file2} differ\n"));
            return 1;
        }
        if cfg.report_identical {
            out.push_str(&format!("Files {file1} and {file2} are identical\n"));
        }
        return 0;
    }

    let ignore_hunks = cfg.ignore_blank_lines || !cfg.ignore_matching.empty();
    let raw_edits = de::compute_diff(&cmp1, &cmp2);
    let final_edits = if ignore_hunks {
        drop_ignored_hunks(
            &raw_edits,
            &in1.lines,
            &in2.lines,
            cfg.ignore_blank_lines,
            &cfg.ignore_matching,
        )
    } else {
        raw_edits.clone()
    };

    let has_real_changes = final_edits.iter().any(|e| e.kind != de::EditType::Keep);
    let no_real_changes = cmp1 == cmp2 || (ignore_hunks && !has_real_changes);
    if no_real_changes {
        if cfg.report_identical {
            out.push_str(&format!("Files {file1} and {file2} are identical\n"));
            return 0;
        }
        if cfg.output_mode != OutputMode::SideBySide || cfg.suppress_common {
            return 0;
        }
    }

    match cfg.output_mode {
        OutputMode::Unified => output_unified_diff(
            file1,
            file2,
            &in1.lines,
            &in2.lines,
            &final_edits,
            cfg.context,
            label1,
            label2,
            cfg,
            ctx,
            out,
        ),
        OutputMode::Context => output_context_diff(
            file1,
            file2,
            &in1.lines,
            &in2.lines,
            &final_edits,
            cfg.context,
            label1,
            label2,
            cfg,
            ctx,
            out,
        ),
        OutputMode::SideBySide => {
            let script = de::build_sdiff_script(
                &raw_edits,
                &in1.lines,
                &in2.lines,
                cfg.ignore_blank_lines,
                &cfg.ignore_matching,
            );
            let style = de::SdiffStyle {
                tabsize: cfg.tabsize.max(1) as usize,
                expand_tabs: cfg.expand_tabs,
            };
            let cols = de::sdiff_columns(cfg.side_width, cfg.tabsize, cfg.expand_tabs);
            for sec in &script.sections {
                if !sec.is_hunk && cfg.suppress_common {
                    continue;
                }
                de::append_sdiff_section_rows(
                    sec,
                    &in1.lines,
                    &in2.lines,
                    in1.ends_with_newline,
                    in2.ends_with_newline,
                    cols,
                    style,
                    cfg.left_column,
                    out,
                );
            }
        }
        OutputMode::Ed => output_ed_script(&final_edits, &in2.lines, false, out),
        OutputMode::ForwardEd => output_ed_script(&final_edits, &in2.lines, true, out),
        OutputMode::Rcs => output_rcs_diff(&final_edits, &in2.lines, out),
        OutputMode::Format => {
            output_format_diff(&final_edits, &in1.lines, &in2.lines, &cfg.formats, out)
        }
        OutputMode::Normal => output_normal_diff(&in1.lines, &in2.lines, &final_edits, out),
    }

    u32::from(!no_real_changes)
}

fn glob_match_pattern(name: &str, pattern: &str) -> bool {
    let nb = name.as_bytes();
    let pb = pattern.as_bytes();
    let (mut n, mut p) = (0usize, 0usize);
    let (mut star_p, mut star_n) = (None, 0usize);
    while n < nb.len() {
        if p < pb.len() && (pb[p] == b'?' || pb[p] == nb[n]) {
            n += 1;
            p += 1;
        } else if p < pb.len() && pb[p] == b'*' {
            star_p = Some(p);
            p += 1;
            star_n = n;
        } else if let Some(sp) = star_p {
            p = sp + 1;
            star_n += 1;
            n = star_n;
        } else {
            return false;
        }
    }
    while p < pb.len() && pb[p] == b'*' {
        p += 1;
    }
    p == pb.len()
}

fn compare_directory_pair(
    dir1: &str,
    dir2: &str,
    cfg: &PairConfig,
    recursive: bool,
    exclude_pats: &[String],
    header_prefix: &str,
    ctx: &Ctx,
    io: &mut Io,
    out: &mut String,
) -> u32 {
    let list_dir = |dir: &str| -> Option<Vec<String>> {
        let resolved = fsutil::resolve(ctx, dir);
        let rd = fs::read_dir(resolved).ok()?;
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| {
                let s = e.file_name().to_string_lossy().into_owned();
                if s == "." || s == ".." { None } else { Some(s) }
            })
            .collect();
        names.sort();
        Some(names)
    };
    let Some(e1) = list_dir(dir1) else {
        let _ = writeln!(io.stderr, "diff: cannot read directory '{dir1}'");
        return 2;
    };
    let Some(e2) = list_dir(dir2) else {
        let _ = writeln!(io.stderr, "diff: cannot read directory '{dir2}'");
        return 2;
    };
    let join = |d: &str, m: &str| {
        if d.ends_with('/') || d.ends_with('\\') {
            format!("{d}{m}")
        } else {
            format!("{d}/{m}")
        }
    };
    let is_dir = |p: &str| {
        fs::metadata(fsutil::resolve(ctx, p))
            .map(|m| m.is_dir())
            .unwrap_or(false)
    };

    let mut worst = 0u32;
    for dir_pass in [false, true] {
        let (mut i1, mut i2) = (0usize, 0usize);
        while i1 < e1.len() || i2 < e2.len() {
            let take1 = i1 < e1.len() && (i2 >= e2.len() || e1[i1] <= e2[i2]);
            let take2 = i2 < e2.len() && (i1 >= e1.len() || e2[i2] <= e1[i1]);
            let name1 = if take1 { &e1[i1] } else { &e2[i2] };
            let name2 = if take2 { &e2[i2] } else { name1 };
            let full1 = join(dir1, name1);
            let full2 = join(dir2, name2);
            let d1 = take1 && is_dir(&full1);
            let d2 = take2 && is_dir(&full2);
            let excl = exclude_pats.iter().any(|p| glob_match_pattern(name1, p));
            if excl {
                if take1 { i1 += 1; }
                if take2 { i2 += 1; }
                continue;
            }
            let both_dirs = d1 && d2;
            if dir_pass != both_dirs {
                if take1 { i1 += 1; }
                if take2 { i2 += 1; }
                continue;
            }
            if take1 && take2 && name1 == name2 {
                if both_dirs {
                    if recursive {
                        let st = compare_directory_pair(
                            &full1,
                            &full2,
                            cfg,
                            recursive,
                            exclude_pats,
                            header_prefix,
                            ctx,
                            io,
                            out,
                        );
                        if st == 2 {
                            return 2;
                        }
                        worst = worst.max(st);
                    } else {
                        out.push_str(&format!("Common subdirectories: {full1} and {full2}\n"));
                        worst = worst.max(1);
                    }
                } else {
                    let mut body = String::new();
                    let l1 = DiffLabel { text: full1.clone(), custom: false };
                    let l2 = DiffLabel { text: full2.clone(), custom: false };
                    let st = compare_file_pair(&full1, &full2, &l1, &l2, cfg, ctx, io, &mut body);
                    let ident = format!("Files {full1} and {full2} are identical\n");
                    if !cfg.brief && !body.is_empty() && body != ident {
                        out.push_str(&format!("{header_prefix} {full1} {full2}\n"));
                    }
                    out.push_str(&body);
                    if st == 2 {
                        return 2;
                    }
                    worst = worst.max(st);
                }
            } else {
                let only_dir = if take1 { dir1 } else { dir2 };
                let only_name = if take1 { name1 } else { name2 };
                out.push_str(&format!("Only in {only_dir}: {only_name}\n"));
                worst = worst.max(1);
            }
            if take1 { i1 += 1; }
            if take2 { i2 += 1; }
        }
    }
    worst
}

/// [GNU dir.c] A directory comparison's per-pair header is a rebuilt
/// invocation - "diff <options> A/f B/f" - whose option tokens are echoed
/// exactly as typed (cluster spelling preserved: -ru, -r -u, -Nr all come
/// back unchanged), with the operands removed. Removing operands from the
/// end keeps an option value spelled like an operand inside the prefix.
fn directory_header_prefix(args: &[OsString], positionals: &[OsString]) -> String {
    let mut tokens: Vec<String> = args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    for operand in positionals.iter().rev() {
        let operand = operand.to_string_lossy();
        if let Some(i) = tokens.iter().rposition(|t| t.as_str() == operand) {
            tokens.remove(i);
        }
    }
    let mut prefix = String::from("diff");
    for token in tokens {
        prefix.push(' ');
        prefix.push_str(&shell_quote_option_token(&token));
    }
    prefix
}

/// [GNU] An option token that is not shell-safe is single-quoted
/// ('--unified=2' takes quotes) the way GNU renders it.
fn shell_quote_option_token(token: &str) -> String {
    let safe = |c: char| {
        c.is_ascii_alphanumeric()
            || matches!(c, '_' | '-' | '.' | '/' | ':' | ',' | '+' | '%' | '@')
    };
    if !token.is_empty() && token.chars().all(safe) {
        return token.to_string();
    }
    let mut out = String::from("'");
    for c in token.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// The short options of the diff option table that take a value. GNU's
/// getopt hands such an option the rest of its cluster, or the next argv
/// when the cluster ends there.
fn diff_short_takes_value(c: char) -> bool {
    OPTS.iter()
        .any(|s| s.short == Some(c) && s.takes_value)
}

/// [GNU diff.c:247-266] The digits inside a short cluster (or alone) set
/// the shared context length: -5c, -c5, -12u and a detached -5 all set
/// the length a bare -c/-u then uses, because GNU keeps `context` in one
/// variable that both forms read. A run of digits after another digit
/// continues the number (diff -12), otherwise it restarts it (diff -c5).
/// An explicit value on -C/-U/--context=/--unified= is also a context
/// length, so a later bare style uses it too.
fn diff_context_fill(args: &[OsString]) -> u64 {
    let mut acc = String::from("3");
    let mut prev_digit = false;
    let mut after_dd = false;
    let mut i = 0usize;
    while i < args.len() {
        let s = args[i].to_string_lossy();
        i += 1;
        if after_dd || s.len() <= 1 || !s.starts_with('-') {
            continue;
        }
        if s == "--" {
            after_dd = true;
            continue;
        }
        if s.starts_with("--") {
            prev_digit = false;
            // A long optional argument only takes an attached value.
            for long in ["--context=", "--unified="] {
                if let Some(v) = s.strip_prefix(long) {
                    if v.parse::<u128>().is_ok() {
                        acc = v.to_string();
                    }
                }
            }
            continue;
        }
        let chars: Vec<char> = s.chars().skip(1).collect();
        let mut ci = 0usize;
        while ci < chars.len() {
            let c = chars[ci];
            if c.is_ascii_digit() {
                if prev_digit {
                    acc.push(c);
                } else {
                    acc.clear();
                    acc.push(c);
                }
                prev_digit = true;
                ci += 1;
                continue;
            }
            prev_digit = false;
            // GNU's short -c/-u take no argument, so the rest of the
            // cluster stays another option character.
            if c == 'c' || c == 'u' {
                ci += 1;
                continue;
            }
            if diff_short_takes_value(c) {
                let rest: String = chars[ci + 1..].iter().collect();
                let value = if rest.is_empty() {
                    match args.get(i) {
                        Some(v) => {
                            i += 1;
                            v.to_string_lossy().into_owned()
                        }
                        None => String::new(),
                    }
                } else {
                    rest
                };
                if (c == 'C' || c == 'U') && value.parse::<u128>().is_ok() {
                    acc = value;
                }
                break;
            }
            ci += 1;
        }
    }
    // Past any real line count; GNU clamps the value the same way and the
    // hunk builder saturates against the file's own length.
    let n = acc.parse::<u128>().unwrap_or(u128::from(u64::MAX));
    n.min(u128::from(u64::MAX)) as u64
}

/// [GNU getopt] Canonicalize the argv shapes diff itself understands
/// before handing them to the shared parser: a short cluster is expanded
/// into one token per option, digits in it are dropped (they already fed
/// `diff_context_fill`), and the argument-less short styles -c/-u take the
/// cluster's context length. Everything else keeps its argv spelling, so
/// `-W80`, `-I^skip` and `--context=5` reach the parser unchanged.
fn normalize_diff_args(args: &[OsString]) -> Vec<OsString> {
    let fill = diff_context_fill(args);
    let mut out = Vec::with_capacity(args.len() * 2);
    let mut after_dd = false;
    let mut i = 0usize;
    while i < args.len() {
        let s = args[i].to_string_lossy();
        i += 1;
        if after_dd {
            out.push(args[i - 1].clone());
            continue;
        }
        if s == "--" {
            after_dd = true;
            out.push(args[i - 1].clone());
            continue;
        }
        if s == "--context" {
            out.push(OsString::from(format!("--context={fill}")));
            continue;
        }
        if s == "--unified" {
            out.push(OsString::from(format!("--unified={fill}")));
            continue;
        }
        if s == "--color" {
            out.push(OsString::from("--color=auto"));
            continue;
        }
        if s.len() <= 1 || !s.starts_with('-') {
            out.push(args[i - 1].clone());
            continue;
        }
        if s.len() > 2 && s.starts_with("--") {
            out.push(args[i - 1].clone());
            continue;
        }
        let chars: Vec<char> = s.chars().skip(1).collect();
        let mut ci = 0usize;
        let mut consumed_next = false;
        while ci < chars.len() {
            let c = chars[ci];
            if c.is_ascii_digit() {
                ci += 1;
                continue;
            }
            if c == 'c' || c == 'u' {
                let long = if c == 'c' { "--context" } else { "--unified" };
                out.push(OsString::from(format!("{long}={fill}")));
                ci += 1;
                continue;
            }
            // -C/-U are the value-taking short-only forms of --context and
            // --unified (no long spelling of their own). Rewrite them to the
            // long form so the shared parser records one canonical key: a
            // short-only value spec is registered under an empty long name,
            // and this command must not depend on that lookup shape.
            if c == 'C' || c == 'U' {
                let long = if c == 'C' { "--context" } else { "--unified" };
                let rest: String = chars[ci + 1..].iter().collect();
                let value = if rest.is_empty() {
                    match args.get(i) {
                        Some(v) => {
                            i += 1;
                            v.to_string_lossy().into_owned()
                        }
                        // GNU: the option requires an argument. Hand the bare
                        // short spelling to the shared parser so it diagnoses
                        // it exactly like getopt does.
                        None => {
                            out.push(OsString::from(format!("-{c}")));
                            break;
                        }
                    }
                } else {
                    rest
                };
                out.push(OsString::from(format!("{long}={value}")));
                break;
            }
            if diff_short_takes_value(c) {
                let rest: String = chars[ci + 1..].iter().collect();
                if rest.is_empty() {
                    out.push(OsString::from(format!("-{c}")));
                    consumed_next = true;
                } else {
                    out.push(OsString::from(format!("-{c}{rest}")));
                }
                break;
            }
            out.push(OsString::from(format!("-{c}")));
            ci += 1;
        }
        if consumed_next {
            if let Some(v) = args.get(i) {
                out.push(v.clone());
                i += 1;
            }
        }
    }
    out
}

/// [GNU] diff.c (and diffutils system.h:135) parses a context length
/// with xstrtoimax and clamps it at CONTEXT_MAX = (LIN_MAX - 1) / 2, so a
/// value past the signed range runs at an effectively unlimited context
/// (#1509, #1521, #1527 probes against 3.10) instead of erroring; only a
/// negative or non-numeric value is a usage error.
fn parse_context_len(v: &str) -> Option<usize> {
    if v.is_empty() {
        return Some(0);
    }
    let digits = v.strip_prefix('+').unwrap_or(v);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // u128 keeps a 23-digit probe from wrapping before the clamp.
    const CONTEXT_MAX: u128 = ((i64::MAX as u128) - 1) / 2;
    let n = digits.parse::<u128>().unwrap_or(u128::MAX);
    Some(n.min(CONTEXT_MAX) as usize)
}

pub fn diff_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    diff_with_meta(args, io, ctx, &ctx.host.stdio())
}

fn diff_with_meta(
    args: &[OsString],
    io: &mut Io,
    ctx: &Ctx,
    stdio: &StdioMeta,
) -> CmdResult {
    let norm = normalize_diff_args(args);
    let parsed = match argopt::parse("diff", &norm, OPTS, io, ctx, 2) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };

    if parsed.has("help") {
        let _ = write!(io.stdout, "{HELP}");
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(
            io.stdout,
            "{}",
            gnuhelp::diffutils_version("diff", "Paul Eggert, Mike Haertel, David Hayes,\nRichard Stallman, and Len Tower")
        );
        return Ok(0);
    }

    let mut mode = OutputMode::Normal;
    let mut style_seen = false;
    let mut context = 3usize;

    for ev in &parsed.events {
        let next = match ev.key.as_str() {
            "normal" => Some(OutputMode::Normal),
            "unified" | "U" => {
                if let Some(v) = ev.value.as_deref() {
                    match parse_context_len(v) {
                        Some(n) => context = n,
                        None => {
                            let _ = writeln!(io.stderr, "diff: invalid context length '{v}'\ndiff: Try 'diff --help' for more information.");
                            return Ok(2);
                        }
                    }
                }
                Some(OutputMode::Unified)
            }
            "context" | "C" => {
                if let Some(v) = ev.value.as_deref() {
                    match parse_context_len(v) {
                        Some(n) => context = n,
                        None => {
                            let _ = writeln!(io.stderr, "diff: invalid context length '{v}'\ndiff: Try 'diff --help' for more information.");
                            return Ok(2);
                        }
                    }
                }
                Some(OutputMode::Context)
            }
            "side-by-side" => Some(OutputMode::SideBySide),
            "ed" => Some(OutputMode::Ed),
            "forward-ed" => Some(OutputMode::ForwardEd),
            "rcs" => Some(OutputMode::Rcs),
            _ => None,
        };
        if let Some(m) = next {
            if style_seen && mode != m {
                let _ = writeln!(
                    io.stderr,
                    "diff: conflicting output style options\nTry 'diff --help' for more information."
                );
                return Ok(2);
            }
            style_seen = true;
            mode = m;
        }
    }

    let ifdef_name = parsed.value_of("ifdef").unwrap_or("").to_string();
    if !ifdef_name.is_empty() && style_seen {
        let _ = writeln!(
            io.stderr,
            "diff: conflicting output style options\nTry 'diff --help' for more information."
        );
        return Ok(2);
    }

    let mut formats = FormatDirectives {
        changed_group: parsed.value_of("changed-group-format").unwrap_or("").to_string(),
        old_group: parsed.value_of("old-group-format").unwrap_or("").to_string(),
        new_group: parsed.value_of("new-group-format").unwrap_or("").to_string(),
        unchanged_group: parsed.value_of("unchanged-group-format").unwrap_or("").to_string(),
        line: parsed.value_of("line-format").unwrap_or("").to_string(),
        old_line: parsed.value_of("old-line-format").unwrap_or("").to_string(),
        new_line: parsed.value_of("new-line-format").unwrap_or("").to_string(),
        unchanged_line: parsed.value_of("unchanged-line-format").unwrap_or("").to_string(),
    };
    if !ifdef_name.is_empty() {
        formats = FormatDirectives {
            changed_group: format!("#ifndef {ifdef_name}\n%<#else /* {ifdef_name} */\n%>#endif /* {ifdef_name} */\n"),
            old_group: format!("#ifndef {ifdef_name}\n%<#endif /* ! {ifdef_name} */\n"),
            new_group: format!("#ifdef {ifdef_name}\n%>#endif /* {ifdef_name} */\n"),
            unchanged_group: "%=".to_string(),
            unchanged_line: "%L".to_string(),
            old_line: "%L".to_string(),
            new_line: "%L".to_string(),
            line: formats.line,
        };
        mode = OutputMode::Format;
    } else if formats.has_any() {
        mode = OutputMode::Format;
    }

    let ignore_texts: Vec<String> = parsed
        .events
        .iter()
        .filter(|e| e.key == "ignore-matching-lines")
        .filter_map(|e| e.value.clone())
        .collect();
    let ignore_matching = match de::compile_ignore_matching_patterns(&ignore_texts) {
        Ok(p) => p,
        Err((bad, msg)) => {
            let _ = writeln!(io.stderr, "diff: {bad}: {msg}");
            return Ok(2);
        }
    };

    let func_re = if let Some(ft) = parsed.value_of("show-function-line") {
        match Regex::compile(ft) {
            Ok(r) => Some(r),
            Err(msg) => {
                // bre's messages are already glibc's regerror texts, except
                // that its unterminated-bracket message also covers the
                // bare `[` / `[^` shape, which glibc reports as REG_BADPAT
                // (diffutils 3.10 oracle, 2026-12-07).
                let msg = if msg == "Unmatched [, [^, [:, [., or [="
                    && de::unterminated_bracket_is_bare(ft.as_bytes())
                {
                    "Invalid regular expression"
                } else {
                    msg.as_str()
                };
                let _ = writeln!(io.stderr, "diff: {ft}: {msg}");
                return Ok(2);
            }
        }
    } else {
        None
    };

    let color_on = match parsed.value_of("color") {
        Some("always") => true,
        Some("never") | None => false,
        Some("auto") => stdio.is_tty(1),
        Some(other) => {
            let _ = writeln!(
                io.stderr,
                "diff: invalid color '{other}'\nTry 'diff --help' for more information."
            );
            return Ok(2);
        }
    };

    let mut exclude_pats: Vec<String> = parsed
        .events
        .iter()
        .filter(|e| e.key == "exclude")
        .filter_map(|e| e.value.clone())
        .collect();
    for ev in parsed.events.iter().filter(|e| e.key == "exclude-from") {
        if let Some(ref path) = ev.value {
            match de::read_file_lines_result(ctx, io, path) {
                Ok(fl) => exclude_pats.extend(fl.lines.into_iter().filter(|l| !l.is_empty())),
                Err(e) => {
                    let _ = writeln!(io.stderr, "diff: {e}");
                    return Ok(2);
                }
            }
        }
    }

    let cfg = PairConfig {
        brief: parsed.has("brief"),
        ignore_all_space: parsed.has("ignore-all-space"),
        ignore_blank_lines: parsed.has("ignore-blank-lines"),
        ignore_space_change: parsed.has("ignore-space-change"),
        ignore_case: parsed.has("ignore-case"),
        ignore_trailing_space: parsed.has("ignore-trailing-space"),
        ignore_tab_expansion: parsed.has("ignore-tab-expansion"),
        strip_trailing_cr: parsed.has("strip-trailing-cr"),
        report_identical: parsed.has("report-identical-files"),
        new_file: parsed.has("new-file"),
        unidirectional_new_file: parsed.has("unidirectional-new-file"),
        tabsize: parsed.value_of("tabsize").and_then(|s| s.parse().ok()).unwrap_or(8),
        expand_tabs: parsed.has("expand-tabs"),
        ignore_matching,
        output_mode: mode,
        context,
        side_width: parsed.value_of("width").and_then(|s| s.parse().ok()).unwrap_or(130),
        suppress_common: parsed.has("suppress-common-lines"),
        left_column: parsed.has("left-column"),
        colors: DiffColors { on: color_on },
        func_re,
        func_show_c: parsed.has("show-c-function"),
        formats,
    };

    let labels: Vec<String> = parsed
        .events
        .iter()
        .filter(|e| e.key == "label")
        .filter_map(|e| e.value.clone())
        .collect();

    let from_file = parsed.value_of("from-file").unwrap_or("");
    let to_file = parsed.value_of("to-file").unwrap_or("");
    if !from_file.is_empty() && !to_file.is_empty() {
        let _ = writeln!(io.stderr, "diff: --from-file and --to-file are mutually exclusive");
        return Ok(2);
    }

    let mut files = Vec::new();
    for pos in &parsed.positionals {
        let arg = pos.to_string_lossy().into_owned();
        if glob::contains_wildcard(&arg) {
            if let Some(expanded) = glob::glob_expand_in(ctx, &arg) {
                if !expanded.is_empty() {
                    files.extend(expanded);
                    continue;
                }
            }
        }
        files.push(arg);
    }

    let mut out = String::new();
    if !from_file.is_empty() || !to_file.is_empty() {
        if files.is_empty() {
            let _ = writeln!(io.stderr, "diff: missing operand\nTry 'diff --help' for more information.");
            return Ok(2);
        }
        let mut worst = 0u32;
        for op in &files {
            let a = if from_file.is_empty() { op.as_str() } else { from_file };
            let b = if to_file.is_empty() { op.as_str() } else { to_file };
            let l1 = DiffLabel {
                text: labels.first().cloned().unwrap_or_else(|| a.to_string()),
                custom: !labels.is_empty(),
            };
            let l2 = DiffLabel {
                text: labels.get(1).cloned().unwrap_or_else(|| b.to_string()),
                custom: labels.len() > 1,
            };
            let st = compare_file_pair(a, b, &l1, &l2, &cfg, ctx, io, &mut out);
            if st == 2 {
                let _ = write!(io.stdout, "{out}");
                return Ok(2);
            }
            worst = worst.max(st);
        }
        let _ = write!(io.stdout, "{out}");
        return Ok(worst);
    }

    if files.is_empty() {
        let _ = writeln!(io.stderr, "diff: missing operand\nTry 'diff --help' for more information.");
        return Ok(2);
    }
    if files.len() < 2 {
        let _ = writeln!(
            io.stderr,
            "diff: missing operand after '{}'\nTry 'diff --help' for more information.",
            files[0]
        );
        return Ok(2);
    }
    if files.len() > 2 {
        let _ = writeln!(
            io.stderr,
            "diff: extra operand '{}'\nTry 'diff --help' for more information.",
            files[2]
        );
        return Ok(2);
    }

    let mut file1 = files[0].clone();
    let mut file2 = files[1].clone();
    if de::operand_is_stdin(&file1) && de::operand_is_stdin(&file2) {
        if cfg.report_identical {
            let _ = writeln!(io.stdout, "Files {file1} and {file2} are identical");
        }
        return Ok(0);
    }

    let is_dir = |p: &str| {
        !de::operand_is_stdin(p)
            && fs::metadata(fsutil::resolve(ctx, p))
                .map(|m| m.is_dir())
                .unwrap_or(false)
    };
    let d1 = is_dir(&file1);
    let d2 = is_dir(&file2);

    if d1 && d2 {
        let header_prefix = directory_header_prefix(args, &parsed.positionals);
        let st = compare_directory_pair(
            &file1,
            &file2,
            &cfg,
            parsed.has("recursive"),
            &exclude_pats,
            &header_prefix,
            ctx,
            io,
            &mut out,
        );
        let _ = write!(io.stdout, "{out}");
        return Ok(st);
    }

    if d1 && !d2 {
        let base = Path::new(&file2).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        file1 = format!("{}/{base}", file1.trim_end_matches(['/', '\\']));
    } else if d2 && !d1 {
        let base = Path::new(&file1).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        file2 = format!("{}/{base}", file2.trim_end_matches(['/', '\\']));
    }

    let l1 = DiffLabel {
        text: labels.first().cloned().unwrap_or_else(|| file1.clone()),
        custom: !labels.is_empty(),
    };
    let l2 = DiffLabel {
        text: labels.get(1).cloned().unwrap_or_else(|| file2.clone()),
        custom: labels.len() > 1,
    };
    let st = compare_file_pair(&file1, &file2, &l1, &l2, &cfg, ctx, io, &mut out);
    let _ = write!(io.stdout, "{out}");
    Ok(st)
}

#[cfg(test)]
mod tests {
    use super::diff_cmd;
    use std::ffi::OsString;
    use std::fs;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run(sc: &ScratchCtx, args: &[&str]) -> (u32, String, String) {
        let owned: Vec<OsString> = args.iter().map(OsString::from).collect();
        let mut io = MemIo::new("");
        let rc = diff_cmd(&owned, &mut io.split(), &sc.ctx()).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn normal_unified_and_context_diff() {
        let sc = ScratchCtx::new("diff_formats");
        fs::write(sc.path("a.txt"), b"one\ntwo\nthree\n").unwrap();
        fs::write(sc.path("b.txt"), b"one\nTWO\nthree\n").unwrap();

        let (rc, out, err) = run(&sc, &["a.txt", "b.txt"]);
        assert_eq!(rc, 1, "err={err}");
        assert_eq!(out, "2c2\n< two\n---\n> TWO\n");

        let (rc_u, out_u, err_u) = run(&sc, &["-u", "--label", "A", "--label", "B", "a.txt", "b.txt"]);
        assert_eq!(rc_u, 1, "err={err_u}");
        assert!(out_u.contains("--- A\n+++ B\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n"));

        let (rc_c, out_c, err_c) = run(&sc, &["-c", "a.txt", "b.txt"]);
        assert_eq!(rc_c, 1, "err={err_c}");
        assert!(out_c.contains("! two") && out_c.contains("! TWO"));
    }

    #[test]
    fn brief_identical_and_ignore_flags() {
        let sc = ScratchCtx::new("diff_flags");
        fs::write(sc.path("a.txt"), b"hello   world\n").unwrap();
        fs::write(sc.path("b.txt"), b"HELLO world\n").unwrap();

        let (rc, out, err) = run(&sc, &["-i", "-w", "-s", "a.txt", "b.txt"]);
        assert_eq!(rc, 0, "err={err}");
        assert!(out.contains("are identical"));

        let (rc2, out2, _) = run(&sc, &["-q", "a.txt", "b.txt"]);
        assert_eq!(rc2, 1);
        assert!(out2.contains("differ"));
    }

    #[test]
    fn conflicting_styles_return_two() {
        let sc = ScratchCtx::new("diff_conflict");
        let (rc, _, err) = run(&sc, &["-u", "-c", "a.txt", "b.txt"]);
        assert_eq!(rc, 2);
        assert!(err.contains("conflicting output style options"));
    }

    // -C/-U are VALUE-taking options whose only spelling is the short letter
    // (GNU getopt: `-C NUM`/`-U NUM`, `-C5`/`-U5`; the long forms are
    // --context[=NUM] / --unified[=NUM]). The shared parser records a
    // short-only value spec under an empty long key, so normalize_diff_args
    // rewrites them to the long spelling rather than relying on that key.
    // Probed against diffutils 3.10 (WSL): -U 1 and -U1 both print a
    // one-context unified diff, -U with no argument is a getopt usage error.
    #[test]
    fn short_only_unified_and_context_take_their_value() {
        let sc = ScratchCtx::new("diff_short_only_context");
        // 9 lines, one change at 5: -U1/--unified=1 give the 4,6 window,
        // -C1 gives the 1-line copied context, and plain -U would fall back
        // to normal diff output if the value were dropped.
        let mut a = String::new();
        let mut b = String::new();
        for i in 1..=9 {
            a.push_str(&format!("{i}\n"));
            b.push_str(&format!("{}\n", if i == 5 { "X".to_string() } else { i.to_string() }));
        }
        fs::write(sc.path("a.txt"), a.as_bytes()).unwrap();
        fs::write(sc.path("b.txt"), b.as_bytes()).unwrap();

        for args in [
            &["-U", "1", "a.txt", "b.txt"][..],
            &["-U1", "a.txt", "b.txt"][..],
            &["-iU1", "a.txt", "b.txt"][..],
        ] {
            let (rc, out, err) = run(&sc, args);
            assert_eq!(rc, 1, "{args:?} err={err}");
            assert!(out.starts_with("--- "), "{args:?} out={out:?}");
            assert!(out.contains("@@ -4,3 +4,3 @@"), "{args:?} out={out:?}");
        }

        for args in [&["-C", "1", "a.txt", "b.txt"][..], &["-C1", "a.txt", "b.txt"][..]] {
            let (rc, out, err) = run(&sc, args);
            assert_eq!(rc, 1, "{args:?} err={err}");
            assert!(out.starts_with("*** "), "{args:?} out={out:?}");
            assert!(out.contains("*** 4,6 ****"), "{args:?} out={out:?}");
        }

        // A bare -U keeps GNU's getopt diagnostic, not a silent normal diff.
        let (rc, _, err) = run(&sc, &["-U"]);
        assert_eq!(rc, 2, "err={err}");
        assert!(err.contains("option requires an argument -- 'U'"), "{err}");
    }

    // #1449 dialect pin. GNU diffutils compiles every `-I` argument with
    // re_compile_pattern under RE_SYNTAX_GREP, i.e. grep's BRE: `\+`, `\?`,
    // `\|` and `\{m,n\}` are the operators, while a bare `+`, `?`, `|` or
    // `{m,n}` is a literal. Probed against diffutils 3.10:
    //   diff -I 'x+'  a b  ->  "2d1 < x" rc 1   (literal, does not match "x")
    //   diff -I 'x\+' a b  ->  no output  rc 0   (quantifier, matches "x")
    // The shared engine must stay on winux_regex Syntax::Basic for this. The
    // sdiff lane has the same pin; it lives here as well because `diff` is the
    // command that ships the divergence and nothing else covers it.
    #[test]
    fn ignore_matching_lines_uses_the_grep_bre_dialect() {
        // Deleting the line "ab-1" lets -I decide the whole hunk: a matching
        // pattern suppresses it, a non-matching one reports it.
        let sc = ScratchCtx::new("diff_ignore_bre");
        fs::write(sc.path("a.txt"), b"keep\nab-1\nend\n").unwrap();
        fs::write(sc.path("b.txt"), b"keep\nab-2\nend\n").unwrap();

        // Escaped plus repeats, so "^ab\+" matches "ab-1" and the change is
        // ignored: GNU exits 0 with no output.
        let (rc, out, err) = run(&sc, &["-I", r"^ab\+", "a.txt", "b.txt"]);
        assert_eq!(rc, 0, "escaped plus must suppress the hunk: out={out} err={err}");
        assert!(out.is_empty(), "suppressed hunk printed output: {out}");

        // A bare plus is the LITERAL string, so "^ab+" does not match "ab-1"
        // and GNU reports the change and exits 1.
        let (rc, out, _err) = run(&sc, &["-I", "^ab+", "a.txt", "b.txt"]);
        assert_eq!(rc, 1, "bare plus must stay literal: out={out}");
        assert!(out.contains("ab-1"), "expected the hunk to be reported: {out}");
    }

    // #2078 rework: the bad -I / -F diagnostic is glibc's regerror text for
    // the failure class, not a constant. Probed against diffutils 3.10:
    //   diff -I '['         -> "diff: [: Invalid regular expression"
    //   diff -I '[unclosed' -> "diff: [unclosed: Unmatched [, [^, [:, [., or [="
    // and the -F path prints the same texts.
    #[test]
    fn bad_regex_diagnostic_uses_the_regcomp_text() {
        let sc = ScratchCtx::new("diff_bad_regex_diag");
        fs::write(sc.path("a.txt"), b"x\n").unwrap();
        fs::write(sc.path("b.txt"), b"y\n").unwrap();

        for (flag, pat, want) in [
            ("-I", "[", "diff: [: Invalid regular expression\n"),
            (
                "-I",
                "[unclosed",
                "diff: [unclosed: Unmatched [, [^, [:, [., or [=\n",
            ),
            ("-F", "[", "diff: [: Invalid regular expression\n"),
            (
                "-F",
                "[unclosed",
                "diff: [unclosed: Unmatched [, [^, [:, [., or [=\n",
            ),
        ] {
            let (rc, _out, err) = run(&sc, &[flag, pat, "a.txt", "b.txt"]);
            assert_eq!(rc, 2, "{flag} {pat}: err={err}");
            assert_eq!(err, want, "{flag} {pat}");
        }
    }

    // #2078 rework (R1-1): GNU diffutils 3.10 wraps diff's author line
    // after "David Hayes,"; the one-line form diverges byte-wise.
    #[test]
    fn version_authors_wrap_like_gnu() {
        let sc = ScratchCtx::new("diff_version_wrap");
        let (rc, out, _err) = run(&sc, &["--version"]);
        assert_eq!(rc, 0);
        assert!(
            out.ends_with(
                "Written by Paul Eggert, Mike Haertel, David Hayes,\n\
                 Richard Stallman, and Len Tower.\n"
            ),
            "out={out}"
        );
    }

    // #2004 items 1-2: `--diff-program` (diff3's option) and `--exclude-dir`
    // were invented spellings GNU diff does not register. Probed pristine
    // diffutils 3.10: both answer "unrecognized option '<token>'" and rc 2 —
    // the shared argopt diagnostic the port now falls back to once the two
    // OptSpec rows are gone. Directory exclusion stays on GNU's own
    // --exclude=PATTERN (-x), which the recursion honours (next pin).
    #[test]
    fn invented_long_options_are_rejected_like_gnu() {
        let sc = ScratchCtx::new("diff_invented_opts");
        fs::write(sc.path("a.txt"), b"one\ntwo\n").unwrap();
        fs::write(sc.path("b.txt"), b"one\nTWO\n").unwrap();

        for token in ["--diff-program=foo", "--exclude-dir=sub"] {
            let (rc, out, err) = run(&sc, &[token, "a.txt", "b.txt"]);
            assert_eq!(rc, 2, "{token}: err={err}");
            assert_eq!(out, "", "{token} must print nothing on stdout");
            assert!(
                err.contains(&format!("diff: unrecognized option '{token}'")),
                "{token}: err={err}"
            );
            assert!(err.contains("Try 'diff --help'"), "{token}: err={err}");
        }
    }

    // #2004: the GNU spelling for directory-recursion exclusion is
    // --exclude=PATTERN; the recursive walk must skip matching names at every
    // depth and stay byte-identical to GNU's `diff -r` output (probed 3.12:
    // the per-file header echoes the option list, so the port's
    // directory_header_prefix already carries it through unchanged).
    #[test]
    fn exclude_pattern_skips_recursive_directory_entries() {
        let sc = ScratchCtx::new("diff_exclude_recursive");
        fs::create_dir_all(sc.path("d1")).unwrap();
        fs::create_dir_all(sc.path("d2")).unwrap();
        fs::write(sc.path("d1/keep.txt"), b"keep-one\n").unwrap();
        fs::write(sc.path("d2/keep.txt"), b"keep-two\n").unwrap();
        fs::write(sc.path("d1/skip.tmp"), b"x\n").unwrap();
        fs::write(sc.path("d2/skip.tmp"), b"y\n").unwrap();

        // Excluded names contribute nothing: GNU reports only keep.txt, rc 1.
        let (rc, out, err) = run(&sc, &["-r", "--exclude=*.tmp", "d1", "d2"]);
        assert_eq!(rc, 1, "err={err}");
        assert_eq!(
            out,
            "diff -r '--exclude=*.tmp' d1/keep.txt d2/keep.txt\n1c1\n< keep-one\n---\n> keep-two\n",
            "out={out}"
        );

        // Every name excluded: GNU prints nothing and exits 0.
        let (rc, out, err) = run(&sc, &["-r", "--exclude=*.tmp", "--exclude=*.txt", "d1", "d2"]);
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "", "fully-excluded walk must print nothing: {out}");
    }
}
