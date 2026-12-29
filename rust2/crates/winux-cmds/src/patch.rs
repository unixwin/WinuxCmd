//! GNU `patch` 2.7.6 engine semantics (`#1488`).
//!
//! Ported from `src/commands/patch.cpp` with explicit `Io` / `Ctx`
//! (no process globals, `std`-only, zero third-party dependencies).
//! Supports unified, context, and normal (ed-style) diffs, `-p`/`--strip`,
//! `-F`/`--fuzz`, `-R`/`-N`/`-f`/`-t`/`-l`/`-b`/`-o`/`-r`/`-d`/`-V`,
//! `--quoting-style`, `--read-only`, `--remove-empty-files`, `--dry-run`,
//! `--posix`, header safety enclave filtering, DWIM reversed-patch
//! detection, and reject file generation.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};

use winux_core::{i18n, tr, try_help, usage_error_in, CmdResult, Ctx, Io, TryHelpFamily};

use crate::argopt::{self, OptSpec};
use crate::fsutil;

const DEFAULT_FUZZ: i64 = 2;

const fn opt(short: Option<char>, long: &'static str, takes_value: bool) -> OptSpec {
    OptSpec {
        short,
        long,
        takes_value,
    }
}

const OPTS: &[OptSpec] = &[
    opt(Some('p'), "strip", true),
    opt(Some('i'), "input", true),
    opt(Some('z'), "suffix", true),
    opt(Some('R'), "reverse", false),
    opt(Some('N'), "forward", false),
    opt(Some('b'), "backup", false),
    opt(None, "dry-run", false),
    opt(Some('d'), "directory", true),
    opt(Some('D'), "ifdef", true),
    opt(Some('E'), "remove-empty-files", false),
    opt(Some('f'), "force", false),
    opt(Some('F'), "fuzz", true),
    opt(Some('o'), "output", true),
    opt(None, "backup-if-mismatch", false),
    opt(None, "no-backup-if-mismatch", false),
    opt(Some('r'), "reject-file", true),
    opt(None, "reject-format", true),
    opt(Some('s'), "silent", false),
    // GNU patch 2.7.6 has no -q short option: only --quiet/--silent and -s.
    opt(None, "quiet", false),
    opt(Some('t'), "batch", false),
    opt(Some('T'), "set-time", false),
    opt(Some('Z'), "set-utc", false),
    opt(Some('u'), "unified", false),
    opt(Some('l'), "ignore-whitespace", false),
    opt(Some('c'), "context", false),
    opt(Some('n'), "normal", false),
    opt(Some('e'), "ed", false),
    opt(Some('V'), "version-control", true),
    opt(Some('B'), "prefix", true),
    opt(Some('Y'), "basename-prefix", true),
    opt(None, "quoting-style", true),
    opt(Some('g'), "get", true),
    opt(None, "read-only", true),
    // -v is --version, not --verbose, in GNU patch 2.7.6.
    opt(Some('v'), "version", false),
    opt(None, "verbose", false),
    opt(None, "binary", false),
    opt(None, "posix", false),
    opt(Some('m'), "merge", false),
    opt(None, "follow-symlinks", false),
    // Undocumented -x NUM: raise the debugging level (GNU patch prints the
    // offset change it settled on when the level is positive).
    opt(Some('x'), "debug", true),
    opt(None, "strip-trailing-slashes", false),
];

const HELP: &str = r#"Usage: patch [OPTION]... [ORIGFILE [PATCHFILE]]

Input options:

  -p NUM  --strip=NUM  Strip NUM leading components from file names.
  -F LINES  --fuzz LINES  Set the fuzz factor to LINES for inexact matching.
  -l  --ignore-whitespace  Ignore white space changes between patch and input.

  -c  --context  Interpret the patch as a context difference.
  -e  --ed  Interpret the patch as an ed script.
  -n  --normal  Interpret the patch as a normal difference.
  -u  --unified  Interpret the patch as a unified difference.

  -N  --forward  Ignore patches that appear to be reversed or already applied.
  -R  --reverse  Assume patches were created with old and new files swapped.

  -i PATCHFILE  --input=PATCHFILE  Read patch from PATCHFILE instead of stdin.

Output options:

  -o FILE  --output=FILE  Output patched files to FILE.
  -r FILE  --reject-file=FILE  Output rejects to FILE.

  -D NAME  --ifdef=NAME  Make merged if-then-else output using NAME.
  --merge  Merge using conflict markers instead of creating reject files.
  -E  --remove-empty-files  Remove output files that are empty after patching.

  -Z  --set-utc  Set times of patched files, assuming diff uses UTC (GMT).
  -T  --set-time  Likewise, assuming local time.

  --quoting-style=WORD   output file names using quoting style WORD.
    Valid WORDs are: literal, shell, shell-always, c, escape.
    Default is taken from QUOTING_STYLE env variable, or 'shell' if unset.

Backup and version control options:

  -b  --backup  Back up the original contents of each file.
  --backup-if-mismatch  Back up if the patch does not match exactly.
  --no-backup-if-mismatch  Back up mismatches only if otherwise requested.

  -V STYLE  --version-control=STYLE  Use STYLE version control.
	STYLE is either 'simple', 'numbered', or 'existing'.
  -B PREFIX  --prefix=PREFIX  Prepend PREFIX to backup file names.
  -Y PREFIX  --basename-prefix=PREFIX  Prepend PREFIX to backup file basenames.
  -z SUFFIX  --suffix=SUFFIX  Append SUFFIX to backup file names.

  -g NUM  --get=NUM  Get files from RCS etc. if positive; ask if negative.

Miscellaneous options:

  -t  --batch  Ask no questions; skip bad-Prereq patches; assume reversed.
  -f  --force  Like -t, but ignore bad-Prereq patches, and assume unreversed.
  -s  --quiet  --silent  Work silently unless an error occurs.
  --verbose  Output extra information about the work being done.
  --dry-run  Do not actually change any files; just print what would happen.
  --posix  Conform to the POSIX standard.

  -d DIR  --directory=DIR  Change the working directory to DIR first.
  --reject-format=FORMAT  Create 'context' or 'unified' rejects.
  --binary  Read and write data in binary mode.
  --read-only=BEHAVIOR  How to handle read-only input files: 'ignore' that they
                        are read-only, 'warn' (default), or 'fail'.

  -v  --version  Output version info.
  --help  Output this help.

Report bugs to <bug-patch@gnu.org>.
"#;

/// GNU patch 2.7.6 --version text. GNU patch is neither coreutils nor
/// diffutils, so the shared version helpers cannot produce this banner.
const VERSION_TEXT: &str = "\
GNU patch 2.7.6
Copyright (C) 2003, 2009-2012 Free Software Foundation, Inc.
Copyright (C) 1988 Larry Wall

License GPLv3+: GNU GPL version 3 or later <http://gnu.org/licenses/gpl.html>.
This is free software: you are free to change and redistribute it.
There is NO WARRANTY, to the extent permitted by law.

Written by Larry Wall and Paul Eggert
";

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
}

#[derive(Clone, Debug)]
struct FilePatch {
    old_name: String,
    new_name: String,
    hunks: Vec<Hunk>,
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
    // GNU pch.c:1661-1663: "do append rather than insert" -- a zero-length
    // side is anchored *after* the header line, so `@@ -5,0 +6,1 @@`
    // appends after line 5.  Without this bump the splice window opens one
    // line early for every insertion hunk.
    if hunk.old_count == 0 {
        hunk.old_start += 1;
    }
    if hunk.new_count == 0 {
        hunk.new_start += 1;
    }
    true
}

fn split_lines(raw: &str) -> (Vec<TLine>, bool) {
    split_lines_mode(raw, false)
}

/// `keep_cr` is --binary: GNU reads the file verbatim, so a CRLF input no
/// longer matches LF patch lines and the hunk fails with "different line
/// endings" instead of being silently accepted.
fn split_lines_mode(raw: &str, keep_cr: bool) -> (Vec<TLine>, bool) {
    let mut lines = Vec::new();
    let crlf = raw.contains("\r\n");
    let mut start = 0usize;
    while start < raw.len() {
        match raw[start..].find('\n') {
            None => {
                let mut text = raw[start..].to_string();
                if !keep_cr && text.ends_with('\r') {
                    text.pop();
                }
                lines.push(TLine { text, nl: false });
                break;
            }
            Some(rel_nl) => {
                let nl = start + rel_nl;
                let mut text = raw[start..nl].to_string();
                if !keep_cr && text.ends_with('\r') {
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

// GNU patch.c:print_unidiff_range: a zero-length range is printed as
// `start-1,0` (the line *before* the insertion point), a one-line range as
// the bare start, and anything longer as `start,count`.  Reject headers go
// through here (abort_hunk_unified), so an insertion hunk's empty old side
// must render as e.g. `@@ -3,0 +6 @@`, not `@@ -4,0 +6 @@`.
fn range_str(start: i64, count: i64) -> String {
    match count {
        0 => format!("{},0", start - 1),
        1 => start.to_string(),
        _ => format!("{start},{count}"),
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
    line.len() >= 7 && line.bytes().all(|b| b == b'*')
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

fn parse_context_hunk(lines: &[String], sep: usize, cur: &mut FilePatch) -> usize {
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
                old_seq.push(sl);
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
                new_seq.push(sl);
                i += 1;
            }
        }
    }
    if !have_old_range && !have_new_range {
        return sep + 1;
    }
    let mut h = convert_context_hunk(of, ol, &old_seq, nf, &new_seq, old_nn, new_nn);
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

fn quotearg_simple(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    // GNU patch uses shell quoting here. '#' and '~' only need quoting
    // initially, and braces only when they stand alone.
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"_@%+:,./-]".contains(&b);
    if s.bytes().enumerate().all(|(i, b)| {
        plain(b)
            || !b.is_ascii()
            || (i != 0 && matches!(b, b'#' | b'~'))
            || (s.len() > 1 && matches!(b, b'{' | b'}'))
    }) {
        return s.to_string();
    }
    // Prefer double quotes for an apostrophe when no other shell
    // metacharacters would need escaping inside them.
    if s.contains('\'') && s.bytes().all(|b| plain(b) || matches!(b, b' ' | b'\'')) {
        return format!("\"{s}\"");
    }
    let mut out = String::from("'");
    for c in s.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

// GNU patch reads these option arguments as a signed C int. Strip and fuzz
// additionally reject negative values, but -g and -x accept both signs.
fn numeric_string(io: &mut Io, ctx: &Ctx, s: &str, key: &str) -> Option<i64> {
    use std::num::IntErrorKind::{NegOverflow, PosOverflow};
    let argtype = match key {
        "get" => "get option value",
        "debug" => "debugging option",
        "strip" => "strip count",
        "fuzz" => "fuzz factor",
        _ => unreachable!(),
    };
    match s.parse::<i32>() {
        Ok(n) if n < 0 && matches!(key, "strip" | "fuzz") => {
            let _ = writeln!(
                io.stderr,
                "patch: **** {argtype} {} is negative",
                quotearg_simple(s)
            );
        }
        Ok(n) => return Some(i64::from(n)),
        Err(e) if matches!(e.kind(), PosOverflow | NegOverflow) => {
            let _ = writeln!(
                io.stderr,
                "patch: **** {argtype} {} is too large",
                quotearg_simple(s)
            );
        }
        Err(_) => {
            let value = quotearg_simple(s);
            let message = match key {
                "debug" => tr!(
                    ctx,
                    "command.patch.error.debug_option_not_number",
                    "patch: **** debugging option {value} is not a number",
                    value = value
                ),
                "get" => tr!(
                    ctx,
                    "command.patch.error.get_option_not_number",
                    "patch: **** get option value {value} is not a number",
                    value = value
                ),
                _ => format!("patch: **** {argtype} {value} is not a number"),
            };
            let _ = writeln!(io.stderr, "{message}");
        }
    }
    None
}

/// Does this patch input look like an ed script? GNU patch autodetects one
/// when the first non-empty line starts with an address followed by an ed
/// command, and only when an ORIGFILE operand names the file to edit.
fn ed_looks_like_script(content: &str) -> bool {
    for line in content.lines() {
        // A normal diff also starts with "2c2", so its own markers rule the
        // input out before the first-line test.
        if line.starts_with("< ") || line.starts_with("> ") || line == "---" {
            return false;
        }
    }
    for line in content.lines() {
        let t = line.trim_end();
        if t.is_empty() {
            continue;
        }
        let mut saw_cmd = false;
        for c in t.chars() {
            match c {
                '0'..='9' | '.' | '$' | ',' | ';' | '+' | '-' => {}
                'a' | 'c' | 'd' | 'i' | 's' => {
                    saw_cmd = true;
                    break;
                }
                _ => return false,
            }
        }
        return saw_cmd;
    }
    false
}

/// Parse a unified-diff header timestamp ("2020-01-01 00:00:00 +0000") into
/// seconds since the epoch (UTC), for -Z/-T's "time mismatch" decision.
fn header_epoch(raw: &str) -> Option<i64> {
    let ts = raw.split('\t').nth(1)?.trim();
    if ts.len() < 19 {
        return None;
    }
    let y: i64 = ts.get(0..4)?.parse().ok()?;
    let mo: i64 = ts.get(5..7)?.parse().ok()?;
    let d: i64 = ts.get(8..10)?.parse().ok()?;
    let h: i64 = ts.get(11..13)?.parse().ok()?;
    let mi: i64 = ts.get(14..16)?.parse().ok()?;
    let s: i64 = ts.get(17..19)?.parse().ok()?;
    // Days from civil, Howard Hinnant's algorithm.
    let y2 = y - i64::from(mo <= 2);
    let era = if y2 >= 0 { y2 } else { y2 - 399 } / 400;
    let yoe = y2 - era * 400;
    let mp = mo + if mo > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    Some(days * 86400 + h * 3600 + mi * 60 + s)
}

fn ed_address(expr: &str, cur: usize, len: usize) -> Option<usize> {
    let mut rest = expr;
    let mut n = if let Some(r) = rest.strip_prefix('$') {
        rest = r;
        len
    } else if let Some(r) = rest.strip_prefix('.') {
        rest = r;
        cur
    } else {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            cur
        } else {
            rest = &rest[digits.len()..];
            digits.parse::<usize>().ok()?
        }
    };
    loop {
        if let Some(r) = rest.strip_prefix('+') {
            let d: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
            n += if d.is_empty() {
                1
            } else {
                d.parse::<usize>().ok()?
            };
            rest = &r[d.len()..];
        } else if let Some(r) = rest.strip_prefix('-') {
            let d: String = r.chars().take_while(|c| c.is_ascii_digit()).collect();
            n -= if d.is_empty() {
                1
            } else {
                d.parse::<usize>().ok()?
            };
            rest = &r[d.len()..];
        } else {
            break;
        }
    }
    if rest.is_empty() {
        Some(n)
    } else {
        None
    }
}

/// Basic regular expression match: literals, '.', '^'/'$' anchors and '*' on
/// the preceding atom. Enough of POSIX BRE that an `ed` s-command behaves like
/// ed's for the scripts a patch normally carries.
fn bre_match_at(t: &[char], p: &[char], ti: usize, pi: usize) -> Option<usize> {
    if pi == p.len() {
        return Some(ti);
    }
    if p[pi] == '$' && pi + 1 == p.len() {
        return if ti == t.len() { Some(ti) } else { None };
    }
    let (atom, plen) = if p[pi] == '.' {
        (None, 1usize)
    } else if p[pi] == '\\' && pi + 1 < p.len() {
        (Some(p[pi + 1]), 2usize)
    } else {
        (Some(p[pi]), 1usize)
    };
    let star = pi + plen < p.len() && p[pi + plen] == '*';
    let next = pi + plen + usize::from(star);
    if star {
        let mut k = ti;
        loop {
            if let Some(r) = bre_match_at(t, p, k, next) {
                return Some(r);
            }
            let ok = k < t.len() && atom.is_none_or(|a| t[k] == a);
            if !ok {
                return None;
            }
            k += 1;
        }
    } else if ti < t.len() && atom.is_none_or(|a| t[ti] == a) {
        bre_match_at(t, p, ti + 1, next)
    } else {
        None
    }
}

fn bre_find(text: &[char], pat: &[char], from: usize) -> Option<(usize, usize)> {
    let anchored = pat.first() == Some(&'^');
    let pat = if anchored { &pat[1..] } else { pat };
    let mut start = from;
    loop {
        if let Some(end) = bre_match_at(text, pat, start, 0) {
            return Some((start, end));
        }
        if anchored || start >= text.len() {
            return None;
        }
        start += 1;
    }
}

/// Apply an ed script to `orig` the way GNU patch does by spawning `ed` with
/// the script plus `w`/`q`. Windows has no `ed` to spawn, so the command
/// subset an ed patch uses (a, c, d, i, s, w, q with numeric/./$ addresses and
/// ranges) is interpreted here. Err(()) mirrors ed's "?" failure.
fn ed_apply_script(orig: &[String], script: &str) -> Result<Vec<String>, ()> {
    let mut lines: Vec<String> = orig.to_vec();
    let mut cur = lines.len();
    let script_lines: Vec<&str> = script.split('\n').collect();
    let mut i = 0usize;
    while i < script_lines.len() {
        let raw = script_lines[i].trim_end_matches('\r');
        i += 1;
        if raw.is_empty() {
            continue;
        }
        let Some((pos, cmd)) = raw
            .char_indices()
            .find(|(_, c)| matches!(c, 'a' | 'c' | 'd' | 'i' | 's' | 'w' | 'q'))
        else {
            return Err(());
        };
        let addr = raw[..pos].trim();
        let arg = &raw[pos + 1..];
        let len = lines.len();
        let (a1, a2) = if addr.is_empty() {
            (cur, cur)
        } else if let Some((l, r)) = addr.split_once(',') {
            (
                ed_address(l, cur, len).ok_or(())?,
                ed_address(r, cur, len).ok_or(())?,
            )
        } else if let Some((l, r)) = addr.split_once(';') {
            let first = ed_address(l, cur, len).ok_or(())?;
            (first, ed_address(r, first, len).ok_or(())?)
        } else {
            let a = ed_address(addr, cur, len).ok_or(())?;
            (a, a)
        };
        match cmd {
            'q' => break,
            'w' => {
                cur = if len == 0 { 0 } else { len };
            }
            'a' | 'i' => {
                if cmd == 'a' && a1 > len || cmd == 'i' && a1 > len {
                    return Err(());
                }
                let mut text = Vec::new();
                while i < script_lines.len() {
                    let l = script_lines[i].trim_end_matches('\r');
                    i += 1;
                    if l == "." {
                        break;
                    }
                    text.push(l.to_string());
                }
                let at = if cmd == 'a' { a1 } else { a1.saturating_sub(1) };
                let n = text.len();
                lines.splice(at..at, text);
                cur = if n == 0 { at } else { at + n };
            }
            'c' => {
                if a1 == 0 || a1 > a2 || a2 > len {
                    return Err(());
                }
                let mut text = Vec::new();
                while i < script_lines.len() {
                    let l = script_lines[i].trim_end_matches('\r');
                    i += 1;
                    if l == "." {
                        break;
                    }
                    text.push(l.to_string());
                }
                let n = text.len();
                let at = a1 - 1;
                lines.splice(at..a2, text);
                cur = if n == 0 { at } else { at + n };
                cur = cur.min(lines.len());
            }
            'd' => {
                if a1 == 0 || a1 > a2 || a2 > len {
                    return Err(());
                }
                lines.drain(a1 - 1..a2);
                cur = a1.saturating_sub(1).min(lines.len());
            }
            's' => {
                if a1 == 0 || a1 > a2 || a2 > len {
                    return Err(());
                }
                let delim = arg.chars().next().ok_or(())?;
                let rest = &arg[delim.len_utf8()..];
                let mut parts: Vec<String> = Vec::new();
                let mut buf = String::new();
                let mut esc = false;
                for ch in rest.chars() {
                    if esc {
                        if ch != delim {
                            buf.push('\\');
                        }
                        buf.push(ch);
                        esc = false;
                    } else if ch == '\\' {
                        esc = true;
                    } else if ch == delim {
                        parts.push(std::mem::take(&mut buf));
                    } else {
                        buf.push(ch);
                    }
                }
                parts.push(buf);
                if parts.len() < 2 {
                    return Err(());
                }
                let pat: Vec<char> = parts[0].chars().collect();
                let repl = &parts[1];
                let global = parts.get(2).is_some_and(|f| f.contains('g'));
                let mut last = cur;
                for idx in a1 - 1..a2 {
                    let chars: Vec<char> = lines[idx].chars().collect();
                    let mut out = String::new();
                    let mut pos = 0usize;
                    let mut changed = false;
                    while let Some((s, e)) = bre_find(&chars, &pat, pos) {
                        out.extend(&chars[pos..s]);
                        let mut ri = 0usize;
                        let rc: Vec<char> = repl.chars().collect();
                        while ri < rc.len() {
                            if rc[ri] == '&' {
                                out.extend(&chars[s..e]);
                            } else if rc[ri] == '\\' && ri + 1 < rc.len() {
                                ri += 1;
                                out.push(rc[ri]);
                            } else {
                                out.push(rc[ri]);
                            }
                            ri += 1;
                        }
                        changed = true;
                        pos = e.max(s + 1);
                        if !global {
                            break;
                        }
                    }
                    if changed {
                        out.extend(&chars[pos..]);
                        lines[idx] = out;
                        last = idx + 1;
                    }
                }
                cur = last;
            }
            _ => return Err(()),
        }
    }
    Ok(lines)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum VcMode {
    Simple,
    Numbered,
    Existing,
}

/// GNU version_controlled(): the master of a missing `name` is looked up as
/// RCS/<base>,v, RCS/<base>, or <base>,v next to it (fetched with `co -l`) or
/// as SCCS/s.<base> / s.<base> (fetched with `get -e`). The oracle's message
/// names the fetch command, so the command is what is returned.
fn version_controlled_command(name: &str, lock: bool, master_exists: impl Fn(&str) -> bool) -> Option<String> {
    let path = Path::new(name);
    let base = path.file_name()?.to_string_lossy().into_owned();
    let dir = path.parent().unwrap_or(Path::new(""));
    let in_dir = |relative: &str| -> String {
        let joined = dir.join(relative);
        let path = joined.to_string_lossy();
        if cfg!(windows) {
            path.replace('\\', "/")
        } else {
            path.into_owned()
        }
    };
    for master in [
        format!("RCS/{base},v"),
        format!("RCS/{base}"),
        format!("{base},v"),
    ] {
        if master_exists(&in_dir(&master)) {
            return Some(format!("co{} {}", if lock { " -l" } else { "" }, quote_name(name, "shell")));
        }
    }
    for master in [format!("SCCS/s.{base}"), format!("s.{base}")] {
        let resolved = in_dir(&master);
        if master_exists(&resolved) {
            let display = if dir.as_os_str().is_empty() {
                format!("./{master}")
            } else {
                resolved
            };
            return Some(format!("get{} {}", if lock { " -e" } else { "" }, quote_name(&display, "shell")));
        }
    }
    None
}

/// The words GNU patch 2.7.6 accepts for --quoting-style (all ten were
/// accepted by the oracle; `custom` is not).
const QUOTING_STYLES: &[&str] = &[
    "literal",
    "shell",
    "shell-always",
    "shell-escape",
    "shell-escape-always",
    "c",
    "c-maybe",
    "escape",
    "locale",
    "clocale",
];

enum ArgMatch {
    Exact(&'static str),
    NoMatch,
    Ambiguous,
}

/// gnulib argmatch: an exact spelling wins, otherwise exactly one word may
/// start with the argument.
fn argmatch(words: &[&'static str], value: &str) -> ArgMatch {
    if let Some(word) = words.iter().find(|w| **w == value) {
        return ArgMatch::Exact(word);
    }
    let mut prefixed = words.iter().filter(|w| w.starts_with(value));
    match (prefixed.next(), prefixed.next()) {
        (Some(word), None) => ArgMatch::Exact(word),
        (Some(_), Some(_)) => ArgMatch::Ambiguous,
        _ => ArgMatch::NoMatch,
    }
}

fn parse_quoting_style(io: &mut Io, ctx: &Ctx, opt: &str) -> Option<&'static str> {
    let message = match argmatch(QUOTING_STYLES, opt) {
        ArgMatch::Exact(word) => return Some(word),
        ArgMatch::NoMatch => tr!(
            ctx,
            "command.patch.error.invalid_quoting_style",
            "invalid argument '{value}' for 'quoting style'",
            value = opt
        ),
        ArgMatch::Ambiguous => tr!(
            ctx,
            "command.patch.error.ambiguous_quoting_style",
            "ambiguous argument '{value}' for 'quoting style'",
            value = opt
        ),
    };
    let _ = usage_error_in(ctx, io, "patch", &message, TryHelpFamily::Prefixed);
    None
}

fn quote_name(name: &str, quoting_style: &str) -> String {
    if quoting_style.is_empty() || quoting_style == "literal" {
        return name.to_string();
    }
    let c_quote = |n: &str| -> String {
        let mut out = String::from("\"");
        for c in n.chars() {
            if c == '"' || c == '\\' {
                out.push('\\');
            }
            out.push(c);
        }
        out.push('"');
        out
    };
    let shell_quote = |n: &str| -> String {
        let mut out = String::from("'");
        for c in n.chars() {
            if c == '\'' {
                out.push_str("'\\''");
            } else {
                out.push(c);
            }
        }
        out.push('\'');
        out
    };
    let name_is_safe = |n: &str| -> bool {
        !n.is_empty()
            && n.bytes().all(|c| {
                c.is_ascii_alphanumeric()
                    || matches!(c, b'.' | b'_' | b'-' | b'/' | b'\\' | b':' | b'~' | b'+')
            })
    };
    match quoting_style {
        "c" | "clocale" => c_quote(name),
        "locale" => format!("'{}'", name.replace('\\', "\\\\").replace('\'', "\\'")),
        "c-maybe" => {
            if name_is_safe(name) {
                name.to_string()
            } else {
                c_quote(name)
            }
        }
        "shell-always" | "shell-escape-always" => shell_quote(name),
        "shell" | "shell-escape" => {
            if name_is_safe(name) {
                name.to_string()
            } else {
                shell_quote(name)
            }
        }
        _ => {
            let mut out = String::new();
            for c in name.bytes() {
                if !c.is_ascii_alphanumeric() && !matches!(c, b'.' | b'_' | b'-') {
                    out.push('\\');
                }
                out.push(c as char);
            }
            out
        }
    }
}

// Keep the command and operand separate. A file name in a diff must
// never be interpreted as a shell command or a checkout option.
fn checkout(ctx: &Ctx, target: &str, lock: bool) -> Option<(&'static str, &'static str, Vec<String>)> {
    let target = target.replace('\\', "/");
    let (dir, name) = target.rsplit_once('/').unwrap_or((".", &target));
    let mut args = Vec::new();
    if file_exists(ctx, &format!("{dir}/RCS/{name},v")) || file_exists(ctx, &format!("{target},v")) {
        if lock { args.push("-l".into()); }
        args.push(if target.starts_with('-') { format!("./{target}") } else { target });
        return Some(("RCS", "co", args));
    }
    for master in [format!("{dir}/SCCS/s.{name}"), format!("{dir}/s.{name}")] {
        if file_exists(ctx, &master) {
            if lock { args.push("-e".into()); }
            args.push(if master.starts_with('-') { format!("./{master}") } else { master });
            return Some(("SCCS", "get", args));
        }
    }
    None
}

pub fn patch_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    // GNU accepts --merge[=diff3], i.e. an *optional* argument, which argopt
    // cannot express. Normalize the token and keep the style here.
    let mut merge_style = "merge";
    let mut norm_args: Vec<OsString> = Vec::with_capacity(args.len());
    for a in args {
        let s = a.to_string_lossy();
        if let Some(v) = s.strip_prefix("--merge=") {
            merge_style = if v == "diff3" { "diff3" } else { "merge" };
            norm_args.push(OsString::from("--merge"));
        } else {
            norm_args.push(a.clone());
        }
    }
    let args = &norm_args[..];
    // Validate as getopt consumes each value. An invalid argument must win
    // over a later replacement, unknown option, --help or --version.
    let strip = Cell::new(0);
    let fuzz = Cell::new(DEFAULT_FUZZ);
    let debug = Cell::new(0);
    let get = Cell::new(0);
    let style = Cell::new(None);
    let on_value = |key: &str, value: &str, io: &mut Io, ctx: &Ctx, _: &str| {
        match key {
            "strip" | "fuzz" | "debug" | "get" => {
                let Some(n) = numeric_string(io, ctx, value, key) else {
                    return Some(2);
                };
                match key {
                    "strip" => strip.set(n),
                    "fuzz" => fuzz.set(n),
                    "debug" => debug.set(n),
                    _ => get.set(n),
                }
            }
            "reject-format" if !matches!(value, "context" | "unified") => {
                // GNU emits only the program-prefixed hint for this option.
                let _ = writeln!(io.stderr, "patch: {}", try_help(ctx, "patch"));
                return Some(2);
            }
            "prefix" if value.is_empty() => {
                let _ = writeln!(io.stderr, "patch: **** backup prefix is empty");
                return Some(2);
            }
            "basename-prefix" if value.is_empty() => {
                let _ = writeln!(io.stderr, "patch: **** backup basename prefix is empty");
                return Some(2);
            }
            "quoting-style" => {
                let Some(word) = parse_quoting_style(io, ctx, value) else {
                    return Some(2);
                };
                style.set(Some(word));
            }
            _ => {}
        }
        None
    };
    let mut parsed = match argopt::parse_with_family(
        "patch",
        args,
        OPTS,
        io,
        ctx,
        2,
        None,
        None,
        Some(&on_value),
        TryHelpFamily::Prefixed,
    ) {
        Ok(p) => p,
        Err(rc) => return Ok(rc),
    };
    if parsed.has("help") {
        let _ = write!(
            io.stdout,
            "{}",
            i18n::text(ctx, "command.patch.usage", HELP)
        );
        return Ok(0);
    }
    if parsed.has("version") {
        let _ = write!(io.stdout, "{VERSION_TEXT}");
        return Ok(0);
    }

    // Obsolete "-b SUFFIX": with three operands GNU reads the first one as the
    // backup suffix, warns, and applies the remaining two.  Two operands keep
    // their normal meaning (probed against GNU patch 2.7.6).
    let mut obsolete_suffix: Option<String> = None;
    if parsed.has("backup") && !parsed.has("suffix") && parsed.positionals.len() == 3 {
        let first = parsed.positionals.remove(0);
        let suffix = first.to_string_lossy().into_owned();
        let _ = writeln!(
            io.stdout,
            "warning: the '-b {suffix}' option is obsolete; use '-b -z {suffix}' instead"
        );
        obsolete_suffix = Some(suffix);
    }

    let posixly_env = ctx.env.get("POSIXLY_CORRECT").is_some();
    let posix_mode = posixly_env || parsed.has("posix");

    let strip_specified = parsed.has("strip");
    let strip_components = strip.get();
    let maxfuzz = fuzz.get();

    let reverse = parsed.has("reverse");
    let force = parsed.has("force");
    let batch = parsed.has("batch");
    let forward = parsed.has("forward");
    let silent = parsed.has("silent") || parsed.has("quiet");
    let verbose = parsed.has("verbose");
    let dry_run = parsed.has("dry-run");
    let make_backups = parsed.has("backup");
    let backup_if_mismatch = !posix_mode;
    let debug_level = debug.get();
    let get = get.get();
    let binary = parsed.has("binary");
    let set_time = parsed.has("set-time") || parsed.has("set-utc");
    let ifdef_word = parsed.value_of("ifdef").unwrap_or("").to_string();
    let merge = parsed.has("merge");
    let reject_format = parsed.value_of("reject-format").unwrap_or("").to_string();
    let output_file = parsed.value_of("output").unwrap_or("").to_string();
    let reject_file_opt = parsed.value_of("reject-file").unwrap_or("").to_string();
    let mut backup_suffix = match &obsolete_suffix {
        Some(s) => s.clone(),
        None => parsed.value_of("suffix").unwrap_or("").to_string(),
    };
    if backup_suffix.is_empty() {
        if let Some(env_suf) = ctx.env.get("SIMPLE_BACKUP_SUFFIX") {
            backup_suffix = env_suf.to_string_lossy().into_owned();
        }
    }
    if backup_suffix.is_empty() {
        backup_suffix = ".orig".to_string();
    }

    let ignore_ws = parsed.has("ignore-whitespace");

    let mut vc_mode: Option<VcMode> = None;
    {
        let mut vc = parsed.value_of("version-control").unwrap_or("").to_string();
        if vc.is_empty() {
            if let Some(env_vc) = ctx.env.get("VERSION_CONTROL") {
                vc = env_vc.to_string_lossy().into_owned();
            }
        }
        if !vc.is_empty() {
            match vc.as_str() {
                "none" | "off" | "numbered" | "t" => vc_mode = Some(VcMode::Numbered),
                "simple" | "never" => vc_mode = Some(VcMode::Simple),
                "existing" | "nil" => vc_mode = Some(VcMode::Existing),
                _ => {
                    let _ = writeln!(
                        io.stderr,
                        "patch: invalid argument '{vc}' for '--version-control or -V option'"
                    );
                    let _ = writeln!(io.stderr, "Valid arguments are:");
                    let _ = writeln!(io.stderr, "  - 'none', 'off'");
                    let _ = writeln!(io.stderr, "  - 'simple', 'never'");
                    let _ = writeln!(io.stderr, "  - 'existing', 'nil'");
                    let _ = writeln!(io.stderr, "  - 'numbered', 't'");
                    return Ok(2);
                }
            }
        }
    }

    let backup_prefix = parsed.value_of("prefix").unwrap_or("").to_string();
    let backup_basename_prefix = parsed.value_of("basename-prefix").unwrap_or("").to_string();

    let compute_backup_name = |target: &str| -> String {
        // GNU applies -B to the whole name and -Y to the basename, so the two
        // compose: -B bk_ -Y y_ on f is bk_y_f (probed on 2.7.6).
        if !backup_prefix.is_empty() || !backup_basename_prefix.is_empty() {
            let (dir, base) = match target.rfind(['/', '\\']) {
                Some(sep) => (&target[..=sep], &target[sep + 1..]),
                None => ("", target),
            };
            return format!("{backup_prefix}{dir}{backup_basename_prefix}{base}");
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
                    format!("{target}{backup_suffix}")
                }
            }
            VcMode::Simple => format!("{target}{backup_suffix}"),
        }
    };

    let quoting_style = if let Some(word) = style.get() {
        word
    } else if let Some(raw) = ctx.env.get("QUOTING_STYLE").filter(|v| !v.is_empty()) {
        let Some(word) = parse_quoting_style(io, ctx, &raw.to_string_lossy()) else {
            return Ok(2);
        };
        word
    } else {
        "shell"
    };

    let read_only_mode = parsed.value_of("read-only").unwrap_or("").to_string();
    if !read_only_mode.is_empty() && !matches!(read_only_mode.as_str(), "ignore" | "warn" | "fail")
    {
        let _ = writeln!(
            io.stderr,
            "patch: invalid argument '{read_only_mode}' for '--read-only option'"
        );
        let _ = writeln!(io.stderr, "Valid arguments are:");
        let _ = writeln!(io.stderr, "  - 'ignore'");
        let _ = writeln!(io.stderr, "  - 'warn'");
        let _ = writeln!(io.stderr, "  - 'fail'");
        return Ok(2);
    }

    let directory = parsed.value_of("directory").unwrap_or("").to_string();
    let mut patch_file = parsed.value_of("input").unwrap_or("").to_string();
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
    let orig_file_arg = parsed
        .positionals
        .first()
        .map(|s| expand_first_operand(&s.to_string_lossy()))
        .unwrap_or_default();
    if patch_file.is_empty() && parsed.positionals.len() > 1 {
        patch_file = expand_first_operand(&parsed.positionals[1].to_string_lossy());
    }

    let remove_empty_flag = parsed.has("remove-empty-files");
    let remove_empty_output = remove_empty_flag || !posix_mode;

    let force_unified = parsed.has("unified");
    let join_dir = |name: &str| -> String {
        if directory.is_empty() || name.is_empty() || Path::new(name).is_absolute() {
            return name.to_string();
        }
        let sep = if directory.ends_with(['/', '\\']) {
            ""
        } else {
            "/"
        };
        format!("{directory}{sep}{name}").replace('\\', "/")
    };
    // -d changes the working directory before anything is opened, so relative
    // -i/operand patch files resolve under it (pt28).
    let patch_path = join_dir(&patch_file);
    let patch_content = if !patch_file.is_empty() {
        let Some(raw) = read_file_raw(ctx, &patch_path) else {
            let _ = writeln!(
                io.stderr,
                "patch: cannot open patch file '{patch_file}': No such file or directory"
            );
            return Ok(2);
        };
        raw
    } else {
        if verbose {
            let _ = writeln!(io.stdout, "patch: reading patch from standard input");
        }
        let mut buf = Vec::new();
        let _ = io.stdin.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    };

    // Ed scripts: -e forces the format, and GNU also autodetects one from the
    // first line when an ORIGFILE operand names the file to edit (pt16).
    if parsed.has("ed")
        || (!orig_file_arg.is_empty() && !force_unified && ed_looks_like_script(&patch_content))
    {
        if orig_file_arg.is_empty() {
            let _ = writeln!(
                io.stderr,
                "patch: **** Only garbage was found in the patch input."
            );
            return Ok(2);
        }
        let target = join_dir(&orig_file_arg);
        let Some(raw) = read_file_raw(ctx, &target) else {
            let _ = writeln!(
                io.stderr,
                "patch: cannot open file '{target}': No such file or directory"
            );
            return Ok(2);
        };
        let (input_lines, _) = split_lines(&raw);
        let texts: Vec<String> = input_lines.iter().map(|l| l.text.clone()).collect();
        return match ed_apply_script(&texts, &patch_content) {
            Err(()) => {
                let _ = writeln!(io.stdout, "?");
                let _ = writeln!(io.stderr, "patch: **** ed FAILED");
                Ok(2)
            }
            Ok(out) => {
                let mut content = out.join("\n");
                if !out.is_empty() {
                    content.push('\n');
                }
                let wrote = if output_file == "-" {
                    let _ = write!(io.stdout, "{content}");
                    true
                } else if !output_file.is_empty() {
                    write_file_raw(ctx, &output_file, &content)
                } else {
                    write_file_raw(ctx, &target, &content)
                };
                if !wrote {
                    let _ = writeln!(io.stderr, "patch: cannot write to file '{target}'");
                    Ok(2)
                } else {
                    Ok(0)
                }
            }
        };
    }

    if (parsed.has("context") || parsed.has("normal") || parsed.has("ed")) && !force_unified {
        let _ = writeln!(
            io.stderr,
            "patch: **** Only garbage was found in the patch input."
        );
        return Ok(2);
    }

    // Parse into per-file hunk groups.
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
                if group_open && !cur.hunks.is_empty() {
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
                            text: l[2..].to_string(),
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
                    let next = parse_context_hunk(raw_lines, li, &mut cur);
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
            if line.starts_with("*** ")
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
            if let Some(rest) = line.strip_prefix("--- ") {
                close_group!();
                cur.old_name = header_name(rest);
                cur.old_header_raw = rest.to_string();
                cur.lead_begin = pending_lead_begin;
                cur.index_name = std::mem::take(&mut pending_index);
                group_open = true;
                li += 1;
                continue;
            }
            if let Some(rest) = line.strip_prefix("+++ ") {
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
                if let Some((nof, nol, nop, nnf, nnl)) = parse_normal_head(line) {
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
            if line.starts_with("@@ -") && parse_hunk_header(line, &mut parsed_hunk) {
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
                let text = if line.is_empty() {
                    String::new()
                } else {
                    line[1..].to_string()
                };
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
        let _ = writeln!(
            io.stderr,
            "patch: **** Only garbage was found in the patch input."
        );
        return Ok(2);
    }

    let anchor_plain = plain_absolute_form(&fsutil::resolve(
        ctx,
        if directory.is_empty() {
            "."
        } else {
            &directory
        },
    ));

    let mut failed_total = 0i64;
    let mut merge_conflict = false;
    let mut combined_out = String::new();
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

    let with_dir = |name: &str| -> String {
        if directory.is_empty() || name.is_empty() {
            return name.to_string();
        }
        let sep = if directory.ends_with(['/', '\\']) {
            ""
        } else {
            "/"
        };
        format!("{directory}{sep}{name}").replace('\\', "/")
    };

    for mut group in groups {
        if reverse {
            std::mem::swap(&mut group.old_name, &mut group.new_name);
            std::mem::swap(&mut group.old_header_raw, &mut group.new_header_raw);
            group.hunks = group.hunks.iter().map(reversed_hunk).collect();
        }

        let creation = is_dev_null(&group.old_name);
        let deletion = is_dev_null(&group.new_name);

        // -d affects the lookup only. Keep the original spelling in both
        // parts of the dry-run diagnostic and never invoke the displayed tool.
        let check_master = dry_run && get > 0 && !creation;
        let master_hint = |name: &str| {
            version_controlled_command(name, output_file.is_empty(), |master| file_exists(ctx, &with_dir(master)))
                .map(|command| (quote_name(name, quoting_style), command))
        };
        let mut hint = None;
        let mut target = String::new();
        let mut target_from_argv = false;
        if !orig_file_arg.is_empty() {
            target = with_dir(&orig_file_arg);
            target_from_argv = true;
            if check_master && !file_exists(ctx, &target) {
                hint = master_hint(&orig_file_arg);
            }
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
                    if !header_name_is_dangerous(ctx, &c.name, &with_dir(&c.name), &anchor_plain) {
                        return false;
                    }
                    if refused.insert(c.name.clone()) && !silent {
                        let qname = quote_name(&c.name, quoting_style);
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
                .filter(|c| file_exists(ctx, &with_dir(&c.name)))
                .cloned()
                .collect();
            let mut chosen = String::new();
            if !existing.is_empty() {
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
            // An existing file wins. Otherwise check eligible header names
            // in order before the batch-mode missing-target skip.
            if chosen.is_empty() && check_master {
                for c in &candidates {
                    if refuse_candidate(c, &mut refused_names, &mut io.stdout) {
                        continue;
                    }
                    hint = master_hint(&c.name);
                    if hint.is_some() {
                        break;
                    }
                }
            }
            if hint.is_none() && chosen.is_empty() && get != 0 && !creation {
                let controlled = candidates.iter().filter(|c|
                    !refuse_candidate(c, &mut refused_names, &mut io.stdout)
                    && checkout(ctx, &with_dir(&c.name), output_file.is_empty()).is_some()
                ).cloned().collect();
                chosen = best_safe_of(controlled, &mut refused_names, &mut io.stdout);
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
                        if !file_exists(ctx, &with_dir(&accum)) {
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
                target = with_dir(&chosen);
            }
        }

        if let Some((file, command)) = hint {
            let _ = writeln!(
                io.stderr,
                "{}",
                tr!(
                    ctx,
                    "command.patch.error.get_dry_run_version_controlled",
                    "patch: **** can't do dry run on nonexistent version-controlled file {file}; invoke '{invoke}' and try again",
                    file = file,
                    invoke = command
                )
            );
            return Ok(2);
        }

        let mut argv_missing = false;
        if target.is_empty() {
            if !silent {
                let _ = writeln!(
                    io.stdout,
                    "can't find file to patch at input line {}",
                    group.first_hunk_line
                );
                if group.format != PatchFormat::Normal {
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
                let mut stdin_lines = if patch_file.is_empty() {
                    None
                } else {
                    Some(BufReader::new(&mut io.stdin))
                };
                while target.is_empty() && !skip_group {
                    let _ = write!(io.stdout, "File to patch: ");
                    let _ = io.stdout.flush();
                    let mut answer = String::new();
                    let got = match stdin_lines.as_mut() {
                        Some(r) => r.read_line(&mut answer).unwrap_or(0) > 0,
                        None => false,
                    };
                    let answer = answer.trim_end_matches(['\r', '\n']);
                    if got && !answer.is_empty() {
                        let cand = with_dir(answer);
                        if file_exists(ctx, &cand) {
                            target = cand;
                            break;
                        }
                        let _ = writeln!(io.stderr, "{answer}: No such file or directory");
                    }
                    let _ = write!(io.stdout, "Skip this patch? [y] ");
                    let _ = io.stdout.flush();
                    let mut again = String::new();
                    let got2 = match stdin_lines.as_mut() {
                        Some(r) => r.read_line(&mut again).unwrap_or(0) > 0,
                        None => false,
                    };
                    if !got2
                        || again.trim_end_matches(['\r', '\n']).is_empty()
                        || !again.starts_with('n')
                    {
                        if !silent {
                            let _ = writeln!(io.stdout, "Skipping patch.");
                        }
                        skip_group = true;
                    }
                }
            }
            if skip_group {
                let n_hunks = group.hunks.len() as i64;
                failed_total += n_hunks;
                if !silent {
                    let _ = writeln!(
                        io.stdout,
                        "{}",
                        summary_text(n_hunks, group.hunks.len(), true)
                    );
                }
                continue;
            }
        }

        if get != 0 && !creation && !file_exists(ctx, &target) {
            if let Some((system, program, args)) = checkout(ctx, &target, output_file.is_empty()) {
                let mut proceed = get > 0;
                if get < 0 && !patch_file.is_empty() {
                    let prompt = winux_core::tr!(ctx, "command.patch.prompt.checkout",
                        "Get file {file} from {system}? [y] ", file = target, system = system);
                    write!(io.stdout, "{prompt}")?;
                    io.stdout.flush()?;
                    let mut answer = String::new();
                    BufReader::new(&mut io.stdin).read_line(&mut answer)?;
                    proceed = !answer.starts_with(['n','N']);
                }
                if proceed && dry_run {
                    let command = format!("{program} {}", args.join(" "));
                    let msg = winux_core::tr!(ctx, "command.patch.error.checkout_dry_run",
                        "can't do dry run on nonexistent version-controlled file {file}; invoke '{command}' and try again",
                        file = target, command = command);
                    writeln!(io.stderr, "patch: **** {msg}")?;
                    return Ok(2);
                }
                if proceed {
                    use crate::childproc::{resolve_child, build_child_command, ChildResolve, ChildLaunch};
                    let success = match resolve_child(program, ctx) {
                        ChildResolve::Found(launch @ ChildLaunch::Image(_)) => {
                            build_child_command(&launch, &args, ctx).output().is_ok_and(|o| o.status.success())
                        }
                        _ => false,
                    };
                    if !success || !file_exists(ctx, &target) {
                        let msg = winux_core::tr!(ctx, "command.patch.error.checkout_failed",
                            "Can't get file {file} from {system}", file = target, system = system);
                        writeln!(io.stderr, "patch: **** {msg}")?;
                        return Ok(2);
                    }
                }
            }
        }
        if !parsed.has("follow-symlinks") && fs::symlink_metadata(fsutil::resolve(ctx, &target)).is_ok_and(|m| m.is_symlink()) {
            let msg = winux_core::tr!(ctx, "command.patch.error.not_regular",
                "File {file} is not a regular file -- refusing to patch", file = target);
            writeln!(io.stdout, "{msg}")?;
            writeln!(io.stdout, "{}", summary_text(group.hunks.len() as i64, group.hunks.len(), true))?;
            failed_total += group.hunks.len() as i64;
            continue;
        }
        if target_from_argv && !creation && !file_exists(ctx, &target) {
            argv_missing = !dry_run;
        }

        if !silent {
            let verb = if dry_run {
                "checking file "
            } else {
                "patching file "
            };
            // -d is a chdir in GNU, so names print relative to it.
            let display_target = if directory.is_empty() {
                target.clone()
            } else {
                let prefix = format!("{}/", directory.trim_end_matches(['/', '\\']));
                target
                    .strip_prefix(&prefix)
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| target.clone())
            };
            let display_target = display_target.as_str();
            let msg = if output_file.is_empty() {
                format!("{verb}{}", quote_name(display_target, quoting_style))
            } else {
                format!(
                    "{verb}{} (read from {})",
                    quote_name(&output_file, quoting_style),
                    quote_name(display_target, quoting_style)
                )
            };
            // -o - writes the result to stdout, so the diagnostic goes to
            // stderr exactly as GNU does.
            if output_file == "-" {
                let _ = writeln!(io.stderr, "{msg}");
            } else {
                let _ = writeln!(io.stdout, "{msg}");
            }
        }

        let mut st = FileState {
            exists: file_exists(ctx, &target),
            ..Default::default()
        };
        if st.exists {
            let Some(raw) = read_file_raw(ctx, &target) else {
                let _ = writeln!(io.stderr, "patch: cannot open file '{target}'");
                return Ok(2);
            };
            let (lines, crlf) = split_lines_mode(&raw, binary);
            st.input = lines;
            st.crlf = crlf;
        } else if !creation && !argv_missing {
            let _ = writeln!(
                io.stderr,
                "patch: cannot open file '{target}': No such file or directory"
            );
            return Ok(2);
        }

        if read_only_mode == "fail" && st.exists {
            if let Ok(meta) = fs::metadata(fsutil::resolve(ctx, &target)) {
                if meta.permissions().readonly() {
                    let _ = writeln!(io.stderr, "patch: file '{target}' is read-only");
                    return Ok(2);
                }
            }
        }

        struct RejectRec {
            hunk: Hunk,
            out_offset: i64,
        }
        let mut rejects: Vec<RejectRec> = Vec::new();
        let mut failed = 0i64;
        let mut hunk_no = 0i64;
        let mut mismatch = false;
        let mut skip_rest = false;
        let mut flipped = false;
        let mut dwim_decided = false;

        let attempt_locate = |st: &FileState, h: &Hunk| -> Attempt {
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
                return Attempt {
                    ok,
                    where0,
                    offset: 0,
                    fuzz: 0,
                };
            }
            try_hunk(
                st,
                &pat,
                prefix_context,
                suffix_context,
                h.old_start,
                maxfuzz,
                ignore_ws,
            )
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
            if debug_level & 2 != 0 {
                let mut index = 0;
                for (marker, start, count, skip) in [('*', eff.old_start, eff.old_count, '+'), ('=', eff.new_start, eff.new_count, '-')] {
                    writeln!(io.stderr, "{index} {marker} {start},{count}")?;
                    index += 1;
                    for line in eff.lines.iter().filter(|line| line.tag != skip) {
                        writeln!(io.stderr, "{index} {} |{}", line.tag, line.text)?;
                        index += 1;
                    }
                }
                writeln!(io.stderr, "{index} ^")?;
            }
            let mut att = attempt_locate(&st, &eff);

            if !att.ok && hunk_no == 1 && !dwim_decided && !force && !merge {
                dwim_decided = true;
                let sw = attempt_locate(&st, &reversed_hunk(&eff));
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
                    if batch {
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
                        flipped = !flipped;
                        eff = if flipped {
                            reversed_hunk(stored_hunk)
                        } else {
                            stored_hunk.clone()
                        };
                        att = attempt_locate(&st, &eff);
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
                        let mut answer = String::new();
                        let got = if patch_file.is_empty() {
                            false
                        } else {
                            BufReader::new(&mut io.stdin)
                                .read_line(&mut answer)
                                .unwrap_or(0)
                                > 0
                        };
                        if got && answer.starts_with('y') {
                            flipped = !flipped;
                            eff = if flipped {
                                reversed_hunk(stored_hunk)
                            } else {
                                stored_hunk.clone()
                            };
                            att = attempt_locate(&st, &eff);
                        }
                    }
                }
            }

            if !att.ok {
                if merge {
                    let rev = reversed_hunk(&eff);
                    let ratt = attempt_locate(&st, &rev);
                    if ratt.ok {
                        // The file already carries the patched text.
                        let lead_ctx = eff.lines.iter().take_while(|l| l.tag == ' ').count() as i64;
                        let consumed = (ratt.where0 + rev.old_count).max(st.copy_ptr);
                        for i in st.copy_ptr..consumed.min(st.input.len() as i64) {
                            st.out.push(st.input[i as usize].clone());
                        }
                        st.copy_ptr = consumed;
                        if !silent && output_file != "-" {
                            let _ = writeln!(
                                io.stdout,
                                "Hunk #{hunk_no} already applied at {}.",
                                eff.old_start + lead_ctx
                            );
                        } else if !silent {
                            let _ = writeln!(
                                io.stderr,
                                "Hunk #{hunk_no} already applied at {}.",
                                eff.old_start + lead_ctx
                            );
                        }
                        continue;
                    }
                    // Conflict: emit a per-hunk two-way merge, GNU's --merge
                    // shape (diff3 style adds the preimage between markers).
                    let len = st.input.len() as i64;
                    let region_start = (eff.old_start - 1 + st.in_offset).max(st.copy_ptr).min(len);
                    let region_end = (region_start + eff.old_count).min(len);
                    let current: Vec<String> = st.input[region_start as usize..region_end as usize]
                        .iter()
                        .map(|l| l.text.clone())
                        .collect();
                    let old: Vec<String> = eff
                        .lines
                        .iter()
                        .filter(|l| l.tag != '+')
                        .map(|l| l.text.clone())
                        .collect();
                    let new: Vec<String> = eff
                        .lines
                        .iter()
                        .filter(|l| l.tag != '-')
                        .map(|l| l.text.clone())
                        .collect();
                    let mut pre = 0usize;
                    while pre < old.len() && pre < new.len() && old[pre] == new[pre] {
                        pre += 1;
                    }
                    let mut suf = 0usize;
                    while suf < old.len() - pre
                        && suf < new.len() - pre
                        && old[old.len() - 1 - suf] == new[new.len() - 1 - suf]
                    {
                        suf += 1;
                    }
                    for i in st.copy_ptr..region_start {
                        st.out.push(st.input[i as usize].clone());
                    }
                    let push = |out: &mut Vec<TLine>, s: &str| {
                        out.push(TLine {
                            text: s.to_string(),
                            nl: true,
                        });
                    };
                    let cur_mid = if current.len() >= pre + suf {
                        &current[pre..current.len() - suf]
                    } else {
                        &current[pre.min(current.len())..]
                    };
                    for line in &current[..pre.min(current.len())] {
                        push(&mut st.out, line);
                    }
                    let marker_start = st.out.len() as i64 + 1;
                    push(&mut st.out, "<<<<<<<");
                    for line in cur_mid {
                        push(&mut st.out, line);
                    }
                    let mut extra = 4i64;
                    if merge_style == "diff3" {
                        push(&mut st.out, "|||||||");
                        for line in &old[pre..old.len() - suf] {
                            push(&mut st.out, line);
                        }
                        extra = 6;
                    }
                    push(&mut st.out, "=======");
                    for line in &new[pre..new.len() - suf] {
                        push(&mut st.out, line);
                    }
                    push(&mut st.out, ">>>>>>>");
                    for line in &current[current.len() - suf.min(current.len())..] {
                        push(&mut st.out, line);
                    }
                    st.copy_ptr = region_end;
                    merge_conflict = true;
                    if !silent {
                        let msg = format!(
                            "Hunk #{hunk_no} NOT MERGED at {marker_start}-{}.",
                            marker_start + extra
                        );
                        if output_file == "-" {
                            let _ = writeln!(io.stderr, "{msg}");
                        } else {
                            let _ = writeln!(io.stdout, "{msg}");
                        }
                    }
                    continue;
                }
                failed += 1;
                failed_total += 1;
                if !silent {
                    let line_endings = binary
                        && st.input.iter().any(|l| l.text.ends_with('\r'))
                        && eff
                            .lines
                            .iter()
                            .any(|l| l.tag != '+' && !l.text.ends_with('\r'));
                    let _ = writeln!(
                        io.stdout,
                        "Hunk #{hunk_no} FAILED at {}{}.",
                        eff.old_start + st.out_offset,
                        if line_endings {
                            " (different line endings)"
                        } else {
                            ""
                        }
                    );
                }
                rejects.push(RejectRec {
                    hunk: eff,
                    out_offset: st.out_offset,
                });
                continue;
            }

            // Faithful port of GNU patch.c:apply_hunk + copy_till.  Only the
            // *changed* portion is emitted here; context lines are written by
            // the copy_till advance that precedes each '-', the trailing '+'
            // run, or by the closing copy of the rest of the input.  copy_till
            // refuses to rewind:
            //   if (R_last_frozen_line > lastline) {
            //       say ("misordered hunks! output would be garbled\n");
            //       return false; }
            // so a hunk whose first change lands behind the already-emitted
            // prefix is a hunk failure, never a silent re-anchor at
            // st.copy_ptr (the old `.max(st.copy_ptr)` clamp did exactly that
            // re-anchoring and spliced the wrong region).
            let where0 = att.where0;
            let mut last_frozen = st.copy_ptr;
            let mut pidx = 0i64;
            let mut last_out: Option<usize> = None;
            let mut misordered = false;
            // copy_till(lastline): emit input[last_frozen..lastline]; a target
            // behind last_frozen is refused.  Past EOF nothing is written but
            // the pointer still advances (GNU ifetch yields size 0).
            let copy_till =
                |out: &mut Vec<TLine>, input: &[TLine], frozen: &mut i64, target: i64| -> bool {
                    if *frozen > target {
                        return false;
                    }
                    let end = target.min(input.len() as i64);
                    for i in *frozen..end {
                        out.push(input[i as usize].clone());
                    }
                    *frozen = target;
                    true
                };
            // -D/--ifdef: keep both sides wrapped in #ifdef/#ifndef instead of
            // choosing one, GNU's merged if-then-else output.
            if !ifdef_word.is_empty() {
                if !copy_till(&mut st.out, &st.input, &mut last_frozen, where0) {
                    misordered = true;
                }
                if !misordered {
                    let mut k = 0i64;
                    let ifdef_line = |out: &mut Vec<TLine>, s: String| {
                        out.push(TLine { text: s, nl: true });
                    };
                    // A replacement is one conditional with two branches.
                    // Context terminates a change run, even inside one hunk.
                    let mut branch = None;
                    for pl in &eff.lines {
                        let tag = pl.tag;
                        if branch != Some(tag) {
                            if branch == Some('-') && tag == '+' {
                                ifdef_line(&mut st.out, "#else".into());
                            } else {
                                if branch.is_some() {
                                    ifdef_line(&mut st.out, "#endif".into());
                                }
                                if tag == '-' {
                                    ifdef_line(&mut st.out, format!("#ifndef {ifdef_word}"));
                                } else if tag == '+' {
                                    ifdef_line(&mut st.out, format!("#ifdef {ifdef_word}"));
                                }
                            }
                            branch = (tag != ' ').then_some(tag);
                        }
                        if tag == '+' {
                            ifdef_line(&mut st.out, pl.text.clone());
                        } else {
                            if let Some(line) = st.input.get((where0 + k) as usize) {
                                st.out.push(line.clone());
                            }
                            k += 1;
                        }
                    }
                    if branch.is_some() {
                        ifdef_line(&mut st.out, "#endif".into());
                    }
                    st.copy_ptr = where0 + eff.old_count;
                } else {
                    failed += 1;
                    failed_total += 1;
                    if !silent {
                        let _ = writeln!(io.stdout, "misordered hunks! output would be garbled");
                    }
                }
                continue;
            }
            'apply: for pl in &eff.lines {
                match pl.tag {
                    // Context line: GNU advances old and new without copying.
                    ' ' => pidx += 1,
                    // Deleted line: freeze the input up to the line's position
                    // (where + old - 1), then consume it.
                    '-' => {
                        if !copy_till(&mut st.out, &st.input, &mut last_frozen, where0 + pidx) {
                            misordered = true;
                            break 'apply;
                        }
                        last_frozen += 1;
                        pidx += 1;
                    }
                    // Inserted line: freeze the input up to the insertion point
                    // (the same where + old - 1 target).
                    _ => {
                        if !copy_till(&mut st.out, &st.input, &mut last_frozen, where0 + pidx) {
                            misordered = true;
                            break 'apply;
                        }
                        st.out.push(TLine {
                            text: pl.text.clone(),
                            nl: true,
                        });
                        last_out = Some(st.out.len() - 1);
                    }
                }
            }
            if misordered {
                failed += 1;
                failed_total += 1;
                if !silent {
                    let _ = writeln!(io.stdout, "misordered hunks! output would be garbled");
                    let _ = writeln!(
                        io.stdout,
                        "Hunk #{hunk_no} FAILED at {}.",
                        att.where0 + 1 + st.out_offset
                    );
                }
                rejects.push(RejectRec {
                    hunk: eff,
                    out_offset: st.out_offset,
                });
                continue;
            }
            st.copy_ptr = last_frozen;
            if let Some(idx) = last_out {
                if eff.new_no_newline {
                    st.out[idx].nl = false;
                }
            }

            let out_before = st.out_offset;
            st.in_offset += att.offset;
            if debug_level & 1 != 0 {
                let _ = writeln!(
                    io.stdout,
                    "Offset changing from {} to {}",
                    st.in_offset - att.offset,
                    st.in_offset
                );
            }
            st.out_offset += eff.new_count - eff.old_count;
            if att.fuzz > 0 || st.in_offset != 0 {
                mismatch = true;
                if !silent {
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
        }

        for i in st.copy_ptr..(st.input.len() as i64) {
            st.out.push(st.input[i as usize].clone());
        }

        if argv_missing {
            let _ = writeln!(
                io.stderr,
                "patch: **** Can't reopen file {target} : No such file or directory"
            );
            return Ok(2);
        }

        let render_rejects = || -> String {
            let mut content = String::new();
            let old_raw = if flipped {
                &group.new_header_raw
            } else {
                &group.old_header_raw
            };
            let new_raw = if flipped {
                &group.old_header_raw
            } else {
                &group.new_header_raw
            };
            let ctx_range = |first: i64, count: i64| -> String {
                if count <= 0 {
                    "0".to_string()
                } else if count == 1 {
                    first.to_string()
                } else {
                    format!("{first},{}", first + count - 1)
                }
            };
            // --reject-format overrides the reject body's format; otherwise it
            // follows the input format, as GNU does.
            let unified_rejects = if reject_format.is_empty() {
                group.format == PatchFormat::Unified
            } else {
                reject_format == "unified"
            };
            for (idx, rec) in rejects.iter().enumerate() {
                let first = idx == 0;
                let h = &rec.hunk;
                if unified_rejects {
                    if first {
                        if !group.index_name.is_empty() {
                            content.push_str(&format!("Index: {}\n", group.index_name));
                        }
                        content.push_str(&format!("--- {old_raw}\n"));
                        content.push_str(&format!("+++ {new_raw}\n"));
                    }
                    content.push_str(&format!(
                        "@@ -{} +{} @@{}\n",
                        range_str(h.old_start + rec.out_offset, h.old_count),
                        range_str(h.new_start + rec.out_offset, h.new_count),
                        h.func_context
                    ));
                    let mut li2 = 0usize;
                    while li2 < h.lines.len() {
                        if h.lines[li2].tag == ' ' {
                            content.push_str(&format!(" {}\n", h.lines[li2].text));
                            li2 += 1;
                            continue;
                        }
                        let mut minus_lines = String::new();
                        let mut plus_lines = String::new();
                        while li2 < h.lines.len() && h.lines[li2].tag != ' ' {
                            if h.lines[li2].tag == '-' {
                                minus_lines.push_str(&format!("-{}\n", h.lines[li2].text));
                            } else {
                                plus_lines.push_str(&format!("+{}\n", h.lines[li2].text));
                            }
                            li2 += 1;
                        }
                        content.push_str(&minus_lines);
                        content.push_str(&plus_lines);
                    }
                    if h.old_no_newline || h.new_no_newline {
                        content.push_str("\\ No newline at end of file\n");
                    }
                } else {
                    if first {
                        if !group.index_name.is_empty() {
                            content.push_str(&format!("Index: {}\n", group.index_name));
                        }
                        content.push_str(&format!(
                            "*** {}\n",
                            if old_raw.is_empty() { &target } else { old_raw }
                        ));
                        content.push_str(&format!(
                            "--- {}\n",
                            if new_raw.is_empty() { &target } else { new_raw }
                        ));
                    }
                    content.push_str(&format!("***************{}\n", h.func_context));
                    let mut ofirst = h.ctx_old_first;
                    let mut ocount = h.ctx_old_count;
                    let mut nfirst = h.ctx_new_first;
                    let mut ncount = h.ctx_new_count;
                    let mut synth_old = Vec::new();
                    let mut synth_new = Vec::new();
                    let (osec, nsec) = if h.ctx_old.is_empty()
                        && h.ctx_new.is_empty()
                        && ocount == 0
                        && ncount == 0
                    {
                        ofirst = h.old_start;
                        ocount = h.old_count;
                        nfirst = h.new_start;
                        ncount = h.new_count;
                        // A pure change pair on both sides is "!" in context
                        // rejects; one-sided runs keep "-"/"+" (GNU probe).
                        let pair = h.lines.iter().any(|l| l.tag == '-')
                            && h.lines.iter().any(|l| l.tag == '+');
                        for l in &h.lines {
                            match l.tag {
                                '-' => synth_old.push(SecLine {
                                    tag: if pair { '!' } else { '-' },
                                    text: l.text.clone(),
                                }),
                                '+' => synth_new.push(SecLine {
                                    tag: if pair { '!' } else { '+' },
                                    text: l.text.clone(),
                                }),
                                _ => {
                                    synth_old.push(SecLine {
                                        tag: ' ',
                                        text: l.text.clone(),
                                    });
                                    synth_new.push(SecLine {
                                        tag: ' ',
                                        text: l.text.clone(),
                                    });
                                }
                            }
                        }
                        (&synth_old, &synth_new)
                    } else {
                        (&h.ctx_old, &h.ctx_new)
                    };
                    content.push_str(&format!(
                        "*** {} ****\n",
                        ctx_range(ofirst + rec.out_offset, ocount)
                    ));
                    for l in osec {
                        content.push_str(&format!("{} {}\n", l.tag, l.text));
                    }
                    content.push_str(&format!(
                        "--- {} ----\n",
                        ctx_range(nfirst + rec.out_offset, ncount)
                    ));
                    for l in nsec {
                        content.push_str(&format!("{} {}\n", l.tag, l.text));
                    }
                }
            }
            content
        };

        let rej_path = if !reject_file_opt.is_empty() {
            reject_file_opt.clone()
        } else if output_file.is_empty() {
            format!("{target}.rej")
        } else {
            format!("{output_file}.rej")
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
                    summary_text(failed, group.hunks.len(), skip_rest),
                    if write_rej {
                        format!(
                            " -- saving rejects to file {}",
                            quote_name(&rej_path, quoting_style)
                        )
                    } else {
                        String::new()
                    }
                );
            }
        }

        if skip_rest {
            continue;
        }

        if set_time && st.exists && !creation && !dry_run && !silent {
            let old_raw = if flipped {
                &group.new_header_raw
            } else {
                &group.old_header_raw
            };
            let mismatch_time = match (
                header_epoch(old_raw),
                fs::metadata(fsutil::resolve(ctx, &target))
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64),
            ) {
                (Some(want), Some(have)) => want != have,
                _ => false,
            };
            if mismatch_time {
                let _ = writeln!(
                    io.stdout,
                    "Not setting time of file {} (time mismatch)",
                    quote_name(&target, quoting_style)
                );
            }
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
        if !output_file.is_empty() {
            combined_out.push_str(&content);
        } else if !dry_run {
            let empty_out = st.out.is_empty();
            if empty_out && (remove_empty_output || deletion) {
                if st.exists {
                    let _ = fs::remove_file(fsutil::resolve(ctx, &target));
                    if verbose && !silent {
                        let _ = writeln!(io.stdout, "patch: removed empty file '{target}'");
                    }
                }
            } else if !write_file_raw(ctx, &target, &content) {
                let _ = writeln!(io.stderr, "patch: cannot write to file '{target}'");
                return Ok(2);
            }
        }
    }

    if !output_file.is_empty() && !dry_run {
        if output_file == "-" {
            let _ = write!(io.stdout, "{combined_out}");
        } else if !write_file_raw(ctx, &output_file, &combined_out) {
            let _ = writeln!(io.stderr, "patch: cannot write to file '{output_file}'");
            return Ok(2);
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

    Ok(if failed_total > 0 || merge_conflict {
        1
    } else {
        0
    })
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
    fn conditional_replacement_groups_adjacent_lines() {
        let sc = ScratchCtx::new("patch-conditional");
        fs::write(sc.path("src"), "a\nb\nc\n").unwrap();
        let diff = "--- src\n+++ src\n@@ -1,3 +1,3 @@\n-a\n-b\n+x\n+y\n c\n";
        let (rc, out, _) = run_in(&sc, &["--quoting-style=locale", "-D", "TEST", "src"], diff);
        assert_eq!(rc, 0);
        assert_eq!(out, "patching file 'src'\n");
        assert_eq!(fs::read(sc.path("src")).unwrap(), b"#ifndef TEST\na\nb\n#else\nx\ny\n#endif\nc\n");
    }

    #[test]
    fn invalid_options_and_quoting_styles_prefix_the_help_hint() {
        let sc = ScratchCtx::new("patch-hint");
        for arg in ["-q", "--bogus", "-Y", "--quoting-style=bogus"] {
            let (rc, out, err) = run_in(&sc, &[arg], "");
            assert_eq!(rc, 2, "{arg}");
            assert!(out.is_empty());
            assert!(err.ends_with("\npatch: Try 'patch --help' for more information.\n"), "{err}");
        }
    }

    #[test]
    fn sccs_discovery_respects_get_and_output_file() {
        let sc = ScratchCtx::new("patch-sccs");
        fs::create_dir(sc.path("SCCS")).unwrap();
        fs::write(sc.path("SCCS/s.v.c"), "").unwrap();
        let diff = "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n";
        for (args, expected) in [
            (&["--dry-run", "-g1", "v.c"][..], "get -e ./SCCS/s.v.c"),
            (&["--dry-run", "-g1", "-o", "out", "v.c"], "get ./SCCS/s.v.c"),
        ] {
            let (rc, _, err) = run_in(&sc, args, diff);
            assert_eq!(rc, 2);
            assert!(err.contains(expected), "{err}");
        }
        let (_, _, err) = run_in(&sc, &["--dry-run", "-g1", "-g0", "v.c"], diff);
        assert!(!err.contains("invoke 'get"));
        assert!(!sc.path("v.c").exists());
        assert!(!sc.path("out").exists());
    }

    #[test]
    fn vcs_dry_run_and_debug_options() {
        let sc = ScratchCtx::new("patch-vcs");
        fs::create_dir(sc.path("RCS")).unwrap();
        fs::write(sc.path("RCS/v.c,v"), "").unwrap();
        let diff = "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n";
        let (rc, _, err) = run_in(&sc, &["--dry-run", "-g1", "v.c"], diff);
        assert_eq!(rc, 2);
        assert!(err.contains("invoke 'co -l v.c'"), "{err}");
        assert!(!sc.path("v.c").exists());
        fs::write(sc.path("v.c"), "a\n").unwrap();
        let (rc, out, err) = run_in(&sc, &["-m", "-x3", "--dry-run", "v.c"], diff);
        assert_eq!(rc, 0);
        assert!(out.contains("Offset changing from 0 to 0"));
        assert_eq!(err, "0 * 1,1\n1 - |a\n2 = 1,1\n3 + |b\n4 ^\n");
        assert_eq!(run_in(&sc, &["--debug=bad"], diff).0, 2);
    }

    #[cfg(unix)]
    #[test]
    fn following_a_link_requires_opt_in() {
        let sc = ScratchCtx::new("patch-follow");
        fs::write(sc.path("orig"), "a\n").unwrap();
        std::os::unix::fs::symlink("orig", sc.path("sym")).unwrap();
        let diff = "--- sym\n+++ sym\n@@ -1 +1 @@\n-a\n+b\n";
        assert_eq!(run_in(&sc, &["sym"], diff).0, 1);
        assert_eq!(fs::read(sc.path("orig")).unwrap(), b"a\n");
        assert_eq!(run_in(&sc, &["--follow-symlinks", "sym"], diff).0, 0);
        assert_eq!(fs::read(sc.path("orig")).unwrap(), b"b\n");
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

    // Multi-hunk splice regressions.  Expected content was captured from GNU
    // patch 2.7.6 on the same inputs (see the wave3 report for the transcript).
    // A `@@ -N,0 ...` header means "append after N" (GNU pch.c:1661-1663 bumps
    // p_first for a null range), so every hunk after the first insertion used
    // to splice one line low; the second case is the silent-corruption shape
    // (wrong bytes, rc 0) and the third the index-out-of-bounds panic.

    #[test]
    fn two_insertion_hunks_append_after_their_header_line() {
        let sc = ScratchCtx::new("patch-insert-splice");
        let base: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        std::fs::write(sc.path("f.txt"), &base).unwrap();
        let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -5,0 +6,1 @@\n+A\n@@ -12,0 +13,1 @@\n+B\n";
        let (rc, out, err) = run_in(&sc, &["-p1"], diff);
        assert_eq!(rc, 0, "stdout: {out} stderr: {err}");
        let want: String = (1..=20)
            .map(|i| {
                let mut line = format!("l{i}\n");
                if i == 5 {
                    line.push_str("A\n");
                }
                if i == 12 {
                    line.push_str("B\n");
                }
                line
            })
            .collect();
        assert_eq!(std::fs::read_to_string(sc.path("f.txt")).unwrap(), want);
    }

    #[test]
    fn edit_hunk_then_insertion_hunk_keeps_its_line() {
        let sc = ScratchCtx::new("patch-insert-after-edit");
        let base: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        std::fs::write(sc.path("f.txt"), &base).unwrap();
        let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -4,1 +4,1 @@\n-l4\n+L4\n@@ -12,0 +12,1 @@\n+B\n";
        let (rc, out, err) = run_in(&sc, &["-p1"], diff);
        assert_eq!(rc, 0, "stdout: {out} stderr: {err}");
        // GNU inserts after the *original* line 12, i.e. before l13.
        let want: String = (1..=20)
            .map(|i| {
                let mut line = if i == 4 {
                    "L4\n".to_string()
                } else {
                    format!("l{i}\n")
                };
                if i == 12 {
                    line.push_str("B\n");
                }
                line
            })
            .collect();
        assert_eq!(std::fs::read_to_string(sc.path("f.txt")).unwrap(), want);
    }

    #[test]
    fn insertion_past_eof_appends_without_panicking() {
        let sc = ScratchCtx::new("patch-insert-past-eof");
        std::fs::write(sc.path("f.txt"), "l1\nl2\nl3\n").unwrap();
        let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -100,0 +101,1 @@\n+X\n";
        let (rc, out, err) = run_in(&sc, &["-p1"], diff);
        assert_eq!(rc, 0, "stdout: {out} stderr: {err}");
        assert_eq!(
            std::fs::read_to_string(sc.path("f.txt")).unwrap(),
            "l1\nl2\nl3\nX\n"
        );
    }

    #[test]
    fn misordered_hunk_fails_instead_of_rewriting_the_prefix() {
        let sc = ScratchCtx::new("patch-misordered");
        let base: String = (1..=12).map(|i| format!("l{i}\n")).collect();
        std::fs::write(sc.path("f.txt"), &base).unwrap();
        // Hunk 1 edits line 5; hunk 2 claims to insert after line 3, which is
        // already behind the frozen prefix.  GNU says "misordered hunks!" and
        // fails the hunk rather than silently splicing at copy_ptr.
        let diff = "--- a/f.txt\n+++ b/f.txt\n@@ -5,1 +5,1 @@\n-l5\n+L5\n@@ -3,0 +6,1 @@\n+X\n";
        let (rc, out, _) = run_in(&sc, &["-p1", "-f"], diff);
        assert_eq!(rc, 1);
        assert!(out.contains("misordered hunks! output would be garbled"));
        assert!(out.contains("Hunk #2 FAILED at 4."));
        assert!(out.contains("1 out of 2 hunks FAILED"));
        let want: String = (1..=12)
            .map(|i| {
                if i == 5 {
                    "L5\n".to_string()
                } else {
                    format!("l{i}\n")
                }
            })
            .collect();
        assert_eq!(std::fs::read_to_string(sc.path("f.txt")).unwrap(), want);
        let rej = std::fs::read_to_string(sc.path("f.txt.rej")).unwrap();
        assert!(rej.contains("@@ -3,0 +6 @@"), "reject header: {rej}");
    }

    // ---- #1968 residuals --------------------------------------------------
    // Expected values are GNU patch 2.7.6's bytes on the WSL oracle
    // (`patch --version`: "GNU patch 2.7.6"), captured 2026-12-16.

    const FX_DIFF: &str = "--- f\n+++ f\n@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";

    fn fx(sc: &ScratchCtx) {
        std::fs::write(sc.path("f"), "a\nb\nc\n").unwrap();
        std::fs::write(sc.path("p.diff"), FX_DIFF).unwrap();
    }

    #[test]
    fn short_g_and_m_are_the_long_forms() {
        // Oracle: `patch -g 1 -i p.diff` and `patch -m -i p.diff` both
        // answer "patching file f" with status 0, like --get=1 and --merge.
        let sc = ScratchCtx::new("patch-1968-short");
        fx(&sc);
        let (rc, out, err) = run_in(&sc, &["-g", "1", "-i", "p.diff"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "patching file f\n");
        assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nB\nc\n");

        fx(&sc);
        let (rc, out, err) = run_in(&sc, &["-m", "-i", "p.diff"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "patching file f\n");
        assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nB\nc\n");
    }

    #[test]
    fn help_is_the_gnu_text() {
        // Oracle: `patch --help` is 2956 bytes and never lists a -q or a
        // -v/--verbose (the port's old text listed both).
        let sc = ScratchCtx::new("patch-1968-help");
        let (rc, out, err) = run_in(&sc, &["--help"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out.len(), 2956);
        assert!(
            out.starts_with(
                "Usage: patch [OPTION]... [ORIGFILE [PATCHFILE]]\n\nInput options:\n\n"
            ),
            "{out}"
        );
        assert!(
            out.ends_with("Report bugs to <bug-patch@gnu.org>.\n"),
            "{out}"
        );
        for line in [
            "  -s  --quiet  --silent  Work silently unless an error occurs.\n",
            "  -g NUM  --get=NUM  Get files from RCS etc. if positive; ask if negative.\n",
            "  --merge  Merge using conflict markers instead of creating reject files.\n",
            "  -B PREFIX  --prefix=PREFIX  Prepend PREFIX to backup file names.\n",
            "  -Y PREFIX  --basename-prefix=PREFIX  Prepend PREFIX to backup file basenames.\n",
            "  -Z  --set-utc  Set times of patched files, assuming diff uses UTC (GMT).\n",
            "  -v  --version  Output version info.\n",
        ] {
            assert!(out.contains(line), "missing {line:?} in {out}");
        }
        assert!(!out.contains("  -q, --quiet"), "{out}");
        assert!(!out.contains("-v, --verbose"), "{out}");
    }

    #[test]
    fn debug_and_get_values_must_be_numbers() {
        // Oracle: `-x -i p.diff` -> "patch: **** debugging option -i is not
        // a number", status 2, and nothing else; `--get -i p.diff` the same
        // shape with "get option value". No `Try` line follows either.
        let sc = ScratchCtx::new("patch-1968-num");
        fx(&sc);
        let (rc, out, err) = run_in(&sc, &["-x", "-i", "p.diff"], "");
        assert_eq!(rc, 2);
        assert_eq!(out, "");
        assert_eq!(err, "patch: **** debugging option -i is not a number\n");

        let (rc, out, err) = run_in(&sc, &["--get", "-i", "p.diff"], "");
        assert_eq!(rc, 2);
        assert_eq!(out, "");
        assert_eq!(err, "patch: **** get option value -i is not a number\n");
        assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nb\nc\n");
    }

    #[test]
    fn option_errors_precede_later_help_version_and_replacements() {
        let sc = ScratchCtx::new("patch-1968-order");
        fx(&sc);
        for (bad, good, error) in [
            (
                "-gbad",
                "-g0",
                "patch: **** get option value bad is not a number\n",
            ),
            (
                "-xbad",
                "-x0",
                "patch: **** debugging option bad is not a number\n",
            ),
            (
                "--quoting-style=bad",
                "--quoting-style=shell",
                concat!(
                    "patch: invalid argument 'bad' for 'quoting style'\n",
                    "patch: Try 'patch --help' for more information.\n"
                ),
            ),
        ] {
            for next in ["--help", "--version", "--unknown", good] {
                let args = [bad, next, "-i", "p.diff"];
                assert_eq!(
                    run_in(&sc, &args, ""),
                    (2, String::new(), error.to_string()),
                    "{args:?}"
                );
                assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"a\nb\nc\n");
            }
            for first in ["--help", "--version"] {
                assert_eq!(run_in(&sc, &[first, bad], ""), run_in(&sc, &[first], ""));
            }
        }
    }

    #[test]
    fn first_bad_value_wins_across_option_kinds() {
        let sc = ScratchCtx::new("patch-1968-mixed");
        let cases = [
            (
                "-pbad",
                "-p0",
                "patch: **** strip count bad is not a number\n",
            ),
            ("-F-1", "-F0", "patch: **** fuzz factor -1 is negative\n"),
            (
                "--get=bogus",
                "-g0",
                "patch: **** get option value bogus is not a number\n",
            ),
            (
                "-xbad",
                "-x0",
                "patch: **** debugging option bad is not a number\n",
            ),
            (
                "--reject-format=bad",
                "--reject-format=context",
                "patch: Try 'patch --help' for more information.\n",
            ),
            ("--prefix=", "-Bbak", "patch: **** backup prefix is empty\n"),
            (
                "--basename-prefix=",
                "-Ybak",
                "patch: **** backup basename prefix is empty\n",
            ),
        ];
        for (first, replacement, message) in cases {
            let later = cases.iter().map(|case| case.0).chain([
                replacement,
                "--help",
                "--quoting-style=bad",
            ]);
            for second in later {
                let args = ["--dry-run", first, second];
                assert_eq!(
                    run_in(&sc, &args, ""),
                    (2, String::new(), message.to_owned()),
                    "{args:?}"
                );
            }
        }
    }

    #[test]
    fn signed_option_values_use_gnu_int_bounds_and_quoting() {
        let sc = ScratchCtx::new("patch-1968-int");
        for (opt, label) in [
            ("--get", "get option value"),
            ("--debug", "debugging option"),
        ] {
            for (value, diagnostic) in [
                ("bad word", "'bad word' is not a number"),
                ("a'b", "\"a'b\" is not a number"),
                ("a=b", "'a=b' is not a number"),
                ("b#", "b# is not a number"),
                ("中", "中 is not a number"),
                ("", "'' is not a number"),
                ("2147483648", "2147483648 is too large"),
                ("-2147483649", "-2147483649 is too large"),
                ("2147483648x", "2147483648x is too large"),
            ] {
                let args = [opt, value, "--dry-run"];
                assert_eq!(
                    run_in(&sc, &args, ""),
                    (
                        2,
                        String::new(),
                        format!("patch: **** {label} {diagnostic}\n")
                    ),
                    "{args:?}"
                );
            }
            for valid in ["-2147483648", "-1", "+1", "2147483647"] {
                let args = [opt, valid, "--help"];
                assert_eq!(
                    run_in(&sc, &args, ""),
                    run_in(&sc, &["--help"], ""),
                    "{args:?}"
                );
            }
        }
    }

    #[test]
    fn quoting_style_is_an_argmatch_word() {
        // Oracle (gnulib argmatch): an empty word is ambiguous, an unknown
        // one invalid, an unambiguous abbreviation is the word.
        let sc = ScratchCtx::new("patch-1968-quote");
        fx(&sc);
        let (rc, out, err) = run_in(&sc, &["--quoting-style=", "-i", "p.diff"], "");
        assert_eq!(rc, 2);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "patch: ambiguous argument '' for 'quoting style'\npatch: Try 'patch --help' for more information.\n"
        );

        let (rc, out, err) = run_in(&sc, &["--quoting-style=she", "-i", "p.diff"], "");
        assert_eq!(rc, 2);
        assert_eq!(out, "");
        assert!(
            err.starts_with("patch: ambiguous argument 'she' for 'quoting style'\n"),
            "{err}"
        );

        let (rc, _out, err) = run_in(&sc, &["--quoting-style=bogus", "-i", "p.diff"], "");
        assert_eq!(rc, 2);
        assert_eq!(
            err,
            "patch: invalid argument 'bogus' for 'quoting style'\npatch: Try 'patch --help' for more information.\n"
        );

        let (rc, out, err) = run_in(&sc, &["--quoting-style=shell-a", "-i", "p.diff"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "patching file 'f'\n");

        fx(&sc);
        let (rc, out, err) = run_in(&sc, &["--quoting-style=clo", "-i", "p.diff"], "");
        assert_eq!(rc, 0, "err={err}");
        assert_eq!(out, "patching file \"f\"\n");
    }

    #[test]
    fn repeated_quoting_style_checks_every_word_before_writing() {
        let sc = ScratchCtx::new("patch-1968-repeat");
        fx(&sc);
        for (first, message) in [
            ("--quoting-style=bogus", "invalid argument 'bogus'"),
            ("--quoting-style=she", "ambiguous argument 'she'"),
        ] {
            let args = [first, "--quoting-style=shell", "-i", "p.diff"];
            let (rc, out, err) = run_in(&sc, &args, "");
            assert_eq!(rc, 2);
            assert!(out.is_empty());
            assert!(err.starts_with(&format!("patch: {message} for 'quoting style'")));
            assert_eq!(std::fs::read(sc.path("f")).unwrap(), b"a\nb\nc\n");
        }
        let args = [
            "--quoting-style=literal",
            "--quoting-style=shell-a",
            "-i",
            "p.diff",
        ];
        let (rc, out, err) = run_in(&sc, &args, "");
        assert_eq!(rc, 0, "{err}");
        assert_eq!(out, "patching file 'f'\n");
    }

    #[test]
    fn master_lookup_in_a_subdirectory_uses_forward_slashes() {
        for (master, expected) in [
            ("sub/RCS/v.c,v", "co -l sub/v.c"),
            ("sub/SCCS/s.v.c", "get -e sub/SCCS/s.v.c"),
        ] {
            let hint = version_controlled_command("sub/v.c", true, |path| path == master);
            assert_eq!(hint.as_deref(), Some(expected));
        }
    }

    #[cfg(unix)]
    #[test]
    fn master_lookup_preserves_literal_backslashes() {
        let name = r"weird\name";
        for master in [r"RCS/weird\name", r"RCS/weird\name,v", r"SCCS/s.weird\name"] {
            assert!(
                version_controlled_command(name, true, |path| path == master).is_some(),
                "missed {master}"
            );
        }
        assert!(version_controlled_command(name, true, |path| path == "RCS/weird/name").is_none());
    }

    #[test]
    fn get_dry_run_checks_header_masters_before_batch_skip() {
        let diff = "--- old\n+++ new\n@@ -1 +1 @@\n-a\n+b\n";
        let sc = ScratchCtx::new("patch-1968-header");
        std::fs::write(sc.path("new,v"), "").unwrap();
        let args = ["--dry-run", "--get=1", "--batch"];
        let (rc, out, err) = run_in(&sc, &args, diff);
        assert_eq!(rc, 2);
        assert!(out.is_empty());
        assert_eq!(err, "patch: **** can't do dry run on nonexistent version-controlled file new; invoke 'co -l new' and try again\n");
        assert!(!sc.path("new").exists());

        let (rc, _, err) = run_in(&sc, &["--dry-run", "--get=0", "--batch"], diff);
        assert_eq!(rc, 1);
        assert!(err.is_empty());
        std::fs::write(sc.path("old"), "a\n").unwrap();
        let (rc, out, err) = run_in(&sc, &args, diff);
        assert_eq!(rc, 0, "{err}");
        assert_eq!(out, "checking file old\n");
        assert_eq!(std::fs::read(sc.path("old")).unwrap(), b"a\n");
    }

    #[test]
    fn get_dry_run_quotes_the_hint_independently_of_the_file_style() {
        let diff = "--- v c\t2020-01-01\n+++ v c\t2020-01-02\n@@ -1 +1 @@\n-a\n+b\n";
        for (master, hint) in [
            ("RCS/v c,v", "co -l 'v c'"),
            ("SCCS/s.v c", "get -e './SCCS/s.v c'"),
        ] {
            let sc = ScratchCtx::new("patch-1968-spaces");
            let path = sc.path(master);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, "").unwrap();
            for (style, file) in [("shell", "'v c'"), ("literal", "v c"), ("c", "\"v c\"")] {
                let opt = format!("--quoting-style={style}");
                let mut args = vec!["--dry-run", "--get=1", "--batch", opt.as_str()];
                for explicit in [false, true] {
                    if explicit {
                        args.push("v c");
                    }
                    let (rc, out, err) = run_in(&sc, &args, diff);
                    assert_eq!(rc, 2);
                    assert!(out.is_empty());
                    assert_eq!(err, format!("patch: **** can't do dry run on nonexistent version-controlled file {file}; invoke '{hint}' and try again\n"));
                    assert!(!sc.path("v c").exists());
                }
            }
        }
    }

    #[test]
    fn get_dry_run_stops_on_a_version_controlled_file() {
        // Oracle (`patch --get=1 --dry-run v.c v.diff` on a missing v.c):
        //   RCS/v.c,v or v.c,v -> "patch: **** can't do dry run on
        //     nonexistent version-controlled file v.c; invoke 'co -l v.c'
        //     and try again", status 2, nothing on stdout
        //   SCCS/s.v.c -> the same with "invoke 'get -e ./SCCS/s.v.c'"
        // (Without a master the oracle dry-runs the hunk, status 1; the
        // port's answer there is a separate, older divergence.)
        let diff = "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n";
        for (masters, invoke) in [
            (vec!["RCS/v.c,v"], "co -l v.c"),
            (vec!["v.c,v"], "co -l v.c"),
            (vec!["SCCS/s.v.c"], "get -e ./SCCS/s.v.c"),
        ] {
            let sc = ScratchCtx::new("patch-1968-get");
            std::fs::write(sc.path("v.diff"), diff).unwrap();
            for master in &masters {
                let path = sc.path(master);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, "").unwrap();
            }
            let (rc, out, err) = run_in(&sc, &["--get=1", "--dry-run", "v.c", "v.diff"], "");
            assert_eq!(rc, 2, "masters {masters:?}: err={err}");
            assert_eq!(out, "", "masters {masters:?}");
            assert_eq!(
                err,
                format!(
                    "patch: **** can't do dry run on nonexistent version-controlled file v.c; invoke '{invoke}' and try again\n"
                ),
                "masters {masters:?}"
            );
            assert!(!sc.path("v.c").exists(), "masters {masters:?}");
        }
    }

    #[test]
    fn usage_errors_carry_the_program_name() {
        // Oracle: GNU patch prefixes its hint, unlike coreutils:
        // `patch -q -i p.diff` and `patch --reject-format=bogus -i p.diff`.
        let sc = ScratchCtx::new("patch-1968-usage");
        fx(&sc);
        let (rc, out, err) = run_in(&sc, &["-q", "-i", "p.diff"], "");
        assert_eq!(rc, 2);
        assert_eq!(out, "");
        assert_eq!(
            err,
            "patch: invalid option -- 'q'\npatch: Try 'patch --help' for more information.\n"
        );

        let (rc, out, err) = run_in(&sc, &["--reject-format=bogus", "-i", "p.diff"], "");
        assert_eq!(rc, 2);
        assert_eq!(out, "");
        assert_eq!(err, "patch: Try 'patch --help' for more information.\n");
        assert_eq!(std::fs::read_to_string(sc.path("f")).unwrap(), "a\nb\nc\n");
    }

    /// The strings #1968 added or changed are reached through their catalog
    /// keys: an injected entry replaces the English text, while the bindings
    /// still carry the values. Without a catalog every line is GNU's byte
    /// for byte (the pins above).
    #[test]
    fn catalog_entries_reach_the_keyed_strings() {
        use winux_core::host::MapHost;
        use winux_core::{Ctx, MapEnv};

        let sc = ScratchCtx::new("patch-1968-i18n");
        fx(&sc);
        std::fs::create_dir_all(sc.path("RCS")).unwrap();
        std::fs::write(sc.path("RCS/v.c,v"), "").unwrap();
        std::fs::write(sc.path("v.diff"), "--- v.c\n+++ v.c\n@@ -1 +1 @@\n-a\n+b\n").unwrap();
        let mut host = MapHost::default();
        for (key, text) in [
            ("command.patch.usage", "USAGE-ZH"),
            (
                "command.patch.error.debug_option_not_number",
                "[dbg {value}]",
            ),
            ("command.patch.error.get_option_not_number", "[get {value}]"),
            (
                "command.patch.error.invalid_quoting_style",
                "[invalid {value}]",
            ),
            (
                "command.patch.error.ambiguous_quoting_style",
                "[ambiguous {value}]",
            ),
            (
                "command.patch.error.get_dry_run_version_controlled",
                "[dry {file} -> {invoke}]",
            ),
            ("common.try_help", "[try {prog}]"),
        ] {
            host.messages.insert(key.to_string(), text.to_string());
        }
        let env = MapEnv::new();
        let ctx = Ctx::with_host(sc.dir.clone(), &env, &host);
        let run = |args: &[&str]| {
            let mut io = MemIo::new("");
            let argv: Vec<OsString> = args.iter().map(Into::into).collect();
            let rc = patch_cmd(&argv, &mut io.split(), &ctx).unwrap();
            (rc, io.out(), io.err())
        };
        let hint = "patch: [try patch]\n";

        assert_eq!(run(&["--help"]), (0, "USAGE-ZH".to_string(), String::new()));
        assert_eq!(
            run(&["-x", "-i", "p.diff"]),
            (2, String::new(), "[dbg -i]\n".to_string())
        );
        assert_eq!(
            run(&["--get", "-i", "p.diff"]),
            (2, String::new(), "[get -i]\n".to_string())
        );
        assert_eq!(
            run(&["--quoting-style=bogus", "-i", "p.diff"]),
            (2, String::new(), format!("patch: [invalid bogus]\n{hint}"))
        );
        assert_eq!(
            run(&["--quoting-style=she", "-i", "p.diff"]),
            (2, String::new(), format!("patch: [ambiguous she]\n{hint}"))
        );
        assert_eq!(
            run(&["--reject-format=bogus", "-i", "p.diff"]),
            (2, String::new(), hint.to_string())
        );
        assert_eq!(
            run(&["--get=1", "--dry-run", "v.c", "v.diff"]),
            (2, String::new(), "[dry v.c -> co -l v.c]\n".to_string())
        );
    }
}
