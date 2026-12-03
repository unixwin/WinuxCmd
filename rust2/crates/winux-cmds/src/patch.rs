//! GNU `patch` 2.7.6 engine semantics (`#1488`, `#1968`).
//!
//! Ported from `src/commands/patch.cpp` with explicit `Io` / `Ctx`
//! (no process globals, `std`-only, zero third-party dependencies).
//! The command line, `--help` and `--version` follow `patch.c`; unified,
//! context, normal and ed diffs are applied, with `--merge`, `-D`,
//! `--reject-format`, `-T`/`-Z`, `--binary` and `-g` (RCS/SCCS).
//!
//! Windows differences: ed scripts run on an internal `ed` subset;
//! without `--binary` CRLF targets keep CRLF whatever the patch uses;
//! `-x` implements the offset trace (bit 1); dangerous names are judged
//! by where they land; local header times ignore `TZ`.

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use winux_core::{tr, CmdResult, Ctx, Io};

use crate::{fs_win, fsutil};

mod cli;
mod ed;
mod merge;
mod quote;
mod stamp;
mod vcs;

use cli::{DiffType, Options, RoMode};

fn is_dev_null(name: &str) -> bool {
    matches!(name, "/dev/null" | "dev/null" | "NUL" | "nul")
}

#[derive(Clone, Debug)]
struct TLine {
    text: String,
    nl: bool,
}

#[derive(Clone, Debug)]
struct HunkLine {
    tag: char,
    text: String,
}

#[derive(Clone, Debug)]
struct SecLine {
    tag: char,
    text: String,
}

#[derive(Clone, Debug, Default)]
struct Hunk {
    old_start: i64,
    old_count: i64,
    new_start: i64,
    new_count: i64,
    lines: Vec<HunkLine>,
    old_no_newline: bool,
    new_no_newline: bool,
    exact_position: bool,
    func_context: String,
    ctx_old: Vec<SecLine>,
    ctx_new: Vec<SecLine>,
    ctx_old_first: i64,
    ctx_old_count: i64,
    ctx_new_first: i64,
    ctx_new_count: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PatchFormat {
    Unified,
    Context,
    Normal,
    Ed,
}

#[derive(Clone, Debug)]
struct FilePatch {
    old_name: String,
    new_name: String,
    hunks: Vec<Hunk>,
    ed: Vec<ed::EdCommand>,
    format: PatchFormat,
    index_name: String,
    old_header_raw: String,
    new_header_raw: String,
    lead_begin: usize,
    first_hunk_li: usize,
    first_hunk_line: i64,
}

impl Default for FilePatch {
    fn default() -> Self {
        Self {
            old_name: String::new(),
            new_name: String::new(),
            hunks: Vec::new(),
            ed: Vec::new(),
            format: PatchFormat::Unified,
            index_name: String::new(),
            old_header_raw: String::new(),
            new_header_raw: String::new(),
            lead_begin: 0,
            first_hunk_li: 0,
            first_hunk_line: 0,
        }
    }
}

fn header_name(rest: &str) -> String {
    let mut name = match rest.find('\t') {
        Some(tab) => &rest[..tab],
        None => rest,
    };
    while let Some(stripped) = name.strip_suffix([' ', '\r']) {
        name = stripped;
    }
    name.to_string()
}

fn parse_hunk_header(line: &str, hunk: &mut Hunk) -> bool {
    if !line.starts_with("@@ -") {
        return false;
    }
    let Some(rel_at) = line[4..].find("@@") else {
        return false;
    };
    let at_pos = 4 + rel_at;
    hunk.func_context = line[at_pos + 2..].to_string();

    let parse_range = |part: &str| -> Option<(i64, i64)> {
        let part = part.trim();
        let (start_str, count_str) = match part.find(',') {
            Some(comma) => (&part[..comma], &part[comma + 1..]),
            None => (part, "1"),
        };
        let start = start_str.parse::<i64>().ok()?;
        let count = count_str.parse::<i64>().ok()?;
        Some((start, count))
    };

    let info = &line[4..at_pos];
    let Some(plus) = info.find('+') else {
        return false;
    };
    let Some((os, oc)) = parse_range(&info[..plus]) else {
        return false;
    };
    hunk.old_start = os;
    hunk.old_count = oc;

    let mut new_part = &info[plus + 1..];
    if let Some(sp) = new_part.find([' ', '\t']) {
        new_part = &new_part[..sp];
    }
    let Some((ns, nc)) = parse_range(new_part) else {
        return false;
    };
    hunk.new_start = ns;
    hunk.new_count = nc;
    true
}

/// Split into lines. Unless `binary`, CRs are stripped and reported so
/// the file can be written back with the same endings.
fn split_lines(raw: &str, binary: bool) -> (Vec<TLine>, bool) {
    let mut lines = Vec::new();
    let crlf = !binary && raw.contains("\r\n");
    let mut start = 0usize;
    while start < raw.len() {
        match raw[start..].find('\n') {
            None => {
                let mut text = raw[start..].to_string();
                if !binary && text.ends_with('\r') {
                    text.pop();
                }
                lines.push(TLine { text, nl: false });
                break;
            }
            Some(rel_nl) => {
                let nl = start + rel_nl;
                let mut text = raw[start..nl].to_string();
                if !binary && text.ends_with('\r') {
                    text.pop();
                }
                lines.push(TLine { text, nl: true });
                start = nl + 1;
            }
        }
    }
    (lines, crlf)
}

fn join_lines(lines: &[TLine], crlf: bool) -> String {
    let eol = if crlf { "\r\n" } else { "\n" };
    let mut out = String::new();
    for l in lines {
        out.push_str(&l.text);
        if l.nl {
            out.push_str(eol);
        }
    }
    out
}

fn read_file_raw(ctx: &Ctx, filename: &str) -> Option<String> {
    let path = fsutil::resolve(ctx, filename);
    let mut file = File::open(path).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn write_file_raw(ctx: &Ctx, filename: &str, content: &str) -> bool {
    let path = fsutil::resolve(ctx, filename);
    let Ok(mut file) = File::create(path) else {
        return false;
    };
    file.write_all(content.as_bytes()).is_ok()
}

fn append_file_raw(ctx: &Ctx, filename: &str, content: &str) -> bool {
    let path = fsutil::resolve(ctx, filename);
    let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) else {
        return false;
    };
    file.write_all(content.as_bytes()).is_ok()
}

fn file_exists(ctx: &Ctx, filename: &str) -> bool {
    let path = fsutil::resolve(ctx, filename);
    match fs::metadata(path) {
        Ok(m) => !m.is_dir(),
        Err(_) => false,
    }
}

fn backup_file_to(ctx: &Ctx, filename: &str, dest: &str) -> bool {
    let src = fsutil::resolve(ctx, filename);
    let dst = fsutil::resolve(ctx, dest);
    if let Some(parent) = dst.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::copy(src, dst).is_ok()
}

fn strip_name(path: &str, strip_specified: bool, components: i64) -> Option<String> {
    if !strip_specified {
        let base = match path.rfind(['/', '\\']) {
            Some(pos) => &path[pos + 1..],
            None => path,
        };
        if base.is_empty() {
            return None;
        }
        return Some(base.to_string());
    }
    let mut s = components;
    let mut cut = 0usize;
    let bytes = path.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'/' || bytes[i] == b'\\' {
            while i < bytes.len() && (bytes[i] == b'/' || bytes[i] == b'\\') {
                i += 1;
            }
            s -= 1;
            if s >= 0 {
                cut = i;
            }
        } else {
            i += 1;
        }
    }
    if s > 0 || cut >= path.len() {
        return None;
    }
    Some(path[cut..].to_string())
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(p) => out.push(p.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !matches!(
                    out.components().next_back(),
                    Some(Component::Prefix(_)) | Some(Component::RootDir) | None
                ) {
                    out.pop();
                }
            }
            Component::Normal(c) => out.push(c),
        }
    }
    out
}

fn plain_absolute_form(path: &Path) -> String {
    let s = lexical_normalize(path).to_string_lossy().into_owned();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s
    }
}

fn folded_path_is_within(path: &str, base: &str) -> bool {
    let pb = path.as_bytes();
    let bb = base.as_bytes();
    if pb.len() < bb.len() {
        return false;
    }
    for i in 0..bb.len() {
        let pc = pb[i].to_ascii_uppercase();
        let bc = bb[i].to_ascii_uppercase();
        let p_norm = if pc == b'/' { b'\\' } else { pc };
        let b_norm = if bc == b'/' { b'\\' } else { bc };
        if p_norm != b_norm {
            return false;
        }
    }
    if pb.len() == bb.len() {
        return true;
    }
    if let Some(&last) = bb.last() {
        if last == b'\\' || last == b'/' {
            return true;
        }
    }
    pb[bb.len()] == b'\\' || pb[bb.len()] == b'/'
}

fn header_name_is_dangerous(
    ctx: &Ctx,
    prepared: &str,
    effective: &str,
    anchor_plain: &str,
) -> bool {
    let pb = prepared.as_bytes();
    if pb.len() >= 2 && pb[0].is_ascii_alphabetic() && pb[1] == b':' {
        return true;
    }
    if pb.first().is_some_and(|&c| c == b'/' || c == b'\\') {
        let normalized = winux_core::path::normalize_operand(ctx.env, &ctx.cwd, prepared);
        let nb = normalized.as_bytes();
        if nb.len() >= 3 && nb[1] == b':' && (nb[2] == b'\\' || nb[2] == b'/') {
            return false;
        }
    }
    let landed = plain_absolute_form(&fsutil::resolve(ctx, effective));
    !folded_path_is_within(&landed, anchor_plain)
}

fn reversed_hunk(h: &Hunk) -> Hunk {
    let swap_section = |sec: &[SecLine], from: char, to: char| -> Vec<SecLine> {
        sec.iter()
            .map(|l| SecLine {
                tag: if l.tag == from { to } else { l.tag },
                text: l.text.clone(),
            })
            .collect()
    };
    Hunk {
        old_start: h.new_start,
        old_count: h.new_count,
        new_start: h.old_start,
        new_count: h.old_count,
        old_no_newline: h.new_no_newline,
        new_no_newline: h.old_no_newline,
        exact_position: h.exact_position,
        func_context: h.func_context.clone(),
        ctx_old: swap_section(&h.ctx_new, '+', '-'),
        ctx_new: swap_section(&h.ctx_old, '-', '+'),
        ctx_old_first: h.ctx_new_first,
        ctx_old_count: h.ctx_new_count,
        ctx_new_first: h.ctx_old_first,
        ctx_new_count: h.ctx_old_count,
        lines: h
            .lines
            .iter()
            .map(|l| HunkLine {
                tag: match l.tag {
                    '-' => '+',
                    '+' => '-',
                    _ => ' ',
                },
                text: l.text.clone(),
            })
            .collect(),
    }
}

fn pattern_of(h: &Hunk) -> Vec<String> {
    h.lines
        .iter()
        .filter(|l| l.tag == ' ' || l.tag == '-')
        .map(|l| l.text.clone())
        .collect()
}

fn collapse_ws_runs(s: &str) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for c in s.chars() {
        if c == ' ' || c == '\t' {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out.trim_matches(' ').to_string()
}

fn lines_match(a: &str, b: &str, ignore_ws: bool) -> bool {
    if ignore_ws {
        collapse_ws_runs(a) == collapse_ws_runs(b)
    } else {
        a == b
    }
}

fn patch_match(
    file: &[TLine],
    pat: &[String],
    base: i64,
    offset: i64,
    prefix_fuzz: i64,
    suffix_fuzz: i64,
    ignore_ws: bool,
) -> bool {
    let n = (pat.len() as i64 - prefix_fuzz - suffix_fuzz).max(0);
    let start = base + offset + prefix_fuzz;
    if start < 0 || start + n > file.len() as i64 {
        return false;
    }
    for i in 0..n {
        if !lines_match(
            &file[(start + i) as usize].text,
            &pat[(prefix_fuzz + i) as usize],
            ignore_ws,
        ) {
            return false;
        }
    }
    true
}

#[allow(clippy::too_many_arguments)]
fn locate_hunk(
    file: &[TLine],
    pat: &[String],
    prefix_context: i64,
    suffix_context: i64,
    fuzz: i64,
    first: i64,
    min_where: i64,
    in_offset: &mut i64,
    ignore_ws: bool,
) -> i64 {
    let pat_lines = pat.len() as i64;
    let input_lines = file.len() as i64;
    let first_guess = first - 1 + *in_offset;
    let context = prefix_context.max(suffix_context);
    let mut prefix_fuzz = fuzz + prefix_context - context;
    let suffix_fuzz = fuzz + suffix_context - context;

    if pat_lines == 0 {
        return first_guess;
    }

    let max_where = input_lines - (pat_lines - suffix_fuzz);
    let max_pos_offset = max_where - first_guess;
    let max_neg_offset = first_guess - min_where;
    let max_offset = max_pos_offset.max(max_neg_offset);

    if prefix_fuzz < 0 && first <= 1 {
        if suffix_fuzz < 0 && (pat_lines != input_lines || prefix_context < min_where) {
            return -1;
        }
        let offset = -first_guess;
        if min_where <= prefix_context
            && offset <= max_pos_offset
            && patch_match(file, pat, first_guess, offset, 0, suffix_fuzz, ignore_ws)
        {
            *in_offset += offset;
            return first_guess + offset;
        }
        return -1;
    }
    if prefix_fuzz < 0 {
        prefix_fuzz = 0;
    }

    if suffix_fuzz < 0 {
        let offset = first_guess - (input_lines - pat_lines);
        if offset <= max_neg_offset
            && patch_match(file, pat, first_guess, -offset, prefix_fuzz, 0, ignore_ws)
        {
            *in_offset -= offset;
            return first_guess - offset;
        }
        return -1;
    }

    let min_offset = if max_pos_offset < 0 {
        first_guess - max_where
    } else if max_neg_offset < 0 {
        first_guess - min_where
    } else {
        0
    };
    for offset in min_offset..=max_offset {
        if offset <= max_pos_offset
            && patch_match(
                file,
                pat,
                first_guess,
                offset,
                prefix_fuzz,
                suffix_fuzz,
                ignore_ws,
            )
        {
            *in_offset += offset;
            return first_guess + offset;
        }
        if offset <= max_neg_offset
            && patch_match(
                file,
                pat,
                first_guess,
                -offset,
                prefix_fuzz,
                suffix_fuzz,
                ignore_ws,
            )
        {
            *in_offset -= offset;
            return first_guess - offset;
        }
    }
    -1
}

#[derive(Default)]
struct FileState {
    input: Vec<TLine>,
    out: Vec<TLine>,
    copy_ptr: i64,
    in_offset: i64,
    out_offset: i64,
    crlf: bool,
    exists: bool,
}

#[derive(Default)]
struct Attempt {
    ok: bool,
    where0: i64,
    offset: i64,
    fuzz: i64,
    pf: i64,
    sf: i64,
}

fn try_hunk(
    st: &FileState,
    pat: &[String],
    prefix_context: i64,
    suffix_context: i64,
    hint: i64,
    maxfuzz: i64,
    ignore_ws: bool,
) -> Attempt {
    let context = prefix_context.max(suffix_context);
    let eff_max = maxfuzz.min(if context < 0 { 0 } else { context });
    if pat.is_empty() {
        return Attempt {
            ok: true,
            where0: hint - 1 + st.in_offset,
            offset: 0,
            fuzz: 0,
            pf: 0,
            sf: 0,
        };
    }
    for f in 0..=eff_max {
        let mut in_offset = st.in_offset;
        let where0 = locate_hunk(
            &st.input,
            pat,
            prefix_context,
            suffix_context,
            f,
            hint,
            st.copy_ptr,
            &mut in_offset,
            ignore_ws,
        );
        if where0 < 0 {
            continue;
        }
        return Attempt {
            ok: true,
            where0,
            fuzz: f,
            offset: in_offset - st.in_offset,
            pf: (f + prefix_context - context).max(0),
            sf: (f + suffix_context - context).max(0),
        };
    }
    Attempt::default()
}

fn plural_lines(n: i64) -> &'static str {
    if n == 1 {
        "line"
    } else {
        "lines"
    }
}

fn range_str(start: i64, count: i64) -> String {
    if count == 1 {
        start.to_string()
    } else {
        format!("{start},{count}")
    }
}

fn parse_context_range(line: &str, marker: &str, trailer: &str) -> Option<(i64, i64)> {
    let head = format!("{marker} ");
    let tail = format!(" {trailer}");
    if line.len() <= head.len() + tail.len() {
        return None;
    }
    if !line.starts_with(&head) || !line.ends_with(&tail) {
        return None;
    }
    let mid = &line[head.len()..line.len() - tail.len()];
    let parse_num = |s: &str| -> Option<i64> {
        if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        s.parse::<i64>().ok()
    };
    if let Some(comma) = mid.find(',') {
        let first = parse_num(&mid[..comma])?;
        let last = parse_num(&mid[comma + 1..])?;
        Some((first, last))
    } else {
        let first = parse_num(mid)?;
        Some((first, first))
    }
}

fn is_context_separator(line: &str) -> bool {
    // The stars may be followed by the hunk's function context.
    line.starts_with("*******")
}

fn section_text(line: &str) -> String {
    if line.len() >= 2 && line.as_bytes()[1] == b' ' {
        line[2..].to_string()
    } else if !line.is_empty() {
        line[1..].to_string()
    } else {
        String::new()
    }
}

fn context_section_line(line: &str, old_side: bool) -> Option<SecLine> {
    if line.is_empty() {
        return Some(SecLine {
            tag: ' ',
            text: String::new(),
        });
    }
    let t = line.as_bytes()[0] as char;
    let ok = if old_side {
        matches!(t, ' ' | '-' | '!')
    } else {
        matches!(t, ' ' | '+' | '!')
    };
    if !ok {
        return None;
    }
    Some(SecLine {
        tag: t,
        text: section_text(line),
    })
}

fn convert_context_hunk(
    old_first: i64,
    old_last: i64,
    old_in: &[SecLine],
    new_first: i64,
    new_in: &[SecLine],
    old_no_newline: bool,
    new_no_newline: bool,
) -> Hunk {
    let mut old_seq: Vec<SecLine> = old_in.to_vec();
    let mut new_seq: Vec<SecLine> = new_in.to_vec();
    if old_seq.is_empty() {
        for l in &new_seq {
            if l.tag == ' ' {
                old_seq.push(l.clone());
            }
        }
    }
    if new_seq.is_empty() {
        for l in &old_seq {
            if l.tag == ' ' {
                new_seq.push(l.clone());
            }
        }
    }
    let mut h = Hunk::default();
    let mut i = 0usize;
    let mut j = 0usize;
    while i < old_seq.len() || j < new_seq.len() {
        let old_ctx = i < old_seq.len() && old_seq[i].tag == ' ';
        let new_ctx = j < new_seq.len() && new_seq[j].tag == ' ';
        if old_ctx && new_ctx {
            h.lines.push(HunkLine {
                tag: ' ',
                text: old_seq[i].text.clone(),
            });
            i += 1;
            j += 1;
            continue;
        }
        let mut progressed = false;
        while i < old_seq.len() && old_seq[i].tag != ' ' {
            h.lines.push(HunkLine {
                tag: '-',
                text: old_seq[i].text.clone(),
            });
            i += 1;
            progressed = true;
        }
        while j < new_seq.len() && new_seq[j].tag != ' ' {
            h.lines.push(HunkLine {
                tag: '+',
                text: new_seq[j].text.clone(),
            });
            j += 1;
            progressed = true;
        }
        if !progressed {
            if old_ctx {
                h.lines.push(HunkLine {
                    tag: ' ',
                    text: old_seq[i].text.clone(),
                });
                i += 1;
            } else if new_ctx {
                h.lines.push(HunkLine {
                    tag: ' ',
                    text: new_seq[j].text.clone(),
                });
                j += 1;
            }
        }
    }
    for l in &h.lines {
        if l.tag != '+' {
            h.old_count += 1;
        }
        if l.tag != '-' {
            h.new_count += 1;
        }
    }
    let pattern_empty = h.lines.iter().all(|l| l.tag == '+');
    if pattern_empty {
        h.old_start = old_first + (old_last - old_first + 1);
    } else {
        h.old_start = old_first;
    }
    h.new_start = new_first;
    h.old_no_newline = old_no_newline;
    h.new_no_newline = new_no_newline;
    h
}

fn parse_context_hunk(
    lines: &[String],
    sep: usize,
    cur: &mut FilePatch,
    keeps_cr: &dyn Fn(usize) -> bool,
) -> usize {
    let with_cr = |at: usize, mut line: SecLine| {
        if keeps_cr(at) {
            line.text.push('\r');
        }
        line
    };
    let n = lines.len();
    let mut i = sep + 1;
    let mut of = 0i64;
    let mut ol = 0i64;
    let mut nf = 0i64;
    let mut nl = 0i64;
    let mut have_old_range = false;
    let mut have_new_range = false;
    let mut old_seq = Vec::new();
    let mut new_seq = Vec::new();
    let mut old_nn = false;
    let mut new_nn = false;

    if i < n {
        if let Some((f, la)) = parse_context_range(&lines[i], "***", "****") {
            of = f;
            ol = la;
            have_old_range = true;
            i += 1;
            while i < n {
                let l = &lines[i];
                if parse_context_range(l, "---", "----").is_some() || is_context_separator(l) {
                    break;
                }
                if l.starts_with('\\') {
                    old_nn = true;
                    i += 1;
                    continue;
                }
                let Some(sl) = context_section_line(l, true) else {
                    break;
                };
                old_seq.push(with_cr(i, sl));
                i += 1;
            }
        }
    }
    if i < n {
        if let Some((f, la)) = parse_context_range(&lines[i], "---", "----") {
            nf = f;
            nl = la;
            have_new_range = true;
            i += 1;
            while i < n {
                let l = &lines[i];
                if is_context_separator(l) {
                    break;
                }
                if l.starts_with('\\') {
                    new_nn = true;
                    i += 1;
                    continue;
                }
                let Some(sl) = context_section_line(l, false) else {
                    break;
                };
                new_seq.push(with_cr(i, sl));
                i += 1;
            }
        }
    }
    if !have_old_range && !have_new_range {
        return sep + 1;
    }
    let mut h = convert_context_hunk(of, ol, &old_seq, nf, &new_seq, old_nn, new_nn);
    h.func_context = lines[sep].trim_start_matches('*').to_string();
    h.ctx_old = old_seq;
    h.ctx_new = new_seq;
    if have_old_range {
        h.ctx_old_first = of;
        h.ctx_old_count = ol - of + 1;
    }
    if have_new_range {
        h.ctx_new_first = nf;
        h.ctx_new_count = nl - nf + 1;
    }
    if cur.hunks.is_empty() {
        cur.first_hunk_li = sep;
        cur.first_hunk_line = (sep as i64) + 1;
    }
    cur.hunks.push(h);
    i
}

fn parse_normal_head(line: &str) -> Option<(i64, i64, char, i64, i64)> {
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let parse_num = |idx: &mut usize| -> Option<i64> {
        let start = *idx;
        while *idx < n && bytes[*idx].is_ascii_digit() {
            *idx += 1;
        }
        if *idx == start {
            return None;
        }
        line[start..*idx].parse::<i64>().ok()
    };
    let of = parse_num(&mut i)?;
    let mut ol = of;
    if i < n && bytes[i] == b',' {
        i += 1;
        ol = parse_num(&mut i)?;
    }
    if i >= n || !matches!(bytes[i], b'a' | b'c' | b'd') {
        return None;
    }
    let op = bytes[i] as char;
    i += 1;
    let nf = parse_num(&mut i)?;
    let mut nl = nf;
    if i < n && bytes[i] == b',' {
        i += 1;
        nl = parse_num(&mut i)?;
    }
    if i == n {
        Some((of, ol, op, nf, nl))
    } else {
        None
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VcMode {
    Simple,
    Numbered,
    Existing,
}

/// Append a line, terminating a previous unterminated one first.
fn emit(out: &mut Vec<TLine>, line: TLine) {
    if let Some(last) = out.last_mut() {
        last.nl = true;
    }
    out.push(line);
}

/// `copy_till`: copy input up to (not including) 0-based line `upto`.
/// `None` means the hunks are misordered.
fn copy_till(state: &mut FileState, input: &[TLine], upto: i64) -> Option<()> {
    if state.copy_ptr > upto || upto > input.len() as i64 {
        return None;
    }
    for line in &input[state.copy_ptr as usize..upto as usize] {
        emit(&mut state.out, line.clone());
    }
    state.copy_ptr = upto;
    Some(())
}

/// `apply_hunk` with `-D NAME`: keep both versions under `#ifdef`.
fn apply_ifdef(state: &mut FileState, hunk: &Hunk, where0: i64, name: &str) -> Option<()> {
    #[derive(PartialEq)]
    enum Region {
        Outside,
        Negated,
        Plain,
        Alternative,
    }
    fn marker(state: &mut FileState, text: String) {
        emit(&mut state.out, TLine { text, nl: true });
    }
    let input = std::mem::take(&mut state.input);
    let mut apply = || -> Option<()> {
        let mut def = Region::Outside;
        let mut old = 0i64;
        let last_new = hunk.lines.iter().rposition(|l| l.tag != '-');
        for (i, line) in hunk.lines.iter().enumerate() {
            match line.tag {
                ' ' => {
                    if def != Region::Outside {
                        marker(state, "#endif".to_string());
                        def = Region::Outside;
                    }
                    old += 1;
                }
                '-' => {
                    copy_till(state, &input, where0 + old)?;
                    if def == Region::Outside {
                        marker(state, format!("#ifndef {name}"));
                        def = Region::Negated;
                    } else if def == Region::Plain {
                        marker(state, "#else".to_string());
                        def = Region::Alternative;
                    }
                    marker(state, line.text.clone());
                    state.copy_ptr += 1;
                    old += 1;
                }
                _ => {
                    copy_till(state, &input, where0 + old)?;
                    if def == Region::Negated {
                        marker(state, "#else".to_string());
                        def = Region::Alternative;
                    } else if def == Region::Outside {
                        marker(state, format!("#ifdef {name}"));
                        def = Region::Plain;
                    }
                    emit(
                        &mut state.out,
                        TLine {
                            text: line.text.clone(),
                            nl: !(hunk.new_no_newline && Some(i) == last_new),
                        },
                    );
                }
            }
        }
        if def != Region::Outside {
            marker(state, "#endif".to_string());
        }
        Some(())
    };
    let done = apply();
    state.input = input;
    done
}

/// One answer to a prompt; `None` when there is nobody to ask (the patch
/// itself is on stdin) or at end of input. Reads no further than the
/// newline so later prompts still see their lines.
fn read_answer(io: &mut Io, patch_on_stdin: bool) -> Option<String> {
    if patch_on_stdin {
        return None;
    }
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while let Ok(1) = io.stdin.read(&mut byte) {
        bytes.push(byte[0]);
        if byte[0] == b'\n' {
            break;
        }
    }
    if bytes.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&bytes);
    Some(text.trim_end_matches(['\r', '\n']).to_string())
}

/// `version_get`: fetch `name` from its master. `Ok(false)` when the user
/// declined, `Err` is a fatal status.
#[allow(clippy::too_many_arguments)]
fn version_get(
    o: &Options,
    ctx: &Ctx,
    io: &mut Io,
    patch_on_stdin: bool,
    name: &str,
    controlled: &vcs::Controlled,
    exists: bool,
    readonly: bool,
) -> Result<bool, u32> {
    let quoted = quote::quote(name, o.quoting);
    let system = controlled.system;
    let lock = if readonly {
        String::new()
    } else {
        tr!(ctx, "command.patch.get.with_lock", " with lock")
    };
    if o.get < 0 {
        let prompt = tr!(
            ctx,
            "command.patch.prompt.get",
            "Get file {file} from {system}{lock}? [y] ",
            file = quoted,
            system = system,
            lock = lock
        );
        let _ = write!(io.stdout, "{prompt}");
        let _ = io.stdout.flush();
        match read_answer(io, patch_on_stdin) {
            Some(answer) if answer.starts_with('n') => return Ok(false),
            Some(_) => {}
            None => {
                let _ = writeln!(io.stdout);
            }
        }
    }
    if o.dry_run {
        if !exists {
            let msg = tr!(
                ctx,
                "command.patch.error.get_dry_run",
                "can't do dry run on nonexistent version-controlled file {file}; invoke '{program}' and try again",
                file = quoted,
                program = controlled.command_text()
            );
            return Err(cli::fatal(io, &msg));
        }
    } else {
        if o.verbose {
            let msg = tr!(
                ctx,
                "command.patch.get.getting",
                "Getting file {file} from {system}{lock}...",
                file = quoted,
                system = system,
                lock = lock
            );
            let _ = writeln!(io.stdout, "{msg}");
        }
        if !vcs::fetch(ctx, io, controlled) || !file_exists(ctx, name) {
            let msg = tr!(
                ctx,
                "command.patch.error.get_failed",
                "Can't get file {file} from {system}",
                file = quoted,
                system = system
            );
            return Err(cli::fatal(io, &msg));
        }
    }
    Ok(true)
}

/// Both stdout and stderr of `-o -` go to standard error.
struct Shared<'a, 'b>(&'a RefCell<&'b mut dyn Write>);

impl Write for Shared<'_, '_> {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.borrow_mut().flush()
    }
}

fn set_times(ctx: &Ctx, name: &str, ticks: u64) {
    let time = fs_win::FileTime::from_u64(ticks);
    let _ = fs_win::set_file_times(ctx, name, None, Some(time), Some(time), false, false);
}

/// `check_line_endings`: does the patch end its first line differently
/// from the input line at 1-based `at`?
fn line_endings_differ(input: &[TLine], pat: &[String], at: i64) -> bool {
    let Some(first) = pat.first() else {
        return false;
    };
    if input.is_empty() {
        return false;
    }
    let line = &input[at.clamp(1, input.len() as i64) as usize - 1];
    first.ends_with('\r') != line.text.ends_with('\r')
}

/// `abort_hunk_unified`.
fn unified_reject(content: &mut String, h: &Hunk, out_offset: i64) {
    content.push_str(&format!(
        "@@ -{} +{} @@{}\n",
        range_str(h.old_start + out_offset, h.old_count),
        range_str(h.new_start + out_offset, h.new_count),
        h.func_context
    ));
    let mut at = 0usize;
    while at < h.lines.len() {
        if h.lines[at].tag == ' ' {
            content.push_str(&format!(" {}\n", h.lines[at].text));
            at += 1;
            continue;
        }
        let mut minus_lines = String::new();
        let mut plus_lines = String::new();
        while at < h.lines.len() && h.lines[at].tag != ' ' {
            if h.lines[at].tag == '-' {
                minus_lines.push_str(&format!("-{}\n", h.lines[at].text));
            } else {
                plus_lines.push_str(&format!("+{}\n", h.lines[at].text));
            }
            at += 1;
        }
        content.push_str(&minus_lines);
        content.push_str(&plus_lines);
    }
    if h.old_no_newline || h.new_no_newline {
        content.push_str("\\ No newline at end of file\n");
    }
}

/// The two halves of a context hunk built from unified order; a run that
/// both removes and adds is marked `!` (`pch_normalize`).
fn context_sides(h: &Hunk, changes_as_bang: bool) -> (Vec<SecLine>, Vec<SecLine>) {
    let (mut old, mut new) = (Vec::new(), Vec::new());
    let line = |tag: char, l: &HunkLine| SecLine {
        tag,
        text: l.text.clone(),
    };
    let mut at = 0usize;
    while at < h.lines.len() {
        if h.lines[at].tag == ' ' {
            old.push(line(' ', &h.lines[at]));
            new.push(line(' ', &h.lines[at]));
            at += 1;
            continue;
        }
        let end = at + h.lines[at..].iter().take_while(|l| l.tag != ' ').count();
        let run = &h.lines[at..end];
        let both = run.iter().any(|l| l.tag == '-') && run.iter().any(|l| l.tag == '+');
        for l in run {
            let tag = if both && changes_as_bang { '!' } else { l.tag };
            if l.tag == '-' {
                old.push(line(tag, l));
            } else {
                new.push(line(tag, l));
            }
        }
        at = end;
    }
    (old, new)
}

/// `abort_hunk_context`. Normal diffs reject in the old context style.
fn context_reject(content: &mut String, h: &Hunk, out_offset: i64, source: PatchFormat) {
    let (stars, minuses) = if source == PatchFormat::Normal {
        ("", " -----")
    } else {
        (" ****", " ----")
    };
    let range = |first: i64, count: i64| -> String {
        if count <= 0 {
            "0".to_string()
        } else if count == 1 {
            (first + out_offset).to_string()
        } else {
            format!("{},{}", first + out_offset, first + out_offset + count - 1)
        }
    };
    content.push_str(&format!("***************{}\n", h.func_context));
    let (old, new, old_range, new_range) = if source == PatchFormat::Context {
        (
            h.ctx_old.clone(),
            h.ctx_new.clone(),
            (h.ctx_old_first, h.ctx_old_count),
            (h.ctx_new_first, h.ctx_new_count),
        )
    } else {
        let (old, new) = context_sides(h, source != PatchFormat::Normal);
        (
            old,
            new,
            (h.old_start, h.old_count),
            (h.new_start, h.new_count),
        )
    };
    content.push_str(&format!("*** {}{stars}\n", range(old_range.0, old_range.1)));
    for l in &old {
        content.push_str(&format!("{} {}\n", l.tag, l.text));
    }
    content.push_str(&format!(
        "--- {}{minuses}\n",
        range(new_range.0, new_range.1)
    ));
    for l in &new {
        content.push_str(&format!("{} {}\n", l.tag, l.text));
    }
}

pub fn patch_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let options = match cli::parse(ctx, io, args) {
        Ok(o) => o,
        Err(rc) => return Ok(rc),
    };
    // `-d` is a chdir: every later name resolves there.
    let here = Ctx::with_host(options.cwd.clone(), ctx.env, ctx.host);
    if options.output.as_deref() == Some("-") {
        // The patched text takes stdout; messages move to stderr.
        let mut content = Vec::new();
        let status = {
            let sink: &mut dyn Write = &mut *io.stderr;
            let shared = RefCell::new(sink);
            let (mut out, mut err) = (Shared(&shared), Shared(&shared));
            let mut inner = Io {
                stdin: &mut *io.stdin,
                stdout: &mut out,
                stderr: &mut err,
            };
            run(&options, &mut inner, &here, &mut content)
        };
        io.stdout.write_all(&content)?;
        return status;
    }
    run(&options, io, &here, &mut Vec::new())
}

fn run(o: &Options, io: &mut Io, ctx: &Ctx, stdout_content: &mut Vec<u8>) -> CmdResult {
    let posix_mode = o.posix;
    let strip_specified = o.strip.is_some();
    let strip_components = o.strip.unwrap_or(0);
    // Merging never applies with fuzz.
    let maxfuzz = if o.merge.is_some() { 0 } else { o.fuzz };
    let reverse = o.reverse;
    let force = o.force;
    let batch = o.batch;
    let forward = o.forward;
    let silent = o.silent;
    let verbose = o.verbose;
    let dry_run = o.dry_run;
    let make_backups = o.backup;
    let backup_if_mismatch = o.backup_if_mismatch;
    let output_file = o.output.clone().unwrap_or_default();
    let reject_file_opt = o.reject_file.clone().unwrap_or_default();
    let ignore_ws = o.ignore_ws;

    let mut vc_mode: Option<VcMode> = None;
    if let Some(vc) = o.version_control.as_deref().filter(|v| !v.is_empty()) {
        match vc {
            "none" | "off" | "numbered" | "t" => vc_mode = Some(VcMode::Numbered),
            "simple" | "never" => vc_mode = Some(VcMode::Simple),
            "existing" | "nil" => vc_mode = Some(VcMode::Existing),
            _ => {
                let msg = tr!(
                    ctx,
                    "command.patch.error.invalid_version_control",
                    "invalid argument '{value}' for '{context}'",
                    value = vc,
                    context = o.version_control_context
                );
                let _ = writeln!(io.stderr, "patch: {msg}");
                let _ = writeln!(io.stderr, "Valid arguments are:");
                let _ = writeln!(io.stderr, "  - 'none', 'off'");
                let _ = writeln!(io.stderr, "  - 'simple', 'never'");
                let _ = writeln!(io.stderr, "  - 'existing', 'nil'");
                let _ = writeln!(io.stderr, "  - 'numbered', 't'");
                return Ok(2);
            }
        }
    }

    let simple_suffix = ctx
        .env
        .get("SIMPLE_BACKUP_SUFFIX")
        .map(|v| v.to_string_lossy().into_owned())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| ".orig".to_string());

    let compute_backup_name = |target: &str| -> String {
        // -B, -Y and -z compose one simple name and bypass -V.
        if o.prefix.is_some() || o.basename_prefix.is_some() || o.suffix.is_some() {
            let cut = target.rfind(['/', '\\']).map_or(0, |at| at + 1);
            return format!(
                "{}{}{}{}{}",
                o.prefix.as_deref().unwrap_or(""),
                &target[..cut],
                o.basename_prefix.as_deref().unwrap_or(""),
                &target[cut..],
                o.suffix.as_deref().unwrap_or(""),
            );
        }
        let numbered_name = || -> String {
            let mut n = 1i64;
            loop {
                let cand = format!("{target}.~{n}~");
                if !file_exists(ctx, &cand) {
                    return cand;
                }
                n += 1;
            }
        };
        match vc_mode.unwrap_or(VcMode::Simple) {
            VcMode::Numbered => numbered_name(),
            VcMode::Existing => {
                let any_numbered =
                    (1..=100_000i64).any(|n| file_exists(ctx, &format!("{target}.~{n}~")));
                if any_numbered {
                    numbered_name()
                } else {
                    format!("{target}{simple_suffix}")
                }
            }
            VcMode::Simple => format!("{target}{simple_suffix}"),
        }
    };

    let quoted = |name: &str| quote::quote(name, o.quoting);

    let expand_first_operand = |operand: &str| -> String {
        let native_glob =
            ctx.env.get("WINUX_SHELL_GLOB").as_deref() == Some(std::ffi::OsStr::new("native"));
        if native_glob && crate::glob::contains_wildcard(operand) {
            if let Some(files) = crate::glob::glob_expand_in(ctx, operand) {
                if let Some(first) = files.first() {
                    return first.clone();
                }
            }
        }
        operand.to_string()
    };
    let orig_file_arg = o
        .operands
        .first()
        .map(|s| expand_first_operand(s))
        .unwrap_or_default();
    // A PATCHFILE operand wins over -i; "-" is standard input.
    let patch_file = o
        .operands
        .get(1)
        .map(|s| expand_first_operand(s))
        .or_else(|| o.input.clone())
        .filter(|f| f != "-")
        .unwrap_or_default();
    let patch_on_stdin = patch_file.is_empty();

    let remove_empty_flag = o.remove_empty;
    let remove_empty_output = remove_empty_flag || !posix_mode;

    let patch_content = if !patch_on_stdin {
        let Some(raw) = read_file_raw(ctx, &patch_file) else {
            let msg = tr!(
                ctx,
                "command.patch.error.open_patch",
                "Can't open patch file {file} : No such file or directory",
                file = quoted(&patch_file)
            );
            return Ok(cli::fatal(io, &msg));
        };
        raw
    } else {
        let mut buf = Vec::new();
        let _ = io.stdin.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    };

    // Parse into per-file hunk groups.
    let crs: Vec<bool> = patch_content
        .split('\n')
        .map(|l| l.ends_with('\r'))
        .collect();
    // Only --binary keeps the patch's CRs on the lines it writes.
    let keeps_cr = |at: usize| o.binary && crs.get(at).copied().unwrap_or(false);
    let wants = |kind: DiffType| o.diff_type.is_none() || o.diff_type == Some(kind);
    let raw_lines: Vec<String> = patch_content
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect::<Vec<_>>();
    // If patch_content ends with '\n', split('\n') produces a trailing empty
    // element that std::getline does not emit.
    let raw_lines = if patch_content.ends_with('\n') && !raw_lines.is_empty() {
        &raw_lines[..raw_lines.len() - 1]
    } else {
        &raw_lines[..]
    };

    let mut groups: Vec<FilePatch> = Vec::new();
    {
        let mut cur = FilePatch::default();
        let mut group_open = false;
        let mut in_hunk = false;
        let mut cur_hunk = Hunk::default();
        let mut cur_hunk_li = 0usize;
        let mut oc = 0i64;
        let mut nc = 0i64;
        let mut last_tag = '\0';
        let mut cur_format = PatchFormat::Unified;
        let mut normal_delta = 0i64;
        let mut scan_li = 0usize;
        let mut group_end_li = 0usize;
        let mut pending_lead_begin = 0usize;
        let mut pending_index = String::new();

        macro_rules! close_hunk {
            () => {
                if in_hunk {
                    cur_hunk.old_count = 0;
                    cur_hunk.new_count = 0;
                    for l in &cur_hunk.lines {
                        if l.tag != '+' {
                            cur_hunk.old_count += 1;
                        }
                        if l.tag != '-' {
                            cur_hunk.new_count += 1;
                        }
                    }
                    if cur.hunks.is_empty() {
                        cur.first_hunk_li = cur_hunk_li;
                        cur.first_hunk_line = (cur_hunk_li as i64) + 1;
                    }
                    cur.hunks.push(std::mem::take(&mut cur_hunk));
                    in_hunk = false;
                    oc = 0;
                    nc = 0;
                    last_tag = '\0';
                    group_end_li = scan_li;
                }
            };
        }

        macro_rules! close_group {
            () => {
                close_hunk!();
                if group_open && (!cur.hunks.is_empty() || !cur.ed.is_empty()) {
                    cur.format = cur_format;
                    groups.push(std::mem::take(&mut cur));
                    pending_lead_begin = group_end_li;
                } else {
                    cur = FilePatch::default();
                }
                group_open = false;
                cur_format = PatchFormat::Unified;
                normal_delta = 0;
            };
        }

        let parse_normal_body = |head_idx: usize,
                                 nof: i64,
                                 nol: i64,
                                 nop: char,
                                 nnf: i64,
                                 _nnl: i64,
                                 cur: &mut FilePatch,
                                 normal_delta: &mut i64|
         -> usize {
            let total = raw_lines.len();
            let mut i = head_idx + 1;
            let old_count = if nop == 'a' { 0 } else { nol - nof + 1 };
            let new_count = if nop == 'd' { 0 } else { _nnl - nnf + 1 };
            let mut h = Hunk {
                exact_position: true,
                ..Default::default()
            };
            let mut malformed = false;

            let read_side = |count: i64,
                             prefix: char,
                             tag: char,
                             no_newline: &mut bool,
                             i: &mut usize,
                             h_lines: &mut Vec<HunkLine>,
                             malformed: &mut bool| {
                for _ in 0..count {
                    if *malformed || *i >= total {
                        *malformed = true;
                        break;
                    }
                    let l = &raw_lines[*i];
                    if l.len() >= 2 && l.starts_with(prefix) && l.as_bytes()[1] == b' ' {
                        h_lines.push(HunkLine {
                            tag,
                            text: {
                                let mut text = l[2..].to_string();
                                if keeps_cr(*i) {
                                    text.push('\r');
                                }
                                text
                            },
                        });
                    } else if l.len() == 1 && l.starts_with(prefix) {
                        h_lines.push(HunkLine {
                            tag,
                            text: String::new(),
                        });
                    } else {
                        *malformed = true;
                        break;
                    }
                    *i += 1;
                    if *i < total && raw_lines[*i].starts_with('\\') {
                        *no_newline = true;
                        *i += 1;
                    }
                }
            };

            read_side(
                old_count,
                '<',
                '-',
                &mut h.old_no_newline,
                &mut i,
                &mut h.lines,
                &mut malformed,
            );
            if !malformed && nop == 'c' {
                if i < total && raw_lines[i] == "---" {
                    i += 1;
                } else {
                    malformed = true;
                }
            }
            if !malformed {
                read_side(
                    new_count,
                    '>',
                    '+',
                    &mut h.new_no_newline,
                    &mut i,
                    &mut h.lines,
                    &mut malformed,
                );
            }
            if malformed {
                return head_idx + 1;
            }
            if cur.hunks.is_empty() {
                cur.first_hunk_li = head_idx;
                cur.first_hunk_line = (head_idx as i64) + 1;
            }
            h.old_count = old_count;
            h.new_count = new_count;
            h.old_start = if nop == 'a' {
                nof + *normal_delta + 1
            } else {
                nof + *normal_delta
            };
            h.new_start = nnf + *normal_delta;
            *normal_delta += new_count - old_count;
            cur.hunks.push(h);
            i
        };

        let mut li = 0usize;
        while li < raw_lines.len() {
            scan_li = li;
            let line = &raw_lines[li];
            if in_hunk
                && (oc < cur_hunk.old_count || nc < cur_hunk.new_count)
                && !line.is_empty()
                && !line.starts_with(['\\', ' ', '-', '+'])
            {
                close_hunk!();
            }
            if group_open && cur_format == PatchFormat::Context {
                if is_context_separator(line) {
                    let next = parse_context_hunk(raw_lines, li, &mut cur, &keeps_cr);
                    group_end_li = next;
                    li = next;
                    continue;
                }
                if line.is_empty() {
                    li += 1;
                    continue;
                }
                close_group!();
            }
            // An ed script carries no file names, so it is recognized
            // only with -e or when ORIGFILE names the target.
            let looks_ed = !group_open
                && !in_hunk
                && wants(DiffType::Ed)
                && ed::is_command(line)
                && (o.diff_type == Some(DiffType::Ed)
                    || (!orig_file_arg.is_empty()
                        && !raw_lines[li..].iter().take_while(|l| *l != ".").any(|l| {
                            l.starts_with("@@ -")
                                || l.starts_with("--- ")
                                || l.starts_with("***************")
                        })));
            if looks_ed {
                let (commands, next) = ed::parse_script(raw_lines, li, |at| {
                    let mut text = raw_lines[at].clone();
                    if keeps_cr(at) {
                        text.push('\r');
                    }
                    text
                });
                cur.ed = commands;
                cur.first_hunk_li = li;
                cur.first_hunk_line = (li as i64) + 1;
                cur.lead_begin = pending_lead_begin;
                cur.index_name = std::mem::take(&mut pending_index);
                cur_format = PatchFormat::Ed;
                group_open = true;
                group_end_li = next;
                close_group!();
                li = next;
                continue;
            }
            if wants(DiffType::Context)
                && line.starts_with("*** ")
                && li + 1 < raw_lines.len()
                && raw_lines[li + 1].starts_with("--- ")
            {
                close_group!();
                cur.old_name = header_name(&line[4..]);
                cur.new_name = header_name(&raw_lines[li + 1][4..]);
                cur.old_header_raw = line[4..].to_string();
                cur.new_header_raw = raw_lines[li + 1][4..].to_string();
                cur.lead_begin = pending_lead_begin;
                cur.index_name = std::mem::take(&mut pending_index);
                group_open = true;
                cur_format = PatchFormat::Context;
                li += 2;
                continue;
            }
            if let Some(rest) = line
                .strip_prefix("--- ")
                .filter(|_| wants(DiffType::Unified))
            {
                close_group!();
                cur.old_name = header_name(rest);
                cur.old_header_raw = rest.to_string();
                cur.lead_begin = pending_lead_begin;
                cur.index_name = std::mem::take(&mut pending_index);
                group_open = true;
                li += 1;
                continue;
            }
            if let Some(rest) = line
                .strip_prefix("+++ ")
                .filter(|_| wants(DiffType::Unified))
            {
                if !group_open {
                    cur.lead_begin = pending_lead_begin;
                    cur.index_name = std::mem::take(&mut pending_index);
                }
                cur.new_name = header_name(rest);
                cur.new_header_raw = rest.to_string();
                group_open = true;
                li += 1;
                continue;
            }
            if !in_hunk {
                if let Some(rest) = line.strip_prefix("Index: ") {
                    pending_index = header_name(rest);
                    li += 1;
                    continue;
                }
                let normal = parse_normal_head(line).filter(|_| wants(DiffType::Normal));
                if let Some((nof, nol, nop, nnf, nnl)) = normal {
                    if !group_open || cur_format != PatchFormat::Normal {
                        close_group!();
                        group_open = true;
                        cur_format = PatchFormat::Normal;
                        cur.lead_begin = pending_lead_begin;
                        cur.index_name = std::mem::take(&mut pending_index);
                        normal_delta = 0;
                    }
                    let next =
                        parse_normal_body(li, nof, nol, nop, nnf, nnl, &mut cur, &mut normal_delta);
                    group_end_li = next;
                    li = next;
                    continue;
                }
            }
            let mut parsed_hunk = Hunk::default();
            if wants(DiffType::Unified)
                && line.starts_with("@@ -")
                && parse_hunk_header(line, &mut parsed_hunk)
            {
                close_hunk!();
                cur_hunk = parsed_hunk;
                cur_hunk_li = li;
                in_hunk = true;
                oc = 0;
                nc = 0;
                last_tag = '\0';
                li += 1;
                continue;
            }
            if !in_hunk {
                li += 1;
                continue;
            }
            if line.starts_with('\\') {
                match last_tag {
                    '+' => cur_hunk.new_no_newline = true,
                    '-' => cur_hunk.old_no_newline = true,
                    ' ' => {
                        cur_hunk.old_no_newline = true;
                        cur_hunk.new_no_newline = true;
                    }
                    _ => {}
                }
                li += 1;
                continue;
            }
            if oc < cur_hunk.old_count || nc < cur_hunk.new_count {
                let tag = line.chars().next().unwrap_or(' ');
                let mut text = if line.is_empty() {
                    String::new()
                } else {
                    line[1..].to_string()
                };
                if keeps_cr(li) {
                    text.push('\r');
                }
                match tag {
                    ' ' => {
                        cur_hunk.lines.push(HunkLine { tag: ' ', text });
                        oc += 1;
                        nc += 1;
                        last_tag = ' ';
                    }
                    '-' => {
                        cur_hunk.lines.push(HunkLine { tag: '-', text });
                        oc += 1;
                        last_tag = '-';
                    }
                    '+' => {
                        cur_hunk.lines.push(HunkLine { tag: '+', text });
                        nc += 1;
                        last_tag = '+';
                    }
                    _ => {
                        close_hunk!();
                    }
                }
                li += 1;
                continue;
            }
            close_hunk!();
            li += 1;
        }
        close_group!();
    }

    if groups.is_empty() {
        if patch_content.is_empty() {
            return Ok(0);
        }
        let msg = tr!(
            ctx,
            "command.patch.error.garbage",
            "Only garbage was found in the patch input."
        );
        return Ok(cli::fatal(io, &msg));
    }

    let anchor_plain = plain_absolute_form(&fsutil::resolve(ctx, "."));

    let mut failed_total = 0i64;
    // Merge conflicts fail the run without producing rejects.
    let mut conflicts = false;
    let mut combined_out = String::new();
    let mut output_time: Option<u64> = None;
    let mut reject_out = String::new();
    let mut rej_files_created: BTreeSet<String> = BTreeSet::new();

    let summary_text = |failed_count: i64, total: usize, ignored: bool| -> String {
        format!(
            "{failed_count} out of {} {}{}",
            total,
            if total == 1 { "hunk" } else { "hunks" },
            if ignored { " ignored" } else { " FAILED" }
        )
    };

    for mut group in groups {
        if reverse {
            std::mem::swap(&mut group.old_name, &mut group.new_name);
            std::mem::swap(&mut group.old_header_raw, &mut group.new_header_raw);
            group.hunks = group.hunks.iter().map(reversed_hunk).collect();
        }

        let creation = is_dev_null(&group.old_name);
        let deletion = is_dev_null(&group.new_name);

        let mut target = String::new();
        let mut target_from_argv = false;
        if !orig_file_arg.is_empty() {
            target = orig_file_arg.clone();
            target_from_argv = true;
        } else {
            #[derive(Clone)]
            struct Candidate {
                name: String,
                order: usize,
            }
            let mut candidates: Vec<Candidate> = Vec::new();
            let raw_names = [&group.old_name, &group.new_name, &group.index_name];
            for (i, raw) in raw_names.iter().enumerate() {
                if raw.is_empty() || is_dev_null(raw) {
                    continue;
                }
                if i == 2 && !posix_mode && (!raw_names[0].is_empty() || !raw_names[1].is_empty()) {
                    continue;
                }
                if let Some(prepared) = strip_name(raw, strip_specified, strip_components) {
                    candidates.push(Candidate {
                        name: prepared,
                        order: i,
                    });
                }
            }
            let components_of = |n: &str| -> usize {
                let mut count = 0usize;
                let bytes = n.as_bytes();
                let mut i = 0usize;
                while i < bytes.len() {
                    if bytes[i] == b'/' || bytes[i] == b'\\' {
                        count += 1;
                        while i < bytes.len() && (bytes[i] == b'/' || bytes[i] == b'\\') {
                            i += 1;
                        }
                    } else {
                        i += 1;
                    }
                }
                count
            };
            let basename_len = |n: &str| -> usize {
                match n.rfind(['/', '\\']) {
                    Some(slash) => n.len() - slash - 1,
                    None => n.len(),
                }
            };
            let best_of = |pool: &[Candidate]| -> String {
                let mut best: Option<&Candidate> = None;
                for c in pool {
                    match best {
                        None => best = Some(c),
                        Some(b) => {
                            let cc = components_of(&c.name);
                            let bc = components_of(&b.name);
                            let cb = basename_len(&c.name);
                            let bb = basename_len(&b.name);
                            if (cc, cb, c.name.len(), c.order) < (bc, bb, b.name.len(), b.order) {
                                best = Some(c);
                            }
                        }
                    }
                }
                best.map(|c| c.name.clone()).unwrap_or_default()
            };

            let mut refused_names: BTreeSet<String> = BTreeSet::new();
            let refuse_candidate =
                |c: &Candidate, refused: &mut BTreeSet<String>, stdout: &mut dyn Write| -> bool {
                    if !header_name_is_dangerous(ctx, &c.name, &c.name, &anchor_plain) {
                        return false;
                    }
                    if refused.insert(c.name.clone()) && !silent {
                        let qname = quoted(&c.name);
                        let msg = winux_core::i18n::format_with_fallback(
                            ctx.host
                                .message("command.patch.warning.ignoring_dangerous_name"),
                            format!("Ignoring potentially dangerous file name {qname}"),
                            &[("0", &qname)],
                        );
                        let _ = writeln!(stdout, "{msg}");
                    }
                    true
                };
            let best_safe_of = |mut pool: Vec<Candidate>,
                                refused: &mut BTreeSet<String>,
                                stdout: &mut dyn Write|
             -> String {
                while !pool.is_empty() {
                    let best = best_of(&pool);
                    if let Some(c) = pool.iter().find(|c| c.name == best).cloned() {
                        if !refuse_candidate(&c, refused, stdout) {
                            return best;
                        }
                    }
                    pool.retain(|c| c.name != best);
                }
                String::new()
            };

            let existing: Vec<Candidate> = candidates
                .iter()
                .filter(|c| file_exists(ctx, &c.name))
                .cloned()
                .collect();
            let mut chosen = String::new();
            let had_existing = !existing.is_empty();
            if had_existing {
                if posix_mode {
                    for c in &existing {
                        if !refuse_candidate(c, &mut refused_names, &mut io.stdout) {
                            chosen = c.name.clone();
                            break;
                        }
                    }
                } else {
                    chosen = best_safe_of(existing, &mut refused_names, &mut io.stdout);
                }
            }
            if chosen.is_empty() && !had_existing && o.get != 0 && !posix_mode {
                for c in &candidates {
                    if refuse_candidate(c, &mut refused_names, &mut io.stdout) {
                        continue;
                    }
                    let readonly = !output_file.is_empty() && output_file != c.name;
                    let Some(controlled) = vcs::controller(ctx, &c.name, readonly) else {
                        continue;
                    };
                    match version_get(
                        o,
                        ctx,
                        io,
                        patch_on_stdin,
                        &c.name,
                        &controlled,
                        false,
                        readonly,
                    ) {
                        Ok(true) => {
                            chosen = c.name.clone();
                            break;
                        }
                        Ok(false) => {}
                        Err(rc) => return Ok(rc),
                    }
                }
            }
            if chosen.is_empty() && creation && !candidates.is_empty() {
                let new_dirs = |n: &str| -> usize {
                    let Some(slash) = n.rfind(['/', '\\']) else {
                        return 0;
                    };
                    let mut missing = 0usize;
                    let mut accum = String::new();
                    let mut i = 0usize;
                    while i < slash {
                        let j = n[i..slash]
                            .find(['/', '\\'])
                            .map(|rel| i + rel)
                            .unwrap_or(slash);
                        if j == i {
                            i = j + 1;
                            continue;
                        }
                        if !accum.is_empty() {
                            accum.push('/');
                        }
                        accum.push_str(&n[i..j]);
                        if !file_exists(ctx, &accum) {
                            missing += 1;
                        }
                        i = j + 1;
                    }
                    missing
                };
                let min_missing = candidates
                    .iter()
                    .map(|c| new_dirs(&c.name))
                    .min()
                    .unwrap_or(0);
                let nearest: Vec<Candidate> = candidates
                    .into_iter()
                    .filter(|c| new_dirs(&c.name) == min_missing)
                    .collect();
                chosen = best_safe_of(nearest, &mut refused_names, &mut io.stdout);
            }
            if !chosen.is_empty() {
                target = chosen;
            }
        }

        let mut argv_missing = false;
        let n_hunks = group.hunks.len();
        if target.is_empty() {
            if !silent {
                let _ = writeln!(
                    io.stdout,
                    "can't find file to patch at input line {}",
                    group.first_hunk_line
                );
                if !matches!(group.format, PatchFormat::Normal | PatchFormat::Ed) {
                    let _ = writeln!(
                        io.stdout,
                        "{}",
                        if strip_specified {
                            "Perhaps you used the wrong -p or --strip option?"
                        } else {
                            "Perhaps you should have used the -p or --strip option?"
                        }
                    );
                }
                let _ = writeln!(io.stdout, "The text leading up to this was:");
                let _ = writeln!(io.stdout, "--------------------------");
                let end_li = group.first_hunk_li.min(raw_lines.len());
                for line in &raw_lines[group.lead_begin.min(end_li)..end_li] {
                    let _ = writeln!(io.stdout, "|{line}");
                }
                let _ = writeln!(io.stdout, "--------------------------");
            }
            let mut skip_group = false;
            if force || batch {
                if !silent {
                    let _ = writeln!(io.stdout, "No file to patch.  Skipping patch.");
                }
                skip_group = true;
            } else {
                while target.is_empty() && !skip_group {
                    let _ = write!(io.stdout, "File to patch: ");
                    let _ = io.stdout.flush();
                    if let Some(answer) = read_answer(io, patch_on_stdin) {
                        if !answer.is_empty() {
                            if file_exists(ctx, &answer) {
                                target = answer;
                                break;
                            }
                            let _ = writeln!(io.stderr, "{answer}: No such file or directory");
                        }
                    }
                    let _ = write!(io.stdout, "Skip this patch? [y] ");
                    let _ = io.stdout.flush();
                    let again = read_answer(io, patch_on_stdin);
                    if !again.is_some_and(|a| a.starts_with('n')) {
                        if !silent {
                            let _ = writeln!(io.stdout, "Skipping patch.");
                        }
                        skip_group = true;
                    }
                }
            }
            if skip_group {
                failed_total += n_hunks.max(1) as i64;
                if !silent && n_hunks > 0 {
                    let _ = writeln!(io.stdout, "{}", summary_text(n_hunks as i64, n_hunks, true));
                }
                continue;
            }
        }

        if target_from_argv && !creation && !file_exists(ctx, &target) {
            argv_missing = !dry_run;
        }

        let outname = if output_file.is_empty() {
            target.clone()
        } else {
            output_file.clone()
        };
        let target_path = fsutil::resolve(ctx, &target);
        let mut skip_rest = false;

        let is_link = fs::symlink_metadata(&target_path).is_ok_and(|m| m.file_type().is_symlink());
        if is_link && !o.follow_symlinks {
            let msg = tr!(
                ctx,
                "command.patch.error.not_regular",
                "File {file} is not a regular file -- refusing to patch",
                file = quoted(&target)
            );
            let _ = writeln!(io.stdout, "{msg}");
            skip_rest = true;
        }

        // -g: check the file out of RCS/SCCS when it is missing or
        // checked in read-only.
        if !skip_rest && o.get != 0 {
            let elsewhere = outname != target;
            let readonly = fs::metadata(&target_path)
                .ok()
                .map(|m| m.permissions().readonly());
            if readonly.is_none() || (!elsewhere && readonly == Some(true)) {
                if let Some(controlled) = vcs::controller(ctx, &target, elsewhere) {
                    let exists = readonly.is_some();
                    let mut usable = true;
                    if exists {
                        if !vcs::matches_default(ctx, &controlled, &target) {
                            let msg = tr!(
                                ctx,
                                "command.patch.warning.not_default_version",
                                "warning: Patching file {file}, which does not match default {system} version",
                                file = quoted(&target),
                                system = controlled.system
                            );
                            let _ = writeln!(io.stdout, "{msg}");
                            usable = false;
                        }
                        usable = usable && !dry_run;
                    }
                    if usable {
                        match version_get(
                            o,
                            ctx,
                            io,
                            patch_on_stdin,
                            &target,
                            &controlled,
                            exists,
                            elsewhere,
                        ) {
                            Ok(true) => argv_missing = false,
                            Ok(false) => {}
                            Err(rc) => return Ok(rc),
                        }
                    }
                }
            }
        }

        if !skip_rest
            && o.read_only != RoMode::Ignore
            && fs::metadata(&target_path).is_ok_and(|m| !m.is_dir() && m.permissions().readonly())
        {
            let msg = if o.read_only == RoMode::Warn {
                tr!(
                    ctx,
                    "command.patch.warning.read_only",
                    "File {file} is read-only; trying to patch anyway",
                    file = quoted(&target)
                )
            } else {
                skip_rest = true;
                tr!(
                    ctx,
                    "command.patch.error.read_only",
                    "File {file} is read-only; refusing to patch",
                    file = quoted(&target)
                )
            };
            let _ = writeln!(io.stdout, "{msg}");
        }

        let mut st = FileState {
            exists: file_exists(ctx, &target),
            ..Default::default()
        };
        if !skip_rest {
            if st.exists {
                let Some(raw) = read_file_raw(ctx, &target) else {
                    let _ = writeln!(io.stderr, "patch: cannot open file '{target}'");
                    return Ok(2);
                };
                let (lines, crlf) = split_lines(&raw, o.binary);
                st.input = lines;
                st.crlf = crlf;
            } else if !creation && !argv_missing {
                let _ = writeln!(
                    io.stderr,
                    "patch: cannot open file '{target}': No such file or directory"
                );
                return Ok(2);
            }
        }
        let old_mtime = stamp::modified(&target_path);
        let cant_reopen = |io: &mut Io| {
            let msg = tr!(
                ctx,
                "command.patch.error.reopen",
                "Can't reopen file {file} : No such file or directory",
                file = target
            );
            cli::fatal(io, &msg)
        };

        // GNU runs an ed script silently: no banner, no rejects.
        if group.format == PatchFormat::Ed {
            if skip_rest {
                failed_total += 1;
                continue;
            }
            if dry_run {
                continue;
            }
            if argv_missing {
                return Ok(cant_reopen(io));
            }
            let Ok(lines) = ed::apply(&st.input, &group.ed) else {
                let _ = writeln!(io.stdout, "?");
                let msg = tr!(ctx, "command.patch.error.ed_failed", "ed FAILED");
                return Ok(cli::fatal(io, &msg));
            };
            if make_backups && st.exists && output_file.is_empty() {
                let backup_name = compute_backup_name(&target);
                if !backup_file_to(ctx, &target, &backup_name) {
                    let _ = writeln!(
                        io.stderr,
                        "patch: cannot create backup file '{backup_name}'"
                    );
                    return Ok(2);
                }
            }
            let content = join_lines(&lines, st.crlf);
            if !output_file.is_empty() {
                combined_out.push_str(&content);
            } else if lines.is_empty() && remove_empty_flag {
                let _ = fs::remove_file(&target_path);
            } else {
                if is_link {
                    let _ = fs::remove_file(&target_path);
                }
                if !write_file_raw(ctx, &target, &content) {
                    let _ = writeln!(io.stderr, "patch: cannot write to file '{target}'");
                    return Ok(2);
                }
            }
            continue;
        }

        if !silent && !skip_rest {
            let from = if outname == target {
                String::new()
            } else {
                format!(" (read from {})", quoted(&target))
            };
            let _ = writeln!(
                io.stdout,
                "{}{}{from}",
                if dry_run {
                    "checking file "
                } else {
                    "patching file "
                },
                quoted(&outname)
            );
        }

        struct RejectRec {
            hunk: Hunk,
            out_offset: i64,
        }
        let mut rejects: Vec<RejectRec> = Vec::new();
        let mut failed = 0i64;
        let mut hunk_no = 0i64;
        let mut mismatch = false;
        let mut flipped = false;
        let mut dwim_decided = false;

        let attempt_locate = |st: &FileState, h: &Hunk| -> (Attempt, Vec<String>) {
            let pat = pattern_of(h);
            let mut prefix_context = 0i64;
            let mut suffix_context = 0i64;
            for l in &h.lines {
                if l.tag == ' ' {
                    prefix_context += 1;
                } else {
                    break;
                }
            }
            for l in h.lines.iter().rev() {
                if l.tag == ' ' {
                    suffix_context += 1;
                } else {
                    break;
                }
            }
            if h.exact_position {
                let where0 = h.old_start - 1;
                let mut ok =
                    where0 >= st.copy_ptr && where0 + (pat.len() as i64) <= st.input.len() as i64;
                if ok {
                    for (k, p) in pat.iter().enumerate() {
                        if st.input[where0 as usize + k].text != *p {
                            ok = false;
                            break;
                        }
                    }
                }
                return (
                    Attempt {
                        ok,
                        where0,
                        offset: 0,
                        fuzz: 0,
                        pf: 0,
                        sf: 0,
                    },
                    pat,
                );
            }
            let att = try_hunk(
                st,
                &pat,
                prefix_context,
                suffix_context,
                h.old_start,
                maxfuzz,
                ignore_ws,
            );
            (att, pat)
        };

        for stored_hunk in &group.hunks {
            hunk_no += 1;
            if skip_rest {
                failed += 1;
                failed_total += 1;
                rejects.push(RejectRec {
                    hunk: stored_hunk.clone(),
                    out_offset: st.out_offset,
                });
                continue;
            }
            let mut eff = if flipped {
                reversed_hunk(stored_hunk)
            } else {
                stored_hunk.clone()
            };
            let (mut att, mut pat) = attempt_locate(&st, &eff);

            if let Some(style) = o.merge {
                // Merging never tries the hunk reversed.
                if att.ok {
                    st.in_offset += att.offset;
                }
                if !att.ok || st.in_offset != 0 {
                    mismatch = true;
                }
                let same = |a: &str, b: &str| lines_match(a, b, ignore_ws);
                let request = merge::MergeRequest {
                    hunk: &eff,
                    number: hunk_no,
                    exact: att.ok.then(|| att.where0 + 1),
                    style,
                    verbose,
                    silent,
                    same: &same,
                };
                match merge::merge_hunk(&request, &mut st) {
                    Some(merged) => {
                        if !merged.report.is_empty() {
                            let _ = writeln!(io.stdout, "{}", merged.report);
                        }
                        conflicts |= merged.conflict;
                    }
                    None => {
                        let msg = tr!(
                            ctx,
                            "command.patch.error.misordered",
                            "misordered hunks! output would be garbled"
                        );
                        let _ = writeln!(io.stdout, "{msg}");
                        failed += 1;
                        failed_total += 1;
                        skip_rest = true;
                        rejects.push(RejectRec {
                            hunk: eff,
                            out_offset: st.out_offset,
                        });
                    }
                }
                continue;
            }

            if !att.ok && hunk_no == 1 && !dwim_decided && !force {
                dwim_decided = true;
                let (sw, _) = attempt_locate(&st, &reversed_hunk(&eff));
                if sw.ok {
                    let reversed_now = reverse != flipped;
                    let detected = format!(
                        "{} patch detected!",
                        if reversed_now {
                            "Unreversed"
                        } else {
                            "Reversed (or previously applied)"
                        }
                    );
                    if forward {
                        if !silent {
                            let _ = writeln!(io.stdout, "{detected}  Skipping patch.");
                        }
                        skip_rest = true;
                        failed += 1;
                        failed_total += 1;
                        rejects.push(RejectRec {
                            hunk: stored_hunk.clone(),
                            out_offset: st.out_offset,
                        });
                        continue;
                    }
                    let assume = if batch {
                        if !silent {
                            let _ = writeln!(
                                io.stdout,
                                "{detected}{}",
                                if reversed_now {
                                    "  Ignoring -R."
                                } else {
                                    "  Assuming -R."
                                }
                            );
                        }
                        true
                    } else {
                        let _ = write!(
                            io.stdout,
                            "{detected}{}",
                            if reversed_now {
                                "  Ignore -R? [n] "
                            } else {
                                "  Assume -R? [n] "
                            }
                        );
                        let _ = io.stdout.flush();
                        read_answer(io, patch_on_stdin).is_some_and(|a| a.starts_with('y'))
                    };
                    if assume {
                        flipped = !flipped;
                        eff = if flipped {
                            reversed_hunk(stored_hunk)
                        } else {
                            stored_hunk.clone()
                        };
                        let res = attempt_locate(&st, &eff);
                        att = res.0;
                        pat = res.1;
                    }
                }
            }

            if att.ok && o.debug & 1 != 0 && att.offset != 0 {
                let _ = writeln!(
                    io.stdout,
                    "Offset changing from {} to {}",
                    st.in_offset,
                    st.in_offset + att.offset
                );
            }
            // `-D` can still refuse a hunk that was located.
            let applied = att.ok
                && match &o.ifdef {
                    Some(name) => apply_ifdef(&mut st, &eff, att.where0.max(0), name).is_some(),
                    None => {
                        let where0 = att.where0.max(st.copy_ptr);
                        let window_start = where0 + att.pf;
                        let window_len = (pat.len() as i64) - att.pf - att.sf;
                        for i in st.copy_ptr..window_start {
                            st.out.push(st.input[i as usize].clone());
                        }
                        let mut win = 0i64;
                        let mut pidx = 0i64;
                        let pat_lines_total = pat.len() as i64;
                        let mut last_out: Option<usize> = None;
                        for pl in &eff.lines {
                            if pl.tag == ' ' {
                                if pidx < att.pf || pidx >= pat_lines_total - att.sf {
                                    pidx += 1;
                                    continue;
                                }
                                st.out.push(st.input[(window_start + win) as usize].clone());
                                last_out = Some(st.out.len() - 1);
                                pidx += 1;
                                win += 1;
                            } else if pl.tag == '-' {
                                pidx += 1;
                                win += 1;
                            } else {
                                st.out.push(TLine {
                                    text: pl.text.clone(),
                                    nl: true,
                                });
                                last_out = Some(st.out.len() - 1);
                            }
                        }
                        if let Some(idx) = last_out {
                            if eff.new_no_newline {
                                st.out[idx].nl = false;
                            }
                        }
                        st.copy_ptr = window_start + window_len;
                        true
                    }
                };

            if !applied {
                failed += 1;
                failed_total += 1;
                if !silent {
                    let at = eff.old_start + st.out_offset;
                    let endings = if o.binary && line_endings_differ(&st.input, &pat, at) {
                        " (different line endings)"
                    } else {
                        ""
                    };
                    let _ = writeln!(io.stdout, "Hunk #{hunk_no} FAILED at {at}{endings}.");
                }
                rejects.push(RejectRec {
                    hunk: eff,
                    out_offset: st.out_offset,
                });
                continue;
            }

            let out_before = st.out_offset;
            st.in_offset += att.offset;
            st.out_offset += eff.new_count - eff.old_count;
            if att.fuzz > 0 || st.in_offset != 0 {
                mismatch = true;
            }
            if !silent && (verbose || att.fuzz > 0 || st.in_offset != 0) {
                let mut msg = format!(
                    "Hunk #{hunk_no} succeeded at {}",
                    att.where0 + 1 + out_before
                );
                if att.fuzz > 0 {
                    msg.push_str(&format!(" with fuzz {}", att.fuzz));
                }
                if st.in_offset != 0 {
                    msg.push_str(&format!(
                        " (offset {} {})",
                        st.in_offset,
                        plural_lines(st.in_offset)
                    ));
                }
                let _ = writeln!(io.stdout, "{msg}.");
            }
        }

        if !skip_rest {
            let input = std::mem::take(&mut st.input);
            if st.copy_ptr < input.len() as i64 {
                let _ = copy_till(&mut st, &input, input.len() as i64);
            }
            st.input = input;
            if argv_missing {
                return Ok(cant_reopen(io));
            }
        }

        let (old_raw, new_raw) = if flipped {
            (&group.new_header_raw, &group.old_header_raw)
        } else {
            (&group.old_header_raw, &group.new_header_raw)
        };
        let reject_format = o.reject_format.unwrap_or(match group.format {
            PatchFormat::Unified => DiffType::Unified,
            _ => DiffType::Context,
        });
        let render_rejects = || -> String {
            let mut content = String::new();
            let header = |raw: &str| -> String {
                if raw.is_empty() {
                    "/dev/null".to_string()
                } else {
                    raw.to_string()
                }
            };
            for (idx, rec) in rejects.iter().enumerate() {
                if idx == 0 {
                    if !group.index_name.is_empty() {
                        content.push_str(&format!("Index: {}\n", group.index_name));
                    }
                    let (a, b) = if reject_format == DiffType::Unified {
                        ("---", "+++")
                    } else {
                        ("***", "---")
                    };
                    content.push_str(&format!("{a} {}\n", header(old_raw)));
                    content.push_str(&format!("{b} {}\n", header(new_raw)));
                }
                if reject_format == DiffType::Unified {
                    unified_reject(&mut content, &rec.hunk, rec.out_offset);
                } else {
                    context_reject(&mut content, &rec.hunk, rec.out_offset, group.format);
                }
            }
            content
        };

        let rej_path = if !reject_file_opt.is_empty() {
            reject_file_opt.clone()
        } else {
            format!("{outname}.rej")
        };
        if !rejects.is_empty() {
            let write_rej = !dry_run && reject_file_opt != "-";
            if write_rej {
                let content = render_rejects();
                if !reject_file_opt.is_empty() {
                    reject_out.push_str(&content);
                } else {
                    let append = rej_files_created.contains(&rej_path);
                    let ok = if append {
                        append_file_raw(ctx, &rej_path, &content)
                    } else {
                        write_file_raw(ctx, &rej_path, &content)
                    };
                    if !ok {
                        let _ =
                            writeln!(io.stderr, "patch: cannot create reject file '{rej_path}'");
                        return Ok(2);
                    }
                    rej_files_created.insert(rej_path.clone());
                }
            }
            if !silent {
                let _ = writeln!(
                    io.stdout,
                    "{}{}",
                    summary_text(failed, n_hunks, skip_rest),
                    if write_rej {
                        format!(" -- saving rejects to file {}", quoted(&rej_path))
                    } else {
                        String::new()
                    }
                );
            }
        }

        if skip_rest {
            continue;
        }

        let backup = make_backups || (backup_if_mismatch && (mismatch || failed > 0));
        if backup && !dry_run && st.exists && !creation && output_file.is_empty() {
            let backup_name = compute_backup_name(&target);
            if !backup_file_to(ctx, &target, &backup_name) {
                let _ = writeln!(
                    io.stderr,
                    "patch: cannot create backup file '{backup_name}'"
                );
                return Ok(2);
            }
        }

        let content = join_lines(&st.out, st.crlf);
        let mut removed = false;
        if !output_file.is_empty() {
            combined_out.push_str(&content);
        } else if !dry_run {
            let empty_out = st.out.is_empty();
            if empty_out && (remove_empty_output || deletion) {
                removed = true;
                if st.exists {
                    let _ = fs::remove_file(&target_path);
                    if verbose && !silent {
                        let _ = writeln!(io.stdout, "patch: removed empty file '{target}'");
                    }
                }
            } else {
                // --follow-symlinks replaces the link with a file.
                if is_link {
                    let _ = fs::remove_file(&target_path);
                }
                if !write_file_raw(ctx, &target, &content) {
                    let _ = writeln!(io.stderr, "patch: cannot write to file '{target}'");
                    return Ok(2);
                }
            }
        }

        // -T / -Z: give the result the patch's "new" timestamp, but only
        // when the file was the one the patch was made from.
        if (o.set_time || o.set_utc) && !dry_run && !removed && failed < n_hunks as i64 {
            if let Some(new_time) = stamp::header_time(new_raw, o.set_utc) {
                let old_time = stamp::header_time(old_raw, o.set_utc);
                if !force && st.exists && !creation && old_time.is_some() && old_time != old_mtime {
                    let msg = tr!(
                        ctx,
                        "command.patch.warning.time_mismatch",
                        "Not setting time of file {file} (time mismatch)",
                        file = quoted(&outname)
                    );
                    let _ = writeln!(io.stdout, "{msg}");
                } else if !force && (mismatch || failed > 0) {
                    let msg = tr!(
                        ctx,
                        "command.patch.warning.contents_mismatch",
                        "Not setting time of file {file} (contents mismatch)",
                        file = quoted(&outname)
                    );
                    let _ = writeln!(io.stdout, "{msg}");
                } else if output_file.is_empty() {
                    set_times(ctx, &target, new_time);
                } else {
                    output_time = Some(new_time);
                }
            }
        }
    }

    if !output_file.is_empty() && !dry_run {
        if output_file == "-" {
            stdout_content.extend_from_slice(combined_out.as_bytes());
        } else if !write_file_raw(ctx, &output_file, &combined_out) {
            let _ = writeln!(io.stderr, "patch: cannot write to file '{output_file}'");
            return Ok(2);
        } else if let Some(time) = output_time {
            set_times(ctx, &output_file, time);
        }
    }
    if !reject_out.is_empty()
        && !reject_file_opt.is_empty()
        && reject_file_opt != "-"
        && !dry_run
        && !write_file_raw(ctx, &reject_file_opt, &reject_out)
    {
        let _ = writeln!(
            io.stderr,
            "patch: cannot create reject file '{reject_file_opt}'"
        );
        return Ok(2);
    }

    Ok(if failed_total > 0 || conflicts { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_in(sc: &ScratchCtx, args: &[&str], stdin: &str) -> (u32, String, String) {
        let mut io = MemIo::new(stdin);
        let ctx = sc.ctx();
        let argv: Vec<OsString> = args.iter().map(Into::into).collect();
        let r = patch_cmd(&argv, &mut io.split(), &ctx).unwrap();
        (r, io.out(), io.err())
    }

    #[test]
    fn unified_patch_applies_and_creates_backup_on_offset() {
        let sc = ScratchCtx::new("patch-unified");
        std::fs::write(sc.path("a.txt"), "zero\none\ntwo\nthree\n").unwrap();
        let diff = "--- a/a.txt\n+++ b/a.txt\n@@ -1,3 +1,3 @@\n one\n-two\n+TWO\n three\n";
        let (rc, out, err) = run_in(&sc, &["-p1"], diff);
        assert_eq!(rc, 0, "stderr: {err}");
        assert!(out.contains("patching file a.txt"));
        assert!(out.contains("succeeded at 2 (offset 1 line)"));
        assert_eq!(
            std::fs::read_to_string(sc.path("a.txt")).unwrap(),
            "zero\none\nTWO\nthree\n"
        );
        assert_eq!(
            std::fs::read_to_string(sc.path("a.txt.orig")).unwrap(),
            "zero\none\ntwo\nthree\n"
        );
    }

    #[test]
    fn context_and_normal_diffs_work() {
        let sc = ScratchCtx::new("patch-ctx-norm");
        std::fs::write(sc.path("f.txt"), "alpha\nbeta\ngamma\n").unwrap();
        let ctx_diff = "*** f.txt\n--- f.txt\n***************\n*** 1,3 ****\n  alpha\n! beta\n  gamma\n--- 1,3 ----\n  alpha\n! BETA\n  gamma\n";
        let (rc, _, err) = run_in(&sc, &[], ctx_diff);
        assert_eq!(rc, 0, "stderr: {err}");
        assert_eq!(
            std::fs::read_to_string(sc.path("f.txt")).unwrap(),
            "alpha\nBETA\ngamma\n"
        );

        let norm_diff = "2c2\n< BETA\n---\n> beta2\n";
        let (rc2, _, err2) = run_in(&sc, &["f.txt"], norm_diff);
        assert_eq!(rc2, 0, "stderr: {err2}");
        assert_eq!(
            std::fs::read_to_string(sc.path("f.txt")).unwrap(),
            "alpha\nbeta2\ngamma\n"
        );
    }

    #[test]
    fn reverse_and_reject_handling() {
        let sc = ScratchCtx::new("patch-reject");
        std::fs::write(sc.path("r.txt"), "a\nb\nc\n").unwrap();
        let bad = "--- r.txt\n+++ r.txt\n@@ -1,3 +1,3 @@\n a\n-NOPE\n+x\n c\n";
        let (rc, out, _) = run_in(&sc, &[], bad);
        assert_eq!(rc, 1);
        assert!(out.contains("1 out of 1 hunk FAILED -- saving rejects to file r.txt.rej"));
        assert!(std::fs::read_to_string(sc.path("r.txt.rej"))
            .unwrap()
            .contains("-NOPE"));
    }

    #[test]
    fn dangerous_header_name_ignored() {
        let sc = ScratchCtx::new("patch-danger");
        let diff = "--- /dev/null\n+++ ../escape.txt\n@@ -0,0 +1 @@\n+hi\n";
        let (rc, out, _) = run_in(&sc, &["-p0", "-f"], diff);
        assert_eq!(rc, 1);
        assert!(out.contains("Ignoring potentially dangerous file name ../escape.txt"));
    }

    fn put(sc: &ScratchCtx, name: &str, text: &str) {
        std::fs::write(sc.path(name), text).unwrap();
    }

    fn get(sc: &ScratchCtx, name: &str) -> String {
        std::fs::read_to_string(sc.path(name)).unwrap()
    }

    const ONE_LINE: &str = "--- f\n+++ f\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";

    #[test]
    fn command_line_follows_getopt_long() {
        let sc = ScratchCtx::new("patch-cli");
        for (args, message) in [
            (&["-q"][..], "patch: invalid option -- 'q'\n"),
            (&["--nope"][..], "patch: unrecognized option '--nope'\n"),
            (
                &["--ver"][..],
                "patch: option '--ver' is ambiguous; possibilities: '--version' '--version-control' '--verbose'\n",
            ),
            (&["a", "b", "c"][..], "patch: c: extra operand\n"),
        ] {
            let (rc, _, err) = run_in(&sc, args, "");
            assert_eq!(rc, 2, "{args:?}");
            assert_eq!(
                err,
                format!("{message}patch: Try 'patch --help' for more information.\n")
            );
        }
        for (args, message) in [
            (
                &["-g", "abc"][..],
                "patch: **** get option value abc is not a number\n",
            ),
            (
                &["-xz"][..],
                "patch: **** debugging option z is not a number\n",
            ),
            (&["-B", ""][..], "patch: **** backup prefix is empty\n"),
        ] {
            let (rc, _, err) = run_in(&sc, args, "");
            assert_eq!((rc, err.as_str()), (2, message), "{args:?}");
        }
        let (rc, out, _) = run_in(&sc, &["-v"], "");
        assert_eq!(rc, 0);
        assert!(out.starts_with("GNU patch 2.7.6\nCopyright (C) 2003, 2009-2012"));
        assert!(out.ends_with("Written by Larry Wall and Paul Eggert\n"));
        let (rc, out, _) = run_in(&sc, &["--help"], "");
        assert_eq!(rc, 0);
        assert!(
            out.starts_with("Usage: patch [OPTION]... [ORIGFILE [PATCHFILE]]\n\nInput options:\n")
        );
        assert!(out.ends_with("Report bugs to <bug-patch@gnu.org>.\n"));
    }

    #[test]
    fn obsolete_b_suffix_form_and_prefix_options() {
        let sc = ScratchCtx::new("patch-b-compat");
        put(&sc, "f", "a\nb\nc\n");
        put(&sc, "p.diff", ONE_LINE);
        let (rc, out, err) = run_in(&sc, &["-b", ".bak", "f", "p.diff"], "");
        assert_eq!(rc, 0, "stderr: {err}");
        assert_eq!(
            out,
            "warning: the '-b .bak' option is obsolete; use '-b -z .bak' instead\npatching file f\n"
        );
        assert_eq!(get(&sc, "f.bak"), "a\nb\nc\n");

        put(&sc, "f", "a\nb\nc\n");
        let (rc, _, err) = run_in(&sc, &["-b", "-B", "old/", "-Y", "x-", "-i", "p.diff"], "");
        assert_eq!(rc, 0, "stderr: {err}");
        assert_eq!(get(&sc, "old/x-f"), "a\nb\nc\n");
    }

    #[test]
    fn merge_writes_conflict_markers() {
        let sc = ScratchCtx::new("patch-merge");
        let input = "1\n2\n3\nX\n5\n6\n7\n8\n";
        let diff = "--- m\n+++ m\n@@ -1,7 +1,7 @@\n 1\n 2\n 3\n-4\n+FOUR\n 5\n 6\n 7\n";
        put(&sc, "m", input);
        let (rc, out, err) = run_in(&sc, &["--merge", "-o", "-", "m"], diff);
        assert_eq!(rc, 1);
        assert_eq!(
            out,
            "1\n2\n3\n<<<<<<<\nX\n=======\nFOUR\n>>>>>>>\n5\n6\n7\n8\n"
        );
        assert_eq!(
            err,
            "patching file - (read from m)\nHunk #1 NOT MERGED at 4-8.\n"
        );

        let (rc, out, _) = run_in(&sc, &["--merge=diff3", "-o", "-", "m"], diff);
        assert_eq!(rc, 1);
        assert_eq!(
            out,
            "1\n2\n3\n<<<<<<<\nX\n|||||||\n4\n=======\nFOUR\n>>>>>>>\n5\n6\n7\n8\n"
        );

        put(&sc, "m", "1\ntwo\n3\n");
        let applied = "--- m\n+++ m\n@@ -1,3 +1,3 @@\n 1\n-2\n+two\n 3\n";
        let (rc, out, _) = run_in(&sc, &["-m", "m"], applied);
        assert_eq!(rc, 0);
        assert_eq!(out, "patching file m\nHunk #1 already applied at 2.\n");
        assert_eq!(get(&sc, "m"), "1\ntwo\n3\n");
    }

    #[test]
    fn ifdef_keeps_both_versions() {
        let sc = ScratchCtx::new("patch-ifdef");
        put(&sc, "i", "a\nb\nc\nd\ne\nf\ng\n");
        let diff = "*** i\n--- i\n***************\n*** 1,4 ****\n  a\n! b\n! c\n  d\n--- 1,3 ----\n  a\n! BC\n  d\n";
        let (rc, out, _) = run_in(&sc, &["-D", "FOO", "-o", "-", "i"], diff);
        assert_eq!(rc, 0);
        assert_eq!(out, "a\n#ifndef FOO\nb\nc\n#else\nBC\n#endif\nd\ne\nf\ng\n");
    }

    #[test]
    fn reject_format_converts_both_ways() {
        let sc = ScratchCtx::new("patch-reject-format");
        put(&sc, "rj", "a\nb\nc\n");
        let unified = "--- rj\n+++ rj\n@@ -1,3 +1,4 @@ func\n a\n-zz\n+B\n+C\n c\n";
        let context = "*** rj\n--- rj\n*************** func\n*** 1,3 ****\n  a\n! zz\n  c\n--- 1,4 ----\n  a\n! B\n! C\n  c\n";
        let (rc, _, _) = run_in(&sc, &["--reject-format=context"], unified);
        assert_eq!(rc, 1);
        assert_eq!(get(&sc, "rj.rej"), context);
        let (rc, _, _) = run_in(&sc, &["--reject-format=unified"], context);
        assert_eq!(rc, 1);
        assert_eq!(get(&sc, "rj.rej"), unified);
        let (rc, _, _) = run_in(&sc, &["rj"], "2c2\n< zz\n---\n> B\n");
        assert_eq!(rc, 1);
        assert_eq!(
            get(&sc, "rj.rej"),
            "*** /dev/null\n--- /dev/null\n***************\n*** 2\n- zz\n--- 2 -----\n+ B\n"
        );
    }

    #[test]
    fn ed_scripts_apply_silently() {
        let sc = ScratchCtx::new("patch-ed");
        let before = "one\ntwo\nthree\nfour\nfive\n";
        let after = "one\nTWO\nthree\nfive\nsix\n.\n";
        let script = "5a\nsix\n..\n.\ns/.//\n4d\n2c\nTWO\n.\n";
        for args in [&["e"][..], &["-e", "e"][..], &["-R", "e"][..]] {
            put(&sc, "e", before);
            let (rc, out, err) = run_in(&sc, args, script);
            assert_eq!((rc, out.as_str()), (0, ""), "{args:?} {err}");
            assert_eq!(get(&sc, "e"), after);
        }
        put(&sc, "e", before);
        let (rc, out, err) = run_in(&sc, &["-e", "e"], "99d\n");
        assert_eq!(rc, 2);
        assert_eq!(
            (out.as_str(), err.as_str()),
            ("?\n", "patch: **** ed FAILED\n")
        );
        assert_eq!(get(&sc, "e"), before);
        // Without ORIGFILE an ed script is not recognized.
        let (rc, _, err) = run_in(&sc, &[], script);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "patch: **** Only garbage was found in the patch input.\n"
        );
    }

    #[test]
    fn binary_mode_compares_carriage_returns() {
        let sc = ScratchCtx::new("patch-binary");
        let crlf_diff = "--- w\r\n+++ w\r\n@@ -1,3 +1,3 @@\r\n a\r\n-b\r\n+B\r\n c\r\n";
        put(&sc, "w", "a\r\nb\r\nc\r\n");
        let (rc, _, err) = run_in(&sc, &["--binary", "w"], crlf_diff);
        assert_eq!(rc, 0, "stderr: {err}");
        assert_eq!(get(&sc, "w"), "a\r\nB\r\nc\r\n");
        put(&sc, "w", "a\nb\nc\n");
        let (rc, out, _) = run_in(&sc, &["--binary", "w"], crlf_diff);
        assert_eq!(rc, 1);
        assert!(
            out.contains("Hunk #1 FAILED at 1 (different line endings)."),
            "{out}"
        );
    }

    #[test]
    fn set_utc_stamps_matching_files_only() {
        let sc = ScratchCtx::new("patch-times");
        let diff = "--- t\t2020-01-01 00:00:00.000000000 +0000\n+++ t\t2021-06-07 08:09:10.000000000 +0200\n@@ -1,2 +1,2 @@\n a\n-b\n+B\n";
        put(&sc, "t", "a\nb\n");
        let (rc, out, _) = run_in(&sc, &["-Z", "t"], diff);
        assert_eq!(rc, 0);
        assert!(
            out.contains("Not setting time of file t (time mismatch)"),
            "{out}"
        );
        put(&sc, "t", "a\nb\n");
        let (rc, _, _) = run_in(&sc, &["-f", "-T", "t"], diff);
        assert_eq!(rc, 0);
        let modified = std::fs::metadata(sc.path("t")).unwrap().modified().unwrap();
        assert_eq!(
            modified
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
            1_623_046_150
        );
    }

    #[test]
    fn get_looks_for_a_version_control_master() {
        let sc = ScratchCtx::new("patch-get");
        std::fs::create_dir(sc.path("RCS")).unwrap();
        put(&sc, "RCS/v.c,v", "");
        let diff = "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n";
        let (rc, _, err) = run_in(&sc, &["-g1", "--dry-run", "v.c"], diff);
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "patch: **** can't do dry run on nonexistent version-controlled file v.c; invoke 'co -l v.c' and try again\n"
        );
        // No PATH, so there is no `co` to run.
        let (rc, _, err) = run_in(&sc, &["-g1", "v.c"], diff);
        assert_eq!(rc, 2);
        assert!(err.contains("Can't get file v.c from RCS"), "{err}");
    }

    #[test]
    fn directory_output_debug_and_read_only() {
        let sc = ScratchCtx::new("patch-dir");
        std::fs::create_dir(sc.path("sub")).unwrap();
        put(&sc, "sub/f", "z\na\nb\nc\n");
        put(&sc, "sub/p.diff", ONE_LINE);
        let (rc, out, err) = run_in(
            &sc,
            &["-d", "sub", "-i", "p.diff", "-x1", "-o", "new file"],
            "",
        );
        assert_eq!(rc, 0, "stderr: {err}");
        assert_eq!(
            out,
            "patching file 'new file' (read from f)\nOffset changing from 0 to 1\nHunk #1 succeeded at 2 (offset 1 line).\n"
        );
        assert_eq!(get(&sc, "sub/new file"), "z\na\nB\nc\n");
        let (rc, _, err) = run_in(&sc, &["-d", "nodir"], "");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "patch: **** Can't change to directory nodir : No such file or directory\n"
        );
    }
}
