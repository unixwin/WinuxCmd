//! `col` — util-linux col.c semantics, ported for WinuxCmd 2.0 (#1488).
//!
//! Filters reverse (and half-reverse) line feeds from stdin using the
//! half-line `VecDeque<Row>` model, tab compression, and explicit `Io`/`Ctx`.
//!
//! Three parts of the C body are load-bearing for byte parity and are all
//! stated here rather than inferred:
//!
//! * **The column counter is unsigned (`size_t`) and it wraps.** `col.c`
//!   subtracts `c_width` from `lns->cur_col` on a backspace and stores the
//!   result even when it goes "below zero"; the clamp to 0 happens only at
//!   store time (`if (0 < lns->cur_col) c_column = cur_col; else 0`). Two
//!   backspaces under `A你` therefore leave `cur_col == SIZE_MAX`, and the
//!   overstrike still lands past the glyph. A signed counter that clamps at
//!   0 rewrites `A你\x08\x08X` as `A\x08X你` (R9a).
//! * **`flush_line` computes `nspace` in a *signed* local.** `this_col -
//!   last_col` is `size_t`; once `cur_col` wrapped, the difference is a
//!   huge unsigned value and GNU's `ssize_t nspace = this_col - last_col`
//!   turns it back into a small negative number, so no padding is emitted.
//!   Both halves must be the same width *and* the same signedness as the C
//!   locals or the two disagree.
//! * **An EILSEQ byte becomes four separate width-1 objects** (`\xNN`),
//!   processed one `process_char` at a time. They stack like any other
//!   characters, so `a\xff\x08\x08X` overstrikes the middle of the escape
//!   text (R9b) - storing the escape as one object can never reproduce that.
//!
//! Character classification (what is stored, what advances a space, and how
//! wide a glyph is) is a *locale* answer, so it comes from [`col_unicode`],
//! the probed glibc C.UTF-8 tables, not from block arithmetic (R10).

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::Write;

use crate::argopt::{self, OptSpec};
use crate::col_unicode;
use winux_core::{CmdResult, Ctx, Io};

/// `--help` body verbatim from `env col --help` under util-linux 2.39.3
/// (probed byte-for-byte; 500 bytes, no coreutils footer). `concat!` keeps
/// each line's leading space - a `\`-newline continuation would strip it.
const COL_HELP: &str = concat!(
    "\n",
    "Usage:\n",
    " col [options]\n",
    "\n",
    "Filter out reverse line feeds from standard input.\n",
    "\n",
    "Options:\n",
    " -b, --no-backspaces    do not output backspaces\n",
    " -f, --fine             permit forward half line feeds\n",
    " -p, --pass             pass unknown control sequences\n",
    " -h, --tabs             convert spaces to tabs\n",
    " -x, --spaces           convert tabs to spaces\n",
    " -l, --lines NUM        buffer at least NUM lines\n",
    " -H, --help             display this help\n",
    " -V, --version          display version\n",
    "\n",
    "For more details see col(1).\n",
);

/// `col --version`, probed from the same binary.
const COL_VERSION: &str = "col from util-linux 2.39.3\n";

/// col.c's `longopts` table (col.c:530-541) with optstring "bfhl:pxVH".
/// -h is --tabs here, not help; help is -H/--help.
const OPTS: &[OptSpec] = &[
    OptSpec {
        short: Some('b'),
        long: "no-backspaces",
        takes_value: false,
    },
    OptSpec {
        short: Some('f'),
        long: "fine",
        takes_value: false,
    },
    OptSpec {
        short: Some('p'),
        long: "pass",
        takes_value: false,
    },
    OptSpec {
        short: Some('h'),
        long: "tabs",
        takes_value: false,
    },
    OptSpec {
        short: Some('x'),
        long: "spaces",
        takes_value: false,
    },
    OptSpec {
        short: Some('l'),
        long: "lines",
        takes_value: true,
    },
    OptSpec {
        short: Some('V'),
        long: "version",
        takes_value: false,
    },
    OptSpec {
        short: Some('H'),
        long: "help",
        takes_value: false,
    },
];

#[derive(Clone, Copy)]
struct ColChar {
    /// `size_t c_column` — wraps exactly like the C field; see the module
    /// docs. Stored values are 0 or a positive column, but the *current*
    /// column between characters can be `usize::MAX - k`.
    column: usize,
    /// UTF-8 bytes of the character (1..=4). util-linux stores a `wchar_t`
    /// and emits it with putwchar; carrying the encoded bytes keeps the same
    /// output without a decoding step at flush time.
    ch: [u8; 4],
    len: u8,
    /// `int c_width` — wcwidth; 0 for combining marks, -1 for controls
    /// reached through -p.
    width: i32,
    alternate: bool,
}

impl ColChar {
    fn bytes(&self) -> &[u8] {
        &self.ch[..self.len as usize]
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

const HEX: [u8; 16] = *b"0123456789abcdef";

/// Strict UTF-8 decode of the next character, mirroring mbrtowc(3) under a
/// UTF-8 locale: returns the scalar value and the byte count consumed, or
/// None for an illegal sequence (the caller substitutes one byte, as col.c
/// does on EILSEQ with its "\xNN" rendering).
///
/// A sequence that is *incomplete because the input ends here* is not
/// EILSEQ: glibc's mbrtowc reports it as an incomplete character, which
/// getwchar surfaces as plain end-of-input. The oracle therefore drops
/// `a\xe4\xbd` (no newline) to `a` while `a\xe4\xbd\n` renders the escape,
/// because the newline proves the sequence was malformed rather than cut.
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

/// True when `bytes` is the (possibly empty) prefix of a well-formed UTF-8
/// sequence — the shape glibc reports as an incomplete character at EOF
/// rather than as EILSEQ.
fn is_incomplete_utf8_prefix(bytes: &[u8]) -> bool {
    let Some(&b0) = bytes.first() else {
        return false;
    };
    let need = match b0 {
        0xC2..=0xDF => 1,
        0xE0..=0xEF => 2,
        0xF0..=0xF4 => 3,
        _ => return false,
    };
    if bytes.len() >= need + 1 {
        return false;
    }
    // Every continuation byte present must be a continuation byte, and the
    // resulting value must not be a surrogate/overlong (std's decoder is the
    // authority once the sequence is whole).
    bytes[1..].iter().all(|&b| (0x80..=0xBF).contains(&b))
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
    /// `size_t cur_col` — unsigned and allowed to wrap (see module docs).
    cur_col: usize,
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

    /// col.c `flush_line`, mirrored statement for statement.
    ///
    /// The C body is pointer-based and two of its quirks are observable:
    /// the `-b` skip test computes `this_col + c_width` in `size_t`, so a
    /// negative width (a control stored by -p) makes the bound huge and the
    /// character is dropped; and that skip `continue`s with `c` left on the
    /// group's *last* character, so the group is re-entered from there with
    /// `nchars` already consumed. Both are reproduced by index arithmetic.
    fn flush_line(&mut self, row: &mut Row) {
        row.chars.sort_by_key(|c| c.column);
        let chars = &row.chars;
        let mut nchars = chars.len();
        let mut last_col = 0usize;
        let mut idx = 0usize;
        while nchars > 0 {
            let this_col = chars[idx].column;
            // do { ++endc } while (0 < --nchars && this_col == endc->column)
            let mut endc = idx;
            loop {
                endc += 1;
                nchars -= 1;
                if !(nchars > 0 && this_col == chars[endc].column) {
                    break;
                }
            }
            if self.cfg.no_backspaces {
                let c = endc - 1;
                if nchars > 0 {
                    let bound = this_col.wrapping_add(chars[c].width as isize as usize);
                    if chars[endc].column < bound {
                        idx = c;
                        continue;
                    }
                }
            }
            if last_col < this_col {
                // GNU's local is `ssize_t nspace = this_col - last_col`: the
                // subtraction wraps as size_t and the assignment reinterprets
                // it, so a wrapped column yields a negative count and the
                // padding loop emits nothing. Same width, same signedness.
                let mut nspace = (this_col as isize).wrapping_sub(last_col as isize);
                if self.cfg.compress_spaces && nspace > 1 {
                    let ntabs = (this_col as isize / 8).wrapping_sub(last_col as isize / 8);
                    if ntabs > 0 {
                        nspace = (this_col & 7) as isize;
                        for _ in 0..ntabs {
                            self.out.push(b'\t');
                        }
                    }
                }
                for _ in 0..nspace.max(0) {
                    self.out.push(b' ');
                }
                last_col = this_col;
            }
            let first = if self.cfg.no_backspaces {
                endc - 1
            } else {
                idx
            };
            for k in first..endc {
                let c = chars[k];
                self.emit_char(c);
                if k + 1 < endc {
                    for _ in 0..c.width.max(0) {
                        self.out.push(b'\x08');
                    }
                }
            }
            // col.c adds the width unconditionally: `last_col +=
            // (c-1)->c_width` runs on a size_t, so a -1 (a control stored by
            // -p) *decrements* the column.
            last_col = last_col.wrapping_add(chars[endc - 1].width as isize as usize);
            idx = endc;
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
        // `size_t c_column` clamp, col.c: `if (0 < cur_col) col = cur_col
        // else 0`. Compared unsigned, the wrapped value is a huge positive
        // number and therefore keeps its full value.
        let col = self.cur_col;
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
            self.cur_col = self.cur_col.wrapping_add(width as usize);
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
            // and col.c substitutes the four printable bytes of "\xNN" -
            // as four SEPARATE process_char calls, so they stack like any
            // other characters (R9b).
            let decoded = decode_utf8(&input[i..]);
            let (ch, seq_len, escape) = match decoded {
                Some((c, n)) => (c, n, false),
                None => {
                    // An incomplete final sequence is end-of-input to
                    // getwchar, not EILSEQ (see decode_utf8).
                    if is_incomplete_utf8_prefix(&input[i..]) {
                        break;
                    }
                    (input[i] as char, 1, true)
                }
            };
            i += seq_len;

            if escape {
                let b = ch as u8;
                let lit = [b'\\', b'x', HEX[(b >> 4) as usize], HEX[(b & 0xF) as usize]];
                for byte in lit {
                    self.process_char(byte as char, Some([byte]), stderr);
                }
                continue;
            }
            if ch == '\u{1b}' {
                // col.c reads the byte after ESC with getwchar(), i.e. one
                // whole character; only the three single-byte sequences it
                // knows (RLF/RHLF/FHLF) do anything, anything else is
                // swallowed. A following illegal byte stays in the stream -
                // getwchar leaves it unconsumed on EILSEQ - so the outer
                // loop turns it into "\xNN".
                if let Some((next, n)) = decode_utf8(&input[i..]) {
                    i += n;
                    match next {
                        '\u{7}' => self.cur_line -= 2,
                        '\u{8}' => self.cur_line -= 1,
                        '\t' => self.forward(1),
                        _ => {}
                    }
                }
                continue;
            }
            self.process_char(ch, None, stderr);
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

    /// col.c `process_char` for one already-decoded character. `literal`
    /// carries the byte spelling for a character that has no UTF-8 origin
    /// (only the EILSEQ escape bytes, which are always ASCII).
    fn process_char(&mut self, ch: char, literal: Option<[u8; 1]>, stderr: &mut dyn Write) {
        if !col_unicode::iswgraph(ch) && self.handle_not_graphic(ch) {
            return;
        }
        let width = col_unicode::wcwidth(ch);
        match literal {
            Some([byte]) => self.store(&[byte], width, stderr),
            None => {
                let mut buf = [0u8; 4];
                let s: &[u8] = ch.encode_utf8(&mut buf).as_bytes();
                self.store(s, width, stderr);
            }
        }
    }

    /// col.c `handle_not_graphic`. Returns true when the character was
    /// consumed there (it never is stored), false to fall through to the
    /// store path (only reachable with -p).
    fn handle_not_graphic(&mut self, ch: char) -> bool {
        match ch {
            '\u{8}' => {
                if self.cur_col == 0 {
                    return true;
                }
                let step = if self.have_last { self.last_width } else { 1 };
                // size_t subtraction, col.c `lns->cur_col -= c_width`:
                // wrapping, NOT saturating. Clamping here is R9a.
                self.cur_col = self.cur_col.wrapping_sub(step as usize);
                true
            }
            '\r' => {
                self.cur_col = 0;
                true
            }
            '\u{1b}' => true,
            '\n' => {
                self.forward(2);
                self.cur_col = 0;
                true
            }
            ' ' => {
                self.cur_col = self.cur_col.wrapping_add(1);
                true
            }
            '\u{e}' => {
                self.cur_alt = true;
                true
            }
            '\u{f}' => {
                self.cur_alt = false;
                true
            }
            '\t' => {
                self.cur_col |= 7;
                self.cur_col = self.cur_col.wrapping_add(1);
                true
            }
            '\u{b}' => {
                self.cur_line -= 2;
                true
            }
            '\u{c}' => true,
            _ => {
                // The iswspace branch of handle_not_graphic: a space that is
                // not the ASCII one still advances its wcwidth columns and is
                // not stored. That is why U+2003 advances 1 and U+3000
                // advances 2 in the oracle's output but NBSP - not a space to
                // glibc - stores at width 1 (R10).
                if col_unicode::iswspace(ch) {
                    let w = col_unicode::wcwidth(ch);
                    if w > 0 {
                        self.cur_col = self.cur_col.wrapping_add(w as usize);
                    }
                    return true;
                }
                if !self.cfg.pass_unknown {
                    return true;
                }
                false
            }
        }
    }
}

/// col.c `parse_options`' `-l` handler: strtou32_or_err plus `* 2`, and the
/// "bad -l argument" diagnostic. getopt validates the value the moment it
/// returns the option, so `col -l bogus --bogus` reports the bad value, not
/// the later unknown option - the parse loop calls this through its
/// value hook to keep that argv order.
fn lines_error_message(value: &str, error: LinesError) -> String {
    let suffix = match error {
        LinesError::Bad => "",
        LinesError::OutOfRange => ": Numerical result out of range",
    };
    format!("col: bad -l argument: '{value}'{suffix}")
}

/// The getopt_long loop as col.c spells it: `err_exclusive_options` runs on
/// every option, then the switch, and -H/-V exit where they appear.
fn parse_options(args: &[OsString], io: &mut Io, ctx: &Ctx) -> Result<Config, u32> {
    // -l's value is validated the moment getopt returns the option, so
    // `col -l bogus --bogus` reports the bad value rather than the later
    // unknown option; the parse loop's value hook is that position.
    let mut cfg = Config::default();
    // util-linux runs err_exclusive_options on EVERY option before its
    // switch, so `-h -x -l bogus` reports the clash, not the bad value, and
    // `-l bogus -h -x` reports the value. Post-parse order is enough for two
    // flags, but the interrupt only comes out right at the parse position.
    // Cell keeps the hook `Fn` (argopt takes a shared reference) while the
    // post-parse walk below reads the same state.
    let seen_tabs = std::cell::Cell::new(false);
    let seen_spaces = std::cell::Cell::new(false);
    let option_hook =
        |key: &str, value: Option<&str>, io: &mut Io, _: &Ctx, _: &str| -> Option<u32> {
            // err_exclusive_options, at the argv position getopt returns.
            if key == "tabs" || key == "spaces" {
                let (mine, other) = if key == "tabs" {
                    (&seen_tabs, &seen_spaces)
                } else {
                    (&seen_spaces, &seen_tabs)
                };
                if other.get() {
                    let _ = writeln!(
                        io.stderr,
                        "col: mutually exclusive arguments: --tabs --spaces"
                    );
                    return Some(1);
                }
                mine.set(true);
            }
            // -l's value, validated the moment the option arrives.
            if key == "lines" {
                let value = value.unwrap_or_default();
                if let Err(e) = parse_lines_value(value) {
                    let _ = writeln!(io.stderr, "{}", lines_error_message(value, e));
                    return Some(1);
                }
            }
            None
        };
    let p = match argopt::parse_with(
        "col",
        args,
        OPTS,
        io,
        ctx,
        1,
        Some(&option_hook),
        None,
        None,
    ) {
        Ok(p) => p,
        Err(status) => return Err(status),
    };

    for event in &p.events {
        // The short spellings were already judged by the option hook at their
        // argv position, sharing seen_tabs/seen_spaces; this walk covers the
        // long ones (`--tabs --spaces`) and the mixed pairs. Whichever side
        // sees a clash first returns, so the diagnostic never repeats.
        if event.key == "tabs" || event.key == "spaces" {
            let (mine, other) = if event.key == "tabs" {
                (&seen_tabs, &seen_spaces)
            } else {
                (&seen_spaces, &seen_tabs)
            };
            if other.get() {
                let _ = writeln!(
                    io.stderr,
                    "col: mutually exclusive arguments: --tabs --spaces"
                );
                return Err(1);
            }
            mine.set(true);
        }
        match event.key.as_str() {
            argopt::HELP => {
                write!(io.stdout, "{COL_HELP}").map_err(status_of)?;
                return Err(0);
            }
            argopt::VERSION => {
                write!(io.stdout, "{COL_VERSION}").map_err(status_of)?;
                return Err(0);
            }
            "no-backspaces" => cfg.no_backspaces = true,
            "fine" => cfg.fine = true,
            "pass" => cfg.pass_unknown = true,
            "tabs" => cfg.compress_spaces = true,
            "spaces" => cfg.compress_spaces = false,
            "lines" => {
                let value = event.value.as_deref().unwrap_or_default();
                match parse_lines_value(value) {
                    Ok(n) => cfg.max_bufd_lines = n,
                    Err(e) => {
                        let _ = writeln!(io.stderr, "{}", lines_error_message(value, e));
                        return Err(1);
                    }
                }
            }
            _ => {}
        }
    }

    if !p.positionals.is_empty() {
        let _ = writeln!(io.stderr, "col: bad usage");
        let _ = writeln!(io.stderr, "{}", winux_core::try_help(ctx, "col"));
        return Err(1);
    }
    Ok(cfg)
}

fn stdin_read_reason(e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::Other && e.raw_os_error().is_none() {
        let msg = e.to_string();
        if !msg.is_empty() {
            return msg;
        }
    }
    crate::fsutil::reason(e).to_string()
}

fn status_of(_: std::io::Error) -> u32 {
    1
}

pub fn col_cmd(args: &[OsString], io: &mut Io, ctx: &Ctx) -> CmdResult {
    let cfg = match parse_options(args, io, ctx) {
        Ok(cfg) => cfg,
        Err(status) => return Ok(status),
    };

    let mut input = Vec::new();
    if let Err(e) = io.stdin.read_to_end(&mut input) {
        let _ = writeln!(io.stderr, "col: read error: {}", stdin_read_reason(&e));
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
mod tests;
