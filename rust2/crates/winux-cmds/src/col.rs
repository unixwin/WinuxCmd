//! `col` — util-linux col.c semantics, ported for WinuxCmd 2.0 (#1488).
//!
//! Filters reverse (and half-reverse) line feeds from stdin using the
//! half-line `VecDeque<Row>` model, tab compression, and explicit `Io`/`Ctx`.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Write;

use crate::argopt;
use winux_core::{usage_error, CmdResult, Ctx, Io};

#[derive(Clone, Copy)]
struct ColChar {
    column: usize,
    /// UTF-8 bytes of the character (1..=4). util-linux stores a `wchar_t`
    /// and emits it with putwchar; carrying the encoded bytes keeps the same
    /// output without a decoding step at flush time.
    ch: [u8; 4],
    len: u8,
    width: i32,
    alternate: bool,
}

impl ColChar {
    fn bytes(&self) -> &[u8] {
        &self.ch[..self.len as usize]
    }
}

/// wcwidth(3) approximation, matching the one used elsewhere in winux-cmds
/// (ls.rs `display_width`): combining marks 0, wide CJK/emoji 2, else 1.
/// Control characters outside the ones col.c handles itself are 0, as in
/// glibc for C0/C1.
fn wcwidth(c: char) -> i32 {
    let u = c as u32;
    if u < 0x20 || (0x7f..0xa0).contains(&u) {
        0
    } else if (0x300..=0x36f).contains(&u) {
        0
    } else if u >= 0x1100
        && (u <= 0x115f
            || (0x2e80..=0xa4cf).contains(&u)
            || (0xac00..=0xd7a3).contains(&u)
            || (0xf900..=0xfaff).contains(&u)
            || (0xfe30..=0xfe6f).contains(&u)
            || (0xff00..=0xff60).contains(&u)
            || (0xffe0..=0xffe6).contains(&u)
            || (0x1f300..=0x1f64f).contains(&u)
            || (0x20000..=0x2fffd).contains(&u)
            || (0x30000..=0x3fffd).contains(&u))
    {
        2
    } else {
        1
    }
}

#[derive(Default)]
struct Row {
    chars: Vec<ColChar>,
}

struct Config {
    no_backspaces: bool,
    fine: bool,
    pass_unknown: bool,
    compress_spaces: bool,
    max_bufd_lines: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            no_backspaces: false,
            fine: false,
            pass_unknown: false,
            compress_spaces: true,
            max_bufd_lines: 64,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinesError {
    Bad,
    OutOfRange,
}

/// strtou32_or_err(3) as util-linux uses it for `-l`: strtoul semantics —
/// optional leading whitespace, an optional sign, then digits, with nothing
/// after. A value above u32::MAX is what the oracle reports as
/// "Numerical result out of range".
fn parse_lines_value(raw: &str) -> Result<usize, LinesError> {
    let s = raw.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r']);
    // strtoul accepts a sign; a negative value wraps to a huge unsigned
    // number, which then exceeds u32 and is reported as out of range.
    let (neg, s) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return Err(LinesError::Bad);
    }
    if neg && s.bytes().any(|b| b != b'0') {
        return Err(LinesError::OutOfRange);
    }
    let (val, overflow) = s
        .parse::<u64>()
        .map(|v| (v, v > 0xFFFF_FFFFu64))
        .unwrap_or((0xFFFF_FFFFu64, true));
    if overflow {
        return Err(LinesError::OutOfRange);
    }
    Ok((val as usize).saturating_mul(2))
}

fn take_val(inline: Option<String>, args: &[OsString], idx: &mut usize) -> Option<String> {
    if let Some(v) = inline {
        return Some(v);
    }
    if *idx + 1 < args.len() {
        *idx += 1;
        return Some(args[*idx].to_string_lossy().into_owned());
    }
    None
}

/// iswgraph(3) for a single character: printable and not a space.
fn iswgraph(c: char) -> bool {
    !c.is_whitespace() && !c.is_control() && c != '\u{7f}'
}

const HEX: [u8; 16] = *b"0123456789abcdef";

/// Strict UTF-8 decode of the next character, mirroring mbrtowc(3) under a
/// UTF-8 locale: returns the scalar value and the byte count consumed, or
/// None for an illegal sequence (the caller substitutes one byte, as col.c
/// does on EILSEQ with its "\xNN" rendering).
fn decode_utf8(bytes: &[u8]) -> Option<(char, usize)> {
    let b0 = *bytes.first()?;
    let need = match b0 {
        0x00..=0x7F => return Some((b0 as char, 1)),
        0xC2..=0xDF => 1,
        0xE0..=0xEF => 2,
        0xF0..=0xF4 => 3,
        _ => return None,
    };
    if bytes.len() < need + 1 {
        return None;
    }
    let s = std::str::from_utf8(&bytes[..need + 1]).ok()?;
    let c = s.chars().next()?;
    Some((c, c.len_utf8()))
}

struct Filter<'a> {
    cfg: &'a Config,
    rows: VecDeque<Row>,
    origin: i64,
    node_line: i64,
    total_flushed: i64,
    nblank: i64,
    cur_line: i64,
    max_line: i64,
    cur_col: i64,
    cur_alt: bool,
    last_alt: bool,
    have_last: bool,
    last_width: i32,
    warned: bool,
    out: Vec<u8>,
}

impl<'a> Filter<'a> {
    fn new(cfg: &'a Config) -> Self {
        Self {
            cfg,
            rows: VecDeque::new(),
            origin: 0,
            node_line: 0,
            total_flushed: 0,
            nblank: 0,
            cur_line: 0,
            max_line: 0,
            cur_col: 0,
            cur_alt: false,
            last_alt: false,
            have_last: false,
            last_width: 1,
            warned: false,
            out: Vec::new(),
        }
    }

    fn flush_blanks(&mut self) {
        let mut nb = self.nblank;
        let mut half = false;
        if (nb & 1) != 0 {
            if self.cfg.fine {
                half = true;
            } else {
                nb += 1;
            }
        }
        nb /= 2;
        for _ in 0..nb {
            self.out.push(b'\n');
        }
        if half {
            self.out.push(0x1B);
            self.out.push(b'9');
            if nb == 0 {
                self.out.push(b'\r');
            }
        }
        self.nblank = 0;
    }

    fn emit_char(&mut self, c: ColChar) {
        if c.alternate != self.last_alt {
            self.out.push(if c.alternate { 0x0E } else { 0x0F });
            self.last_alt = c.alternate;
        }
        self.out.extend_from_slice(c.bytes());
    }

    fn flush_line(&mut self, row: &mut Row) {
        row.chars.sort_by_key(|c| c.column);
        let mut last_col = 0usize;
        let mut i = 0usize;
        while i < row.chars.len() {
            let mut j = i;
            while j < row.chars.len() && row.chars[j].column == row.chars[i].column {
                j += 1;
            }
            let this_col = row.chars[i].column;
            if last_col < this_col {
                let mut nspace = this_col - last_col;
                if self.cfg.compress_spaces && nspace > 1 {
                    let ntabs = (this_col / 8).saturating_sub(last_col / 8);
                    if ntabs > 0 {
                        nspace = this_col & 7;
                        for _ in 0..ntabs {
                            self.out.push(b'\t');
                        }
                    }
                }
                for _ in 0..nspace {
                    self.out.push(b' ');
                }
                last_col = this_col;
            }
            if self.cfg.no_backspaces {
                let c = row.chars[j - 1];
                self.emit_char(c);
                if c.width > 0 {
                    last_col += c.width as usize;
                }
            } else {
                for k in i..j {
                    let c = row.chars[k];
                    self.emit_char(c);
                    if k + 1 < j && c.width > 0 {
                        for _ in 0..c.width {
                            self.out.push(b'\x08');
                        }
                    }
                }
                let last = row.chars[j - 1];
                if last.width > 0 {
                    last_col += last.width as usize;
                }
            }
            i = j;
        }
    }

    fn flush_rows(&mut self, mut count: i64) {
        while count > 0 {
            count -= 1;
            let Some(mut row) = self.rows.pop_front() else {
                break;
            };
            self.origin += 1;
            self.total_flushed += 1;
            if !row.chars.is_empty() {
                self.flush_blanks();
                self.flush_line(&mut row);
            }
            self.nblank += 1;
        }
    }

    fn ensure_store(&mut self, stderr: &mut dyn Write) {
        let mut t = self.cur_line;
        if !self.cfg.fine && (t & 1) != 0 {
            t += 1;
        }
        if t < self.origin {
            if self.total_flushed == 0 {
                while self.origin > t {
                    self.rows.push_front(Row::default());
                    self.origin -= 1;
                }
            } else {
                if !self.warned {
                    let msg = if self.cur_line < 0 {
                        "col: warning: can't back up past first line."
                    } else {
                        "col: warning: can't back up -- line already flushed."
                    };
                    let _ = writeln!(stderr, "{msg}");
                    self.warned = true;
                }
                t = self.node_line;
            }
        }
        while t >= self.origin + (self.rows.len() as i64) {
            self.rows.push_back(Row::default());
        }
        self.node_line = t;
        let nmove = self.node_line - self.origin;
        if nmove > 0 && (self.cfg.max_bufd_lines as i64) + 32 <= nmove {
            self.flush_rows(nmove - (self.cfg.max_bufd_lines as i64));
        }
    }

    fn store(&mut self, bytes: &[u8], width: i32, stderr: &mut dyn Write) {
        self.ensure_store(stderr);
        let idx = (self.node_line - self.origin) as usize;
        let col = if self.cur_col > 0 {
            self.cur_col as usize
        } else {
            0
        };
        let mut slot = [0u8; 4];
        slot[..bytes.len()].copy_from_slice(bytes);
        self.rows[idx].chars.push(ColChar {
            column: col,
            ch: slot,
            len: bytes.len() as u8,
            width,
            alternate: self.cur_alt,
        });
        self.have_last = true;
        self.last_width = width;
        if width > 0 {
            self.cur_col += width as i64;
        }
    }

    fn forward(&mut self, delta: i64) {
        self.cur_line += delta;
        if self.cur_line > 0 && self.max_line < self.cur_line {
            self.max_line = self.cur_line;
        }
    }

    fn run(&mut self, input: &[u8], stderr: &mut dyn Write) {
        self.rows.push_back(Row::default());
        let mut i = 0usize;
        while i < input.len() {
            // Decode one character the way getwchar(3) does under a UTF-8
            // locale: a valid sequence becomes one wchar_t (one column
            // object, wcwidth columns wide); an illegal byte yields EILSEQ,
            // and col.c substitutes the four printable bytes of "\xNN".
            let decoded = decode_utf8(&input[i..]);
            let (ch, seq_len, lit) = match decoded {
                Some((c, n)) => (c, n, None),
                None => {
                    let b = input[i];
                    let lit = [b'\\', b'x', HEX[(b >> 4) as usize], HEX[(b & 0xF) as usize]];
                    (lit[0] as char, 1, Some(lit))
                }
            };

            // Non-graphic handling (col.c handle_not_graphic).
            match ch {
                '\u{8}' => {
                    if self.cur_col != 0 {
                        let step = if self.have_last {
                            self.last_width as i64
                        } else {
                            1
                        };
                        self.cur_col -= step;
                    }
                    i += seq_len;
                    continue;
                }
                '\r' => {
                    self.cur_col = 0;
                    i += seq_len;
                    continue;
                }
                '\u{1b}' => {
                    if i + 1 >= input.len() {
                        break;
                    }
                    // The byte after ESC is read raw: getwchar decodes it in
                    // a UTF-8 locale too, but none of the sequences col.c
                    // knows about (RLF/RHLF/FHLF) are multibyte.
                    i += 1;
                    match input[i] {
                        0x07 => self.cur_line -= 2,
                        0x08 => self.cur_line -= 1,
                        b'\t' => self.forward(1),
                        _ => {}
                    }
                    i += 1;
                    continue;
                }
                '\n' => {
                    self.forward(2);
                    self.cur_col = 0;
                    i += seq_len;
                    continue;
                }
                ' ' => {
                    self.cur_col += 1;
                    i += seq_len;
                    continue;
                }
                '\u{e}' => {
                    self.cur_alt = true;
                    i += seq_len;
                    continue;
                }
                '\u{f}' => {
                    self.cur_alt = false;
                    i += seq_len;
                    continue;
                }
                '\t' => {
                    self.cur_col |= 7;
                    self.cur_col += 1;
                    i += seq_len;
                    continue;
                }
                '\u{b}' => {
                    self.cur_line -= 2;
                    i += seq_len;
                    continue;
                }
                '\u{c}' => {
                    i += seq_len;
                    continue;
                }
                _ => {}
            }

            // Remaining non-graphic characters (C0/C1 controls): col.c
            // swallows them unless -p is set, in which case they are stored
            // with width 0 (wcwidth of a control char).
            let graphic = match lit {
                Some(_) => true,
                None => iswgraph(ch),
            };
            let width = match lit {
                Some(_) => 1,
                None => wcwidth(ch),
            };
            if graphic {
                match lit {
                    Some(bytes) => self.store(&bytes, width, stderr),
                    None => {
                        let mut buf = [0u8; 4];
                        let s: &[u8] = ch.encode_utf8(&mut buf).as_bytes();
                        self.store(s, width, stderr);
                    }
                }
            } else if self.cfg.pass_unknown {
                let mut buf = [0u8; 4];
                let s: &[u8] = ch.encode_utf8(&mut buf).as_bytes();
                self.store(s, wcwidth(ch), stderr);
            }
            i += seq_len;
        }

        if self.max_line == 0 && self.cur_col == 0 {
            return;
        }
        let last_line = if self.rows.is_empty() {
            self.node_line
        } else {
            self.origin + (self.rows.len() as i64) - 1
        };
        let n = self.rows.len() as i64;
        self.flush_rows(n);
        if self.last_alt {
            self.out.push(0x0F);
        }
        self.nblank = self.max_line - last_line;
        if (self.max_line & 1) != 0 {
            self.nblank += 1;
        } else if self.nblank == 0 {
            self.nblank = 2;
        }
        self.flush_blanks();
    }
}

pub fn col_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let mut cfg = Config::default();
    let mut seen_tabs = false;
    let mut seen_spaces = false;
    let mut positionals: Vec<String> = Vec::new();
    let mut idx = 0usize;

    while idx < args.len() {
        let arg = args[idx].to_string_lossy().into_owned();
        if arg == "--" {
            idx += 1;
            for a in &args[idx..] {
                positionals.push(a.to_string_lossy().into_owned());
            }
            break;
        }
        if arg == "-" || !arg.starts_with('-') {
            positionals.push(arg);
            idx += 1;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };
            match name {
                "no-backspaces" => cfg.no_backspaces = true,
                "fine" => cfg.fine = true,
                "pass" => cfg.pass_unknown = true,
                "tabs" => {
                    if seen_spaces {
                        let _ = writeln!(
                            io.stderr,
                            "col: mutually exclusive arguments: --tabs --spaces"
                        );
                        return Ok(1);
                    }
                    seen_tabs = true;
                    cfg.compress_spaces = true;
                }
                "spaces" => {
                    if seen_tabs {
                        let _ = writeln!(
                            io.stderr,
                            "col: mutually exclusive arguments: --tabs --spaces"
                        );
                        return Ok(1);
                    }
                    seen_spaces = true;
                    cfg.compress_spaces = false;
                }
                "lines" => {
                    let Some(v) = take_val(inline, args, &mut idx) else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "col",
                            &argopt::option_requires_argument(ctx, "--lines"),
                        );
                        return Ok(1);
                    };
                    match parse_lines_value(&v) {
                        Ok(n) => cfg.max_bufd_lines = n,
                        Err(e) => {
                            let suffix = match e {
                                LinesError::Bad => "",
                                LinesError::OutOfRange => ": Numerical result out of range",
                            };
                            let _ = writeln!(io.stderr, "col: bad -l argument: '{v}'{suffix}");
                            return Ok(1);
                        }
                    }
                }
                "help" | "version" => return Ok(0),
                _ => {
                    let _ = usage_error(ctx, io, "col", &argopt::unrecognized_option(ctx, &arg));
                    return Ok(1);
                }
            }
            idx += 1;
            continue;
        }

        let chars: Vec<char> = arg.chars().skip(1).collect();
        let mut ci = 0usize;
        let mut consumed_next = false;
        while ci < chars.len() {
            let c = chars[ci];
            match c {
                'b' => {
                    cfg.no_backspaces = true;
                    ci += 1;
                }
                'f' => {
                    cfg.fine = true;
                    ci += 1;
                }
                'p' => {
                    cfg.pass_unknown = true;
                    ci += 1;
                }
                'h' => {
                    if seen_spaces {
                        let _ = writeln!(
                            io.stderr,
                            "col: mutually exclusive arguments: --tabs --spaces"
                        );
                        return Ok(1);
                    }
                    seen_tabs = true;
                    cfg.compress_spaces = true;
                    ci += 1;
                }
                'x' => {
                    if seen_tabs {
                        let _ = writeln!(
                            io.stderr,
                            "col: mutually exclusive arguments: --tabs --spaces"
                        );
                        return Ok(1);
                    }
                    seen_spaces = true;
                    cfg.compress_spaces = false;
                    ci += 1;
                }
                'H' | 'V' => return Ok(0),
                'l' => {
                    let rest: String = chars[ci + 1..].iter().collect();
                    let val = if !rest.is_empty() {
                        ci = chars.len();
                        rest
                    } else if let Some(next_arg) = args.get(idx + 1) {
                        consumed_next = true;
                        ci = chars.len();
                        next_arg.to_string_lossy().into_owned()
                    } else {
                        let _ = usage_error(
                            ctx,
                            io,
                            "col",
                            &argopt::short_option_requires_argument(ctx, "l"),
                        );
                        return Ok(1);
                    };
                    match parse_lines_value(&val) {
                        Ok(n) => cfg.max_bufd_lines = n,
                        Err(e) => {
                            let suffix = match e {
                                LinesError::Bad => "",
                                LinesError::OutOfRange => ": Numerical result out of range",
                            };
                            let _ = writeln!(io.stderr, "col: bad -l argument: '{val}'{suffix}");
                            return Ok(1);
                        }
                    }
                }
                _ => {
                    let _ =
                        usage_error(ctx, io, "col", &argopt::invalid_option(ctx, &c.to_string()));
                    return Ok(1);
                }
            }
        }
        idx += if consumed_next { 2 } else { 1 };
    }

    if !positionals.is_empty() {
        let _ = writeln!(io.stderr, "col: bad usage");
        let _ = writeln!(io.stderr, "Try 'col --help' for more information.");
        return Ok(1);
    }

    let mut input = Vec::new();
    if let Err(e) = io.stdin.read_to_end(&mut input) {
        let _ = writeln!(io.stderr, "col: read error: {}", crate::fsutil::reason(&e));
        return Ok(1);
    }

    let mut filter = Filter::new(&cfg);
    filter.run(&input, &mut *io.stderr);
    if !filter.out.is_empty() {
        if let Err(e) = io.stdout.write_all(&filter.out) {
            let _ = writeln!(io.stderr, "col: write error: {}", crate::fsutil::reason(&e));
            return Ok(1);
        }
    }
    let _ = io.stdout.flush();
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use winux_core::test_support::{MemIo, ScratchCtx};

    fn run_mem(args: &[&str], stdin_str: &str) -> (u32, String, String) {
        let sc = ScratchCtx::new("col");
        let mut io = MemIo::new(stdin_str);
        let ctx = sc.ctx();
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = col_cmd(&os_args, &mut io.split(), &ctx).unwrap();
        (rc, io.out(), io.err())
    }

    #[test]
    fn tabs_spaces_and_backspaces() {
        let (rc, out, err) = run_mem(&[], "a       b\n");
        assert_eq!(rc, 0);
        assert!(err.is_empty());
        assert_eq!(out, "a\tb\n");

        let (rc, out, _) = run_mem(&["--spaces"], "a       b\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "a       b\n");

        let (rc, out, _) = run_mem(&["-b"], "abc\x08d\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "abd\n");
    }

    #[test]
    fn validation_and_conflicts() {
        let (rc, _, err) = run_mem(&["--lines", "bogus"], "hello\n");
        assert_eq!(rc, 1);
        assert!(err.contains("bad -l argument"));

        let (rc, _, _) = run_mem(&["-h", "-x"], "hello\n");
        assert_eq!(rc, 1);
    }

    /// util-linux parses -l with strtou32_or_err (strtoul): leading
    /// whitespace and a sign are accepted, and a value above UINT32_MAX is
    /// reported as "Numerical result out of range". Verified with
    /// `col -l <v>` on util-linux 2.39.3 (Ubuntu 24.04).
    #[test]
    fn lines_value_matches_strtoul() {
        assert_eq!(parse_lines_value("32"), Ok(64));
        assert_eq!(parse_lines_value(" 32"), Ok(64));
        assert_eq!(parse_lines_value("+32"), Ok(64));
        assert_eq!(parse_lines_value("-0"), Ok(0));
        assert_eq!(
            parse_lines_value("4294967295"),
            Ok(0xFFFF_FFFFusize.saturating_mul(2))
        );

        assert!(matches!(parse_lines_value("32x"), Err(LinesError::Bad)));
        assert!(matches!(parse_lines_value(""), Err(LinesError::Bad)));
        assert!(matches!(parse_lines_value("-"), Err(LinesError::Bad)));
        assert!(matches!(parse_lines_value("+ 1"), Err(LinesError::Bad)));

        // strtoul wraps a negative value to a huge unsigned number.
        let (rc, _, err) = run_mem(&["-l", "-1"], "x\n");
        assert_eq!(rc, 1);
        assert!(err.contains("'-1'"));
        assert!(err.contains("Numerical result out of range"));

        let (rc, _, err) = run_mem(&["-l", "4294967296"], "x\n");
        assert_eq!(rc, 1);
        assert!(err.contains("Numerical result out of range"));

        // A leading space is a valid separator, not a syntax error.
        let (rc, _, err) = run_mem(&["-l", " 32"], "x\n");
        assert_eq!(rc, 0);
        assert!(err.is_empty());
    }

    /// col.c walks wchar_t values and uses wcwidth, so a wide (CJK) glyph
    /// occupies two columns and a backspace steps back over the whole glyph.
    /// Byte-at-a-time handling produced "你\u{8}X" instead of "你\u{8}\u{8}X".
    /// Every expectation below was verified against util-linux 2.39.3 col.
    #[test]
    fn wide_chars_step_by_wcwidth() {
        // One backspace steps back two columns, landing on the second (final)
        // column of the wide glyph, so the overstrike needs two backspaces.
        let (rc, out, _) = run_mem(&[], "你\u{8}X\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "你\u{8}\u{8}X\n");

        // Two wide glyphs then one backspace: column 4 -> 2, which is the
        // second glyph's first column, again a two-column rub-out.
        let (rc, out, _) = run_mem(&[], "你你\u{8}X\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "你你\u{8}\u{8}X\n");

        // Two backspaces from the end return to column 0; the wide glyph is
        // still stored at column 0, so the overstrike reproduces it.
        let (rc, out, _) = run_mem(&[], "你\u{8}\u{8}X\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "你\u{8}\u{8}X\n");

        // Tab advances to the next 8-column stop after the wide glyph.
        let (rc, out, _) = run_mem(&[], "你\tX\n");
        assert_eq!(rc, 0);
        assert_eq!(out, "你\tX\n");
    }

    /// Invalid UTF-8 bytes hit the EILSEQ path in col.c and are rendered as
    /// the literal printable text "\xNN".
    fn run_mem_bytes(args: &[&str], stdin_bytes: &[u8]) -> (u32, Vec<u8>, String) {
        let sc = ScratchCtx::new("col");
        let mut io = MemIo::new("");
        io.input = std::io::Cursor::new(stdin_bytes.to_vec());
        let ctx = sc.ctx();
        let os_args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let rc = col_cmd(&os_args, &mut io.split(), &ctx).unwrap();
        (rc, io.output.clone(), io.err())
    }

    #[test]
    fn invalid_utf8_rendered_as_escape() {
        let (rc, out, _) = run_mem_bytes(&[], b"a\xffb\n");
        assert_eq!(rc, 0);
        assert_eq!(out, b"a\\xffb\n");
    }
}
