//! `diff` output styles: ports of GNU diffutils 3.10 `util.c` (line
//! printing, colors, number ranges, `analyze_hunk`), `normal.c`,
//! `context.c`, `ed.c`, `ifdef.c` and `side.c`.

use std::io::Write;

use winux_core::{tr, Ctx};

use super::{ColorsStyle, Opts, Session, Style};
use crate::diff_engine::{c_isspace, Change, Comparison, Side, WhiteSpace};

/// GNU `enum changes`.
pub(crate) const OLD: u8 = 1;
pub(crate) const NEW: u8 = 2;
pub(crate) const CHANGED: u8 = 3;

const CHANGE_LETTER: [u8; 4] = [0, b'd', b'a', b'c'];

/// GNU `analyze_hunk` result.
pub(crate) struct HunkInfo {
    pub changes: u8,
    pub first0: isize,
    pub last0: isize,
    pub first1: isize,
    pub last1: isize,
}

fn regexps_match(regexps: &[winux_regex::Regex], text: &[u8]) -> bool {
    regexps.iter().any(|r| r.find_at_bytes(text, 0).is_some())
}

/// GNU `analyze_hunk`: line ranges of a hunk and whether its changes are
/// all ignorable under `-B` / `-I`.
pub(crate) fn analyze_hunk(opts: &Opts, cmp: &Comparison<'_>, hunk: &[Change]) -> HunkInfo {
    let mut trivial = opts.ignore_blank_lines || !opts.ignore_regexps.is_empty();
    // 0: ignore empty lines; usize::MAX: never ignore a line for its length.
    let trivial_length = if opts.ignore_blank_lines {
        0
    } else {
        usize::MAX
    };
    let ws = opts.equivalence.white_space;
    let skip_white_space = opts.ignore_blank_lines && WhiteSpace::TrailingSpace <= ws;
    let skip_leading_white_space = skip_white_space && WhiteSpace::SpaceChange <= ws;

    let mut show_from = 0isize;
    let mut show_to = 0isize;
    let first0 = hunk[0].line0;
    let first1 = hunk[0].line1;
    let mut l0 = first0 - 1;
    let mut l1 = first1 - 1;
    for next in hunk {
        l0 = next.line0 + next.deleted - 1;
        l1 = next.line1 + next.inserted - 1;
        show_from += next.deleted;
        show_to += next.inserted;
        for (side, from, to) in [
            (&cmp.files[0], next.line0, l0),
            (&cmp.files[1], next.line1, l1),
        ] {
            let mut i = from;
            while i <= to && trivial {
                let line = side.line(i);
                let body = line.strip_suffix(b"\n").unwrap_or(line);
                let mut p = 0usize;
                if skip_white_space {
                    while p < body.len() {
                        if !c_isspace(body[p]) {
                            if !skip_leading_white_space {
                                p = 0;
                            }
                            break;
                        }
                        p += 1;
                    }
                }
                if body.len() - p != trivial_length
                    && (opts.ignore_regexps.is_empty()
                        || !regexps_match(&opts.ignore_regexps, body))
                {
                    trivial = false;
                }
                i += 1;
            }
        }
    }
    let changes = if trivial {
        0
    } else {
        (if show_from != 0 { OLD } else { 0 }) | (if show_to != 0 { NEW } else { 0 })
    };
    HunkInfo {
        changes,
        first0,
        last0: l0,
        first1,
        last1: l1,
    }
}

// ---------------------------------------------------------------------------
// Colors (util.c)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ColorContext {
    Header,
    Add,
    Delete,
    Reset,
    LineNumber,
}

/// GNU `color_indicator`: lc, rc, ec, rs, hd, ad, de, ln.
#[derive(Clone)]
struct Indicators {
    seq: [Vec<u8>; 8],
}

const INDICATOR_NAMES: [&[u8; 2]; 8] = [b"lc", b"rc", b"ec", b"rs", b"hd", b"ad", b"de", b"ln"];
const C_LEFT: usize = 0;
const C_RIGHT: usize = 1;
const C_RESET: usize = 3;
const C_HEADER: usize = 4;
const C_ADD: usize = 5;
const C_DELETE: usize = 6;
const C_LINE: usize = 7;

impl Indicators {
    fn defaults() -> Indicators {
        Indicators {
            seq: [
                b"\x1b[".to_vec(),
                b"m".to_vec(),
                Vec::new(),
                b"0".to_vec(),
                b"1".to_vec(),
                b"32".to_vec(),
                b"31".to_vec(),
                b"36".to_vec(),
            ],
        }
    }
}

/// gnulib/GNU `get_funky_string`: decode one `--palette` value. Stops at
/// `:` / end (and `=` when `equals_end`); `None` on a malformed escape.
fn get_funky_string(p: &[u8], pos: &mut usize, equals_end: bool) -> Option<Vec<u8>> {
    #[derive(PartialEq)]
    enum St {
        Gnd,
        Backslash,
        Octal,
        Hex,
        Caret,
    }
    let at = |i: usize| p.get(i).copied().unwrap_or(0);
    let mut out = Vec::new();
    let mut num: u8 = 0;
    let mut st = St::Gnd;
    loop {
        match st {
            St::Gnd => match at(*pos) {
                b':' | 0 => return Some(out),
                b'\\' => {
                    st = St::Backslash;
                    *pos += 1;
                }
                b'^' => {
                    st = St::Caret;
                    *pos += 1;
                }
                b'=' if equals_end => return Some(out),
                c => {
                    out.push(c);
                    *pos += 1;
                }
            },
            St::Backslash => {
                let c = at(*pos);
                match c {
                    b'0'..=b'7' => {
                        st = St::Octal;
                        num = c - b'0';
                    }
                    b'x' | b'X' => {
                        st = St::Hex;
                        num = 0;
                    }
                    b'a' => num = 7,
                    b'b' => num = 8,
                    b'e' => num = 27,
                    b'f' => num = 12,
                    b'n' => num = b'\n',
                    b'r' => num = b'\r',
                    b't' => num = b'\t',
                    b'v' => num = 11,
                    b'?' => num = 127,
                    b'_' => num = b' ',
                    0 => return None,
                    other => num = other,
                }
                if st == St::Backslash {
                    out.push(num);
                    st = St::Gnd;
                }
                *pos += 1;
            }
            St::Octal => {
                let c = at(*pos);
                if !(b'0'..=b'7').contains(&c) {
                    out.push(num);
                    st = St::Gnd;
                } else {
                    num = (num << 3).wrapping_add(c - b'0');
                    *pos += 1;
                }
            }
            St::Hex => {
                let c = at(*pos);
                let digit = match c {
                    b'0'..=b'9' => Some(c - b'0'),
                    b'a'..=b'f' => Some(c - b'a' + 10),
                    b'A'..=b'F' => Some(c - b'A' + 10),
                    _ => None,
                };
                match digit {
                    Some(d) => {
                        num = (num << 4).wrapping_add(d);
                        *pos += 1;
                    }
                    None => {
                        out.push(num);
                        st = St::Gnd;
                    }
                }
            }
            St::Caret => {
                let c = at(*pos);
                st = St::Gnd;
                if (b'@'..=b'~').contains(&c) {
                    out.push(c & 0o37);
                    *pos += 1;
                } else if c == b'?' {
                    out.push(127);
                    *pos += 1;
                } else {
                    return None;
                }
            }
        }
    }
}

/// GNU `parse_diff_color`. `Err` carries the unrecognized indicator label
/// (if that is why the parse failed).
fn parse_palette(p: &[u8]) -> Result<Indicators, Option<String>> {
    let mut ind = Indicators::defaults();
    let at = |i: usize| p.get(i).copied().unwrap_or(0);
    let mut pos = 0usize;
    loop {
        // PS_START
        match at(pos) {
            b':' => {
                pos += 1;
                continue;
            }
            0 => return Ok(ind),
            b'*' => {
                pos += 1;
                get_funky_string(p, &mut pos, true).ok_or(None)?;
                // PS_4
                let c = at(pos);
                pos += 1;
                if c != b'=' {
                    return Err(None);
                }
                get_funky_string(p, &mut pos, false).ok_or(None)?;
            }
            l0 => {
                pos += 1;
                // PS_2
                let l1 = at(pos);
                if l1 == 0 {
                    return Err(None);
                }
                pos += 1;
                // PS_3
                let c = at(pos);
                pos += 1;
                if c != b'=' {
                    return Err(None);
                }
                let label = [l0, l1];
                match INDICATOR_NAMES.iter().position(|n| **n == label) {
                    Some(i) => ind.seq[i] = get_funky_string(p, &mut pos, false).ok_or(None)?,
                    None => return Err(Some(String::from_utf8_lossy(&label).into_owned())),
                }
            }
        }
    }
}

/// Color state that outlives one compared pair (GNU `last_context`).
pub(crate) struct ColorState {
    palette: Option<Result<Indicators, Option<String>>>,
    active: Indicators,
    enabled: bool,
    last: ColorContext,
}

impl ColorState {
    pub(crate) fn new(palette: Option<&str>) -> ColorState {
        let parsed = palette
            .filter(|p| !p.is_empty())
            .map(|p| parse_palette(p.as_bytes()));
        ColorState {
            palette: parsed,
            active: Indicators::defaults(),
            enabled: false,
            last: ColorContext::Reset,
        }
    }
}

// ---------------------------------------------------------------------------
// Printer
// ---------------------------------------------------------------------------

/// A line group for `ifdef.c` formats.
#[derive(Clone, Copy)]
struct Group {
    file: usize,
    from: isize,
    upto: isize,
}

pub(crate) struct Printer<'p, 'e, 'a> {
    out: &'p mut dyn Write,
    err: &'p mut dyn Write,
    colors: &'p mut ColorState,
    opts: &'p Opts,
    ctx: &'p Ctx<'e>,
    stdout_tty: bool,
    cmp: &'p Comparison<'a>,
    names: [String; 2],
    mtimes: [(i64, u32); 2],
    recursive: bool,
    started: bool,
    find_function_last_search: isize,
    find_function_last_match: isize,
    next0: isize,
    next1: isize,
}

impl<'p, 'e, 'a> Printer<'p, 'e, 'a> {
    pub(crate) fn new(
        s: &'p mut Session<'_, '_, 'e>,
        cmp: &'p Comparison<'a>,
        names: [String; 2],
        mtimes: [(i64, u32); 2],
        recursive: bool,
    ) -> Self {
        let stdout_tty = s.stdio.is_tty(1);
        let opts = s.opts;
        let ctx = s.ctx;
        let io = &mut *s.io;
        Printer {
            out: &mut *io.stdout,
            err: &mut *io.stderr,
            colors: &mut s.colors,
            opts,
            ctx,
            stdout_tty,
            cmp,
            names,
            mtimes,
            recursive,
            started: false,
            find_function_last_search: 0,
            find_function_last_match: isize::MAX,
            next0: 0,
            next1: 0,
        }
    }

    fn put(&mut self, bytes: &[u8]) {
        let _ = self.out.write_all(bytes);
    }

    fn side(&self, f: usize) -> &'p Side<'a> {
        let cmp: &'p Comparison<'a> = self.cmp;
        &cmp.files[f]
    }

    fn line(&self, f: usize, r: isize) -> &'a [u8] {
        self.side(f).line(r)
    }

    pub(crate) fn print_script(&mut self, script: Vec<Change>) {
        match self.opts.style {
            Style::Context => self.print_context_script(script, false),
            Style::Unified => self.print_context_script(script, true),
            Style::Ed => {
                for c in &script {
                    self.print_ed_hunk(std::slice::from_ref(c));
                }
            }
            Style::ForwardEd => {
                for c in &script {
                    self.pr_forward_ed_hunk(std::slice::from_ref(c));
                }
            }
            Style::Rcs => {
                for c in &script {
                    self.print_rcs_hunk(std::slice::from_ref(c));
                }
            }
            Style::Ifdef => self.print_ifdef_script(&script),
            Style::Sdiff => self.print_sdiff_script(&script),
            Style::Normal | Style::Unspecified => {
                for c in &script {
                    self.print_normal_hunk(std::slice::from_ref(c));
                }
            }
        }
    }

    // -- util.c -------------------------------------------------------------

    fn set_color(&mut self, context: ColorContext) {
        if self.colors.enabled && self.colors.last != context {
            let code = match context {
                ColorContext::Header => C_HEADER,
                ColorContext::LineNumber => C_LINE,
                ColorContext::Add => C_ADD,
                ColorContext::Delete => C_DELETE,
                ColorContext::Reset => C_RESET,
            };
            let seq = [
                self.colors.active.seq[C_LEFT].clone(),
                self.colors.active.seq[code].clone(),
                self.colors.active.seq[C_RIGHT].clone(),
            ];
            for s in seq {
                self.put(&s);
            }
            self.colors.last = context;
        }
    }

    /// GNU `check_color_output` (run when output for a pair begins).
    fn check_color_output(&mut self) {
        if self.opts.colors_style == ColorsStyle::Never {
            return;
        }
        let output_is_tty = self.opts.presume_output_tty || self.stdout_tty;
        self.colors.enabled = self.opts.colors_style == ColorsStyle::Always
            || (self.opts.colors_style == ColorsStyle::Auto && output_is_tty);
        if !self.colors.enabled {
            return;
        }
        match &self.colors.palette {
            None => self.colors.active = Indicators::defaults(),
            Some(Ok(ind)) => self.colors.active = ind.clone(),
            Some(Err(label)) => {
                let ctx = self.ctx;
                if let Some(label) = label {
                    let msg = tr!(
                        ctx,
                        "command.diff.error.unrecognized_prefix",
                        "unrecognized prefix: {label}",
                        label = label
                    );
                    let _ = writeln!(self.err, "{}: {msg}", super::PROG);
                }
                let msg = tr!(
                    ctx,
                    "command.diff.error.unparsable_palette",
                    "unparsable value for --palette"
                );
                let _ = writeln!(self.err, "{}: {msg}", super::PROG);
                self.colors.enabled = false;
            }
        }
    }

    /// GNU `begin_output`.
    fn begin_output(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let names = [c_escape(&self.names[0]), c_escape(&self.names[1])];
        self.check_color_output();
        if self.recursive {
            let header = format!(
                "diff{} {} {}\n",
                self.opts.switch_string, names[0], names[1]
            );
            self.put(header.as_bytes());
        }
        match self.opts.style {
            Style::Context => self.print_context_header(&names, false),
            Style::Unified => self.print_context_header(&names, true),
            _ => {}
        }
    }

    /// GNU `print_1_line_nl`.
    fn print_1_line_nl(&mut self, line_flag: Option<&[u8]>, line: &[u8], skip_nl: bool) {
        let mut flag_format: Option<(&[u8], u8)> = None;
        if let Some(flag) = line_flag {
            if !flag.is_empty() {
                let sep = if self.opts.initial_tab { b'\t' } else { b' ' };
                flag_format = Some((flag, sep));
                if self.opts.suppress_blank_empty && line.first() == Some(&b'\n') {
                    // Omit trailing blanks: a lone " " flag disappears.
                    if flag != b" " {
                        self.put(flag);
                    }
                } else {
                    self.put(flag);
                    self.put(&[sep]);
                }
            }
        }
        let ends_nl = line.last() == Some(&b'\n');
        let limit = if skip_nl && ends_nl {
            line.len() - 1
        } else {
            line.len()
        };
        self.output_1_line(&line[..limit], flag_format);
        if line_flag.is_none_or(|f| !f.is_empty()) && !ends_nl {
            self.set_color(ColorContext::Reset);
            let ctx = self.ctx;
            let msg = tr!(ctx, "command.diff.no_newline", "No newline at end of file");
            self.put(format!("\n\\ {msg}\n").as_bytes());
        }
    }

    fn print_1_line(&mut self, line_flag: Option<&[u8]>, line: &[u8]) {
        self.print_1_line_nl(line_flag, line, false);
    }

    /// GNU `output_1_line`: with `-t`, expand tabs (and re-print the flag
    /// after an internal carriage return so tab stops still line up).
    fn output_1_line(&mut self, text: &[u8], flag_format: Option<(&[u8], u8)>) {
        if !self.opts.expand_tabs {
            self.put(text);
            return;
        }
        let tabsize = self.opts.tabsize;
        let mut column = 0usize;
        let mut buf = Vec::with_capacity(text.len() + 16);
        for (idx, &c) in text.iter().enumerate() {
            match c {
                b'\t' => {
                    let spaces = tabsize - column % tabsize;
                    column += spaces;
                    buf.extend(std::iter::repeat_n(b' ', spaces));
                }
                b'\r' => {
                    buf.push(c);
                    if let Some((flag, sep)) = flag_format {
                        if idx + 1 < text.len() && text[idx + 1] != b'\n' {
                            buf.extend_from_slice(flag);
                            buf.push(sep);
                        }
                    }
                    column = 0;
                }
                0x08 => {
                    if column == 0 {
                        continue;
                    }
                    column -= 1;
                    buf.push(c);
                }
                _ => {
                    column += usize::from((0x20..=0x7e).contains(&c));
                    buf.push(c);
                }
            }
        }
        self.put(&buf);
    }

    /// GNU `print_number_range`.
    fn print_number_range(&mut self, sep: u8, f: usize, a: isize, b: isize) {
        let side = self.side(f);
        let trans_a = side.translate(a - 1) + 1;
        let trans_b = side.translate(b + 1) - 1;
        let text = if trans_b > trans_a {
            format!("{trans_a}{}{trans_b}", sep as char)
        } else {
            format!("{trans_b}")
        };
        self.put(text.as_bytes());
    }

    fn translate_range(&self, f: usize, a: isize, b: isize) -> (isize, isize) {
        let side = self.side(f);
        (side.translate(a - 1) + 1, side.translate(b + 1) - 1)
    }

    fn hunk(&self, hunk: &[Change]) -> HunkInfo {
        analyze_hunk(self.opts, self.cmp, hunk)
    }

    // -- normal.c -------------------------------------------------------------

    fn print_normal_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        self.begin_output();
        self.set_color(ColorContext::LineNumber);
        self.print_number_range(b',', 0, h.first0, h.last0);
        self.put(&[CHANGE_LETTER[h.changes as usize]]);
        self.print_number_range(b',', 1, h.first1, h.last1);
        self.set_color(ColorContext::Reset);
        self.put(b"\n");
        if h.changes & OLD != 0 {
            for i in h.first0..=h.last0 {
                self.set_color(ColorContext::Delete);
                let line = self.line(0, i);
                self.print_1_line_nl(Some(b"<"), line, true);
                self.set_color(ColorContext::Reset);
                if line.last() == Some(&b'\n') {
                    self.put(b"\n");
                }
            }
        }
        if h.changes == CHANGED {
            self.put(b"---\n");
        }
        if h.changes & NEW != 0 {
            for i in h.first1..=h.last1 {
                self.set_color(ColorContext::Add);
                let line = self.line(1, i);
                self.print_1_line_nl(Some(b">"), line, true);
                self.set_color(ColorContext::Reset);
                if line.last() == Some(&b'\n') {
                    self.put(b"\n");
                }
            }
        }
    }

    // -- context.c ------------------------------------------------------------

    fn print_context_label(&mut self, mark: &str, f: usize, name: &str) {
        self.set_color(ColorContext::Header);
        let text = match &self.opts.file_label[f] {
            Some(label) => format!("{mark} {label}"),
            None => format!("{mark} {name}\t{}", self.format_time(self.mtimes[f])),
        };
        self.put(text.as_bytes());
        self.set_color(ColorContext::Reset);
        self.put(b"\n");
    }

    fn print_context_header(&mut self, names: &[String; 2], unidiff: bool) {
        if unidiff {
            self.print_context_label("---", 0, &names[0]);
            self.print_context_label("+++", 1, &names[1]);
        } else {
            self.print_context_label("***", 0, &names[0]);
            self.print_context_label("---", 1, &names[1]);
        }
    }

    /// The header time stamp: `%Y-%m-%d %H:%M:%S.%N %z`, or POSIX
    /// `%a %b %e %T %Y` for `-c` in the C locale. File times are rendered
    /// in the system time zone, like `ls -l` and `stat` (UTC when the
    /// conversion is unavailable).
    fn format_time(&self, mtime: (i64, u32)) -> String {
        const WDAY: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
        const MON: [&str; 12] = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ];
        // FILETIME: 100 ns ticks since 1601-01-01.
        let ticks = mtime
            .0
            .saturating_mul(10_000_000)
            .saturating_add(i64::from(mtime.1 / 100))
            .saturating_add(116_444_736_000_000_000);
        let (y, m, d, wd, hh, mm, ss, offset_min) = match crate::fs_win::to_local(ticks) {
            Some((st, off)) => (
                i64::from(st.year),
                i64::from(st.month),
                i64::from(st.day),
                i64::from(st.day_of_week),
                i64::from(st.hour),
                i64::from(st.minute),
                i64::from(st.second),
                i64::from(off),
            ),
            None => {
                let days = mtime.0.div_euclid(86_400);
                let secs = mtime.0.rem_euclid(86_400);
                let (y, m, d) = crate::date::civil_from_days(days);
                let wd = (days + 4).rem_euclid(7);
                (y, m, d, wd, secs / 3600, secs / 60 % 60, secs % 60, 0)
            }
        };
        if self.opts.posix_time_format {
            format!(
                "{} {} {:>2} {:02}:{:02}:{:02} {}",
                WDAY[wd.rem_euclid(7) as usize],
                MON[(m - 1).clamp(0, 11) as usize],
                d,
                hh,
                mm,
                ss,
                y
            )
        } else {
            let sign = if offset_min < 0 { '-' } else { '+' };
            let off = offset_min.abs();
            format!(
                "{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}.{:09} {sign}{:02}{:02}",
                mtime.1,
                off / 60,
                off % 60
            )
        }
    }

    fn print_context_script(&mut self, mut script: Vec<Change>, unidiff: bool) {
        if self.opts.ignore_blank_lines || !self.opts.ignore_regexps.is_empty() {
            // mark_ignorable
            for change in script.iter_mut() {
                change.ignore = self.hunk(std::slice::from_ref(&*change)).changes == 0;
            }
        } else {
            for c in script.iter_mut() {
                c.ignore = false;
            }
        }
        self.find_function_last_search = -self.side(0).prefix_lines;
        self.find_function_last_match = isize::MAX;

        let mut start = 0usize;
        while start < script.len() {
            let end = find_hunk(&script, start, self.opts.context as isize);
            let hunk = &script[start..=end];
            if unidiff {
                self.pr_unidiff_hunk(hunk);
            } else {
                self.pr_context_hunk(hunk);
            }
            start = end + 1;
        }
    }

    fn widen(&self, h: &HunkInfo) -> (isize, isize, isize, isize) {
        let context = self.opts.context as isize;
        let lo = -self.side(0).prefix_lines;
        let first0 = (h.first0 - context).max(lo);
        let first1 = (h.first1 - context).max(lo);
        let valid0 = self.side(0).valid_lines;
        let valid1 = self.side(1).valid_lines;
        let last0 = if h.last0 < valid0 - context {
            h.last0 + context
        } else {
            valid0 - 1
        };
        let last1 = if h.last1 < valid1 - context {
            h.last1 + context
        } else {
            valid1 - 1
        };
        (first0, last0, first1, last1)
    }

    /// GNU `find_function`: the last line before LINENUM that matches a
    /// `-F`/`-p` regexp.
    fn find_function(&mut self, linenum: isize) -> Option<&'a [u8]> {
        let mut i = linenum;
        let last = self.find_function_last_search;
        self.find_function_last_search = i;
        while last < i {
            i -= 1;
            let line = self.line(0, i);
            let body = &line[..line.len().saturating_sub(1)];
            if regexps_match(&self.opts.function_regexps, body) {
                self.find_function_last_match = i;
                return Some(line);
            }
        }
        if self.find_function_last_match != isize::MAX {
            return Some(self.line(0, self.find_function_last_match));
        }
        None
    }

    /// GNU `print_context_function`.
    fn print_context_function(&mut self, function: &[u8]) {
        self.put(b" ");
        let at = |k: usize| function.get(k).copied().unwrap_or(b'\n');
        let mut i = 0usize;
        while c_isspace(at(i)) && at(i) != b'\n' {
            i += 1;
        }
        let mut j = i;
        while j < i + 40 && at(j) != b'\n' {
            j += 1;
        }
        while i < j && c_isspace(at(j - 1)) {
            j -= 1;
        }
        let end = j.min(function.len());
        let start = i.min(end);
        self.put(&function[start..end]);
    }

    fn pr_context_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        let (first0, last0, first1, last1) = self.widen(&h);
        let function = if self.opts.function_regexps.is_empty() {
            None
        } else {
            self.find_function(first0)
        };
        self.begin_output();
        self.put(b"***************");
        if let Some(f) = function {
            self.print_context_function(f);
        }
        self.put(b"\n");
        self.set_color(ColorContext::LineNumber);
        self.put(b"*** ");
        self.print_context_number_range(0, first0, last0);
        self.put(b" ****");
        self.set_color(ColorContext::Reset);
        self.put(b"\n");

        if h.changes & OLD != 0 {
            let mut next = 0usize;
            for i in first0..=last0 {
                self.set_color(ColorContext::Delete);
                while next < hunk.len() && hunk[next].line0 + hunk[next].deleted <= i {
                    next += 1;
                }
                let mut prefix: &[u8] = b" ";
                if next < hunk.len() && hunk[next].line0 <= i {
                    prefix = if hunk[next].inserted > 0 { b"!" } else { b"-" };
                }
                let line = self.line(0, i);
                self.print_1_line_nl(Some(prefix), line, true);
                self.set_color(ColorContext::Reset);
                if line.last() == Some(&b'\n') {
                    self.put(b"\n");
                }
            }
        }

        self.set_color(ColorContext::LineNumber);
        self.put(b"--- ");
        self.print_context_number_range(1, first1, last1);
        self.put(b" ----");
        self.set_color(ColorContext::Reset);
        self.put(b"\n");

        if h.changes & NEW != 0 {
            let mut next = 0usize;
            for i in first1..=last1 {
                self.set_color(ColorContext::Add);
                while next < hunk.len() && hunk[next].line1 + hunk[next].inserted <= i {
                    next += 1;
                }
                let mut prefix: &[u8] = b" ";
                if next < hunk.len() && hunk[next].line1 <= i {
                    prefix = if hunk[next].deleted > 0 { b"!" } else { b"+" };
                }
                let line = self.line(1, i);
                self.print_1_line_nl(Some(prefix), line, true);
                self.set_color(ColorContext::Reset);
                if line.last() == Some(&b'\n') {
                    self.put(b"\n");
                }
            }
        }
    }

    fn print_context_number_range(&mut self, f: usize, a: isize, b: isize) {
        let (ta, tb) = self.translate_range(f, a, b);
        let text = if tb <= ta {
            format!("{tb}")
        } else {
            format!("{ta},{tb}")
        };
        self.put(text.as_bytes());
    }

    fn print_unidiff_number_range(&mut self, f: usize, a: isize, b: isize) {
        let (ta, tb) = self.translate_range(f, a, b);
        let text = if tb <= ta {
            if tb < ta {
                format!("{tb},0")
            } else {
                format!("{tb}")
            }
        } else {
            format!("{ta},{}", tb - ta + 1)
        };
        self.put(text.as_bytes());
    }

    fn pr_unidiff_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        let (first0, last0, first1, last1) = self.widen(&h);
        let function = if self.opts.function_regexps.is_empty() {
            None
        } else {
            self.find_function(first0)
        };
        self.begin_output();
        self.set_color(ColorContext::LineNumber);
        self.put(b"@@ -");
        self.print_unidiff_number_range(0, first0, last0);
        self.put(b" +");
        self.print_unidiff_number_range(1, first1, last1);
        self.put(b" @@");
        self.set_color(ColorContext::Reset);
        if let Some(f) = function {
            self.print_context_function(f);
        }
        self.put(b"\n");

        let initial_tab = self.opts.initial_tab;
        let sbe = self.opts.suppress_blank_empty;
        let mut next = 0usize;
        let mut i = first0;
        let mut j = first1;
        while i <= last0 || j <= last1 {
            if next >= hunk.len() || i < hunk[next].line0 {
                // Context from file 0.
                let line = self.line(0, i);
                i += 1;
                if !(sbe && line.first() == Some(&b'\n')) {
                    self.put(if initial_tab { b"\t" } else { b" " });
                }
                self.print_1_line(None, line);
                j += 1;
            } else {
                for _ in 0..hunk[next].deleted {
                    let line = self.line(0, i);
                    i += 1;
                    self.set_color(ColorContext::Delete);
                    self.put(b"-");
                    if initial_tab && !(sbe && line.first() == Some(&b'\n')) {
                        self.put(b"\t");
                    }
                    self.print_1_line_nl(None, line, true);
                    self.set_color(ColorContext::Reset);
                    if line.last() == Some(&b'\n') {
                        self.put(b"\n");
                    }
                }
                for _ in 0..hunk[next].inserted {
                    let line = self.line(1, j);
                    j += 1;
                    self.set_color(ColorContext::Add);
                    self.put(b"+");
                    if initial_tab && !(sbe && line.first() == Some(&b'\n')) {
                        self.put(b"\t");
                    }
                    self.print_1_line_nl(None, line, true);
                    self.set_color(ColorContext::Reset);
                    if line.last() == Some(&b'\n') {
                        self.put(b"\n");
                    }
                }
                next += 1;
            }
        }
    }

    // -- ed.c -----------------------------------------------------------------

    fn print_ed_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        self.begin_output();
        self.print_number_range(b',', 0, h.first0, h.last0);
        self.put(&[CHANGE_LETTER[h.changes as usize], b'\n']);
        if h.changes != OLD {
            let mut insert_mode = true;
            for i in h.first1..=h.last1 {
                if !insert_mode {
                    self.put(b"a\n");
                    insert_mode = true;
                }
                let line = self.line(1, i);
                if line.starts_with(b".\n") {
                    // A lone dot would end insert mode.
                    self.put(b"..\n.\ns/.//\n");
                    insert_mode = false;
                } else {
                    self.print_1_line(Some(b""), line);
                }
            }
            if insert_mode {
                self.put(b".\n");
            }
        }
    }

    fn pr_forward_ed_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        self.begin_output();
        self.put(&[CHANGE_LETTER[h.changes as usize]]);
        self.print_number_range(b' ', 0, h.first0, h.last0);
        self.put(b"\n");
        if h.changes == OLD {
            return;
        }
        for i in h.first1..=h.last1 {
            let line = self.line(1, i);
            self.print_1_line(Some(b""), line);
        }
        self.put(b".\n");
    }

    fn print_rcs_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        self.begin_output();
        let (tf0, tl0) = self.translate_range(0, h.first0, h.last0);
        if h.changes & OLD != 0 {
            let n = if tf0 <= tl0 { tl0 - tf0 + 1 } else { 1 };
            self.put(format!("d{tf0} {n}\n").as_bytes());
        }
        if h.changes & NEW != 0 {
            let (tf1, tl1) = self.translate_range(1, h.first1, h.last1);
            let n = if tf1 <= tl1 { tl1 - tf1 + 1 } else { 1 };
            self.put(format!("a{tl0} {n}\n").as_bytes());
            for i in h.first1..=h.last1 {
                let line = self.line(1, i);
                self.print_1_line(Some(b""), line);
            }
        }
    }

    // -- ifdef.c --------------------------------------------------------------

    fn print_ifdef_script(&mut self, script: &[Change]) {
        let start = -self.side(0).prefix_lines;
        self.next0 = start;
        self.next1 = start;
        for c in script {
            self.print_ifdef_hunk(std::slice::from_ref(c));
        }
        let valid0 = self.side(0).valid_lines;
        let valid1 = self.side(1).valid_lines;
        if self.next0 < valid0 || self.next1 < valid1 {
            self.begin_output();
            let fmt = self.opts.group_format[0].clone();
            self.format_ifdef(&fmt, self.next0, valid0, self.next1, valid1);
        }
    }

    fn print_ifdef_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        self.begin_output();
        if self.next0 < h.first0 || self.next1 < h.first1 {
            let fmt = self.opts.group_format[0].clone();
            self.format_ifdef(&fmt, self.next0, h.first0, self.next1, h.first1);
        }
        self.next0 = h.last0 + 1;
        self.next1 = h.last1 + 1;
        let fmt = self.opts.group_format[h.changes as usize].clone();
        self.format_ifdef(&fmt, h.first0, self.next0, h.first1, self.next1);
    }

    fn format_ifdef(&mut self, format: &[u8], beg0: isize, end0: isize, beg1: isize, end1: isize) {
        let groups = [
            Group {
                file: 0,
                from: beg0,
                upto: end0,
            },
            Group {
                file: 1,
                from: beg1,
                upto: end1,
            },
        ];
        self.format_group(true, format, 0, 0, &groups);
    }

    /// GNU `format_group`: print (when `emit`) FORMAT from `i` up to the
    /// first free `endchar`; returns the index of that terminator.
    fn format_group(
        &mut self,
        emit: bool,
        f: &[u8],
        mut i: usize,
        endchar: u8,
        groups: &[Group; 2],
    ) -> usize {
        let at = |k: usize| f.get(k).copied().unwrap_or(0);
        while at(i) != endchar && at(i) != 0 {
            let c = at(i);
            let f1 = i + 1;
            i += 1;
            let mut out = c;
            if c == b'%' {
                let c2 = at(i);
                i += 1;
                match c2 {
                    b'%' => out = b'%',
                    b'(' => {
                        let mut value = [0i64; 2];
                        let mut ok = true;
                        for (k, slot) in value.iter_mut().enumerate() {
                            if at(i).is_ascii_digit() {
                                let start = i;
                                while at(i).is_ascii_digit() {
                                    i += 1;
                                }
                                let digits = std::str::from_utf8(&f[start..i]).unwrap_or("0");
                                match digits.parse::<i64>() {
                                    Ok(v) => *slot = v,
                                    Err(_) => {
                                        ok = false;
                                        break;
                                    }
                                }
                            } else {
                                let v = self.groups_letter_value(groups, at(i));
                                if v < 0 {
                                    ok = false;
                                    break;
                                }
                                *slot = v as i64;
                                i += 1;
                            }
                            let expect = b"=?"[k];
                            let got = at(i);
                            i += 1;
                            if got != expect {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            let (then_emit, else_emit) = if value[0] == value[1] {
                                (emit, false)
                            } else {
                                (false, emit)
                            };
                            i = self.format_group(then_emit, f, i, b':', groups);
                            if at(i) != 0 {
                                i = self.format_group(else_emit, f, i + 1, b')', groups);
                                if at(i) != 0 {
                                    i += 1;
                                }
                            }
                            continue;
                        }
                        out = b'%';
                        i = f1;
                    }
                    b'<' => {
                        let lf = self.opts.line_format[OLD as usize].clone();
                        self.print_ifdef_lines(emit, &lf, &groups[0]);
                        continue;
                    }
                    b'=' => {
                        let lf = self.opts.line_format[0].clone();
                        self.print_ifdef_lines(emit, &lf, &groups[0]);
                        continue;
                    }
                    b'>' => {
                        let lf = self.opts.line_format[NEW as usize].clone();
                        self.print_ifdef_lines(emit, &lf, &groups[1]);
                        continue;
                    }
                    _ => match self.do_printf_spec(emit, f, i - 2, None, Some(groups)) {
                        Some(ni) => {
                            i = ni;
                            continue;
                        }
                        None => {
                            out = b'%';
                            i = f1;
                        }
                    },
                }
            }
            if emit {
                self.put(&[out]);
            }
        }
        i
    }

    /// GNU `groups_letter_value`.
    fn groups_letter_value(&self, groups: &[Group; 2], letter: u8) -> isize {
        let (g, letter) = match letter {
            b'E' | b'F' | b'L' | b'M' | b'N' => (&groups[1], letter.to_ascii_lowercase()),
            _ => (&groups[0], letter),
        };
        let side = self.side(g.file);
        match letter {
            b'e' => side.translate(g.from) - 1,
            b'f' => side.translate(g.from),
            b'l' => side.translate(g.upto) - 1,
            b'm' => side.translate(g.upto),
            b'n' => g.upto - g.from,
            _ => -1,
        }
    }

    /// GNU `print_ifdef_lines`.
    fn print_ifdef_lines(&mut self, emit: bool, format: &[u8], group: &Group) {
        if !emit {
            return;
        }
        let side = self.side(group.file);
        let (from, upto) = (group.from, group.upto);
        if !self.opts.expand_tabs && format.first() == Some(&b'%') {
            if format == b"%l\n" && from < upto {
                let mut bytes = side.lines(from, upto).to_vec();
                if bytes.last() != Some(&b'\n') {
                    bytes.push(b'\n');
                }
                self.put(&bytes);
                return;
            }
            if format == b"%L" {
                if from < upto {
                    self.put(side.lines(from, upto));
                }
                return;
            }
        }
        let at = |k: usize| format.get(k).copied().unwrap_or(0);
        for n in from..upto {
            let line = side.line(n);
            let mut i = 0usize;
            while i < format.len() {
                let c = at(i);
                i += 1;
                let f1 = i;
                let mut out = c;
                if c == b'%' {
                    let c2 = at(i);
                    i += 1;
                    match c2 {
                        b'%' => out = b'%',
                        b'l' => {
                            let body = line.strip_suffix(b"\n").unwrap_or(line);
                            self.output_1_line(body, None);
                            continue;
                        }
                        b'L' => {
                            self.output_1_line(line, None);
                            continue;
                        }
                        _ => match self.do_printf_spec(
                            true,
                            format,
                            i - 2,
                            Some((group.file, n)),
                            None,
                        ) {
                            Some(ni) => {
                                i = ni;
                                continue;
                            }
                            None => {
                                out = b'%';
                                i = f1;
                            }
                        },
                    }
                }
                self.put(&[out]);
            }
        }
    }

    /// GNU `do_printf_spec`: `%[-'0]*[0-9]*(.[0-9]*)?[cdoxX]` at `spec`;
    /// returns the index after it, or `None` when it is not a valid spec.
    fn do_printf_spec(
        &mut self,
        emit: bool,
        f: &[u8],
        spec: usize,
        line: Option<(usize, isize)>,
        groups: Option<&[Group; 2]>,
    ) -> Option<usize> {
        let at = |k: usize| f.get(k).copied().unwrap_or(0);
        let mut i = spec + 1;
        let mut c = at(i);
        i += 1;
        while c == b'-' || c == b'\'' || c == b'0' {
            c = at(i);
            i += 1;
        }
        while c.is_ascii_digit() {
            c = at(i);
            i += 1;
        }
        if c == b'.' {
            loop {
                c = at(i);
                i += 1;
                if !c.is_ascii_digit() {
                    break;
                }
            }
        }
        let c1 = at(i);
        i += 1;
        match c {
            b'c' => {
                if c1 != b'\'' {
                    return None;
                }
                let (value, next) = scan_char_literal(f, i)?;
                if emit {
                    self.put(&[value]);
                }
                Some(next)
            }
            b'd' | b'o' | b'x' | b'X' => {
                let value: i64 = match line {
                    Some((file, n)) => {
                        if c1 != b'n' {
                            return None;
                        }
                        self.side(file).translate(n) as i64
                    }
                    None => {
                        let v = self.groups_letter_value(groups?, c1);
                        if v < 0 {
                            return None;
                        }
                        v as i64
                    }
                };
                if emit {
                    // The spec prefix (flags, width, precision) before the
                    // conversion letter and the value letter.
                    let prefix = &f[spec + 1..i - 2];
                    let text = printf_int(prefix, c, value);
                    self.put(text.as_bytes());
                }
                Some(i)
            }
            _ => None,
        }
    }

    // -- side.c ---------------------------------------------------------------

    fn print_sdiff_script(&mut self, script: &[Change]) {
        self.begin_output();
        let start = -self.side(0).prefix_lines;
        self.next0 = start;
        self.next1 = start;
        for c in script {
            self.print_sdiff_hunk(std::slice::from_ref(c));
        }
        let valid0 = self.side(0).valid_lines;
        let valid1 = self.side(1).valid_lines;
        self.print_sdiff_common_lines(valid0, valid1);
    }

    /// GNU `tab_from_to`.
    fn tab_from_to(&mut self, mut from: usize, to: usize) -> usize {
        let tabsize = self.opts.tabsize;
        if !self.opts.expand_tabs {
            let mut tab = from + tabsize - from % tabsize;
            while tab <= to {
                self.put(b"\t");
                from = tab;
                tab += tabsize;
            }
        }
        while from < to {
            self.put(b" ");
            from += 1;
        }
        to
    }

    /// GNU `print_half_line`: truncate to OUT_BOUND columns observing tabs
    /// (and, in a multibyte locale, character widths).
    fn print_half_line(&mut self, line: &[u8], indent: usize, out_bound: usize) -> usize {
        let tabsize = self.opts.tabsize;
        let expand_tabs = self.opts.expand_tabs;
        let utf8 = self.opts.utf8;
        let mut in_pos = 0usize;
        let mut out_pos = 0usize;
        let mut tp = 0usize;
        while tp < line.len() {
            let tp0 = tp;
            let c = line[tp];
            tp += 1;
            match c {
                b'\t' => {
                    let spaces = tabsize - in_pos % tabsize;
                    if in_pos == out_pos {
                        let mut tabstop = out_pos + spaces;
                        if expand_tabs {
                            if out_bound < tabstop {
                                tabstop = out_bound;
                            }
                            while out_pos < tabstop {
                                self.put(b" ");
                                out_pos += 1;
                            }
                        } else if tabstop < out_bound {
                            out_pos = tabstop;
                            self.put(b"\t");
                        }
                    }
                    in_pos += spaces;
                }
                b'\r' => {
                    self.put(b"\r");
                    self.tab_from_to(0, indent);
                    in_pos = 0;
                    out_pos = 0;
                }
                0x08 => {
                    if in_pos != 0 {
                        in_pos -= 1;
                        if in_pos < out_bound {
                            if out_pos <= in_pos {
                                // Make up for a suppressed tab past out_bound.
                                while out_pos < in_pos {
                                    self.put(b" ");
                                    out_pos += 1;
                                }
                            } else {
                                out_pos = in_pos;
                                self.put(&[c]);
                            }
                        }
                    }
                }
                b'\n' => return out_pos,
                0x20..=0x7e => {
                    let pos = in_pos;
                    in_pos += 1;
                    if pos < out_bound {
                        out_pos = in_pos;
                        self.put(&[c]);
                    }
                }
                0x0b | 0x0c => {
                    if in_pos < out_bound {
                        self.put(&[c]);
                    }
                }
                _ => match decode_char(&line[tp0..], utf8) {
                    Some((width, bytes)) => {
                        if 0 < width {
                            in_pos += width as usize;
                        }
                        if in_pos <= out_bound {
                            out_pos = in_pos;
                            self.put(&line[tp0..tp0 + bytes]);
                        }
                        tp = tp0 + bytes;
                    }
                    None => {
                        if in_pos < out_bound {
                            self.put(&[c]);
                        }
                    }
                },
            }
        }
        out_pos
    }

    /// GNU `print_1sdiff_line`.
    fn print_1sdiff_line(&mut self, left: Option<&[u8]>, sep: u8, right: Option<&[u8]>) {
        let hw = self.opts.sdiff_half_width;
        let c2o = self.opts.sdiff_column2_offset;
        let mut col = 0usize;
        let mut put_newline = false;
        let mut color_to_reset = false;
        if sep == b'<' {
            self.set_color(ColorContext::Delete);
            color_to_reset = true;
        } else if sep == b'>' {
            self.set_color(ColorContext::Add);
            color_to_reset = true;
        }
        if let Some(l) = left {
            put_newline |= l.last() == Some(&b'\n');
            col = self.print_half_line(l, 0, hw);
        }
        if sep != b' ' {
            col = self.tab_from_to(col, (hw + c2o).saturating_sub(1) / 2) + 1;
            let mut sep = sep;
            if sep == b'|' && put_newline != right.is_some_and(|r| r.last() == Some(&b'\n')) {
                sep = if put_newline { b'/' } else { b'\\' };
            }
            self.put(&[sep]);
        }
        if let Some(r) = right {
            put_newline |= r.last() == Some(&b'\n');
            if r.first() != Some(&b'\n') {
                col = self.tab_from_to(col, c2o);
                self.print_half_line(r, col, hw);
            }
        }
        if put_newline {
            self.put(b"\n");
        }
        if color_to_reset {
            self.set_color(ColorContext::Reset);
        }
    }

    fn print_sdiff_common_lines(&mut self, limit0: isize, limit1: isize) {
        let mut i0 = self.next0;
        let mut i1 = self.next1;
        if !self.opts.suppress_common_lines && (i0 != limit0 || i1 != limit1) {
            if self.opts.sdiff_merge_assist {
                self.put(format!("i{},{}\n", limit0 - i0, limit1 - i1).as_bytes());
            }
            if !self.opts.left_column {
                while i0 != limit0 && i1 != limit1 {
                    let (l, r) = (self.line(0, i0), self.line(1, i1));
                    self.print_1sdiff_line(Some(l), b' ', Some(r));
                    i0 += 1;
                    i1 += 1;
                }
                while i1 != limit1 {
                    let r = self.line(1, i1);
                    self.print_1sdiff_line(None, b')', Some(r));
                    i1 += 1;
                }
            }
            while i0 != limit0 {
                let l = self.line(0, i0);
                self.print_1sdiff_line(Some(l), b'(', None);
                i0 += 1;
            }
        }
        self.next0 = limit0;
        self.next1 = limit1;
    }

    fn print_sdiff_hunk(&mut self, hunk: &[Change]) {
        let h = self.hunk(hunk);
        if h.changes == 0 {
            return;
        }
        let (mut first0, last0, mut first1, last1) = (h.first0, h.last0, h.first1, h.last1);
        self.print_sdiff_common_lines(first0, first1);
        if self.opts.sdiff_merge_assist {
            self.put(format!("c{},{}\n", last0 - first0 + 1, last1 - first1 + 1).as_bytes());
        }
        let mut changes = h.changes;
        if changes == CHANGED {
            let (mut i, mut j) = (first0, first1);
            while i <= last0 && j <= last1 {
                let (l, r) = (self.line(0, i), self.line(1, j));
                self.print_1sdiff_line(Some(l), b'|', Some(r));
                i += 1;
                j += 1;
            }
            changes = (if i <= last0 { OLD } else { 0 }) + (if j <= last1 { NEW } else { 0 });
            first0 = i;
            first1 = j;
            self.next0 = i;
            self.next1 = j;
        }
        if changes & NEW != 0 {
            let mut j = first1;
            while j <= last1 {
                let r = self.line(1, j);
                self.print_1sdiff_line(None, b'>', Some(r));
                j += 1;
            }
            self.next1 = j;
        }
        if changes & OLD != 0 {
            let mut i = first0;
            while i <= last0 {
                let l = self.line(0, i);
                self.print_1sdiff_line(Some(l), b'<', None);
                i += 1;
            }
            self.next0 = i;
        }
    }
}

/// GNU `find_hunk`: the last change of the hunk starting at `start`.
fn find_hunk(script: &[Change], start: usize, context: isize) -> usize {
    let ignorable_threshold = context;
    let non_ignorable_threshold = context.saturating_mul(2).saturating_add(1);
    let mut i = start;
    loop {
        let top0 = script[i].line0 + script[i].deleted;
        let prev = i;
        i += 1;
        if i >= script.len() {
            return prev;
        }
        let thresh = if script[i].ignore {
            ignorable_threshold
        } else {
            non_ignorable_threshold
        };
        if script[i].line0 - top0 >= thresh {
            return prev;
        }
    }
}

/// GNU `c_escape` for the `diff -r` per-pair header: quote names that
/// contain a space or need C escapes (bytes from 0x80 are octal-escaped,
/// as GNU's signed `char` comparison does).
fn c_escape(s: &str) -> String {
    let escape = |c: u8| -> Option<Option<u8>> {
        match c {
            0x07 => Some(Some(b'a')),
            0x08 => Some(Some(b'b')),
            b'\t' => Some(Some(b't')),
            b'\n' => Some(Some(b'n')),
            0x0b => Some(Some(b'v')),
            0x0c => Some(Some(b'f')),
            b'\r' => Some(Some(b'r')),
            b'"' => Some(Some(b'"')),
            b'\\' => Some(Some(b'\\')),
            c if !(32..0x80).contains(&c) => Some(None),
            _ => None,
        }
    };
    let bytes = s.as_bytes();
    let must_quote = bytes.contains(&b' ');
    if !must_quote && !bytes.iter().any(|&c| escape(c).is_some()) {
        return s.to_string();
    }
    let mut out = Vec::with_capacity(bytes.len() + 4);
    out.push(b'"');
    for &c in bytes {
        match escape(c) {
            None => out.push(c),
            Some(Some(letter)) => {
                out.push(b'\\');
                out.push(letter);
            }
            Some(None) => {
                out.push(b'\\');
                out.push(b'0' + ((c >> 6) & 3));
                out.push(b'0' + ((c >> 3) & 7));
                out.push(b'0' + (c & 7));
            }
        }
    }
    out.push(b'"');
    String::from_utf8_lossy(&out).into_owned()
}

/// GNU `scan_char_literal` (after `%c'`): `C'` or `\OOO'`.
fn scan_char_literal(f: &[u8], start: usize) -> Option<(u8, usize)> {
    let at = |k: usize| f.get(k).copied().unwrap_or(0);
    let mut p = start;
    let c = at(p);
    p += 1;
    match c {
        0 | b'\'' => None,
        b'\\' => {
            let mut value: u8 = 0;
            loop {
                let d = at(p);
                p += 1;
                if d == b'\'' {
                    break;
                }
                let digit = d.wrapping_sub(b'0');
                if 8 <= digit {
                    return None;
                }
                value = value.wrapping_mul(8).wrapping_add(digit);
            }
            let digits = p - start - 2;
            if !(1..=3).contains(&digits) {
                return None;
            }
            Some((value, p))
        }
        other => {
            if at(p) != b'\'' {
                return None;
            }
            Some((other, p + 1))
        }
    }
}

/// C `printf` for one integer conversion with the flags/width/precision in
/// `prefix` (`-`, `'`, `0`, width, `.precision`).
fn printf_int(prefix: &[u8], conv: u8, value: i64) -> String {
    let mut i = 0usize;
    let mut left = false;
    let mut zero = false;
    while i < prefix.len() && matches!(prefix[i], b'-' | b'\'' | b'0') {
        match prefix[i] {
            b'-' => left = true,
            b'0' => zero = true,
            _ => {}
        }
        i += 1;
    }
    let mut width = 0usize;
    while i < prefix.len() && prefix[i].is_ascii_digit() {
        width = width
            .saturating_mul(10)
            .saturating_add(usize::from(prefix[i] - b'0'));
        i += 1;
    }
    let mut precision: Option<usize> = None;
    if i < prefix.len() && prefix[i] == b'.' {
        i += 1;
        let mut p = 0usize;
        while i < prefix.len() && prefix[i].is_ascii_digit() {
            p = p
                .saturating_mul(10)
                .saturating_add(usize::from(prefix[i] - b'0'));
            i += 1;
        }
        precision = Some(p);
    }
    let (neg, digits) = match conv {
        b'd' => (value < 0, value.unsigned_abs().to_string()),
        b'o' => (false, format!("{:o}", value as u64)),
        b'x' => (false, format!("{:x}", value as u64)),
        _ => (false, format!("{:X}", value as u64)),
    };
    let mut body = match precision {
        Some(0) if digits == "0" => String::new(),
        Some(p) if digits.len() < p => format!("{}{digits}", "0".repeat(p - digits.len())),
        _ => digits,
    };
    let sign = if neg { "-" } else { "" };
    let len = sign.len() + body.len();
    if len >= width {
        return format!("{sign}{body}");
    }
    let pad = width - len;
    if left {
        format!("{sign}{body}{}", " ".repeat(pad))
    } else if zero && precision.is_none() {
        body = format!("{}{body}", "0".repeat(pad));
        format!("{sign}{body}")
    } else {
        format!("{}{sign}{body}", " ".repeat(pad))
    }
}

/// `mbrtowc` + `wcwidth` for one character at the start of `bytes`:
/// `(width, length)`, or `None` where GNU's `mbrtowc` fails (an invalid or
/// truncated sequence, a NUL, and any byte from 0x80 in the C locale).
fn decode_char(bytes: &[u8], utf8: bool) -> Option<(i32, usize)> {
    let b0 = *bytes.first()?;
    if b0 == 0 {
        return None;
    }
    if b0 < 0x80 {
        // ASCII controls: one byte, wcwidth -1 (no advance).
        let w = if b0 < 0x20 || b0 == 0x7f { -1 } else { 1 };
        return Some((w, 1));
    }
    if !utf8 {
        return None;
    }
    let len = match b0 {
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let s = std::str::from_utf8(bytes.get(..len)?).ok()?;
    let ch = s.chars().next()?;
    Some((wcwidth(ch), len))
}

/// glibc-shaped `wcwidth` approximation: -1 for controls, 0 for
/// combining/format characters, 2 for East Asian wide/fullwidth, else 1.
fn wcwidth(c: char) -> i32 {
    let u = c as u32;
    if u < 0x20 || (0x7f..0xa0).contains(&u) {
        return -1;
    }
    let zero = (0x0300..=0x036f).contains(&u)
        || (0x0483..=0x0489).contains(&u)
        || (0x0591..=0x05bd).contains(&u)
        || (0x0610..=0x061a).contains(&u)
        || (0x064b..=0x065f).contains(&u)
        || (0x0e31..=0x0e3a).contains(&u)
        || (0x1ab0..=0x1aff).contains(&u)
        || (0x1dc0..=0x1dff).contains(&u)
        || (0x200b..=0x200f).contains(&u)
        || (0x2028..=0x202e).contains(&u)
        || (0x2060..=0x2064).contains(&u)
        || (0x20d0..=0x20ff).contains(&u)
        || (0xfe00..=0xfe0f).contains(&u)
        || (0xfe20..=0xfe2f).contains(&u)
        || u == 0xfeff;
    if zero {
        return 0;
    }
    let wide = (0x1100..=0x115f).contains(&u)
        || (0x2e80..=0x303e).contains(&u)
        || (0x3041..=0x33ff).contains(&u)
        || (0x3400..=0x4dbf).contains(&u)
        || (0x4e00..=0x9fff).contains(&u)
        || (0xa000..=0xa4cf).contains(&u)
        || (0xac00..=0xd7a3).contains(&u)
        || (0xf900..=0xfaff).contains(&u)
        || (0xfe30..=0xfe4f).contains(&u)
        || (0xff00..=0xff60).contains(&u)
        || (0xffe0..=0xffe6).contains(&u)
        || (0x1f300..=0x1f64f).contains(&u)
        || (0x1f900..=0x1f9ff).contains(&u)
        || (0x20000..=0x2fffd).contains(&u)
        || (0x30000..=0x3fffd).contains(&u);
    if wide {
        2
    } else {
        1
    }
}

#[cfg(test)]
mod unit {
    use super::*;

    #[test]
    fn palette_parse_matches_gnu_state_machine() {
        let ok = parse_palette(b"ad=1;32:de=1;31").ok().unwrap();
        assert_eq!(ok.seq[C_ADD], b"1;32");
        assert_eq!(ok.seq[C_DELETE], b"1;31");
        assert!(parse_palette(b"::").is_ok());
        assert!(parse_palette(b"*.c=1:rs=0").is_ok());
        assert!(matches!(parse_palette(b"xx"), Err(None)));
        assert!(matches!(parse_palette(b"zz=1"), Err(Some(ref l)) if l == "zz"));
        assert!(matches!(parse_palette(b"ad=\\"), Err(None)));
        let esc = parse_palette(b"lc=\\e[:rc=^[").ok().unwrap();
        assert_eq!(esc.seq[C_LEFT], b"\x1b[");
        assert_eq!(esc.seq[C_RIGHT], b"\x1b");
    }

    #[test]
    fn printf_int_matches_c() {
        assert_eq!(printf_int(b"3", b'd', 1), "  1");
        assert_eq!(printf_int(b"-3", b'd', 1), "1  ");
        assert_eq!(printf_int(b"03", b'd', 7), "007");
        assert_eq!(printf_int(b".2", b'x', 255), "ff");
        assert_eq!(printf_int(b"", b'o', 8), "10");
        assert_eq!(printf_int(b"5.3", b'X', 10), "  00A");
    }

    #[test]
    fn char_literals() {
        assert_eq!(scan_char_literal(b"a'", 0), Some((b'a', 2)));
        assert_eq!(scan_char_literal(b"\\012'", 0), Some((b'\n', 5)));
        assert_eq!(scan_char_literal(b"\\'", 0), None);
        assert_eq!(scan_char_literal(b"\\0123'", 0), None);
    }

    #[test]
    fn c_escape_quotes_like_gnu() {
        assert_eq!(c_escape("A/f"), "A/f");
        assert_eq!(c_escape("a b"), "\"a b\"");
        assert_eq!(c_escape("t\tx"), "\"t\\tx\"");
        assert_eq!(c_escape("\u{e9}"), "\"\\303\\251\"");
    }

    #[test]
    fn utf8_widths() {
        assert_eq!(decode_char("\u{e9}x".as_bytes(), true), Some((1, 2)));
        assert_eq!(decode_char("\u{4e2d}".as_bytes(), true), Some((2, 3)));
        assert_eq!(decode_char(b"\xe9x", true), None);
        assert_eq!(decode_char("\u{e9}".as_bytes(), false), None);
        assert_eq!(decode_char(b"\x01", false), Some((-1, 1)));
        assert_eq!(decode_char(b"\0", true), None);
    }
}
