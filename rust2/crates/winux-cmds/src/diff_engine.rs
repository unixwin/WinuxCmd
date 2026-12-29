//! Shared line-diff engine for `diff`, `diff3`, and `sdiff` (`#1488`).
//!
//! Ported from `src/commands/diff_engine.h` (`std`-only, explicit `Io`/`Ctx`).

use std::fs::{self, File};
use std::io::Read;

use winux_core::{Ctx, Io};
use winux_regex::{Regex, Syntax};

use crate::fsutil;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum EditType {
    Keep,
    Del,
    Ins,
}

#[derive(Clone, Copy, Debug)]
pub struct Edit {
    pub kind: EditType,
    pub line1_index: usize,
    pub line2_index: usize,
}

pub fn is_identical(lines1: &[String], lines2: &[String]) -> bool {
    lines1 == lines2
}

pub fn compute_diff(lines1: &[String], lines2: &[String]) -> Vec<Edit> {
    if is_identical(lines1, lines2) {
        return Vec::new();
    }
    let m = lines1.len();
    let n = lines2.len();
    let mut lcs = vec![vec![0usize; n + 1]; m + 1];
    for i in 1..=m {
        for j in 1..=n {
            if lines1[i - 1] == lines2[j - 1] {
                lcs[i][j] = lcs[i - 1][j - 1] + 1;
            } else {
                lcs[i][j] = lcs[i - 1][j].max(lcs[i][j - 1]);
            }
        }
    }

    let mut edits = Vec::new();
    let mut i = m;
    let mut j = n;
    while i > 0 || j > 0 {
        if i > 0 && j > 0 && lines1[i - 1] == lines2[j - 1] {
            edits.push(Edit {
                kind: EditType::Keep,
                line1_index: i - 1,
                line2_index: j - 1,
            });
            i -= 1;
            j -= 1;
        } else if j > 0 && (i == 0 || lcs[i][j - 1] >= lcs[i - 1][j]) {
            edits.push(Edit {
                kind: EditType::Ins,
                line1_index: i,
                line2_index: j - 1,
            });
            j -= 1;
        } else {
            edits.push(Edit {
                kind: EditType::Del,
                line1_index: i - 1,
                line2_index: j,
            });
            i -= 1;
        }
    }
    edits.reverse();
    edits
}

pub fn normalize_lines_for_compare(lines: &[String], ignore_all_space: bool) -> Vec<String> {
    if !ignore_all_space {
        return lines.to_vec();
    }
    lines
        .iter()
        .map(|l| {
            l.bytes()
                .filter(|b| !b.is_ascii_whitespace())
                .map(|b| b as char)
                .collect()
        })
        .collect()
}

pub fn strip_trailing_cr_lines(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect()
}

pub fn normalize_lines_space_change(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|line| {
            let mut res = String::with_capacity(line.len());
            let mut in_space = false;
            for b in line.bytes() {
                if b.is_ascii_whitespace() {
                    in_space = true;
                    continue;
                }
                if in_space {
                    res.push(' ');
                    in_space = false;
                }
                res.push(b as char);
            }
            res
        })
        .collect()
}

pub fn normalize_lines_case(lines: &[String]) -> Vec<String> {
    lines.iter().map(|l| l.to_ascii_lowercase()).collect()
}

pub fn strip_trailing_space_lines(lines: &[String]) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            l.trim_end_matches(|c: char| c.is_ascii_whitespace())
                .to_string()
        })
        .collect()
}

pub fn normalize_tab_expansion_lines(lines: &[String], tabsize: usize) -> Vec<String> {
    let ts = tabsize.max(1);
    lines
        .iter()
        .map(|line| {
            let mut norm = String::with_capacity(line.len());
            let mut col = 0usize;
            for ch in line.chars() {
                if ch == '\t' {
                    let spaces = ts - (col % ts);
                    for _ in 0..spaces {
                        norm.push(' ');
                    }
                    col += spaces;
                } else {
                    if ch == '\r' {
                        col = 0;
                    } else {
                        col += 1;
                    }
                    norm.push(ch);
                }
            }
            norm
        })
        .collect()
}

pub fn mark_incomplete_last_line(
    lines: &mut Vec<String>,
    ends_with_newline: bool,
    newline_insensitive: bool,
) {
    if !ends_with_newline && !newline_insensitive {
        if let Some(last) = lines.last_mut() {
            last.push('\x01');
        }
    }
}

#[derive(Default)]
pub struct IgnoreMatchingPatterns {
    pub patterns: Vec<Regex>,
}

impl IgnoreMatchingPatterns {
    pub fn empty(&self) -> bool {
        self.patterns.is_empty()
    }

    pub fn matches_line(&self, line: &str) -> bool {
        let bytes = line.as_bytes();
        self.patterns
            .iter()
            .any(|p| p.find_at_bytes(bytes, 0).is_some())
    }
}

pub fn compile_ignore_matching_patterns(
    texts: &[String],
) -> Result<IgnoreMatchingPatterns, (String, &'static str)> {
    let mut compiled = IgnoreMatchingPatterns::default();
    for text in texts {
        // GNU diffutils compiles every -I argument with re_compile_pattern
        // under RE_SYNTAX_GREP, i.e. grep's BRE: `\+`, `\?`, `\|` and
        // `\{m,n\}` are the operators, while a bare `+`, `?`, `|` or
        // `{m,n}` is literal.  The tac/csplit engine (`crate::bre`) instead
        // follows the glibc quirk that makes bare `+`/`?` operators, so it
        // is the wrong dialect here (GNU diffutils 3.10 WSL oracle, #1449).
        match Regex::compile(Syntax::Basic, text) {
            Ok(pat) => compiled.patterns.push(pat),
            Err(e) => return Err((text.clone(), regcomp_error_text(text, &e))),
        }
    }
    Ok(compiled)
}

/// glibc `regerror` text for a failed `-I` compile. GNU diffutils prints
/// `error (0, re_errno, "%s: %s", pattern, regerror)` — i.e. the message
/// depends on the failure class, it is not a constant: a bracket left open
/// at the very end of the pattern (`[`, `[^`, `a[`) is REG_BADPAT
/// ("Invalid regular expression"), while a bracket with members before the
/// end (`[unclosed`, `[]a`) is REG_EBRACK ("Unmatched [, [^, [:, [., or [=").
/// Probed against pristine GNU diffutils 3.10 (cloud oracle, 2026-12-07).
pub fn regcomp_error_text(pattern: &str, e: &winux_regex::Error) -> &'static str {
    use winux_regex::ErrorKind;
    match e.kind() {
        ErrorKind::TrailingBackslash => "Trailing backslash",
        ErrorKind::UnmatchedOpen => "Unmatched ( or \\(",
        ErrorKind::UnmatchedClose => "Unmatched ) or \\)",
        ErrorKind::UnmatchedBracket => {
            if unterminated_bracket_is_bare(pattern.as_bytes()) {
                "Invalid regular expression"
            } else {
                "Unmatched [, [^, [:, [., or [="
            }
        }
        ErrorKind::InvalidInterval => "Invalid content of \\{\\}",
        ErrorKind::IntervalTooBig | ErrorKind::TooComplex => "Regular expression too big",
        ErrorKind::InvalidBackReference => "Invalid back reference",
        ErrorKind::InvalidClassName => "Invalid character class name",
        ErrorKind::InvalidCollation => "Invalid collation character",
        ErrorKind::InvalidRangeEnd => "Invalid range end",
        _ => "Invalid regular expression",
    }
}

/// Is the first unterminated bracket of `p` a bare `[` / `[^` at the end?
/// glibc's parse_bracket_exp hits END_OF_RE immediately after `[` / `[^`
/// there, which is REG_BADPAT rather than REG_EBRACK. Same scan shape as
/// grep's (`grep/pattern.rs`), kept local to the diff family.
pub fn unterminated_bracket_is_bare(p: &[u8]) -> bool {
    let mut i = 0usize;
    while i < p.len() {
        match p[i] {
            b'\\' => i += 2,
            b'[' => {
                let (end, closed) = scan_bracket(p, i);
                if !closed {
                    let mut q = i + 1;
                    if p.get(q) == Some(&b'^') {
                        q += 1;
                    }
                    return q >= p.len();
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    false
}

/// Scan the bracket expression starting at `p[at] == '['`; returns the index
/// just past its closing `]` and whether it closed at all. A `]` in the
/// first member position is a literal, and `[: :]`, `[. .]`, `[= =]`
/// constructs are consumed whole.
fn scan_bracket(p: &[u8], at: usize) -> (usize, bool) {
    let mut i = at + 1;
    if i < p.len() && p[i] == b'^' {
        i += 1;
    }
    let mut first = true;
    while i < p.len() {
        let c = p[i];
        if c == b']' && !first {
            return (i + 1, true);
        }
        first = false;
        if c == b'[' && matches!(p.get(i + 1), Some(b':') | Some(b'.') | Some(b'=')) {
            let t = p[i + 1];
            let mut j = i + 2;
            while j + 1 < p.len() && !(p[j] == t && p[j + 1] == b']') {
                j += 1;
            }
            i = (j + 2).min(p.len());
            continue;
        }
        i += 1;
    }
    (p.len(), false)
}

pub fn line_is_blank(line: &str) -> bool {
    line.bytes().all(|b| b.is_ascii_whitespace())
}

#[derive(Default, Clone)]
pub struct ScriptHunk {
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub ins_anchor: usize,
    pub del_idx: Vec<usize>,
    pub ins_idx: Vec<usize>,
}

pub fn build_script_hunks(edits: &[Edit]) -> Vec<ScriptHunk> {
    let mut hunks: Vec<ScriptHunk> = Vec::new();
    let mut in_hunk = false;
    for &edit in edits {
        if edit.kind == EditType::Keep {
            in_hunk = false;
            continue;
        }
        if !in_hunk {
            hunks.push(ScriptHunk::default());
            in_hunk = true;
        }
        let hunk = hunks.last_mut().unwrap();
        if edit.kind == EditType::Del {
            if hunk.del_idx.is_empty() {
                hunk.old_start = edit.line1_index + 1;
            }
            hunk.old_count += 1;
            hunk.del_idx.push(edit.line1_index);
        } else {
            if hunk.ins_idx.is_empty() {
                hunk.new_start = edit.line2_index + 1;
                hunk.ins_anchor = edit.line1_index;
            }
            hunk.new_count += 1;
            hunk.ins_idx.push(edit.line2_index);
        }
    }
    hunks
}

pub fn operand_is_stdin(path: &str) -> bool {
    matches!(path, "-" | "/dev/stdin" | "/dev/fd/0" | "/proc/self/fd/0")
}

#[derive(Default, Clone)]
pub struct FileLines {
    pub lines: Vec<String>,
    pub ends_with_newline: bool,
}

pub fn split_into_lines(all: &[u8]) -> FileLines {
    let mut res = FileLines::default();
    if all.is_empty() {
        return res;
    }
    res.ends_with_newline = all.ends_with(b"\n");
    let mut start = 0usize;
    while start < all.len() {
        if let Some(rel) = all[start..].iter().position(|&b| b == b'\n') {
            res.lines
                .push(String::from_utf8_lossy(&all[start..start + rel]).into_owned());
            start += rel + 1;
        } else {
            res.lines
                .push(String::from_utf8_lossy(&all[start..]).into_owned());
            break;
        }
    }
    res
}

pub fn read_file_raw_result(ctx: &Ctx, io: &mut Io, path: &str) -> Result<Vec<u8>, String> {
    let mut all = Vec::new();
    if operand_is_stdin(path) {
        io.stdin
            .read_to_end(&mut all)
            .map_err(|e| format!("{path}: {}", fsutil::reason(&e)))?;
        return Ok(all);
    }
    let resolved = fsutil::resolve(ctx, path);
    match fs::metadata(&resolved) {
        Ok(m) if m.is_dir() => return Err(format!("{path}: Is a directory")),
        Err(e) => return Err(format!("{path}: {}", fsutil::reason(&e))),
        Ok(_) => {}
    }
    let mut f = File::open(&resolved).map_err(|e| format!("{path}: {}", fsutil::reason(&e)))?;
    f.read_to_end(&mut all)
        .map_err(|e| format!("{path}: {}", fsutil::reason(&e)))?;
    Ok(all)
}

pub fn read_file_lines_result(ctx: &Ctx, io: &mut Io, path: &str) -> Result<FileLines, String> {
    read_file_raw_result(ctx, io, path).map(|all| split_into_lines(&all))
}

#[derive(Clone, Copy, Default)]
pub struct SdiffColumns {
    pub half_width: usize,
    pub column2_offset: usize,
    pub separator_column: usize,
}

pub fn sdiff_columns(width: impl Into<i64>, tabsize: i32, expand_tabs: bool) -> SdiffColumns {
    let width = width.into();
    let t = if expand_tabs {
        1usize
    } else if tabsize > 0 {
        tabsize as usize
    } else {
        8usize
    };
    let w = if width > 0 { width as usize } else { 0usize };
    let gutter_minimum = 3usize;
    let t_plus_g = t + gutter_minimum;
    let unaligned_off = (w >> 1) + (t_plus_g >> 1) + (w & t_plus_g & 1);
    let off = unaligned_off - (unaligned_off % t);
    let mut cols = SdiffColumns::default();
    if off <= gutter_minimum || w <= off {
        cols.half_width = 0;
        cols.column2_offset = w;
    } else {
        cols.half_width = (off - gutter_minimum).min(w - off);
        cols.column2_offset = off;
    }
    cols.separator_column = (cols.half_width + cols.column2_offset).saturating_sub(1) / 2;
    cols
}

#[derive(Clone, Copy)]
pub struct SdiffStyle {
    pub tabsize: usize,
    pub expand_tabs: bool,
}

impl Default for SdiffStyle {
    fn default() -> Self {
        Self {
            tabsize: 8,
            expand_tabs: false,
        }
    }
}

pub fn sdiff_tab_from_to(
    mut from: usize,
    to: usize,
    style: SdiffStyle,
    indent_unit: &str,
    out: &mut String,
) {
    if !style.expand_tabs {
        let mut tab = from + style.tabsize - (from % style.tabsize);
        while tab <= to {
            out.push('\t');
            from = tab;
            tab += style.tabsize;
        }
    }
    while from < to {
        out.push_str(indent_unit);
        from += 1;
    }
}

pub fn sdiff_print_half_line(
    line: &str,
    indent: usize,
    out_bound: usize,
    style: SdiffStyle,
    out: &mut String,
) -> usize {
    let mut in_position = 0usize;
    let mut out_position = 0usize;
    for b in line.bytes() {
        match b {
            b'\t' => {
                let spaces = style.tabsize - (in_position % style.tabsize);
                if in_position == out_position {
                    let mut tabstop = out_position + spaces;
                    if style.expand_tabs {
                        if out_bound < tabstop {
                            tabstop = out_bound;
                        }
                        while out_position < tabstop {
                            out.push(' ');
                            out_position += 1;
                        }
                    } else if tabstop < out_bound {
                        out_position = tabstop;
                        out.push('\t');
                    }
                }
                in_position += spaces;
            }
            b'\r' => {
                out.push('\r');
                sdiff_tab_from_to(0, indent, style, " ", out);
                in_position = 0;
                out_position = 0;
            }
            b'\x08' => {
                if in_position != 0 {
                    in_position -= 1;
                    if in_position < out_bound {
                        if out_position <= in_position {
                            while out_position < in_position {
                                out.push(' ');
                                out_position += 1;
                            }
                        } else {
                            out_position = in_position;
                            out.push('\x08');
                        }
                    }
                }
            }
            b'\x0c' | b'\x0b' => {
                if in_position < out_bound {
                    out.push(b as char);
                }
            }
            b'\n' => return out_position,
            _ => {
                if in_position < out_bound {
                    out.push(b as char);
                    out_position = in_position + 1;
                }
                in_position += 1;
            }
        }
    }
    out_position
}

pub fn sdiff_emit_row(
    left: Option<&str>,
    left_has_newline: bool,
    sep: char,
    right: Option<&str>,
    right_has_newline: bool,
    cols: SdiffColumns,
    style: SdiffStyle,
    out: &mut String,
) {
    let mut col = 0usize;
    let mut put_newline = false;
    if let Some(l) = left {
        put_newline = left_has_newline;
        col = sdiff_print_half_line(l, 0, cols.half_width, style, out);
    }
    if sep != ' ' {
        sdiff_tab_from_to(col, cols.separator_column, style, " ", out);
        col = cols.separator_column;
        let effective = if sep == '|' && put_newline != right_has_newline {
            if put_newline {
                '/'
            } else {
                '\\'
            }
        } else {
            sep
        };
        out.push(effective);
        col += 1;
    }
    if let Some(r) = right {
        put_newline = put_newline || right_has_newline;
        if !r.is_empty() {
            sdiff_tab_from_to(col, cols.column2_offset, style, " ", out);
            let col2 = cols.column2_offset;
            sdiff_print_half_line(r, col2, cols.half_width, style, out);
        }
    }
    if put_newline {
        out.push('\n');
    }
}

#[derive(Clone, Copy, Default)]
pub struct SdiffSection {
    pub is_hunk: bool,
    pub left_begin: usize,
    pub left_end: usize,
    pub right_begin: usize,
    pub right_end: usize,
}

#[derive(Default)]
pub struct SdiffScript {
    pub sections: Vec<SdiffSection>,
    pub differ: bool,
}

pub fn append_sdiff_section_rows(
    section: &SdiffSection,
    lines1: &[String],
    lines2: &[String],
    eol1: bool,
    eol2: bool,
    cols: SdiffColumns,
    style: SdiffStyle,
    left_column: bool,
    out: &mut String,
) {
    let has_nl1 = |idx: usize| idx + 1 < lines1.len() || eol1;
    let has_nl2 = |idx: usize| idx + 1 < lines2.len() || eol2;

    if !section.is_hunk {
        let mut i0 = section.left_begin;
        let mut i1 = section.right_begin;
        if !left_column {
            while i0 < section.left_end && i1 < section.right_end {
                sdiff_emit_row(
                    Some(&lines1[i0]),
                    has_nl1(i0),
                    ' ',
                    Some(&lines2[i1]),
                    has_nl2(i1),
                    cols,
                    style,
                    out,
                );
                i0 += 1;
                i1 += 1;
            }
            while i1 < section.right_end {
                sdiff_emit_row(
                    None,
                    false,
                    ')',
                    Some(&lines2[i1]),
                    has_nl2(i1),
                    cols,
                    style,
                    out,
                );
                i1 += 1;
            }
        }
        while i0 < section.left_end {
            sdiff_emit_row(
                Some(&lines1[i0]),
                has_nl1(i0),
                '(',
                None,
                false,
                cols,
                style,
                out,
            );
            i0 += 1;
        }
        return;
    }

    let dels = section.left_end - section.left_begin;
    let inss = section.right_end - section.right_begin;
    let paired = dels.min(inss);
    for r in 0..paired {
        let li = section.left_begin + r;
        let ri = section.right_begin + r;
        sdiff_emit_row(
            Some(&lines1[li]),
            has_nl1(li),
            '|',
            Some(&lines2[ri]),
            has_nl2(ri),
            cols,
            style,
            out,
        );
    }
    for r in paired..dels {
        let li = section.left_begin + r;
        sdiff_emit_row(
            Some(&lines1[li]),
            has_nl1(li),
            '<',
            None,
            false,
            cols,
            style,
            out,
        );
    }
    for r in paired..inss {
        let ri = section.right_begin + r;
        sdiff_emit_row(
            None,
            false,
            '>',
            Some(&lines2[ri]),
            has_nl2(ri),
            cols,
            style,
            out,
        );
    }
}

pub fn build_sdiff_script(
    edits: &[Edit],
    lines1: &[String],
    lines2: &[String],
    ignore_blank_lines: bool,
    ignore_matching: &IgnoreMatchingPatterns,
) -> SdiffScript {
    let mut script = SdiffScript::default();
    let mut common_left = 0usize;
    let mut common_right = 0usize;
    let mut k = 0usize;
    let has_ignore = ignore_blank_lines || !ignore_matching.empty();

    let flush_common = |script: &mut SdiffScript,
                        cl: &mut usize,
                        cr: &mut usize,
                        left_end: usize,
                        right_end: usize| {
        if left_end == *cl && right_end == *cr {
            return;
        }
        script.sections.push(SdiffSection {
            is_hunk: false,
            left_begin: *cl,
            left_end,
            right_begin: *cr,
            right_end,
        });
        *cl = left_end;
        *cr = right_end;
    };

    while k < edits.len() {
        if edits[k].kind == EditType::Keep {
            k += 1;
            continue;
        }
        let run_begin = k;
        let left_begin = edits[k].line1_index;
        let mut left_end = left_begin;
        let right_begin = edits[k].line2_index;
        let mut right_end = right_begin;
        while k < edits.len() && edits[k].kind != EditType::Keep {
            if edits[k].kind == EditType::Del {
                left_end = edits[k].line1_index + 1;
            } else {
                right_end = edits[k].line2_index + 1;
            }
            k += 1;
        }
        if has_ignore {
            let all_ignored = edits[run_begin..k].iter().all(|e| {
                let line = if e.kind == EditType::Del {
                    &lines1[e.line1_index]
                } else {
                    &lines2[e.line2_index]
                };
                (ignore_blank_lines && line_is_blank(line)) || ignore_matching.matches_line(line)
            });
            if all_ignored {
                continue;
            }
        }
        flush_common(
            &mut script,
            &mut common_left,
            &mut common_right,
            left_begin,
            right_begin,
        );
        script.sections.push(SdiffSection {
            is_hunk: true,
            left_begin,
            left_end,
            right_begin,
            right_end,
        });
        script.differ = true;
        common_left = left_end;
        common_right = right_end;
    }
    flush_common(
        &mut script,
        &mut common_left,
        &mut common_right,
        lines1.len(),
        lines2.len(),
    );
    script
}
